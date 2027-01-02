//! Drawing a posed model with OpenGL from inside an egui paint callback.
//!
//! The model is rendered into an offscreen, multisampled framebuffer with a toon shader that
//! follows the MToon specification, then composited onto egui's framebuffer together with its
//! floor reflection. Colors are premultiplied by alpha everywhere, as egui expects, so the
//! background stays transparent where the model is not.
//!
//! GPU resources belong to the OpenGL context they were made in. A renderer is created per
//! context and never touches OpenGL when dropped; call [`Renderer::destroy`] while the context
//! is still current to free them early.

use crate::language::tr;
use super::material::{AlphaMode, Material, OutlineMode};
use super::model::Model;
use super::performer::Frame;
use egui_glow::glow::{self, HasContext};
use glam::{Mat4, Vec2, Vec3};
use nih_plug_egui::egui::{self, pos2, PaintCallbackInfo, Rect};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// How much of the model's height is shown above its head, for raised arms.
const HEADROOM: f32 = 0.3;
/// Room below the feet, so the soles are not cut off.
const FOOTROOM: f32 = 0.04;
/// Width of the model's box relative to its height.
const ASPECT: f32 = 0.8;
/// How far arms, hair and accessories may reach out of the model's box and still be drawn (as
/// far as the space around it allows): a fraction of its width to each side, and of its height
/// above it.
const REACH: (f32, f32) = (0.75, 0.25);
const FIELD_OF_VIEW: f32 = 20.0;
const MAX_SAMPLES: i32 = 4;
const MAX_TARGET_SIDE: i32 = 2048;
/// Pixel art renders at this fraction of the resolution.
const PIXEL_ART_SCALE: f32 = 0.25;
/// Joint matrices per row of a joint texture.
const JOINTS_PER_ROW: usize = 64;

/// Light from the viewer's upper left, slightly warm, with a cool sky and a dim floor.
const LIGHT_DIRECTION: Vec3 = Vec3::new(-0.35, 0.6, 0.72);
const LIGHT_COLOR: Vec3 = Vec3::new(0.92, 0.91, 0.88);
const SKY_COLOR: Vec3 = Vec3::new(0.34, 0.35, 0.4);
const GROUND_COLOR: Vec3 = Vec3::new(0.2, 0.19, 0.19);
/// How bright the main light and the sky and floor stay while spotlights shine.
const SPOTLIT_KEY: f32 = 0.35;
const SPOTLIT_AMBIENT: f32 = 0.55;

/// How the rendered image relates to the model.
#[derive(Debug, Clone, Copy)]
pub struct Framing {
    /// Width over height of the image.
    pub aspect: f32,
    /// Where the floor is, as a fraction of the image height from the top.
    pub floor: f32,
    /// How much of the image height the model takes.
    pub figure: f32,
}

pub fn framing() -> Framing {
    Framing {
        aspect: ASPECT,
        floor: (1.0 + HEADROOM) / (1.0 + HEADROOM + FOOTROOM),
        figure: 1.0 / (1.0 + HEADROOM + FOOTROOM),
    }
}

/// Where the model goes on screen, in points.
#[derive(Debug, Clone, Copy)]
pub struct Placement {
    /// The picture's box: the model's own, or for a prop, the box of the dancer it stands with.
    pub body: Rect,
    /// The floor reflection: where it goes, how much of the image height it mirrors, and how
    /// strong it is at the top.
    pub reflection: Option<(Rect, f32, f32)>,
    pub mirror: bool,
    pub pixel_art: bool,
    pub spotlights: Spotlights,
    /// For a prop drawn into a dancer's picture: the dancer's height in the prop's units, which
    /// the camera frames instead of the prop.
    pub framed_height: Option<f32>,
    /// Where to draw instead of around `body`: the part of the picture a prop covers.
    pub canvas: Option<Rect>,
    /// The color light strips shine in, linear, instead of their own.
    pub glow: Option<Vec3>,
}

impl Placement {
    pub fn new(body: Rect) -> Self {
        Self {
            body,
            reflection: None,
            mirror: false,
            pixel_art: false,
            spotlights: Spotlights::default(),
            framed_height: None,
            canvas: None,
            glow: None,
        }
    }

    /// Where the model is drawn on screen, unless nothing of it can be seen.
    fn visible_canvas(&self, info: &PaintCallbackInfo) -> Option<Rect> {
        let visible = info.clip_rect.intersect(info.viewport);
        let canvas = match self.canvas {
            Some(canvas) => canvas.intersect(visible),
            None => canvas(self.body, visible),
        };
        (canvas.width() >= 1.0 && canvas.height() >= 1.0).then_some(canvas)
    }
}

/// The pixels, of `count` in a row, no further than `reach` from `at`, both as fractions of the
/// whole row.
pub fn pixels_around(at: f32, reach: f32, count: usize) -> Range<usize> {
    let end = count as f32;
    let first = ((at - reach) * end).floor().clamp(0.0, end);
    let last = ((at + reach) * end).floor().clamp(-1.0, end - 1.0);
    first as usize..(last + 1.0) as usize
}

/// The most spotlights a model is lit by.
pub const MAX_SPOTLIGHTS: usize = 4;

/// Colored stage spotlights: up to four lamps, each with where it hangs and the direction it
/// shines in (in units of the dancer's height, standing at the origin: x to the viewer's right,
/// y up, z toward the viewer) and its color, linear, where 1 is as bright as the main light.
/// Their beams are cones that fade out between two angles from their middle.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spotlights {
    pub count: usize,
    pub positions: [Vec3; MAX_SPOTLIGHTS],
    pub directions: [Vec3; MAX_SPOTLIGHTS],
    pub colors: [Vec3; MAX_SPOTLIGHTS],
    /// The cosines of the angles from a beam's middle where its light ends, and where it is at
    /// full strength.
    pub cone: (f32, f32),
}

impl Spotlights {
    /// The same lights, coming from the other side, for a mirrored picture.
    fn mirrored(mut self) -> Self {
        for vector in self.positions.iter_mut().chain(&mut self.directions) {
            vector.x = -vector.x;
        }
        self
    }
}

pub struct Renderer {
    model: Arc<Model>,
    gpu: Option<Gpu>,
    error: Option<String>,
}

impl Renderer {
    pub fn new(model: Arc<Model>) -> Self {
        Self {
            model,
            gpu: None,
            error: None,
        }
    }

    /// Why the model cannot be drawn, if it cannot.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Draws the model into the callback's area. Call it from an `egui_glow` paint callback.
    pub fn paint(&mut self, gl: &glow::Context, info: &PaintCallbackInfo, frame: &Frame, placement: &Placement) {
        let Some(canvas) = placement.visible_canvas(info) else {
            return;
        };
        let scale = if placement.pixel_art { PIXEL_ART_SCALE } else { 1.0 };
        let pixels = canvas.size() * info.pixels_per_point * scale;
        // Shrink both sides alike, so the image keeps its shape.
        let fit = (MAX_TARGET_SIDE as f32 / pixels.max_elem()).min(1.0);
        let width = ((pixels.x * fit).round() as i32).max(8);
        let height = ((pixels.y * fit).round() as i32).max(8);
        let samples = if placement.pixel_art { 1 } else { MAX_SAMPLES };
        let window = Window::of(placement.body, canvas);

        let spotlights = if placement.mirror { placement.spotlights.mirrored() } else { placement.spotlights };
        let view = View {
            height: placement.framed_height,
            spotlights,
            glow: placement.glow,
        };
        unsafe {
            // egui may be drawing into a framebuffer of its own; go back to it afterwards.
            let target = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let Some(texture) = self.render(gl, frame, width, height, samples, window, &view) else {
                gl.bind_framebuffer(glow::FRAMEBUFFER, target);
                return;
            };
            let gpu = self.gpu.as_ref().expect("render creates the GPU state");
            gl.bind_framebuffer(glow::FRAMEBUFFER, target);
            let viewport = info.viewport_in_pixels();
            gl.viewport(viewport.left_px, viewport.from_bottom_px, viewport.width_px, viewport.height_px);
            gl.enable(glow::SCISSOR_TEST);
            gpu.composite(gl, texture, info.viewport, canvas, placement);
            gpu.restore_state(gl);
        }
    }

    /// Whether the picture just painted shows the model at `point` on screen, or no further from
    /// it than `reach`, at least as opaque as `alpha`. Call it right after [`Renderer::paint`],
    /// with the same arguments.
    pub fn shows(
        &self,
        gl: &glow::Context,
        info: &PaintCallbackInfo,
        placement: &Placement,
        point: egui::Pos2,
        reach: f32,
        alpha: u8,
    ) -> bool {
        let Some(targets) = self.gpu.as_ref().and_then(|gpu| gpu.targets.as_ref()).filter(|_| self.error.is_none()) else {
            return false;
        };
        let Some(canvas) = placement.visible_canvas(info) else {
            return false;
        };
        let across = (point.x - canvas.left()) / canvas.width();
        let across = if placement.mirror { 1.0 - across } else { across };
        // OpenGL counts rows from the bottom.
        let up = (canvas.bottom() - point.y) / canvas.height();
        let columns = pixels_around(across, reach / canvas.width(), targets.width as usize);
        let rows = pixels_around(up, reach / canvas.height(), targets.height as usize);
        if columns.is_empty() || rows.is_empty() {
            return false;
        }
        let mut pixels = vec![0u8; columns.len() * rows.len() * 4];
        unsafe {
            let bound = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(targets.resolve_framebuffer));
            gl.read_pixels(
                columns.start as i32,
                rows.start as i32,
                columns.len() as i32,
                rows.len() as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, bound);
        }
        pixels.chunks_exact(4).any(|pixel| pixel[3] >= alpha)
    }

    /// Renders the model into an offscreen image of `width` × `height` pixels and returns its
    /// pixels (RGBA, premultiplied, bottom row first). For tests and snapshots.
    #[cfg(test)]
    pub fn render_to_pixels(
        &mut self,
        gl: &glow::Context,
        frame: &Frame,
        width: i32,
        height: i32,
        spotlights: &Spotlights,
    ) -> Option<Vec<u8>> {
        let view = View {
            height: None,
            spotlights: *spotlights,
            glow: None,
        };
        unsafe {
            self.render(gl, frame, width, height, MAX_SAMPLES, Window::whole(width as f32 / height as f32), &view)?;
            let targets = self.gpu.as_ref()?.targets.as_ref()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(targets.resolve_framebuffer));
            let mut pixels = vec![0; (width * height * 4) as usize];
            gl.read_pixels(0, 0, width, height, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut pixels)));
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            Some(pixels)
        }
    }

    /// Renders into the offscreen target and returns the resolved texture.
    #[allow(clippy::too_many_arguments)]
    unsafe fn render(
        &mut self,
        gl: &glow::Context,
        frame: &Frame,
        width: i32,
        height: i32,
        samples: i32,
        window: Window,
        view: &View,
    ) -> Option<glow::Texture> {
        if self.error.is_some() {
            return None;
        }
        if self.gpu.is_none() {
            match Gpu::new(gl, &self.model) {
                Ok(gpu) => self.gpu = Some(gpu),
                Err(err) => {
                    self.error = Some(err);
                    return None;
                }
            }
        }
        let gpu = self.gpu.as_mut()?;
        if let Err(err) = gpu.ensure_targets(gl, width, height, samples) {
            self.error = Some(err);
            return None;
        }
        gpu.upload_frame(gl, &self.model, frame);
        gpu.draw_model(gl, &self.model, width, height, window, view);
        gpu.targets.as_ref().map(|targets| targets.resolve_texture)
    }

    /// Frees the GPU resources. The context they were made in must be current.
    pub fn destroy(&mut self, gl: &glow::Context) {
        if let Some(gpu) = self.gpu.take() {
            unsafe { gpu.destroy(gl) };
        }
    }
}

/// How to light and frame one drawing.
struct View {
    /// The height the camera frames, when it is not the model's own.
    height: Option<f32>,
    spotlights: Spotlights,
    glow: Option<Vec3>,
}

/// The part of the picture an offscreen image shows, in the normalized device coordinates of
/// the model's box (which spans -1 to 1 both ways).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Window {
    center: Vec2,
    half_size: Vec2,
    /// Width over height of the model's box.
    aspect: f32,
}

impl Window {
    /// Exactly the model's box.
    #[cfg(test)]
    fn whole(aspect: f32) -> Self {
        Self {
            center: Vec2::ZERO,
            half_size: Vec2::ONE,
            aspect,
        }
    }

    /// `canvas` around the model's box `body`, both on screen.
    fn of(body: Rect, canvas: Rect) -> Self {
        let half = body.size() / 2.0;
        let x = |value: f32| (value - body.center().x) / half.x;
        let y = |value: f32| (body.center().y - value) / half.y;
        let (left, right, top, bottom) = (x(canvas.left()), x(canvas.right()), y(canvas.top()), y(canvas.bottom()));
        Self {
            center: Vec2::new(left + right, top + bottom) / 2.0,
            half_size: Vec2::new(right - left, top - bottom) / 2.0,
            aspect: body.aspect_ratio(),
        }
    }
}

/// The area to draw the model in: its box, widened by [`REACH`] as far as `visible` allows.
/// It grows the same amount to both sides, so mirroring keeps the model in place.
fn canvas(body: Rect, visible: Rect) -> Rect {
    let side = (body.width() * REACH.0)
        .min(body.left() - visible.left())
        .min(visible.right() - body.right())
        .max(0.0);
    let up = (body.height() * REACH.1).min(body.top() - visible.top()).max(0.0);
    Rect::from_min_max(pos2(body.left() - side, body.top() - up), body.right_bottom() + egui::vec2(side, 0.0))
}

struct Program {
    program: glow::Program,
    uniforms: HashMap<&'static str, glow::UniformLocation>,
}

impl Program {
    unsafe fn new(
        gl: &glow::Context,
        vertex: &str,
        fragment: &str,
        attributes: &[&str],
        uniforms: &[&'static str],
    ) -> Result<Self, String> {
        let header = if gl.version().is_embedded {
            "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n"
        } else {
            "#version 150\n"
        };
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, source) in [(glow::VERTEX_SHADER, vertex), (glow::FRAGMENT_SHADER, fragment)] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &format!("{header}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let log = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                gl.delete_program(program);
                return Err(tr!("The 3D shader did not compile: {log}", log));
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        for (index, name) in attributes.iter().enumerate() {
            gl.bind_attrib_location(program, index as u32, name);
        }
        gl.link_program(program);
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(tr!("The 3D shader did not link: {log}", log));
        }
        let uniforms = uniforms
            .iter()
            .filter_map(|&name| Some((name, gl.get_uniform_location(program, name)?)))
            .collect();
        Ok(Self { program, uniforms })
    }

    fn get(&self, name: &str) -> Option<&glow::UniformLocation> {
        self.uniforms.get(name)
    }
}

const MODEL_VERTEX: &str = r#"
in vec3 a_position;
in vec3 a_normal;
in vec2 a_uv;
in vec4 a_joints;
in vec4 a_weights;

uniform sampler2D u_joints;
uniform mat4 u_view_projection;
uniform vec4 u_uv_transform;
uniform int u_outline;
uniform int u_outline_mode;
uniform float u_outline_width;
uniform sampler2D u_outline_texture;
uniform float u_aspect;
// Where the drawing lies in the box's normalized device coordinates: its center, then one over
// its half-size.
uniform vec4 u_window;

out vec3 v_position;
out vec3 v_normal;
out vec2 v_uv;

mat4 joint(float index) {
    int i = int(index + 0.5);
    int x = (i % 64) * 4;
    int y = i / 64;
    return mat4(
        texelFetch(u_joints, ivec2(x, y), 0),
        texelFetch(u_joints, ivec2(x + 1, y), 0),
        texelFetch(u_joints, ivec2(x + 2, y), 0),
        texelFetch(u_joints, ivec2(x + 3, y), 0));
}

void main() {
    mat4 skin = a_weights.x * joint(a_joints.x) + a_weights.y * joint(a_joints.y)
        + a_weights.z * joint(a_joints.z) + a_weights.w * joint(a_joints.w);
    vec4 world = skin * vec4(a_position, 1.0);
    vec3 normal = normalize(mat3(skin) * a_normal);
    v_uv = a_uv * u_uv_transform.zw + u_uv_transform.xy;

    vec4 clip;
    if (u_outline == 1) {
        float width = u_outline_width * textureLod(u_outline_texture, v_uv, 0.0).g;
        if (u_outline_mode == 1) {
            world.xyz += normal * width;
            clip = u_view_projection * world;
        } else {
            clip = u_view_projection * world;
            vec2 direction = (u_view_projection * vec4(normal, 0.0)).xy;
            if (dot(direction, direction) > 0.0) {
                direction = normalize(direction);
            }
            direction.x /= u_aspect;
            clip.xy += direction * width * 2.0 * clip.w;
        }
    } else {
        clip = u_view_projection * world;
    }
    v_position = world.xyz;
    v_normal = normal;
    gl_Position = vec4((clip.xy - u_window.xy * clip.w) * u_window.zw, clip.zw);
}
"#;

const MODEL_FRAGMENT: &str = r#"
in vec3 v_position;
in vec3 v_normal;
in vec2 v_uv;

uniform vec4 u_base_color;
uniform sampler2D u_base_texture;
uniform vec3 u_shade_color;
uniform sampler2D u_shade_texture;
uniform sampler2D u_shift_texture;
uniform float u_shift_scale;
uniform vec2 u_shade_range;
uniform float u_gi_equalization;
uniform vec3 u_emissive;
uniform sampler2D u_emissive_texture;
uniform vec3 u_rim_color;
uniform float u_rim_power;
uniform float u_rim_lift;
uniform float u_rim_mix;
uniform sampler2D u_rim_texture;
uniform vec3 u_matcap_color;
uniform sampler2D u_matcap_texture;
uniform vec3 u_outline_color;
uniform float u_outline_mix;
uniform int u_unlit;
uniform int u_alpha_mode;
uniform float u_alpha_cutoff;
uniform int u_outline;

uniform vec3 u_light_direction;
uniform vec3 u_light_color;
uniform vec3 u_sky_color;
uniform vec3 u_ground_color;
uniform vec3 u_camera;
uniform int u_spot_count;
uniform vec3 u_spot_position[4];
uniform vec3 u_spot_direction[4];
uniform vec3 u_spot_color[4];
uniform vec2 u_spot_cone;

out vec4 out_color;

vec3 to_srgb(vec3 color) {
    color = clamp(color, 0.0, 1.0);
    return mix(color * 12.92, 1.055 * pow(color, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, color));
}

void main() {
    vec4 base = u_base_color * texture(u_base_texture, v_uv);
    if (u_alpha_mode == 1 && base.a < u_alpha_cutoff) {
        discard;
    }
    float alpha = u_alpha_mode == 2 ? base.a : 1.0;

    vec3 normal = normalize(v_normal);
    if (!gl_FrontFacing) {
        normal = -normal;
    }
    vec3 view = normalize(u_camera - v_position);

    vec3 color = base.rgb;
    if (u_unlit == 0) {
        float shading = dot(normal, u_light_direction) + texture(u_shift_texture, v_uv).r * u_shift_scale;
        shading = clamp((shading - u_shade_range.x) / max(u_shade_range.y - u_shade_range.x, 0.0001), 0.0, 1.0);
        vec3 shade = u_shade_color * texture(u_shade_texture, v_uv).rgb;
        vec3 direct = mix(shade, base.rgb, shading) * u_light_color;

        vec3 raw_gi = mix(u_ground_color, u_sky_color, 0.5 + 0.5 * normal.y);
        vec3 uniform_gi = 0.5 * (u_sky_color + u_ground_color);
        vec3 gi = mix(raw_gi, uniform_gi, u_gi_equalization);
        color = direct + gi * base.rgb;
        // Colored spotlights: cones of light with soft edges, and a soft toon edge where the
        // surface turns away.
        for (int i = 0; i < 4; i++) {
            if (i >= u_spot_count) {
                break;
            }
            vec3 ray = normalize(v_position - u_spot_position[i]);
            float cone = smoothstep(u_spot_cone.x, u_spot_cone.y, dot(ray, u_spot_direction[i]));
            color += base.rgb * u_spot_color[i] * cone * smoothstep(-0.05, 0.45, dot(normal, -ray));
        }

        vec3 view_x = normalize(vec3(view.z, 0.0, -view.x));
        vec3 view_y = cross(view, view_x);
        vec2 matcap_uv = vec2(dot(view_x, normal), dot(view_y, normal)) * 0.495 + 0.5;
        vec3 rim = u_matcap_color * texture(u_matcap_texture, matcap_uv).rgb;
        float parametric = pow(clamp(1.0 - dot(normal, view) + u_rim_lift, 0.0, 1.0), max(u_rim_power, 0.00001));
        rim += parametric * u_rim_color;
        rim *= texture(u_rim_texture, v_uv).rgb;
        rim *= mix(vec3(1.0), u_light_color + uniform_gi, u_rim_mix);
        color += rim;
        color += u_emissive * texture(u_emissive_texture, v_uv).rgb;
    }
    if (u_outline == 1) {
        color = u_outline_color * mix(vec3(1.0), color, u_outline_mix);
    }
    out_color = vec4(to_srgb(color) * alpha, alpha);
}
"#;

const COMPOSITE_VERTEX: &str = r#"
in vec2 a_position;
in vec2 a_uv;
in float a_alpha;
out vec2 v_uv;
out float v_alpha;
void main() {
    v_uv = a_uv;
    v_alpha = a_alpha;
    gl_Position = vec4(a_position, 0.0, 1.0);
}
"#;

const COMPOSITE_FRAGMENT: &str = r#"
in vec2 v_uv;
in float v_alpha;
uniform sampler2D u_texture;
out vec4 out_color;
void main() {
    out_color = texture(u_texture, v_uv) * v_alpha;
}
"#;

const MODEL_UNIFORMS: [&str; 41] = [
    "u_joints",
    "u_view_projection",
    "u_uv_transform",
    "u_outline",
    "u_outline_mode",
    "u_outline_width",
    "u_outline_texture",
    "u_aspect",
    "u_window",
    "u_base_color",
    "u_base_texture",
    "u_shade_color",
    "u_shade_texture",
    "u_shift_texture",
    "u_shift_scale",
    "u_shade_range",
    "u_gi_equalization",
    "u_emissive",
    "u_emissive_texture",
    "u_rim_color",
    "u_rim_power",
    "u_rim_lift",
    "u_rim_mix",
    "u_rim_texture",
    "u_matcap_color",
    "u_matcap_texture",
    "u_outline_color",
    "u_outline_mix",
    "u_unlit",
    "u_alpha_mode",
    "u_alpha_cutoff",
    "u_light_direction",
    "u_light_color",
    "u_sky_color",
    "u_ground_color",
    "u_camera",
    "u_spot_count",
    "u_spot_position",
    "u_spot_direction",
    "u_spot_color",
    "u_spot_cone",
];

/// Texture units, one per sampler.
const UNIT_JOINTS: u32 = 0;
const UNIT_BASE: u32 = 1;
const UNIT_SHADE: u32 = 2;
const UNIT_SHIFT: u32 = 3;
const UNIT_EMISSIVE: u32 = 4;
const UNIT_RIM: u32 = 5;
const UNIT_MATCAP: u32 = 6;
const UNIT_OUTLINE: u32 = 7;

struct GpuSet {
    vertex_array: glow::VertexArray,
    positions: glow::Buffer,
    attributes: glow::Buffer,
    /// The weights the positions buffer holds, for sets with morph targets.
    applied: Vec<f32>,
    /// The instance whose weights this set shows.
    instance: Option<usize>,
}

struct GpuPrimitive {
    indices: glow::Buffer,
    count: i32,
}

struct Targets {
    width: i32,
    height: i32,
    samples: i32,
    framebuffer: glow::Framebuffer,
    color: Option<glow::Renderbuffer>,
    depth: glow::Renderbuffer,
    resolve_framebuffer: glow::Framebuffer,
    resolve_texture: glow::Texture,
}

/// One draw: an instance's primitive.
#[derive(Clone, Copy)]
struct Draw {
    instance: usize,
    primitive: usize,
}

struct Gpu {
    model_program: Program,
    composite_program: Program,
    composite_array: glow::VertexArray,
    composite_buffer: glow::Buffer,
    white: glow::Texture,
    black: glow::Texture,
    textures: HashMap<(usize, bool), glow::Texture>,
    sets: Vec<GpuSet>,
    primitives: Vec<GpuPrimitive>,
    joints: Vec<glow::Texture>,
    opaque: Vec<Draw>,
    outlined: Vec<Draw>,
    transparent: Vec<Draw>,
    targets: Option<Targets>,
    max_samples: i32,
    scratch: Vec<f32>,
}

impl Gpu {
    unsafe fn new(gl: &glow::Context, model: &Model) -> Result<Self, String> {
        let version = gl.version();
        if version.major < 3 {
            return Err(tr!("Drawing 3D models needs OpenGL 3.2 or OpenGL ES 3.0").to_owned());
        }
        let model_program = Program::new(
            gl,
            MODEL_VERTEX,
            MODEL_FRAGMENT,
            &["a_position", "a_normal", "a_uv", "a_joints", "a_weights"],
            &MODEL_UNIFORMS,
        )?;
        let composite_program = Program::new(
            gl,
            COMPOSITE_VERTEX,
            COMPOSITE_FRAGMENT,
            &["a_position", "a_uv", "a_alpha"],
            &["u_texture"],
        )?;

        let composite_array = gl.create_vertex_array()?;
        let composite_buffer = gl.create_buffer()?;
        gl.bind_vertex_array(Some(composite_array));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(composite_buffer));
        gl.buffer_data_size(glow::ARRAY_BUFFER, 12 * 5 * 4, glow::DYNAMIC_DRAW);
        for (index, (size, offset)) in [(2, 0), (2, 8), (1, 16)].into_iter().enumerate() {
            gl.enable_vertex_attrib_array(index as u32);
            gl.vertex_attrib_pointer_f32(index as u32, size, glow::FLOAT, false, 20, offset);
        }

        let solid = |color: [u8; 4]| -> Result<glow::Texture, String> {
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                1,
                1,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&color)),
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            Ok(texture)
        };
        let white = solid([255; 4])?;
        let black = solid([0, 0, 0, 255])?;

        let mut gpu = Self {
            model_program,
            composite_program,
            composite_array,
            composite_buffer,
            white,
            black,
            textures: HashMap::new(),
            sets: Vec::new(),
            primitives: Vec::new(),
            joints: Vec::new(),
            opaque: Vec::new(),
            outlined: Vec::new(),
            transparent: Vec::new(),
            targets: None,
            max_samples: gl.get_parameter_i32(glow::MAX_SAMPLES).max(1),
            scratch: Vec::new(),
        };
        gpu.upload_model(gl, model)?;
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(gpu)
    }

    unsafe fn upload_model(&mut self, gl: &glow::Context, model: &Model) -> Result<(), String> {
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        for material in &model.materials {
            for (texture, srgb) in material.textures() {
                if self.textures.contains_key(&(texture, srgb)) {
                    continue;
                }
                let reference = &model.textures[texture];
                let Some(image) = reference.image.and_then(|image| model.images[image].as_ref()) else {
                    continue;
                };
                let handle = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(handle));
                let format = if srgb { glow::SRGB8_ALPHA8 } else { glow::RGBA8 };
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    format as i32,
                    image.width as i32,
                    image.height as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&image.pixels)),
                );
                gl.generate_mipmap(glow::TEXTURE_2D);
                let sampler = reference.sampler;
                let wrap = |mode: Option<u32>| match mode {
                    Some(glow::CLAMP_TO_EDGE) => glow::CLAMP_TO_EDGE,
                    Some(glow::MIRRORED_REPEAT) => glow::MIRRORED_REPEAT,
                    _ => glow::REPEAT,
                } as i32;
                let nearest = sampler.mag_filter == Some(glow::NEAREST);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap(sampler.wrap_s));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap(sampler.wrap_t));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    if nearest { glow::NEAREST } else { glow::LINEAR } as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    if nearest { glow::NEAREST_MIPMAP_NEAREST } else { glow::LINEAR_MIPMAP_LINEAR } as i32,
                );
                self.textures.insert((texture, srgb), handle);
            }
        }

        // The first instance drawing each vertex set decides its morph weights.
        let mut set_instance = vec![None; model.vertex_sets.len()];
        for (index, instance) in model.instances.iter().enumerate() {
            for &primitive in &instance.primitives {
                set_instance[model.primitives[primitive].vertex_set].get_or_insert(index);
            }
        }

        for (set, instance) in model.vertex_sets.iter().zip(set_instance) {
            let vertex_array = gl.create_vertex_array()?;
            gl.bind_vertex_array(Some(vertex_array));

            let positions = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(positions));
            let mut data = Vec::with_capacity(set.positions.len() * 24);
            for (position, normal) in set.positions.iter().zip(&set.normals) {
                for value in position.iter().chain(normal) {
                    data.extend_from_slice(&value.to_le_bytes());
                }
            }
            let usage = if set.targets.is_empty() { glow::STATIC_DRAW } else { glow::DYNAMIC_DRAW };
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &data, usage);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 24, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, 24, 12);

            let attributes = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(attributes));
            let mut data = Vec::with_capacity(set.positions.len() * 32);
            for ((uv, joints), weights) in set.uvs.iter().zip(&set.joints).zip(&set.weights) {
                for value in uv {
                    data.extend_from_slice(&value.to_le_bytes());
                }
                for joint in joints {
                    data.extend_from_slice(&joint.to_le_bytes());
                }
                for weight in weights {
                    data.extend_from_slice(&weight.to_le_bytes());
                }
            }
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &data, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, 32, 0);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 4, glow::UNSIGNED_SHORT, false, 32, 8);
            gl.enable_vertex_attrib_array(4);
            gl.vertex_attrib_pointer_f32(4, 4, glow::FLOAT, false, 32, 16);

            self.sets.push(GpuSet {
                vertex_array,
                positions,
                attributes,
                applied: vec![0.0; set.targets.len()],
                instance,
            });
        }
        gl.bind_vertex_array(None);

        for primitive in &model.primitives {
            let indices = gl.create_buffer()?;
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(indices));
            let data: Vec<u8> = primitive.indices.iter().flat_map(|index| index.to_le_bytes()).collect();
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &data, glow::STATIC_DRAW);
            self.primitives.push(GpuPrimitive {
                indices,
                count: primitive.indices.len() as i32,
            });
        }
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);

        for instance in &model.instances {
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            let rows = instance.joints.len().div_ceil(JOINTS_PER_ROW).max(1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA32F as i32,
                (JOINTS_PER_ROW * 4) as i32,
                rows as i32,
                0,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(None),
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            self.joints.push(texture);
        }

        // Draw order: opaque, then cutout, then transparent by render order.
        let mut draws: Vec<(Draw, &Material)> = Vec::new();
        for (instance_index, instance) in model.instances.iter().enumerate() {
            for &primitive in &instance.primitives {
                let material = &model.materials[model.primitives[primitive].material];
                draws.push((
                    Draw {
                        instance: instance_index,
                        primitive,
                    },
                    material,
                ));
            }
        }
        draws.sort_by_key(|(_, material)| match material.alpha_mode {
            AlphaMode::Opaque => (0, 0),
            AlphaMode::Mask => (1, 0),
            AlphaMode::Blend => (if material.z_write { 2 } else { 3 }, material.render_order),
        });
        for (draw, material) in draws {
            if material.is_transparent() {
                self.transparent.push(draw);
            } else {
                self.opaque.push(draw);
                if material.outline_mode != OutlineMode::None && material.outline_width > 0.0 {
                    self.outlined.push(draw);
                }
            }
        }
        Ok(())
    }

    unsafe fn ensure_targets(&mut self, gl: &glow::Context, width: i32, height: i32, samples: i32) -> Result<(), String> {
        let samples = samples.min(self.max_samples).max(1);
        if let Some(targets) = &self.targets {
            if (targets.width, targets.height, targets.samples) == (width, height, samples) {
                return Ok(());
            }
        }
        if let Some(targets) = self.targets.take() {
            targets.destroy(gl);
        }

        let resolve_texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(resolve_texture));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width,
            height,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        for parameter in [glow::TEXTURE_WRAP_S, glow::TEXTURE_WRAP_T] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, glow::CLAMP_TO_EDGE as i32);
        }
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        let resolve_framebuffer = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(resolve_framebuffer));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(resolve_texture), 0);

        let depth = gl.create_renderbuffer()?;
        gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
        let (framebuffer, color) = if samples > 1 {
            gl.renderbuffer_storage_multisample(glow::RENDERBUFFER, samples, glow::DEPTH_COMPONENT24, width, height);
            let color = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
            gl.renderbuffer_storage_multisample(glow::RENDERBUFFER, samples, glow::RGBA8, width, height);
            let framebuffer = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::RENDERBUFFER, Some(color));
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::RENDERBUFFER, Some(depth));
            (framebuffer, Some(color))
        } else {
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, width, height);
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::RENDERBUFFER, Some(depth));
            (resolve_framebuffer, None)
        };
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        gl.bind_renderbuffer(glow::RENDERBUFFER, None);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        let targets = Targets {
            width,
            height,
            samples,
            framebuffer,
            color,
            depth,
            resolve_framebuffer,
            resolve_texture,
        };
        if status != glow::FRAMEBUFFER_COMPLETE {
            targets.destroy(gl);
            return Err(tr!("Could not create a 3D drawing surface (status {status})", status = format!("{status:#x}")));
        }
        self.targets = Some(targets);
        Ok(())
    }

    /// Uploads the skinning matrices and, where weights changed, the morphed vertices.
    unsafe fn upload_frame(&mut self, gl: &glow::Context, model: &Model, frame: &Frame) {
        for (instance, texture) in self.joints.iter().enumerate() {
            let Some(matrices) = frame.joints.get(instance) else {
                continue;
            };
            let rows = matrices.len().div_ceil(JOINTS_PER_ROW).max(1);
            self.scratch.clear();
            self.scratch.resize(rows * JOINTS_PER_ROW * 16, 0.0);
            for (slot, matrix) in matrices.iter().enumerate() {
                self.scratch[slot * 16..slot * 16 + 16].copy_from_slice(&matrix.to_cols_array());
            }
            gl.bind_texture(glow::TEXTURE_2D, Some(*texture));
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                (JOINTS_PER_ROW * 4) as i32,
                rows as i32,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(Some(bytes_of(&self.scratch))),
            );
        }

        for (gpu_set, set) in self.sets.iter_mut().zip(&model.vertex_sets) {
            if set.targets.is_empty() {
                continue;
            }
            let Some(weights) = gpu_set.instance.and_then(|instance| frame.weights.get(instance)) else {
                continue;
            };
            let changed = (0..set.targets.len()).any(|target| {
                let weight = weights.get(target).copied().unwrap_or(0.0);
                (weight - gpu_set.applied[target]).abs() > 1e-4
            });
            if !changed {
                continue;
            }
            let mut positions: Vec<[f32; 3]> = set.positions.clone();
            let mut normals: Vec<[f32; 3]> = set.normals.clone();
            for (target_index, target) in set.targets.iter().enumerate() {
                let weight = weights.get(target_index).copied().unwrap_or(0.0);
                gpu_set.applied[target_index] = weight;
                if weight.abs() < 1e-4 {
                    continue;
                }
                for ((&vertex, delta_position), delta_normal) in
                    target.indices.iter().zip(&target.positions).zip(&target.normals)
                {
                    let vertex = vertex as usize;
                    for axis in 0..3 {
                        positions[vertex][axis] += delta_position[axis] * weight;
                        normals[vertex][axis] += delta_normal[axis] * weight;
                    }
                }
            }
            self.scratch.clear();
            for (position, normal) in positions.iter().zip(&normals) {
                self.scratch.extend_from_slice(position);
                self.scratch.extend_from_slice(normal);
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(gpu_set.positions));
            gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytes_of(&self.scratch));
        }
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
    }

    unsafe fn draw_model(&self, gl: &glow::Context, model: &Model, width: i32, height: i32, window: Window, view: &View) {
        let Some(targets) = &self.targets else {
            return;
        };
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(targets.framebuffer));
        gl.viewport(0, 0, width, height);
        gl.disable(glow::SCISSOR_TEST);
        gl.color_mask(true, true, true, true);
        gl.depth_mask(true);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear_depth_f32(1.0);
        gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        gl.enable(glow::DEPTH_TEST);
        gl.depth_func(glow::LEQUAL);
        gl.enable(glow::BLEND);
        gl.blend_equation(glow::FUNC_ADD);
        gl.blend_func_separate(glow::ONE, glow::ONE_MINUS_SRC_ALPHA, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);

        let program = &self.model_program;
        gl.use_program(Some(program.program));
        let framed = view.height.unwrap_or_else(|| model.bounds.1.y.max(0.3));
        let width_framed = if view.height.is_some() { framed } else { model.bounds.1.x - model.bounds.0.x };
        let (view_projection, camera) = camera(framed, width_framed, window.aspect);
        gl.uniform_matrix_4_f32_slice(program.get("u_view_projection"), false, &view_projection.to_cols_array());
        let (center, scale) = (window.center, window.half_size.recip());
        gl.uniform_4_f32(program.get("u_window"), center.x, center.y, scale.x, scale.y);
        gl.uniform_3_f32(program.get("u_camera"), camera.x, camera.y, camera.z);
        let light = LIGHT_DIRECTION.normalize();
        let spotlights = &view.spotlights;
        let count = spotlights.count.min(MAX_SPOTLIGHTS);
        // As on a stage, the other lights go down while spotlights shine.
        let (key, ambient) = if count > 0 { (SPOTLIT_KEY, SPOTLIT_AMBIENT) } else { (1.0, 1.0) };
        let [light_color, sky, ground] = [LIGHT_COLOR * key, SKY_COLOR * ambient, GROUND_COLOR * ambient];
        gl.uniform_3_f32(program.get("u_light_direction"), light.x, light.y, light.z);
        gl.uniform_3_f32(program.get("u_light_color"), light_color.x, light_color.y, light_color.z);
        gl.uniform_3_f32(program.get("u_sky_color"), sky.x, sky.y, sky.z);
        gl.uniform_3_f32(program.get("u_ground_color"), ground.x, ground.y, ground.z);
        let mut positions = [0.0f32; 3 * MAX_SPOTLIGHTS];
        let mut directions = [0.0f32; 3 * MAX_SPOTLIGHTS];
        let mut colors = [0.0f32; 3 * MAX_SPOTLIGHTS];
        for index in 0..count {
            // The lamps hang in units of the dancer's height; the model has its own units.
            positions[3 * index..3 * index + 3].copy_from_slice(&(spotlights.positions[index] * framed).to_array());
            directions[3 * index..3 * index + 3].copy_from_slice(&spotlights.directions[index].normalize_or_zero().to_array());
            colors[3 * index..3 * index + 3].copy_from_slice(&spotlights.colors[index].to_array());
        }
        gl.uniform_1_i32(program.get("u_spot_count"), count as i32);
        gl.uniform_3_f32_slice(program.get("u_spot_position"), &positions);
        gl.uniform_3_f32_slice(program.get("u_spot_direction"), &directions);
        gl.uniform_3_f32_slice(program.get("u_spot_color"), &colors);
        gl.uniform_2_f32(program.get("u_spot_cone"), spotlights.cone.0, spotlights.cone.1.max(spotlights.cone.0 + 1e-4));
        gl.uniform_1_f32(program.get("u_aspect"), window.aspect);
        for (name, unit) in [
            ("u_joints", UNIT_JOINTS),
            ("u_base_texture", UNIT_BASE),
            ("u_shade_texture", UNIT_SHADE),
            ("u_shift_texture", UNIT_SHIFT),
            ("u_emissive_texture", UNIT_EMISSIVE),
            ("u_rim_texture", UNIT_RIM),
            ("u_matcap_texture", UNIT_MATCAP),
            ("u_outline_texture", UNIT_OUTLINE),
        ] {
            gl.uniform_1_i32(program.get(name), unit as i32);
        }

        gl.uniform_1_i32(program.get("u_outline"), 0);
        for draw in &self.opaque {
            self.draw(gl, model, *draw, false, view.glow);
        }
        gl.uniform_1_i32(program.get("u_outline"), 1);
        for draw in &self.outlined {
            self.draw(gl, model, *draw, true, view.glow);
        }
        gl.uniform_1_i32(program.get("u_outline"), 0);
        for draw in &self.transparent {
            self.draw(gl, model, *draw, false, view.glow);
        }
        gl.depth_mask(true);

        if targets.color.is_some() {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(targets.framebuffer));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(targets.resolve_framebuffer));
            gl.blit_framebuffer(0, 0, width, height, 0, 0, width, height, glow::COLOR_BUFFER_BIT, glow::NEAREST);
        }
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
    }

    unsafe fn draw(&self, gl: &glow::Context, model: &Model, draw: Draw, outline: bool, glow: Option<Vec3>) {
        let primitive = &model.primitives[draw.primitive];
        let material = &model.materials[primitive.material];
        let program = &self.model_program;
        let uniform = |name: &str| program.get(name);

        let bind = |unit: u32, slot: Option<usize>, srgb: bool, fallback: glow::Texture| {
            let texture = slot
                .and_then(|texture| self.textures.get(&(texture, srgb)).copied())
                .unwrap_or(fallback);
            gl.active_texture(glow::TEXTURE0 + unit);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        };
        gl.active_texture(glow::TEXTURE0 + UNIT_JOINTS);
        gl.bind_texture(glow::TEXTURE_2D, Some(self.joints[draw.instance]));
        bind(UNIT_BASE, material.base_texture.map(|slot| slot.texture), true, self.white);
        bind(UNIT_SHADE, material.shade_texture.map(|slot| slot.texture), true, self.white);
        bind(UNIT_SHIFT, material.shade_shift_texture.map(|(slot, _)| slot.texture), false, self.black);
        bind(UNIT_EMISSIVE, material.emissive_texture.map(|slot| slot.texture), true, self.white);
        bind(UNIT_RIM, material.rim_texture.map(|slot| slot.texture), true, self.white);
        let matcap = material.matcap_texture.filter(|slot| self.textures.contains_key(&(slot.texture, true)));
        bind(UNIT_MATCAP, matcap.map(|slot| slot.texture), true, self.black);
        bind(UNIT_OUTLINE, material.outline_width_texture.map(|slot| slot.texture), false, self.white);

        // Light strips shine in the color they are given, whatever the other lights do.
        let glow = glow.filter(|_| material.glow);
        let [r, g, b, a] = match glow {
            Some(color) => [color.x, color.y, color.z, material.base_color[3]],
            None => material.base_color,
        };
        gl.uniform_4_f32(uniform("u_base_color"), r, g, b, a);
        let [x, y, sx, sy] = material.uv_transform;
        gl.uniform_4_f32(uniform("u_uv_transform"), x, y, sx, sy);
        let [r, g, b] = material.shade_color;
        gl.uniform_3_f32(uniform("u_shade_color"), r, g, b);
        gl.uniform_1_f32(uniform("u_shift_scale"), material.shade_shift_texture.map_or(0.0, |(_, scale)| scale));
        gl.uniform_2_f32(uniform("u_shade_range"), material.shade_range[0], material.shade_range[1]);
        gl.uniform_1_f32(uniform("u_gi_equalization"), material.gi_equalization);
        let [r, g, b] = material.emissive;
        gl.uniform_3_f32(uniform("u_emissive"), r, g, b);
        let [r, g, b] = material.rim_color;
        gl.uniform_3_f32(uniform("u_rim_color"), r, g, b);
        gl.uniform_1_f32(uniform("u_rim_power"), material.rim_fresnel_power);
        gl.uniform_1_f32(uniform("u_rim_lift"), material.rim_lift);
        gl.uniform_1_f32(uniform("u_rim_mix"), material.rim_lighting_mix);
        let [r, g, b] = if matcap.is_some() { material.matcap_color } else { [0.0; 3] };
        gl.uniform_3_f32(uniform("u_matcap_color"), r, g, b);
        let [r, g, b] = material.outline_color;
        gl.uniform_3_f32(uniform("u_outline_color"), r, g, b);
        gl.uniform_1_f32(uniform("u_outline_mix"), material.outline_lighting_mix);
        gl.uniform_1_i32(
            uniform("u_outline_mode"),
            match material.outline_mode {
                OutlineMode::World => 1,
                _ => 2,
            },
        );
        gl.uniform_1_f32(uniform("u_outline_width"), material.outline_width);
        gl.uniform_1_i32(uniform("u_unlit"), i32::from(material.unlit || glow.is_some()));
        gl.uniform_1_i32(
            uniform("u_alpha_mode"),
            match material.alpha_mode {
                AlphaMode::Opaque => 0,
                AlphaMode::Mask => 1,
                AlphaMode::Blend => 2,
            },
        );
        gl.uniform_1_f32(uniform("u_alpha_cutoff"), material.alpha_cutoff);

        if outline {
            gl.enable(glow::CULL_FACE);
            gl.cull_face(glow::FRONT);
        } else if material.double_sided {
            gl.disable(glow::CULL_FACE);
        } else {
            gl.enable(glow::CULL_FACE);
            gl.cull_face(glow::BACK);
        }
        gl.depth_mask(!material.is_transparent() || material.z_write);

        let set = &self.sets[primitive.vertex_set];
        gl.bind_vertex_array(Some(set.vertex_array));
        let gpu_primitive = &self.primitives[draw.primitive];
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(gpu_primitive.indices));
        gl.draw_elements(glow::TRIANGLES, gpu_primitive.count, glow::UNSIGNED_INT, 0);
    }

    /// Draws the rendered image and its reflection into the callback's viewport.
    unsafe fn composite(&self, gl: &glow::Context, texture: glow::Texture, viewport: Rect, canvas: Rect, placement: &Placement) {
        let to_ndc = |point: egui::Pos2| {
            [
                (point.x - viewport.min.x) / viewport.width() * 2.0 - 1.0,
                1.0 - (point.y - viewport.min.y) / viewport.height() * 2.0,
            ]
        };
        let (u0, u1) = if placement.mirror { (1.0, 0.0) } else { (0.0, 1.0) };
        let mut vertices: Vec<f32> = Vec::with_capacity(60);
        let mut quad = |rect: Rect, v_top: f32, v_bottom: f32, alpha_top: f32, alpha_bottom: f32| {
            let [left, top] = to_ndc(rect.left_top());
            let [right, bottom] = to_ndc(rect.right_bottom());
            let corners = [
                [left, top, u0, v_top, alpha_top],
                [right, top, u1, v_top, alpha_top],
                [left, bottom, u0, v_bottom, alpha_bottom],
                [right, bottom, u1, v_bottom, alpha_bottom],
            ];
            for index in [0, 1, 2, 2, 1, 3] {
                vertices.extend_from_slice(&corners[index]);
            }
        };
        // Texture rows run bottom-up, so the top of the image is v = 1. The image ends at the
        // bottom of the model's box.
        quad(canvas, 1.0, 0.0, 1.0, 1.0);
        if let Some((rect, depth, strength)) = placement.reflection {
            let body_height = placement.body.height() / canvas.height();
            let floor = (1.0 - framing().floor) * body_height;
            let rect = Rect::from_x_y_ranges(canvas.x_range(), rect.y_range());
            quad(rect, floor, floor + depth * body_height, strength, 0.0);
        }

        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.enable(glow::BLEND);
        gl.blend_equation(glow::FUNC_ADD);
        gl.blend_func_separate(glow::ONE, glow::ONE_MINUS_SRC_ALPHA, glow::ONE_MINUS_DST_ALPHA, glow::ONE);
        gl.use_program(Some(self.composite_program.program));
        gl.uniform_1_i32(self.composite_program.get("u_texture"), 0);
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        let filter = if placement.pixel_art { glow::NEAREST } else { glow::LINEAR } as i32;
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
        gl.bind_vertex_array(Some(self.composite_array));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.composite_buffer));
        gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytes_of(&vertices));
        gl.draw_arrays(glow::TRIANGLES, 0, (vertices.len() / 5) as i32);
    }

    /// Leaves OpenGL the way egui's painter expects to find it.
    unsafe fn restore_state(&self, gl: &glow::Context) {
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
        for unit in (0..=UNIT_OUTLINE).rev() {
            gl.active_texture(glow::TEXTURE0 + unit);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        gl.use_program(None);
        gl.disable(glow::DEPTH_TEST);
        gl.disable(glow::CULL_FACE);
        gl.depth_mask(true);
    }

    unsafe fn destroy(self, gl: &glow::Context) {
        gl.delete_program(self.model_program.program);
        gl.delete_program(self.composite_program.program);
        gl.delete_vertex_array(self.composite_array);
        gl.delete_buffer(self.composite_buffer);
        for texture in self.textures.into_values().chain([self.white, self.black]).chain(self.joints) {
            gl.delete_texture(texture);
        }
        for set in self.sets {
            gl.delete_vertex_array(set.vertex_array);
            gl.delete_buffer(set.positions);
            gl.delete_buffer(set.attributes);
        }
        for primitive in self.primitives {
            gl.delete_buffer(primitive.indices);
        }
        if let Some(targets) = self.targets {
            targets.destroy(gl);
        }
    }
}

impl Targets {
    unsafe fn destroy(&self, gl: &glow::Context) {
        if let Some(color) = self.color {
            gl.delete_renderbuffer(color);
            gl.delete_framebuffer(self.framebuffer);
        }
        gl.delete_renderbuffer(self.depth);
        gl.delete_framebuffer(self.resolve_framebuffer);
        gl.delete_texture(self.resolve_texture);
    }
}

/// The view-projection matrix and camera position that frame a model `height` tall and `width`
/// wide standing at the origin.
fn camera(height: f32, width: f32, aspect: f32) -> (Mat4, Vec3) {
    let bottom = -FOOTROOM * height;
    let top = (1.0 + HEADROOM) * height;
    let frame_height = top - bottom;
    let center = (top + bottom) / 2.0;
    let fov = FIELD_OF_VIEW.to_radians();
    let distance = frame_height / 2.0 / (fov / 2.0).tan();
    let eye = Vec3::new(0.0, center, distance);
    let view = Mat4::look_at_rh(eye, Vec3::new(0.0, center, 0.0), Vec3::Y);
    let depth = height.max(width) * 1.5;
    let projection = Mat4::perspective_rh_gl(fov, aspect, (distance - depth).max(0.05), distance + depth);
    (projection * view, eye)
}

/// Where a point of the stage shows in a picture whose box is `body` on screen: the stage's
/// units are the dancer's height, and the dancer stands at the origin. `None` behind the camera.
pub fn project(body: Rect, point: Vec3) -> Option<egui::Pos2> {
    let (view_projection, _) = camera(1.0, 1.0, body.aspect_ratio());
    let clip = view_projection * point.extend(1.0);
    if clip.w <= 1e-4 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    Some(pos2(
        body.center().x + ndc.x * body.width() / 2.0,
        body.center().y - ndc.y * body.height() / 2.0,
    ))
}

fn bytes_of(values: &[f32]) -> &[u8] {
    bytemuck::cast_slice(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_pixels_around_a_place() {
        assert_eq!(pixels_around(0.5, 0.0, 10), 5..6);
        assert_eq!(pixels_around(0.55, 0.1, 10), 4..7);
        // Only as far as the picture goes.
        assert_eq!(pixels_around(0.0, 0.2, 10), 0..3);
        assert_eq!(pixels_around(1.0, 0.2, 10), 8..10);
        assert!(pixels_around(-0.5, 0.2, 10).is_empty());
        assert!(pixels_around(1.5, 0.2, 10).is_empty());
        assert!(pixels_around(f32::NAN, 0.2, 10).is_empty());
    }

    #[test]
    fn the_canvas_grows_evenly_within_the_visible_area() {
        let body = Rect::from_min_max(pos2(100.0, 100.0), pos2(180.0, 200.0));
        let canvas = canvas(body, Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0)));
        assert_eq!(canvas, Rect::from_min_max(pos2(40.0, 75.0), pos2(240.0, 200.0)));
        let window = Window::of(body, canvas);
        assert_eq!(window.center, Vec2::new(0.0, 0.25));
        assert_eq!(window.half_size, Vec2::new(2.5, 1.25));
        assert_eq!(window.aspect, 0.8);

        // The nearer edge limits both sides; nothing grows past the top.
        let canvas = super::canvas(body, Rect::from_min_max(pos2(90.0, 100.0), pos2(400.0, 300.0)));
        assert_eq!(canvas, Rect::from_min_max(pos2(90.0, 100.0), pos2(190.0, 200.0)));
        // A box partly out of sight keeps its own size.
        let canvas = super::canvas(body, Rect::from_min_max(pos2(120.0, 120.0), pos2(400.0, 300.0)));
        assert_eq!(canvas, body);
        assert_eq!(Window::of(body, body), Window::whole(0.8));
    }
}
