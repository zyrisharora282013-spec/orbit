use crate::{biquad::*, db, fir::*, headphones::Entry, hrtf::*, params::*, speaker::*, tone::*, upmix::*, FS};
use std::sync::Arc;
/// Internal bed: L R C LFE Lb Rb Ls Rs, then four height speakers (front pair, back pair).
pub const BED: usize = 12;
pub const NAMES: [&str; BED] = ["L", "R", "C", "LFE", "Lb", "Rb", "Ls", "Rs", "Tfl", "Tfr", "Tbl", "Tbr"];
/// Convolver inputs: every bed channel except LFE.
const SRC: [usize; 11] = [0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11];
pub fn positions(width: f32) -> [(f32, f32); 11] { let f = 22.0 + 28.0 * width; [(f, 0.0), (-f, 0.0), (0.0, 0.0), (145.0, 0.0), (-145.0, 0.0), (100.0, 0.0), (-100.0, 0.0), (45.0, 45.0), (-45.0, 45.0), (135.0, 45.0), (-135.0, 45.0)] }
/// Ear or speaker correction, both sides.
#[derive(Clone, Default)] pub struct Correction { pub l: Vec<Coef>, pub r: Vec<Coef>, pub gain: f32 }
/// Hearing profile: extra gain in dB per ear at these frequencies.
pub const HEAR_FREQS: [f32; 7] = [250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 12000.0];
impl Correction {
    pub fn build(h: Option<&Entry>, amount: f32, hearing: Option<&[[f32; 7]; 2]>) -> Self {
        let base = h.map(|e| e.coefs(amount).1).unwrap_or_default(); let mut c = Correction { l: base.clone(), r: base, gain: 1.0 };
        if let Some(t) = hearing { for i in 0..7 { let q = if i == 6 { 1.6 } else { 1.3 }; c.l.push(Coef::peak(HEAR_FREQS[i], t[0][i], q)); c.r.push(Coef::peak(HEAR_FREQS[i], t[1][i], q)) } }
        // keep the average level where it was, so on/off comparisons are not won by volume
        let (mut s, mut n) = (0.0, 0.0); let mut f = 80.0; while f < 9000.0 { for v in [&c.l, &c.r] { s += v.iter().map(|x| x.mag(f)).product::<f32>().powi(2); n += 1.0 } f *= 1.12 }
        c.gain = (n / s as f32).sqrt(); c
    }
}
/// Everything that is slow to compute, prepared away from the audio thread.
pub struct Render { conv: Convolver, xtc: Option<Crosstalk>, cdelay: usize }
pub fn render_key(p: &Params) -> [i32; 8] { let q = |x: f32| (x * 1000.0) as i32; if p.output == Output::Headphones { [0, q(p.depth), q(p.room), q(p.room_size), q(p.head), q(p.width), 0, 0] } else { [1, q(p.depth), 0, 0, 0, q(p.width), q(p.speaker_angle), 0] } }
impl Render {
    pub fn build(h: &Hrtf, p: &Params) -> Self {
        let head = p.head.clamp(0.85, 1.15); let pos = positions(p.width); let room = Room { amount: if p.output == Output::Headphones { p.room } else { 0.0 }, size: p.room_size };
        let dirs: Vec<[Vec<f32>; 2]> = pos.iter().map(|&(a, e)| h.get(a, e, head)).collect(); let fix = timbre_fix(&[&dirs[0], &dirs[1], &dirs[2]], 0.8);
        let peak = |v: &[f32]| v.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).map(|x| x.0).unwrap_or(0);
        let mut ir: Vec<[Vec<f32>; 2]> = pos.iter().enumerate().map(|(i, &(a, e))| { let s = speaker_ir(h, a, e, head, &room, i as u32 * 77 + 5); [conv(&s[0], &fix), conv(&s[1], &fix)] }).collect();
        let on = peak(&ir[0][0]);
        for (i, &(a, _)) in pos.iter().enumerate() {
            let s = a.to_radians().sin(); let th = (1.0 + s) * std::f32::consts::FRAC_PI_4; let (mut gl, mut gr) = (th.sin(), th.cos()); if i < 2 { (gl, gr) = if i == 0 { (1.0, 0.0) } else { (0.0, 1.0) } }
            let speakers = p.output == Output::Speakers; let d = if speakers { if i < 3 { 0.0 } else { 0.6 + 0.4 * p.depth } } else { p.depth.clamp(0.0, 1.0) };
            for (e, g) in [(0, gl), (1, gr)] { let g = if speakers && i == 2 { 0.0 } else { g }; for x in ir[i][e].iter_mut() { *x *= d } ir[i][e][on] += g * (1.0 - d) }
        }
        Render { conv: Convolver::new(Arc::new(IrSet::new(&ir))), xtc: (p.output == Output::Speakers).then(|| Crosstalk::new(p.speaker_angle, 0.25 + 0.55 * p.width)), cdelay: on }
    }
}
struct Delay { b: Vec<f32>, p: usize }
impl Delay { fn new(n: usize) -> Self { Delay { b: vec![0.0; n.max(1)], p: 0 } } #[inline] fn run(&mut self, x: f32) -> f32 { let y = self.b[self.p]; self.b[self.p] = x; self.p = (self.p + 1) % self.b.len(); y } }
/// What the control side sends. Boxes that were replaced are handed back so the audio thread never frees memory.
#[derive(Default)] pub struct Update { pub params: Option<Params>, pub render: Option<Box<Render>>, pub correction: Option<Correction>, pub bypass: Option<bool> }
#[derive(Clone, Copy, Default, Debug)] pub struct Meters { pub bed: [f32; BED], pub out: [f32; 2], pub reduction: f32, pub loud_in: f32, pub loud_out: f32, pub smart: [f32; 10], pub surround_input: bool, pub voice: f32 }
pub struct Engine {
    p: Params, render: Box<Render>, next: Option<Box<Render>>, fade: f32, pub trash: Vec<Box<Render>>,
    up: Upmix, bed_delay: Vec<Delay>, dec: [Decor; 8], game_dec: [Decor; 2], ghp: Biquad, hhp: [Biquad; 4], multi: f32, hold: u32, ll: f32,
    dlg: Biquad, dlg_mid: [Biquad; 2], lfe: [Biquad; 2], lev: Leveler, smart: SmartTone, eq: StereoBank, eq_g: [f32; 10], clar_g: f32, clar: [[Biquad; 2]; 2], bass: Bass, night: Night, night_mix: f32, corr: Correction, corr_f: StereoBank,
    dry: [Delay; 2], dry_ll: [Delay; 2], spat: f32, byp: f32, bypass: bool, ld: Loudness, lp: Loudness, matchg: f32, lim: Limiter, trim: f32, red: f32, tick: u32, pub meters: Meters, gain: f32, cbuf: [f32; 64], ci: usize, sm: [f32; 5], dlg_g: f32, ears: Listener, dens: Density,
}
impl Engine {
    pub fn new(p: Params, render: Box<Render>) -> Self {
        let d = |a, l: &[usize]| Decor::new(a, l); let b = |c| Biquad::new(c); let on = render.cdelay; let small = p.small_speakers;
        Engine { render, next: None, fade: 0.0, trash: Vec::with_capacity(8), up: Upmix::new(), bed_delay: (0..8).map(|_| Delay::new(LATENCY)).collect(),
            dec: [d(330, &[142, 379]), d(330, &[151, 353]), d(620, &[173, 431]), d(620, &[163, 449]), d(410, &[113, 311]), d(410, &[127, 293]), d(760, &[137, 331]), d(760, &[131, 347])],
            game_dec: [d(1, &[142, 379]), d(1, &[151, 353])], ghp: b(Coef::highpass(200.0, 0.7)), hhp: [b(Coef::highpass(1500.0, 0.6)); 4], multi: 0.0, hold: 0, ll: if p.low_latency { 1.0 } else { 0.0 },
            dlg: b(Coef::peak(2500.0, 0.0, 0.8)), dlg_mid: [b(Coef::bandpass(1800.0, 0.5)); 2], lfe: [b(Coef::lowpass(120.0, 0.7)); 2], lev: Leveler::new(), smart: SmartTone::new(), eq: StereoBank::default(), eq_g: [0.0; 10], clar_g: 0.0, clar: [[Biquad::default(); 2]; 2],
            bass: Bass::new(if small { 160.0 } else { 90.0 }), night: Night::new(), night_mix: 0.0, corr: Correction { gain: 1.0, ..Default::default() }, corr_f: StereoBank::default(),
            dry: [Delay::new(LATENCY + on), Delay::new(LATENCY + on)], dry_ll: [Delay::new(on), Delay::new(on)], spat: if p.spatial { 1.0 } else { 0.0 }, byp: 0.0, bypass: false, ld: Loudness::new(2.0), lp: Loudness::new(2.0), matchg: 1.0, lim: Limiter::new(-1.0), trim: 0.0, red: 0.0, tick: 0,
            meters: Meters::default(), gain: 1.0, cbuf: [0.0; 64], ci: 0, sm: Self::targets(&p), dlg_g: 0.0, ears: Listener::new(), dens: Density::new(), p }
    }
    /// Values that glide per sample: dialogue gain, bass gain, bass harmonics, surround, height.
    fn targets(p: &Params) -> [f32; 5] { [db(p.dialogue.max(0.0)), db(p.bass), p.bass_punch, p.surround, p.height] }
    pub fn latency(&self) -> usize { self.render.cdelay + LOOK + 6 + if self.p.low_latency { 0 } else { LATENCY } }
    pub fn update(&mut self, u: Update) {
        if let Some(p) = u.params { if p.small_speakers != self.p.small_speakers { self.bass = Bass::new(if p.small_speakers { 160.0 } else { 90.0 }) } self.p = p }
        if let Some(r) = u.render { if let Some(old) = self.next.replace(r) { self.trash.push(old) } self.fade = 0.0 }
        if let Some(c) = u.correction { self.corr_f.set(&c.l, &c.r); self.corr = c }
        if let Some(b) = u.bypass { self.bypass = b }
    }
    /// `input` is interleaved in Windows channel order; stereo is appended to `out`.
    pub fn process(&mut self, input: &[f32], ch: usize, out: &mut Vec<f32>) { for f in input.chunks_exact(ch) { let o = self.frame(f); out.push(o[0]); out.push(o[1]) } }
    fn control(&mut self) {
        let mut ch = self.eq.l.len() != 10;
        for i in 0..10 { let d = self.p.eq[i] - self.eq_g[i]; if d.abs() > 1e-3 { self.eq_g[i] += d.clamp(-0.25, 0.25); ch = true } }
        if ch { let c: [Coef; 10] = std::array::from_fn(|i| Coef::peak(EQ_FREQS[i], self.eq_g[i], 1.3)); self.eq.set(&c, &c) }
        let d = self.p.clarity - self.clar_g; if d.abs() > 1e-3 { self.clar_g += d.clamp(-0.25, 0.25); for c in 0..2 { self.clar[c][0].c = Coef::high_shelf(6500.0, self.clar_g, 0.7); self.clar[c][1].c = Coef::peak(3000.0, self.clar_g * 0.3, 0.8) } }
        let v = if self.p.dynamic { self.ears.voice } else { 0.0 }; self.meters.voice = self.ears.voice; let d = (self.p.dialogue + 5.0 * v) * 0.4 - self.dlg_g; if d.abs() > 1e-3 { self.dlg_g += d.clamp(-0.1, 0.1); self.dlg.c = Coef::peak(2500.0, self.dlg_g, 0.8) }
        self.up.ambience = self.p.surround.clamp(0.0, 1.0);
        self.gain += 0.05 * (db(self.p.gain) - self.gain);
        // sustained limiting means the chain is too hot: turn down a little instead of squashing
        self.red += 0.01 * (self.lim.reduction - self.red); self.trim = (self.trim + if self.red < if self.p.boost > 0.0 { -2.5 } else { -1.0 } { -0.004 } else if self.red > -0.2 { 0.0004 } else { 0.0 }).clamp(-12.0, 0.0);
        if !self.lp.silent() && !self.ld.silent() && self.ld.e > 1e-7 { let g = (self.lp.e / self.ld.e).sqrt().clamp(0.1, 10.0); self.matchg += 0.02 * (g - self.matchg) }
        let m = &mut self.meters; m.reduction = m.reduction.min(self.lim.reduction); m.loud_in = self.ld.lufs(); m.loud_out = self.lp.lufs(); m.smart = self.smart.g; m.surround_input = self.multi > 0.5;
    }
    #[inline] fn frame(&mut self, x: &[f32]) -> [f32; 2] {
        self.tick += 1; if self.tick >= 192 { self.tick = 0; self.control() }
        let ch = x.len(); let mut i8 = [0f32; 8];
        match ch { 1 => { i8[0] = x[0]; i8[1] = x[0] } 2 => i8[..2].copy_from_slice(x), 4 => { i8[0] = x[0]; i8[1] = x[1]; i8[6] = x[2]; i8[7] = x[3] } 6 => { i8[..4].copy_from_slice(&x[..4]); i8[6] = x[4]; i8[7] = x[5] } n if n >= 8 => i8.copy_from_slice(&x[..8]), _ => i8[..ch.min(2)].copy_from_slice(&x[..ch.min(2)]) }
        for v in &mut i8 { if !v.is_finite() { *v = 0.0 } }
        // dry reference
        let k = std::f32::consts::FRAC_1_SQRT_2; let dl = i8[0] + k * (i8[2] + i8[4] + i8[6]) + 0.5 * i8[3]; let dr = i8[1] + k * (i8[2] + i8[5] + i8[7]) + 0.5 * i8[3];
        let a = 0.002; let ll_t = if self.p.low_latency { 1.0 } else { 0.0 }; self.ll += a * (ll_t - self.ll); if (self.ll - ll_t).abs() < 1e-4 { self.ll = ll_t }
        let ll = self.ll;
        let dry = [(self.dry[0].run(dl), self.dry_ll[0].run(dl)), (self.dry[1].run(dr), self.dry_ll[1].run(dr))].map(|(s, f)| s + ll * (f - s));
        // leveler acts on everything ahead of the 3D stage
        self.ears.run(dl, dr);
        let lg = self.lev.run(dl, dr, self.p.leveler); for v in &mut i8 { *v *= lg }
        // is this real surround, or stereo inside a surround stream?
        if i8[2..].iter().any(|v| v.abs() > 2e-4) { self.hold = (2.0 * FS) as u32 } else if self.hold > 0 { self.hold -= 1 }
        self.multi += a * (if self.hold > 0 { 1.0 } else { 0.0 } - self.multi); let mu = self.multi;
        let mut bed = [0f32; BED]; let mut t = Self::targets(&self.p); if self.p.dynamic { let v = self.ears.voice; t[0] *= db(5.0 * v); t[1] *= db(-2.5 * v); t[3] *= 1.0 - 0.5 * v; t[4] *= 1.0 - 0.7 * v } for i in 0..5 { self.sm[i] += 0.001 * (t[i] - self.sm[i]) } let [dg, bg, bp, sg, hg] = self.sm;
        let mut late = [0f32; 8]; for c in 0..8 { late[c] = self.bed_delay[c].run(i8[c]) }
        if mu > 1e-4 { for c in 0..8 { bed[c] += mu * (late[c] + ll * (i8[c] - late[c])) } }
        if mu < 0.9999 { let w = 1.0 - mu;
            let u = self.up.run(i8[0], i8[1]);
            if ll < 1.0 { let w = w * (1.0 - ll); bed[0] += w * u[0]; bed[1] += w * u[1]; bed[2] += w * u[2];
                let s = [u[3], u[4], u[5], u[6]]; for c in 0..2 { bed[6 + c] += w * self.dec[c].run(s[c]); bed[4 + c] += w * self.dec[2 + c].run(s[2 + c]);
                    let h = s[c] + s[2 + c]; let f = self.hhp[c].run(h); bed[8 + c] += w * hg * 0.8 * self.dec[4 + c].run(f); bed[10 + c] += w * hg * 0.7 * self.dec[6 + c].run(f) } }
            if ll > 0.0 { let w = w * ll; bed[0] += w * i8[0]; bed[1] += w * i8[1]; let s = self.ghp.run((i8[0] - i8[1]) * 0.5) * sg * 0.8; bed[6] += w * self.game_dec[0].run(s); bed[7] -= w * self.game_dec[1].run(s) }
        }
        // dialogue
        if dg > 1.001 { let g = dg; let c = self.dlg.run(bed[2]) * g; let duck = dg.powf(-0.25); for (i, v) in bed.iter_mut().enumerate() { if i != 2 { *v *= duck } } bed[2] = c;
            if ll > 0.0 && mu < 0.5 { let m = self.dlg_mid[0].run((bed[0] + bed[1]) * 0.5) * (g - 1.0) * ll; bed[0] += m; bed[1] += m } }
        for (m, v) in self.meters.bed.iter_mut().zip(&bed) { *m = m.max(v.abs()) }
        // render
        let mut s = [0f32; 11]; for (d, i) in s.iter_mut().zip(SRC) { *d = bed[i] }
        self.cbuf[self.ci] = bed[2];
        let run = |r: &mut Render, cb: &[f32; 64], ci: usize| { let y = r.conv.run(&s); match &mut r.xtc { Some(x) => { let y = x.run(y); let c = cb[(ci + 64 - r.cdelay.min(63)) % 64] * 0.7071; [y[0] + c, y[1] + c] } None => y } };
        let mut y = run(&mut self.render, &self.cbuf, self.ci);
        if let Some(n) = &mut self.next { let z = run(n, &self.cbuf, self.ci); self.fade += 1.0 / 2400.0; for e in 0..2 { y[e] += self.fade.min(1.0) * (z[e] - y[e]) } }
        self.ci = (self.ci + 1) % 64;
        if self.fade >= 1.0 { if let Some(n) = self.next.take() { let o = std::mem::replace(&mut self.render, n); if self.trash.len() < 8 { self.trash.push(o) } self.fade = 0.0 } }
        let sub = self.lfe[0].run(bed[3]); let sub = self.lfe[1].run(sub) * 1.6; y[0] += sub; y[1] += sub;
        self.spat += a * (if self.p.spatial { 1.0 } else { 0.0 } - self.spat); let (mut l, mut r) = (dry[0] * lg + self.spat * (y[0] - dry[0] * lg), dry[1] * lg + self.spat * (y[1] - dry[1] * lg));
        // tone
        self.smart.run(&mut l, &mut r, if self.p.low_latency { Tone::Off } else { self.p.tone }, self.p.tone_amount);
        self.bass.run(&mut l, &mut r, bg, bp, self.p.small_speakers);
        self.eq.run(&mut l, &mut r); l = self.clar[0][0].run(l); l = self.clar[0][1].run(l); r = self.clar[1][0].run(r); r = self.clar[1][1].run(r);
        self.corr_f.run(&mut l, &mut r); l *= self.corr.gain; r *= self.corr.gain;
        self.night_mix += a * (if self.p.night { 1.0 } else { 0.0 } - self.night_mix); if self.night_mix > 1e-3 { let g = 1.0 + self.night_mix * (self.night.run(l, r) - 1.0); l *= g; r *= g }
        if self.p.boost > 0.0 { let g = self.dens.run(l, r, self.p.boost); l *= g; r *= g }
        let g = self.gain * db(self.trim); l *= g; r *= g;
        self.ld.run(dry[0], dry[1]); self.lp.run(l, r);
        self.byp += a * (if self.bypass { 1.0 } else { 0.0 } - self.byp); let b = self.byp; l += b * (dry[0] * self.matchg - l); r += b * (dry[1] * self.matchg - r);
        let o = self.lim.run(l, r); self.meters.out[0] = self.meters.out[0].max(o[0].abs()); self.meters.out[1] = self.meters.out[1].max(o[1].abs()); o
    }
}
