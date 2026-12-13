//! The dancer on a stage: loads the selected dancer (a sprite sheet or a VRM model), keeps it in
//! time with the music and draws it. The plugin editor and the desktop dancer window both use it,
//! each with its own OpenGL context.

use crate::harmony::Mood;
use crate::catalog::{self, DancerEntry, Kind};
use crate::params::{Background, DancerParams, StoppedMode};
use crate::sheet::{self, DecodedSheet, FRAMES_PER_ROW};
use crate::shared::{SharedState, TransportSnapshot};
use crate::vrm::dance::{self, Timing};
use crate::vrm::motion::Motion;
use crate::vrm::performer::Performer;
use crate::vrm::render::{self, Placement, Renderer, Spotlights};
use crate::vrm::Model;
use nih_plug_egui::egui::{
    self, epaint::Vertex, pos2, vec2, Align2, Color32, FontId, ImageData, Mesh, Painter, Pos2,
    Rect, Shape, TextureFilter, TextureHandle, TextureId, TextureOptions,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How many beats one row of eight frames lasts at 1x speed.
const BEATS_PER_ROW: f64 = 2.0;
/// How much of the dancer the floor reflection shows, as a fraction of its height.
const REFLECTION_DEPTH: f32 = 0.35;
/// Blocks older than this mean the host stopped calling the plugin (stopped, bypassed, asleep).
const STALE_TRANSPORT: Duration = Duration::from_millis(500);
/// While the transport is stopped, notes played live make the dancer dance until this many beats
/// after the last one ends.
const LIVE_NOTE_BEATS: f64 = 2.0;
/// Held notes stop counting after this long without any note starting or ending, in case a
/// note's end got lost (while the plugin was bypassed, say).
const HELD_NOTE_LIMIT: Duration = Duration::from_secs(30);
/// Space kept free around the dancer, in points.
const MARGIN: f32 = 12.0;

/// Everything about the dancer that can change from frame to frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewSettings {
    pub dancer: String,
    pub active_move: usize,
    pub speed: f64,
    pub sync_changes: bool,
    pub mirror: bool,
    pub blend: f32,
    pub reflect: f32,
    pub size: f32,
    pub when_stopped: StoppedMode,
    pub pixel_art: bool,
    /// Where the dancer stands, as an offset from the stage center in fractions of its size.
    pub offset: (f32, f32),
    /// The feel of the chord that plays, when moves follow the harmony. Tints 3D faces.
    pub mood: Mood,
    /// Colored lights on 3D dancers, set by the editor. The desktop dancer goes without.
    #[serde(skip)]
    pub spotlights: Spotlights,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            dancer: String::from(crate::params::BUILTIN_DANCER),
            active_move: crate::shared::DEFAULT_MOVE,
            speed: 1.0,
            sync_changes: true,
            mirror: false,
            blend: 0.0,
            reflect: 0.25,
            size: 0.9,
            when_stopped: StoppedMode::Idle,
            pixel_art: false,
            offset: (0.0, 0.0),
            mood: Mood::Neutral,
            spotlights: Spotlights::default(),
        }
    }
}

impl ViewSettings {
    pub fn from_params(params: &DancerParams, shared: &SharedState) -> Self {
        Self {
            dancer: params.selected_dancer(),
            active_move: shared.active_move.load(Ordering::Relaxed),
            speed: params.speed.value().multiplier(),
            sync_changes: params.sync_changes.value(),
            mirror: params.mirror.value(),
            blend: params.blend.value(),
            reflect: params.reflect.value(),
            size: params.size.value(),
            when_stopped: params.when_stopped.value(),
            pixel_art: params.pixel_art.value(),
            offset: params.offset.read().map_or((0.0, 0.0), |offset| *offset),
            mood: if params.follow_harmony.value() {
                shared.harmony().chord.map_or(Mood::Neutral, |chord| chord.quality.mood())
            } else {
                Mood::Neutral
            },
            spotlights: Spotlights::default(),
        }
    }
}

/// The dancer on show.
enum Shown {
    Sheet {
        sheet: Arc<DecodedSheet>,
        /// The frames uploaded to the GPU, indexed `[row][frame]`. Empty until the first frame
        /// drawn in the current OpenGL context.
        textures: Vec<Vec<TextureHandle>>,
        pixel_art: bool,
    },
    Model {
        performer: Box<Performer>,
        renderer: Arc<Mutex<Renderer>>,
        /// Dances from motion files, played after the built-in moves.
        motions: Arc<[Motion]>,
    },
}

impl Shown {
    fn id(&self) -> &str {
        match self {
            Shown::Sheet { sheet, .. } => &sheet.id,
            Shown::Model { performer, .. } => &performer.model().id,
        }
    }

    fn row_count(&self) -> usize {
        match self {
            Shown::Sheet { sheet, .. } => sheet.rows.len(),
            Shown::Model { motions, .. } => dance::MOTION_ROW + motions.len(),
        }
    }

    fn held_row(&self) -> Option<usize> {
        match self {
            Shown::Sheet { sheet, .. } => sheet.held_row,
            Shown::Model { .. } => Some(dance::HELD_ROW),
        }
    }

    /// The row of the `index`th dance move, wrapping around.
    fn move_row(&self, index: usize) -> usize {
        match self {
            Shown::Sheet { sheet, .. } => sheet.move_rows[index % sheet.move_rows.len()],
            Shown::Model { motions, .. } => {
                // The built-in moves, then the motions; the held row sits between them.
                let index = index % (dance::HELD_ROW + motions.len());
                if index < dance::HELD_ROW {
                    index
                } else {
                    dance::MOTION_ROW + index - dance::HELD_ROW
                }
            }
        }
    }

    fn move_names(&self) -> Vec<String> {
        match self {
            Shown::Sheet { sheet, .. } => sheet.move_names(),
            Shown::Model { motions, .. } => dance::move_names()
                .into_iter()
                .chain(motions.iter().map(|motion| motion.name.replace('_', " ")))
                .collect(),
        }
    }
}

enum Loaded {
    Sheet(DecodedSheet),
    /// A model, the motions from the dancer folders, and what went wrong reading some of them.
    Model(Arc<Model>, Arc<[Motion]>, Option<String>),
}

/// A dancer being loaded on a background thread.
struct Loading {
    id: String,
    result: Arc<Mutex<Option<Result<Loaded, String>>>>,
}

pub struct DancerView {
    /// The built-in dancer followed by the dancers found on disk.
    catalog: Vec<DancerEntry>,
    shown: Option<Shown>,
    move_names: Vec<String>,
    loading: Option<Loading>,
    /// A problem with the selected dancer.
    status: Option<String>,
    clock: DanceClock,
    animator: Animator,
    was_held: bool,
    last_frame: Option<Instant>,
    /// Renderers of models no longer shown, whose GPU resources are freed during the next paint.
    retired: Arc<Mutex<Vec<Renderer>>>,
}

impl Default for DancerView {
    fn default() -> Self {
        Self::new()
    }
}

impl DancerView {
    pub fn new() -> Self {
        Self {
            catalog: Vec::new(),
            shown: None,
            move_names: Vec::new(),
            loading: None,
            status: None,
            clock: DanceClock::default(),
            animator: Animator::default(),
            was_held: false,
            last_frame: None,
            retired: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Forgets everything that belonged to the previous OpenGL context. Call it whenever the
    /// window (and with it the context) is created again.
    pub fn new_context(&mut self) {
        match &mut self.shown {
            Some(Shown::Sheet { textures, .. }) => textures.clear(),
            Some(Shown::Model { performer, renderer, .. }) => {
                *renderer = Arc::new(Mutex::new(Renderer::new(performer.model().clone())));
            }
            None => {}
        }
        // Their resources went away with the old context.
        self.retired = Arc::new(Mutex::new(Vec::new()));
        self.clock = DanceClock::default();
        self.last_frame = None;
    }

    /// Looks for dancers again, and for motions, which a 3D dancer on show then loads anew.
    pub fn rescan(&mut self) {
        self.catalog = catalog::scan();
        if let Some(shown @ Shown::Model { .. }) = &self.shown {
            let id = shown.id().to_owned();
            if let Some(entry) = self.catalog.iter().find(|entry| entry.id == id).cloned() {
                self.start_loading(entry);
            }
        }
    }

    /// Whether the dancer on show is a 3D model.
    pub fn shows_model(&self) -> bool {
        matches!(self.shown, Some(Shown::Model { .. }))
    }

    pub fn catalog(&self) -> &[DancerEntry] {
        &self.catalog
    }

    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub fn set_status(&mut self, status: Option<String>) {
        self.status = status;
    }

    /// The moves of the dancer on show.
    pub fn move_names(&self) -> &[String] {
        &self.move_names
    }

    /// Who made the model on show and its license, for VRM models.
    pub fn credits(&self) -> Option<String> {
        match &self.shown {
            Some(Shown::Model { performer, .. }) => Some(performer.model().meta.summary()),
            _ => None,
        }
    }

    /// Picks up a finished load and starts loading `wanted` if it is neither shown nor loading.
    /// Returns the new move names when a dancer has just been shown.
    pub fn update(&mut self, wanted: &str) -> Option<Vec<String>> {
        let shown_now = self.poll_loading();

        let entry = if wanted == crate::params::BUILTIN_DANCER {
            DancerEntry::builtin()
        } else {
            match self.catalog.iter().find(|entry| entry.id == wanted) {
                Some(entry) => entry.clone(),
                None => {
                    if self.status.is_none() {
                        self.status = Some(format!(
                            "Dancer \"{wanted}\" is not in {}. Showing the built-in dancer instead.",
                            catalog::display_path(&catalog::user_dancer_dir())
                        ));
                    }
                    DancerEntry::builtin()
                }
            }
        };
        let shown = self.shown.as_ref().is_some_and(|shown| shown.id() == entry.id);
        let pending = self.loading.as_ref().is_some_and(|loading| loading.id == entry.id);
        if !shown && !pending {
            self.start_loading(entry);
        }
        shown_now.then(|| self.move_names.clone())
    }

    fn start_loading(&mut self, entry: DancerEntry) {
        let result = Arc::new(Mutex::new(None));
        let id = entry.id.clone();
        let slot = result.clone();
        let spawned = std::thread::Builder::new()
            .name(String::from("fossy-dancer-loader"))
            .spawn(move || {
                let loaded = match (entry.kind(), &entry.path) {
                    (Kind::Model, Some(path)) => Model::load(path, &entry.id).map(|model| {
                        let (motions, problem) = load_motions();
                        Loaded::Model(Arc::new(model), motions, problem)
                    }),
                    _ => sheet::load(&entry).map(Loaded::Sheet),
                };
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(loaded);
                }
            });

        match spawned {
            Ok(_) => self.loading = Some(Loading { id, result }),
            Err(err) => self.status = Some(format!("Could not start loading the dancer: {err}")),
        }
    }

    /// Returns whether a dancer was just shown.
    fn poll_loading(&mut self) -> bool {
        let result = {
            let Some(loading) = &self.loading else {
                return false;
            };
            let Ok(mut slot) = loading.result.try_lock() else {
                return false;
            };
            let Some(result) = slot.take() else {
                return false;
            };
            result
        };
        self.loading = None;

        match result {
            Ok(loaded) => {
                self.retire_model();
                self.status = None;
                self.shown = Some(match loaded {
                    Loaded::Sheet(sheet) => {
                        self.status = sheet.warning.clone();
                        Shown::Sheet {
                            sheet: Arc::new(sheet),
                            textures: Vec::new(),
                            pixel_art: false,
                        }
                    }
                    Loaded::Model(model, motions, problem) => {
                        self.status = model.warning.clone().or(problem);
                        let mut performer = Box::new(Performer::new(model.clone()));
                        performer.set_motions(motions.clone());
                        Shown::Model {
                            renderer: Arc::new(Mutex::new(Renderer::new(model))),
                            performer,
                            motions,
                        }
                    }
                });
                self.move_names = self.shown.as_ref().map(Shown::move_names).unwrap_or_default();
                self.animator = Animator::default();
                true
            }
            Err(err) => {
                self.status = Some(err);
                if self.shown.is_none() {
                    self.start_loading(DancerEntry::builtin());
                }
                false
            }
        }
    }

    fn retire_model(&mut self) {
        if let Some(Shown::Model { renderer, .. }) = self.shown.take() {
            if let Ok(renderer) = Arc::try_unwrap(renderer) {
                if let (Ok(renderer), Ok(mut retired)) = (renderer.into_inner(), self.retired.lock()) {
                    retired.push(renderer);
                }
            }
        }
    }

    fn ensure_textures(&mut self, ctx: &egui::Context, pixel_art: bool) {
        let Some(Shown::Sheet {
            sheet,
            textures,
            pixel_art: uploaded_pixel_art,
        }) = &mut self.shown
        else {
            return;
        };
        if !textures.is_empty() && *uploaded_pixel_art == pixel_art {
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
        let id = &sheet.id;
        *textures = sheet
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
        *uploaded_pixel_art = pixel_art;
    }

    /// Makes a model's hair and clothes swing as if it had been moved by `offset`, in fractions
    /// of its height (for a dragged desktop window).
    pub fn shake(&mut self, offset: egui::Vec2) {
        if let Some(Shown::Model { performer, .. }) = &mut self.shown {
            let height = performer.model().bounds.1.y;
            performer.shake(glam::Vec3::new(offset.x, -offset.y, 0.0) * height);
        }
    }

    /// Draws the dancer into `rect`. `held` plays the held row; `text_color` is for messages.
    /// Returns the rectangle the dancer occupies.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        painter: &Painter,
        rect: Rect,
        settings: &ViewSettings,
        transport: TransportSnapshot,
        held: bool,
        text_color: Color32,
        now: Instant,
    ) -> Option<Rect> {
        let (beat, dancing) = self.clock.tick(transport, settings.when_stopped, now);
        let dt = self
            .last_frame
            .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32());
        self.last_frame = Some(now);
        self.free_retired(painter, rect);

        self.ensure_textures(painter.ctx(), settings.pixel_art);
        let Some(shown) = &self.shown else {
            let text = if self.loading.is_some() { "Loading…" } else { "No dancer" };
            painter.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(16.0), text_color);
            return None;
        };

        // Which row, and how far into it.
        let position = beat * settings.speed / BEATS_PER_ROW;
        let cycle = position.floor();
        let dance_row = shown.move_row(settings.active_move);
        let wanted = if held {
            shown.held_row().unwrap_or(dance_row)
        } else if !dancing && settings.when_stopped == StoppedMode::Idle {
            0
        } else {
            dance_row
        };
        let wait_for_row_end = settings.sync_changes && held == self.was_held;
        self.was_held = held;
        let row = self
            .animator
            .row(wanted, cycle as i64, wait_for_row_end)
            .min(shown.row_count() - 1);

        // The cell to fit into the stage, and where its floor is (a fraction of its height).
        let (cell, floor) = match shown {
            Shown::Sheet { sheet, .. } => {
                let [width, height] = sheet.rows[row].frames[0].size.map(|side| side as f32);
                (vec2(width, height), 1.0)
            }
            Shown::Model { .. } => {
                let framing = render::framing();
                (vec2(framing.aspect, 1.0), framing.floor)
            }
        };
        let layout = Layout::new(rect, cell, floor, settings, painter.ctx().pixels_per_point());

        let drawn = match self.shown.as_mut().expect("checked above") {
            Shown::Sheet { textures, .. } => {
                let frame_position = (position - cycle) * FRAMES_PER_ROW as f64;
                let frame = (frame_position as usize).min(FRAMES_PER_ROW - 1);
                let between = frame_position.fract() as f32;
                draw_sheet(painter, &layout, &textures[row], frame, between, settings);
                layout.body
            }
            Shown::Model { performer, renderer, .. } => {
                let timing = Timing {
                    phase: (position - cycle) as f32,
                    cycle: cycle as i64,
                };
                performer.set_mood(settings.mood);
                let frame = performer.update(row, timing, dt);
                if let Some(error) = renderer.lock().ok().and_then(|renderer| renderer.error().map(str::to_owned)) {
                    self.status = Some(error);
                }
                let placement = Placement {
                    body: layout.body,
                    reflection: layout.reflection.map(|reflection| (reflection, REFLECTION_DEPTH, 0.6 * settings.reflect)),
                    mirror: settings.mirror,
                    pixel_art: settings.pixel_art,
                    spotlights: settings.spotlights,
                };
                let renderer = renderer.clone();
                painter.add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                        if let Ok(mut renderer) = renderer.lock() {
                            renderer.paint(painter.gl(), &info, &frame, &placement);
                        }
                    })),
                });
                layout.body
            }
        };

        if self.loading.is_some() {
            painter.text(
                rect.left_bottom() + vec2(8.0, -8.0),
                Align2::LEFT_BOTTOM,
                "Loading…",
                FontId::proportional(12.0),
                text_color,
            );
        }
        Some(drawn)
    }

    /// Frees the GPU resources of models that are no longer shown, from a paint callback, where
    /// their OpenGL context is current.
    fn free_retired(&self, painter: &Painter, rect: Rect) {
        if self.retired.lock().map_or(true, |retired| retired.is_empty()) {
            return;
        }
        let retired = self.retired.clone();
        painter.add(egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |_info, painter| {
                if let Ok(mut retired) = retired.lock() {
                    for mut renderer in retired.drain(..) {
                        renderer.destroy(painter.gl());
                    }
                }
            })),
        });
    }
}

/// Reads the motion files in the dancer folders, and says which could not be read.
fn load_motions() -> (Arc<[Motion]>, Option<String>) {
    let mut motions = Vec::new();
    let mut failed = Vec::new();
    for path in catalog::motion_files() {
        match Motion::load(&path) {
            Ok(motion) => motions.push(motion),
            Err(_) => failed.push(catalog::motion_name(&path)),
        }
    }
    let problem = (!failed.is_empty()).then(|| {
        format!(
            "Could not use these motions: {}. Camera and face-only motions have no moves, and BVH and FBX motions need an animated human skeleton.",
            failed.join(", ")
        )
    });
    (Arc::from(motions), problem)
}

/// Where the dancer and its reflection go.
struct Layout {
    body: Rect,
    reflection: Option<Rect>,
    /// The part of the cell the reflection mirrors, as a fraction of its height.
    uv_flipped: Option<Rect>,
}

impl Layout {
    /// Fits a cell of size `cell` whose floor is `floor` of its height down, plus room for the
    /// reflection, into `rect`.
    fn new(rect: Rect, cell: egui::Vec2, floor: f32, settings: &ViewSettings, pixels_per_point: f32) -> Self {
        let depth = if settings.reflect > 0.0 { REFLECTION_DEPTH } else { 0.0 };
        // Heights in units of the cell height: above the floor, and below it.
        let below = if depth > 0.0 { depth } else { 1.0 - floor };
        let room = rect.shrink(MARGIN);
        let mut scale = (room.width() / cell.x).min(room.height() / (cell.y * (floor + below))) * settings.size;
        if settings.pixel_art && scale >= 1.0 && floor >= 1.0 {
            scale = scale.floor();
        }
        let size = cell * scale;

        let snap = |value: f32| (value * pixels_per_point).round() / pixels_per_point;
        let center_x = rect.center().x + settings.offset.0 * rect.width();
        let floor_y = rect.center().y + size.y * (floor - below) / 2.0 + settings.offset.1 * rect.height();
        let body = Rect::from_min_size(
            pos2(snap(center_x - size.x / 2.0), snap(floor_y - size.y * floor)),
            size,
        );
        let reflection = (depth > 0.0).then(|| {
            let top = body.top() + size.y * floor;
            Rect::from_min_max(pos2(body.left(), top), pos2(body.right(), top + size.y * depth))
        });
        Self {
            body,
            reflection,
            uv_flipped: (depth > 0.0).then(|| Rect::from_min_max(pos2(0.0, 1.0), pos2(1.0, 1.0 - depth))),
        }
    }
}

fn draw_sheet(
    painter: &Painter,
    layout: &Layout,
    textures: &[TextureHandle],
    frame: usize,
    between: f32,
    settings: &ViewSettings,
) {
    let next_frame = (frame + 1) % FRAMES_PER_ROW;
    let uv = if settings.mirror {
        Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0))
    } else {
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))
    };
    // Blend fades the next frame in over the current one.
    let fade_in = settings.blend * between;

    if let (Some(reflection), Some(flipped)) = (layout.reflection, layout.uv_flipped) {
        let flipped = Rect::from_min_max(pos2(uv.min.x, flipped.min.y), pos2(uv.max.x, flipped.max.y));
        let top = Color32::WHITE.gamma_multiply(0.6 * settings.reflect);
        painter.add(quad(textures[frame].id(), reflection, flipped, top, Color32::TRANSPARENT));
        if fade_in > 0.0 {
            let top = top.gamma_multiply(fade_in);
            painter.add(quad(textures[next_frame].id(), reflection, flipped, top, Color32::TRANSPARENT));
        }
    }

    painter.add(quad(textures[frame].id(), layout.body, uv, Color32::WHITE, Color32::WHITE));
    if fade_in > 0.0 {
        let tint = Color32::WHITE.gamma_multiply(fade_in);
        painter.add(quad(textures[next_frame].id(), layout.body, uv, tint, tint));
    }
}

/// The beat the dancer is on. While the host plays it follows the host's song position, smoothed
/// so the frames advance evenly between audio blocks. While stopped it free-runs at the last tempo,
/// unless the dancer is frozen and no notes are played.
#[derive(Default)]
struct DanceClock {
    beat: f64,
    last_tick: Option<Instant>,
}

impl DanceClock {
    /// Returns the beat, and whether the dancer dances: while the host plays, or while notes are
    /// played live with the transport stopped.
    fn tick(&mut self, transport: TransportSnapshot, when_stopped: StoppedMode, now: Instant) -> (f64, bool) {
        let elapsed = self
            .last_tick
            .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64())
            .min(0.25);
        self.last_tick = Some(now);
        let beats_per_second = transport.tempo / 60.0;

        let age = transport.age.filter(|age| *age < STALE_TRANSPORT);
        let playing = transport.playing && age.is_some();
        let live = age.is_some() && notes_playing(&transport, beats_per_second);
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
        } else if live || when_stopped != StoppedMode::Freeze {
            self.beat += elapsed * beats_per_second;
        }

        (self.beat, playing || live)
    }
}

/// Whether notes are being played: one is held, or the last one ended less than
/// [`LIVE_NOTE_BEATS`] ago.
fn notes_playing(transport: &TransportSnapshot, beats_per_second: f64) -> bool {
    let hold = Duration::from_secs_f64(LIVE_NOTE_BEATS / beats_per_second.max(0.1));
    transport.note_age.is_some_and(|age| {
        age < hold || (transport.notes_held && age < HELD_NOTE_LIMIT)
    })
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

pub fn background_color(background: Background) -> Color32 {
    match background {
        Background::Dark => Color32::from_rgb(30, 30, 38),
        Background::Black => Color32::BLACK,
        Background::White => Color32::WHITE,
        Background::Green => Color32::from_rgb(0, 255, 0),
        Background::Blue => Color32::from_rgb(0, 0, 255),
        Background::Magenta => Color32::from_rgb(255, 0, 255),
    }
}

pub fn text_color(background: Background) -> Color32 {
    match background {
        Background::White | Background::Green => Color32::from_gray(30),
        _ => Color32::from_gray(225),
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
            notes_held: false,
            note_age: None,
        }
    }

    /// The transport stopped, with notes last played `note_age_ms` ago.
    fn notes(held: bool, note_age_ms: u64) -> TransportSnapshot {
        TransportSnapshot {
            notes_held: held,
            note_age: Some(Duration::from_millis(note_age_ms)),
            ..transport(0.0, false, Some(0))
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
    fn notes_played_while_stopped_make_the_dancer_dance() {
        let start = Instant::now();
        let later = start + Duration::from_millis(250);
        for mode in [StoppedMode::Idle, StoppedMode::Freeze] {
            let mut clock = DanceClock::default();
            clock.tick(notes(true, 0), mode, start);
            let (beat, dancing) = clock.tick(notes(true, 5_000), mode, later);
            assert!(dancing, "{mode:?}");
            assert!((beat - 0.5).abs() < 1e-9, "{mode:?}");
        }

        // At 120 BPM the dance goes on for two beats, one second, after the last note ends.
        let mut clock = DanceClock::default();
        assert!(clock.tick(notes(false, 900), StoppedMode::Idle, start).1);
        assert!(!clock.tick(notes(false, 1_100), StoppedMode::Idle, later).1);
        // A note held for longer than anyone plays one was probably never let go of.
        assert!(!clock.tick(notes(true, 31_000), StoppedMode::Idle, later).1);
        // Nothing reaches a plugin the host no longer calls.
        let asleep = TransportSnapshot {
            age: Some(Duration::from_secs(2)),
            ..notes(true, 0)
        };
        assert!(!clock.tick(asleep, StoppedMode::Idle, later).1);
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
    fn the_layout_keeps_sheets_standing_on_the_floor() {
        let settings = ViewSettings {
            reflect: 0.5,
            size: 1.0,
            ..ViewSettings::default()
        };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 600.0));
        let layout = Layout::new(rect, vec2(100.0, 120.0), 1.0, &settings, 1.0);
        let reflection = layout.reflection.unwrap();
        assert_eq!(layout.body.bottom(), reflection.top());
        assert!((reflection.height() - layout.body.height() * REFLECTION_DEPTH).abs() < 1.0);
        assert!(rect.contains_rect(layout.body.union(reflection)));

        // A model's floor sits above the bottom of its image, and the reflection starts there.
        let layout = Layout::new(rect, vec2(0.8, 1.0), 0.9, &settings, 1.0);
        let reflection = layout.reflection.unwrap();
        assert!((layout.body.top() + layout.body.height() * 0.9 - reflection.top()).abs() < 1e-3);
    }
}
