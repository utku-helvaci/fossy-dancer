//! The editor's views of the harmony: a stack of chord wheels for the chords heard and a
//! spectrogram with each chord boxed in its color. The chords heard also color the stage's
//! spotlights (see [`crate::lights`]).

use crate::chords::{self, ChordColors, Ring};
use crate::harmony::{Chord, Key, Reading, LOWEST_NOTE, NOTES};
use crate::shared::{Column, Spectrum, COLUMN_SECONDS, SPECTRUM_COLUMNS};
use crate::lights::{ChordLight, LAMPS};
use crate::wheel_camera::{Disc, WheelCamera};
use nih_plug_egui::egui::{
    pos2, vec2, Align2, Color32, ColorImage, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2,
};
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Chords remembered for the wheels and the spotlights.
const HISTORY: usize = 16;
/// How long a new chord takes to come in front, in seconds.
const SLIDE_SECONDS: f32 = 0.35;
/// How much each wheel further back is faded.
const FADE_PER_WHEEL: f32 = 0.8;
/// A chord that turned into another this soon was only on the way to it, like the G of a
/// strummed G7, and does not count.
const BRIEF: Duration = Duration::from_millis(250);

/// A chord heard, the key it was heard in, and when it started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub chord: Chord,
    pub key: Option<Key>,
    pub at: Instant,
}

/// The chords heard, newest first.
#[derive(Debug, Default)]
pub struct ChordHistory {
    heard: VecDeque<Heard>,
}

impl ChordHistory {
    /// Takes in the harmony as it is now: a new chord goes in front.
    pub fn update(&mut self, reading: Reading, now: Instant) {
        let Some(chord) = reading.chord else {
            return;
        };
        let key = reading.key;
        let mut at = now;
        if let Some(last) = self.heard.front_mut() {
            if last.chord == chord {
                last.key = key;
                return;
            }
            if now.saturating_duration_since(last.at) < BRIEF {
                at = last.at;
                self.heard.pop_front();
                // Back at the chord before: it never stopped.
                if let Some(before) = self.heard.front_mut().filter(|before| before.chord == chord) {
                    before.key = key;
                    return;
                }
            }
        }
        self.heard.push_front(Heard { chord, key, at });
        self.heard.truncate(HISTORY);
    }

    pub fn clear(&mut self) {
        self.heard.clear();
    }

    /// The chords for the stage's spotlights, newest first: one for each lamp and the one going
    /// out, in the colors the spectrogram boxes them in.
    pub fn lights(&self, colors: &ChordColors, now: Instant) -> Vec<ChordLight> {
        self.heard
            .iter()
            .take(LAMPS + 1)
            .map(|heard| ChordLight {
                color: colors.light(heard.chord),
                age: now.saturating_duration_since(heard.at).as_secs_f32(),
            })
            .collect()
    }

    /// How far the newest chord has come in, from 0 just heard to 1.
    fn arrival(&self, now: Instant) -> f32 {
        self.heard.front().map_or(1.0, |latest| {
            ease((now.saturating_duration_since(latest.at).as_secs_f32() / SLIDE_SECONDS).min(1.0))
        })
    }
}

/// Starts fast and settles.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

fn with_opacity(rgb: [u8; 3], opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], (opacity.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// `rgb` blended into `background` by `amount`.
fn tint(background: Color32, rgb: [u8; 3], amount: f32) -> [u8; 3] {
    let base = [background.r(), background.g(), background.b()];
    std::array::from_fn(|index| {
        (f32::from(base[index]) + (f32::from(rgb[index]) - f32::from(base[index])) * amount).round() as u8
    })
}

/// The point `radius` from a wheel's middle, `angle` radians clockwise from straight up.
fn polar(radius: f32, angle: f32) -> Vec2 {
    vec2(angle.sin(), -angle.cos()) * radius
}

/// A slice of a wheel's ring: between two radii and two angles.
#[derive(Clone, Copy)]
struct Slice {
    inner: f32,
    outer: f32,
    from: f32,
    to: f32,
}

impl Slice {
    /// Into how many straight pieces its curves are cut.
    const STEPS: u32 = 8;

    fn arc(self, radius: f32) -> impl DoubleEndedIterator<Item = Vec2> {
        (0..=Self::STEPS).map(move |step| polar(radius, self.from + (self.to - self.from) * step as f32 / Self::STEPS as f32))
    }

    fn fill(self, mesh: &mut Mesh, wheel: &Disc, fill: Color32) {
        let base = mesh.vertices.len() as u32;
        for (outer, inner) in self.arc(self.outer).zip(self.arc(self.inner)) {
            mesh.colored_vertex(wheel.at(outer), fill);
            mesh.colored_vertex(wheel.at(inner), fill);
        }
        for step in 0..Self::STEPS {
            let at = base + 2 * step;
            mesh.add_triangle(at, at + 1, at + 2);
            mesh.add_triangle(at + 1, at + 3, at + 2);
        }
    }

    fn outline(self, wheel: &Disc) -> Vec<Pos2> {
        self.arc(self.outer).chain(self.arc(self.inner).rev()).map(|point| wheel.at(point)).collect()
    }
}

/// Writes on a wheel, centered at `at` from its middle.
fn write(painter: &Painter, wheel: &Disc, at: Vec2, label: String, size: f32, ink: Color32) {
    let galley = painter.layout_no_wrap(label, FontId::proportional(size), ink);
    let corner = at - galley.size() / 2.0;
    let place = wheel.at(corner);
    if wheel.faces_camera() {
        painter.galley(place, galley, ink);
        return;
    }
    // Turned away with the wheel: every corner of every letter goes where the wheel has it.
    let mut galley = Arc::unwrap_or_clone(galley);
    galley.mesh_bounds = Rect::NOTHING;
    for row in &mut galley.rows {
        let mut bounds = Rect::NOTHING;
        for vertex in &mut row.visuals.mesh.vertices {
            vertex.pos = (wheel.at(corner + vertex.pos.to_vec2()) - place).to_pos2();
            bounds.extend_with(vertex.pos);
        }
        row.visuals.mesh_bounds = bounds;
        galley.mesh_bounds = galley.mesh_bounds.union(bounds);
    }
    painter.galley(place, Arc::new(galley), ink);
}

/// The rings' inner and outer radii, as fractions of the wheel's.
const RINGS: [(f32, f32); 3] = [(0.70, 1.0), (0.47, 0.70), (0.30, 0.47)];

/// Draws a chord wheel as the camera sees it: the circle of fifths with its major, minor and
/// diminished rings in the chords' colors, the key's own chords framed and numbered, and the
/// chord `heard` lit and named in the middle. `opacity` fades all of it.
#[allow(clippy::too_many_arguments)]
fn draw_wheel(
    painter: &Painter,
    wheel: &Disc,
    radius: f32,
    heard: Option<&Heard>,
    colors: &ChordColors,
    opacity: f32,
    text: Color32,
    background: Color32,
) {
    let slice = TAU / 12.0;
    let gap = 0.012;
    let lit = heard.map(|heard| chords::place(heard.chord));
    let key = heard.and_then(|heard| heard.key);
    let rgb = |color: Color32| [color.r(), color.g(), color.b()];

    let edge = (0..96).map(|step| wheel.at(polar(radius + 2.0, step as f32 / 96.0 * TAU))).collect();
    painter.add(Shape::convex_polygon(edge, with_opacity(rgb(background), 0.92 * opacity), Stroke::NONE));
    let mut mesh = Mesh::default();
    let mut outlines = Vec::new();
    let mut labels = Vec::new();
    for (ring_index, &ring) in Ring::ALL.iter().enumerate() {
        let (inner, outer) = RINGS[ring_index];
        let (inner, outer) = (radius * inner + 1.0, radius * outer - 1.0);
        for place in 0..12 {
            let middle = place as f32 * slice;
            let cell_slice = Slice {
                inner,
                outer,
                from: middle - slice / 2.0 + gap,
                to: middle + slice / 2.0 - gap,
            };
            let numeral = key.and_then(|key| chords::roman(key, ring, place));
            let is_lit = lit == Some((ring, place));
            let cell = colors.cell(ring, place);
            let fill = if is_lit {
                with_opacity(cell, opacity)
            } else {
                let amount = if numeral.is_some() { 0.42 } else { 0.18 };
                with_opacity(tint(background, cell, amount), opacity)
            };
            cell_slice.fill(&mut mesh, wheel, fill);
            if is_lit || numeral.is_some() {
                let stroke = if is_lit {
                    Stroke::new(2.0_f32, text.gamma_multiply(opacity))
                } else {
                    Stroke::new(1.0_f32, text.gamma_multiply(0.45 * opacity))
                };
                outlines.push(Shape::closed_line(cell_slice.outline(wheel), stroke));
            }

            let size = match ring {
                Ring::Major => (radius * 0.11).clamp(7.0, 18.0),
                Ring::Minor => (radius * 0.085).clamp(6.0, 14.0),
                Ring::Diminished => (radius * 0.065).clamp(5.0, 11.0),
            };
            let at = polar((inner + outer) / 2.0, middle);
            let ink = if is_lit {
                background.gamma_multiply(opacity)
            } else {
                text.gamma_multiply(if numeral.is_some() { opacity } else { 0.6 * opacity })
            };
            let label = ring.labels()[place];
            match numeral.filter(|_| ring != Ring::Diminished && radius > 60.0) {
                Some(numeral) => {
                    labels.push((at - vec2(0.0, size * 0.3), label.to_owned(), size, ink));
                    let numeral_ink = if is_lit { ink } else { text.gamma_multiply(0.75 * opacity) };
                    labels.push((at + vec2(0.0, size * 0.55), numeral.to_owned(), size * 0.62, numeral_ink));
                }
                None => labels.push((at, label.to_owned(), size, ink)),
            }
        }
    }
    painter.add(Shape::mesh(mesh));
    painter.extend(outlines);
    for (at, label, size, ink) in labels {
        write(painter, wheel, at, label, size, ink);
    }

    // The middle: the chord's name, its numeral, and the key.
    let Some(heard) = heard else {
        return;
    };
    let name_size = (radius * 0.16).clamp(9.0, 26.0);
    let chord_color = with_opacity(colors.light(heard.chord), opacity);
    write(painter, wheel, vec2(0.0, -name_size * 0.25), heard.chord.name(heard.key), name_size, chord_color);
    if let Some(key) = heard.key.filter(|_| radius > 50.0) {
        let line = format!("{} · {}", key.roman(heard.chord), key.name());
        write(painter, wheel, vec2(0.0, name_size * 0.75), line, name_size * 0.45, text.gamma_multiply(0.8 * opacity));
    }
}

/// Draws the wheels of the chords heard over `rect` as `camera` sees them: the newest in front,
/// and the ones before it behind, fading with every step back.
#[allow(clippy::too_many_arguments)]
pub fn draw_wheel_stack(
    painter: &Painter,
    rect: Rect,
    camera: &WheelCamera,
    history: &ChordHistory,
    colors: &ChordColors,
    now: Instant,
    text: Color32,
    background: Color32,
) {
    let painter = painter.with_clip_rect(rect);
    let radius = WheelCamera::radius(rect);
    let (newest, step) = (camera.newest(rect), camera.step() * radius);
    if history.heard.is_empty() {
        draw_wheel(&painter, &camera.wheel(newest), radius, None, colors, 0.35, text, background);
        return;
    }
    let arrival = history.arrival(now);
    for (index, heard) in history.heard.iter().enumerate().rev() {
        // The newest fades in; the others move one place back.
        let (place, mut opacity) = if index == 0 { (0.0, arrival) } else { (index as f32 - 1.0 + arrival, 1.0) };
        opacity *= FADE_PER_WHEEL.powf(place);
        let center = newest + step * place;
        if opacity < 0.03 || !rect.expand(radius + 2.0).contains(center) {
            continue;
        }
        draw_wheel(&painter, &camera.wheel(center), radius, Some(heard), colors, opacity, text, background);
    }
}

/// The notes heard over time, newest on the right, with each chord boxed in its color and
/// named, and the MIDI notes marked.
#[derive(Default)]
pub struct SpectrogramView {
    columns: Vec<Column>,
    texture: Option<TextureHandle>,
    written: u64,
}

/// From quiet to loud: black, purple, red, orange, pale yellow.
fn heat(level: u8) -> Color32 {
    const STOPS: [[f32; 3]; 5] = [[8.0, 8.0, 16.0], [62.0, 16.0, 96.0], [176.0, 42.0, 82.0], [246.0, 132.0, 32.0], [252.0, 248.0, 172.0]];
    let at = f32::from(level) / 255.0 * (STOPS.len() - 1) as f32;
    let (index, t) = ((at as usize).min(STOPS.len() - 2), at.fract());
    let t = if at as usize >= STOPS.len() - 1 { 1.0 } else { t };
    let [r, g, b] = std::array::from_fn(|channel| {
        (STOPS[index][channel] + (STOPS[index + 1][channel] - STOPS[index][channel]) * t).round() as u8
    });
    Color32::from_rgb(r, g, b)
}

impl SpectrogramView {
    /// Forgets the image, for a new drawing context.
    pub fn reset(&mut self) {
        self.texture = None;
    }

    fn image(&self) -> ColorImage {
        let mut image = ColorImage::new([SPECTRUM_COLUMNS, NOTES], heat(0));
        let first = SPECTRUM_COLUMNS - self.columns.len();
        for (index, column) in self.columns.iter().enumerate() {
            for (note, &level) in column.levels.iter().enumerate() {
                image[(first + index, NOTES - 1 - note)] = heat(level);
            }
        }
        image
    }

    pub fn draw(&mut self, painter: &Painter, rect: Rect, spectrum: &Spectrum, colors: &ChordColors, text: Color32) {
        let painter = painter.with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, heat(0));
        let written = spectrum.written();
        let fresh = written != self.written || self.texture.is_none();
        if fresh {
            spectrum.read(&mut self.columns);
            self.written = written;
            let image = self.image();
            match &mut self.texture {
                Some(texture) => texture.set(image, TextureOptions::NEAREST),
                None => self.texture = Some(painter.ctx().load_texture("spectrogram", image, TextureOptions::NEAREST)),
            }
        }
        let label_size = 10.0;
        let plot = Rect::from_min_max(
            pos2(rect.left() + 24.0, rect.top() + label_size + 4.0),
            pos2(rect.right() - 2.0, rect.bottom() - 2.0),
        );
        if let Some(texture) = &self.texture {
            painter.image(texture.id(), plot, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        let row = plot.height() / NOTES as f32;
        let row_top = |note: usize| plot.bottom() - (note + 1) as f32 * row;
        let width = plot.width() / SPECTRUM_COLUMNS as f32;
        let first = SPECTRUM_COLUMNS - self.columns.len();
        let x = |column: usize| plot.left() + (first + column) as f32 * width;

        // The octaves.
        for octave in 0..=NOTES / 12 {
            let y = plot.bottom() - (octave * 12) as f32 * row;
            painter.hline(plot.x_range(), y, Stroke::new(1.0_f32, text.gamma_multiply(0.12)));
            if octave < NOTES / 12 {
                painter.text(
                    pos2(rect.left() + 3.0, y - 1.0),
                    Align2::LEFT_BOTTOM,
                    format!("C{}", (LOWEST_NOTE + octave * 12) / 12 - 1),
                    FontId::proportional(label_size),
                    text.gamma_multiply(0.6),
                );
            }
        }

        // Each run of one chord, boxed in its color, its notes marked.
        for (start, end, chord) in runs(&self.columns) {
            if let Some(chord) = chord {
                let key = self.columns[end - 1].reading.key;
                let color = colors.light(chord);
                let (left, right) = (x(start), x(end));
                let tones: Vec<usize> = chord.tones().collect();
                for note in 0..NOTES {
                    if tones.contains(&((LOWEST_NOTE + note) % 12)) {
                        let band = Rect::from_min_max(pos2(left, row_top(note)), pos2(right, row_top(note) + row));
                        painter.rect_filled(band, 0.0, with_opacity(color, 0.13));
                    }
                }
                let frame = Rect::from_min_max(pos2(left, rect.top() + 1.0), pos2(right, plot.bottom()));
                painter.rect_filled(frame, 2.0, with_opacity(color, 0.08));
                painter.rect_stroke(frame, 2.0, Stroke::new(1.5_f32, with_opacity(color, 0.9)), StrokeKind::Inside);
                let name = painter.layout_no_wrap(chord.name(key), FontId::proportional(label_size), with_opacity(color, 1.0));
                if name.size().x + 4.0 < right - left {
                    painter.galley(pos2(left + 2.0, rect.top() + 2.0), name, Color32::WHITE);
                }
            }
        }

        // The MIDI notes.
        let ink = Color32::from_white_alpha(210);
        for (index, column) in self.columns.iter().enumerate() {
            if column.notes == 0 {
                continue;
            }
            for note in (0..NOTES).filter(|&note| column.notes & 1 << note != 0) {
                let mark = Rect::from_min_size(pos2(x(index), row_top(note) + row * 0.2), vec2(width.max(1.0), row * 0.6));
                painter.rect_filled(mark, 0.0, ink);
            }
        }
    }
}

/// The runs of columns with the same chord: where each starts, where it ends (exclusive) and its
/// chord. A brief run belongs to the chord after it, as in [`ChordHistory`].
fn runs(columns: &[Column]) -> Vec<(usize, usize, Option<Chord>)> {
    let brief = (BRIEF.as_secs_f32() / COLUMN_SECONDS).ceil() as usize;
    let mut runs: Vec<(usize, usize, Option<Chord>)> = Vec::new();
    for (index, column) in columns.iter().enumerate() {
        let chord = column.reading.chord;
        match runs.last_mut() {
            Some(run) if run.2 == chord => run.1 = index + 1,
            _ => {
                let mut start = index;
                // The oldest run may have started before the picture, so it stays.
                if runs.len() > 1 && runs.last().is_some_and(|run| run.2.is_some() && run.1 - run.0 < brief) {
                    start = runs.pop().expect("checked above").0;
                }
                match runs.last_mut() {
                    Some(run) if run.2 == chord => run.1 = index + 1,
                    _ => runs.push((start, index + 1, chord)),
                }
            }
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmony::Quality;

    fn reading(root: u8, quality: Quality) -> Reading {
        Reading {
            key: Some(Key { tonic: 0, minor: false }),
            chord: Some(Chord { root, quality }),
            source: None,
        }
    }

    #[test]
    fn remembers_each_new_chord_once() {
        let start = Instant::now();
        let mut history = ChordHistory::default();
        history.update(reading(0, Quality::Major), start);
        history.update(reading(0, Quality::Major), start + Duration::from_secs(1));
        history.update(Reading::default(), start + Duration::from_secs(2));
        history.update(reading(9, Quality::Minor), start + Duration::from_secs(3));
        let chords: Vec<u8> = history.heard.iter().map(|heard| heard.chord.root).collect();
        assert_eq!(chords, [9, 0]);
        for index in 0..40 {
            history.update(reading(index % 12, Quality::Major), start + Duration::from_secs(4 + u64::from(index)));
        }
        assert_eq!(history.heard.len(), HISTORY);
    }

    #[test]
    fn a_chord_on_the_way_to_another_does_not_count() {
        let start = Instant::now();
        let at = |millis: u64| start + Duration::from_millis(millis);
        let mut history = ChordHistory::default();
        history.update(reading(0, Quality::Major), at(0));
        // A strummed G7: the triad sounds a moment before the seventh joins.
        history.update(reading(7, Quality::Major), at(2000));
        history.update(reading(7, Quality::Dominant7), at(2060));
        let heard = |history: &ChordHistory| history.heard.iter().map(|heard| (heard.chord.root, heard.chord.quality)).collect::<Vec<_>>();
        assert_eq!(heard(&history), [(7, Quality::Dominant7), (0, Quality::Major)]);
        assert_eq!(history.heard[0].at, at(2000));
        // A slip and back again leaves the chord as it was.
        history.update(reading(9, Quality::Minor), at(3000));
        history.update(reading(7, Quality::Dominant7), at(3100));
        assert_eq!(heard(&history), [(7, Quality::Dominant7), (0, Quality::Major)]);
        assert_eq!(history.heard[0].at, at(2000));

        // The spectrogram's boxes go by the same rule.
        let column = |root: u8, quality: Quality| Column {
            levels: [0; NOTES],
            notes: 0,
            reading: reading(root, quality),
        };
        let mut columns = vec![column(0, Quality::Major); 10];
        columns.extend(vec![column(7, Quality::Major); 1]);
        columns.extend(vec![column(7, Quality::Dominant7); 8]);
        columns.extend(vec![column(9, Quality::Minor); 2]);
        columns.extend(vec![column(7, Quality::Dominant7); 5]);
        let boxes: Vec<_> = runs(&columns).into_iter().map(|(from, to, chord)| (from, to, chord.unwrap().root)).collect();
        assert_eq!(boxes, [(0, 10, 0), (10, 26, 7)]);
    }

    #[test]
    fn the_spotlights_get_the_newest_chords_in_their_colors() {
        let start = Instant::now();
        let colors = ChordColors::default();
        let mut history = ChordHistory::default();
        for (index, root) in [0, 7, 9, 5, 2, 4].into_iter().enumerate() {
            history.update(reading(root, Quality::Major), start + Duration::from_secs(2 * index as u64));
        }
        let lights = history.lights(&colors, start + Duration::from_secs(11));
        assert_eq!(lights.len(), LAMPS + 1);
        assert_eq!(lights[0].color, colors.light(Chord { root: 4, quality: Quality::Major }));
        assert!((lights[0].age - 1.0).abs() < 1e-3 && (lights[1].age - 3.0).abs() < 1e-3);
        assert_eq!(lights[4].color, colors.light(Chord { root: 7, quality: Quality::Major }));
    }

    #[test]
    fn heat_runs_from_dark_to_light() {
        let brightness = |color: Color32| u32::from(color.r()) + u32::from(color.g()) + u32::from(color.b());
        let levels: Vec<u32> = (0..=255u8).step_by(15).map(|level| brightness(heat(level))).collect();
        assert!(levels.windows(2).all(|pair| pair[0] <= pair[1] + 30), "{levels:?}");
        assert_eq!(heat(255), Color32::from_rgb(252, 248, 172));
    }
}

/// Draws the chord views without a window, with a made-up progression, to
/// `target/chord-views.png`, and the wheels through several cameras to
/// `target/wheel-cameras.png`: `cargo test --release --lib chord_view_snapshot -- --ignored`.
#[cfg(all(test, not(target_os = "macos")))]
mod snapshot {
    use super::*;
    use crate::harmony::Quality;
    use crate::screen::Screen;
    use nih_plug_egui::egui;
    use std::time::Duration;

    const TEXT: Color32 = Color32::from_rgb(236, 236, 242);
    const PANEL: Color32 = Color32::from_rgb(24, 24, 30);

    /// C, G7, Am, F, Dm, Em, B°, C, G: a chord every two seconds, the last just come in.
    const KEY: Option<Key> = Some(Key { tonic: 0, minor: false });
    const PROGRESSION: [(u8, Quality); 9] = [
        (0, Quality::Major),
        (7, Quality::Dominant7),
        (9, Quality::Minor),
        (5, Quality::Major),
        (2, Quality::Minor),
        (4, Quality::Minor),
        (11, Quality::Diminished),
        (0, Quality::Major),
        (7, Quality::Major),
    ];

    fn history(now: Instant) -> ChordHistory {
        let mut history = ChordHistory::default();
        for (index, &(root, quality)) in PROGRESSION.iter().enumerate() {
            let ago = Duration::from_millis(2000 * (PROGRESSION.len() - 1 - index) as u64 + 150);
            let chord = Some(Chord { root, quality });
            history.update(Reading { key: KEY, chord, source: None }, now - ago);
        }
        history
    }

    #[test]
    #[ignore]
    fn chord_view_snapshot() {
        let now = Instant::now() + Duration::from_secs(60);
        let history = history(now);
        // The spectrum: each chord's notes in two octaves, louder at the root, over a little noise.
        let spectrum = Spectrum::default();
        for column in 0..SPECTRUM_COLUMNS {
            let (root, quality) = PROGRESSION[column * PROGRESSION.len() / SPECTRUM_COLUMNS];
            let chord = Chord { root, quality };
            let tones: Vec<usize> = chord.tones().collect();
            let mut levels = [0.0f32; NOTES];
            for (note, level) in levels.iter_mut().enumerate() {
                let pitch_class = (LOWEST_NOTE + note) % 12;
                let noise = 0.0002 * (1.0 + ((note * 7 + column * 13) % 11) as f32);
                *level = if tones.contains(&pitch_class) && (12..36).contains(&note) {
                    if pitch_class == usize::from(root) { 0.4 } else { 0.15 }
                } else {
                    noise
                };
            }
            let notes = tones.iter().fold(0u64, |bits, &tone| bits | 1 << (24 + (tone + 12 - usize::from(root)) % 12 + usize::from(root)));
            spectrum.push(&levels, if column % 40 < 25 { notes } else { 0 }, Reading { key: KEY, chord: Some(chord), source: None });
        }
        let colors = ChordColors::default();
        let mut view = SpectrogramView::default();

        let mut screen = Screen::painted(vec2(900.0, 640.0), 1.0);
        screen.frame(vec![], |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                let painter = ui.painter();
                let full = ui.max_rect();
                painter.rect_filled(full, 0.0, Color32::from_rgb(30, 30, 40));
                let strip = Rect::from_min_size(full.min, vec2(full.width(), 170.0));
                view.draw(painter, strip, &spectrum, &colors, Color32::WHITE);
                let stage = Rect::from_min_max(pos2(full.left(), strip.bottom()), full.max);
                let body = Rect::from_center_size(pos2(stage.center().x + 170.0, stage.center().y + 10.0), vec2(110.0, 330.0));
                let rig = crate::lights::StageLights::default().update(&history.lights(&colors, now), 0.6, true, None, 0.5, 0.0);
                rig.draw_beams(painter, body, stage, true);
                draw_wheel_stack(painter, stage, &WheelCamera::default(), &history, &colors, now, TEXT, PANEL);
                painter.rect_filled(body, 40.0, Color32::from_gray(190));
            });
        });
        screen.save("chord-views");

        // The same chords through other cameras: as they start, moved, seen from the side, almost
        // straight on, and tilted one way and another.
        let usual = WheelCamera::default();
        let middle = [0.28, 0.2];
        let cameras = [
            usual,
            WheelCamera { place: middle, view: [0.25, -0.2], ..usual },
            WheelCamera { place: [0.0, 0.2], view: [1.0, 0.0], ..usual },
            WheelCamera { place: middle, view: [-0.06, 0.05], ..usual },
            WheelCamera { place: [0.0, 0.1], view: [0.35, 0.05], tilt: [1.0, 0.0] },
            WheelCamera { place: [0.1, 0.0], view: [0.1, 0.5], tilt: [-0.5, 1.0] },
        ];
        let mut screen = Screen::painted(vec2(1260.0, 840.0), 1.0);
        screen.frame(vec![], |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                for (index, camera) in cameras.iter().enumerate() {
                    let corner = pos2((index % 3) as f32 * 420.0, (index / 3) as f32 * 420.0);
                    let stage = Rect::from_min_size(corner, vec2(416.0, 416.0));
                    ui.painter().rect_filled(stage, 0.0, Color32::from_rgb(30, 30, 40));
                    draw_wheel_stack(ui.painter(), stage, camera, &history, &colors, now, TEXT, PANEL);
                }
            });
        });
        screen.save("wheel-cameras");
    }
}
