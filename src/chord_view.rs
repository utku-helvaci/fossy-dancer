//! The editor's views of the harmony: a stack of chord wheels for the chords heard, a
//! spectrogram with each chord boxed in its color, and spotlights in the chords' colors that
//! light the dancer.

use crate::chords::{self, ChordColors, Ring};
use crate::harmony::{Chord, Key, Reading, LOWEST_NOTE, NOTES};
use crate::shared::{Column, Spectrum, SPECTRUM_COLUMNS};
use crate::vrm::render::{Spotlights, MAX_SPOTLIGHTS};
use glam::Vec3;
use nih_plug_egui::egui::{
    pos2, vec2, Align2, Color32, ColorImage, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::time::Instant;

/// Chords remembered for the wheels and the spotlights.
const HISTORY: usize = 16;
/// How long a new chord takes to come in front, in seconds.
const SLIDE_SECONDS: f32 = 0.35;
/// How much each wheel further back is faded.
const FADE_PER_WHEEL: f32 = 0.8;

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
        match self.heard.front_mut() {
            Some(last) if last.chord == chord => last.key = reading.key,
            _ => {
                self.heard.push_front(Heard {
                    chord,
                    key: reading.key,
                    at: now,
                });
                self.heard.truncate(HISTORY);
            }
        }
    }

    pub fn clear(&mut self) {
        self.heard.clear();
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

/// The point `radius` from `center`, `angle` radians clockwise from straight up.
fn polar(center: Pos2, radius: f32, angle: f32) -> Pos2 {
    center + vec2(angle.sin(), -angle.cos()) * radius
}

/// Adds a slice of a ring, between `inner` and `outer` and the angles `from` and `to`.
fn add_ring_slice(mesh: &mut Mesh, center: Pos2, inner: f32, outer: f32, from: f32, to: f32, fill: Color32) {
    const STEPS: u32 = 8;
    let base = mesh.vertices.len() as u32;
    for step in 0..=STEPS {
        let angle = from + (to - from) * step as f32 / STEPS as f32;
        mesh.colored_vertex(polar(center, outer, angle), fill);
        mesh.colored_vertex(polar(center, inner, angle), fill);
    }
    for step in 0..STEPS {
        let at = base + 2 * step;
        mesh.add_triangle(at, at + 1, at + 2);
        mesh.add_triangle(at + 1, at + 3, at + 2);
    }
}

/// The outline of a ring slice.
fn ring_slice_outline(center: Pos2, inner: f32, outer: f32, from: f32, to: f32) -> Vec<Pos2> {
    const STEPS: usize = 8;
    let arc = |radius: f32| (0..=STEPS).map(move |step| polar(center, radius, from + (to - from) * step as f32 / STEPS as f32));
    let mut points: Vec<Pos2> = arc(outer).collect();
    points.extend(arc(inner).collect::<Vec<_>>().into_iter().rev());
    points
}

/// Adds an ellipse that fades from `color` in the middle to nothing at its edge.
fn add_glow(mesh: &mut Mesh, center: Pos2, radii: Vec2, color: Color32) {
    const STEPS: u32 = 32;
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(center, color);
    for step in 0..STEPS {
        let angle = TAU * step as f32 / STEPS as f32;
        mesh.colored_vertex(center + vec2(angle.cos() * radii.x, angle.sin() * radii.y), Color32::TRANSPARENT);
    }
    for step in 0..STEPS {
        mesh.add_triangle(base, base + 1 + step, base + 1 + (step + 1) % STEPS);
    }
}

/// The rings' inner and outer radii, as fractions of the wheel's.
const RINGS: [(f32, f32); 3] = [(0.70, 1.0), (0.47, 0.70), (0.30, 0.47)];

/// Draws a chord wheel at `center`: the circle of fifths with its major, minor and diminished
/// rings in the chords' colors, the key's own chords framed and numbered, and the chord `heard`
/// lit and named in the middle. `opacity` fades all of it.
#[allow(clippy::too_many_arguments)]
pub fn draw_wheel(
    painter: &Painter,
    center: Pos2,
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

    painter.circle_filled(center, radius + 2.0, with_opacity(rgb(background), 0.92 * opacity));
    let mut mesh = Mesh::default();
    let mut outlines = Vec::new();
    let mut labels = Vec::new();
    for (ring_index, &ring) in Ring::ALL.iter().enumerate() {
        let (inner, outer) = RINGS[ring_index];
        let (inner, outer) = (radius * inner + 1.0, radius * outer - 1.0);
        for place in 0..12 {
            let middle = place as f32 * slice;
            let (from, to) = (middle - slice / 2.0 + gap, middle + slice / 2.0 - gap);
            let numeral = key.and_then(|key| chords::roman(key, ring, place));
            let is_lit = lit == Some((ring, place));
            let cell = colors.cell(ring, place);
            let fill = if is_lit {
                with_opacity(cell, opacity)
            } else {
                let amount = if numeral.is_some() { 0.42 } else { 0.18 };
                with_opacity(tint(background, cell, amount), opacity)
            };
            add_ring_slice(&mut mesh, center, inner, outer, from, to, fill);
            if is_lit || numeral.is_some() {
                let stroke = if is_lit {
                    Stroke::new(2.0, text.gamma_multiply(opacity))
                } else {
                    Stroke::new(1.0, text.gamma_multiply(0.45 * opacity))
                };
                outlines.push(Shape::closed_line(ring_slice_outline(center, inner, outer, from, to), stroke));
            }

            let size = match ring {
                Ring::Major => (radius * 0.11).clamp(7.0, 18.0),
                Ring::Minor => (radius * 0.085).clamp(6.0, 14.0),
                Ring::Diminished => (radius * 0.065).clamp(5.0, 11.0),
            };
            let at = polar(center, (inner + outer) / 2.0, middle);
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
        painter.text(at, Align2::CENTER_CENTER, label, FontId::proportional(size), ink);
    }

    // The middle: the chord's name, its numeral, and the key.
    let Some(heard) = heard else {
        return;
    };
    let name_size = (radius * 0.16).clamp(9.0, 26.0);
    let chord_color = colors.light(heard.chord);
    painter.text(
        center - vec2(0.0, name_size * 0.25),
        Align2::CENTER_CENTER,
        heard.chord.name(heard.key),
        FontId::proportional(name_size),
        with_opacity(chord_color, opacity),
    );
    if let Some(key) = heard.key {
        if radius > 50.0 {
            painter.text(
                center + vec2(0.0, name_size * 0.75),
                Align2::CENTER_CENTER,
                format!("{} · {}", key.roman(heard.chord), key.name()),
                FontId::proportional(name_size * 0.45),
                text.gamma_multiply(0.8 * opacity),
            );
        }
    }
}

/// Draws the wheels of the chords heard over `rect`: the newest in front, at the upper left, and
/// the ones before it stacked below and to the right, fading until they leave the stage.
pub fn draw_wheel_stack(
    painter: &Painter,
    rect: Rect,
    history: &ChordHistory,
    colors: &ChordColors,
    now: Instant,
    text: Color32,
    background: Color32,
) {
    let painter = painter.with_clip_rect(rect);
    let radius = (rect.width().min(rect.height()) * 0.22).clamp(36.0, 150.0);
    let origin = rect.left_top() + Vec2::splat(radius + 8.0);
    let step = vec2(radius * 0.5, radius * 0.38);
    if history.heard.is_empty() {
        draw_wheel(&painter, origin, radius, None, colors, 0.35, text, background);
        return;
    }
    let arrival = history.arrival(now);
    for (index, heard) in history.heard.iter().enumerate().rev() {
        // The newest fades in; the others move one place back.
        let (place, mut opacity) = if index == 0 { (0.0, arrival) } else { (index as f32 - 1.0 + arrival, 1.0) };
        opacity *= FADE_PER_WHEEL.powf(place);
        let center = origin + step * place;
        if opacity < 0.03 || center.x - radius > rect.right() || center.y - radius > rect.bottom() {
            continue;
        }
        draw_wheel(&painter, center, radius, Some(heard), colors, opacity, text, background);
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
            painter.hline(plot.x_range(), y, Stroke::new(1.0, text.gamma_multiply(0.12)));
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
        let mut start = 0;
        while start < self.columns.len() {
            let chord = self.columns[start].reading.chord;
            let mut end = start;
            while end + 1 < self.columns.len() && self.columns[end + 1].reading.chord == chord {
                end += 1;
            }
            if let Some(chord) = chord {
                let key = self.columns[end].reading.key;
                let color = colors.light(chord);
                let (left, right) = (x(start), x(end + 1));
                let tones: Vec<usize> = chord.tones().collect();
                for note in 0..NOTES {
                    if tones.contains(&((LOWEST_NOTE + note) % 12)) {
                        let band = Rect::from_min_max(pos2(left, row_top(note)), pos2(right, row_top(note) + row));
                        painter.rect_filled(band, 0.0, with_opacity(color, 0.13));
                    }
                }
                let frame = Rect::from_min_max(pos2(left, rect.top() + 1.0), pos2(right, plot.bottom()));
                painter.rect_filled(frame, 2.0, with_opacity(color, 0.08));
                painter.rect_stroke(frame, 2.0, Stroke::new(1.5, with_opacity(color, 0.9)), egui_inside());
                let name = painter.layout_no_wrap(chord.name(key), FontId::proportional(label_size), with_opacity(color, 1.0));
                if name.size().x + 4.0 < right - left {
                    painter.galley(pos2(left + 2.0, rect.top() + 2.0), name, Color32::WHITE);
                }
            }
            start = end + 1;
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

/// Strokes go inside the rectangle.
fn egui_inside() -> nih_plug_egui::egui::StrokeKind {
    nih_plug_egui::egui::StrokeKind::Inside
}

/// A spotlight for a chord heard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub color: [u8; 3],
    /// From 0 (off) to 1.
    pub strength: f32,
    /// Where its lamp hangs, as a fraction of the stage's width.
    pub from: f32,
    /// Where it points, from the dancer's middle, in half widths of the dancer.
    pub aim: f32,
}

/// Where the lamps hang, as fractions of the stage width, and how strong each shines: the
/// newest chord's in the middle and brightest, the ones before at the sides. The last lamp is
/// the one going out.
const LAMPS: [f32; MAX_SPOTLIGHTS + 1] = [0.5, 0.14, 0.86, 0.3, 0.7];
const STRENGTHS: [f32; MAX_SPOTLIGHTS + 1] = [1.0, 0.62, 0.42, 0.26, 0.0];

/// The spotlights of the chords heard, as of `now` and `beat`: each chord's moves to the next
/// lamp as new ones come, and they sway with the beat.
pub fn spots(history: &ChordHistory, colors: &ChordColors, now: Instant, beat: f64) -> Vec<Spot> {
    let arrival = history.arrival(now);
    history
        .heard
        .iter()
        .take(MAX_SPOTLIGHTS + 1)
        .enumerate()
        .map(|(index, heard)| {
            let (from, strength) = if index == 0 {
                (LAMPS[0], STRENGTHS[0] * arrival)
            } else {
                let blend = |values: &[f32]| values[index - 1] + (values[index] - values[index - 1]) * arrival;
                (blend(&LAMPS), blend(&STRENGTHS))
            };
            let sway = ((beat * 0.5 + index as f64 * 0.7) * std::f64::consts::PI).sin() as f32 * 0.35;
            Spot {
                color: colors.light(heard.chord),
                strength,
                from,
                aim: sway,
            }
        })
        .filter(|spot| spot.strength > 0.01)
        .collect()
}

/// Draws the spotlights' beams and the pools of light at the dancer's feet, before the dancer.
pub fn draw_beams(painter: &Painter, stage: Rect, body: Rect, spots: &[Spot]) {
    let painter = painter.with_clip_rect(stage);
    let mut mesh = Mesh::default();
    let floor = body.bottom() - body.height() * 0.02;
    let half = body.width() * 0.45 + 6.0;
    for spot in spots.iter().rev() {
        let source = pos2(stage.left() + spot.from * stage.width(), stage.top() - 4.0);
        let target = body.center().x + spot.aim * body.width() * 0.5;
        let base = mesh.vertices.len() as u32;
        let near = with_opacity(spot.color, 0.24 * spot.strength);
        let far = with_opacity(spot.color, 0.07 * spot.strength);
        mesh.colored_vertex(source - vec2(4.0, 0.0), near);
        mesh.colored_vertex(source + vec2(4.0, 0.0), near);
        mesh.colored_vertex(pos2(target - half, floor), far);
        mesh.colored_vertex(pos2(target + half, floor), far);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
        add_glow(
            &mut mesh,
            pos2(target, floor),
            vec2(half * 1.15, (body.height() * 0.07).max(6.0)),
            with_opacity(spot.color, 0.5 * spot.strength),
        );
    }
    painter.add(Shape::mesh(mesh));
}

/// Draws the light falling on a sprite dancer, after the dancer.
pub fn draw_light_on(painter: &Painter, body: Rect, spots: &[Spot]) {
    let mut mesh = Mesh::default();
    for spot in spots.iter().rev() {
        let center = body.center() + vec2(spot.aim * body.width() * 0.25, -body.height() * 0.05);
        add_glow(&mut mesh, center, body.size() * 0.55, with_opacity(spot.color, 0.24 * spot.strength));
    }
    painter.add(Shape::mesh(mesh));
}

/// The spotlights as lights on a 3D dancer standing in `body` on `stage`.
pub fn model_lights(spots: &[Spot], stage: Rect, body: Rect) -> Spotlights {
    let mut lights = Spotlights::default();
    for (index, spot) in spots.iter().take(MAX_SPOTLIGHTS).enumerate() {
        let source = stage.left() + spot.from * stage.width();
        let across = ((source - body.center().x) / body.height().max(1.0)).clamp(-1.5, 1.5);
        let linear = Vec3::from_array(spot.color.map(|channel| (f32::from(channel) / 255.0).powf(2.2)));
        lights.directions[index] = Vec3::new(across, 1.0, 0.55);
        lights.colors[index] = linear * spot.strength * 1.3;
        lights.count = index + 1;
    }
    lights
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harmony::Quality;
    use std::time::Duration;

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
    fn spotlights_pass_from_lamp_to_lamp() {
        let start = Instant::now();
        let colors = ChordColors::default();
        let mut history = ChordHistory::default();
        history.update(reading(0, Quality::Major), start);
        history.update(reading(7, Quality::Major), start + Duration::from_secs(2));
        // Just after G comes in, C is still in the middle lamp, and G is dark.
        let early = spots(&history, &colors, start + Duration::from_secs(2), 0.0);
        assert_eq!(early.len(), 1);
        assert_eq!(early[0].from, LAMPS[0]);
        // Once it has come in, G shines from the middle and C from the side, dimmer.
        let later = spots(&history, &colors, start + Duration::from_secs(3), 0.0);
        assert_eq!(later.len(), 2);
        assert_eq!(later[0].color, colors.light(Chord { root: 7, quality: Quality::Major }));
        assert!((later[0].strength - 1.0).abs() < 1e-4 && (later[1].strength - STRENGTHS[1]).abs() < 1e-4);
        assert!((later[1].from - LAMPS[1]).abs() < 1e-4);
        let stage = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        let body = Rect::from_center_size(pos2(200.0, 160.0), vec2(80.0, 200.0));
        let lights = model_lights(&later, stage, body);
        assert_eq!(lights.count, 2);
        // The side lamp lights the dancer from the viewer's left.
        assert!(lights.directions[1].x < 0.0 && lights.directions[0].x.abs() < 1e-4);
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
/// `target/chord-views.png`: `cargo test --release --lib chord_view_snapshot -- --ignored`.
#[cfg(all(test, not(target_os = "macos")))]
mod snapshot {
    use super::*;
    use crate::harmony::Quality;
    use crate::vrm::snapshot::Headless;
    use egui_glow::glow::{self, HasContext};
    use nih_plug_egui::egui;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    #[ignore]
    fn chord_view_snapshot() {
        let headless = Headless::new();
        let gl = Arc::new(headless.gl());
        let (width, height) = (900u32, 640u32);
        unsafe {
            let framebuffer = gl.create_framebuffer().unwrap();
            let color = gl.create_renderbuffer().unwrap();
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(color));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::RGBA8, width as i32, height as i32);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
            gl.framebuffer_renderbuffer(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::RENDERBUFFER, Some(color));
            gl.viewport(0, 0, width as i32, height as i32);
        }
        let mut painter = egui_glow::Painter::new(gl.clone(), "", None, false).unwrap();

        // C, G7, Am, F, Dm, Em, B°, C, G: a chord every two seconds, the last just come in.
        let key = Some(Key { tonic: 0, minor: false });
        let progression = [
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
        let now = Instant::now() + Duration::from_secs(60);
        let mut history = ChordHistory::default();
        for (index, &(root, quality)) in progression.iter().enumerate() {
            let ago = Duration::from_millis(2000 * (progression.len() - 1 - index) as u64 + 150);
            history.update(Reading { key, chord: Some(Chord { root, quality }), source: None }, now - ago);
        }
        // The spectrum: each chord's notes in two octaves, louder at the root, over a little noise.
        let spectrum = Spectrum::default();
        for column in 0..SPECTRUM_COLUMNS {
            let (root, quality) = progression[column * progression.len() / SPECTRUM_COLUMNS];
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
            spectrum.push(&levels, if column % 40 < 25 { notes } else { 0 }, Reading { key, chord: Some(chord), source: None });
        }
        let colors = ChordColors::default();
        let mut view = SpectrogramView::default();

        let ctx = egui::Context::default();
        let mut draw = |ctx: &egui::Context| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                let painter = ui.painter();
                let full = ui.max_rect();
                painter.rect_filled(full, 0.0, Color32::from_rgb(30, 30, 40));
                let strip = Rect::from_min_size(full.min, vec2(full.width(), 170.0));
                view.draw(painter, strip, &spectrum, &colors, Color32::WHITE);
                let stage = Rect::from_min_max(pos2(full.left(), strip.bottom()), full.max);
                let body = Rect::from_center_size(pos2(stage.center().x + 170.0, stage.center().y + 10.0), vec2(110.0, 330.0));
                let lit = spots(&history, &colors, now, 0.6);
                draw_beams(painter, stage, body, &lit);
                draw_wheel_stack(painter, stage, &history, &colors, now, Color32::from_rgb(236, 236, 242), Color32::from_rgb(24, 24, 30));
                painter.rect_filled(body, 40.0, Color32::from_gray(190));
                draw_light_on(painter, body, &lit);
            });
        };
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width as f32, height as f32))),
            ..Default::default()
        };
        // Twice, so that the fonts are in place; the textures come with the first.
        let first = ctx.run(input(), &mut draw);
        painter.paint_and_update_textures([width, height], first.pixels_per_point, &[], &first.textures_delta);
        let output = ctx.run(input(), &mut draw);
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);

        unsafe {
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
        painter.paint_and_update_textures([width, height], output.pixels_per_point, &primitives, &output.textures_delta);

        let mut pixels = vec![0u8; (width * height * 4) as usize];
        unsafe {
            gl.read_pixels(0, 0, width as i32, height as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut pixels)));
        }
        let mut image = image::RgbaImage::new(width, height);
        for (y, row) in pixels.chunks_exact((width * 4) as usize).enumerate() {
            for (x, pixel) in row.chunks_exact(4).enumerate() {
                image.put_pixel(x as u32, height - 1 - y as u32, image::Rgba([pixel[0], pixel[1], pixel[2], 255]));
            }
        }
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/chord-views.png");
        image.save(&out).unwrap();
        eprintln!("wrote {}", out.display());
        painter.destroy();
        drop(headless);
    }
}
