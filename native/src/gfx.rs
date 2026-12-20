//! OpenGL ES 2.0 batch renderer: solid rectangles and glyphs from one RGBA
//! atlas, drawn with a single shader and as few draw calls as possible.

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
}

const VERTEX_SHADER: &str = r#"
attribute vec2 a_pos;
attribute vec2 a_uv;
attribute vec4 a_color;
uniform vec2 u_screen;
varying vec2 v_uv;
varying vec4 v_color;
void main() {
    v_uv = a_uv;
    v_color = a_color;
    gl_Position = vec4(a_pos.x * 2.0 / u_screen.x - 1.0, 1.0 - a_pos.y * 2.0 / u_screen.y, 0.0, 1.0);
}
"#;

const FRAGMENT_SHADER: &str = r#"
precision mediump float;
uniform sampler2D u_tex;
varying vec2 v_uv;
varying vec4 v_color;
void main() {
    gl_FragColor = vec4(v_color.rgb, v_color.a * texture2D(u_tex, v_uv).a);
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
    /// Draw calls issued in the current frame.
    pub draw_calls: u32,
    /// Quads issued in the current frame.
    pub quads: u32,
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
                draw_calls: 0,
                quads: 0,
            })
        }
    }

    /// Starts a frame: sets the viewport and state, clears to `clear`.
    pub fn begin(&mut self, width: i32, height: i32, clear: Color) {
        self.screen = (width.max(1) as f32, height.max(1) as f32);
        self.draw_calls = 0;
        self.quads = 0;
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
            let [r, g, b, _] = clear.0;
            gl.clear_color(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.use_program(Some(self.program));
            gl.uniform_2_f32(self.u_screen.as_ref(), self.screen.0, self.screen.1);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ibo));
            let stride = std::mem::size_of::<Vertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.enable_vertex_attrib_array(1);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 8);
            gl.vertex_attrib_pointer_f32(2, 4, glow::UNSIGNED_BYTE, true, stride, 16);
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if w <= 0.0 || h <= 0.0 || color.0[3] == 0 {
            return;
        }
        let (u, v) = self.white_uv;
        self.quad(x, y, w, h, [u, v, u, v], color);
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
        let s = ATLAS_SIZE as f32;
        let uv = [texels[0] as f32 / s, texels[1] as f32 / s, texels[2] as f32 / s, texels[3] as f32 / s];
        self.quad(x, y, w, h, uv, color);
    }

    fn quad(&mut self, x: f32, y: f32, w: f32, h: f32, uv: [f32; 4], color: Color) {
        if self.vertices.len() + 4 > MAX_QUADS * 4 {
            self.flush();
        }
        let [u0, v0, u1, v1] = uv;
        let rgba = color.0;
        self.vertices.extend_from_slice(&[
            Vertex { x, y, u: u0, v: v0, rgba },
            Vertex { x: x + w, y, u: u1, v: v0, rgba },
            Vertex { x: x + w, y: y + h, u: u1, v: v1, rgba },
            Vertex { x, y: y + h, u: u0, v: v1, rgba },
        ]);
        self.quads += 1;
    }

    /// Copies RGBA pixels into the atlas. Quads queued before this call never
    /// reference a freshly allocated region, so no flush is needed.
    pub fn upload_atlas(&mut self, x: i32, y: i32, w: i32, h: i32, rgba: &[u8]) {
        if w <= 0 || h <= 0 {
            return;
        }
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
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

    /// Bytes of GPU memory in textures (the glyph atlas).
    pub fn texture_bytes(&self) -> usize {
        (ATLAS_SIZE * ATLAS_SIZE * 4) as usize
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
        assert_eq!(std::mem::size_of::<Vertex>(), 20);
        assert_eq!(std::mem::offset_of!(Vertex, rgba), 16);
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
