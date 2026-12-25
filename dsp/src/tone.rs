//! Loudness, adaptive tone, bass, night mode and the true-peak limiter.
use crate::{biquad::*, db, params::*, to_db, FS};
/// ITU-R BS.1770 style loudness follower. `tau` in seconds.
#[derive(Clone)] pub struct Loudness { f: [[Biquad; 2]; 2], pub e: f32, k: f32, gate: f32 }
impl Loudness {
    pub fn new(tau: f32) -> Self {
        let c = [Biquad::new(Coef { b0: 1.53512485958697, b1: -2.69169618940638, b2: 1.19839281085285, a1: -1.69065929318241, a2: 0.73248077421585 }), Biquad::new(Coef { b0: 1.0, b1: -2.0, b2: 1.0, a1: -1.99004745483398, a2: 0.99007225036621 })];
        Loudness { f: [c, c], e: 0.0, k: 1.0 / (tau * FS), gate: 1e-6 }
    }
    /// Silence does not pull the reading down.
    #[inline] pub fn run(&mut self, l: f32, r: f32) { let mut p = 0.0; for (f, x) in self.f.iter_mut().zip([l, r]) { let y = f[0].run(x); let y = f[1].run(y); p += y * y } self.gate += 2.5e-4 * (p - self.gate); if self.gate > 1e-6 { self.e += self.k * (p - self.e) } }
    pub fn lufs(&self) -> f32 { -0.691 + 10.0 * self.e.max(1e-9).log10() }
    pub fn silent(&self) -> bool { self.gate <= 1e-6 }
}
/// Volume leveler: brings quiet scenes up and loud ones down, slowly.
pub struct Leveler { slow: Loudness, fast: Loudness, g: f32, n: u32 }
impl Leveler {
    pub fn new() -> Self { Leveler { slow: Loudness::new(3.0), fast: Loudness::new(0.4), g: 0.0, n: 0 } }
    #[inline] pub fn run(&mut self, l: f32, r: f32, amount: f32) -> f32 {
        self.slow.run(l, r); self.fast.run(l, r); self.n += 1;
        if self.n >= 480 { self.n = 0; let loud = self.slow.lufs().max(self.fast.lufs() - 2.0);
            let t = if self.slow.silent() { self.g } else if self.slow.e == 0.0 { 0.0 } else { ((-20.0 - loud) * amount).clamp(-10.0 * amount, 10.0 * amount) };
            let d = t - self.g; self.g += d.clamp(-0.12, 0.025) } // 12 dB/s down, 2.5 dB/s up
        db(self.g)
    }
}
/// Slowly steers the overall balance toward a target curve, at most 6 dB.
pub struct SmartTone { bp: [Biquad; 10], e: [f32; 10], pub g: [f32; 10], n: u32, bank: StereoBank }
const BAL: [f32; 10] = [-6.0, 0.0, -1.0, -4.0, -6.0, -8.0, -11.0, -14.0, -18.0, -26.0];
impl SmartTone {
    pub fn new() -> Self { let mut s = SmartTone { bp: std::array::from_fn(|i| Biquad::new(Coef::bandpass(EQ_FREQS[i], 1.41))), e: [0.0; 10], g: [0.0; 10], n: 0, bank: StereoBank::default() }; s.apply(); s }
    fn apply(&mut self) { let c: Vec<Coef> = (0..10).map(|i| Coef::peak(EQ_FREQS[i], self.g[i], 1.1)).collect(); self.bank.set(&c, &c) }
    #[inline] pub fn run(&mut self, l: &mut f32, r: &mut f32, t: Tone, amount: f32) {
        let m = (*l + *r) * 0.5; let k = 1.0 / (2.5 * FS); let loud = m.abs() > 1e-4;
        if loud { for i in 0..10 { let y = self.bp[i].run(m); self.e[i] += k * (y * y - self.e[i]) } }
        self.n += 1;
        if self.n >= 1200 { self.n = 0;
            let mut d = [0f32; 10];
            if t != Tone::Off && self.e[4] > 1e-10 {
                for i in 0..10 { let tilt = match t { Tone::Warm => [2.0, 3.0, 3.0, 2.0, 0.5, 0.0, -1.0, -2.0, -3.0, -3.0][i], Tone::Detailed => [-1.0, -1.0, -1.0, -1.5, -0.5, 0.0, 1.5, 2.5, 3.0, 3.0][i], _ => 0.0 };
                    d[i] = BAL[i] + tilt - 10.0 * self.e[i].max(1e-12).log10() }
                let mean = d[2..8].iter().sum::<f32>() / 6.0;
                // a band that is nearly empty in the recording is left alone rather than boosted into noise
                for i in 0..10 { let x = d[i] - mean; d[i] = if x > 18.0 { 0.0 } else { x.clamp(-10.0, 10.0) * 0.6 * amount } }
            }
            for i in 0..10 { self.g[i] += (d[i] - self.g[i]).clamp(-0.08, 0.08) } self.apply() }
        self.bank.run(l, r);
    }
}
/// Bass shelf that backs off before it can distort, plus harmonics that let small drivers suggest low notes.
pub struct Bass { lp: [[Biquad; 2]; 2], hl: [Biquad; 2], hh: [Biquad; 2], cut: [[Biquad; 2]; 2], env: f32, fc: f32 }
impl Bass {
    pub fn new(fc: f32) -> Self { let q = 0.7071; let two = |c| [Biquad::new(c); 2];
        Bass { lp: [two(Coef::lowpass(fc, q)); 2], hl: two(Coef::lowpass(fc * 3.2, q)), hh: two(Coef::highpass(fc * 1.15, q)), cut: [two(Coef::highpass(fc * 0.55, q)); 2], env: 0.0, fc } }
    pub fn fc(&self) -> f32 { self.fc }
    #[inline] pub fn run(&mut self, l: &mut f32, r: &mut f32, boost: f32, punch: f32, small: bool) {
        let x = [*l, *r]; let mut lo = [0.0; 2]; for c in 0..2 { lo[c] = self.lp[c][0].run(x[c]) }
        let pk = lo[0].abs().max(lo[1].abs()); self.env = if pk > self.env { self.env + 0.02 * (pk - self.env) } else { self.env * 0.9998 };
        let want = boost - 1.0; let g = if want > 0.0 { want.min((0.75 / self.env.max(1e-3) - 1.0).max(0.0)) } else { want };
        let e = self.env.max(1e-4);
        for c in 0..2 { let n = lo[c] / e; let h = (n.max(0.0) - 0.32 * n.abs() + 0.5 * n * n * n.signum()) * e; let h = self.hh[c].run(h); let h = self.hl[c].run(h);
            let mut y = x[c]; if small { y = self.cut[c][0].run(y); } let v = y + lo[c] * g + h * punch * 0.9; if c == 0 { *l = v } else { *r = v } }
    }
}
/// Night mode: evens out loud peaks and quiet detail.
pub struct Night { e: f32, g: f32 }
impl Night { pub fn new() -> Self { Night { e: 0.0, g: 1.0 } }
    #[inline] pub fn run(&mut self, l: f32, r: f32) -> f32 { let p = l * l + r * r; self.e += if p > self.e { 0.004 } else { 0.0002 } * (p - self.e); let d = 10.0 * self.e.max(1e-9).log10(); let over = (d + 32.0).max(0.0); let t = db(-over * 0.62 + 9.0 * ((d + 70.0) / 20.0).clamp(0.0, 1.0)); self.g += 0.002 * (t - self.g); self.g } }
/// Look-ahead limiter. Reads peaks between samples too.
pub struct Limiter { dl: Vec<[f32; 2]>, req: Vec<f32>, p: usize, hist: [[f32; 12]; 2], g: f32, sum: f64, avg: Vec<f32>, ceil: f32, pub reduction: f32 }
pub const LOOK: usize = 72; const TP: usize = 6;
fn tp() -> &'static [[f32; 12]; 3] { use std::sync::OnceLock; static T: OnceLock<[[f32; 12]; 3]> = OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|p| std::array::from_fn(|i| { let x = i as f32 - 5.0 - (p + 1) as f32 * 0.25; let a = std::f32::consts::PI * x; (a.sin() / a) * (0.5 + 0.5 * (a / 6.5).cos()) }))) }
impl Limiter {
    pub fn new(ceil_db: f32) -> Self { Limiter { dl: vec![[0.0; 2]; LOOK + TP], req: vec![1.0; LOOK], p: 0, hist: [[0.0; 12]; 2], g: 1.0, sum: LOOK as f64, avg: vec![1.0; LOOK], ceil: db(ceil_db), reduction: 0.0 } }
    #[inline] pub fn run(&mut self, l: f32, r: f32) -> [f32; 2] {
        let x = [l, r].map(|v| if v.is_finite() { v } else { 0.0 }); let mut pk = 0f32; let t = tp();
        for c in 0..2 { let h = &mut self.hist[c]; h.copy_within(1.., 0); h[11] = x[c]; pk = pk.max(h[5].abs()); if h[5].abs().max(h[6].abs()) > self.ceil * 0.5 { for f in t { let mut s = 0.0; for i in 0..12 { s += f[i] * h[i] } pk = pk.max(s.abs()) } } }
        let n = self.p; let i = n % LOOK; self.req[i] = if pk > self.ceil { self.ceil / pk } else { 1.0 };
        let m = self.req.iter().fold(1f32, |a, b| a.min(*b)); self.g = if m < self.g { m } else { self.g + 0.00025 * (m - self.g) };
        self.sum += (self.g - self.avg[i]) as f64; self.avg[i] = self.g; let g = (self.sum / LOOK as f64) as f32;
        let k = n % (LOOK + TP); let d = self.dl[k]; self.dl[k] = x; self.p = n.wrapping_add(1); if self.p >= LOOK * (LOOK + TP) { self.p = 0 }
        self.reduction = to_db(g); [d[0] * g, d[1] * g].map(|v| v.clamp(-self.ceil, self.ceil))
    }
}

/// Makes quiet parts louder and leaves peaks alone, so small speakers sound fuller at the same peak level.
pub struct Density { e: f32, g: f32 }
impl Density { pub fn new() -> Self { Density { e: 0.0, g: 1.0 } }
    #[inline] pub fn run(&mut self, l: f32, r: f32, amount: f32) -> f32 { let p = (l * l).max(r * r); self.e += if p > self.e { 0.004 } else { 0.00025 } * (p - self.e); let d = 10.0 * self.e.max(1e-9).log10();
        let up = (12.0 - 0.5 * (d + 30.0).max(0.0)).clamp(0.0, 12.0) * ((d + 66.0) / 16.0).clamp(0.0, 1.0); self.g += 0.002 * (db(up * amount) - self.g); self.g } }
/// Tells speech from music. Speech stops and starts several times a second and has little bass.
pub struct Listener { mid: [Biquad; 2], low: Biquad, em: f32, el: f32, n: u32, hist: [f32; 150], lows: [f32; 150], i: usize, filled: usize, quiet: u32, pub voice: f32 }
impl Listener {
    pub fn new() -> Self { Listener { mid: [Biquad::new(Coef::highpass(300.0, 0.7)), Biquad::new(Coef::lowpass(3400.0, 0.7))], low: Biquad::new(Coef::lowpass(110.0, 0.7)), em: 0.0, el: 0.0, n: 0, hist: [0.0; 150], lows: [0.0; 150], i: 0, filled: 0, quiet: 0, voice: 0.0 } }
    #[inline] pub fn run(&mut self, l: f32, r: f32) {
        let m = (l + r) * 0.5; let y = self.mid[0].run(m); let y = self.mid[1].run(y); let b = self.low.run(m); self.em += y * y; self.el += b * b; self.n += 1;
        if self.n == 960 { self.n = 0; if self.em < 1e-5 { self.quiet += 1 } else { self.quiet = 0 } if self.quiet > 25 { self.em = 0.0; self.el = 0.0; return } // paused: keep the last answer
            self.hist[self.i] = self.em / 960.0; self.lows[self.i] = self.el / 960.0; self.em = 0.0; self.el = 0.0; self.i = (self.i + 1) % 150; self.filled = (self.filled + 1).min(150);
            let h = &self.hist[..self.filled]; let mean = h.iter().sum::<f32>() / h.len() as f32; if mean < 1e-8 || self.filled < 50 { return }
            let gaps = h.iter().filter(|x| **x < mean * 0.25).count() as f32 / h.len() as f32; let bass = self.lows[..self.filled].iter().sum::<f32>() / h.len() as f32 / mean;
            let t = ((gaps - 0.22) / 0.16).clamp(0.0, 1.0) * (1.0 - ((bass - 0.6) / 1.4).clamp(0.0, 1.0)); self.voice += 0.02 * (t - self.voice) }
    }
}
