use orbit_dsp::{biquad::*, engine::*, hrtf::*, params::*, tone::Loudness, upmix::*, *};
use rustfft::{num_complex::Complex32, FftPlanner};
struct Rng(u32); impl Rng { fn n(&mut self) -> f32 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 17; self.0 ^= self.0 << 5; self.0 as f32 / 2147483648.0 - 1.0 } }
/// pink-ish noise
struct Pink { r: Rng, b: [f32; 3] } impl Pink { fn new(s: u32) -> Self { Pink { r: Rng(s), b: [0.0; 3] } } fn n(&mut self) -> f32 { let w = self.r.n(); self.b[0] = 0.99765 * self.b[0] + w * 0.0990460; self.b[1] = 0.96300 * self.b[1] + w * 0.2965164; self.b[2] = 0.57000 * self.b[2] + w * 1.0526913; (self.b.iter().sum::<f32>() + w * 0.1848) * 0.2 } }
fn flat(o: Output) -> Params { Params { output: o, tone: Tone::Off, bass: 0.0, bass_punch: 0.0, clarity: 0.0, dialogue: 0.0, leveler: 0.0, ..Default::default() } }
fn eng(p: &Params) -> Engine { Engine::new(p.clone(), Box::new(Render::build(&Hrtf::load(), p))) }
fn rms(x: &[f32]) -> f32 { (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt() }
fn octaves(x: &[f32]) -> Vec<f32> { EQ_FREQS.iter().map(|f| { let mut a = Biquad::new(Coef::bandpass(*f, 1.41)); let mut b = a; to_db(rms(&x.iter().map(|v| b.run(a.run(*v))).collect::<Vec<_>>()[4800..])) }).collect() }
fn side(o: &[f32], c: usize) -> Vec<f32> { o.iter().skip(c).step_by(2).copied().collect() }
fn mix(a: f32) -> impl FnMut(&mut Pink, &mut Pink, &mut Pink) -> [f32; 2] { move |c, l, r| { let m = c.n(); [a * (0.8 * m + 0.6 * l.n()), a * (0.8 * m + 0.6 * r.n())] } }
fn music(sec: f32, a: f32) -> Vec<f32> { let (mut c, mut l, mut r) = (Pink::new(1), Pink::new(2), Pink::new(3)); let mut f = mix(a); (0..(sec * FS) as usize).flat_map(|_| f(&mut c, &mut l, &mut r)).collect() }

#[test] fn upmix_separation() {
    let run = |f: &mut dyn FnMut() -> [f32; 2]| { let mut u = Upmix::new(); u.ambience = 1.0; let mut e = [0f32; OUT]; let mut i = 0.0; for n in 0..96000 { let [l, r] = f(); let o = u.run(l, r); if n > 9600 { i += l * l + r * r; for k in 0..OUT { e[k] += o[k] * o[k] } } } e.map(|v| 10.0 * (v / i).max(1e-9).log10()) };
    let mut p = Pink::new(5); let c = run(&mut || { let x = p.n(); [x, x] }); println!("centre source  {c:.1?}");
    let mut p = Pink::new(5); let l = run(&mut || { let x = p.n(); [x, 0.0] }); println!("hard left      {l:.1?}");
    let (mut a, mut b) = (Pink::new(5), Pink::new(9)); let w = run(&mut || [a.n(), b.n()]); println!("unrelated      {w:.1?}");
    assert!(l[0] > -1.0 && l[2] < -20.0 && l[3] < -15.0); assert!(c[3] < -30.0 && c[2] > c[0] + 3.0); assert!(w[3] > -12.0);
}
#[test] fn upmix_is_transparent_without_masks() {
    let mut u = Upmix::new(); u.ambience = 0.0; u.centre = 0.0; let mut r = Rng(7); let x: Vec<f32> = (0..20000).map(|_| r.n()).collect(); let y: Vec<f32> = x.iter().map(|v| u.run(*v, 0.0)[0]).collect();
    let e = (4000..20000).map(|n| (y[n] - x[n - LATENCY]).abs()).fold(0.0, f32::max); println!("max error {e}"); assert!(e < 1e-4);
}
#[test] fn directions() {
    let h = Hrtf::load();
    for (i, (az, el)) in positions(0.5).iter().enumerate() { let d = h.get(*az, *el, 1.0); let (l, r) = (rms(&d[0]), rms(&d[1]));
        let lp = |v: &Vec<f32>| { let mut b = Biquad::new(Coef::lowpass(900.0, 0.7)); [0f32; 80].iter().chain(v.iter()).chain([0f32; 80].iter()).map(|x| b.run(*x)).collect::<Vec<f32>>() }; let d = [lp(&d[0]), lp(&d[1])];
        let best = (-60i32..=60).max_by(|&a, &b| { let c = |k: i32| (60..350usize).map(|n| d[0][n] * d[1][(n as i32 + k) as usize]).sum::<f32>(); c(a).total_cmp(&c(b)) }).unwrap();
        println!("{:4} az {az:6} el {el:4}  level difference {:5.1} dB  left leads by {:4.0} us", ["L", "R", "C", "Lb", "Rb", "Ls", "Rs", "Tfl", "Tfr", "Tbl", "Tbr"][i], to_db(l / r), best as f32 / 0.048);
        if *az > 5.0 { assert!(l > r && best > 0) } if *az < -5.0 { assert!(r > l && best < 0) } if *az == 0.0 { assert!(to_db(l / r).abs() < 1.0 && best == 0) } }
}
#[test] fn tone_stays_natural() {
    let x = music(6.0, 0.1); let a = octaves(&side(&x, 0));
    for (n, p) in [("headphones music", Params { depth: 0.6, room: 0.25, ..flat(Output::Headphones) }), ("headphones full 3D", Params { depth: 1.0, room: 0.5, surround: 0.9, ..flat(Output::Headphones) }), ("headphones game", Params { depth: 1.0, room: 0.15, low_latency: true, ..flat(Output::Headphones) }), ("speakers", Params { room: 0.0, ..flat(Output::Speakers) })] {
        let mut o = vec![]; eng(&p).process(&x, 2, &mut o); let b = octaves(&side(&o, 0)); let d: Vec<f32> = a.iter().zip(&b).map(|(x, y)| y - x).collect(); let m = d[2..9].iter().sum::<f32>() / 7.0;
        println!("{n:20} 32Hz..16k dB vs original {d:5.1?}"); for v in &d[1..9] { assert!((v - m).abs() < 5.0, "{n} {v} {m}") } }
}
#[test] fn never_clips() {
    for (n, m) in [("movie", Mode::Movie), ("game", Mode::Game)] { let p = Params { bass: 9.0, gain: 6.0, eq: [6.0; 10], ..Params::preset(m, Output::Headphones) }; let x = music(3.0, 0.9); let mut o = vec![]; eng(&p).process(&x, 2, &mut o);
        let l = side(&o, 0); let mut tp = 0f32; let mut pl = FftPlanner::new(); let (f, i) = (pl.plan_fft_forward(8192), pl.plan_fft_inverse(32768));
        for c in l.chunks_exact(8192) { let mut b: Vec<_> = c.iter().map(|v| Complex32::new(*v, 0.0)).collect(); f.process(&mut b); let mut z = vec![Complex32::default(); 32768]; z[..4096].copy_from_slice(&b[..4096]); z[32768 - 4096..].copy_from_slice(&b[4096..]); i.process(&mut z); for v in &z[2048..30720] { tp = tp.max((v.re / 8192.0).abs()) } }
        println!("{n} pushed hard: true peak {:.2} dBFS", to_db(tp)); assert!(to_db(tp) < -0.5); assert!(o.iter().all(|v| v.is_finite())) }
}
#[test] fn compare_button_is_level_matched() {
    for m in [Mode::Dynamic, Mode::Game, Mode::Movie, Mode::Music, Mode::Voice] { for o in [Output::Headphones, Output::Speakers] { let p = Params::preset(m, o); let x = music(12.0, 0.1); let mut e = eng(&p); let mut on = vec![]; e.process(&x, 2, &mut on); e.update(Update { bypass: Some(true), ..Default::default() }); let mut off = vec![]; e.process(&x, 2, &mut off);
        let k = |v: &[f32]| { let mut l = Loudness::new(1.5); for f in v.chunks(2) { l.run(f[0], f[1]) } l.lufs() }; let (a, b) = (k(&on), k(&off)); println!("{:6} {o:?}: on {a:.1} LUFS, off {b:.1} LUFS (source {:.1})", m.name(), k(&x)); assert!((a - b).abs() < 1.0) } }
}
#[test] fn distortion_and_clicks() {
    let p = flat(Output::Headphones); let mut e = eng(&p); let s: Vec<f32> = (0..96000).flat_map(|n| { let v = 0.25 * (n as f32 * 1000.0 / FS * std::f32::consts::TAU).sin(); [v, v] }).collect(); let mut o = vec![]; e.process(&s, 2, &mut o);
    let l = &side(&o, 0)[48000..96000]; let bin = |f: f32| { let (mut a, mut b) = (0f64, 0f64); for (n, v) in l.iter().enumerate() { let t = (n as f64 * f as f64 / FS as f64).fract() * std::f64::consts::TAU; a += *v as f64 * t.cos(); b += *v as f64 * t.sin() } (a * a + b * b).sqrt() };
    let h: f64 = (2..8).map(|k| bin(1000.0 * k as f32).powi(2)).sum::<f64>().sqrt(); let thd = 100.0 * h / bin(1000.0); println!("THD at 1 kHz {thd:.4} %"); assert!(thd < 0.05);
    // change everything while a 200 Hz tone plays; the largest step between samples must stay small
    let s: Vec<f32> = (0..48000).flat_map(|n| { let v = 0.2 * (n as f32 * 200.0 / FS * std::f32::consts::TAU).sin(); [v, v * 0.7] }).collect(); let mut e = eng(&p); let mut o = vec![]; e.process(&s, 2, &mut o); let h = Hrtf::load(); let base = o[48000..].windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max);
    for m in [Mode::Game, Mode::Movie, Mode::Voice, Mode::Music] { let q = Params::preset(m, Output::Headphones); e.update(Update { render: Some(Box::new(Render::build(&h, &q))), params: Some(q), ..Default::default() }); let mut o = vec![]; e.process(&s, 2, &mut o); let j = o.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max); println!("switch to {:6}: largest step {j:.4} (steady {base:.4})", m.name()); assert!(j < base * 6.0) }
}
#[test] fn delay_and_speed() {
    for (n, p) in [("game", Params::preset(Mode::Game, Output::Headphones)), ("movie", Params::preset(Mode::Movie, Output::Headphones)), ("music speakers", Params::preset(Mode::Music, Output::Speakers))] {
        let mut e = eng(&p); let mut x = vec![0f32; 2 * 9600]; x[2 * 4800] = 0.5; x[2 * 4800 + 1] = 0.5; let mut o = vec![]; e.process(&x, 2, &mut o); let l = side(&o, 0); let k = (0..l.len()).max_by(|a, b| l[*a].abs().total_cmp(&l[*b].abs())).unwrap(); 
        let x = music(4.0, 0.1); let mut o = Vec::with_capacity(x.len()); let t = std::time::Instant::now(); let mut w = 0f32; for c in x.chunks(960) { let s = std::time::Instant::now(); e.process(c, 2, &mut o); w = w.max(s.elapsed().as_secs_f32() * 1e3) }
        println!("{n:15} delay {:.1} ms (reported {:.1}), {:.1}% of one core, worst 10 ms block {w:.2} ms", (k as f32 - 4800.0) / 48.0, e.latency() as f32 / 48.0, t.elapsed().as_secs_f32() / 4.0 * 100.0); assert!(((k as f32 - 4800.0) - e.latency() as f32).abs() < 48.0) }
    let x = vec![0f32; 8 * 4800]; let mut o = vec![]; let mut e = eng(&Params::default()); e.process(&x, 8, &mut o); assert!(o.iter().all(|v| v.abs() < 1e-6));
    // surround input: a sound in the left-back channel must arrive louder at the left ear
    let mut p = Pink::new(4); let x: Vec<f32> = (0..96000).flat_map(|_| { let mut f = [0f32; 8]; f[4] = p.n() * 0.3; f }).collect(); let mut o = vec![]; eng(&flat(Output::Headphones)).process(&x, 8, &mut o); let hp = |v: Vec<f32>| { let mut b = Biquad::new(Coef::highpass(1500.0, 0.7)); rms(&v[48000..].iter().map(|x| b.run(*x)).collect::<Vec<_>>()) }; let (l, r) = (hp(side(&o, 0)), hp(side(&o, 1))); println!("7.1 left-back: left ear {:.1} dB above right (over 1.5 kHz)", to_db(l / r)); assert!(to_db(l / r) > 4.0);
}
#[test] fn headphone_database() { let db = headphones::all(); println!("{} curves", db.len()); assert!(db.len() > 8000); let s = headphones::search(&db, "sony wh 1000xm4", 5); for e in &s { println!("{}", e.id()) } assert!(!s.is_empty()); for e in &db { let c = Correction::build(Some(e), 1.0, None); assert!(c.gain.is_finite() && c.gain > 0.03 && c.l.len() <= 24, "{}", e.name) } }
#[test] fn crosstalk_cancels() {
    // two speakers at +-20 degrees around a simple head: the far ear gets a later, duller copy
    let ang = 20f32; let a = ang.to_radians(); let itd = 0.0875 / 343.0 * (a + a.sin()) * FS; let (n, fr) = (itd as usize, itd.fract()); let far = 0.75;
    let go = |g: f32| { let mut x = speaker::Crosstalk::new(ang, g); let mut p = Pink::new(3); let mut o = [vec![], vec![]]; for _ in 0..48000 { let y = x.run([p.n(), 0.0]); o[0].push(y[0]); o[1].push(y[1]) }
        let ear = |e: usize| (n + 1..48000).map(|i| o[e][i] + far * ((1.0 - fr) * o[1 - e][i - n] + fr * o[1 - e][i - n - 1])).collect::<Vec<_>>(); let bp = |v: Vec<f32>| { let mut b = Biquad::new(Coef::bandpass(1200.0, 0.7)); rms(&v.iter().map(|x| b.run(*x)).collect::<Vec<_>>()) }; to_db(bp(ear(0)) / bp(ear(1))) };
    let (off, on) = (go(0.0), go(0.7)); println!("ear separation around 1.2 kHz: {off:.1} dB -> {on:.1} dB"); assert!(on > off + 3.0);
}

/// Speech-like: a buzzing voice switched on and off about four times a second. Music-like: steady chords, beat and bass.
fn speech(sec: f32) -> Vec<f32> { let mut r = Rng(3); let (mut f1, mut f2) = (Biquad::new(Coef::bandpass(600.0, 2.0)), Biquad::new(Coef::bandpass(1700.0, 3.0))); (0..(sec * FS) as usize).flat_map(|n| { let t = n as f32 / FS; let e = ((t * 4.1 * std::f32::consts::TAU).sin() + 0.2).max(0.0) * if (t * 0.45).fract() > 0.8 { 0.0 } else { 1.0 }; let src = ((t * 130.0).fract() - 0.5) + r.n() * 0.1; let y = (f1.run(src) + f2.run(src)) * e * 0.5; [y, y] }).collect() }
fn song(sec: f32) -> Vec<f32> { let mut p = Pink::new(8); (0..(sec * FS) as usize).flat_map(|n| { let t = n as f32 / FS; let s = |f: f32| (t * f * std::f32::consts::TAU).sin(); let k = (-(t * 2.0).fract() * 9.0).exp(); let y = 0.06 * (s(220.0) + s(277.2) + s(329.6) + s(880.0)) + 0.12 * s(55.0) + 0.25 * k * s(60.0) + 0.03 * p.n(); [y, y * 0.9 + 0.02 * p.n()] }).collect() }
#[test] fn dynamic_mode_tells_speech_from_music() { let p = Params::preset(Mode::Dynamic, Output::Headphones); let go = |x: &[f32]| { let mut e = eng(&p); let mut o = vec![]; e.process(x, 2, &mut o); e.meters.voice }; let (v, m) = (go(&speech(12.0)), go(&song(12.0))); println!("speech score: speech {v:.2}, music {m:.2}"); assert!(v > 0.7 && m < 0.2) }
#[test] fn laptop_speakers_get_louder_without_more_peak() { let x = song(12.0).iter().map(|v| v * 0.6).collect::<Vec<_>>(); let k = |v: &[f32]| { let mut l = Loudness::new(1.5); for f in v.chunks(2) { l.run(f[0], f[1]) } l.lufs() }; for m in [Mode::Dynamic, Mode::Music, Mode::Movie] { let p = Params { small_speakers: true, speaker_angle: 14.0, ..Params::preset(m, Output::Speakers) }; let mut o = vec![]; eng(&p).process(&x, 2, &mut o); let pk = to_db(o.iter().fold(0f32, |a, b| a.max(b.abs()))); println!("{}: {:.1} -> {:.1} LUFS, peak {pk:.1} dBFS", m.name(), k(&x), k(&o)); assert!(k(&o) > k(&x) + 2.0 && pk < -0.9) } }
#[test] fn dynamic_mode_keeps_its_answer_when_paused() { let mut e = eng(&Params::preset(Mode::Dynamic, Output::Headphones)); let mut o = vec![]; e.process(&song(8.0), 2, &mut o); e.process(&vec![0.0; 96000 * 8], 2, &mut o); println!("after a pause {:.2}", e.meters.voice); assert!(e.meters.voice < 0.2) }
