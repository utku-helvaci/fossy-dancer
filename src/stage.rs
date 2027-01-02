//! The dancer on a stage: loads the selected dancer (a sprite sheet or a VRM model), keeps it in
//! time with the music and draws it. The plugin editor and the desktop dancer window both use it,
//! each with its own OpenGL context.

use crate::harmony::Mood;
use crate::catalog::{self, DancerEntry, Kind};
use crate::language::{tr, translated};
use crate::lights::{self, ChordLight, StageLights};
use crate::params::{Background, DancerParams, StoppedMode};
use crate::podium::Podium;
use crate::sheet::{self, DecodedSheet, FRAMES_PER_ROW};
use crate::shared::{SharedState, TransportSnapshot};
use crate::vrm::dance::{self, Timing};
use crate::vrm::motion::Motion;
use crate::vrm::performer::{Frame, Marks, Performer};
use crate::vrm::render::{self, Placement, Renderer};
use crate::vrm::Model;
use glam::Vec3;
use nih_plug_egui::egui::{
    self, epaint::Vertex, pos2, vec2, Align2, Color32, ColorImage, FontId, ImageData, Mesh, Painter,
    Pos2, Rect, Shape, TextureFilter, TextureHandle, TextureId, TextureOptions,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::sync::atomic::{AtomicU8, Ordering};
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
/// What is at least this opaque can be grabbed: the dancer and its podium, but not its
/// reflection or the spotlights' beams.
pub const SOLID_ALPHA: u8 = 110;
/// How far beside the dancer, in points, a mouse button still gets hold of it, so that thin
/// parts are easy to grab.
const GRAB_REACH: f32 = 4.0;
/// Space kept free around the dancer, in points.
const MARGIN: f32 = 12.0;
/// How much of a sprite sheet cell's height the dancer in it takes, for sizing podiums and
/// spotlights to it.
const SPRITE_FIGURE: f32 = 0.9;
/// How far from the middle spotlight beams land without a podium, in dancer heights.
const OPEN_STAGE_REACH: f32 = 0.5;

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
    /// The podium the dancer stands on, if any: [`crate::podium::BUILTIN_PODIUM`] or the id of a
    /// podium file.
    pub podium: Option<String>,
    /// Spotlights in the colors of the chords heard (newest first), if the stage has them.
    pub lights: Option<Vec<ChordLight>>,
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
            podium: None,
            lights: None,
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
            podium: None,
            lights: None,
        }
    }
}

/// A question to the next frame drawn: whether it shows the dancer, or the podium, at a point of
/// the stage.
#[derive(Debug, Clone)]
pub struct Touch {
    at: Pos2,
    answer: Arc<AtomicU8>,
}

impl Touch {
    const OPEN: u8 = 0;
    const DANCER: u8 = 1;
    const NOTHING: u8 = 2;

    pub fn new(at: Pos2) -> Self {
        Self {
            at,
            answer: Arc::new(AtomicU8::new(Self::OPEN)),
        }
    }

    /// Whether the dancer is there. `None` until a frame has been drawn.
    pub fn on_dancer(&self) -> Option<bool> {
        match self.answer.load(Ordering::Acquire) {
            Self::OPEN => None,
            answer => Some(answer == Self::DANCER),
        }
    }

    /// For tests without a drawing.
    #[cfg(test)]
    pub fn at(&self) -> Pos2 {
        self.at
    }

    #[cfg(test)]
    pub fn answer(&self, on_dancer: bool) {
        if on_dancer {
            self.hit();
        }
        self.settle();
    }

    /// Something drawn is there.
    fn hit(&self) {
        self.answer.store(Self::DANCER, Ordering::Release);
    }

    /// Everything is drawn: what has not been hit by now is beside the dancer.
    fn settle(&self) {
        let _ = self
            .answer
            .compare_exchange(Self::OPEN, Self::NOTHING, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// Paints a model, and answers `touch` if the model is there.
fn paint_model(
    rect: Rect,
    renderer: &Arc<Mutex<Renderer>>,
    frame: Arc<Frame>,
    placement: Placement,
    touch: Option<&Touch>,
) -> egui::PaintCallback {
    let (renderer, touch) = (renderer.clone(), touch.cloned());
    egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            if let Ok(mut renderer) = renderer.lock() {
                renderer.paint(painter.gl(), &info, &frame, &placement);
                if let Some(touch) = touch.as_ref().filter(|touch| touch.on_dancer().is_none()) {
                    if renderer.shows(painter.gl(), &info, &placement, touch.at, GRAB_REACH, SOLID_ALPHA) {
                        touch.hit();
                    }
                }
            }
        })),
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

/// The podium on show, with what draws it.
struct ShownPodium {
    podium: Arc<Podium>,
    renderer: Arc<Mutex<Renderer>>,
    /// Its rest pose, placed on the stage.
    frame: Arc<Frame>,
}

impl ShownPodium {
    fn new(podium: Podium) -> Self {
        let frame = Arc::new(podium.model.rest_frame(podium.to_stage));
        Self {
            renderer: Arc::new(Mutex::new(Renderer::new(podium.model.clone()))),
            podium: Arc::new(podium),
            frame,
        }
    }
}

/// A podium being loaded on a background thread.
struct PodiumLoading {
    id: String,
    result: Arc<Mutex<Option<Result<Podium, String>>>>,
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
    podium: Option<ShownPodium>,
    podium_loading: Option<PodiumLoading>,
    /// The podium that could not be loaded, and why.
    podium_failed: Option<(String, String)>,
    lights: StageLights,
    /// Where the 3D dancer's hands and feet were in the last frame, on the stage as drawn.
    marks: Option<Marks>,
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
            podium: None,
            podium_loading: None,
            podium_failed: None,
            lights: StageLights::default(),
            marks: None,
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
        if let Some(podium) = &mut self.podium {
            podium.renderer = Arc::new(Mutex::new(Renderer::new(podium.podium.model.clone())));
        }
        // Their resources went away with the old context.
        self.retired = Arc::new(Mutex::new(Vec::new()));
        self.clock = DanceClock::default();
        self.last_frame = None;
    }

    /// Looks for dancers again, and for motions, which a 3D dancer on show then loads anew.
    pub fn rescan(&mut self) {
        self.catalog = catalog::scan();
        // A podium that was missing may be there now.
        self.podium_failed = None;
        if let Some(shown @ Shown::Model { .. }) = &self.shown {
            let id = shown.id().to_owned();
            if let Some(entry) = self.catalog.iter().find(|entry| entry.id == id).cloned() {
                self.start_loading(entry);
            }
        }
    }

    pub fn catalog(&self) -> &[DancerEntry] {
        &self.catalog
    }

    pub fn status(&self) -> Option<&str> {
        self.status
            .as_deref()
            .or(self.podium_failed.as_ref().map(|(_, problem)| problem.as_str()))
    }

    pub fn set_status(&mut self, status: Option<String>) {
        self.status = status;
    }

    /// The moves of the dancer on show.
    pub fn move_names(&self) -> &[String] {
        &self.move_names
    }

    /// A move's name to show: ours in the language spoken, and those from files as they are.
    pub fn move_label(&self, index: usize) -> Cow<'_, str> {
        let Some(name) = self.move_names.get(index) else {
            return Cow::Borrowed("");
        };
        let ours = match &self.shown {
            Some(Shown::Sheet { sheet, .. }) => sheet.id == crate::params::BUILTIN_DANCER,
            Some(Shown::Model { .. }) => index < dance::HELD_ROW,
            None => false,
        };
        match sheet::number_of_unnamed(name) {
            Some(number) => Cow::Owned(tr!("Move {number}", number)),
            None if ours => Cow::Borrowed(translated(name)),
            None => Cow::Borrowed(name),
        }
    }

    /// Loads what there is something to say about once more, to have it said in the language
    /// spoken now.
    pub fn say_again(&mut self) {
        self.podium_failed = None;
        if self.status.take().is_none() && self.credits().is_none() {
            return;
        }
        let id = self.shown.as_ref().map(|shown| shown.id().to_owned());
        if let Some(entry) = id.and_then(|id| self.catalog.iter().find(|entry| entry.id == id).cloned()) {
            self.start_loading(entry);
        }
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
                        self.status = Some(tr!(
                            "Dancer \"{name}\" is not in {folder}. Showing the built-in dancer instead.",
                            name = wanted,
                            folder = catalog::display_path(&catalog::user_dancer_dir())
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
            Err(err) => self.status = Some(tr!("Could not start loading the dancer: {err}", err)),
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

    /// Shows the podium `wanted`, loading it on a background thread first, or none.
    fn sync_podium(&mut self, wanted: Option<&str>) {
        let finished = self.podium_loading.as_ref().and_then(|loading| {
            let result = loading.result.try_lock().ok()?.take()?;
            Some((loading.id.clone(), result))
        });
        if let Some((id, result)) = finished {
            self.podium_loading = None;
            match result {
                Ok(podium) => {
                    self.retire_podium();
                    // The built-in podium may stand in for one that failed: keep saying why.
                    if podium.id != crate::podium::BUILTIN_PODIUM {
                        self.podium_failed = None;
                    }
                    self.podium = Some(ShownPodium::new(podium));
                }
                Err(err) if id != crate::podium::BUILTIN_PODIUM => {
                    self.podium_failed = Some((id, tr!("{err}. Showing the built-in podium instead.", err)));
                }
                Err(err) => self.podium_failed = Some((id, err)),
            }
        }

        let Some(wanted) = wanted else {
            self.retire_podium();
            self.podium_failed = None;
            return;
        };
        let failed = self.podium_failed.as_ref().is_some_and(|(id, _)| id == wanted);
        if self.podium_failed.as_ref().is_some_and(|(id, _)| id != wanted) {
            self.podium_failed = None;
        }
        // A podium that could not be loaded gives way to the built-in one.
        let target = if failed { crate::podium::BUILTIN_PODIUM } else { wanted };
        let shown = self.podium.as_ref().is_some_and(|shown| shown.podium.id == target);
        let pending = self.podium_loading.as_ref().is_some_and(|loading| loading.id == target);
        if shown || pending || (failed && target == wanted) {
            return;
        }
        let result = Arc::new(Mutex::new(None));
        let slot = result.clone();
        let id = target.to_owned();
        let spawned = std::thread::Builder::new()
            .name(String::from("fossy-dancer-podium-loader"))
            .spawn(move || {
                let loaded = Podium::load(&id);
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(loaded);
                }
            });
        match spawned {
            Ok(_) => {
                self.podium_loading = Some(PodiumLoading {
                    id: target.to_owned(),
                    result,
                })
            }
            Err(err) => self.podium_failed = Some((target.to_owned(), tr!("Could not start loading the podium: {err}", err))),
        }
    }

    fn retire_podium(&mut self) {
        if let Some(shown) = self.podium.take() {
            if let Ok(renderer) = Arc::try_unwrap(shown.renderer) {
                if let (Ok(renderer), Ok(mut retired)) = (renderer.into_inner(), self.retired.lock()) {
                    retired.push(renderer);
                }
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

    /// Draws the dancer into `rect`, on its podium and under its spotlights if it has them.
    /// `held` plays the held row; `text_color` is for messages. Returns the rectangle the dancer
    /// occupies.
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
        self.draw_layered(painter, rect, settings, transport, held, text_color, now, None, &mut |_: &Painter| {})
    }

    /// Like [`DancerView::draw`], with `between` drawing over the podium and the spotlight beams
    /// but under the dancer. Answers `touch`, if there is one, once the frame is painted.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_layered(
        &mut self,
        painter: &Painter,
        rect: Rect,
        settings: &ViewSettings,
        transport: TransportSnapshot,
        held: bool,
        text_color: Color32,
        now: Instant,
        touch: Option<&Touch>,
        between: &mut dyn FnMut(&Painter),
    ) -> Option<Rect> {
        let (beat, dancing) = self.clock.tick(transport, settings.when_stopped, now);
        let dt = self
            .last_frame
            .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f32());
        self.last_frame = Some(now);
        self.free_retired(painter, rect);
        self.sync_podium(settings.podium.as_deref());

        self.ensure_textures(painter.ctx(), settings.pixel_art);
        let Some(shown) = &self.shown else {
            between(painter);
            if let Some(touch) = touch {
                touch.settle();
            }
            let text = if self.loading.is_some() { tr!("Loading…") } else { tr!("No dancer") };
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

        // The cell to fit into the stage, where its floor is and how much of it the dancer takes
        // (fractions of its height).
        let framing = render::framing();
        let (cell, floor, figure) = match shown {
            Shown::Sheet { sheet, .. } => {
                let [width, height] = sheet.rows[row].frames[0].size.map(|side| side as f32);
                (vec2(width, height), 1.0, SPRITE_FIGURE)
            }
            Shown::Model { .. } => (vec2(framing.aspect, 1.0), framing.floor, framing.figure),
        };
        let podium = self.podium.as_ref().filter(|_| settings.podium.is_some());
        let podium_shown = podium.is_some();
        let room = podium.map(|shown| PodiumRoom::of(&shown.podium, cell, floor, figure));
        let layout = Layout::new(rect, cell, floor, settings, painter.ctx().pixels_per_point(), room);
        let stage = stage_box(layout.body, floor, figure);

        let rig = settings.lights.as_deref().map(|chords| {
            let reach = podium.map_or(OPEN_STAGE_REACH, |shown| shown.podium.radius() * 0.85);
            self.lights.update(chords, beat, dancing, self.marks, reach, dt)
        });

        // The podium, lit by the spotlights, with a soft shadow under the dancer's feet.
        if let Some(shown) = podium {
            let (min, max) = shown.podium.bounds;
            let corners = (0..8).filter_map(|corner| {
                let pick = |bit: usize, low: f32, high: f32| if corner & bit == 0 { low } else { high };
                render::project(stage, Vec3::new(pick(1, min.x, max.x), pick(2, min.y, max.y), pick(4, min.z, max.z)))
            });
            if let Some(canvas) = lights::bounding(corners) {
                let mut placement = Placement::new(stage);
                placement.canvas = Some(canvas.expand(2.0));
                placement.framed_height = Some(1.0);
                placement.pixel_art = settings.pixel_art;
                if let Some(rig) = &rig {
                    placement.spotlights = rig.spotlights();
                    placement.glow = Some(rig.glow);
                }
                let (renderer, frame) = (shown.renderer.clone(), shown.frame.clone());
                if let Some(error) = renderer.lock().ok().and_then(|renderer| renderer.error().map(str::to_owned)) {
                    self.podium_failed = Some((shown.podium.id.clone(), error));
                }
                painter.add(paint_model(rect, &renderer, frame, placement, touch));
            }
            draw_shadow(painter, stage);
        }
        if let Some(rig) = &rig {
            rig.draw_beams(painter, stage, rect, podium.is_none());
        }
        between(painter);

        let drawn = match self.shown.as_mut().expect("checked above") {
            Shown::Sheet { sheet, textures, .. } => {
                let frame_position = (position - cycle) * FRAMES_PER_ROW as f64;
                let frame = (frame_position as usize).min(FRAMES_PER_ROW - 1);
                let between = frame_position.fract() as f32;
                let light = rig.as_ref().map(lights::Rig::light_on_dancer);
                draw_sheet(painter, &layout, &textures[row], frame, between, settings, light);
                if let Some(touch) = touch {
                    let blended = (settings.blend > 0.0).then_some((frame + 1) % FRAMES_PER_ROW);
                    let frames = &sheet.rows[row].frames;
                    if [Some(frame), blended].into_iter().flatten().any(|frame| shows(&frames[frame], layout.body, settings.mirror, touch.at)) {
                        touch.hit();
                    }
                }
                self.marks = None;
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
                // The marks on the stage as drawn: in dancer heights, and mirrored with the picture.
                let height = performer.model().bounds.1.y.max(0.3);
                let side = if settings.mirror { -1.0 } else { 1.0 };
                let on_stage = |point: Vec3| Vec3::new(point.x * side, point.y, point.z) / height;
                self.marks = frame.marks.map(|marks| Marks {
                    hips: on_stage(marks.hips),
                    head: on_stage(marks.head),
                    hands: marks.hands.map(on_stage),
                    feet: marks.feet.map(on_stage),
                });
                let mut placement = Placement::new(layout.body);
                placement.reflection = layout.reflection.map(|reflection| (reflection, REFLECTION_DEPTH, 0.6 * settings.reflect));
                placement.mirror = settings.mirror;
                placement.pixel_art = settings.pixel_art;
                if let Some(rig) = &rig {
                    placement.spotlights = rig.spotlights();
                }
                painter.add(paint_model(rect, renderer, Arc::new(frame), placement, touch));
                layout.body
            }
        };
        if let Some(touch) = touch {
            // Models answer when they are painted, so the last word comes after them.
            if podium_shown || matches!(self.shown, Some(Shown::Model { .. })) {
                let touch = touch.clone();
                painter.add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(egui_glow::CallbackFn::new(move |_info, _painter| touch.settle())),
                });
            } else {
                touch.settle();
            }
        }

        if self.loading.is_some() || self.podium_loading.is_some() {
            painter.text(
                rect.left_bottom() + vec2(8.0, -8.0),
                Align2::LEFT_BOTTOM,
                tr!("Loading…"),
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
        tr!(
            "Could not use these motions: {files}. Camera and face-only motions have no moves, and BVH \
             and FBX motions need an animated human skeleton.",
            files = failed.join(", ")
        )
    });
    (Arc::from(motions), problem)
}

/// The room a podium takes, in units of the dancer's cell's height: below the dancer's feet, and
/// across.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PodiumRoom {
    below: f32,
    width: f32,
}

impl PodiumRoom {
    fn of(podium: &Podium, cell: egui::Vec2, floor: f32, figure: f32) -> Self {
        let body = Rect::from_min_size(Pos2::ZERO, vec2(cell.x / cell.y, 1.0));
        let stage = stage_box(body, floor, figure);
        let (min, max) = podium.bounds;
        let corners = (0..8).filter_map(|corner| {
            let pick = |bit: usize, low: f32, high: f32| if corner & bit == 0 { low } else { high };
            render::project(stage, Vec3::new(pick(1, min.x, max.x), pick(2, min.y, max.y), pick(4, min.z, max.z)))
        });
        let around = lights::bounding(corners).unwrap_or(Rect::NOTHING);
        Self {
            below: (around.bottom() - floor).max(0.0),
            width: 2.0 * (around.right() - body.center().x).max(body.center().x - around.left()).max(0.0),
        }
    }
}

/// The box the stage's camera frames, on screen, for a dancer drawn in `body` with its feet
/// `floor` of the way down and its height `figure` of the box's: a 3D dancer's own box, and for a
/// flat dancer one as a 3D dancer's of its height would be.
fn stage_box(body: Rect, floor: f32, figure: f32) -> Rect {
    let framing = render::framing();
    let height = body.height() * figure / framing.figure;
    let floor_y = body.top() + body.height() * floor;
    Rect::from_min_size(
        pos2(body.center().x - height * framing.aspect / 2.0, floor_y - height * framing.floor),
        vec2(height * framing.aspect, height),
    )
}

/// A soft shadow on the podium around the dancer's feet.
fn draw_shadow(painter: &Painter, stage: Rect) {
    let Some(center) = render::project(stage, Vec3::ZERO) else {
        return;
    };
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, Color32::from_black_alpha(110));
    let steps = 32;
    for step in 0..steps {
        let angle = step as f32 / steps as f32 * std::f32::consts::TAU;
        let point = render::project(stage, Vec3::new(angle.cos() * 0.2, 0.0, angle.sin() * 0.2)).unwrap_or(center);
        mesh.colored_vertex(point, Color32::TRANSPARENT);
        mesh.add_triangle(0, 1 + step, 1 + (step + 1) % steps);
    }
    painter.add(Shape::mesh(mesh));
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
    /// reflection or the podium, into `rect`.
    fn new(
        rect: Rect,
        cell: egui::Vec2,
        floor: f32,
        settings: &ViewSettings,
        pixels_per_point: f32,
        podium: Option<PodiumRoom>,
    ) -> Self {
        // A dancer on a podium has no floor to be reflected in.
        let depth = if settings.reflect > 0.0 && podium.is_none() { REFLECTION_DEPTH } else { 0.0 };
        // Heights in units of the cell height: above the floor, and below it.
        let below = match podium {
            Some(podium) => podium.below.max(1.0 - floor),
            None if depth > 0.0 => depth,
            None => 1.0 - floor,
        };
        let width = podium.map_or(cell.x, |podium| cell.x.max(podium.width * cell.y));
        let room = rect.shrink(MARGIN);
        let mut scale = (room.width() / width).min(room.height() / (cell.y * (floor + below))) * settings.size;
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

/// Whether a sheet's frame, drawn into `body`, shows the dancer at `point`, or close enough to it
/// to grab it.
fn shows(frame: &ColorImage, body: Rect, mirror: bool, point: Pos2) -> bool {
    let [width, height] = frame.size;
    let across = (point.x - body.left()) / body.width();
    let across = if mirror { 1.0 - across } else { across };
    let down = (point.y - body.top()) / body.height();
    let columns = render::pixels_around(across, GRAB_REACH / body.width(), width);
    let rows = render::pixels_around(down, GRAB_REACH / body.height(), height);
    rows.into_iter().any(|y| columns.clone().any(|x| frame.pixels[y * width + x].a() >= SOLID_ALPHA))
}

fn draw_sheet(
    painter: &Painter,
    layout: &Layout,
    textures: &[TextureHandle],
    frame: usize,
    between: f32,
    settings: &ViewSettings,
    light: Option<Color32>,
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
    // Spotlights: their color added where the dancer is drawn, and nowhere else.
    if let Some(light) = light.filter(|light| *light != Color32::TRANSPARENT) {
        painter.add(quad(textures[frame].id(), layout.body, uv, light, light));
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
    fn a_missing_podium_gives_way_to_the_built_in_one() {
        let mut view = DancerView::new();
        let started = Instant::now();
        while view.podium.is_none() || view.podium_loading.is_some() {
            view.sync_podium(Some("Not here/scene.gltf"));
            assert!(started.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(view.podium.as_ref().unwrap().podium.id, crate::podium::BUILTIN_PODIUM);
        assert!(view.status().unwrap().contains("Showing the built-in podium instead"), "{:?}", view.status());
        // Choosing the built-in podium itself clears the message; no podium clears everything.
        view.sync_podium(Some(crate::podium::BUILTIN_PODIUM));
        assert_eq!(view.status(), None);
        view.sync_podium(None);
        assert!(view.podium.is_none());
    }

    #[test]
    fn the_layout_keeps_sheets_standing_on_the_floor() {
        let settings = ViewSettings {
            reflect: 0.5,
            size: 1.0,
            ..ViewSettings::default()
        };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 600.0));
        let layout = Layout::new(rect, vec2(100.0, 120.0), 1.0, &settings, 1.0, None);
        let reflection = layout.reflection.unwrap();
        assert_eq!(layout.body.bottom(), reflection.top());
        assert!((reflection.height() - layout.body.height() * REFLECTION_DEPTH).abs() < 1.0);
        assert!(rect.contains_rect(layout.body.union(reflection)));

        // A model's floor sits above the bottom of its image, and the reflection starts there.
        let layout = Layout::new(rect, vec2(0.8, 1.0), 0.9, &settings, 1.0, None);
        let reflection = layout.reflection.unwrap();
        assert!((layout.body.top() + layout.body.height() * 0.9 - reflection.top()).abs() < 1e-3);
    }
}

/// Renders the stage with a podium and spotlights without a window, through EGL, and writes
/// `target/podium-stage.png`: the desktop dancer over a stand-in wallpaper on top, the editor's
/// stage below, a few beats apart while Dm7, G7, C and Esus4 come in. Run it with
/// `cargo test --release --lib podium_snapshot -- --ignored`. `FOSSY_SNAPSHOT_MODEL` picks the
/// dancer (a model file, or `builtin`), `FOSSY_SNAPSHOT_PODIUM` a podium file (or `none`), and
/// `FOSSY_SNAPSHOT_LIGHTS=0` turns the spotlights off.
#[cfg(all(test, not(target_os = "macos")))]
mod snapshot {
    use super::*;
    use crate::chords::ChordColors;
    use crate::harmony::{Chord, Quality};
    use crate::vrm::snapshot::Headless;
    use egui_glow::glow::{self, HasContext};
    use image::{Rgba, RgbaImage};
    use std::path::{Path, PathBuf};

    /// Splits a file into the folder to search and the id it gets there.
    fn folder_and_id(path: &str) -> (PathBuf, String) {
        let path = PathBuf::from(path);
        let id = path.file_name().unwrap().to_string_lossy().into_owned();
        (path.parent().unwrap().to_path_buf(), id)
    }

    #[test]
    #[ignore]
    fn podium_snapshot() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let model = std::env::var("FOSSY_SNAPSHOT_MODEL")
            .unwrap_or_else(|_| root.join("assets/vrm/Seed-san.vrm").display().to_string());
        let dancer = if model == "builtin" {
            String::from(crate::params::BUILTIN_DANCER)
        } else {
            let (dir, id) = folder_and_id(&model);
            std::env::set_var("FOSSY_DANCER_PATH", dir);
            id
        };
        let podium = match std::env::var("FOSSY_SNAPSHOT_PODIUM") {
            Ok(none) if none == "none" => None,
            Ok(path) => {
                let (dir, id) = folder_and_id(&path);
                std::env::set_var("FOSSY_PODIUM_PATH", dir);
                Some(id)
            }
            Err(_) => Some(String::from(crate::podium::BUILTIN_PODIUM)),
        };
        let lights = std::env::var("FOSSY_SNAPSHOT_LIGHTS").map_or(true, |value| value != "0");

        let headless = Headless::new();
        let gl = Arc::new(headless.gl());
        let (width, height) = (300u32, 400u32);
        unsafe {
            let framebuffer = gl.create_framebuffer().unwrap();
            let color = gl.create_renderbuffer().unwrap();
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, width as i32, height as i32);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::RENDERBUFFER, Some(color));
        }
        let mut painter = egui_glow::Painter::new(gl.clone(), "", None, false).unwrap();
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width as f32, height as f32))),
            ..Default::default()
        };

        // Dm7, G7, C and Esus4, one every two beats from beat 2; pictures as they come in.
        let colors = ChordColors::default();
        let progression = [(2, Quality::Minor7), (7, Quality::Dominant7), (0, Quality::Major), (4, Quality::Suspended)];
        let captures = [3.0, 6.1, 8.3, 11.0];
        let mut sheet = RgbaImage::new(width * captures.len() as u32, height * 2);

        for (row, desktop) in [true, false].into_iter().enumerate() {
            let mut view = DancerView::new();
            view.rescan();
            let started = Instant::now();
            while view.update(&dancer).is_none() {
                assert!(started.elapsed() < Duration::from_secs(60), "{:?}", view.status());
                std::thread::sleep(Duration::from_millis(20));
            }
            let mut settings = ViewSettings {
                dancer: dancer.clone(),
                active_move: 3,
                reflect: 0.3,
                size: 0.95,
                podium: podium.clone(),
                ..ViewSettings::default()
            };
            let start = Instant::now();
            let mut capture = 0;
            // 120 BPM at 60 frames a second: 30 frames a beat.
            for frame in 0..=(12 * 30) {
                let beat = f64::from(frame) / 30.0;
                let now = start + Duration::from_secs_f64(beat / 2.0);
                let mut heard: Vec<ChordLight> = progression
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &(root, quality))| {
                        let at = 2.0 + 2.0 * index as f64;
                        (beat >= at).then(|| ChordLight {
                            color: colors.light(Chord { root, quality }),
                            age: ((beat - at) / 2.0) as f32,
                        })
                    })
                    .collect();
                heard.reverse();
                settings.lights = lights.then_some(heard);
                let transport = TransportSnapshot {
                    beat,
                    tempo: 120.0,
                    playing: true,
                    age: Some(Duration::ZERO),
                    notes_held: false,
                    note_age: None,
                };
                let output = ctx.run(input(), |ctx| {
                    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                        let rect = ui.max_rect();
                        if !desktop {
                            ui.painter().rect_filled(rect, 0.0, background_color(Background::Dark));
                        }
                        view.draw(ui.painter(), rect, &settings, transport, false, Color32::WHITE, now);
                    });
                });
                // Wait for the podium before the music starts.
                if frame == 0 && podium.is_some() {
                    let started = Instant::now();
                    while view.podium.is_none() {
                        assert!(started.elapsed() < Duration::from_secs(60), "{:?}", view.status());
                        std::thread::sleep(Duration::from_millis(20));
                        view.sync_podium(podium.as_deref());
                    }
                }
                let wanted = capture < captures.len() && beat >= captures[capture];
                let primitives = if wanted { ctx.tessellate(output.shapes, output.pixels_per_point) } else { Vec::new() };
                unsafe {
                    gl.viewport(0, 0, width as i32, height as i32);
                    gl.clear_color(0.0, 0.0, 0.0, 0.0);
                    gl.clear(glow::COLOR_BUFFER_BIT);
                }
                painter.paint_and_update_textures([width, height], output.pixels_per_point, &primitives, &output.textures_delta);
                if !wanted {
                    continue;
                }
                let mut pixels = vec![0u8; (width * height * 4) as usize];
                unsafe {
                    gl.read_pixels(0, 0, width as i32, height as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut pixels)));
                }
                for (y, line) in pixels.chunks_exact((width * 4) as usize).enumerate() {
                    for (x, pixel) in line.chunks_exact(4).enumerate() {
                        let (sx, sy) = (x as u32, height - 1 - y as u32);
                        // The desktop: what a compositor shows over a wallpaper, light added.
                        let wallpaper = [40 + sx * 50 / width, 70 + sy * 60 / height, 110 + sx * 40 / width];
                        let shown: [u8; 3] = std::array::from_fn(|channel| {
                            let under = wallpaper[channel] as f32 * (1.0 - f32::from(pixel[3]) / 255.0);
                            (f32::from(pixel[channel]) + under).min(255.0) as u8
                        });
                        sheet.put_pixel(capture as u32 * width + sx, row as u32 * height + sy, Rgba([shown[0], shown[1], shown[2], 255]));
                    }
                }
                capture += 1;
            }
            assert!(view.status().is_none(), "{:?}", view.status());
        }
        let out = root.join("target/podium-stage.png");
        sheet.save(&out).unwrap();
        eprintln!("wrote {}", out.display());
        painter.destroy();
        drop(headless);
    }
}

/// Compares where the mouse gets hold of a dancer with where the dancer is drawn, for the
/// built-in dancer, the sheets in `assets/dancers` and the models in `assets/vrm`:
/// `cargo test --release --lib grabs_what_is_drawn -- --ignored`.
#[cfg(all(test, not(target_os = "macos")))]
mod grabbing {
    use super::*;
    use crate::screen::Screen;

    const SIZE: egui::Vec2 = vec2(440.0, 500.0);

    /// How opaque the dancer (and its podium) is at every pixel, from it on black and on white.
    fn opacity(screen: &mut Screen, draw: &mut dyn FnMut(&Painter, Option<&Touch>)) -> Vec<u8> {
        let [black, white] = [Color32::BLACK, Color32::WHITE].map(|background| {
            screen.frame(vec![], |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                painter.rect_filled(ctx.screen_rect(), 0.0, background);
                draw(&painter, None);
            });
            screen.image()
        });
        black
            .pixels()
            .zip(white.pixels())
            .map(|(black, white)| 255 - white[1].saturating_sub(black[1]))
            .collect()
    }

    #[test]
    #[ignore]
    fn grabs_what_is_drawn() {
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut dancers = vec![DancerEntry::builtin()];
        for (folder, extension) in [("dancers", "png"), ("vrm", "vrm")] {
            let mut files: Vec<_> = std::fs::read_dir(assets.join(folder)).into_iter().flatten().flatten().map(|file| file.path()).collect();
            files.sort();
            dancers.extend(files.into_iter().filter(|path| path.extension().is_some_and(|ext| ext == extension)).take(2).map(|path| {
                let name = if extension == "vrm" { path.file_name() } else { path.file_stem() };
                DancerEntry { id: name.unwrap().to_string_lossy().into_owned(), path: Some(path) }
            }));
        }
        let transport = SharedState::default().snapshot();
        for dancer in dancers {
            for pixels_per_point in [1.0, 1.5] {
                let mut screen = Screen::painted(SIZE, pixels_per_point);
                let mut view = DancerView::new();
                view.catalog = vec![dancer.clone()];
                let started = Instant::now();
                while view.shown.as_ref().map_or(true, |shown| shown.id() != dancer.id) {
                    view.update(&dancer.id);
                    assert!(started.elapsed() < Duration::from_secs(30), "{dancer:?}: {:?}", view.status());
                    std::thread::sleep(Duration::from_millis(5));
                }
                for (mirror, podium, pixel_art) in [(false, false, false), (true, false, false), (true, true, false), (false, true, true)] {
                    let settings = ViewSettings {
                        dancer: dancer.id.clone(),
                        active_move: 2,
                        mirror,
                        pixel_art,
                        podium: podium.then(|| crate::podium::BUILTIN_PODIUM.to_owned()),
                        when_stopped: StoppedMode::Freeze,
                        offset: (0.08, 0.02),
                        reflect: 0.0,
                        ..ViewSettings::default()
                    };
                    let now = Instant::now();
                    let stage = Rect::from_min_max(pos2(0.0, 40.0), SIZE.to_pos2());
                    let mut draw = |painter: &Painter, touch: Option<&Touch>| {
                        view.draw_layered(painter, stage, &settings, transport, false, Color32::WHITE, now, touch, &mut |_| {});
                    };
                    // The podium loads in the background.
                    for _ in 0..40 {
                        screen.frame(vec![], |ctx| draw(&ctx.layer_painter(egui::LayerId::background()), None));
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    let opacity = opacity(&mut screen, &mut draw);
                    let width = (SIZE.x * pixels_per_point).round() as usize;
                    // The most opaque pixel no further than `reach` from a point.
                    let most = |at: Pos2, reach: f32| {
                        let columns = render::pixels_around(at.x / SIZE.x, reach / SIZE.x, width);
                        let rows = render::pixels_around(at.y / SIZE.y, reach / SIZE.y, opacity.len() / width);
                        rows.flat_map(|y| columns.clone().map(move |x| (x, y))).map(|(x, y)| opacity[y * width + x]).max().unwrap_or(0)
                    };
                    // Pixel art is drawn in blocks, which reach a bit further.
                    let blur = if pixel_art { 5.0 } else { 1.5 };
                    let (mut on, mut beside) = (0, 0);
                    for step in 0..320 {
                        let at = pos2(8.0 + (step % 16) as f32 * 28.3, stage.top() + 6.0 + (step / 16) as f32 * 23.4);
                        let (surely_on, surely_beside) = (most(at, 2.5) > 150, most(at, GRAB_REACH + blur) < 80);
                        if surely_on == surely_beside {
                            continue;
                        }
                        let touch = Touch::new(at);
                        screen.frame(vec![], |ctx| draw(&ctx.layer_painter(egui::LayerId::background()), Some(&touch)));
                        assert_eq!(
                            touch.on_dancer(),
                            Some(surely_on),
                            "{} at {at:?}, mirror {mirror}, podium {podium}, pixel art {pixel_art}, scale {pixels_per_point}",
                            dancer.id
                        );
                        if surely_on { on += 1 } else { beside += 1 }
                    }
                    eprintln!("{}: mirror {mirror}, podium {podium}, pixel art {pixel_art}, scale {pixels_per_point}: {on} on, {beside} beside", dancer.id);
                    assert!(on > 5 && beside > 30, "{on} on, {beside} beside");
                }
            }
        }
    }
}
