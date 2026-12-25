//! Real speakers: cancels the sound that leaks from each speaker to the far ear, so the stage opens wider.
use crate::{biquad::*, FS};
pub struct Crosstalk { d: [Vec<f32>; 2], n: usize, p: usize, frac: f32, hp: [Biquad; 2], lp: [Biquad; 2], pub g: f32 }
impl Crosstalk {
    pub fn new(angle: f32, g: f32) -> Self {
        let a = angle.clamp(5.0, 45.0).to_radians(); let itd = 0.0875 / 343.0 * (a + a.sin()) * FS; let n = itd as usize; let q = 0.6;
        Crosstalk { d: [vec![0.0; 64], vec![0.0; 64]], n, p: 0, frac: itd - n as f32, hp: [Biquad::new(Coef::highpass(250.0, q)); 2], lp: [Biquad::new(Coef::lowpass(5000.0, q)); 2], g }
    }
    #[inline] pub fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        let mut o = [0.0; 2];
        for e in 0..2 { let f = 1 - e; let a = self.d[f][(self.p + 64 - self.n) % 64]; let b = self.d[f][(self.p + 63 - self.n) % 64]; let y = a + self.frac * (b - a); let y = self.hp[e].run(y); o[e] = x[e] - self.g * self.lp[e].run(y) }
        self.p = (self.p + 1) % 64; self.d[0][self.p] = o[0]; self.d[1][self.p] = o[1]; o
    }
}
