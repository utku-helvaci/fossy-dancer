//! The editor: a stage the dancer dances on, with controls above it that can be hidden (for
//! example while capturing the window in OBS).

use crate::params::{Background, DancerParams, StoppedMode, MAX_MOVES};
use crate::sheet::{self, DecodedSheet, SheetEntry, FRAMES_PER_ROW};
use crate::shared::{SharedState, TransportSnapshot};
use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, epaint::Vertex, pos2, vec2, Align2, Color32, FontId, ImageData, Mesh, Pos2, Rect,
    RichText, Sense, Shape, TextureFilter, TextureHandle, TextureId, TextureOptions, Ui,
};
use nih_plug_egui::{create_egui_editor, resizable_window::ResizableWindow, widgets::ParamSlider};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How many beats one row of eight frames lasts at 1x speed.
const BEATS_PER_ROW: f64 = 2.0;
/// How much of the dancer the floor reflection shows, as a fraction of its height.
const REFLECTION_DEPTH: f32 = 0.35;
/// Blocks older than this mean the host stopped calling the plugin (stopped, bypassed, asleep).
const STALE_TRANSPORT: Duration = Duration::from_millis(500);

pub fn create(params: Arc<DancerParams>, shared: Arc<SharedState>) -> Option<Box<dyn Editor>> {
    let egui_state = params.editor_state.clone();
    create_egui_editor(
        params.editor_state.clone(),
        Stage::new(params, shared),
        |_ctx, stage| stage.opened(),
        move |ctx, setter, stage| {
            ResizableWindow::new("fruity-dancer")
                .min_size(vec2(240.0, 240.0))
                .show(ctx, egui_state.as_ref(), |ui| stage.ui(ui, setter));
        },
    )
}

struct Stage {
    params: Arc<DancerParams>,
    shared: Arc<SharedState>,
    /// The built-in dancer followed by the sheets found on disk.
    catalog: Vec<SheetEntry>,
    dancer: Option<Dancer>,
    loading: Option<Loading>,
    /// A problem with the selected dancer, shown under the controls.
    status: Option<String>,
    clock: DanceClock,
    animator: Animator,
    was_held: bool,
    midi_events_seen: u32,
    midi_light_until: Option<Instant>,
}

struct Dancer {
    sheet: Arc<DecodedSheet>,
    move_names: Vec<String>,
    /// The frames uploaded to the GPU, indexed `[row][frame]`. Empty until the first frame drawn
    /// after the window (and with it the GPU context) is opened.
    textures: Vec<Vec<TextureHandle>>,
    pixel_art: bool,
}

/// A sheet being decoded on a background thread.
struct Loading {
    id: String,
    result: Arc<Mutex<Option<Result<DecodedSheet, String>>>>,
}

impl Stage {
    fn new(params: Arc<DancerParams>, shared: Arc<SharedState>) -> Self {
        Self {
            params,
            shared,
            catalog: Vec::new(),
            dancer: None,
            loading: None,
            status: None,
            clock: DanceClock::default(),
            animator: Animator::default(),
            was_held: false,
            midi_events_seen: 0,
            midi_light_until: None,
        }
    }

    /// Called every time the window opens.
    fn opened(&mut self) {
        // Textures belong to the previous window's GPU context.
        if let Some(dancer) = &mut self.dancer {
            dancer.textures.clear();
        }
        self.clock = DanceClock::default();
        self.catalog = sheet::scan();
        self.load_selected();
    }

    /// Loads the dancer the project asks for, unless it is already shown or loading.
    fn load_selected(&mut self) {
        let wanted = self.params.selected_dancer();
        let entry = match self.catalog.iter().find(|entry| entry.id == wanted) {
            Some(entry) => entry.clone(),
            None => {
                self.status = Some(format!(
                    "Dancer \"{wanted}\" is not in {}. Showing the built-in dancer instead.",
                    display_path(&sheet::user_dancer_dir())
                ));
                SheetEntry::builtin()
            }
        };

        let shown = self.dancer.as_ref().is_some_and(|dancer| dancer.sheet.id == entry.id);
        let pending = self.loading.as_ref().is_some_and(|loading| loading.id == entry.id);
        if !shown && !pending {
            self.start_loading(entry);
        }
    }

    fn select(&mut self, entry: SheetEntry) {
        if let Ok(mut dancer) = self.params.dancer.write() {
            *dancer = entry.id;
        }
        self.status = None;
        self.load_selected();
    }

    fn start_loading(&mut self, entry: SheetEntry) {
        let result = Arc::new(Mutex::new(None));
        let id = entry.id.clone();
        let slot = result.clone();
        let spawned = std::thread::Builder::new()
            .name(String::from("fruity-dancer-loader"))
            .spawn(move || {
                let loaded = sheet::load(&entry);
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(loaded);
                }
            });

        match spawned {
            Ok(_) => self.loading = Some(Loading { id, result }),
            Err(err) => self.status = Some(format!("Could not start loading the dancer: {err}")),
        }
    }

    fn poll_loading(&mut self) {
        let result = {
            let Some(loading) = &self.loading else {
                return;
            };
            let Ok(mut slot) = loading.result.try_lock() else {
                return;
            };
            let Some(result) = slot.take() else {
                return;
            };
            result
        };
        self.loading = None;

        match result {
            Ok(sheet) => {
                if let Some(warning) = &sheet.warning {
                    self.status = Some(warning.clone());
                }
                let move_names = sheet.move_names();
                self.shared.set_move_names(move_names.clone());
                self.dancer = Some(Dancer {
                    sheet: Arc::new(sheet),
                    move_names,
                    textures: Vec::new(),
                    pixel_art: false,
                });
                self.animator = Animator::default();
            }
            Err(err) => {
                self.status = Some(err);
                if self.dancer.is_none() {
                    self.start_loading(SheetEntry::builtin());
                }
            }
        }
    }

    fn ensure_textures(&mut self, ctx: &egui::Context) {
        let pixel_art = self.params.pixel_art.value();
        let Some(dancer) = &mut self.dancer else {
            return;
        };
        if !dancer.textures.is_empty() && dancer.pixel_art == pixel_art {
            return;
        }

        let options = if pixel_art {
            TextureOptions::NEAREST
        } else {
            TextureOptions {
                mipmap_mode: Some(TextureFilter::Linear),
                ..TextureOptions::LINEAR
            }
        };
        let id = &dancer.sheet.id;
        dancer.textures = dancer
            .sheet
            .rows
            .iter()
            .enumerate()
            .map(|(row_index, row)| {
                row.frames
                    .iter()
                    .enumerate()
                    .map(|(frame_index, frame)| {
                        ctx.load_texture(
                            format!("dancer/{id}/{row_index}/{frame_index}"),
                            ImageData::Color(frame.clone()),
                            options,
                        )
                    })
                    .collect()
            })
            .collect();
        dancer.pixel_art = pixel_art;
    }

    fn controls_shown(&self) -> bool {
        self.params.show_controls.read().map_or(true, |shown| *shown)
    }

    fn show_controls(&self, shown: bool) {
        if let Ok(mut current) = self.params.show_controls.write() {
            *current = shown;
        }
    }

    fn ui(&mut self, ui: &mut Ui, setter: &ParamSetter) {
        self.poll_loading();

        let controls_shown = self.controls_shown();
        if controls_shown {
            egui::Frame::new()
                .fill(ui.visuals().panel_fill)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| self.controls(ui, setter));
        }

        let stage = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(stage, Sense::click_and_drag());
        self.draw_stage(ui, stage, &response);

        if !controls_shown {
            let hovered = ui
                .ctx()
                .input(|input| input.pointer.hover_pos())
                .is_some_and(|pointer| stage.contains(pointer));
            if hovered {
                let button = Rect::from_min_size(stage.right_top() + vec2(-36.0, 8.0), vec2(28.0, 24.0));
                if ui
                    .put(button, egui::Button::new("⚙"))
                    .on_hover_text("Show the controls")
                    .clicked()
                {
                    self.show_controls(true);
                }
            }
        }
    }

    fn controls(&mut self, ui: &mut Ui, setter: &ParamSetter) {
        ui.set_min_width(ui.available_width());
        let params = self.params.clone();

        ui.horizontal(|ui| {
            self.dancer_menu(ui);
            self.move_menu(ui, setter);
            self.midi_light(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button("Hide")
                    .on_hover_text("Hide the controls. Hover the dancer and click ⚙ to get them back.")
                    .clicked()
                {
                    self.show_controls(false);
                }
            });
        });

        egui::CollapsingHeader::new("Settings")
            .id_salt("settings")
            .show(ui, |ui| {
                egui::Grid::new("settings-grid")
                    .num_columns(4)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Speed");
                        enum_menu(ui, "speed", &params.speed, setter);
                        ui.label("When stopped");
                        enum_menu(ui, "when-stopped", &params.when_stopped, setter);
                        ui.end_row();

                        ui.label("Blend");
                        ui.add(ParamSlider::for_param(&params.blend, setter).with_width(80.0));
                        ui.label("Reflect");
                        ui.add(ParamSlider::for_param(&params.reflect, setter).with_width(80.0));
                        ui.end_row();

                        ui.label("Size");
                        ui.add(ParamSlider::for_param(&params.size, setter).with_width(80.0));
                        ui.label("Background");
                        enum_menu(ui, "background", &params.background, setter);
                        ui.end_row();
                    });

                ui.horizontal_wrapped(|ui| {
                    toggle(ui, &params.sync_changes, setter)
                        .on_hover_text("Finish the current row before switching to another move");
                    toggle(ui, &params.mirror, setter);
                    toggle(ui, &params.pixel_art, setter)
                        .on_hover_text("Sharp pixels instead of smooth scaling");
                });

                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    toggle(ui, &params.notes_select_moves, setter).on_hover_text(
                        "A note-on picks a move: the base note plays the first move, the next \
                         semitone the second, and so on",
                    );
                    ui.label("starting at");
                    ui.add(ParamSlider::for_param(&params.base_note, setter).with_width(60.0));
                });
                ui.horizontal_wrapped(|ui| {
                    toggle(ui, &params.midi_thru, setter)
                        .on_hover_text("Send incoming MIDI on to the MIDI output");
                    toggle(ui, &params.audio_thru, setter)
                        .on_hover_text("Send incoming audio on to the output. Off outputs silence");
                });

                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Rescan").on_hover_text("Look for new sprite sheets").clicked() {
                        self.catalog = sheet::scan();
                        self.load_selected();
                    }
                    if ui.button("Open dancer folder").clicked() {
                        open_folder(&sheet::user_dancer_dir());
                    }
                    let count = self.catalog.len().saturating_sub(1);
                    ui.label(format!(
                        "{count} sprite sheet{} found",
                        if count == 1 { "" } else { "s" }
                    ));
                });
                ui.label(RichText::new(display_path(&sheet::user_dancer_dir())).small().weak());
            });

        if let Some(status) = &self.status {
            ui.colored_label(ui.visuals().warn_fg_color, status);
        }
    }

    fn dancer_menu(&mut self, ui: &mut Ui) {
        let selected = self.params.selected_dancer();
        let label = self
            .catalog
            .iter()
            .find(|entry| entry.id == selected)
            .map_or_else(|| selected.clone(), SheetEntry::label);

        let mut choice = None;
        egui::ComboBox::from_id_salt("dancer")
            .width(150.0)
            .selected_text(label)
            .show_ui(ui, |ui| {
                for entry in &self.catalog {
                    if ui
                        .selectable_label(entry.id == selected, entry.label())
                        .clicked()
                    {
                        choice = Some(entry.clone());
                    }
                }
            })
            .response
            .on_hover_text("Dancer");

        if let Some(entry) = choice {
            self.select(entry);
        }
    }

    fn move_menu(&mut self, ui: &mut Ui, setter: &ParamSetter) {
        let Some(dancer) = &self.dancer else {
            return;
        };
        let names = &dancer.move_names;
        let active = self.shared.active_move.load(Ordering::Relaxed) % names.len();
        let notes = self.params.notes_select_moves.value();
        let base_note = self.params.base_note.value();

        let mut choice = None;
        egui::ComboBox::from_id_salt("move")
            .width(140.0)
            .selected_text(&names[active])
            .show_ui(ui, |ui| {
                for (index, name) in names.iter().enumerate() {
                    let note = base_note + index as i32;
                    let label = if notes && index < MAX_MOVES && note <= 127 {
                        format!("{name}  ({})", note_name(note))
                    } else {
                        name.clone()
                    };
                    if ui.selectable_label(index == active, label).clicked() {
                        choice = Some(index);
                    }
                }
            })
            .response
            .on_hover_text("Dance move");

        if let Some(index) = choice {
            // A re-selected move does not change the parameter, so set the move directly too.
            self.shared.active_move.store(index, Ordering::Relaxed);
            if index < MAX_MOVES {
                let param = &self.params.dance_move;
                setter.begin_set_parameter(param);
                setter.set_parameter(param, index as i32 + 1);
                setter.end_set_parameter(param);
            }
        }
    }

    fn midi_light(&mut self, ui: &mut Ui) {
        let now = Instant::now();
        let events = self.shared.midi_events.load(Ordering::Relaxed);
        if events != self.midi_events_seen {
            self.midi_events_seen = events;
            self.midi_light_until = Some(now + Duration::from_millis(150));
        }
        let lit = self.midi_light_until.is_some_and(|until| now < until);

        let (rect, response) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        let color = if lit {
            Color32::from_rgb(90, 230, 120)
        } else {
            ui.visuals().widgets.inactive.bg_fill
        };
        ui.painter().circle_filled(rect.center(), 4.5, color);

        let last_note = self.shared.last_note.load(Ordering::Relaxed);
        response.on_hover_text(if last_note >= 0 {
            format!("MIDI input. Last note: {}", note_name(last_note))
        } else {
            String::from("MIDI input")
        });
    }

    fn draw_stage(&mut self, ui: &Ui, rect: Rect, response: &egui::Response) {
        let background = self.params.background.value();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, background_color(background));

        // Dragging moves the dancer around, double-clicking puts it back in the middle.
        if response.dragged() || response.double_clicked() {
            if let Ok(mut offset) = self.params.offset.write() {
                let delta = response.drag_delta();
                offset.0 = (offset.0 + delta.x / rect.width()).clamp(-0.5, 0.5);
                offset.1 = (offset.1 + delta.y / rect.height()).clamp(-0.5, 0.5);
                if response.double_clicked() {
                    *offset = (0.0, 0.0);
                }
            }
        }
        // Like in Fruity Dance, the last row plays while the dancer is held with the mouse.
        let held = response.is_pointer_button_down_on();

        let when_stopped = self.params.when_stopped.value();
        let (beat, playing) = self
            .clock
            .tick(self.shared.snapshot(), when_stopped, Instant::now());

        self.ensure_textures(ui.ctx());
        let Some(dancer) = &self.dancer else {
            let text = if self.loading.is_some() { "Loading…" } else { "No dancer" };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(16.0),
                text_color(background),
            );
            return;
        };
        let sheet = &dancer.sheet;

        // Which row and frame to show.
        let position = beat * self.params.speed.value().multiplier() / BEATS_PER_ROW;
        let cycle = position.floor();
        let frame_position = (position - cycle) * FRAMES_PER_ROW as f64;
        let frame = (frame_position as usize).min(FRAMES_PER_ROW - 1);
        let next_frame = (frame + 1) % FRAMES_PER_ROW;
        let between = frame_position.fract() as f32;

        let dance_row =
            sheet.move_rows[self.shared.active_move.load(Ordering::Relaxed) % sheet.move_rows.len()];
        let wanted = if held {
            sheet.held_row.unwrap_or(dance_row)
        } else if !playing && when_stopped == StoppedMode::Idle {
            0
        } else {
            dance_row
        };
        let wait_for_row_end = self.params.sync_changes.value() && held == self.was_held;
        self.was_held = held;
        let row = self
            .animator
            .row(wanted, cycle as i64, wait_for_row_end)
            .min(sheet.rows.len() - 1);

        // Where to draw it: fit the cell (plus room for the reflection) into the stage.
        let reflect = self.params.reflect.value();
        let depth = if reflect > 0.0 { REFLECTION_DEPTH } else { 0.0 };
        let [cell_width, cell_height] = sheet.rows[row].frames[frame].size.map(|side| side as f32);
        let room = rect.shrink(12.0);
        let mut scale = (room.width() / cell_width).min(room.height() / (cell_height * (1.0 + depth)))
            * self.params.size.value();
        if dancer.pixel_art && scale >= 1.0 {
            scale = scale.floor();
        }
        let size = vec2(cell_width, cell_height) * scale;

        let offset = self.params.offset.read().map_or((0.0, 0.0), |offset| *offset);
        let pixels_per_point = ui.ctx().pixels_per_point();
        let snap = |value: f32| (value * pixels_per_point).round() / pixels_per_point;
        let center_x = rect.center().x + offset.0 * rect.width();
        let floor_y = rect.center().y + size.y * (1.0 - depth) / 2.0 + offset.1 * rect.height();
        let body = Rect::from_min_size(
            pos2(snap(center_x - size.x / 2.0), snap(floor_y - size.y)),
            size,
        );

        let uv = if self.params.mirror.value() {
            Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0))
        } else {
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))
        };
        let textures = &dancer.textures[row];
        // Blend fades the next frame in over the current one.
        let fade_in = self.params.blend.value() * between;

        if depth > 0.0 {
            let reflection = Rect::from_min_max(
                body.left_bottom(),
                pos2(body.right(), body.bottom() + size.y * depth),
            );
            let flipped = Rect::from_min_max(pos2(uv.min.x, 1.0), pos2(uv.max.x, 1.0 - depth));
            let top = Color32::WHITE.gamma_multiply(0.6 * reflect);
            painter.add(quad(textures[frame].id(), reflection, flipped, top, Color32::TRANSPARENT));
            if fade_in > 0.0 {
                let top = top.gamma_multiply(fade_in);
                painter.add(quad(textures[next_frame].id(), reflection, flipped, top, Color32::TRANSPARENT));
            }
        }

        painter.add(quad(textures[frame].id(), body, uv, Color32::WHITE, Color32::WHITE));
        if fade_in > 0.0 {
            let tint = Color32::WHITE.gamma_multiply(fade_in);
            painter.add(quad(textures[next_frame].id(), body, uv, tint, tint));
        }

        if self.loading.is_some() {
            painter.text(
                rect.left_bottom() + vec2(8.0, -8.0),
                Align2::LEFT_BOTTOM,
                "Loading…",
                FontId::proportional(12.0),
                text_color(background),
            );
        }
    }
}

/// The beat the dancer is on. While the host plays it follows the host's song position, smoothed
/// so the frames advance evenly between audio blocks. While stopped it free-runs at the last tempo,
/// unless the dancer is frozen.
#[derive(Default)]
struct DanceClock {
    beat: f64,
    last_tick: Option<Instant>,
}

impl DanceClock {
    fn tick(&mut self, transport: TransportSnapshot, when_stopped: StoppedMode, now: Instant) -> (f64, bool) {
        let elapsed = self
            .last_tick
            .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64())
            .min(0.25);
        self.last_tick = Some(now);
        let beats_per_second = transport.tempo / 60.0;

        let age = transport.age.filter(|age| *age < STALE_TRANSPORT);
        let playing = transport.playing && age.is_some();
        if let (true, Some(age)) = (playing, age) {
            let target = transport.beat + age.as_secs_f64() * beats_per_second;
            let predicted = self.beat + elapsed * beats_per_second;
            let error = target - predicted;
            // Ease towards the host's position, but jump after a seek or a loop.
            self.beat = if error.abs() > 0.5 {
                target
            } else {
                predicted + error * (elapsed * 10.0).min(1.0)
            };
        } else if when_stopped != StoppedMode::Freeze {
            self.beat += elapsed * beats_per_second;
        }

        (self.beat, playing)
    }
}

/// Keeps track of the row on screen, so that with "Sync changes" a new move only starts once the
/// current row has played to its end.
#[derive(Default)]
struct Animator {
    row: Option<usize>,
    cycle: Option<i64>,
}

impl Animator {
    fn row(&mut self, wanted: usize, cycle: i64, wait_for_row_end: bool) -> usize {
        let new_cycle = self.cycle != Some(cycle);
        self.cycle = Some(cycle);
        let row = match self.row {
            Some(current) if current != wanted && wait_for_row_end && !new_cycle => current,
            _ => wanted,
        };
        self.row = Some(row);
        row
    }
}

/// A textured rectangle whose color (and with it opacity) fades from `top` to `bottom`.
fn quad(texture: TextureId, rect: Rect, uv: Rect, top: Color32, bottom: Color32) -> Shape {
    let mut mesh = Mesh::with_texture(texture);
    mesh.vertices.extend([
        Vertex { pos: rect.left_top(), uv: uv.left_top(), color: top },
        Vertex { pos: rect.right_top(), uv: uv.right_top(), color: top },
        Vertex { pos: rect.left_bottom(), uv: uv.left_bottom(), color: bottom },
        Vertex { pos: rect.right_bottom(), uv: uv.right_bottom(), color: bottom },
    ]);
    mesh.indices.extend([0, 1, 2, 2, 1, 3]);
    Shape::mesh(mesh)
}

fn toggle(ui: &mut Ui, param: &BoolParam, setter: &ParamSetter) -> egui::Response {
    let mut value = param.value();
    let response = ui.checkbox(&mut value, param.name());
    if response.changed() {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, value);
        setter.end_set_parameter(param);
    }
    response
}

fn enum_menu<E: Enum + PartialEq + 'static>(
    ui: &mut Ui,
    id: &str,
    param: &EnumParam<E>,
    setter: &ParamSetter,
) {
    let names = E::variants();
    let current = param.value().to_index();
    let mut choice = None;
    egui::ComboBox::from_id_salt(id)
        .selected_text(names[current])
        .show_ui(ui, |ui| {
            for (index, name) in names.iter().enumerate() {
                if ui.selectable_label(index == current, *name).clicked() {
                    choice = Some(index);
                }
            }
        });

    if let Some(index) = choice.filter(|&index| index != current) {
        setter.begin_set_parameter(param);
        setter.set_parameter(param, E::from_index(index));
        setter.end_set_parameter(param);
    }
}

fn note_name(note: i32) -> String {
    format!("{}{}", util::NOTES[note.rem_euclid(12) as usize], note.div_euclid(12) - 1)
}

fn background_color(background: Background) -> Color32 {
    match background {
        Background::Dark => Color32::from_rgb(30, 30, 38),
        Background::Black => Color32::BLACK,
        Background::White => Color32::WHITE,
        Background::Green => Color32::from_rgb(0, 255, 0),
        Background::Blue => Color32::from_rgb(0, 0, 255),
        Background::Magenta => Color32::from_rgb(255, 0, 255),
    }
}

fn text_color(background: Background) -> Color32 {
    match background {
        Background::White | Background::Green => Color32::from_gray(30),
        _ => Color32::from_gray(225),
    }
}

/// The path with the home folder shortened to `~`.
fn display_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.as_deref().and_then(|home| path.strip_prefix(home).ok()) {
        Some(relative) => format!("~/{}", relative.display()),
        None => path.display().to_string(),
    }
}

fn open_folder(dir: &Path) {
    if let Err(err) = std::fs::create_dir_all(dir) {
        nih_log!("Could not create {}: {err}", dir.display());
        return;
    }
    match std::process::Command::new("xdg-open").arg(dir).spawn() {
        // Reap the child so it does not linger as a zombie.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(err) => nih_log!("Could not open {}: {err}", dir.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transport(beat: f64, playing: bool, age_ms: Option<u64>) -> TransportSnapshot {
        TransportSnapshot {
            beat,
            tempo: 120.0,
            playing,
            age: age_ms.map(Duration::from_millis),
        }
    }

    #[test]
    fn clock_jumps_to_the_host_and_then_follows_it() {
        let start = Instant::now();
        let mut clock = DanceClock::default();
        let (beat, playing) = clock.tick(transport(8.0, true, Some(0)), StoppedMode::Idle, start);
        assert!(playing);
        assert_eq!(beat, 8.0);

        // 120 BPM is two beats per second, so 100 ms later the host is 0.2 beats further.
        let later = start + Duration::from_millis(100);
        let (beat, _) = clock.tick(transport(8.2, true, Some(0)), StoppedMode::Idle, later);
        assert!((beat - 8.2).abs() < 1e-9);
    }

    #[test]
    fn clock_free_runs_or_freezes_while_stopped() {
        let start = Instant::now();
        let later = start + Duration::from_millis(250);

        let mut running = DanceClock::default();
        running.tick(transport(0.0, false, Some(0)), StoppedMode::Dance, start);
        let (beat, playing) = running.tick(transport(0.0, false, Some(0)), StoppedMode::Dance, later);
        assert!(!playing);
        assert!((beat - 0.5).abs() < 1e-9);

        let mut frozen = DanceClock::default();
        frozen.tick(transport(0.0, false, None), StoppedMode::Freeze, start);
        let (beat, _) = frozen.tick(transport(0.0, false, None), StoppedMode::Freeze, later);
        assert_eq!(beat, 0.0);
    }

    #[test]
    fn stale_transport_counts_as_stopped() {
        let mut clock = DanceClock::default();
        let (_, playing) = clock.tick(transport(4.0, true, Some(2_000)), StoppedMode::Idle, Instant::now());
        assert!(!playing);
    }

    #[test]
    fn synced_move_changes_wait_for_the_end_of_the_row() {
        let mut animator = Animator::default();
        assert_eq!(animator.row(1, 0, true), 1);
        // Same cycle: keep playing row 1.
        assert_eq!(animator.row(3, 0, true), 1);
        // Next cycle: switch.
        assert_eq!(animator.row(3, 1, true), 3);
        // Without sync the switch is immediate.
        assert_eq!(animator.row(2, 1, false), 2);
    }

    #[test]
    fn note_names_match_the_base_note_parameter() {
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(61), "C#4");
        assert_eq!(note_name(0), "C-1");
    }
}
