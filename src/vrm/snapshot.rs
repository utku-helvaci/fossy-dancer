//! Renders the models in `assets/vrm` without a window, through an EGL device, and writes a
//! contact sheet per model to `target/vrm-snapshots/`. Run it with
//! `cargo test --release vrm_snapshots -- --ignored`.

use crate::harmony::Mood;
use super::dance::{self, Timing};
use super::model::Model;
use super::performer::Performer;
use super::render::{framing, Renderer};
use egui_glow::glow;
use glutin::api::egl::{device::Device, display::Display};
use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder};
use glutin::context::{ContextApi, ContextAttributesBuilder, Version};
use glutin::display::GlDisplay;
use image::{Rgba, RgbaImage};
use std::path::Path;
use std::sync::Arc;

/// Knobs for looking closer: `FOSSY_SNAPSHOT_MODEL` (part of a file name),
/// `FOSSY_SNAPSHOT_ROWS` (like `0,4`), `FOSSY_SNAPSHOT_HEIGHT` (cell height in pixels),
/// `FOSSY_SNAPSHOT_SPRINGS=0`, `FOSSY_SNAPSHOT_DEVICE` (which EGL device, counted from 0) and
/// `FOSSY_SNAPSHOT_MOOD` (`bright`, `dark` or `tense`).
fn knob(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}
/// Phases within a row to show for each move.
const PHASES: [f32; 4] = [0.0, 0.25, 0.5, 0.75];

#[test]
#[ignore]
fn vrm_snapshots() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/vrm");
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/vrm-snapshots");
    std::fs::create_dir_all(&out).unwrap();

    let device_index: usize = knob("FOSSY_SNAPSHOT_DEVICE").and_then(|i| i.parse().ok()).unwrap_or(0);
    let device = Device::query_devices()
        .expect("EGL devices")
        .nth(device_index)
        .expect("an EGL device");
    eprintln!("EGL device: {:?}", device.name());
    let display = unsafe { Display::with_device(&device, None) }.expect("an EGL display");
    let template = ConfigTemplateBuilder::new()
        .with_surface_type(ConfigSurfaceTypes::empty())
        .build();
    let config = unsafe { display.find_configs(template) }
        .expect("configs")
        .next()
        .expect("a config");
    let attributes = ContextAttributesBuilder::new()
        .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 2))))
        .build(None);
    let context = unsafe { display.create_context(&config, &attributes) }
        .expect("a context")
        .make_current_surfaceless()
        .expect("a current context");
    let gl = unsafe {
        glow::Context::from_loader_function_cstr(|name| display.get_proc_address(name))
    };
    eprintln!("OpenGL: {:?}", glow::HasContext::version(&gl));

    let cell_height: u32 = knob("FOSSY_SNAPSHOT_HEIGHT").and_then(|h| h.parse().ok()).unwrap_or(260);
    let rows_wanted: Vec<usize> = knob("FOSSY_SNAPSHOT_ROWS")
        .map(|rows| rows.split(',').filter_map(|row| row.trim().parse().ok()).collect())
        .unwrap_or_else(|| (0..dance::ROW_NAMES.len()).collect());
    let springs = knob("FOSSY_SNAPSHOT_SPRINGS").map_or(true, |value| value != "0");
    let mood = match knob("FOSSY_SNAPSHOT_MOOD").as_deref() {
        Some("bright") => Mood::Bright,
        Some("dark") => Mood::Dark,
        Some("tense") => Mood::Tense,
        _ => Mood::Neutral,
    };
    let model_filter = knob("FOSSY_SNAPSHOT_MODEL");
    let width = (cell_height as f32 * framing().aspect) as u32;
    let mut models: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    models.sort_by_key(|entry| entry.file_name());
    for entry in models {
        let path = entry.path();
        if path.extension().map_or(true, |ext| ext != "vrm") {
            continue;
        }
        if model_filter.as_ref().is_some_and(|filter| !path.to_string_lossy().contains(filter.as_str())) {
            continue;
        }
        let model = Arc::new(Model::load(&path, "snapshot").unwrap());
        let mut renderer = Renderer::new(model.clone());
        let rows = rows_wanted.len() as u32;
        let mut sheet = RgbaImage::from_pixel(width * PHASES.len() as u32, cell_height * rows, Rgba([58, 60, 72, 255]));

        for (sheet_row, &row) in rows_wanted.iter().enumerate() {
            let mut performer = Performer::new(model.clone());
            performer.set_springs(springs);
            performer.set_mood(mood);
            // Play two rows at 120 BPM and 60 frames per second (a row is a second), taking the
            // pictures during the second one.
            let mut frames = Vec::new();
            for step in 0..=120 {
                let position = step as f32 / 60.0;
                let frame = performer.update(row, Timing { phase: position.fract(), cycle: position as i64 }, 1.0 / 60.0);
                if position >= 1.0 && PHASES.iter().any(|&phase| (position - 1.0 - phase).abs() < 1e-4) {
                    frames.push(frame);
                }
            }
            for (column, frame) in frames.into_iter().enumerate() {
                let pixels = renderer
                    .render_to_pixels(&gl, &frame, width as i32, cell_height as i32)
                    .unwrap_or_else(|| panic!("{:?}", renderer.error()));
                for y in 0..cell_height {
                    for x in 0..width {
                        // Bottom row first, premultiplied: blend over the background.
                        let at = (((cell_height - 1 - y) * width + x) * 4) as usize;
                        let source = &pixels[at..at + 4];
                        let target = sheet.get_pixel_mut(column as u32 * width + x, sheet_row as u32 * cell_height + y);
                        for channel in 0..3 {
                            let background = u32::from(target[channel]);
                            let value = u32::from(source[channel]) + background * (255 - u32::from(source[3])) / 255;
                            target[channel] = value.min(255) as u8;
                        }
                    }
                }
            }
        }
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        sheet.save(out.join(format!("{name}.png"))).unwrap();
        renderer.destroy(&gl);
        eprintln!("wrote {name}.png");
    }
    drop(context);
}
