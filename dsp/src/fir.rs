//! Zero-latency direct FIR for the first part of a response, FFT partitions for the rest.
use realfft::{num_complex::Complex32, ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;
pub const HEAD: usize = 256;
const B: usize = HEAD;
#[inline] fn dot_plain(a: &[f32], b: &[f32]) -> f32 {
    let mut s = [0f32; 16];
    for (x, y) in a.chunks_exact(16).zip(b.chunks_exact(16)) { for i in 0..16 { s[i] += x[i] * y[i] } }
    s.iter().sum()
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_avx(a: &[f32], b: &[f32]) -> f32 {
    use std::arch::x86_64::*;
    let n = a.len().min(b.len()) / 16;
    let (mut s0, mut s1) = (_mm256_setzero_ps(), _mm256_setzero_ps());
    for i in 0..n {
        let (p, q) = (a.as_ptr().add(i * 16), b.as_ptr().add(i * 16));
        s0 = _mm256_fmadd_ps(_mm256_loadu_ps(p), _mm256_loadu_ps(q), s0);
        s1 = _mm256_fmadd_ps(_mm256_loadu_ps(p.add(8)), _mm256_loadu_ps(q.add(8)), s1);
    }
    let mut o = [0f32; 8]; _mm256_storeu_ps(o.as_mut_ptr(), _mm256_add_ps(s0, s1)); o.iter().sum()
}
pub fn has_avx() -> bool { #[cfg(target_arch = "x86_64")] { is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") } #[cfg(not(target_arch = "x86_64"))] { false } }
#[inline] fn dot(avx: bool, a: &[f32], b: &[f32]) -> f32 {
    #[cfg(target_arch = "x86_64")] if avx { return unsafe { dot_avx(a, b) } }
    let _ = avx; dot_plain(a, b)
}
/// Impulse responses for `n` inputs to two ears. All the same length.
pub struct IrSet { pub n: usize, head: Vec<f32>, parts: usize, spec: Vec<Complex32> }
impl IrSet {
    pub fn new(ir: &[[Vec<f32>; 2]]) -> Self {
        let n = ir.len(); let len = ir.iter().flat_map(|p| p.iter().map(|v| v.len())).max().unwrap_or(0);
        let mut head = vec![0.0; n * 2 * HEAD];
        for (c, p) in ir.iter().enumerate() { for e in 0..2 { for (i, x) in p[e].iter().take(HEAD).enumerate() { head[(c * 2 + e) * HEAD + HEAD - 1 - i] = *x } } }
        let parts = len.saturating_sub(HEAD).div_ceil(B); let bins = B + 1;
        let mut spec = vec![Complex32::default(); n * 2 * parts * bins];
        let f = RealFftPlanner::<f32>::new().plan_fft_forward(2 * B);
        for (c, p) in ir.iter().enumerate() { for e in 0..2 { for k in 0..parts {
            let mut t = vec![0.0; 2 * B];
            for i in 0..B { if let Some(x) = p[e].get(HEAD + k * B + i) { t[i] = *x / (2 * B) as f32 } }
            let o = ((c * 2 + e) * parts + k) * bins; f.process(&mut t, &mut spec[o..o + bins]).unwrap();
        } } }
        IrSet { n, head, parts, spec }
    }
}
pub struct Convolver {
    ir: Arc<IrSet>, avx: bool, hist: Vec<f32>, pos: usize,
    acc: Vec<f32>, fill: usize, fdl: Vec<Complex32>, fpos: usize, out: [Vec<f32>; 2],
    fwd: Arc<dyn RealToComplex<f32>>, inv: Arc<dyn ComplexToReal<f32>>, scr: Vec<Complex32>, sum: Vec<Complex32>, time: Vec<f32>, active: Vec<u32>,
}
impl Convolver {
    pub fn new(ir: Arc<IrSet>) -> Self {
        let mut p = RealFftPlanner::<f32>::new(); let (fwd, inv) = (p.plan_fft_forward(2 * B), p.plan_fft_inverse(2 * B));
        let n = ir.n; let bins = B + 1; let sl = fwd.get_scratch_len().max(inv.get_scratch_len());
        Convolver { avx: has_avx(), hist: vec![0.0; n * HEAD * 2], pos: 0, acc: vec![0.0; n * 2 * B], fill: 0, fdl: vec![Complex32::default(); n * ir.parts * bins], fpos: 0,
            out: [vec![0.0; B], vec![0.0; B]], fwd, inv, scr: vec![Complex32::default(); sl], sum: vec![Complex32::default(); bins], time: vec![0.0; 2 * B], active: vec![0; n], ir }
    }
    /// One frame of `n` inputs to two outputs. No added delay.
    #[inline] pub fn run(&mut self, x: &[f32]) -> [f32; 2] {
        let n = self.ir.n; let p = self.pos; let mut o = [self.out[0][self.fill], self.out[1][self.fill]];
        for c in 0..n {
            let h = &mut self.hist[c * 2 * HEAD..(c + 1) * 2 * HEAD]; h[p] = x[c]; h[p + HEAD] = x[c];
            if x[c].abs() > 1e-7 { self.active[c] = (HEAD + self.ir.parts * B + 2 * B) as u32 } else if self.active[c] > 0 { self.active[c] -= 1 }
            self.acc[c * 2 * B + B + self.fill] = x[c];
            if self.active[c] == 0 { continue }
            let w = &h[p + 1..p + 1 + HEAD];
            for e in 0..2 { o[e] += dot(self.avx, w, &self.ir.head[(c * 2 + e) * HEAD..(c * 2 + e + 1) * HEAD]) }
        }
        self.pos = (p + 1) % HEAD; self.fill += 1;
        if self.fill == B { self.fill = 0; self.tail() }
        o
    }
    fn tail(&mut self) {
        let (n, parts, bins) = (self.ir.n, self.ir.parts, B + 1); if parts == 0 { return }
        self.fpos = (self.fpos + parts - 1) % parts;
        for c in 0..n {
            let o = (c * parts + self.fpos) * bins;
            if self.active[c] > 0 {
                self.time.copy_from_slice(&self.acc[c * 2 * B..(c + 1) * 2 * B]);
                self.fwd.process_with_scratch(&mut self.time, &mut self.fdl[o..o + bins], &mut self.scr).unwrap();
            } else { self.fdl[o..o + bins].fill(Complex32::default()) }
            self.acc.copy_within(c * 2 * B + B..(c + 1) * 2 * B, c * 2 * B);
        }
        for e in 0..2 {
            self.sum.fill(Complex32::default());
            for c in 0..n { if self.active[c] == 0 { continue } for k in 0..parts {
                let a = (c * parts + (self.fpos + k) % parts) * bins; let b = ((c * 2 + e) * parts + k) * bins;
                for ((s, x), h) in self.sum.iter_mut().zip(&self.fdl[a..a + bins]).zip(&self.ir.spec[b..b + bins]) { s.re += x.re * h.re - x.im * h.im; s.im += x.re * h.im + x.im * h.re }
            } }
            self.sum[0].im = 0.0; self.sum[bins - 1].im = 0.0;
            self.inv.process_with_scratch(&mut self.sum, &mut self.time, &mut self.scr).unwrap();
            self.out[e].copy_from_slice(&self.time[B..]);
        }
    }
}
#[cfg(test)] mod t {
    use super::*;
    #[test] fn matches_direct_convolution() {
        let mut s = 1u32; let mut r = || { s = s.wrapping_mul(1664525).wrapping_add(1013904223); (s >> 8) as f32 / 8388608.0 - 1.0 };
        let ir: Vec<[Vec<f32>; 2]> = (0..3).map(|_| [(0..1500).map(|_| r()).collect(), (0..1500).map(|_| r()).collect()]).collect();
        let x: Vec<[f32; 3]> = (0..5000).map(|_| [r(), r(), r()]).collect();
        let mut c = Convolver::new(Arc::new(IrSet::new(&ir)));
        for (n, f) in x.iter().enumerate() {
            let o = c.run(f);
            if n % 37 == 0 { for e in 0..2 { let mut y = 0.0f64; for ch in 0..3 { for k in 0..1500.min(n + 1) { y += (ir[ch][e][k] * x[n - k][ch]) as f64 } } assert!((y as f32 - o[e]).abs() < 2e-2, "{n} {y} {}", o[e]) } }
        }
    }
}
