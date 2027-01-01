//! Hears music: level, ten bars, beats and tempo. A port of musicTick, fluxTick and estimateTempo in renderer.js, which read
//! a Web Audio AnalyserNode, so the numbers here are made the same way (Blackman window, 1024 samples, -100..-30 dB).
use crate::audio;
use std::{
    f32::consts::PI,
    sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc, Mutex},
    thread::{park, sleep, spawn, Thread},
    time::{Duration, Instant},
};

const RATE: u32 = 48_000;
const SIZE: usize = 1024;
/// 10 ms: how often onsets are measured. Every fourth one also updates the bars and the beat.
const HOP: usize = 480;
const HZ: f32 = RATE as f32 / SIZE as f32;
const BANDS: [f32; 11] = [60.0, 120.0, 200.0, 320.0, 500.0, 800.0, 1300.0, 2200.0, 4000.0, 7000.0, 12000.0];

#[derive(Clone, Copy, Default)]
pub struct Heard { pub playing: bool, pub level: f32, pub bars: [f32; 10], pub bpm: f32, pub beats: u32 }

pub struct Ear {
    pub heard: Heard,
    window: Vec<f32>,
    turns: Vec<(f32, f32)>,
    last: Vec<f32>,
    smooth: Vec<f32>,
    before: Vec<f32>,
    onsets: Vec<f32>,
    bass: Vec<f32>,
    now: u64,
    last_beat: u64,
    loud: Option<u64>,
    quiet: Option<u64>,
    tempo: Tempo,
}

impl Ear {
    pub fn new() -> Self {
        let at = |i: usize, n: f32| 2.0 * PI * i as f32 * n / SIZE as f32;
        Ear {
            heard: Heard::default(),
            window: (0..SIZE).map(|i| 0.42 - 0.5 * at(i, 1.0).cos() + 0.08 * at(i, 2.0).cos()).collect(),
            turns: (0..SIZE / 2).map(|i| (at(i, 1.0).cos(), -at(i, 1.0).sin())).collect(),
            last: vec![0.0; SIZE], smooth: vec![0.0; SIZE / 2], before: vec![0.0; SIZE / 2], onsets: vec![], bass: vec![],
            now: 0, last_beat: 0, loud: None, quiet: None, tempo: Tempo::default(),
        }
    }

    /// Loudness of each frequency in the last 1024 samples.
    fn spectrum(&self) -> Vec<f32> {
        let bits = SIZE.trailing_zeros();
        let mut z: Vec<(f32, f32)> = (0..SIZE).map(|i| { let j = i.reverse_bits() >> (usize::BITS - bits); (self.last[j] * self.window[j], 0.0) }).collect();
        let mut half = 1;
        while half < SIZE {
            for start in (0..SIZE).step_by(half * 2) {
                for k in 0..half {
                    let (w, a, b) = (self.turns[k * (SIZE / 2 / half)], z[start + k], z[start + k + half]);
                    let t = (b.0 * w.0 - b.1 * w.1, b.0 * w.1 + b.1 * w.0);
                    z[start + k] = (a.0 + t.0, a.1 + t.1);
                    z[start + k + half] = (a.0 - t.0, a.1 - t.1);
                }
            }
            half *= 2;
        }
        z[..SIZE / 2].iter().map(|c| c.0.hypot(c.1) / SIZE as f32).collect()
    }

    /// The next 10 ms of sound (HOP samples).
    pub fn feed(&mut self, sound: &[f32]) {
        self.last.drain(..sound.len());
        self.last.extend_from_slice(sound);
        self.now += 10;
        let byte = |m: f32| ((20.0 * m.max(1e-9).log10() + 100.0) / 70.0 * 255.0).clamp(0.0, 255.0).floor();
        let now = self.spectrum();

        // onset strength: how much the spectrum just rose
        let (lo, hi, bass_top) = (((40.0 / HZ) as usize).max(1), (5000.0 / HZ) as usize, (250.0 / HZ) as usize);
        let mut rise = 0.0;
        for i in lo..=hi {
            let v = byte(now[i]);
            let d = v - self.before[i];
            if d > 0.0 { rise += if i <= bass_top { d * 1.5 } else { d }; }
            self.before[i] = v;
        }
        self.onsets.push(rise);
        if self.onsets.len() > 800 { self.onsets.remove(0); }

        if self.now % 40 == 0 {
            for (s, m) in self.smooth.iter_mut().zip(&now) { *s = 0.55 * *s + 0.45 * m; }
            self.look(byte);
        }
        if self.now % 500 == 0 && self.heard.playing { self.tempo.add(estimate(&self.onsets)); self.heard.bpm = self.tempo.bpm; }
    }

    fn look(&mut self, byte: impl Fn(f32) -> f32) {
        let avg = |lo: f32, hi: f32| {
            let part = &self.smooth[((lo / HZ) as usize).max(1)..=((hi / HZ) as usize).min(SIZE / 2 - 1)];
            part.iter().map(|m| byte(*m)).sum::<f32>() / part.len() as f32 / 255.0
        };
        let (bass, level) = (avg(40.0, 160.0), avg(40.0, 8000.0));
        let bars: Vec<f32> = BANDS.windows(2).map(|b| avg(b[0], b[1])).collect();
        self.heard.level = level;
        for (old, new) in self.heard.bars.iter_mut().zip(bars) { *old = new.max(*old * 0.78); }

        // beat = bass jumps clearly above its recent average
        self.bass.push(bass);
        if self.bass.len() > 40 { self.bass.remove(0); }
        let mean = self.bass.iter().sum::<f32>() / self.bass.len() as f32;
        if self.bass.len() > 15 && bass > 0.35 && bass > mean + 0.05 && self.now - self.last_beat > 280 { self.last_beat = self.now; self.heard.beats += 1; }

        // playing = sound for a moment; stopped = quiet for a few seconds
        if level > 0.08 { self.quiet = None; self.loud.get_or_insert(self.now); }
        else if level < 0.04 { self.loud = None; self.quiet.get_or_insert(self.now); }
        if !self.heard.playing && self.loud.is_some_and(|t| self.now - t > 1200) { self.heard.playing = true; }
        else if self.heard.playing && self.quiet_for() > 4000 { self.heard.playing = false; self.heard.bpm = 0.0; self.tempo = Tempo::default(); }
    }

    pub fn quiet_for(&self) -> u64 { self.quiet.map_or(0, |t| self.now - t) }
}

/// Tempo from onset strengths 10 ms apart: (beats per minute, how sure).
fn estimate(onsets: &[f32]) -> Option<(f32, f32)> {
    let n = onsets.len();
    if n < 400 { return None; } // at least 4 seconds of sound
    let mut sums = vec![0.0f64; n + 1];
    for i in 0..n { sums[i + 1] = sums[i] + onsets[i] as f64; }
    // remove the slow-moving level, keep only the peaks
    let e: Vec<f32> = (0..n).map(|i| {
        let (lo, hi) = (i.saturating_sub(25), (i + 26).min(n));
        (onsets[i] - ((sums[hi] - sums[lo]) / (hi - lo) as f64) as f32).max(0.0)
    }).collect();
    // how well it repeats after a lag, which can fall between two samples
    let repeats = |lag: f32| {
        let first = lag.ceil() as usize;
        if first >= n { return 0.0; }
        let f = first as f32 - lag;
        (first..n).map(|i| { let j = i - first; e[i] * (e[j] * (1.0 - f) + e[(j + 1).min(n - 1)] * f) }).sum::<f32>() / (n - first) as f32
    };
    let scores: Vec<f32> = (0..=260).map(|i| {
        let bpm = 60.0 + i as f32 * 0.5;
        let lag = 6000.0 / bpm;
        // a real beat repeats at 1x, 2x and 3x its period; everyday tempos are a little more likely
        let usual = (bpm / 120.0).log2() / 0.75;
        (repeats(lag) + 0.5 * repeats(2.0 * lag) + 0.33 * repeats(3.0 * lag)) * (-0.5 * usual * usual).exp()
    }).collect();
    let best = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b]))?;
    let mut off = 0.0;
    if best > 0 && best < scores.len() - 1 { // between two steps, through the peak
        let (a, b, c) = (scores[best - 1], scores[best], scores[best + 1]);
        let d = a - 2.0 * b + c;
        if d < 0.0 { off = (0.5 * (a - c) / d).clamp(-0.5, 0.5); }
    }
    let mut sorted = scores.clone();
    sorted.sort_by(f32::total_cmp);
    Some((60.0 + (best as f32 + off) * 0.5, scores[best] / sorted[sorted.len() / 2].max(1e-9)))
}

/// Keeps the shown tempo steady: follows small drifts, and jumps only after several estimates agree.
#[derive(Default)]
struct Tempo { bpm: f32, other: f32, agree: u32 }

impl Tempo {
    fn add(&mut self, found: Option<(f32, f32)>) {
        let Some((bpm, _)) = found.filter(|f| f.1 >= 2.2) else { return };
        let close = |a: f32, b: f32, by: f32| b > 0.0 && (a - b).abs() / b < by;
        if close(bpm, self.bpm, 0.025) { self.bpm += (bpm - self.bpm) * 0.25; self.other = 0.0; self.agree = 0; return; }
        self.agree = if close(bpm, self.other, 0.03) { self.agree + 1 } else { 1 };
        self.other = bpm;
        let octave = close(bpm, self.bpm * 2.0, 0.04) || close(bpm, self.bpm / 2.0, 0.04);
        if self.agree >= if self.bpm == 0.0 { 2 } else if octave { 10 } else { 5 } { *self = Tempo { bpm, ..Default::default() }; }
    }
}

/// Listens on its own thread while `want` is on.
pub struct Listening { shared: Arc<Shared>, thread: Thread }
struct Shared { want: AtomicBool, mic: AtomicBool, heard: Mutex<Heard> }

impl Listening {
    pub fn start() -> Self {
        let shared = Arc::new(Shared { want: AtomicBool::new(false), mic: AtomicBool::new(false), heard: Mutex::default() });
        let s = shared.clone();
        let thread = spawn(move || { audio::init(); loop { s.listen(); } }).thread().clone();
        Listening { shared, thread }
    }
    pub fn want(&self, on: bool, mic: bool) {
        self.shared.mic.store(mic, Relaxed);
        if self.shared.want.swap(on, Relaxed) != on { self.thread.unpark(); }
    }
    pub fn heard(&self) -> Heard { self.shared.heard.lock().map(|h| *h).unwrap_or_default() }
}

impl Shared {
    fn set(&self, h: Heard) { if let Ok(mut m) = self.heard.lock() { *m = h; } }

    fn listen(&self) {
        self.set(Heard::default());
        while !self.want.load(Relaxed) { park(); }
        let mic = self.mic.load(Relaxed);
        // Listening costs a little even in silence, so ask the speakers once a second how loud they are, and start when there is sound.
        if !mic && !audio::peak().is_ok_and(|p| p > 0.001) { sleep(Duration::from_secs(1)); return; }
        let Ok(source) = audio::Listener::open(mic, RATE) else { sleep(Duration::from_secs(5)); return };
        let (mut ear, mut sound, mut last) = (Ear::new(), Vec::new(), Instant::now());
        while self.want.load(Relaxed) && self.mic.load(Relaxed) == mic {
            sleep(Duration::from_millis(20));
            let had = sound.len();
            if source.read(&mut sound).is_err() { return; } // the speakers were changed or unplugged: start over
            if sound.len() > had { last = Instant::now(); }
            else if last.elapsed() > Duration::from_millis(80) { sound.resize(had + 2 * HOP, 0.0); } // nothing plays: that is silence
            let whole = sound.len() / HOP * HOP;
            for ten_ms in sound[..whole].chunks(HOP) { ear.feed(ten_ms); }
            sound.drain(..whole);
            self.set(ear.heard);
            if !mic && !ear.heard.playing && ear.quiet_for() > 20_000 { return; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kick drum and hi-hat at `bpm` over soft noise and a tone. Real music fills the whole spectrum too.
    fn song(bpm: f32, secs: f32) -> Vec<f32> {
        let every = 60.0 / bpm * RATE as f32;
        let mut seed = 1u32;
        (0..(secs * RATE as f32) as usize).map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 16) as f32 / 32768.0 - 1.0;
            let k = (i as f32 % every) / RATE as f32; // since the last beat
            0.7 * (2.0 * PI * 70.0 * k).sin() * (-k * 18.0).exp() + noise * (0.004 + 0.05 * (-k * 60.0).exp()) + 0.05 * (2.0 * PI * 440.0 * i as f32 / RATE as f32).sin()
        }).collect()
    }
    fn drums(ear: &mut Ear, bpm: f32, secs: f32) { for hop in song(bpm, secs).chunks_exact(HOP) { ear.feed(hop); } }

    /// What Chromium's AnalyserNode says about the first 2 seconds of the same sound (the
    /// numbers were read once with an OfflineAudioContext: average byte of 40-160 Hz, 40-8000 Hz and 500-800 Hz).
    #[test]
    fn measures_like_the_web_page_did() {
        let mut ear = Ear::new();
        for hop in song(120.0, 2.0).chunks_exact(HOP) { ear.feed(hop); }
        let byte = |m: f32| ((20.0 * m.max(1e-9).log10() + 100.0) / 70.0 * 255.0).clamp(0.0, 255.0).floor();
        let now = ear.spectrum();
        let avg = |lo: f32, hi: f32| { let p = &now[(lo / HZ) as usize..=(hi / HZ) as usize]; p.iter().map(|m| byte(*m)).sum::<f32>() / p.len() as f32 };
        for ((lo, hi), web) in [((60.0, 160.0), CHROMIUM[0]), ((40.0, 8000.0), CHROMIUM[1]), ((500.0, 800.0), CHROMIUM[2])] {
            assert!((avg(lo, hi) - web).abs() < 3.0, "{lo}-{hi} Hz: {} here, {web} in Chromium", avg(lo, hi));
        }
    }
    const CHROMIUM: [f32; 3] = [53.0, 39.2, 75.4];

    #[test]
    fn finds_the_beat() {
        for bpm in [90.0, 120.0, 140.0] {
            let mut ear = Ear::new();
            drums(&mut ear, bpm, 12.0);
            let h = ear.heard;
            assert!(h.playing);
            assert!((h.bpm - bpm).abs() < 2.0, "{bpm}: heard {}", h.bpm);
            let beats = 12.0 * bpm / 60.0;
            assert!((h.beats as f32) > beats * 0.8 && (h.beats as f32) <= beats + 1.0, "{bpm}: {} beats of {beats}", h.beats);
        }
    }

    #[test]
    fn silence_is_not_music() {
        let mut ear = Ear::new();
        for _ in 0..300 { ear.feed(&[0.0; HOP]); }
        assert!(!ear.heard.playing && ear.heard.beats == 0);
        drums(&mut ear, 120.0, 4.0);
        assert!(ear.heard.playing);
        for _ in 0..600 { ear.feed(&[0.0; HOP]); }
        assert!(!ear.heard.playing && ear.heard.bpm == 0.0 && ear.quiet_for() > 4000);
    }
}
