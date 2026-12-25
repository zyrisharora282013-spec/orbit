//! Stereo to surround. Splits each frequency into centre, direct and ambient parts by how alike left and right are.
use realfft::{num_complex::Complex32, ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;
pub const N: usize = 1024; const HOP: usize = 256; pub const LATENCY: usize = N;
/// Outputs: L R C, side pair, back pair
pub const OUT: usize = 7;
pub struct Upmix {
    fwd: Arc<dyn RealToComplex<f32>>, inv: Arc<dyn ComplexToReal<f32>>, win: Vec<f32>, scr: Vec<Complex32>,
    inb: [Vec<f32>; 2], pos: usize, out: Vec<[f32; OUT]>, ready: Vec<[f32; OUT]>, sp: [Vec<Complex32>; 2], os: Vec<Vec<Complex32>>, time: Vec<f32>,
    pll: Vec<f32>, prr: Vec<f32>, plr: Vec<Complex32>, mc: Vec<f32>, ma: Vec<f32>, pub centre: f32, pub ambience: f32,
}
impl Upmix {
    pub fn new() -> Self {
        let mut p = RealFftPlanner::<f32>::new(); let (fwd, inv) = (p.plan_fft_forward(N), p.plan_fft_inverse(N)); let b = N / 2 + 1; let z = Complex32::default();
        let sl = fwd.get_scratch_len().max(inv.get_scratch_len());
        Upmix { fwd, inv, win: (0..N).map(|i| (std::f32::consts::PI * (i as f32 + 0.5) / N as f32).sin()).collect(), scr: vec![z; sl], inb: [vec![0.0; N], vec![0.0; N]], pos: 0,
            out: vec![[0.0; OUT]; N], ready: vec![[0.0; OUT]; HOP], sp: [vec![z; b], vec![z; b]], os: vec![vec![z; b]; OUT], time: vec![0.0; N], pll: vec![1e-9; b], prr: vec![1e-9; b], plr: vec![z; b], mc: vec![0.0; b], ma: vec![0.0; b], centre: 0.85, ambience: 0.7 }
    }
    #[inline] pub fn run(&mut self, l: f32, r: f32) -> [f32; OUT] {
        let i = self.pos; let o = self.ready[i]; self.inb[0][N - HOP + i] = l; self.inb[1][N - HOP + i] = r; self.pos += 1;
        if self.pos == HOP { self.pos = 0; self.frame() } o
    }
    fn frame(&mut self) {
        for c in 0..2 { for i in 0..N { self.time[i] = self.inb[c][i] * self.win[i] } self.fwd.process_with_scratch(&mut self.time, &mut self.sp[c], &mut self.scr).unwrap(); self.inb[c].copy_within(HOP.., 0) }
        let b = N / 2 + 1; let hz = crate::FS / N as f32;
        for k in 0..b {
            let (l, r) = (self.sp[0][k], self.sp[1][k]); let a = 0.80;
            self.pll[k] = a * self.pll[k] + (1.0 - a) * l.norm_sqr() + 1e-12; self.prr[k] = a * self.prr[k] + (1.0 - a) * r.norm_sqr() + 1e-12; self.plr[k] = self.plr[k] * a + l * r.conj() * (1.0 - a);
            let (pl, pr, x) = (self.pll[k], self.prr[k], self.plr[k]);
            let coh = (x.norm() / (pl * pr).sqrt()).min(1.0); let sim = (2.0 * x.re / (pl + pr)).clamp(-1.0, 1.0);
            // centre: alike in level and phase. ambient: unlike, or in opposite phase.
            let f = k as f32 * hz; let bass = ((f - 70.0) / 110.0).clamp(0.0, 1.0);
            let c = ((sim - 0.55) / 0.45).clamp(0.0, 1.0).powi(2) * bass;
            // a sound in one speaker only is placed there on purpose, it is not ambience
            let both = (2.0 * pl.min(pr) / (pl + pr) * 2.0).min(1.0);
            let am = both * ((1.0 - coh) * 1.25 - 0.12).clamp(0.0, 1.0).max((-sim * coh).clamp(0.0, 1.0)) * bass;
            self.mc[k] += 0.45 * (c - self.mc[k]); self.ma[k] += 0.45 * (am - self.ma[k]);
        }
        for k in 0..b {
            let (l, r) = (self.sp[0][k], self.sp[1][k]); let (mc, ma) = (self.mc[k] * self.centre, self.ma[k]);
            let mid = (l + r) * 0.5 * mc; let (dl, dr) = (l - mid, r - mid);
            let s = ma.sqrt(); let keep = (1.0 - ma * self.ambience * self.ambience).max(0.0).sqrt(); let g = s * self.ambience;
            self.os[0][k] = dl * keep; self.os[1][k] = dr * keep; self.os[2][k] = mid * 1.6;
            self.os[3][k] = dl * g * 0.78; self.os[4][k] = dr * g * 0.78; self.os[5][k] = dl * g * 0.62; self.os[6][k] = dr * g * 0.62;
        }
        for c in 0..OUT {
            self.os[c][0].im = 0.0; self.os[c][b - 1].im = 0.0;
            self.inv.process_with_scratch(&mut self.os[c], &mut self.time, &mut self.scr).unwrap();
            for i in 0..N { self.out[i][c] += self.time[i] * self.win[i] * (0.5 / N as f32) }
        }
        self.ready.copy_from_slice(&self.out[..HOP]); self.out.copy_within(HOP.., 0); self.out[N - HOP..].fill([0.0; OUT]);
    }
}
/// Chain of all-pass filters: same tone, different fine timing, so surrounds do not collapse to the front.
pub struct Decor { ap: Vec<(Vec<f32>, usize)>, pre: Vec<f32>, p: usize }
impl Decor {
    pub fn new(pre: usize, lens: &[usize]) -> Self { Decor { ap: lens.iter().map(|n| (vec![0.0; *n], 0)).collect(), pre: vec![0.0; pre.max(1)], p: 0 } }
    #[inline] pub fn run(&mut self, x: f32) -> f32 {
        let mut y = self.pre[self.p]; self.pre[self.p] = x; self.p = (self.p + 1) % self.pre.len();
        for (b, i) in &mut self.ap { let d = b[*i]; let v = y - 0.45 * d; b[*i] = v; y = d + 0.45 * v; *i = (*i + 1) % b.len() } y
    }
}
