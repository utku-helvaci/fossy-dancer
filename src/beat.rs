//! Hears the beat in the audio, for when the host's transport gives none: how strongly each
//! moment starts a sound (its onset strength), how fast the onsets repeat (the tempo), and where
//! the beats fall.
//!
//! The audio is split into four bands, from the kick drum up to the cymbals. Every 10 ms, how
//! much louder each band got is added up into the onset strength. The tempo is the lag at which
//! the last eight seconds of onset strength line up best with themselves, with a mild preference
//! for tempos near 120 BPM, where most dance music is. A comb of beats at that tempo, slid over
//! the latest onsets, finds where the beats fall, and a beat counter running at the tempo is
//! nudged towards them, so that the dancer never jumps.
//!
//! [`BeatTracker::prepare`] allocates; everything else is real-time safe.

use std::f32::consts::{SQRT_2, TAU};

/// Onset strength frames per second.
const FRAME_RATE: f32 = 100.0;
/// Onset strength kept for finding the tempo, in frames: eight seconds.
const HISTORY: usize = 800;
/// Onsets needed before the first tempo estimate: three seconds.
const MIN_HISTORY: usize = 300;
/// Frames between tempo estimates.
const ESTIMATE_EVERY: usize = 25;
const MIN_BPM: f32 = 60.0;
const MAX_BPM: f32 = 200.0;
/// Of several tempos that fit the audio, the one nearest to this is preferred...
const PREFERRED_BPM: f32 = 120.0;
/// ...falling off by this many octaves (a standard deviation). Narrow enough that a backbeat,
/// which repeats every other beat, does not halve the tempo.
const PREFERENCE_WIDTH: f32 = 0.5;
/// How well the onsets must repeat at the tempo (their normalized autocorrelation) to start
/// following it, and to keep following it.
const LOCK: f32 = 0.2;
const KEEP: f32 = 0.1;
/// Weak estimates in a row after which the beat counts as lost.
const WEAK_ESTIMATES: usize = 8;
/// Estimates in a row that must agree on a new tempo before it replaces the current one.
const AGREEING_ESTIMATES: usize = 3;
/// Quieter audio (RMS, full scale = 1) counts as silence...
const SILENCE: f32 = 0.002;
/// ...and this many frames of it end the beat.
const SILENCE_FRAMES: usize = 150;
/// Beats the phase comb looks back over, and how much each older one counts.
const COMB_BEATS: usize = 6;
const COMB_DECAY: f32 = 0.8;
/// Share of the phase error the beat counter corrects per frame.
const PHASE_GAIN: f64 = 0.05;
/// Turns band power into a loudness that hears a doubling the same at any level.
const LOUDNESS_SCALE: f32 = 1.0e4;
/// Band edges, in Hz: kick, body, snare and voice, cymbals.
const BAND_EDGES: [f32; 3] = [150.0, 600.0, 2_500.0];
/// Band power is smoothed below this frequency before it is sampled every frame, so that tones
/// beating against each other do not alias into a slow pulse.
const ENVELOPE_CUTOFF: f32 = 20.0;
/// Onset strength that varies less than this (a variance) has no beat in it.
const MIN_ONSET_VARIANCE: f32 = 1.0e-3;
/// A band must get louder by more than this per frame (in nepers, about 1.3 dB) for it to count
/// as an onset. Swells and the ripple of held tones stay below it; drums are far above.
const FLUX_THRESHOLD: f32 = 0.15;

/// A beat heard in the audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeardBeat {
    pub tempo: f64,
    /// A count of beats that runs at the tempo, with whole numbers on the beats.
    pub position: f64,
}

/// A second-order filter (RBJ cookbook, Butterworth Q).
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn low_pass(cutoff: f32, sample_rate: f32) -> Self {
        let (cos, alpha) = Self::prewarp(cutoff, sample_rate);
        Self::normalized([(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0], cos, alpha)
    }

    fn high_pass(cutoff: f32, sample_rate: f32) -> Self {
        let (cos, alpha) = Self::prewarp(cutoff, sample_rate);
        Self::normalized([(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0], cos, alpha)
    }

    fn prewarp(cutoff: f32, sample_rate: f32) -> (f32, f32) {
        let omega = TAU * cutoff.min(0.45 * sample_rate) / sample_rate;
        (omega.cos(), omega.sin() / SQRT_2)
    }

    fn normalized([b0, b1, b2]: [f32; 3], cos: f32, alpha: f32) -> Self {
        let a0 = 1.0 + alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let output = self.b0 * input + self.z1;
        self.z1 = self.b1 * input - self.a1 * output + self.z2;
        self.z2 = self.b2 * input - self.a2 * output;
        output
    }
}

/// Splits the audio into the four bands.
#[derive(Debug, Clone)]
struct Bands {
    low: Biquad,
    body: [Biquad; 2],
    mid: [Biquad; 2],
    high: Biquad,
}

impl Bands {
    fn new(sample_rate: f32) -> Self {
        let [kick, body, mid] = BAND_EDGES;
        Self {
            low: Biquad::low_pass(kick, sample_rate),
            body: [Biquad::high_pass(kick, sample_rate), Biquad::low_pass(body, sample_rate)],
            mid: [Biquad::high_pass(body, sample_rate), Biquad::low_pass(mid, sample_rate)],
            high: Biquad::high_pass(mid, sample_rate),
        }
    }

    fn split(&mut self, sample: f32) -> [f32; 4] {
        let [body_high, body_low] = &mut self.body;
        let [mid_high, mid_low] = &mut self.mid;
        [
            self.low.process(sample),
            body_low.process(body_high.process(sample)),
            mid_low.process(mid_high.process(sample)),
            self.high.process(sample),
        ]
    }
}

/// The tempo being followed.
#[derive(Debug, Clone, Copy)]
struct Tempo {
    /// Frames per beat.
    period: f32,
    weak: usize,
}

#[derive(Debug, Clone)]
struct State {
    /// Samples per frame, and seconds per frame.
    hop: usize,
    frame_seconds: f64,
    sample_rate: f64,
    bands: Bands,
    in_hop: usize,
    /// Each band's power, smoothed twice by a one-pole filter with this coefficient.
    envelopes: [[f32; 2]; 4],
    smoothing: f32,
    power: f32,
    loudness: [f32; 4],
    /// A running average of the onset strength, taken off it to leave the onsets.
    average: f32,
    /// Onsets, a ring of `HISTORY` frames.
    onsets: Vec<f32>,
    write: usize,
    filled: usize,
    since_estimate: usize,
    quiet_frames: usize,
    /// The onsets in order, for the tempo estimate.
    scratch: Vec<f32>,
    /// Normalized autocorrelation by lag.
    correlation: Vec<f32>,
    tempo: Option<Tempo>,
    /// A different tempo found lately, in frames per beat, and how many estimates in a row
    /// found it.
    candidate: Option<(f32, usize)>,
    /// The beat counter, as of the end of the last frame.
    position: f64,
}

/// Follows the beat of the audio. Lives on the audio thread.
#[derive(Debug, Clone, Default)]
pub struct BeatTracker {
    state: Option<Box<State>>,
}

impl BeatTracker {
    /// Allocates what the tracking needs. Call it before processing, off the audio thread.
    pub fn prepare(&mut self, sample_rate: f32) {
        let hop = (sample_rate / FRAME_RATE).round().max(1.0) as usize;
        let max_lag = lag_of(MIN_BPM).ceil() as usize;
        self.state = Some(Box::new(State {
            hop,
            frame_seconds: hop as f64 / f64::from(sample_rate),
            sample_rate: f64::from(sample_rate),
            bands: Bands::new(sample_rate),
            in_hop: 0,
            envelopes: [[0.0; 2]; 4],
            smoothing: 1.0 - (-TAU * ENVELOPE_CUTOFF / sample_rate).exp(),
            power: 0.0,
            loudness: [0.0; 4],
            average: 0.0,
            onsets: vec![0.0; HISTORY],
            write: 0,
            filled: 0,
            since_estimate: 0,
            quiet_frames: 0,
            scratch: vec![0.0; HISTORY],
            correlation: vec![0.0; 2 * max_lag + 2],
            tempo: None,
            candidate: None,
            position: 0.0,
        }));
    }

    /// Forgets the beat, as when the tracking is turned off. Real-time safe.
    pub fn forget(&mut self) {
        if let Some(state) = &mut self.state {
            state.forget();
        }
    }

    /// Listens to one block of audio and returns the beat, if there is a steady one.
    /// Real-time safe.
    pub fn process<C: AsRef<[f32]>>(&mut self, channels: &[C]) -> Option<HeardBeat> {
        let state = self.state.as_mut()?;
        let samples = channels.first().map_or(0, |channel| channel.as_ref().len());
        let scale = 1.0 / channels.len().max(1) as f32;
        for i in 0..samples {
            let sample: f32 = channels.iter().map(|channel| channel.as_ref()[i]).sum();
            state.push(sample * scale);
        }
        state.reading()
    }
}

/// Frames per beat at `bpm`.
fn lag_of(bpm: f32) -> f32 {
    60.0 * FRAME_RATE / bpm
}

/// How much tempos `lag` frames per beat apart are preferred.
fn preference(lag: f32) -> f32 {
    let octaves = (lag / lag_of(PREFERRED_BPM)).log2() / PREFERENCE_WIDTH;
    (-0.5 * octaves * octaves).exp()
}

/// The offset of the peak of a parabola through three points, from the middle one, in -0.5..0.5.
fn parabola_peak(before: f32, at: f32, after: f32) -> f32 {
    let curvature = before - 2.0 * at + after;
    if curvature < 0.0 {
        (0.5 * (before - after) / curvature).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

/// `value` wrapped into -0.5..0.5.
fn wrap_half(value: f64) -> f64 {
    value - value.round()
}

impl State {
    fn forget(&mut self) {
        self.in_hop = 0;
        self.envelopes = [[0.0; 2]; 4];
        self.power = 0.0;
        self.average = 0.0;
        self.onsets.fill(0.0);
        self.write = 0;
        self.filled = 0;
        self.since_estimate = 0;
        self.tempo = None;
        self.candidate = None;
    }

    fn push(&mut self, sample: f32) {
        for ([first, second], band) in self.envelopes.iter_mut().zip(self.bands.split(sample)) {
            *first += self.smoothing * (band * band - *first);
            *second += self.smoothing * (*first - *second);
        }
        self.power += sample * sample;
        self.in_hop += 1;
        if self.in_hop >= self.hop {
            self.frame();
        }
    }

    fn frame(&mut self) {
        let hop = self.hop as f32;
        let quiet = (self.power / hop).sqrt() < SILENCE;
        let mut strength = 0.0;
        for ([_, power], loudness) in self.envelopes.iter().zip(&mut self.loudness) {
            let now = (power * LOUDNESS_SCALE).ln_1p();
            strength += (now - *loudness - FLUX_THRESHOLD).max(0.0);
            *loudness = now;
        }
        self.in_hop = 0;
        self.power = 0.0;

        let onset = if quiet { 0.0 } else { (strength - self.average).max(0.0) };
        self.average += 0.1 * (strength - self.average);
        self.onsets[self.write] = onset;
        self.write = (self.write + 1) % HISTORY;
        self.filled = (self.filled + 1).min(HISTORY);

        self.quiet_frames = if quiet { self.quiet_frames + 1 } else { 0 };
        if self.quiet_frames >= SILENCE_FRAMES {
            self.forget();
            return;
        }

        self.since_estimate += 1;
        if self.since_estimate >= ESTIMATE_EVERY && self.filled >= MIN_HISTORY {
            self.since_estimate = 0;
            self.estimate();
        }
        if let Some(tempo) = self.tempo {
            self.position += 1.0 / f64::from(tempo.period);
            self.follow_phase(tempo.period);
        }
    }

    /// Looks for the tempo in the onsets, and decides whether to follow it.
    fn estimate(&mut self) {
        let Some((period, confidence)) = self.find_tempo() else {
            self.weaken();
            return;
        };

        let Some(mut tempo) = self.tempo else {
            if confidence >= LOCK {
                self.tempo = Some(Tempo { period, weak: 0 });
                self.candidate = None;
                // Start counting where the beats fall.
                self.position = self.measured_phase(period).map_or(0.0, |(phase, _)| f64::from(phase));
            }
            return;
        };

        if confidence < KEEP {
            self.weaken();
            return;
        }
        tempo.weak = 0;
        let ratio = period / tempo.period;
        if (ratio - 1.0).abs() < 0.05 {
            tempo.period += 0.25 * (period - tempo.period);
            self.candidate = None;
        } else if (ratio - 2.0).abs() < 0.1 || (ratio - 0.5).abs() < 0.05 {
            // The same beat at double or half the speed: stay with the one followed.
            self.candidate = None;
        } else {
            let agreeing = match self.candidate {
                Some((candidate, count)) if (period / candidate - 1.0).abs() < 0.05 => count + 1,
                _ => 1,
            };
            self.candidate = Some((period, agreeing));
            if agreeing >= AGREEING_ESTIMATES && confidence >= LOCK {
                tempo.period = period;
                self.candidate = None;
            }
        }
        self.tempo = Some(tempo);
    }

    fn weaken(&mut self) {
        if let Some(tempo) = &mut self.tempo {
            tempo.weak += 1;
            if tempo.weak >= WEAK_ESTIMATES {
                self.tempo = None;
                self.candidate = None;
            }
        }
    }

    /// The beat period in frames that best explains the onsets, and how well (the normalized
    /// autocorrelation at that lag).
    fn find_tempo(&mut self) -> Option<(f32, f32)> {
        let count = self.filled;
        let start = (self.write + HISTORY - count) % HISTORY;
        for (i, value) in self.scratch[..count].iter_mut().enumerate() {
            *value = self.onsets[(start + i) % HISTORY];
        }
        // A slight blur, so that beats which fall between frames still line up at whole lags.
        let mut previous = 0.0;
        for i in 0..count {
            let next = if i + 1 < count { self.scratch[i + 1] } else { 0.0 };
            let current = self.scratch[i];
            self.scratch[i] = 0.25 * previous + 0.5 * current + 0.25 * next;
            previous = current;
        }
        let samples = &mut self.scratch[..count];
        let mean = samples.iter().sum::<f32>() / count as f32;
        for value in samples.iter_mut() {
            *value -= mean;
        }
        let energy = samples.iter().map(|value| value * value).sum::<f32>() / count as f32;
        if energy < MIN_ONSET_VARIANCE {
            return None;
        }

        let min_lag = lag_of(MAX_BPM).floor() as usize;
        let max_lag = lag_of(MIN_BPM).ceil() as usize;
        let longest = (2 * max_lag + 1).min(count / 2).min(self.correlation.len() - 1);
        for lag in 1..=longest {
            let sum: f32 = samples[lag..].iter().zip(samples.iter()).map(|(a, b)| a * b).sum();
            self.correlation[lag] = sum / (count - lag) as f32 / energy;
        }
        let at = |lag: usize| self.correlation.get(lag).copied().filter(|_| lag <= longest).unwrap_or(0.0);
        let score = |lag: usize| preference(lag as f32) * (at(lag) + 0.5 * at(2 * lag)).max(0.0);

        let best = (min_lag..=max_lag.min(longest)).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
        let offset = if best > min_lag && best < max_lag {
            parabola_peak(score(best - 1), score(best), score(best + 1))
        } else {
            0.0
        };
        Some((best as f32 + offset, at(best)))
    }

    /// How far into a beat the latest frame is, as a fraction of the beat, from where the
    /// recent onsets fall; and how strongly they say so.
    fn measured_phase(&self, period: f32) -> Option<(f32, f32)> {
        let count = self.filled;
        let span = period * (COMB_BEATS - 1) as f32;
        if count < 2 || span + period >= count as f32 {
            return None;
        }
        // The onset `age` frames before the newest one, between frames by straight lines.
        let onset = |age: f32| {
            let whole = age.floor();
            let index = |back: usize| self.onsets[(self.write + 2 * HISTORY - 1 - back) % HISTORY];
            let first = index(whole as usize);
            let second = index(whole as usize + 1);
            first + (second - first) * (age - whole)
        };
        let comb = |since_beat: f32| {
            let mut weight = 1.0;
            let mut sum = 0.0;
            for beat in 0..COMB_BEATS {
                sum += weight * onset(since_beat + beat as f32 * period);
                weight *= COMB_DECAY;
            }
            sum
        };
        let steps = period.ceil() as usize;
        let scores = |step: usize| comb(step as f32);
        let best = (0..steps).max_by(|&a, &b| scores(a).total_cmp(&scores(b)))?;
        let strength = scores(best);
        if strength <= 0.0 {
            return None;
        }
        let before = scores((best + steps - 1) % steps);
        let after = scores((best + 1) % steps);
        let since_beat = best as f32 + parabola_peak(before, strength, after);
        Some(((since_beat / period).rem_euclid(1.0), strength))
    }

    /// Nudges the beat counter towards where the onsets put the beats.
    fn follow_phase(&mut self, period: f32) {
        if let Some((phase, _)) = self.measured_phase(period) {
            let error = wrap_half(f64::from(phase) - self.position.rem_euclid(1.0));
            self.position += PHASE_GAIN * error;
        }
    }

    fn reading(&self) -> Option<HeardBeat> {
        let tempo = self.tempo?;
        let beats_per_second = 1.0 / (f64::from(tempo.period) * self.frame_seconds);
        // Count on through the samples since the last frame.
        let since_frame = self.in_hop as f64 / self.sample_rate;
        Some(HeardBeat {
            tempo: 60.0 * beats_per_second,
            position: self.position + since_frame * beats_per_second,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 44_100.0;

    /// Noise that is the same on every run.
    struct Noise(u32);

    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        }
    }

    /// A drum loop: a kick on every beat, a snare on beats 2 and 4, and hi-hats on the eighths.
    /// The first beat falls on the first sample.
    fn drums(bpm: f32, seconds: f32, level: f32, noise: &mut Noise) -> Vec<f32> {
        let beat = 60.0 / bpm;
        (0..(seconds * RATE) as usize)
            .map(|i| {
                let t = i as f32 / RATE;
                let beats = t / beat;
                let since_beat = (beats.fract()) * beat;
                let since_eighth = ((beats * 2.0).fract()) * beat / 2.0;
                let kick = (TAU * 55.0 * since_beat).sin() * (-since_beat / 0.12).exp();
                let backbeat = beats.floor() as i64 % 2 == 1;
                let snare = if backbeat { noise.next() * 0.5 * (-since_beat / 0.08).exp() } else { 0.0 };
                let hat = noise.next() * 0.15 * (-since_eighth / 0.02).exp();
                level * (kick + snare + hat)
            })
            .collect()
    }

    /// Feeds `audio` in blocks of 512 and returns the last reading.
    fn listen(tracker: &mut BeatTracker, audio: &[f32]) -> Option<HeardBeat> {
        let mut reading = None;
        for block in audio.chunks(512) {
            reading = tracker.process(&[block]);
        }
        reading
    }

    fn tracker() -> BeatTracker {
        let mut tracker = BeatTracker::default();
        tracker.prepare(RATE);
        tracker
    }

    /// The beats the drums played by the end of `seconds`.
    fn played(bpm: f32, seconds: f32) -> f64 {
        f64::from(seconds * bpm / 60.0)
    }

    #[test]
    fn finds_the_tempo_and_the_beats_of_a_drum_loop() {
        for bpm in [90.0, 100.0, 120.0, 128.0, 140.0, 160.0] {
            let mut noise = Noise(7);
            let audio = drums(bpm, 12.0, 0.6, &mut noise);
            let heard = listen(&mut tracker(), &audio).unwrap_or_else(|| panic!("no beat at {bpm} BPM"));
            assert!((heard.tempo / f64::from(bpm) - 1.0).abs() < 0.02, "{bpm} BPM heard as {}", heard.tempo);
            let error = wrap_half(heard.position - played(bpm, audio.len() as f32 / RATE));
            assert!(error.abs() < 0.12, "{bpm} BPM: beats off by {error}");
        }
    }

    #[test]
    fn fast_music_may_count_half_time() {
        let mut noise = Noise(3);
        let heard = listen(&mut tracker(), &drums(174.0, 12.0, 0.6, &mut noise)).expect("a beat");
        let tempo = heard.tempo as f32;
        assert!((tempo / 174.0 - 1.0).abs() < 0.02 || (tempo / 87.0 - 1.0).abs() < 0.02, "heard {tempo}");
    }

    #[test]
    fn quiet_music_works_too() {
        let mut noise = Noise(11);
        let heard = listen(&mut tracker(), &drums(124.0, 12.0, 0.03, &mut noise)).expect("a beat");
        assert!((heard.tempo / 124.0 - 1.0).abs() < 0.02, "heard {}", heard.tempo);
    }

    #[test]
    fn hears_no_beat_in_silence_noise_or_a_held_chord() {
        assert_eq!(listen(&mut tracker(), &vec![0.0; (10.0 * RATE) as usize]), None);

        let mut noise = Noise(5);
        let hiss: Vec<f32> = (0..(10.0 * RATE) as usize).map(|_| 0.3 * noise.next()).collect();
        assert_eq!(listen(&mut tracker(), &hiss), None);

        let chord: Vec<f32> = (0..(10.0 * RATE) as usize)
            .map(|i| {
                let t = i as f32 / RATE;
                [261.6, 329.6, 392.0].iter().map(|f| 0.2 * (TAU * f * t).sin()).sum()
            })
            .collect();
        assert_eq!(listen(&mut tracker(), &chord), None);
    }

    #[test]
    fn follows_a_change_of_tempo() {
        let mut noise = Noise(9);
        let mut tracker = tracker();
        let first = listen(&mut tracker, &drums(100.0, 10.0, 0.5, &mut noise)).expect("a beat");
        assert!((first.tempo / 100.0 - 1.0).abs() < 0.02, "heard {}", first.tempo);
        let second = listen(&mut tracker, &drums(132.0, 12.0, 0.5, &mut noise)).expect("a beat");
        assert!((second.tempo / 132.0 - 1.0).abs() < 0.02, "heard {}", second.tempo);
    }

    #[test]
    fn the_beat_counter_never_jumps() {
        let mut noise = Noise(13);
        let audio = drums(118.0, 14.0, 0.5, &mut noise);
        let mut tracker = tracker();
        let mut last: Option<f64> = None;
        for block in audio.chunks(256) {
            if let Some(heard) = tracker.process(&[block]) {
                if let Some(last) = last {
                    let step = heard.position - last;
                    let expected = 256.0 / f64::from(RATE) * heard.tempo / 60.0;
                    assert!(step > 0.0 && step < 2.0 * expected + 0.02, "stepped {step}, expected about {expected}");
                }
                last = Some(heard.position);
            }
        }
        assert!(last.is_some());
    }

    #[test]
    fn silence_ends_the_beat() {
        let mut noise = Noise(21);
        let mut tracker = tracker();
        assert!(listen(&mut tracker, &drums(120.0, 10.0, 0.5, &mut noise)).is_some());
        assert_eq!(listen(&mut tracker, &vec![0.0; (2.0 * RATE) as usize]), None);
    }

    #[test]
    fn stereo_is_mixed_down() {
        let mut noise = Noise(17);
        let audio = drums(126.0, 12.0, 0.5, &mut noise);
        let mut tracker = tracker();
        let mut reading = None;
        for block in audio.chunks(512) {
            reading = tracker.process(&[block, block]);
        }
        let heard = reading.expect("a beat");
        assert!((heard.tempo / 126.0 - 1.0).abs() < 0.02, "heard {}", heard.tempo);
    }
}

/// Listens to a WAV file: `BEAT_WAV=song.wav cargo test --release hears_a_wav_file -- --ignored
/// --nocapture` prints what is heard, second by second. Takes 16-bit PCM.
#[cfg(test)]
pub(crate) mod wav_check {
    use super::*;

    /// The sample rate and the left channel of a 16-bit WAV file.
    pub(crate) fn read_wav(path: &std::path::Path) -> (f32, Vec<f32>) {
        let bytes = std::fs::read(path).unwrap();
        assert!(bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WAVE", "not a WAV file");
        let (mut channels, mut rate, mut data) = (2usize, 44_100.0f32, &bytes[0..0]);
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
            let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
            match &bytes[at..at + 4] {
                b"fmt " => {
                    assert_eq!(u16::from_le_bytes([body[14], body[15]]), 16, "only 16-bit PCM");
                    channels = usize::from(u16::from_le_bytes([body[2], body[3]]));
                    rate = u32::from_le_bytes(body[4..8].try_into().unwrap()) as f32;
                }
                b"data" => data = body,
                _ => {}
            }
            at += 8 + size + size % 2;
        }
        let samples = data
            .chunks_exact(2 * channels)
            .map(|frame| f32::from(i16::from_le_bytes([frame[0], frame[1]])) / 32768.0)
            .collect();
        (rate, samples)
    }

    #[test]
    #[ignore]
    fn hears_a_wav_file() {
        let (rate, samples) = read_wav(std::path::Path::new(&std::env::var("BEAT_WAV").expect("set BEAT_WAV to a WAV file")));
        let mut tracker = BeatTracker::default();
        tracker.prepare(rate);
        let block = 512;
        let per_second = (rate as usize / block).max(1);
        for (index, chunk) in samples.chunks(block).enumerate() {
            let heard = tracker.process(&[chunk]);
            if index % per_second == 0 {
                eprintln!("{:5.1} s: {heard:?}", (index * block) as f32 / rate);
            }
        }
    }
}
