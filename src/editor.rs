//! The editor: a stage the dancer dances on, with controls above it that can be hidden (for
//! example while capturing the window in OBS).

use crate::catalog::{self, display_path, DancerEntry, PodiumEntry};
use crate::chord_view::{self, ChordHistory, SpectrogramView};
use crate::download::Download;
use crate::podium::{self, BUILTIN_PODIUM};
use crate::chords::{ChordColors, Ring};
use crate::desktop::supervisor::standalone;
use crate::desktop::supervisor::DesktopDancer;
use crate::harmony::{Reading, Source};
use crate::params::{has_midi_channel, DancerParams, ALL_MIDI_CHANNELS, MAX_MOVES};
use crate::shared::{BeatSource, SharedState};
use crate::stage::{background_color, text_color, DancerView, ViewSettings};
use crate::{failure, guide, updates};
use nih_plug::prelude::*;
use nih_plug_egui::egui::{self, vec2, Color32, Rect, RichText, Sense, Ui};
use nih_plug_egui::{create_egui_editor, resizable_window::ResizableWindow, widgets::ParamSlider};
use std::any::Any;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn create(
    params: Arc<DancerParams>,
    shared: Arc<SharedState>,
    desktop: Arc<DesktopDancer>,
) -> Option<Box<dyn Editor>> {
    let egui_state = params.editor_state.clone();
    let editor = create_egui_editor(
        params.editor_state.clone(),
        Stage::new(params, shared, desktop),
        |_ctx, stage| stage.opened(),
        move |ctx, setter, stage| {
            ResizableWindow::new("fossy-dancer")
                .min_size(vec2(240.0, 240.0))
                .show(ctx, egui_state.as_ref(), |ui| stage.ui(ui, setter));
        },
    )?;
    Some(Box::new(Guarded(editor)))
}

/// An editor that leaves the host running when its window cannot be opened.
struct Guarded(Box<dyn Editor>);

impl Editor for Guarded {
    fn spawn(&self, parent: ParentWindowHandle, context: Arc<dyn GuiContext>) -> Box<dyn Any + Send> {
        failure::guard_window(|| self.0.spawn(parent, context))
    }

    fn size(&self) -> (u32, u32) {
        self.0.size()
    }

    fn set_scale_factor(&self, factor: f32) -> bool {
        self.0.set_scale_factor(factor)
    }

    fn param_value_changed(&self, id: &str, normalized_value: f32) {
        self.0.param_value_changed(id, normalized_value);
    }

    fn param_modulation_changed(&self, id: &str, modulation_offset: f32) {
        self.0.param_modulation_changed(id, modulation_offset);
    }

    fn param_values_changed(&self) {
        self.0.param_values_changed();
    }
}

struct Stage {
    params: Arc<DancerParams>,
    shared: Arc<SharedState>,
    desktop: Arc<DesktopDancer>,
    view: DancerView,
    midi_events_seen: u32,
    midi_light_until: Option<Instant>,
    /// Like `midi_events_seen` and `midi_light_until`, for each MIDI channel.
    channel_events_seen: [u32; 16],
    channel_lit_until: [Option<Instant>; 16],
    /// The step of the guide on show, if it is.
    guide: Option<usize>,
    /// The chords heard, for the chord wheels and the spotlights.
    history: ChordHistory,
    spectrogram: SpectrogramView,
    /// The podiums in the podium folders.
    podiums: Vec<PodiumEntry>,
    /// A link to download a podium from, as typed.
    podium_link: String,
    download: Option<Download>,
    /// How the last download went: the podium it brought, or what went wrong.
    download_note: Option<Result<String, String>>,
}

impl Stage {
    fn new(params: Arc<DancerParams>, shared: Arc<SharedState>, desktop: Arc<DesktopDancer>) -> Self {
        Self {
            params,
            shared,
            desktop,
            view: DancerView::new(),
            midi_events_seen: 0,
            midi_light_until: None,
            channel_events_seen: [0; 16],
            channel_lit_until: [None; 16],
            guide: None,
            history: ChordHistory::default(),
            spectrogram: SpectrogramView::default(),
            podiums: Vec::new(),
            podium_link: String::new(),
            download: None,
            download_note: None,
        }
    }

    /// Called every time the window opens.
    fn opened(&mut self) {
        self.view.new_context();
        self.spectrogram.reset();
        self.view.rescan();
        self.podiums = catalog::podiums();
        updates::start();
        if self.guide.is_none() && !guide::seen() {
            self.guide = Some(0);
        }
    }

    fn select(&mut self, entry: DancerEntry) {
        if let Ok(mut dancer) = self.params.dancer.write() {
            *dancer = entry.id;
        }
        self.view.set_status(None);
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
        if let Some(names) = self.view.update(&self.params.selected_dancer()) {
            self.shared.set_move_names(names);
        }
        self.desktop.sync();
        self.finish_download();

        let controls_shown = self.controls_shown();
        if let Some(step) = self.guide {
            egui::Frame::new()
                .fill(ui.visuals().panel_fill)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| self.guide(ui, setter, step));
        } else if controls_shown {
            egui::Frame::new()
                .fill(ui.visuals().panel_fill)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| self.controls(ui, setter));
        }

        let stage = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(stage, Sense::click_and_drag());
        self.draw_stage(ui, stage, &response);

        if !controls_shown && self.guide.is_none() {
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
            self.beat_light(ui);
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
        if params.harmony_wanted() {
            ui.label(RichText::new(harmony_status(self.shared.harmony())).small());
        }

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
                        ui.add(ParamSlider::for_param(&params.blend, setter).with_width(80.0))
                            .on_hover_text("Crossfade between the frames of sprite sheets");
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
                    toggle(ui, &params.hear_beat, setter).on_hover_text(
                        "While the transport is stopped, dance to the beat heard in the incoming \
                         audio. The standalone app always does. The light next to the MIDI light \
                         flashes on the beat.",
                    );
                    toggle(ui, &params.sync_changes, setter)
                        .on_hover_text("Finish the current row before switching to another move");
                    toggle(ui, &params.mirror, setter);
                    toggle(ui, &params.pixel_art, setter)
                        .on_hover_text("Sharp pixels instead of smooth scaling");
                });

                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    toggle(ui, &params.follow_harmony, setter).on_hover_text(
                        "Use music theory: find the key and the chords in the incoming MIDI notes \
                         (or in the audio, when no notes come in), and give every step of the key \
                         its own move. The dance then follows the chord progression, and 3D \
                         dancers look sad on minor chords.",
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Show");
                    self.view_toggles(ui, setter);
                });
                self.chord_colors(ui);
                self.podium_controls(ui);
                ui.add_enabled_ui(!params.follow_harmony.value(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        toggle(ui, &params.notes_select_moves, setter).on_hover_text(
                            "A note-on picks a move: the base note plays the first move, the next \
                             semitone the second, and so on. Off while the moves follow the harmony.",
                        );
                        ui.label("starting at");
                        ui.add(ParamSlider::for_param(&params.base_note, setter).with_width(60.0));
                    });
                });
                self.midi_channels(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Audio channels").on_hover_text(
                        "The input channels the beat and the chords are heard in. With None, the \
                         beat comes from the host and the chords from MIDI notes. Notes and audio \
                         pass through on every channel either way.",
                    );
                    enum_menu(ui, "audio-channels", &params.audio_channels, setter);
                });
                ui.horizontal_wrapped(|ui| {
                    toggle(ui, &params.midi_thru, setter)
                        .on_hover_text("Send incoming MIDI on to the MIDI output");
                    toggle(ui, &params.audio_thru, setter)
                        .on_hover_text("Send incoming audio on to the output. Off outputs silence");
                });

                ui.separator();
                self.desktop_controls(ui);

                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Rescan")
                        .on_hover_text("Look for new sprite sheets, models and podiums")
                        .clicked()
                    {
                        self.view.rescan();
                        self.podiums = catalog::podiums();
                    }
                    if ui.button("Open dancer folder").clicked() {
                        if let Err(err) = catalog::open_folder(&catalog::user_dancer_dir()) {
                            self.view.set_status(Some(err));
                        }
                    }
                    let count = self.view.catalog().len().saturating_sub(1);
                    ui.label(format!("{count} dancer{} found", if count == 1 { "" } else { "s" }));
                });
                ui.label(RichText::new(display_path(&catalog::user_dancer_dir())).small().weak());

                ui.separator();
                ui.horizontal(|ui| {
                    let mut check = updates::enabled();
                    if ui
                        .checkbox(&mut check, "Check for updates")
                        .on_hover_text(
                            "Once a day, when this window opens, ask GitHub whether a newer version \
                             is out. Nothing else is sent.",
                        )
                        .changed()
                    {
                        updates::set_enabled(check);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Guide").on_hover_text("Walk through the first steps again").clicked() {
                            self.guide = Some(0);
                        }
                    });
                });
            });

        if let Some(release) = updates::newer_release() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Fossy Dancer {} is out.", release.version));
                ui.hyperlink_to("Download it", &release.url);
            });
        }

        if let Some(credits) = self.view.credits() {
            ui.label(RichText::new(credits).small().weak());
        }
        if let Some(status) = self.view.status() {
            ui.colored_label(ui.visuals().warn_fg_color, status);
        }
        if let Some(status) = self.desktop.status() {
            ui.colored_label(ui.visuals().warn_fg_color, status);
        }
    }

    fn desktop_controls(&mut self, ui: &mut Ui) {
        let mut settings = self.params.desktop_settings();
        let before = settings.clone();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut settings.shown, "Show on desktop").on_hover_text(
                "Let the dancer dance on your desktop, in a window of its own with a transparent \
                 background and no frame. Drag it to move it, scroll over it to resize it, and \
                 right-click it for more.",
            );
            ui.add_enabled_ui(settings.shown, |ui| {
                ui.checkbox(&mut settings.always_on_top, "Always on top");
                ui.checkbox(&mut settings.click_through, "Click-through").on_hover_text(
                    "Clicks go through the dancer to the windows below. Turn this off here to \
                     move the dancer again.",
                );
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(settings.shown, |ui| {
                ui.label("On the desktop:");
                ui.checkbox(&mut settings.podium, "Podium")
                    .on_hover_text("Stand the desktop dancer on the podium chosen under Settings");
                ui.checkbox(&mut settings.spotlights, "Spotlights").on_hover_text(
                    "Four spotlights in the colors of the last four chords heard, the newest on the \
                     right as in the spectrogram. Their beams sweep with the beat and follow the \
                     dancer's hands and feet.",
                );
            });
        });
        if settings != before {
            if let Ok(mut current) = self.params.desktop.write() {
                *current = settings;
            }
            self.desktop.sync();
        }
    }

    fn dancer_menu(&mut self, ui: &mut Ui) {
        let selected = self.params.selected_dancer();
        let label = self
            .view
            .catalog()
            .iter()
            .find(|entry| entry.id == selected)
            .map_or_else(|| selected.clone(), DancerEntry::label);

        let mut choice = None;
        egui::ComboBox::from_id_salt("dancer")
            .width(150.0)
            .selected_text(label)
            .show_ui(ui, |ui| {
                for entry in self.view.catalog() {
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
        let names = self.view.move_names();
        if names.is_empty() {
            return;
        }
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

        // Dimmed for MIDI on channels the dancer does not listen to.
        let heard = self.shared.last_event_heard.load(Ordering::Relaxed);
        let (rect, response) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        let color = match lit {
            true if heard => LIT_GREEN,
            true => Color32::from_rgb(105, 125, 110),
            false => ui.visuals().widgets.inactive.bg_fill,
        };
        ui.painter().circle_filled(rect.center(), 4.5, color);

        let last_note = self.shared.last_note.load(Ordering::Relaxed);
        let channel = self.shared.last_note_channel.load(Ordering::Relaxed);
        let listened = has_midi_channel(self.params.midi_channels.load(Ordering::Relaxed), channel);
        response.on_hover_text(match last_note {
            0.. if listened => format!("MIDI input. Last note: {} on channel {}", note_name(last_note), channel + 1),
            0.. => format!(
                "MIDI input. Last note: {} on channel {}, which the dancer does not listen to",
                note_name(last_note),
                channel + 1
            ),
            _ => String::from("MIDI input"),
        });
    }

    /// The MIDI channels the dancer listens to, as buttons that light up when events come in
    /// on them.
    fn midi_channels(&mut self, ui: &mut Ui) {
        let now = Instant::now();
        let channels = self.params.midi_channels.load(Ordering::Relaxed);
        let mut wanted = channels;
        ui.horizontal(|ui| {
            ui.label("MIDI channels").on_hover_text(
                "The channels whose notes pick moves, make the dancer dance and give the \
                 chords. Notes on the others pass through untouched. A channel lights up when \
                 MIDI comes in on it.",
            );
            if ui.small_button("All").clicked() {
                wanted = ALL_MIDI_CHANNELS;
            }
            if ui.small_button("None").on_hover_text("Notes then only pass through").clicked() {
                wanted = 0;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for channel in 0..16u8 {
                let index = usize::from(channel);
                let events = self.shared.channel_events[index].load(Ordering::Relaxed);
                if events != self.channel_events_seen[index] {
                    self.channel_events_seen[index] = events;
                    self.channel_lit_until[index] = Some(now + Duration::from_millis(150));
                }
                let mut text = RichText::new((channel + 1).to_string()).small();
                if self.channel_lit_until[index].is_some_and(|until| now < until) {
                    text = text.color(LIT_GREEN);
                }
                let clicked = ui
                    .selectable_label(has_midi_channel(channels, channel), text)
                    .on_hover_text(format!(
                        "Channel {}. Click to listen to it or not, shift-click to listen to it alone.",
                        channel + 1
                    ))
                    .clicked();
                if clicked {
                    let alone = ui.input(|input| input.modifiers.shift);
                    wanted = if alone { 1 << channel } else { wanted ^ (1 << channel) };
                }
            }
        });
        if wanted != channels {
            self.params.midi_channels.store(wanted, Ordering::Relaxed);
        }
    }

    /// Flashes on every beat the dancer follows, in amber for the host's and in blue for one
    /// heard in the audio.
    fn beat_light(&self, ui: &mut Ui) {
        let snapshot = self.shared.snapshot();
        let source = self.shared.beat_source();
        let since = snapshot.age.map_or(0.0, |age| age.as_secs_f64());
        let beat = snapshot.beat + since * snapshot.tempo / 60.0;
        let lit = source != BeatSource::None && beat.rem_euclid(1.0) < 0.15;

        let (rect, response) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        let color = match source {
            _ if !lit => ui.visuals().widgets.inactive.bg_fill,
            BeatSource::Heard => Color32::from_rgb(90, 170, 255),
            _ => Color32::from_rgb(255, 190, 70),
        };
        ui.painter().circle_filled(rect.center(), 4.5, color);
        response.on_hover_text(self.beat_status());
    }

    /// Where the beat the dancer follows comes from, in a line.
    fn beat_status(&self) -> String {
        let tempo = self.shared.snapshot().tempo;
        match self.shared.beat_source() {
            BeatSource::Host => format!("Beat: {tempo:.0} BPM, from the host"),
            BeatSource::Heard => format!("Beat: {tempo:.0} BPM, heard in the audio"),
            BeatSource::None => String::from("Beat: none. The transport is stopped and no steady beat is heard."),
        }
    }

    /// The guide: a step at a time, each with the controls it is about, so the dancer below
    /// shows what they do.
    fn guide(&mut self, ui: &mut Ui, setter: &ParamSetter, step: usize) {
        ui.set_min_width(ui.available_width());
        let params = self.params.clone();
        let heading = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).heading().strong());
            ui.add_space(4.0);
        };
        match step {
            0 => {
                heading(ui, "Welcome to Fossy Dancer");
                ui.label(
                    "A dancer that moves in time with your music. These few steps show you around, \
                     and the dancer below follows along as you change things.",
                );
            }
            1 => {
                heading(ui, "Pick a dancer");
                ui.horizontal(|ui| {
                    self.dancer_menu(ui);
                    self.move_menu(ui, setter);
                });
                ui.label(
                    "The stick figure comes built in. To add your own, put sprite sheets (a .png with \
                     its .txt), VRM and MMD models, and dance motions (.vmd, .vrma, .bvh, .fbx) in the \
                     dancer folder, then press Rescan.",
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open dancer folder").clicked() {
                        if let Err(err) = catalog::open_folder(&catalog::user_dancer_dir()) {
                            self.view.set_status(Some(err));
                        }
                    }
                    if ui.button("Rescan").clicked() {
                        self.view.rescan();
                    }
                    let count = self.view.catalog().len().saturating_sub(1);
                    ui.label(format!("{count} dancer{} found", if count == 1 { "" } else { "s" }));
                });
                ui.label(RichText::new(display_path(&catalog::user_dancer_dir())).small().weak());
            }
            2 => {
                heading(ui, "Let it hear the music");
                ui.label(if standalone() {
                    "Send music into this app's audio input: on Linux, connect a player's output to \
                     it in a patchbay such as qpwgraph. The dancer finds the beat and dances along."
                } else {
                    "Put Fossy Dancer on a track that plays audio, after its instrument, or on the \
                     master bus. While the song plays it dances to the song's tempo; while it is \
                     stopped, to the beat it hears."
                });
                ui.horizontal_wrapped(|ui| {
                    toggle(ui, &params.hear_beat, setter);
                    ui.label("from");
                    enum_menu(ui, "guide-audio-channels", &params.audio_channels, setter);
                });
                ui.horizontal(|ui| {
                    self.beat_light(ui);
                    ui.label(self.beat_status());
                });
            }
            3 => {
                heading(ui, "Choose the moves");
                ui.label(
                    "A note picks a move: C4 plays the first move, C#4 the second, and so on. Or turn \
                     on Follow harmony to give every chord of the song its own move.",
                );
                ui.horizontal_wrapped(|ui| {
                    toggle(ui, &params.notes_select_moves, setter);
                    ui.label("starting at");
                    ui.add(ParamSlider::for_param(&params.base_note, setter).with_width(60.0));
                    toggle(ui, &params.follow_harmony, setter);
                });
                self.midi_channels(ui);
                ui.horizontal(|ui| {
                    self.midi_light(ui);
                    ui.label("Lights up when MIDI comes in");
                });
            }
            4 => {
                heading(ui, "See the harmony");
                ui.label(
                    "Fossy Dancer can show the chords it hears: a chord wheel for each, a spectrogram \
                     of the notes with each chord boxed in its color, and four spotlights in the \
                     colors of the last four chords. Pick the colors too, and stand the dancer on a \
                     podium.",
                );
                ui.horizontal_wrapped(|ui| self.view_toggles(ui, setter));
                self.chord_colors(ui);
                self.podium_controls(ui);
            }
            5 => {
                heading(ui, "Dance on your desktop");
                ui.label(
                    "The dancer can also leave this window and dance on your desktop, over your \
                     other windows, on its own or on a podium under spotlights. Drag it to move it, \
                     scroll over it to resize it, and right-click it for more.",
                );
                self.desktop_controls(ui);
            }
            _ => {
                heading(ui, "You're all set");
                ui.label(
                    "Settings holds everything else: speed, size, mirror, background and more. Hide \
                     the controls to capture just the stage, in OBS for example. The Guide button \
                     under Settings brings these steps back.",
                );
            }
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let last = step + 1 == GUIDE_STEPS;
            if !last && ui.small_button("Skip").on_hover_text("Close the guide").clicked() {
                self.finish_guide();
            }
            ui.add_space(6.0);
            for index in 0..GUIDE_STEPS {
                let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                let color = if index == step {
                    ui.visuals().selection.bg_fill
                } else {
                    ui.visuals().widgets.inactive.bg_fill
                };
                ui.painter().circle_filled(rect.center(), 3.5, color);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if last {
                    if ui.button("Finish").clicked() {
                        self.finish_guide();
                    }
                } else if ui.button("Next ›").clicked() {
                    self.guide = Some(step + 1);
                }
                if step > 0 && ui.button("‹ Back").clicked() {
                    self.guide = Some(step - 1);
                }
            });
        });
    }

    fn finish_guide(&mut self) {
        self.guide = None;
        guide::set_seen();
    }

    fn draw_stage(&mut self, ui: &Ui, rect: Rect, response: &egui::Response) {
        let background = self.params.background.value();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, background_color(background));
        let now = Instant::now();
        let colors = self.params.chord_colors();
        if self.params.harmony_wanted() {
            self.history.update(self.shared.harmony(), now);
        } else {
            self.history.clear();
        }

        // The spectrogram along the top, the dancer's stage below it.
        let mut stage = rect;
        if self.params.show_spectrogram.value() {
            let height = (rect.height() * 0.3).clamp(56.0, 180.0);
            let strip = Rect::from_min_size(rect.min, vec2(rect.width(), height));
            self.spectrogram.draw(&painter, strip, &self.shared.spectrum, &colors, WHEEL_TEXT);
            stage.min.y += height;
        }

        // Dragging moves the dancer around, double-clicking puts it back in the middle.
        if response.dragged() || response.double_clicked() {
            if let Ok(mut offset) = self.params.offset.write() {
                let delta = response.drag_delta();
                offset.0 = (offset.0 + delta.x / stage.width()).clamp(-0.5, 0.5);
                offset.1 = (offset.1 + delta.y / stage.height()).clamp(-0.5, 0.5);
                if response.double_clicked() {
                    *offset = (0.0, 0.0);
                }
            }
        }

        // Like in Fruity Dance, the last row plays while the dancer is held with the mouse.
        let held = response.is_pointer_button_down_on();
        let snapshot = self.shared.snapshot();
        let mut settings = ViewSettings::from_params(&self.params, &self.shared);
        if self.params.show_podium.value() {
            settings.podium = Some(self.params.selected_podium());
        }
        if self.params.spotlights.value() {
            settings.lights = Some(self.history.lights(&colors, now));
        }
        // The chord wheels go over the podium and the beams, under the dancer.
        let show_wheel = self.params.show_wheel.value();
        let history = &self.history;
        self.view.draw_layered(
            &painter,
            stage,
            &settings,
            snapshot,
            held,
            text_color(background),
            now,
            &mut |painter: &egui::Painter| {
                if show_wheel {
                    chord_view::draw_wheel_stack(painter, stage, history, &colors, now, WHEEL_TEXT, WHEEL_PANEL);
                }
            },
        );
    }

    /// The podium to stand on, and getting more.
    fn podium_controls(&mut self, ui: &mut Ui) {
        let selected = self.params.selected_podium();
        let mut choice = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Podium").on_hover_text(
                "What the dancer stands on when Podium is on, here or on the desktop. Put more \
                 podiums in the podium folder (glTF, VRM, OBJ or MMD models), or download one.",
            );
            egui::ComboBox::from_id_salt("podium")
                .width(150.0)
                .selected_text(podium::label(&selected))
                .show_ui(ui, |ui| {
                    if ui.selectable_label(selected == BUILTIN_PODIUM, podium::label(BUILTIN_PODIUM)).clicked() {
                        choice = Some(BUILTIN_PODIUM.to_owned());
                    }
                    for entry in &self.podiums {
                        if ui.selectable_label(entry.id == selected, entry.label()).clicked() {
                            choice = Some(entry.id.clone());
                        }
                    }
                });
            if ui
                .button("Open podium folder")
                .on_hover_text(display_path(&catalog::user_podium_dir()))
                .clicked()
            {
                if let Err(err) = catalog::open_folder(&catalog::user_podium_dir()) {
                    self.download_note = Some(Err(err));
                }
            }
        });
        if let Some(id) = choice {
            self.select_podium(id);
        }

        ui.horizontal_wrapped(|ui| {
            let busy = self.download.is_some();
            ui.add_enabled(
                !busy,
                egui::TextEdit::singleline(&mut self.podium_link)
                    .hint_text("Paste a link to a podium")
                    .desired_width(230.0),
            )
            .on_hover_text("A link to a .glb, .gltf, .vrm, .obj, .pmx or .pmd file, or a .zip with one");
            if busy {
                ui.spinner();
                ui.label("Downloading…");
            } else if ui
                .add_enabled(!self.podium_link.trim().is_empty(), egui::Button::new("Download"))
                .on_hover_text("Download the podium into the podium folder and choose it")
                .clicked()
            {
                self.download = Some(Download::start(&self.podium_link));
                self.download_note = None;
            }
        });
        match &self.download_note {
            Some(Ok(id)) => {
                ui.label(format!("Downloaded {}.", podium::label(id)));
            }
            Some(Err(err)) => {
                ui.colored_label(ui.visuals().warn_fg_color, err);
            }
            None => {}
        }
    }

    fn select_podium(&mut self, id: String) {
        if let Ok(mut podium) = self.params.podium.write() {
            *podium = id;
        }
    }

    /// Picks up a finished podium download, and chooses the podium it brought.
    fn finish_download(&mut self) {
        let Some(result) = self.download.as_ref().and_then(Download::finished) else {
            return;
        };
        self.download = None;
        if let Ok(id) = &result {
            self.podiums = catalog::podiums();
            self.select_podium(id.clone());
            self.podium_link.clear();
        }
        self.download_note = Some(result);
    }

    /// The switches for the chord views.
    fn view_toggles(&mut self, ui: &mut Ui, setter: &ParamSetter) {
        let params = self.params.clone();
        toggle(ui, &params.show_wheel, setter).on_hover_text(
            "A chord wheel for each chord heard, over the stage: the newest in front, the ones \
             before stacked below and to the right, fading away.",
        );
        toggle(ui, &params.show_spectrogram, setter).on_hover_text(
            "The notes heard from C3 to B6 over the last 25 seconds, with each chord boxed and \
             named in its color, and the MIDI notes marked.",
        );
        toggle(ui, &params.spotlights, setter).on_hover_text(
            "Four spotlights in the colors of the last four chords heard, the newest on the right \
             as in the spectrogram. Their beams sweep with the beat and follow the dancer's hands \
             and feet, and light the dancer as they pass.",
        );
        toggle(ui, &params.show_podium, setter)
            .on_hover_text("Stand the dancer on a podium: choose which below");
    }

    /// The color of each place on the chord wheel, to pick.
    fn chord_colors(&mut self, ui: &mut Ui) {
        let mut colors = self.params.chord_colors();
        let before = colors.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("Chord colors").on_hover_text(
                "The color of each place on the chord wheel: a major chord, with its relative minor \
                 a shade darker and the diminished chord beside them darker still.",
            );
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.spacing_mut().interact_size = vec2(16.0, 16.0);
            for (place, color) in colors.places.iter_mut().enumerate() {
                ui.color_edit_button_srgb(color).on_hover_text(format!(
                    "{}, {} and {}",
                    Ring::Major.labels()[place],
                    Ring::Minor.labels()[place],
                    Ring::Diminished.labels()[place]
                ));
            }
            ui.add_space(4.0);
            if ui.small_button("Reset").clicked() {
                colors = ChordColors::default();
            }
        });
        if colors != before {
            if let Ok(mut current) = self.params.chord_colors.write() {
                *current = colors;
            }
        }
    }
}

/// How many steps the guide has.
const GUIDE_STEPS: usize = 7;

/// The chord wheels' own colors, readable on any background.
const WHEEL_PANEL: Color32 = Color32::from_rgb(24, 24, 30);
const WHEEL_TEXT: Color32 = Color32::from_rgb(236, 236, 242);

/// The color of a light that is on.
const LIT_GREEN: Color32 = Color32::from_rgb(90, 230, 120);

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

/// What the harmony analysis hears, in a line: like "C major · G7 (V7), from MIDI".
fn harmony_status(reading: Reading) -> String {
    let source = match reading.source {
        Some(Source::Midi) => ", from MIDI",
        Some(Source::Audio) => ", from the audio",
        None => "",
    };
    match reading.describe() {
        Some(heard) => format!("♪ {heard}{source}"),
        None => String::from("♪ Listening for chords…"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_names_match_the_base_note_parameter() {
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(61), "C#4");
        assert_eq!(note_name(0), "C-1");
    }
}
