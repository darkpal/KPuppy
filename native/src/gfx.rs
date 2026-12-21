//! OpenGL ES 2.0 batch renderer: rectangles (also rounded, with a signed
//! distance in the shader), glyphs and icons from one RGBA atlas, and images
//! from their own textures, all with one shader. Quads are batched until the
//! texture changes, so drawing all images first and all text after keeps
//! the number of draw calls low.

use glow::HasContext;

pub const ATLAS_SIZE: i32 = 1024;
/// Top-left atlas block kept opaque white; solid rectangles sample it.
pub const WHITE_BLOCK: i32 = 4;
const MAX_QUADS: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub const fn rgb(hex: u32) -> Color {
        Color([(hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255])
    }

    pub const fn with_alpha(self, a: u8) -> Color {
        Color([self.0[0], self.0[1], self.0[2], a])
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
    rgba: [u8; 4],
    /// Rounded shapes: position relative to the shape's centre, and half its
    /// size, in pixels.
    local: [f32; 2],
    half: [f32; 2],
    /// Corner radius (negative: not a rounded shape) and outline width
    /// (0: filled).
    radius: f32,
    border: f32,
}

/// A GPU texture holding an image (a poster), owned by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageTexture {
    pub(crate) texture: glow::Texture,
    pub width: u32,
    pub height: u32,
}

impl ImageTexture {
    pub fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

const VERTEX_SHADER: &str = r#"
attribute vec2 a_pos;
attribute vec2 a_uv;
attribute vec4 a_color;
attribute vec4 a_shape;
attribute vec2 a_params;
uniform vec2 u_screen;
varying vec2 v_uv;
varying vec4 v_color;
varying vec4 v_shape;
varying vec2 v_params;
void main() {
    v_uv = a_uv;
    v_color = a_color;
    v_shape = a_shape;
    v_params = a_params;
    gl_Position = vec4(a_pos.x * 2.0 / u_screen.x - 1.0, 1.0 - a_pos.y * 2.0 / u_screen.y, 0.0, 1.0);
}
"#;

// Glyphs and icons are stored white (or in colour) with coverage in alpha
// and tinted by the vertex colour; images are drawn with a white vertex
// colour. Rounded shapes get their coverage from a signed distance.
const FRAGMENT_SHADER: &str = r#"
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
uniform sampler2D u_tex;
varying vec2 v_uv;
varying vec4 v_color;
varying vec4 v_shape;
varying vec2 v_params;
void main() {
    vec4 color = v_color * texture2D(u_tex, v_uv);
    if (v_params.x >= 0.0) {
        vec2 q = abs(v_shape.xy) - v_shape.zw + vec2(v_params.x);
        float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - v_params.x;
        float coverage = clamp(0.5 - d, 0.0, 1.0);
        if (v_params.y > 0.0) {
            coverage *= clamp(0.5 + d + v_params.y, 0.0, 1.0);
        }
        color.a *= coverage;
    }
    gl_FragColor = color;
}
"#;

pub struct Gfx {
    pub gl: glow::Context,
    program: glow::Program,
    vbo: glow::Buffer,
    ibo: glow::Buffer,
    atlas: glow::Texture,
    u_screen: Option<glow::UniformLocation>,
    vertices: Vec<Vertex>,
    screen: (f32, f32),
    white_uv: (f32, f32),
    /// The texture the queued quads sample.
    bound: glow::Texture,
    /// The next frame's buffer was cleared by [`Gfx::acquire`].
    cleared: bool,
    /// Clear to transparent instead of the background colour, so the TV's
    /// video plane under the window shows (player research).
    pub transparent: bool,
    /// The scissor rectangle in effect.
    clip: Option<(i32, i32, i32, i32)>,
    /// Draw calls issued in the current frame.
    pub draw_calls: u32,
    /// Quads issued in the current frame.
    pub quads: u32,
    /// Bytes in image textures that exist now.
    pub image_bytes: usize,
    /// The card's text scrim (see [`Gfx::summary_scrim`]), made on first use.
    scrim: Option<ImageTexture>,
    /// Image textures uploaded during the current frame, and their bytes.
    pub uploads: u32,
    pub upload_bytes: usize,
    /// Pixels everything drawn moves right, clipping included: the content
    /// beside a side menu kept open.
    pub shift_x: f32,
    /// Pixels everything drawn moves down, clipping included, and how
    /// opaque it is: a layer sliding and fading in (the card's full
    /// information).
    pub shift_y: f32,
    pub alpha: f32,
}

impl Gfx {
    pub fn new(gl: glow::Context) -> Result<Gfx, String> {
        unsafe {
            let program = link_program(&gl)?;
            let u_screen = gl.get_uniform_location(program, "u_screen");
            gl.use_program(Some(program));
            if let Some(loc) = gl.get_uniform_location(program, "u_tex") {
                gl.uniform_1_i32(Some(&loc), 0);
            }

            let vbo = gl.create_buffer()?;
            let ibo = gl.create_buffer()?;
            let mut indices: Vec<u16> = Vec::with_capacity(MAX_QUADS * 6);
            for i in 0..MAX_QUADS as u16 {
                let b = i * 4;
                indices.extend_from_slice(&[b, b + 1, b + 2, b + 2, b + 3, b]);
            }
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, as_bytes(&indices), glow::STATIC_DRAW);

            let atlas = gl.create_texture()?;
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(atlas));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            // Glyphs are drawn at whole pixels with 1:1 texels, so nearest
            // sampling keeps them crisp.
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            let clear = vec![0u8; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize];
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                ATLAS_SIZE,
                ATLAS_SIZE,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&clear)),
            );
            let white = vec![255u8; (WHITE_BLOCK * WHITE_BLOCK * 4) as usize];
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                WHITE_BLOCK,
                WHITE_BLOCK,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&white)),
            );

            let half = WHITE_BLOCK as f32 / 2.0 / ATLAS_SIZE as f32;
            Ok(Gfx {
                gl,
                program,
                vbo,
                ibo,
                atlas,
                u_screen,
                vertices: Vec::with_capacity(MAX_QUADS * 4),
                screen: (1.0, 1.0),
                white_uv: (half, half),
                bound: atlas,
                cleared: false,
                transparent: false,
                clip: None,
                draw_calls: 0,
                shift_x: 0.0,
                shift_y: 0.0,
                alpha: 1.0,
                quads: 0,
                image_bytes: 0,
                scrim: None,
                uploads: 0,
                upload_bytes: 0,
            })
        }
    }

    /// Starts a frame: sets the viewport and state, clears to `clear`.
    /// Clears the next frame's buffer. With vsync the driver holds this
    /// first call that touches a buffer until the display has freed one, so
    /// the frame loop makes it right after the swap: the call returns in
    /// step with the display, and its time is the wait for the display.
    pub fn acquire(&mut self, width: i32, height: i32, clear: Color) {
        let gl = &self.gl;
        unsafe {
            gl.viewport(0, 0, width, height);
            gl.disable(glow::SCISSOR_TEST);
            self.clear_to(clear);
        }
        self.cleared = true;
    }

    fn clear_to(&self, clear: Color) {
        let [r, g, b, _] = if self.transparent { [0, 0, 0, 0] } else { clear.0 };
        let a = if self.transparent { 0.0 } else { 1.0 };
        unsafe {
            self.gl.clear_color(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }

    /// Starts drawing a frame, clearing it unless [`Gfx::acquire`] did.
    pub fn begin(&mut self, width: i32, height: i32, clear: Color) {
        self.screen = (width.max(1) as f32, height.max(1) as f32);
        self.draw_calls = 0;
        self.quads = 0;
        self.uploads = 0;
        self.upload_bytes = 0;
        self.clip = None;
        self.vertices.clear();
        let gl = &self.gl;
        unsafe {
            gl.viewport(0, 0, width, height);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::SCISSOR_TEST);
            gl.enable(glow::BLEND);
            // Keep destination alpha at 1 so the TV compositor never sees a
            // translucent UI plane.
            gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            if !self.cleared {
                self.clear_to(clear);
            }
            gl.use_program(Some(self.program));
            gl.uniform_2_f32(self.u_screen.as_ref(), self.screen.0, self.screen.1);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
            self.bound = self.atlas;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ibo));
            let stride = std::mem::size_of::<Vertex>() as i32;
            for attribute in 0..5 {
                gl.enable_vertex_attrib_array(attribute);
            }
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 8);
            gl.vertex_attrib_pointer_f32(2, 4, glow::UNSIGNED_BYTE, true, stride, 16);
            gl.vertex_attrib_pointer_f32(3, 4, glow::FLOAT, false, stride, 20);
            gl.vertex_attrib_pointer_f32(4, 2, glow::FLOAT, false, stride, 36);
        }
        self.cleared = false;
    }

    /// Makes later quads sample `texture`, drawing what was queued first.
    fn bind(&mut self, texture: glow::Texture) {
        if self.bound != texture {
            self.flush();
            unsafe { self.gl.bind_texture(glow::TEXTURE_2D, Some(texture)) };
            self.bound = texture;
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if w <= 0.0 || h <= 0.0 || color.0[3] == 0 {
            return;
        }
        self.bind(self.atlas);
        let (u, v) = self.white_uv;
        self.quad(x, y, w, h, [u, v, u, v], [color; 2], None);
    }

    /// A rectangle shaded from `top` to `bottom` (CSS linear-gradient).
    pub fn gradient(&mut self, x: f32, y: f32, w: f32, h: f32, top: Color, bottom: Color) {
        if w <= 0.0 || h <= 0.0 || (top.0[3] == 0 && bottom.0[3] == 0) {
            return;
        }
        self.bind(self.atlas);
        let (u, v) = self.white_uv;
        self.quad(x, y, w, h, [u, v, u, v], [top, bottom], None);
    }

    /// Filled rectangle with rounded corners of radius `r`.
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
        self.shape(x, y, w, h, r, 0.0, color);
    }

    /// Soft dark area below and around a rectangle (CSS box-shadow).
    pub fn shadow(&mut self, x: f32, y: f32, w: f32, h: f32, blur: f32, color: Color) {
        // A rounded rectangle grown by the blur, its radius equal to the blur,
        // fades out over its corners and edges like a blurred box.
        let steps = 4;
        for i in 0..steps {
            let grow = blur * (i + 1) as f32 / steps as f32;
            let alpha = (color.0[3] as f32 / steps as f32) as u8;
            self.shape(x - grow, y - grow, w + 2.0 * grow, h + 2.0 * grow, grow, 0.0, color.with_alpha(alpha));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shape(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, border: f32, color: Color) {
        if w <= 0.0 || h <= 0.0 || color.0[3] == 0 {
            return;
        }
        self.bind(self.atlas);
        let (u, v) = self.white_uv;
        let r = r.clamp(0.0, w.min(h) / 2.0);
        self.quad(x, y, w, h, [u, v, u, v], [color; 2], Some((r, border)));
    }

    /// Draws an image texture stretched over the rectangle, with corners
    /// rounded by `radius`.
    #[allow(clippy::too_many_arguments)]
    pub fn image(&mut self, image: &ImageTexture, x: f32, y: f32, w: f32, h: f32, radius: f32, alpha: u8) {
        if w <= 0.0 || h <= 0.0 || alpha == 0 {
            return;
        }
        self.bind(image.texture);
        let rounded = (radius > 0.0).then(|| (radius.min(w.min(h) / 2.0), 0.0));
        self.quad(x, y, w, h, [0.0, 0.0, 1.0, 1.0], [Color([255, 255, 255, alpha]); 2], rounded);
    }

    /// Limits drawing to a rectangle in pixels from the top left; `None`
    /// draws everywhere again.
    pub fn clip(&mut self, rect: Option<(i32, i32, i32, i32)>) {
        let shift = self.shift_x.round() as i32;
        let shift_y = self.shift_y.round() as i32;
        let rect = rect.map(|(x, y, w, h)| (x + shift, y + shift_y, w, h));
        if self.clip == rect {
            return;
        }
        self.flush();
        unsafe {
            match rect {
                Some((x, y, w, h)) => {
                    self.gl.enable(glow::SCISSOR_TEST);
                    let flipped = self.screen.1 as i32 - (y + h);
                    self.gl.scissor(x, flipped, w.max(0), h.max(0));
                }
                None => self.gl.disable(glow::SCISSOR_TEST),
            }
        }
        self.clip = rect;
    }

    /// Creates a texture from tightly packed RGBA rows (`width` × `height` ×
    /// 4 bytes), with linear filtering.
    pub fn create_image(&mut self, width: u32, height: u32, rgba: &[u8]) -> Option<ImageTexture> {
        if width == 0 || height == 0 || rgba.len() < width as usize * height as usize * 4 {
            return None;
        }
        self.flush();
        let gl = &self.gl;
        let texture = unsafe { gl.create_texture().ok()? };
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                width as i32,
                height as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&rgba[..width as usize * height as usize * 4])),
            );
            gl.bind_texture(glow::TEXTURE_2D, Some(self.bound));
        }
        let image = ImageTexture { texture, width, height };
        self.image_bytes += image.bytes();
        self.uploads += 1;
        self.upload_bytes += image.bytes();
        Some(image)
    }

    /// Replaces the pixels of an image texture of the same size: reusing a
    /// texture saves allocating GPU memory while scrolling.
    pub fn update_image(&mut self, image: &ImageTexture, rgba: &[u8]) -> bool {
        let (w, h) = (image.width as usize, image.height as usize);
        if rgba.len() < w * h * 4 {
            return false;
        }
        if self.bound == image.texture {
            self.flush();
        }
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(image.texture));
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                w as i32,
                h as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&rgba[..w * h * 4])),
            );
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.bound));
        }
        self.uploads += 1;
        self.upload_bytes += image.bytes();
        true
    }

    pub fn delete_image(&mut self, image: ImageTexture) {
        if self.bound == image.texture {
            self.flush();
            unsafe { self.gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas)) };
            self.bound = self.atlas;
        }
        unsafe { self.gl.delete_texture(image.texture) };
        self.image_bytes = self.image_bytes.saturating_sub(image.bytes());
    }

    /// Outline of a rounded rectangle, `t` wide, inside the bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn round_outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, color: Color) {
        self.shape(x, y, w, h, r, t.max(0.5), color);
    }

    /// The dark glow behind the card's text, `.item-summary::before` of the
    /// web app: `radial-gradient(ellipse 125% 90% at 0% 100%, …)` over the
    /// box, from a small texture made once and stretched.
    pub fn summary_scrim(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if self.scrim.is_none() {
            const N: usize = 128;
            const STOPS: [(f32, f32); 5] = [(0.0, 0.72), (0.42, 0.64), (0.62, 0.42), (0.78, 0.18), (0.94, 0.0)];
            let alpha = |d: f32| {
                let i = STOPS.iter().position(|s| s.0 > d).unwrap_or(STOPS.len());
                match i {
                    0 => STOPS[0].1,
                    i if i == STOPS.len() => STOPS[i - 1].1,
                    i => {
                        let ((d0, a0), (d1, a1)) = (STOPS[i - 1], STOPS[i]);
                        a0 + (a1 - a0) * (d - d0) / (d1 - d0)
                    }
                }
            };
            let mut rgba = Vec::with_capacity(N * N * 4);
            for j in 0..N {
                for i in 0..N {
                    let u = (i as f32 + 0.5) / N as f32;
                    let v = 1.0 - (j as f32 + 0.5) / N as f32;
                    let d = ((u / 1.25).powi(2) + (v / 0.9).powi(2)).sqrt();
                    rgba.extend_from_slice(&[3, 7, 5, (alpha(d) * 255.0).round() as u8]);
                }
            }
            self.scrim = self.create_image(N as u32, N as u32, &rgba);
        }
        if let Some(t) = self.scrim {
            self.image(&t, x, y, w, h, 0.0, 255);
        }
    }

    /// Rectangle outline of thickness `t`, drawn inside the bounds.
    pub fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, color: Color) {
        self.rect(x, y, w, t, color);
        self.rect(x, y + h - t, w, t, color);
        self.rect(x, y + t, t, h - 2.0 * t, color);
        self.rect(x + w - t, y + t, t, h - 2.0 * t, color);
    }

    /// Quad with atlas texels `uv` = [u0, v0, u1, v1] in atlas pixels.
    pub fn atlas_quad(&mut self, x: f32, y: f32, w: f32, h: f32, texels: [i32; 4], color: Color) {
        self.bind(self.atlas);
        let s = ATLAS_SIZE as f32;
        let uv = [texels[0] as f32 / s, texels[1] as f32 / s, texels[2] as f32 / s, texels[3] as f32 / s];
        self.quad(x, y, w, h, uv, [color; 2], None);
    }

    /// `colors` are the top and bottom colours; `rounded` the corner radius
    /// and outline width of a rounded shape.
    #[allow(clippy::too_many_arguments)]
    fn quad(&mut self, x: f32, y: f32, w: f32, h: f32, uv: [f32; 4], colors: [Color; 2], rounded: Option<(f32, f32)>) {
        if self.vertices.len() + 4 > MAX_QUADS * 4 {
            self.flush();
        }
        let x = x + self.shift_x;
        let y = y + self.shift_y;
        let [u0, v0, u1, v1] = uv;
        let (mut top, mut bottom) = (colors[0].0, colors[1].0);
        if self.alpha < 1.0 {
            let a = self.alpha.clamp(0.0, 1.0);
            top[3] = (top[3] as f32 * a).round() as u8;
            bottom[3] = (bottom[3] as f32 * a).round() as u8;
        }
        let (hw, hh) = (w / 2.0, h / 2.0);
        let (radius, border) = rounded.unwrap_or((-1.0, 0.0));
        let vertex = |x: f32, y: f32, u: f32, v: f32, rgba: [u8; 4], lx: f32, ly: f32| Vertex {
            x,
            y,
            u,
            v,
            rgba,
            local: [lx, ly],
            half: [hw, hh],
            radius,
            border,
        };
        self.vertices.extend_from_slice(&[
            vertex(x, y, u0, v0, top, -hw, -hh),
            vertex(x + w, y, u1, v0, top, hw, -hh),
            vertex(x + w, y + h, u1, v1, bottom, hw, hh),
            vertex(x, y + h, u0, v1, bottom, -hw, hh),
        ]);
        self.quads += 1;
    }

    /// Copies RGBA pixels into the atlas. Quads queued before this call never
    /// reference a freshly allocated region, so no flush is needed.
    pub fn upload_atlas(&mut self, x: i32, y: i32, w: i32, h: i32, rgba: &[u8]) {
        if w <= 0 || h <= 0 {
            return;
        }
        if self.bound != self.atlas {
            self.flush();
            self.bound = self.atlas;
        }
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                x,
                y,
                w,
                h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(rgba)),
            );
        }
    }

    pub fn flush(&mut self) {
        if self.vertices.is_empty() {
            return;
        }
        let quads = self.vertices.len() / 4;
        unsafe {
            self.gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, as_bytes(&self.vertices), glow::STREAM_DRAW);
            self.gl.draw_elements(glow::TRIANGLES, (quads * 6) as i32, glow::UNSIGNED_SHORT, 0);
        }
        self.draw_calls += 1;
        self.vertices.clear();
    }

    pub fn end(&mut self) {
        self.flush();
    }

    /// The current frame as bottom-up RGBA rows (control channel snapshots
    /// in test builds). Call after drawing and before the buffer swap.
    #[cfg(feature = "test-channel")]
    pub fn read_pixels(&mut self, width: i32, height: i32) -> Vec<u8> {
        self.flush();
        let mut pixels = vec![0u8; (width.max(0) * height.max(0) * 4) as usize];
        unsafe {
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            self.gl.read_pixels(
                0,
                0,
                width,
                height,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
        }
        pixels
    }

    /// Bytes of GPU memory in textures: the atlas and image textures.
    pub fn texture_bytes(&self) -> usize {
        (ATLAS_SIZE * ATLAS_SIZE * 4) as usize + self.image_bytes
    }

    pub fn destroy(&self) {
        unsafe {
            self.gl.delete_texture(self.atlas);
            self.gl.delete_buffer(self.vbo);
            self.gl.delete_buffer(self.ibo);
            self.gl.delete_program(self.program);
        }
    }
}

fn as_bytes<T: Copy>(items: &[T]) -> &[u8] {
    // Only used for plain `repr(C)` vertex and index data without padding.
    unsafe { std::slice::from_raw_parts(items.as_ptr().cast(), std::mem::size_of_val(items)) }
}

unsafe fn link_program(gl: &glow::Context) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, source) in [(glow::VERTEX_SHADER, VERTEX_SHADER), (glow::FRAGMENT_SHADER, FRAGMENT_SHADER)] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(format!("shader compile failed: {}", gl.get_shader_info_log(shader)));
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        gl.bind_attrib_location(program, 0, "a_pos");
        gl.bind_attrib_location(program, 1, "a_uv");
        gl.bind_attrib_location(program, 2, "a_color");
        gl.bind_attrib_location(program, 3, "a_shape");
        gl.bind_attrib_location(program, 4, "a_params");
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(format!("program link failed: {}", gl.get_program_info_log(program)));
        }
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        Ok(program)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_has_no_padding() {
        assert_eq!(std::mem::size_of::<Vertex>(), 44);
        assert_eq!(std::mem::offset_of!(Vertex, rgba), 16);
        assert_eq!(std::mem::offset_of!(Vertex, local), 20);
        assert_eq!(std::mem::offset_of!(Vertex, radius), 36);
    }

    #[test]
    fn index_count_fits_u16() {
        assert!(MAX_QUADS * 4 <= u16::MAX as usize + 1);
    }

    #[test]
    fn color_helpers() {
        assert_eq!(Color::rgb(0xe50914), Color([0xe5, 0x09, 0x14, 255]));
        assert_eq!(Color::rgb(0x141414).with_alpha(10).0[3], 10);
    }
}
