//! Glue between two sound cards: clock-drift correction, plus the built-in demo and test tones.
use crate::FS;
const T: usize = 16; const PH: usize = 256;
/// Queue that resamples by a few parts per thousand so two unsynchronised devices never run dry or pile up.
pub struct Bridge { ch: usize, q: Vec<f32>, rd: usize, frac: f64, tab: Vec<[f32; T]>, pub target: usize, avg: f64, running: bool, pub drops: u32, pub ratio: f64 }
impl Bridge {
    pub fn new(ch: usize, target: usize) -> Self {
        let tab = (0..=PH).map(|p| std::array::from_fn(|i| { let x = i as f32 - (T as f32 / 2.0 - 1.0) - p as f32 / PH as f32; let a = std::f32::consts::PI * x; let s = if a.abs() < 1e-5 { 1.0 } else { a.sin() / a }; s * (0.5 + 0.5 * (a / (T as f32 / 2.0 + 0.5)).cos()) })).collect();
        Bridge { ch, q: Vec::with_capacity(ch * 96000), rd: 0, frac: 0.0, tab, target, avg: target as f64, running: false, drops: 0, ratio: 1.0 }
    }
    pub fn fill(&self) -> usize { self.q.len() / self.ch - self.rd }
    pub fn push(&mut self, x: &[f32]) {
        self.q.extend_from_slice(x); if self.fill() > self.target * 4 + 4800 { self.rd = self.q.len() / self.ch - self.target - T; self.drops += 1; self.avg = self.target as f64 }
        if self.rd > 24000 { let k = self.rd * self.ch; self.q.copy_within(k.., 0); let n = self.q.len() - k; self.q.truncate(n); self.rd = 0 }
    }
    /// Append `n` frames. Silence while the queue refills after a gap.
    pub fn pull(&mut self, n: usize, out: &mut Vec<f32>) {
        let c = self.ch; if !self.running { if self.fill() < self.target + n + T { out.resize(out.len() + n * c, 0.0); return } self.rd += self.fill() - (self.target + n + T); self.running = true; self.avg = self.target as f64 }
        for k in 0..n {
            if self.fill() <= T + 1 { self.running = false; self.drops += 1; out.resize(out.len() + (n - k) * c, 0.0); self.rd = self.q.len() / c; return }
            let p = self.frac * PH as f64; let i = p as usize; let w = (p - i as f64) as f32; let (a, b) = (&self.tab[i], &self.tab[i + 1]);
            for ch in 0..c { let mut y = 0.0; for t in 0..T { y += self.q[(self.rd + t) * c + ch] * (a[t] + w * (b[t] - a[t])) } out.push(y) }
            self.frac += self.ratio; while self.frac >= 1.0 { self.frac -= 1.0; self.rd += 1 }
        }
        let f = self.fill() as f64 - T as f64; self.avg += (n as f64 / FS as f64 * 0.7).min(1.0) * (f - self.avg);
        self.ratio = 1.0 + ((self.avg - self.target as f64) / self.target.max(240) as f64 * 0.003).clamp(-0.004, 0.004);
    }
}
#[derive(Clone, Copy, PartialEq, Debug)] pub enum Demo { Orbit, Speakers }
/// Original demo sounds, made on the fly as 7.1 surround.
pub struct DemoGen { kind: Demo, n: u64, voice: Vec<(f32, f32, f32, f32)>, rng: u32, lp: f32, lp2: f32 }
const RING: [(f32, usize); 7] = [(0.0, 2), (36.0, 0), (100.0, 6), (145.0, 4), (215.0, 5), (260.0, 7), (324.0, 1)];
/// Pan between the two nearest ring speakers, equal power. Angle grows to the left.
pub fn pan(az: f32, x: f32, f: &mut [f32; 8]) {
    let a = az.rem_euclid(360.0); for i in 0..7 { let (p, c) = RING[i]; let (mut q, d) = RING[(i + 1) % 7]; if i == 6 { q = 360.0 } if a >= p && a < q { let t = (a - p) / (q - p) * std::f32::consts::FRAC_PI_2; f[c] += x * t.cos(); f[d] += x * t.sin(); return } }
}
impl DemoGen {
    pub fn new(kind: Demo) -> Self { DemoGen { kind, n: 0, voice: vec![], rng: 9, lp: 0.0, lp2: 0.0 } }
    /// Where the sound is now, degrees to the left of straight ahead.
    pub fn angle(kind: Demo, n: u64) -> f32 { let t = n as f32 / FS; match kind { Demo::Orbit => (t / 9.0 * 360.0) % 360.0, Demo::Speakers => RING[(t / 1.2) as usize % 7].0 } }
    pub fn frame(&mut self) -> [f32; 8] {
        let mut f = [0f32; 8]; let t = self.n as f32 / FS; let az = Self::angle(self.kind, self.n);
        self.rng ^= self.rng << 13; self.rng ^= self.rng >> 17; self.rng ^= self.rng << 5; let w = self.rng as f32 / 2147483648.0 - 1.0;
        match self.kind {
            Demo::Orbit => {
                let step = (0.25 * FS) as u64; if self.n % step == 0 { let k = (self.n / step) as usize; let s = [0, 7, 12, 16, 19, 16, 12, 7][k % 8] + [0, 0, -4, -4, -7, -7, -5, -5][(k / 8) % 8]; self.voice.push((220.0 * 2f32.powf(s as f32 / 12.0), 0.0, 1.0, az)); if self.voice.len() > 10 { self.voice.remove(0); } }
                for v in &mut self.voice { v.1 = (v.1 + v.0 / FS).fract(); v.2 *= 0.99991; let p = v.1 * std::f32::consts::TAU; let e = v.2 * v.2; let x = (p.sin() + 0.5 * e * (2.0 * p).sin() + 0.35 * e * (3.0 * p).sin() + 0.2 * e * (5.0 * p).sin()) * v.2 * 0.09; pan(v.3, x, &mut f) }
                // a soft breath of noise circles with the notes, the ear places noise best
                self.lp += 0.45 * (w - self.lp); self.lp2 += 0.03 * (self.lp - self.lp2); pan(az, (self.lp - self.lp2) * 0.10 * (0.6 + 0.4 * (t * 5.0).sin()), &mut f);
                let b = (t * 55.0 * std::f32::consts::TAU).sin() * 0.05; f[0] += b; f[1] += b;
            }
            Demo::Speakers => { let u = (t / 1.2).fract(); self.lp += 0.5 * (w - self.lp); self.lp2 += 0.02 * (self.lp - self.lp2); let e = if u < 0.75 { ((u * 8.0).fract() * -6.0).exp() } else { 0.0 }; f[RING[(t / 1.2) as usize % 7].1] = (self.lp - self.lp2) * e * 0.5 }
        }
        let g = (self.n as f32 / 4800.0).min(1.0); self.n += 1; f.map(|x| x * g)
    }
    pub fn position(&self) -> f32 { Self::angle(self.kind, self.n) }
}
#[cfg(test)] mod t { use super::*;
    #[test] fn drift_is_absorbed() { for ppm in [-300.0, 300.0f64] { let mut b = Bridge::new(2, 480); let (mut i, mut due) = (0u64, 0.0); let mut o = vec![];
        for _ in 0..6000 { due += 480.0 * (1.0 + ppm * 1e-6); let mut v = vec![]; while due >= 1.0 { due -= 1.0; let s = 0.5 * (i as f64 * 0.05).sin() as f32; v.extend([s, s]); i += 1 } b.push(&v); o.clear(); b.pull(480, &mut o); }
        println!("{ppm} ppm: fill {} drops {} ratio {:.6}", b.fill(), b.drops, b.ratio); assert_eq!(b.drops, 0); assert!((b.ratio - 1.0 - ppm * 1e-6).abs() < 1e-4);
        assert!(o.chunks(2).map(|x| x[0]).collect::<Vec<_>>().windows(3).all(|w| (w[2] - 2.0 * w[1] + w[0]).abs() < 0.002)) } }
}
