//! OpenGL ES 2.0 batch renderer: rectangles (also rounded, with a signed
//! distance in the shader), glyphs and icons from one RGBA atlas, and images
//! from their own textures, all with one shader. Quads are batched until the
//! texture changes, so drawing all images first and all text after keeps
//! the number of draw calls low.

use glow::HasContext;

/// The glyph and icon atlas, pixels.
pub const ATLAS_W: i32 = 2048;
pub const ATLAS_H: i32 = 1024;
/// A small atlas for letters made after the start, "below" the first one:
/// its rows count from [`ATLAS_H`]. A texture that is changed while the GPU
/// still draws from it is copied by the driver, which for the large one
/// takes the TV 11 ms.
pub const LATE_W: i32 = 512;
pub const LATE_H: i32 = 512;
/// Top-left atlas block kept opaque white; solid rectangles sample it.
pub const WHITE_BLOCK: i32 = 4;
const MAX_QUADS: usize = 8192;
/// Side of the blurred corner's texture.
const SOFT_SIZE: usize = 48;
/// Noise over wide dark gradients: one and a half steps of 255.
const NOISE: f32 = 1.5 / 255.0;

/// How the shader treats a quad.
#[derive(Clone, Copy)]
enum Look {
    Plain,
    /// Corner radius, and outline width (0: filled).
    Rounded {
        radius: f32,
        border: f32,
    },
    /// A part of a rounded box, given as [x, y, width, height]: corners of
    /// the box that lie in the part are round, its other edges straight.
    Within {
        whole: [f32; 4],
        radius: f32,
    },
    /// Dissolves over these shares of its width and height.
    Soft {
        left: f32,
        bottom: f32,
    },
    /// With a little noise.
    Noise(f32),
    /// A tone, this bright at the top and at the bottom, whole in a glow.
    Tint {
        top: f32,
        bottom: f32,
    },
}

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

/// The start of every fragment program.
const FRAGMENT_HEAD: &str = r#"
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
uniform sampler2D u_tex;
// Where everything dissolves: towards the top (x - y * height) and towards
// the left edge (x * width - y) of its room.
uniform vec4 u_edge;
varying vec2 v_uv;
varying vec4 v_color;
varying vec4 v_shape;
varying vec2 v_params;
float edge() {
    return clamp(u_edge.x - gl_FragCoord.y * u_edge.y, 0.0, 1.0) * clamp(gl_FragCoord.x * u_edge.w - u_edge.z, 0.0, 1.0);
}
"#;

// Letters, pictures and shapes, which come in long mixed batches. Glyphs
// and icons are stored white (or in colour) with coverage in alpha and
// tinted by the vertex colour; images are drawn with a white vertex colour.
// Rounded shapes get their coverage from a signed distance.
const SHAPES: &str = r#"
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
    color.a *= edge();
    gl_FragColor = color;
}
"#;

// Wide dark gradients: a little noise against bands on the OLED.
const NOISY: &str = r#"
void main() {
    vec4 color = v_color * texture2D(u_tex, v_uv);
    vec3 q = fract(vec3(gl_FragCoord.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    color += (fract((q.x + q.y) * q.z) - 0.5) * v_params.y;
    color.a *= edge();
    gl_FragColor = color;
}
"#;

// A page tinted by a poster: its tone, dark, and as it is in a round glow;
// the ground and the glow in one go.
const TINT: &str = r#"
void main() {
    vec3 color = v_color.rgb * mix(v_shape.x, 1.0, texture2D(u_tex, v_uv).a);
    vec3 q = fract(vec3(gl_FragCoord.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    color += (fract((q.x + q.y) * q.z) - 0.5) * v_params.y;
    gl_FragColor = vec4(color, v_color.a);
}
"#;

// A picture dissolving at its left and bottom edges.
const PICTURE: &str = r#"
void main() {
    mediump vec4 color = v_color * texture2D(u_tex, v_uv);
    mediump vec2 e = clamp(v_shape.xy / v_shape.zw, 0.0, 1.0);
    e = e * e * (3.0 - 2.0 * e);
    color.a *= e.x * e.y;
    gl_FragColor = color;
}
"#;

/// Which program a quad is drawn with. All but the first are for the few
/// quads that cover much of the screen: they do no work the others need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shader {
    Shapes,
    Noisy,
    Picture,
    Tint,
}

/// A linked program and what its uniforms are set to.
struct Program {
    program: glow::Program,
    u_screen: Option<glow::UniformLocation>,
    u_edge: Option<glow::UniformLocation>,
    screen: (f32, f32),
    edge: [f32; 4],
}

/// The edge nothing dissolves at.
const NO_EDGE: [f32; 4] = [1.0, 0.0, -1.0, 0.0];

/// A line letters run along, in pixels: where it begins and ends, over how
/// much of it they dissolve there, and by which part of a pixel they stand
/// further left (a long title under its poster).
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub from: f32,
    pub to: f32,
    pub edge: f32,
    pub part: f32,
}

pub struct Gfx {
    pub gl: glow::Context,
    /// By [`Shader`].
    programs: [Program; 4],
    shader: Shader,
    vbo: glow::Buffer,
    ibo: glow::Buffer,
    atlas: glow::Texture,
    late: glow::Texture,
    edge: [f32; 4],
    whole: (f32, f32),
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
    /// Spent in the driver on handing the quads over.
    pub driver_time: std::time::Duration,
    /// Quads issued in the current frame.
    pub quads: u32,
    /// Pixels they paint, counting each as often as it is painted.
    painted: f32,
    /// Bytes in image textures that exist now.
    pub image_bytes: usize,
    /// The corner soft boxes are drawn from, made on first use.
    soft: Option<ImageTexture>,
    /// The round glow, made on first use.
    round_glow: Option<ImageTexture>,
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
    /// Everything drawn is this many times as large, around a point in
    /// pixels (see [`Gfx::zoom`]).
    zoom: Option<(f32, f32, f32)>,
    /// The line letters run along now (see [`Gfx::run`]).
    line: Option<Line>,
    /// Everything the current frame has drawn, in one number, that of the
    /// frame before, and how many frames in a row were the same.
    mark: u64,
    last_mark: u64,
    same: u32,
}

/// An empty texture for letters, bound.
///
/// # Safety
/// The context of `gl` must be current.
unsafe fn empty_atlas(gl: &glow::Context, w: i32, h: i32) -> Result<glow::Texture, String> {
    unsafe {
        let atlas = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(atlas));
        // Glyphs are drawn at whole pixels with 1:1 texels, so nearest
        // sampling keeps them crisp.
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        let clear = vec![0u8; (w * h * 4) as usize];
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA as i32,
            w,
            h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&clear)),
        );
        Ok(atlas)
    }
}

impl Gfx {
    pub fn new(gl: glow::Context) -> Result<Gfx, String> {
        unsafe {
            let programs = [
                link_program(&gl, SHAPES)?,
                link_program(&gl, NOISY)?,
                link_program(&gl, PICTURE)?,
                link_program(&gl, TINT)?,
            ];

            let vbo = gl.create_buffer()?;
            let ibo = gl.create_buffer()?;
            let mut indices: Vec<u16> = Vec::with_capacity(MAX_QUADS * 6);
            for i in 0..MAX_QUADS as u16 {
                let b = i * 4;
                indices.extend_from_slice(&[b, b + 1, b + 2, b + 2, b + 3, b]);
            }
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, as_bytes(&indices), glow::STATIC_DRAW);

            gl.active_texture(glow::TEXTURE0);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let late = empty_atlas(&gl, LATE_W, LATE_H)?;
            let atlas = empty_atlas(&gl, ATLAS_W, ATLAS_H)?;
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

            let half = |size: i32| WHITE_BLOCK as f32 / 2.0 / size as f32;
            Ok(Gfx {
                gl,
                programs,
                shader: Shader::Shapes,
                vbo,
                ibo,
                atlas,
                late,
                edge: NO_EDGE,
                whole: (f32::MIN, f32::MIN),
                vertices: Vec::with_capacity(MAX_QUADS * 4),
                screen: (1.0, 1.0),
                white_uv: (half(ATLAS_W), half(ATLAS_H)),
                bound: atlas,
                cleared: false,
                transparent: false,
                clip: None,
                draw_calls: 0,
                driver_time: Default::default(),
                shift_x: 0.0,
                shift_y: 0.0,
                alpha: 1.0,
                zoom: None,
                line: None,
                mark: 0,
                last_mark: 1,
                same: 0,
                quads: 0,
                painted: 0.0,
                image_bytes: 0,
                soft: None,
                round_glow: None,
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
        self.mark = self.transparent as u64;
        self.draw_calls = 0;
        self.quads = 0;
        self.uploads = 0;
        self.upload_bytes = 0;
        self.clip = None;
        self.zoom(None);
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
        self.edge = NO_EDGE;
        self.whole = (f32::MIN, f32::MIN);
        self.painted = 0.0;
        self.use_shader(Shader::Shapes);
    }

    /// The program the next quads are drawn with, its uniforms up to date.
    fn use_shader(&mut self, shader: Shader) {
        self.shader = shader;
        let p = &mut self.programs[shader as usize];
        unsafe {
            self.gl.use_program(Some(p.program));
            if p.screen != self.screen {
                p.screen = self.screen;
                self.gl.uniform_2_f32(p.u_screen.as_ref(), self.screen.0, self.screen.1);
            }
            if p.edge != self.edge {
                p.edge = self.edge;
                self.gl.uniform_4_f32_slice(p.u_edge.as_ref(), &self.edge);
            }
        }
    }

    /// Draws what follows `zoom.0` times as large around the point
    /// (`zoom.1`, `zoom.2`), in pixels; `None` ends it. Letters are smoothed
    /// then, so this is for things on their way, not for text to be read.
    pub fn zoom(&mut self, zoom: Option<(f32, f32, f32)>) {
        let was = self.zoom.is_some() || self.line.is_some();
        self.zoom = zoom.filter(|z| (z.0 - 1.0).abs() > 1e-3);
        self.smooth_letters(was);
    }

    /// Letters drawn next run along a line: they dissolve at its ends and
    /// may stand between two pixels. `None` ends it.
    pub fn run(&mut self, line: Option<Line>) {
        let was = self.zoom.is_some() || self.line.is_some();
        self.line = line;
        self.smooth_letters(was);
    }

    /// Letters on their way are sampled smoothly, all others texel by pixel.
    fn smooth_letters(&mut self, was: bool) {
        let smooth = self.zoom.is_some() || self.line.is_some();
        if smooth == was {
            return;
        }
        self.flush();
        let filter = if smooth { glow::LINEAR } else { glow::NEAREST } as i32;
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
            self.gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
            self.gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
        }
        self.bound = self.atlas;
    }

    /// What follows dissolves towards the top of the screen and towards its
    /// left edge: from nothing at the first number to whole at the second
    /// (pixels). `None`: it does not.
    pub fn dissolve(&mut self, top: Option<(f32, f32)>, left: Option<(f32, f32)>) {
        self.whole = (left.map_or(f32::MIN, |e| e.1), top.map_or(f32::MIN, |e| e.1));
        let mut edge = NO_EDGE;
        if let Some((from, to)) = top {
            let k = 1.0 / (to - from).max(1.0);
            (edge[0], edge[1]) = ((self.screen.1 - from) * k, k);
        }
        if let Some((from, to)) = left {
            let k = 1.0 / (to - from).max(1.0);
            (edge[2], edge[3]) = (from * k, k);
        }
        if edge != self.edge {
            self.flush();
            self.edge = edge;
            self.use_shader(self.shader);
        }
    }

    /// Right of this and below that (pixels) what is drawn now is whole.
    pub fn whole(&self) -> (f32, f32) {
        self.whole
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
        self.quad(x, y, w, h, [u, v, u, v], [color; 4], Look::Plain);
    }

    /// A rectangle shaded from `top` to `bottom` (CSS linear-gradient).
    pub fn gradient(&mut self, x: f32, y: f32, w: f32, h: f32, top: Color, bottom: Color) {
        if w <= 0.0 || h <= 0.0 || (top.0[3] == 0 && bottom.0[3] == 0) {
            return;
        }
        self.bind(self.atlas);
        let (u, v) = self.white_uv;
        self.quad(x, y, w, h, [u, v, u, v], [top, top, bottom, bottom], Look::Noise(NOISE));
    }

    /// A rectangle shaded from `left` to `right`.
    pub fn gradient_x(&mut self, x: f32, y: f32, w: f32, h: f32, left: Color, right: Color) {
        if w <= 0.0 || h <= 0.0 || (left.0[3] == 0 && right.0[3] == 0) {
            return;
        }
        self.bind(self.atlas);
        let (u, v) = self.white_uv;
        self.quad(x, y, w, h, [u, v, u, v], [left, right, right, left], Look::Noise(NOISE));
    }

    /// Filled rectangle with rounded corners of radius `r`.
    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
        self.shape(x, y, w, h, r, 0.0, color);
    }

    /// A blurred box (CSS box-shadow): full strength inside, fading out over
    /// `blur` pixels on both sides of its edge. Used for shadows and for the
    /// glow behind the focused poster.
    pub fn shadow(&mut self, x: f32, y: f32, w: f32, h: f32, blur: f32, color: Color) {
        if w <= 0.0 || h <= 0.0 || color.0[3] == 0 {
            return;
        }
        let Some(t) = self.soft_corner() else { return };
        self.bind(t.texture);
        let r = blur.max(1.0).min(w / 2.0).min(h / 2.0);
        // A box's blur is the product of its edges' blurs, so one corner
        // makes the whole: stretched along the sides, flat in the middle.
        let last = 1.0 - 0.5 / SOFT_SIZE as f32;
        let xs = [(x - blur, blur + r, 0.0, last), (x + r, w - 2.0 * r, last, last), (x + w - r, blur + r, last, 0.0)];
        let ys = [(y - blur, blur + r, 0.0, last), (y + r, h - 2.0 * r, last, last), (y + h - r, blur + r, last, 0.0)];
        for (qy, qh, v0, v1) in ys {
            for (qx, qw, u0, u1) in xs {
                if qw > 0.0 && qh > 0.0 {
                    self.quad(qx, qy, qw, qh, [u0, v0, u1, v1], [color; 4], Look::Plain);
                }
            }
        }
    }

    /// The blurred corner every soft box is made of.
    fn soft_corner(&mut self) -> Option<ImageTexture> {
        if self.soft.is_none() {
            let n = SOFT_SIZE;
            // An edge blurred by a bell curve, from outside to inside.
            let edge = |i: usize| {
                let t = ((i as f32 + 0.5) / n as f32).clamp(0.0, 1.0);
                t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
            };
            let mut rgba = Vec::with_capacity(n * n * 4);
            for j in 0..n {
                for i in 0..n {
                    rgba.extend_from_slice(&[255, 255, 255, (edge(i) * edge(j) * 255.0).round() as u8]);
                }
            }
            self.soft = self.create_image(n as u32, n as u32, &rgba);
        }
        self.soft
    }

    #[allow(clippy::too_many_arguments)]
    fn shape(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, border: f32, color: Color) {
        if w <= 0.0 || h <= 0.0 || color.0[3] == 0 {
            return;
        }
        self.bind(self.atlas);
        let (u, v) = self.white_uv;
        let r = r.clamp(0.0, w.min(h) / 2.0);
        self.quad(x, y, w, h, [u, v, u, v], [color; 4], Look::Rounded { radius: r, border });
    }

    /// Draws an image texture stretched over the rectangle, with corners
    /// rounded by `radius`.
    #[allow(clippy::too_many_arguments)]
    pub fn image(&mut self, image: &ImageTexture, x: f32, y: f32, w: f32, h: f32, radius: f32, alpha: u8) {
        if w <= 0.0 || h <= 0.0 || alpha == 0 {
            return;
        }
        self.image_part(image, x, y, w, h, [0.0, 0.0, 1.0, 1.0], radius, alpha);
    }

    /// The part `uv` = [u0, v0, u1, v1] of an image, from 0 to 1.
    #[allow(clippy::too_many_arguments)]
    pub fn image_part(
        &mut self,
        image: &ImageTexture,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        uv: [f32; 4],
        radius: f32,
        alpha: u8,
    ) {
        if w <= 0.0 || h <= 0.0 || alpha == 0 {
            return;
        }
        self.bind(image.texture);
        let look =
            if radius > 0.0 { Look::Rounded { radius: radius.min(w.min(h) / 2.0), border: 0.0 } } else { Look::Plain };
        self.quad(x, y, w, h, uv, [Color([255, 255, 255, alpha]); 4], look);
    }

    /// The part `uv` of an image, cut by the corners of the rounded box
    /// `whole` = [x, y, width, height] it is a part of.
    #[allow(clippy::too_many_arguments)]
    pub fn image_within(
        &mut self,
        image: &ImageTexture,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        uv: [f32; 4],
        whole: [f32; 4],
        radius: f32,
        alpha: u8,
    ) {
        if w <= 0.0 || h <= 0.0 || alpha == 0 {
            return;
        }
        self.bind(image.texture);
        self.quad(x, y, w, h, uv, [Color([255, 255, 255, alpha]); 4], Look::Within { whole, radius });
    }

    /// The part of a rounded box between `y` and `y + h`, in one colour.
    #[allow(clippy::too_many_arguments)]
    pub fn box_within(&mut self, x: f32, y: f32, w: f32, h: f32, whole: [f32; 4], radius: f32, color: Color) {
        if w <= 0.0 || h <= 0.0 || color.0[3] == 0 {
            return;
        }
        self.bind(self.atlas);
        let (u, v) = self.white_uv;
        self.quad(x, y, w, h, [u, v, u, v], [color; 4], Look::Within { whole, radius });
    }

    /// The screen, pixels.
    pub fn size(&self) -> (f32, f32) {
        self.screen
    }

    /// An image that dissolves over the shares `left` and `bottom` of its
    /// width and height (the wide frame on the home screen).
    #[allow(clippy::too_many_arguments)]
    pub fn image_soft(
        &mut self,
        image: &ImageTexture,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        uv: [f32; 4],
        left: f32,
        bottom: f32,
        alpha: u8,
    ) {
        if w <= 0.0 || h <= 0.0 || alpha == 0 {
            return;
        }
        self.bind(image.texture);
        self.quad(x, y, w, h, uv, [Color([255, 255, 255, alpha]); 4], Look::Soft { left, bottom });
    }

    /// A small dark picture spread over the screen (the light of a frame):
    /// noise keeps its slow changes from showing bands.
    pub fn light(&mut self, image: &ImageTexture, x: f32, y: f32, w: f32, h: f32, alpha: u8) {
        if w <= 0.0 || h <= 0.0 || alpha == 0 {
            return;
        }
        self.bind(image.texture);
        self.quad(x, y, w, h, [0.0, 0.0, 1.0, 1.0], [Color([255, 255, 255, alpha]); 4], Look::Noise(NOISE));
    }

    /// A round glow over a box: full colour in the middle, nothing at the
    /// edge.
    pub fn glow(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if w <= 0.0 || h <= 0.0 || color.0[3] == 0 {
            return;
        }
        if let Some(t) = self.round() {
            self.bind(t.texture);
            self.quad(x, y, w, h, [0.0, 0.0, 1.0, 1.0], [color; 4], Look::Noise(NOISE));
        }
    }

    /// The whole screen in one tone: `top` and `bottom` parts of it as the
    /// ground, all of it in the middle of the round glow over the box
    /// `glow`.
    pub fn tint(&mut self, tone: Color, top: f32, bottom: f32, glow: [f32; 4]) {
        let [x, y, w, h] = glow;
        if w <= 0.0 || h <= 0.0 || tone.0[3] == 0 {
            return;
        }
        if let Some(t) = self.round() {
            self.bind(t.texture);
            let (sw, sh) = self.screen;
            let uv = [-x / w, -y / h, (sw - x) / w, (sh - y) / h];
            self.quad(0.0, 0.0, sw, sh, uv, [tone; 4], Look::Tint { top, bottom });
        }
    }

    /// The round glow's picture: opaque in the middle, nothing at the edge
    /// and beyond.
    fn round(&mut self) -> Option<ImageTexture> {
        if self.round_glow.is_none() {
            const N: usize = 96;
            let mut rgba = Vec::with_capacity(N * N * 4);
            for j in 0..N {
                for i in 0..N {
                    let at = |v: usize| (v as f32 + 0.5) / N as f32 * 2.0 - 1.0;
                    let t = (1.0 - at(i).hypot(at(j))).clamp(0.0, 1.0);
                    rgba.extend_from_slice(&[255, 255, 255, (t * t * (3.0 - 2.0 * t) * 255.0).round() as u8]);
                }
            }
            self.round_glow = self.create_image(N as u32, N as u32, &rgba);
        }
        self.round_glow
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

    /// A texture without contents, to be filled with [`Gfx::update_rows`].
    pub fn empty_image(&mut self, width: u32, height: u32) -> Option<ImageTexture> {
        self.flush();
        let gl = &self.gl;
        let texture = unsafe { gl.create_texture().ok()? };
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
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
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_texture(glow::TEXTURE_2D, Some(self.bound));
        }
        let image = ImageTexture { texture, width, height };
        self.image_bytes += image.bytes();
        Some(image)
    }

    /// Fills `rows` rows of an image texture from row `from` on.
    pub fn update_rows(&mut self, image: &ImageTexture, from: u32, rows: u32, rgba: &[u8]) {
        if rgba.len() < image.width as usize * rows as usize * 4 || from + rows > image.height {
            return;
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
                from as i32,
                image.width as i32,
                rows as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(rgba)),
            );
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.bound));
        }
        self.uploads += 1;
        self.upload_bytes += rgba.len();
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

    /// Rectangle outline of thickness `t`, drawn inside the bounds.
    pub fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, color: Color) {
        self.rect(x, y, w, t, color);
        self.rect(x, y + h - t, w, t, color);
        self.rect(x, y + t, t, h - 2.0 * t, color);
        self.rect(x + w - t, y + t, t, h - 2.0 * t, color);
    }

    /// Quad with atlas texels `uv` = [u0, v0, u1, v1] in atlas pixels.
    pub fn atlas_quad(&mut self, x: f32, y: f32, w: f32, h: f32, texels: [i32; 4], color: Color) {
        let (texture, top, w0, h0) = self.atlas_of(texels[1]);
        self.bind(texture);
        let (w0, h0) = (w0 as f32, h0 as f32);
        let v = |row: i32| (row - top) as f32 / h0;
        let uv = [texels[0] as f32 / w0, v(texels[1]), texels[2] as f32 / w0, v(texels[3])];
        let Some(line) = self.line else {
            return self.quad(x, y, w, h, uv, [color; 4], Look::Plain);
        };
        let x = x - line.part;
        let at = |x: f32| {
            let share = ((x - line.from).min(line.to - x) / line.edge.max(1.0)).clamp(0.0, 1.0);
            color.with_alpha((color.0[3] as f32 * share).round() as u8)
        };
        let (left, right) = (at(x), at(x + w));
        self.quad(x, y, w, h, uv, [left, right, right, left], Look::Plain);
    }

    /// `colors` are the corners', clockwise from the top left.
    #[allow(clippy::too_many_arguments)]
    fn quad(&mut self, x: f32, y: f32, w: f32, h: f32, uv: [f32; 4], colors: [Color; 4], look: Look) {
        let mut c = colors.map(|c| c.0);
        if self.alpha < 1.0 {
            let a = self.alpha.clamp(0.0, 1.0);
            for c in &mut c {
                c[3] = (c[3] as f32 * a).round() as u8;
            }
        }
        if c.iter().all(|c| c[3] == 0) {
            // A layer on its way that cannot be seen costs the GPU nothing.
            return;
        }
        let shader = match look {
            Look::Plain | Look::Rounded { .. } | Look::Within { .. } => Shader::Shapes,
            Look::Noise(_) => Shader::Noisy,
            Look::Soft { .. } => Shader::Picture,
            Look::Tint { .. } => Shader::Tint,
        };
        if shader != self.shader || self.vertices.len() + 4 > MAX_QUADS * 4 {
            self.flush();
            if shader != self.shader {
                self.use_shader(shader);
            }
        }
        let (mut x, mut y, mut w, mut h) = (x + self.shift_x, y + self.shift_y, w, h);
        let mut look = look;
        if let Some((k, px, py)) = self.zoom {
            (x, y, w, h) = (px + (x - px) * k, py + (y - py) * k, w * k, h * k);
            look = match look {
                Look::Rounded { radius, border } => Look::Rounded { radius: radius * k, border: border * k },
                other => other,
            };
        }
        let [u0, v0, u1, v1] = uv;
        let (mut hw, mut hh) = (w / 2.0, h / 2.0);
        // Rounded shapes: the place relative to the centre; soft pictures:
        // the share of the way from the left and from the bottom edge.
        let mut corners = [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)];
        // A shape between two pixels needs the pixels its edge only
        // touches: a moving frame would tremble without them.
        let (mut x, mut y, mut w, mut h) = (x, y, w, h);
        let [mut u0, mut v0, mut u1, mut v1] = [u0, v0, u1, v1];
        if matches!(look, Look::Rounded { .. })
            && [x, y, w, h].iter().any(|v| (v - v.round()).abs() > 0.01)
            && w > 0.0
            && h > 0.0
        {
            let (du, dv) = ((u1 - u0) / w, (v1 - v0) / h);
            (x, y, w, h) = (x - 1.0, y - 1.0, w + 2.0, h + 2.0);
            (u0, v0, u1, v1) = (u0 - du, v0 - dv, u1 + du, v1 + dv);
            corners = corners.map(|(cx, cy): (f32, f32)| (cx + cx.signum(), cy + cy.signum()));
        }
        let (radius, border) = match look {
            Look::Plain => (-1.0, 0.0),
            Look::Rounded { radius, border } => (radius, border),
            Look::Soft { left, bottom } => {
                corners = [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)];
                // A side that does not dissolve is opaque from its edge.
                (hw, hh) = (left.max(1e-4), bottom.max(1e-4));
                (-2.0, 0.0)
            }
            Look::Noise(amount) => (-3.0, amount),
            Look::Tint { top, bottom } => {
                corners = [(top, 0.0), (top, 0.0), (bottom, 0.0), (bottom, 0.0)];
                (-4.0, NOISE)
            }
            Look::Within { whole: [bx, by, bw, bh], radius } => {
                let (cx, cy) = (bx + self.shift_x + bw / 2.0, by + self.shift_y + bh / 2.0);
                corners = [(x - cx, y - cy), (x + w - cx, y - cy), (x + w - cx, y + h - cy), (x - cx, y + h - cy)];
                (hw, hh) = (bw / 2.0, bh / 2.0);
                (radius.min(hw).min(hh), 0.0)
            }
        };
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
            vertex(x, y, u0, v0, c[0], corners[0].0, corners[0].1),
            vertex(x + w, y, u1, v0, c[1], corners[1].0, corners[1].1),
            vertex(x + w, y + h, u1, v1, c[2], corners[2].0, corners[2].1),
            vertex(x, y + h, u0, v1, c[3], corners[3].0, corners[3].1),
        ]);
        self.quads += 1;
        self.painted += self.visible(x, y, w, h);
    }

    /// The pixels of a box that are on the screen and inside the clip.
    fn visible(&self, x: f32, y: f32, w: f32, h: f32) -> f32 {
        let (mut x0, mut y0, mut x1, mut y1) = (0.0, 0.0, self.screen.0, self.screen.1);
        if let Some((cx, cy, cw, ch)) = self.clip {
            (x0, y0) = (cx as f32, cy as f32);
            (x1, y1) = (x0 + cw as f32, y0 + ch as f32);
        }
        ((x + w).min(x1) - x.max(x0)).max(0.0) * ((y + h).min(y1) - y.max(y0)).max(0.0)
    }

    /// How many times over the screen has been painted in this frame.
    pub fn overdraw(&self) -> f32 {
        self.painted / (self.screen.0 * self.screen.1)
    }

    /// The atlas a row belongs to: its texture, first row and size.
    fn atlas_of(&self, row: i32) -> (glow::Texture, i32, i32, i32) {
        if row < ATLAS_H { (self.atlas, 0, ATLAS_W, ATLAS_H) } else { (self.late, ATLAS_H, LATE_W, LATE_H) }
    }

    /// Copies RGBA pixels into the atlas. Quads queued before this call never
    /// reference a freshly allocated region, so no flush is needed.
    pub fn upload_atlas(&mut self, x: i32, y: i32, w: i32, h: i32, rgba: &[u8]) {
        if w <= 0 || h <= 0 {
            return;
        }
        let (texture, top, ..) = self.atlas_of(y);
        self.bind(texture);
        unsafe {
            self.gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                x,
                y - top,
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
        self.mark = fingerprint(self.mark, as_bytes(&self.vertices));
        let state = (self.bound.0.get(), self.shader as u32, self.clip, self.edge.map(f32::to_bits));
        self.mark = fingerprint(self.mark, as_bytes(&[state.0, state.1]));
        self.mark = fingerprint(self.mark, as_bytes(&state.3));
        if let Some((x, y, w, h)) = state.2 {
            self.mark = fingerprint(self.mark, as_bytes(&[x, y, w, h]));
        }
        let started = std::time::Instant::now();
        unsafe {
            self.gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, as_bytes(&self.vertices), glow::STREAM_DRAW);
            self.gl.draw_elements(glow::TRIANGLES, (quads * 6) as i32, glow::UNSIGNED_SHORT, 0);
        }
        self.driver_time += started.elapsed();
        self.draw_calls += 1;
        self.vertices.clear();
    }

    pub fn end(&mut self) {
        self.flush();
        self.same = if self.mark == self.last_mark { self.same.saturating_add(1) } else { 0 };
        self.last_mark = self.mark;
    }

    /// How many frames in a row have shown the same picture.
    pub fn same_frames(&self) -> u32 {
        self.same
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
        ((ATLAS_W * ATLAS_H + LATE_W * LATE_H) * 4) as usize + self.image_bytes
    }

    pub fn destroy(&self) {
        unsafe {
            self.gl.delete_texture(self.atlas);
            self.gl.delete_texture(self.late);
            self.gl.delete_buffer(self.vbo);
            self.gl.delete_buffer(self.ibo);
            for p in &self.programs {
                self.gl.delete_program(p.program);
            }
        }
    }
}

/// `bytes` folded into `mark`, eight at a time.
fn fingerprint(mark: u64, bytes: &[u8]) -> u64 {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut h = mark ^ (bytes.len() as u64).wrapping_mul(K);
    let words = bytes.chunks_exact(8);
    let mut rest = [0u8; 8];
    rest[..words.remainder().len()].copy_from_slice(words.remainder());
    for w in words.map(|w| u64::from_le_bytes(w.try_into().unwrap())).chain([u64::from_le_bytes(rest)]) {
        h = (h.rotate_left(23) ^ w).wrapping_mul(K);
    }
    h
}

fn as_bytes<T: Copy>(items: &[T]) -> &[u8] {
    // Only used for plain `repr(C)` vertex and index data without padding.
    unsafe { std::slice::from_raw_parts(items.as_ptr().cast(), std::mem::size_of_val(items)) }
}

unsafe fn link_program(gl: &glow::Context, main: &str) -> Result<Program, String> {
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        let mut fragment = format!("{FRAGMENT_HEAD}{main}");
        // Test builds: in half precision, as the smallest TVs of webOS 4 (a
        // Mali-4xx) run every fragment program.
        if cfg!(feature = "test-channel") && std::env::var_os("KPUPPY_HALF_FLOATS").is_some() {
            fragment = fragment.replace("GL_FRAGMENT_PRECISION_HIGH", "NOT_ON_THIS_TV");
        }
        for (kind, source) in [(glow::VERTEX_SHADER, VERTEX_SHADER), (glow::FRAGMENT_SHADER, &fragment)] {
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
        gl.use_program(Some(program));
        if let Some(texture) = gl.get_uniform_location(program, "u_tex") {
            gl.uniform_1_i32(Some(&texture), 0);
        }
        let u_screen = gl.get_uniform_location(program, "u_screen");
        let u_edge = gl.get_uniform_location(program, "u_edge");
        // Nothing is set yet: values no screen has.
        Ok(Program { program, u_screen, u_edge, screen: (0.0, 0.0), edge: [f32::MAX; 4] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_tells_one_picture_from_another() {
        let of = |parts: &[&[u8]]| parts.iter().fold(0, |m, p| fingerprint(m, p));
        let picture: Vec<u8> = (0..=255).collect();
        assert_eq!(of(&[&picture]), of(&[&picture]));
        for i in 0..picture.len() {
            let mut other = picture.clone();
            other[i] ^= 1;
            assert_ne!(of(&[&picture]), of(&[&other]), "byte {i}");
        }
        assert_ne!(of(&[&picture[..9]]), of(&[&picture[..10]]));
        assert_ne!(of(&[b"one", b"two"]), of(&[b"two", b"one"]));
        assert_ne!(of(&[&[0; 8]]), of(&[&[0; 16]]));
    }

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
