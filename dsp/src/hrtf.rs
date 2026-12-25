//! Head model: measured KEMAR responses, head-size scaling, room and timbre correction.
use crate::{db, FS};
use rustfft::{num_complex::Complex32, FftPlanner};
pub struct Hrtf { fs: f32, taps: usize, dirs: Vec<[f32; 3]>, data: Vec<f32> }
static RAW: &[u8] = include_bytes!("../../assets/hrtf.bin");
/// Azimuth is counter-clockwise: +90 is the left ear.
pub fn unit(az: f32, el: f32) -> [f32; 3] { let (a, e) = (az.to_radians(), el.to_radians()); [e.cos() * a.cos(), e.cos() * a.sin(), e.sin()] }
impl Hrtf {
    pub fn load() -> Self {
        let u = |o: usize| u32::from_le_bytes(RAW[o..o + 4].try_into().unwrap()); let f = |o: usize| f32::from_le_bytes(RAW[o..o + 4].try_into().unwrap());
        let (n, taps, sc) = (u(8) as usize, u(12) as usize, f(16)); let d = 20 + n * 8;
        Hrtf { fs: u(4) as f32, taps, dirs: (0..n).map(|i| unit(f(20 + i * 8), f(24 + i * 8))).collect(),
            data: RAW[d..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32767.0 * sc).collect() }
    }
    /// Response at 48 kHz for a head `scale` times average size. `sharp` 0..1 fades the fine ear detail.
    pub fn get(&self, az: f32, el: f32, scale: f32) -> [Vec<f32>; 2] {
        let v = unit(az, el.max(-40.0));
        let i = (0..self.dirs.len()).max_by(|&a, &b| { let d = |k: usize| { let q = self.dirs[k]; q[0] * v[0] + q[1] * v[1] + q[2] * v[2] }; d(a).total_cmp(&d(b)) }).unwrap();
        let step = self.fs / FS / scale; let n = 256; let cut = (1.0 / step).min(1.0) * 0.96;
        let e = |ear: usize| { let s = &self.data[(i * 2 + ear) * self.taps..][..self.taps];
            (0..n).map(|k| { let t = k as f32 * step; let c = t.floor() as i32; let mut y = 0.0;
                for j in c - 15..=c + 16 { if j < 0 || j as usize >= s.len() { continue } let x = t - j as f32;
                    let w = 0.5 + 0.5 * (std::f32::consts::PI * x / 16.5).cos(); let p = std::f32::consts::PI * x * cut;
                    y += s[j as usize] * w * cut * if p.abs() < 1e-5 { 1.0 } else { p.sin() / p } }
                let fade = if k > n - 48 { 0.5 + 0.5 * (std::f32::consts::PI * (k - (n - 48)) as f32 / 48.0).cos() } else { 1.0 };
                y * step * fade }).collect::<Vec<f32>>() };
        [e(0), e(1)]
    }
}
pub struct Room { pub amount: f32, pub size: f32 }
const DIST: f32 = 1.9;
/// Full response for one virtual speaker: direct sound, wall reflections and a short tail.
pub fn speaker_ir(h: &Hrtf, az: f32, el: f32, scale: f32, room: &Room, seed: u32) -> [Vec<f32>; 2] {
    let mut d = h.get(az, el, scale); if room.amount < 0.01 { return d }
    let rt = 0.16 + 0.34 * room.size; let len = ((rt * 0.9 * FS) as usize).min(20000) + 256;
    for e in 0..2 { d[e].resize(len, 0.0) }
    let k = 0.75 + 0.9 * room.size; let dim = [4.6 * k, 3.7 * k, 2.5 + 0.8 * room.size];
    let me = [dim[0] * 0.46, dim[1] * 0.5, 1.2]; let u = unit(az, el); let src = [me[0] + u[0] * DIST, me[1] + u[1] * DIST, (me[2] + u[2] * DIST).clamp(0.2, dim[2] - 0.1)];
    let src = [src[0].clamp(0.1, dim[0] - 0.1), src[1].clamp(0.1, dim[1] - 0.1), src[2]];
    let amt = room.amount;
    for x in -1i32..=1 { for y in -1i32..=1 { for z in -1i32..=1 {
        let ord = x.abs() + y.abs() + z.abs(); if ord == 0 || ord > 2 { continue }
        let im = |a: usize, m: i32| if m == 0 { src[a] } else if m < 0 { -src[a] } else { 2.0 * dim[a] - src[a] };
        let p = [im(0, x) - me[0], im(1, y) - me[1], im(2, z) - me[2]]; let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        let refl = 0.62f32.powi(ord); let g = amt * refl * DIST / r; let dl = ((r - DIST).max(0.35) / 343.0 * FS) as usize;
        let q = h.get(p[1].atan2(p[0]).to_degrees(), (p[2] / r).asin().to_degrees(), scale);
        let a = 0.35 + 0.15 * ord as f32;
        for e in 0..2 { let mut lp = 0.0; for (i, v) in q[e].iter().enumerate() { lp += (1.0 - a) * (v - lp); if dl + i < len { d[e][dl + i] += lp * g } } }
    } } }
    let st = (0.014 * FS * k) as usize; let mut s = seed.wrapping_mul(2654435761) | 1; let mut lp = [0f32; 2]; let mut hp = [0f32; 2];
    let g = amt * 0.055;
    for i in st..len { let t = (i - st) as f32 / FS; let env = 10f32.powf(-3.0 * t / rt) * ((i - st) as f32 / 500.0).min(1.0) * if i + 256 > len { (len - i) as f32 / 256.0 } else { 1.0 };
        for e in 0..2 { s ^= s << 13; s ^= s >> 17; s ^= s << 5; let w = s as f32 / 2147483648.0 - 1.0;
            let a = (0.35 + 0.4 * (t / rt).min(1.0)).min(0.8); lp[e] += (1.0 - a) * (w - lp[e]); hp[e] += 0.03 * (lp[e] - hp[e]); d[e][i] += g * env * (lp[e] - hp[e]) } }
    d
}
const N: usize = 2048;
/// Minimum-phase filter that undoes the average coloration of the front stage, so music keeps its tone.
pub fn timbre_fix(front: &[&[Vec<f32>; 2]], amount: f32) -> Vec<f32> {
    let mut pl = FftPlanner::<f32>::new(); let (f, inv) = (pl.plan_fft_forward(N), pl.plan_fft_inverse(N));
    let mut p = vec![0f32; N / 2 + 1];
    for s in front { for e in 0..2 { let mut b: Vec<Complex32> = (0..N).map(|i| Complex32::new(s[e].get(i).copied().unwrap_or(0.0), 0.0)).collect(); f.process(&mut b); for k in 0..=N / 2 { p[k] += b[k].norm_sqr() } } }
    let sm: Vec<f32> = (0..=N / 2).map(|k| { let w = (k as f32 * 0.12).max(1.0) as usize; let (a, b) = (k.saturating_sub(w), (k + w).min(N / 2)); p[a..=b].iter().sum::<f32>() / (b - a + 1) as f32 }).collect();
    // 1 kHz region is the reference
    let bin = |f: f32| (f / FS * N as f32) as usize; let r = sm[bin(300.0)..bin(3000.0)].iter().sum::<f32>() / (bin(3000.0) - bin(300.0)) as f32;
    let base = -0.5 * (r / front.len() as f32).max(1e-9).ln();
    let g: Vec<f32> = (0..=N / 2).map(|k| { let f = k as f32 * FS / N as f32; let a = if f > 15000.0 { 0.0 } else { amount }; (-0.5 * a * (sm[k] / r).max(1e-6).ln()).clamp(-1.4, 1.0) + base }).collect();
    let mut c: Vec<Complex32> = (0..N).map(|k| Complex32::new(g[k.min(N - k)], 0.0)).collect(); inv.process(&mut c);
    for (i, x) in c.iter_mut().enumerate() { let w = if i == 0 || i == N / 2 { 1.0 } else if i < N / 2 { 2.0 } else { 0.0 }; *x = Complex32::new(x.re * w / N as f32, 0.0) }
    f.process(&mut c); for x in c.iter_mut() { let m = x.re.exp(); *x = Complex32::new(m * x.im.cos(), m * x.im.sin()) }
    inv.process(&mut c); (0..256).map(|i| c[i].re / N as f32 * if i > 192 { (256 - i) as f32 / 64.0 } else { 1.0 }).collect()
}
/// Linear convolution by FFT, trimmed to the length of `a`.
pub fn conv(a: &[f32], b: &[f32]) -> Vec<f32> {
    let n = (a.len() + b.len()).next_power_of_two(); let mut pl = FftPlanner::<f32>::new(); let f = pl.plan_fft_forward(n); let i = pl.plan_fft_inverse(n);
    let go = |v: &[f32]| { let mut x: Vec<Complex32> = (0..n).map(|k| Complex32::new(v.get(k).copied().unwrap_or(0.0), 0.0)).collect(); f.process(&mut x); x };
    let (mut x, y) = (go(a), go(b)); for (p, q) in x.iter_mut().zip(&y) { *p *= q } i.process(&mut x); (0..a.len()).map(|k| x[k].re / n as f32).collect()
}
pub fn scale(v: &mut [f32], g_db: f32) { let g = db(g_db); for x in v { *x *= g } }
