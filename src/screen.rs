//! Interfaces on a screen that is never shown, for tests: to use them with a made-up mouse, and
//! to take pictures of them, drawn through an EGL device.

#[cfg(not(target_os = "macos"))]
use crate::vrm::snapshot::Headless;
#[cfg(not(target_os = "macos"))]
use egui_glow::glow::{self, HasContext};
#[cfg(not(target_os = "macos"))]
use image::{Rgba, RgbaImage};
use nih_plug_egui::egui::epaint::ClippedShape;
use nih_plug_egui::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2, ViewportId};
#[cfg(not(target_os = "macos"))]
use std::sync::Arc;

pub(crate) struct Screen {
    pub(crate) ctx: egui::Context,
    /// In points.
    size: Vec2,
    pixels_per_point: f32,
    /// In seconds.
    pub(crate) time: f64,
    /// The keys held down.
    pub(crate) modifiers: Modifiers,
    /// What the last frame drew.
    pub(crate) shapes: Vec<ClippedShape>,
    /// Without one, everything works but nothing is painted.
    #[cfg(not(target_os = "macos"))]
    canvas: Option<Canvas>,
}

impl Screen {
    /// A screen that is not painted.
    pub(crate) fn new(size: Vec2) -> Self {
        let mut screen = Self {
            ctx: egui::Context::default(),
            size,
            pixels_per_point: 1.0,
            time: 0.0,
            modifiers: Modifiers::NONE,
            shapes: Vec::new(),
            #[cfg(not(target_os = "macos"))]
            canvas: None,
        };
        // The fonts come with the first frame.
        screen.frame(vec![], |_| {});
        screen
    }

    /// A screen to take pictures of.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn painted(size: Vec2, pixels_per_point: f32) -> Self {
        let pixels = [size.x, size.y].map(|side| (side * pixels_per_point).round() as u32);
        let mut screen = Self {
            pixels_per_point,
            canvas: Some(Canvas::new(pixels)),
            ..Self::new(size)
        };
        // Another context, to have the fonts at this size and in textures of its own.
        screen.ctx = egui::Context::default();
        screen.frame(vec![], |_| {});
        screen
    }

    /// Draws a frame, a sixtieth of a second after the last one.
    pub(crate) fn frame(&mut self, events: Vec<Event>, draw: impl FnMut(&egui::Context)) {
        self.time += 1.0 / 60.0;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            modifiers: self.modifiers,
            events,
            ..Default::default()
        };
        input.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.pixels_per_point);
        let output = self.ctx.run(input, draw);
        self.shapes = output.shapes;
        #[cfg(not(target_os = "macos"))]
        if let Some(canvas) = &mut self.canvas {
            let primitives = self.ctx.tessellate(self.shapes.clone(), output.pixels_per_point);
            canvas.paint(&primitives, output.pixels_per_point, &output.textures_delta);
        }
    }

    /// A mouse button that goes down or comes up.
    pub(crate) fn button(&self, button: PointerButton, pressed: bool, at: Pos2) -> Event {
        Event::PointerButton { pos: at, button, pressed, modifiers: self.modifiers }
    }

    /// What the last frame looks like.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn image(&self) -> RgbaImage {
        self.canvas.as_ref().expect("a painted screen").image()
    }

    /// Writes what the last frame looks like to `target/<name>.png`.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn save(&self, name: &str) {
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("{name}.png"));
        self.image().save(&out).unwrap();
        eprintln!("wrote {}", out.display());
    }
}

/// An interface on a [`Screen`], and a mouse to use it with.
pub(crate) trait OnScreen {
    fn screen(&mut self) -> &mut Screen;

    /// Draws the next frame, after `events`.
    fn frame(&mut self, events: Vec<Event>);

    fn press(&mut self, button: PointerButton, at: Pos2) {
        let down = self.screen().button(button, true, at);
        self.frame(vec![Event::PointerMoved(at), down]);
    }

    fn release(&mut self, button: PointerButton, at: Pos2) {
        let up = self.screen().button(button, false, at);
        self.frame(vec![Event::PointerMoved(at), up]);
        self.frame(vec![]);
    }

    fn drag(&mut self, button: PointerButton, from: Pos2, by: Vec2) {
        self.press(button, from);
        for step in 1..=5 {
            self.frame(vec![Event::PointerMoved(from + by * (step as f32 / 5.0))]);
        }
        self.release(button, from + by);
    }

    fn click(&mut self, button: PointerButton, at: Pos2) {
        self.press(button, at);
        self.release(button, at);
        // The next click is another one, not the second of a double-click.
        self.screen().time += 1.0;
        self.frame(vec![]);
    }

    fn double_click(&mut self, button: PointerButton, at: Pos2) {
        self.press(button, at);
        self.release(button, at);
        self.click(button, at);
    }
}

/// Where a screen is painted.
#[cfg(not(target_os = "macos"))]
struct Canvas {
    painter: egui_glow::Painter,
    gl: Arc<glow::Context>,
    framebuffer: glow::Framebuffer,
    /// In pixels.
    size: [u32; 2],
    // Last: everything above lives in its OpenGL context.
    _headless: Headless,
}

#[cfg(not(target_os = "macos"))]
impl Canvas {
    fn new(size: [u32; 2]) -> Self {
        let headless = Headless::new();
        let gl = Arc::new(headless.gl());
        let framebuffer = unsafe {
            let framebuffer = gl.create_framebuffer().unwrap();
            let color = gl.create_renderbuffer().unwrap();
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, size[0] as i32, size[1] as i32);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::RENDERBUFFER, Some(color));
            framebuffer
        };
        Self {
            painter: egui_glow::Painter::new(gl.clone(), "", None, false).unwrap(),
            gl,
            framebuffer,
            size,
            _headless: headless,
        }
    }

    fn paint(&mut self, primitives: &[egui::ClippedPrimitive], pixels_per_point: f32, textures: &egui::TexturesDelta) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl.viewport(0, 0, self.size[0] as i32, self.size[1] as i32);
            self.gl.clear_color(0.0, 0.0, 0.0, 1.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
        self.painter.paint_and_update_textures(self.size, pixels_per_point, primitives, textures);
    }

    fn image(&self) -> RgbaImage {
        let [width, height] = self.size;
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.framebuffer));
            self.gl.read_pixels(
                0,
                0,
                width as i32,
                height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
        }
        let mut image = RgbaImage::new(width, height);
        for (y, row) in pixels.chunks_exact((width * 4) as usize).enumerate() {
            for (x, pixel) in row.chunks_exact(4).enumerate() {
                image.put_pixel(x as u32, height - 1 - y as u32, Rgba([pixel[0], pixel[1], pixel[2], 255]));
            }
        }
        image
    }
}

#[cfg(not(target_os = "macos"))]
impl Drop for Canvas {
    fn drop(&mut self) {
        self.painter.destroy();
    }
}
