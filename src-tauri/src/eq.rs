//! 10-band peaking equalizer applied live on the decoded stream.
use rodio::source::SeekError;
use rodio::{ChannelCount, Source};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const BANDS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

#[derive(Default)]
pub struct EqParams {
    pub gains: [AtomicI32; 10], // centi-dB
    pub preamp: AtomicI32,      // centi-dB
    pub enabled: AtomicBool,
    pub version: AtomicU32,
}

impl EqParams {
    pub fn set(&self, gains: &[f32], preamp: f32, enabled: bool) {
        for (i, g) in gains.iter().take(10).enumerate() { self.gains[i].store((g * 100.0) as i32, Ordering::Relaxed); }
        self.preamp.store((preamp * 100.0) as i32, Ordering::Relaxed);
        self.enabled.store(enabled, Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }
}

#[derive(Clone, Copy, Default)]
struct Bq { b0: f32, b1: f32, b2: f32, a1: f32, a2: f32, on: bool }
#[derive(Clone, Copy, Default)]
struct St { x1: f32, x2: f32, y1: f32, y2: f32 }

pub struct Eq<S: Source> {
    src: S,
    p: Arc<EqParams>,
    coef: [Bq; 10],
    st: Vec<[St; 10]>,
    pre: f32,
    on: bool,
    ver: u32,
    ch: usize,
    idx: usize,
    rate: f32,
}

impl<S: Source> Eq<S> {
    pub fn new(src: S, p: Arc<EqParams>) -> Self {
        let ch = src.channels().get() as usize;
        let rate = src.sample_rate().get() as f32;
        let mut e = Eq { src, p, coef: [Bq::default(); 10], st: vec![[St::default(); 10]; ch], pre: 1.0, on: false, ver: u32::MAX, ch, idx: 0, rate };
        e.refresh();
        e
    }
    fn refresh(&mut self) {
        self.ver = self.p.version.load(Ordering::Acquire);
        self.on = self.p.enabled.load(Ordering::Relaxed);
        self.pre = 10f32.powf(self.p.preamp.load(Ordering::Relaxed) as f32 / 100.0 / 20.0);
        for (i, f0) in BANDS.iter().enumerate() {
            let g = self.p.gains[i].load(Ordering::Relaxed) as f32 / 100.0;
            if g.abs() < 0.05 || *f0 >= self.rate / 2.2 { self.coef[i] = Bq::default(); continue; }
            let a = 10f32.powf(g / 40.0);
            let w0 = 2.0 * PI * f0 / self.rate;
            let alpha = w0.sin() / (2.0 * 1.2);
            let cw = w0.cos();
            let a0 = 1.0 + alpha / a;
            self.coef[i] = Bq {
                b0: (1.0 + alpha * a) / a0, b1: (-2.0 * cw) / a0, b2: (1.0 - alpha * a) / a0,
                a1: (-2.0 * cw) / a0, a2: (1.0 - alpha / a) / a0, on: true,
            };
        }
    }
}

impl<S: Source> Iterator for Eq<S> {
    type Item = f32;
    #[inline]
    fn next(&mut self) -> Option<f32> {
        let mut x = self.src.next()?;
        if self.idx & 1023 == 0 && self.ver != self.p.version.load(Ordering::Acquire) { self.refresh(); }
        let c = self.idx % self.ch;
        self.idx = self.idx.wrapping_add(1);
        if !self.on { return Some(x); }
        x *= self.pre;
        let states = &mut self.st[c];
        for b in 0..10 {
            let k = self.coef[b];
            if !k.on { continue; }
            let s = &mut states[b];
            let y = k.b0 * x + k.b1 * s.x1 + k.b2 * s.x2 - k.a1 * s.y1 - k.a2 * s.y2;
            s.x2 = s.x1; s.x1 = x; s.y2 = s.y1; s.y1 = y;
            x = y;
        }
        Some(x.clamp(-1.0, 1.0))
    }
}

impl<S: Source> Source for Eq<S> {
    fn current_span_len(&self) -> Option<usize> { self.src.current_span_len() }
    fn channels(&self) -> ChannelCount { self.src.channels() }
    fn sample_rate(&self) -> rodio::SampleRate { self.src.sample_rate() }
    fn total_duration(&self) -> Option<Duration> { self.src.total_duration() }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        for s in self.st.iter_mut() { *s = [St::default(); 10]; }
        self.src.try_seek(pos)
    }
}
