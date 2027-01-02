//! The helper process's side of the desktop dancer: a window with a transparent background and
//! no frame, kept on top of other windows, that shows only the dancer.
//!
//! Clicks pass through the window wherever the dancer is not drawn. On X11 the window tells the
//! X server the dancer's outline (see [`super::outline`]). Elsewhere it polls the mouse position
//! and reads back the pixel under it, and only catches the mouse when that pixel is not
//! transparent. Drag the dancer to move the window, scroll to resize it, and right-click it for
//! a menu.

use super::outline::Outline;
use super::{Report, Update, DEFAULT_SIZE, HELPER_FLAG, MAX_SIDE, MIN_SIDE, PROTOCOL};
use crate::language::{self, tr};
use crate::stage::{DancerView, SOLID_ALPHA};
use egui_glow::glow::{self, HasContext};
use glutin::config::{Config, ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, GlProfile, NotCurrentGlContext, PossiblyCurrentContext, Version};
use glutin::display::{GetGlDisplay, GlDisplay};
use glutin::surface::{GlSurface, Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use nih_plug_egui::egui::{self, Color32, Sense};
use raw_window_handle::HasWindowHandle;
use std::io::{BufRead, Write};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceId, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

const FRAME: Duration = Duration::from_millis(16);
/// The menu closes this long after the mouse has left the window: clicks elsewhere on the desktop
/// do not reach it to close it.
const MENU_LINGERS: Duration = Duration::from_millis(1200);
/// How often the dancer's outline is measured, where the window catches the mouse by it.
const OUTLINE_INTERVAL: Duration = Duration::from_millis(50);
/// How long the window may take to close before the process just ends.
const QUIT_PATIENCE: Duration = Duration::from_secs(2);
/// The square around the mouse whose pixels are checked, so thin parts are easy to grab.
const HIT_RADIUS: i32 = 3;
/// Placement from the bottom-right corner of the screen when no position was saved.
const SCREEN_MARGIN: i32 = 48;

enum UserEvent {
    Update(Box<Update>),
    /// The plugin closed the connection, so the window closes too.
    Quit,
}

/// Runs the desktop dancer. `args` are the arguments after [`HELPER_FLAG`]. Returns the exit
/// code.
pub fn run(args: &[String]) -> i32 {
    let Some(protocol) = args.first().and_then(|protocol| protocol.parse::<u32>().ok()) else {
        eprintln!("{HELPER_FLAG} needs the protocol version, {PROTOCOL}");
        return 2;
    };
    if protocol != PROTOCOL {
        eprintln!(
            "This Fossy Dancer app speaks version {PROTOCOL} of the desktop dancer protocol, but \
             the plugin speaks version {protocol}. Install matching versions."
        );
        return 2;
    }
    let mut size = DEFAULT_SIZE;
    let mut position = None;
    for arg in &args[1..] {
        if let Some(value) = arg.strip_prefix("--size=") {
            if let Some((width, height)) = value.split_once('x') {
                if let (Ok(width), Ok(height)) = (width.parse(), height.parse()) {
                    size = clamp_size((width, height));
                }
            }
        } else if let Some(value) = arg.strip_prefix("--position=") {
            if let Some((x, y)) = value.split_once(',') {
                if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                    position = Some((x, y));
                }
            }
        }
    }

    let mut builder = EventLoop::<UserEvent>::with_user_event();
    // Wayland has no "always on top" and lets no window place itself, so prefer X11 (which
    // includes XWayland) when it is there.
    #[cfg(target_os = "linux")]
    if std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty()) {
        use winit::platform::x11::EventLoopBuilderExtX11;
        builder.with_x11();
    }
    // No Dock icon and no menu bar: the dancer is all there is to see. It does not become the
    // active program as it starts, so the keyboard stays with the one in use.
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory);
        builder.with_activate_ignoring_other_apps(false);
    }
    let event_loop = match builder.build() {
        Ok(event_loop) => event_loop,
        Err(err) => {
            eprintln!("Could not open the desktop dancer window: {err}");
            report(&Report::Status(tr!("could not open a window: {err}", err)));
            return 1;
        }
    };

    let proxy = event_loop.create_proxy();
    std::thread::Builder::new()
        .name(String::from("fossy-dancer-desktop-input"))
        .spawn(move || read_updates(proxy))
        .expect("could not start a thread");

    let mut app = App::new(size, position);
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("The desktop dancer window failed: {err}");
        return 1;
    }
    app.exit_code
}

fn clamp_size((width, height): (u32, u32)) -> (u32, u32) {
    (width.clamp(MIN_SIDE, MAX_SIDE), height.clamp(MIN_SIDE, MAX_SIDE))
}

/// Reads the plugin's updates from standard input, one JSON line each.
fn read_updates(proxy: EventLoopProxy<UserEvent>) {
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        match serde_json::from_str::<Update>(&line) {
            Ok(update) => {
                if proxy.send_event(UserEvent::Update(Box::new(update))).is_err() {
                    return;
                }
            }
            Err(err) => eprintln!("Ignoring a broken update from the plugin: {err}"),
        }
    }
    let _ = proxy.send_event(UserEvent::Quit);
    // A picture that takes very long, as in a stuck graphics driver, must not leave the dancer on
    // the desktop without its app or DAW.
    std::thread::sleep(QUIT_PATIENCE);
    std::process::exit(0);
}

/// Tells the plugin something, as one JSON line on standard output.
fn report(report: &Report) {
    if let Ok(line) = serde_json::to_string(report) {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    }
}

/// The window and what draws into it. The fields drop in this order: the context and the surface
/// must go before the window they were made for.
struct Gl {
    egui: egui_glow::EguiGlow,
    gl: Arc<glow::Context>,
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    window: Arc<Window>,
}

/// A drag of the window with the mouse.
struct Drag {
    cursor: (f64, f64),
    window: PhysicalPosition<i32>,
    last_window: PhysicalPosition<i32>,
}

struct App {
    size: (u32, u32),
    position: Option<(i32, i32)>,
    gl: Option<Gl>,
    view: DancerView,
    update: Update,
    received: Instant,
    shown: bool,
    drag: Option<Drag>,
    hittest: Option<bool>,
    /// The part of the window that catches the mouse, on X11.
    input: Option<platform::InputShape>,
    outline: Outline,
    next_outline: Instant,
    /// When the mouse left the window, while the menu is open.
    menu_left: Option<Instant>,
    always_on_top: Option<bool>,
    cursor: platform::Cursor,
    /// Where egui believes the mouse to be in the window, in physical pixels.
    mouse: Option<PhysicalPosition<f64>>,
    last_status: Option<String>,
    last_rescan: Option<Instant>,
    next_frame: Instant,
    exit_code: i32,
}

impl App {
    fn new(size: (u32, u32), position: Option<(i32, i32)>) -> Self {
        Self {
            size,
            position,
            gl: None,
            view: DancerView::new(),
            update: Update::default(),
            received: Instant::now(),
            shown: false,
            drag: None,
            hittest: None,
            input: None,
            outline: Outline::default(),
            next_outline: Instant::now(),
            menu_left: None,
            always_on_top: None,
            cursor: platform::Cursor::None,
            mouse: None,
            last_status: None,
            last_rescan: None,
            next_frame: Instant::now(),
            exit_code: 0,
        }
    }

    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> Result<Gl, String> {
        let mut attributes = WindowAttributes::default()
            .with_title("Fossy Dancer")
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(true)
            .with_visible(false)
            .with_active(false)
            .with_inner_size(LogicalSize::new(self.size.0, self.size.1))
            .with_window_level(WindowLevel::AlwaysOnTop);
        if let Some(position) = self.initial_position(event_loop) {
            attributes = attributes.with_position(position);
        }
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attributes = attributes.with_skip_taskbar(true);
        }
        // A shadow would follow the dancer's outline from the first frame only.
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attributes = attributes.with_has_shadow(false);
        }

        let template = ConfigTemplateBuilder::new().with_alpha_size(8).with_transparency(true);
        let (window, config) = DisplayBuilder::new()
            .with_window_attributes(Some(attributes))
            .build(event_loop, template, pick_config)
            .map_err(|err| tr!("no suitable OpenGL setup: {err}", err))?;
        let window = Arc::new(window.ok_or_else(|| tr!("the window could not be created"))?);
        // Windows makes the window transparent through its compositor whatever the
        // configuration says.
        if cfg!(not(windows)) && !config.supports_transparency().unwrap_or(true) {
            eprintln!("This display offers no transparent windows, so the background will show.");
        }

        let display = config.display();
        let handle = window.window_handle().ok().map(|handle| handle.as_raw());
        let desktop = ContextAttributesBuilder::new()
            .with_profile(GlProfile::Core)
            .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 2))))
            .build(handle);
        let embedded = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(Some(Version::new(3, 0))))
            .build(handle);
        // SAFETY: the window outlives the context and the surface, which are dropped first.
        let context = unsafe {
            display
                .create_context(&config, &desktop)
                .or_else(|_| display.create_context(&config, &embedded))
        }
        .map_err(|err| tr!("no OpenGL 3.2 or OpenGL ES 3.0: {err}", err))?;
        let surface_attributes = window
            .build_surface_attributes(Default::default())
            .map_err(|err| err.to_string())?;
        let surface = unsafe { display.create_window_surface(&config, &surface_attributes) }
            .map_err(|err| err.to_string())?;
        let context = context.make_current(&surface).map_err(|err| err.to_string())?;
        let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::MIN));

        let gl = Arc::new(unsafe {
            glow::Context::from_loader_function_cstr(|name| display.get_proc_address(name))
        });
        // Without the graphics card's driver, Windows offers an OpenGL of 1996, and drawing with
        // that panics.
        let version = gl.version();
        let (major, minor) = (version.major, version.minor);
        if (major, minor) < if version.is_embedded { (3, 0) } else { (3, 2) } {
            return Err(tr!("this computer offers only OpenGL {version}, and 3.2 is needed", version = format!("{major}.{minor}")));
        }
        let egui = egui_glow::EguiGlow::new(event_loop, gl.clone(), None, None, true);
        egui.egui_ctx.set_visuals(egui::Visuals::dark());
        self.cursor = platform::Cursor::new(&window);
        self.input = platform::InputShape::new(&window);
        platform::prepare(&window, self.update.always_on_top);
        Ok(Gl {
            egui,
            gl,
            context,
            surface,
            window,
        })
    }

    /// Where to put the window: where it was saved, if that is still on a screen, or else the
    /// bottom-right corner of the main screen.
    fn initial_position(&self, event_loop: &ActiveEventLoop) -> Option<PhysicalPosition<i32>> {
        let monitors: Vec<_> = event_loop.available_monitors().collect();
        if let Some((x, y)) = self.position {
            let visible = monitors.iter().any(|monitor| {
                let (origin, size) = (monitor.position(), monitor.size());
                x + 40 > origin.x
                    && y + 40 > origin.y
                    && x < origin.x + size.width as i32 - 40
                    && y < origin.y + size.height as i32 - 40
            });
            if visible || monitors.is_empty() {
                return Some(PhysicalPosition::new(x, y));
            }
        }
        let monitor = event_loop.primary_monitor().or_else(|| monitors.into_iter().next())?;
        let scale = monitor.scale_factor();
        let (width, height) = (
            (f64::from(self.size.0) * scale) as i32,
            (f64::from(self.size.1) * scale) as i32,
        );
        let (origin, size) = (monitor.position(), monitor.size());
        Some(PhysicalPosition::new(
            origin.x + size.width as i32 - width - SCREEN_MARGIN,
            origin.y + size.height as i32 - height - SCREEN_MARGIN,
        ))
    }

    /// Where the mouse is, in physical pixels from the window's top left corner, if the system says.
    fn mouse_in_window(&self) -> Option<PhysicalPosition<f64>> {
        let window = &self.gl.as_ref()?.window;
        let (x, y) = self.cursor.position(window.scale_factor())?;
        let origin = window.inner_position().ok()?;
        Some(PhysicalPosition::new(x - f64::from(origin.x), y - f64::from(origin.y)))
    }

    /// Tells egui where the mouse is over the window, where winit does not. macOS only tells the
    /// active program how the mouse moves, which the dancer's never is, and its menu would not
    /// light up under the mouse. On Windows, winit does not mention a mouse that comes back to
    /// exactly where it left the window. One at rest does that whenever the dancer moves away from
    /// under it and back.
    fn follow_mouse(&mut self) {
        let (Some(gl), Some(position)) = (&self.gl, self.mouse_in_window()) else {
            return;
        };
        // Drags are told to the window they began in.
        if gl.egui.egui_ctx.input(|input| input.pointer.any_down()) {
            return;
        }
        let size = gl.window.inner_size();
        let over = self.hittest != Some(false)
            && (0.0..f64::from(size.width)).contains(&position.x)
            && (0.0..f64::from(size.height)).contains(&position.y);
        self.tell_mouse(over.then_some(position));
    }

    /// Tells egui that the mouse is at `position` in the window, or not over it, unless egui
    /// knows.
    fn tell_mouse(&mut self, position: Option<PhysicalPosition<f64>>) {
        let Some(gl) = &mut self.gl else {
            return;
        };
        if position != self.mouse {
            self.mouse = position;
            let device_id = DeviceId::dummy();
            let _ = gl.egui.on_window_event(
                &gl.window,
                &match position {
                    Some(position) => WindowEvent::CursorMoved { device_id, position },
                    None => WindowEvent::CursorLeft { device_id },
                },
            );
        }
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        if cfg!(any(windows, target_os = "macos")) {
            self.follow_mouse();
        }
        let Some(gl) = &mut self.gl else {
            return;
        };
        let now = Instant::now();
        let update = &self.update;
        let transport = update.transport.snapshot(now.saturating_duration_since(self.received));

        // Find dancers added since the window opened.
        if !self.view.catalog().iter().any(|entry| entry.id == update.view.dancer)
            && self.last_rescan.map_or(true, |last| now - last > Duration::from_secs(3))
        {
            self.view.rescan();
            self.last_rescan = Some(now);
        }
        self.view.update(&update.view.dancer);

        // The chords' ages run on between updates, so their colors come in smoothly.
        let mut settings = update.view.clone();
        let since = now.saturating_duration_since(self.received).as_secs_f32();
        for light in settings.lights.iter_mut().flatten() {
            light.age += since;
        }

        let mut actions = Vec::new();
        let view = &mut self.view;
        let dragging = self.drag.is_some();
        let close_menu = self.menu_left.is_some_and(|left| now - left > MENU_LINGERS);
        let mut menu_open = false;
        gl.egui.run(&gl.window, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    let rect = ui.max_rect();
                    let response = ui.allocate_rect(rect, Sense::click_and_drag());
                    let held = dragging || response.is_pointer_button_down_on();
                    view.draw(ui.painter(), rect, &settings, transport, held, Color32::WHITE, now);

                    if response.drag_started_by(egui::PointerButton::Primary) {
                        // The drag counts from where the button went down, not from where egui
                        // decided it was a drag.
                        let origin = ui.input(|input| input.pointer.press_origin());
                        if let Some(origin) = origin {
                            actions.push(Action::StartDrag(origin.to_vec2() * ctx.pixels_per_point()));
                        }
                    }
                    if response.drag_stopped_by(egui::PointerButton::Primary) {
                        actions.push(Action::EndDrag);
                    }
                    if response.hovered() {
                        let scroll = ui.input(|input| input.raw_scroll_delta.y);
                        if scroll != 0.0 {
                            actions.push(Action::Resize(if scroll > 0.0 { 1.1 } else { 1.0 / 1.1 }));
                        }
                    }
                    response.context_menu(|ui| {
                        // This only runs while the menu is open; nothing else tells.
                        menu_open = true;
                        if close_menu {
                            ui.close_menu();
                        }
                        if ui.button(tr!("Bigger")).clicked() {
                            actions.push(Action::Resize(1.25));
                        }
                        if ui.button(tr!("Smaller")).clicked() {
                            actions.push(Action::Resize(0.8));
                        }
                        let mut on_top = update.always_on_top;
                        if ui.checkbox(&mut on_top, tr!("Always on top")).changed() {
                            report(&Report::AlwaysOnTop(on_top));
                        }
                        let mut podium = update.view.podium.is_some();
                        if ui
                            .checkbox(&mut podium, tr!("Podium"))
                            .on_hover_text(tr!("Choose the podium in Fossy Dancer's window"))
                            .changed()
                        {
                            report(&Report::Podium(podium));
                        }
                        let mut spotlights = update.view.lights.is_some();
                        if ui
                            .checkbox(&mut spotlights, tr!("Spotlights"))
                            .on_hover_text(tr!("In the colors of the last four chords heard"))
                            .changed()
                        {
                            report(&Report::Spotlights(spotlights));
                        }
                        let mut click_through = update.click_through;
                        if ui
                            .checkbox(&mut click_through, tr!("Click-through"))
                            .on_hover_text(tr!("Turn this off in Fossy Dancer's window to move the dancer again"))
                            .changed()
                        {
                            report(&Report::ClickThrough(click_through));
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button(tr!("Hide")).clicked() {
                            actions.push(Action::Close);
                        }
                    });
                });
        });
        let away = gl.egui.egui_ctx.input(|input| input.pointer.hover_pos().is_none());
        self.menu_left = (menu_open && away).then(|| self.menu_left.unwrap_or(now));
        let pressed = gl.egui.egui_ctx.input(|input| input.pointer.any_down());

        let size = gl.window.inner_size();
        unsafe {
            gl.gl.disable(glow::SCISSOR_TEST);
            gl.gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.gl.clear(glow::COLOR_BUFFER_BIT);
        }
        gl.egui.paint(&gl.window);

        // Catch the mouse only over the dancer (or the menu), unless clicks should pass. Once a
        // button went down on the dancer, keep the mouse until it comes up again.
        let everywhere = menu_open || pressed || self.drag.is_some();
        if let Some(input) = &mut self.input {
            let (width, height) = (size.width as i32, size.height as i32);
            if update.click_through {
                input.set(&[]);
            } else if everywhere {
                input.set(&[[0, 0, width, height]]);
                self.next_outline = now;
            } else if now >= self.next_outline {
                self.next_outline = now + OUTLINE_INTERVAL;
                match self.outline.read(&gl.gl, width, height) {
                    Some(outline) => input.set(&outline),
                    None => input.set(&[[0, 0, width, height]]),
                }
            }
        }
        let hittest = if self.input.is_some() {
            true
        } else if update.click_through {
            false
        } else if everywhere {
            true
        } else {
            match (self.cursor.position(gl.window.scale_factor()), gl.window.inner_position()) {
                (Some((x, y)), Ok(origin)) => {
                    let (x, y) = ((x - f64::from(origin.x)) as i32, (y - f64::from(origin.y)) as i32);
                    if x >= 0 && y >= 0 && x < size.width as i32 && y < size.height as i32 {
                        solid_near(&gl.gl, x, size.height as i32 - 1 - y)
                    } else {
                        self.hittest.unwrap_or(true)
                    }
                }
                // Without the mouse position (Wayland), the whole window catches it.
                _ => true,
            }
        };
        if self.hittest != Some(hittest) && gl.window.set_cursor_hittest(hittest).is_ok() {
            platform::stay_in_background(&gl.window);
            self.hittest = Some(hittest);
        }

        if let Err(err) = gl.surface.swap_buffers(&gl.context) {
            eprintln!("Could not show a frame: {err}");
        }
        if !self.shown {
            gl.window.set_visible(true);
            self.shown = true;
        }
        if self.always_on_top != Some(update.always_on_top) {
            gl.window.set_window_level(if update.always_on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            });
            self.always_on_top = Some(update.always_on_top);
        }
        platform::stay_in_background(&gl.window);

        let status = self.view.status().map(str::to_owned);
        if status != self.last_status {
            report(&Report::Status(status.clone().unwrap_or_default()));
            self.last_status = status;
        }

        for action in actions {
            self.act(action, event_loop);
        }
        self.follow_drag();
    }

    fn act(&mut self, action: Action, event_loop: &ActiveEventLoop) {
        let Some(gl) = &self.gl else {
            return;
        };
        match action {
            Action::StartDrag(origin) => match (
                self.cursor.position(gl.window.scale_factor()),
                gl.window.inner_position(),
                gl.window.outer_position(),
            ) {
                (Some(_), Ok(inner), Ok(window)) => {
                    let cursor = (
                        f64::from(inner.x) + f64::from(origin.x),
                        f64::from(inner.y) + f64::from(origin.y),
                    );
                    self.drag = Some(Drag {
                        cursor,
                        window,
                        last_window: window,
                    });
                }
                // Let the window manager move it.
                _ => {
                    let _ = gl.window.drag_window();
                }
            },
            Action::EndDrag => {
                if self.drag.take().is_some() {
                    if let Ok(position) = gl.window.outer_position() {
                        report(&Report::Moved {
                            x: position.x,
                            y: position.y,
                        });
                    }
                }
            }
            Action::Resize(factor) => {
                let new = clamp_size((
                    (self.size.0 as f32 * factor).round() as u32,
                    (self.size.1 as f32 * factor).round() as u32,
                ));
                if new == self.size {
                    return;
                }
                // Keep the dancer's feet where they are.
                let scale = gl.window.scale_factor();
                if let Ok(position) = gl.window.outer_position() {
                    let dx = (f64::from(self.size.0) - f64::from(new.0)) * scale / 2.0;
                    let dy = (f64::from(self.size.1) - f64::from(new.1)) * scale;
                    let moved = PhysicalPosition::new(position.x + dx as i32, position.y + dy as i32);
                    gl.window.set_outer_position(moved);
                    report(&Report::Moved {
                        x: moved.x,
                        y: moved.y,
                    });
                }
                let _ = gl.window.request_inner_size(LogicalSize::new(new.0, new.1));
                self.size = new;
                report(&Report::Resized {
                    width: new.0,
                    height: new.1,
                });
            }
            Action::Close => {
                report(&Report::Closed);
                event_loop.exit();
            }
        }
    }

    /// Moves the window along with the mouse while it is being dragged.
    fn follow_drag(&mut self) {
        let (Some(gl), Some(drag)) = (&self.gl, &mut self.drag) else {
            return;
        };
        let Some((x, y)) = self.cursor.position(gl.window.scale_factor()) else {
            return;
        };
        let target = PhysicalPosition::new(
            drag.window.x + (x - drag.cursor.0).round() as i32,
            drag.window.y + (y - drag.cursor.1).round() as i32,
        );
        if target != drag.last_window {
            gl.window.set_outer_position(target);
            // Let the hair and clothes swing with the movement.
            let height = f64::from(gl.window.inner_size().height.max(1));
            let moved = egui::vec2(
                ((target.x - drag.last_window.x) as f64 / height) as f32,
                ((target.y - drag.last_window.y) as f64 / height) as f32,
            );
            self.view.shake(moved);
            drag.last_window = target;
        }
    }
}

enum Action {
    /// A drag with the primary button, which went down this far (in physical pixels) from the
    /// window's top-left corner.
    StartDrag(egui::Vec2),
    EndDrag,
    Resize(f32),
    Close,
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gl.is_some() {
            return;
        }
        match self.create_window(event_loop) {
            Ok(gl) => {
                self.view.new_context();
                self.view.rescan();
                self.gl = Some(gl);
            }
            Err(err) => {
                eprintln!("Could not open the desktop dancer window: {err}");
                report(&Report::Status(tr!("could not open a window: {err}", err)));
                self.exit_code = 1;
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Update(update) => {
                if update.language.is_some() && update.language != self.update.language {
                    language::use_language(update.language);
                    self.view.say_again();
                }
                self.update = *update;
                self.received = Instant::now();
            }
            UserEvent::Quit => event_loop.exit(),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match &event {
            WindowEvent::CursorMoved { position, .. } => self.mouse = Some(*position),
            WindowEvent::CursorLeft { .. } => self.mouse = None,
            // egui ignores clicks as long as it does not know where the mouse is.
            WindowEvent::MouseInput { .. } if self.mouse.is_none() => {
                let position = self.mouse_in_window();
                self.tell_mouse(position);
            }
            _ => {}
        }
        let Some(gl) = &mut self.gl else {
            return;
        };
        let response = gl.egui.on_window_event(&gl.window, &event);
        match event {
            WindowEvent::CloseRequested => {
                report(&Report::Closed);
                event_loop.exit();
            }
            WindowEvent::Resized(PhysicalSize { width, height }) => {
                if let (Some(width), Some(height)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
                    gl.surface.resize(&gl.context, width, height);
                }
                // The area that catches the mouse has the old size until it is set again.
                self.hittest = None;
            }
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            _ => {}
        }
        if response.repaint {
            if let Some(gl) = &self.gl {
                gl.window.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if now >= self.next_frame {
            self.next_frame = now + FRAME;
            match &self.gl {
                Some(gl) if self.shown => gl.window.request_redraw(),
                // The window stays hidden until its first frame is drawn, and Windows asks no
                // hidden window to draw itself.
                Some(_) => self.redraw(event_loop),
                None => {}
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(mut gl) = self.gl.take() {
            gl.egui.destroy();
        }
    }
}

/// Prefers configurations that can be transparent, then ones without multisampling (the models
/// do their own).
fn pick_config(configs: Box<dyn Iterator<Item = Config> + '_>) -> Config {
    configs
        .reduce(|best, config| {
            let transparent = |config: &Config| config.supports_transparency().unwrap_or(false);
            let better = (transparent(&config) && !transparent(&best))
                || (transparent(&config) == transparent(&best) && config.num_samples() < best.num_samples());
            if better {
                config
            } else {
                best
            }
        })
        .expect("at least one OpenGL configuration")
}

/// Whether any pixel within [`HIT_RADIUS`] of `(x, y)` (counted from the bottom left) in the
/// frame just drawn is opaque enough to grab.
fn solid_near(gl: &glow::Context, x: i32, y: i32) -> bool {
    let side = HIT_RADIUS * 2 + 1;
    let mut pixels = vec![0u8; (side * side * 4) as usize];
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        gl.read_pixels(
            x - HIT_RADIUS,
            y - HIT_RADIUS,
            side,
            side,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut pixels)),
        );
    }
    pixels.chunks_exact(4).any(|pixel| pixel[3] >= SOLID_ALPHA)
}

/// What the window needs from the system beyond winit: the mouse position on the whole desktop
/// (to decide when clicks should pass through) and keeping the window off the taskbar.
mod platform {
    use winit::window::Window;

    pub enum Cursor {
        None,
        #[cfg(target_os = "linux")]
        X11 {
            connection: Box<x11rb::rust_connection::RustConnection>,
            root: u32,
        },
        #[cfg(windows)]
        Windows,
        #[cfg(target_os = "macos")]
        MacOs,
    }

    impl Cursor {
        pub fn new(window: &Window) -> Self {
            #[cfg(target_os = "linux")]
            {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                use x11rb::connection::Connection;
                let on_x11 = window.window_handle().is_ok_and(|handle| {
                    matches!(handle.as_raw(), RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_))
                });
                if on_x11 {
                    if let Ok((connection, screen)) = x11rb::connect(None) {
                        let root = connection.setup().roots[screen].root;
                        return Cursor::X11 {
                            connection: Box::new(connection),
                            root,
                        };
                    }
                }
                Cursor::None
            }
            #[cfg(windows)]
            {
                let _ = window;
                Cursor::Windows
            }
            #[cfg(target_os = "macos")]
            {
                let _ = window;
                Cursor::MacOs
            }
            #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
            {
                let _ = window;
                Cursor::None
            }
        }

        /// The mouse position on the desktop, in physical pixels. `scale` is the window's scale
        /// factor, for systems that report the position in logical units.
        pub fn position(&self, scale: f64) -> Option<(f64, f64)> {
            let _ = scale;
            match self {
                Cursor::None => None,
                #[cfg(target_os = "linux")]
                Cursor::X11 { connection, root } => {
                    use x11rb::protocol::xproto::ConnectionExt;
                    let reply = connection.query_pointer(*root).ok()?.reply().ok()?;
                    Some((f64::from(reply.root_x), f64::from(reply.root_y)))
                }
                #[cfg(windows)]
                Cursor::Windows => {
                    use windows_sys::Win32::Foundation::POINT;
                    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
                    let mut point = POINT { x: 0, y: 0 };
                    // SAFETY: GetCursorPos writes one POINT.
                    (unsafe { GetCursorPos(&mut point) } != 0).then(|| (f64::from(point.x), f64::from(point.y)))
                }
                #[cfg(target_os = "macos")]
                Cursor::MacOs => {
                    // In points, from the top left of the main screen, like the window position
                    // before scaling.
                    let (x, y) = macos::mouse_location()?;
                    Some((x * scale, y * scale))
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    mod macos {
        use objc2::runtime::AnyObject;
        use objc2::{msg_send, sel};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use std::ffi::c_void;

        #[repr(C)]
        struct CGPoint {
            x: f64,
            y: f64,
        }

        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGEventCreate(source: *const c_void) -> *mut c_void;
            fn CGEventGetLocation(event: *const c_void) -> CGPoint;
        }

        #[link(name = "CoreFoundation", kind = "framework")]
        extern "C" {
            fn CFRelease(object: *const c_void);
        }

        /// Keeps clicks on the window from making this the active program, which would take the
        /// keyboard from the DAW. Panels of the non-activating kind carry this mark, but winit
        /// makes plain windows, and AppKit has no public way to mark those. Should a future macOS
        /// not know this one any more, clicks activate the dancer again and all else stays.
        pub fn leave_the_keyboard(window: &winit::window::Window) {
            let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|handle| handle.as_raw()) else {
                return;
            };
            let view = handle.ns_view.as_ptr().cast::<AnyObject>();
            // SAFETY: the view belongs to a live window, this is the main thread, and the mark is
            // only set on windows that know the method, which takes a BOOL.
            unsafe {
                let window: *mut AnyObject = msg_send![view, window];
                if window.is_null() {
                    return;
                }
                let known: bool = msg_send![window, respondsToSelector: sel!(_setPreventsActivation:)];
                if known {
                    let _: () = msg_send![window, _setPreventsActivation: true];
                }
            }
        }

        /// Where the mouse is, in points from the top left of the main screen.
        pub fn mouse_location() -> Option<(f64, f64)> {
            // SAFETY: an event made without a source only carries the current mouse location.
            // It is released once read.
            unsafe {
                let event = CGEventCreate(std::ptr::null());
                if event.is_null() {
                    return None;
                }
                let point = CGEventGetLocation(event);
                CFRelease(event);
                Some((point.x, point.y))
            }
        }
    }

    /// On Windows, keeps the window off the taskbar and out of Alt+Tab, and makes clicks on it leave
    /// the keyboard to the program in use. winit writes the window's styles anew whenever it
    /// changes something, so this goes after every such change; most calls find nothing to do.
    pub fn stay_in_background(window: &Window) {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetWindowLongW, SetLayeredWindowAttributes, SetWindowLongW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_LAYERED,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            };
            let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|handle| handle.as_raw()) else {
                return;
            };
            let handle = handle.hwnd.get() as _;
            // SAFETY: the handle belongs to a live window of this thread.
            unsafe {
                let style = GetWindowLongW(handle, GWL_EXSTYLE) as u32;
                let wanted = (style | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
                if style == wanted {
                    return;
                }
                SetWindowLongW(handle, GWL_EXSTYLE, wanted as i32);
                // Letting clicks through makes the window a layered one, which Windows only shows
                // once its layering is set up. Set it up with neither a color key nor an overall
                // opacity, so the per-pixel transparency stays as it is.
                if wanted & WS_EX_LAYERED != 0 {
                    SetLayeredWindowAttributes(handle, 0, 255, 0);
                }
            }
        }
        #[cfg(not(windows))]
        let _ = window;
    }

    /// Tells the window manager what kind of window this is, before it is shown: one that stays
    /// off the taskbar and the pager, and never takes the keyboard from the program in use, so
    /// the DAW's shortcuts keep working after the dancer is clicked.
    pub fn prepare(window: &Window, always_on_top: bool) {
        #[cfg(target_os = "macos")]
        macos::leave_the_keyboard(window);
        #[cfg(target_os = "linux")]
        {
            use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
            use x11rb::wrapper::ConnectionExt as _;
            let Some(id) = x11_window(window) else {
                return;
            };
            let Ok((connection, _)) = x11rb::connect(None) else {
                return;
            };
            let atom = |name: &[u8]| {
                let reply = connection.intern_atom(false, name).ok()?.reply().ok()?;
                Some(reply.atom)
            };
            let mut states: Vec<u32> = [&b"_NET_WM_STATE_SKIP_TASKBAR"[..], b"_NET_WM_STATE_SKIP_PAGER"]
                .into_iter()
                .filter_map(atom)
                .collect();
            if always_on_top {
                states.extend(atom(b"_NET_WM_STATE_ABOVE"));
            }
            // Asking once the window is shown can overtake the showing, as this is a connection
            // of its own, and is then ignored. The properties are read when it is shown; waiting
            // for the replies makes sure they are there by then.
            if let Some(state) = atom(b"_NET_WM_STATE") {
                let _ = connection
                    .change_property32(PropMode::REPLACE, id, state, AtomEnum::ATOM, &states)
                    .map(|cookie| cookie.check());
            }
            // WM_HINTS with only the input hint, which is off.
            let _ = connection
                .change_property32(PropMode::REPLACE, id, AtomEnum::WM_HINTS, AtomEnum::WM_HINTS, &[1, 0, 0, 0, 0, 0, 0, 0, 0])
                .map(|cookie| cookie.check());
        }
        #[cfg(not(target_os = "linux"))]
        {
            stay_in_background(window);
            let _ = always_on_top;
        }
    }

    /// The window's X11 id, if it is an X11 window.
    #[cfg(target_os = "linux")]
    fn x11_window(window: &Window) -> Option<u32> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Xlib(handle) => Some(handle.window as u32),
            RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
            _ => None,
        }
    }

    /// The part of an X11 window that catches the mouse; clicks elsewhere reach what is below.
    pub struct InputShape {
        #[cfg(target_os = "linux")]
        connection: x11rb::rust_connection::RustConnection,
        #[cfg(target_os = "linux")]
        window: u32,
        #[cfg(target_os = "linux")]
        current: Option<Vec<super::super::outline::Rectangle>>,
    }

    impl InputShape {
        /// `None` where the window is not an X11 window, or the X server has no shapes.
        pub fn new(window: &Window) -> Option<Self> {
            #[cfg(target_os = "linux")]
            {
                use x11rb::protocol::shape::ConnectionExt;
                let window = x11_window(window)?;
                let (connection, _) = x11rb::connect(None).ok()?;
                connection.shape_query_version().ok()?.reply().ok()?;
                Some(Self {
                    connection,
                    window,
                    current: None,
                })
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = window;
                None
            }
        }

        /// Catches the mouse within `rectangles` only.
        pub fn set(&mut self, rectangles: &[super::super::outline::Rectangle]) {
            #[cfg(target_os = "linux")]
            {
                use x11rb::connection::Connection;
                use x11rb::protocol::shape::{ConnectionExt, SK, SO};
                use x11rb::protocol::xproto::{ClipOrdering, Rectangle};
                if self.current.as_deref() == Some(rectangles) {
                    return;
                }
                let shape: Vec<Rectangle> = rectangles
                    .iter()
                    .map(|&[x, y, width, height]| Rectangle {
                        x: x as i16,
                        y: y as i16,
                        width: width as u16,
                        height: height as u16,
                    })
                    .collect();
                let _ = self
                    .connection
                    .shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::YX_BANDED, self.window, 0, 0, &shape);
                let _ = self.connection.flush();
                self.current = Some(rectangles.to_vec());
            }
            #[cfg(not(target_os = "linux"))]
            let _ = rectangles;
        }
    }
}
