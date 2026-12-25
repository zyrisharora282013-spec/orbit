use crate::FS;
use std::f64::consts::PI;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coef { pub b0: f64, pub b1: f64, pub b2: f64, pub a1: f64, pub a2: f64 }
impl Default for Coef { fn default() -> Self { Coef { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 } } }
fn norm(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Coef {
    Coef { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
}
impl Coef {
    fn w(f: f32, q: f32) -> (f64, f64) {
        let w = 2.0 * PI * (f.clamp(5.0, FS * 0.49) as f64) / FS as f64;
        (w.cos(), w.sin() / (2.0 * q.max(0.05) as f64))
    }
    pub fn peak(f: f32, g: f32, q: f32) -> Self {
        let (c, al) = Self::w(f, q); let a = 10f64.powf(g as f64 / 40.0);
        norm(1.0 + al * a, -2.0 * c, 1.0 - al * a, 1.0 + al / a, -2.0 * c, 1.0 - al / a)
    }
    pub fn low_shelf(f: f32, g: f32, q: f32) -> Self {
        let (c, al) = Self::w(f, q); let a = 10f64.powf(g as f64 / 40.0); let s = 2.0 * a.sqrt() * al;
        norm(a * ((a + 1.0) - (a - 1.0) * c + s), 2.0 * a * ((a - 1.0) - (a + 1.0) * c), a * ((a + 1.0) - (a - 1.0) * c - s),
            (a + 1.0) + (a - 1.0) * c + s, -2.0 * ((a - 1.0) + (a + 1.0) * c), (a + 1.0) + (a - 1.0) * c - s)
    }
    pub fn high_shelf(f: f32, g: f32, q: f32) -> Self {
        let (c, al) = Self::w(f, q); let a = 10f64.powf(g as f64 / 40.0); let s = 2.0 * a.sqrt() * al;
        norm(a * ((a + 1.0) + (a - 1.0) * c + s), -2.0 * a * ((a - 1.0) + (a + 1.0) * c), a * ((a + 1.0) + (a - 1.0) * c - s),
            (a + 1.0) - (a - 1.0) * c + s, 2.0 * ((a - 1.0) - (a + 1.0) * c), (a + 1.0) - (a - 1.0) * c - s)
    }
    pub fn lowpass(f: f32, q: f32) -> Self { let (c, al) = Self::w(f, q); norm((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al) }
    pub fn highpass(f: f32, q: f32) -> Self { let (c, al) = Self::w(f, q); norm((1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al) }
    pub fn bandpass(f: f32, q: f32) -> Self { let (c, al) = Self::w(f, q); norm(al, 0.0, -al, 1.0 + al, -2.0 * c, 1.0 - al) }
    pub fn mag(&self, f: f32) -> f32 {
        let w = 2.0 * PI * f as f64 / FS as f64; let (c, s, c2, s2) = (w.cos(), w.sin(), (2.0 * w).cos(), (2.0 * w).sin());
        let n = (self.b0 + self.b1 * c + self.b2 * c2).powi(2) + (self.b1 * s + self.b2 * s2).powi(2);
        let d = (1.0 + self.a1 * c + self.a2 * c2).powi(2) + (self.a1 * s + self.a2 * s2).powi(2);
        (n / d).sqrt() as f32
    }
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Biquad { pub c: Coef, z1: f64, z2: f64 }
impl Biquad {
    pub fn new(c: Coef) -> Self { Biquad { c, z1: 0.0, z2: 0.0 } }
    #[inline] pub fn run(&mut self, x: f32) -> f32 {
        let x = x as f64; let y = self.c.b0 * x + self.z1;
        self.z1 = self.c.b1 * x - self.c.a1 * y + self.z2 + 1e-20; self.z2 = self.c.b2 * x - self.c.a2 * y; y as f32
    }
}
/// A set of stereo filters whose gains can move without clicks.
#[derive(Clone, Default)]
pub struct StereoBank { pub l: Vec<Biquad>, pub r: Vec<Biquad> }
impl StereoBank {
    pub fn set(&mut self, l: &[Coef], r: &[Coef]) {
        self.l.resize(l.len(), Biquad::default()); self.r.resize(r.len(), Biquad::default());
        for (b, c) in self.l.iter_mut().zip(l) { b.c = *c } for (b, c) in self.r.iter_mut().zip(r) { b.c = *c }
    }
    #[inline] pub fn run(&mut self, l: &mut f32, r: &mut f32) { for b in &mut self.l { *l = b.run(*l) } for b in &mut self.r { *r = b.run(*r) } }
}
