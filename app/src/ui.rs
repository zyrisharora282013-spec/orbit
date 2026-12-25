use crate::shared::*;
use eframe::egui::*;
use orbit_dsp::{engine::*, headphones::{self, Entry}, hrtf::Hrtf, params::*};
use realfft::RealFftPlanner;
use std::{collections::HashMap, sync::{atomic::Ordering::*, mpsc, Arc}, time::{Duration, Instant}};
const BG: Color32 = Color32::from_rgb(8, 9, 14); const PANEL: Color32 = Color32::from_rgb(17, 19, 27); const RAISED: Color32 = Color32::from_rgb(33, 36, 49); const LINE: Color32 = Color32::from_rgb(50, 54, 70);
const TEXT: Color32 = Color32::from_rgb(232, 235, 240); const DIM: Color32 = Color32::from_rgb(160, 170, 187); const HOT: Color32 = Color32::from_rgb(92, 178, 250); const COOL: Color32 = Color32::from_rgb(142, 128, 246);
pub static ICON: &[u8] = include_bytes!("../../assets/window.rgba");
static TRAY: &[u8] = include_bytes!("../../assets/tray.rgba"); static MARK: &[u8] = include_bytes!("../../assets/mark.rgba");
#[derive(PartialEq, Clone, Copy)] enum Tab { Sound, Eq, Fit, Devices }
struct Hear { ear: usize, f: usize, lvl: [[f32; 7]; 2] }
pub struct App {
    s: Settings, sh: Arc<Shared>, tx: mpsc::Sender<Cmd>, hrtf: Arc<Hrtf>, db: Vec<Entry>, tab: Tab, key: [i32; 8], render_rx: Option<mpsc::Receiver<Box<Render>>>, dirty: Option<Instant>, compare: bool, latched: bool, query: String, hear: Option<Hear>,
    levels: [f32; BED], out: [f32; 2], spec: Vec<f32>, retry: Option<Instant>, was_running: bool, demo: u32, last_fg: String, shot: Option<(String, u32)>, started: bool, active: Option<(String, String)>, tray: Option<tray_icon::TrayIcon>, tray_rx: mpsc::Receiver<u8>, quit: bool, auto: bool, hidden: bool, mark: TextureHandle, tried: Instant, ticks: u32, moves: Vec<Instant>,
}
fn fade(c: Color32, a: f32) -> Color32 { c.gamma_multiply(a.clamp(0.0, 1.0)) }
impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, tx: mpsc::Sender<Cmd>, sh: Arc<Shared>, shot: Option<String>, tab: usize, hidden: bool) -> Self {
        let (tt, tray_rx) = mpsc::channel(); let tray = if shot.is_none() { Self::tray(&cc.egui_ctx, tt) } else { None };
        let mut fonts = FontDefinitions::default(); if let Ok(b) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") { fonts.font_data.insert("ui".into(), Arc::new(FontData::from_owned(b))); fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "ui".into()) } cc.egui_ctx.set_fonts(fonts);
        cc.egui_ctx.set_theme(Theme::Dark);
        cc.egui_ctx.all_styles_mut(|s| { let v = &mut s.visuals; v.panel_fill = BG; v.window_fill = PANEL; v.extreme_bg_color = Color32::from_rgb(4, 5, 8); v.text_edit_bg_color = Some(Color32::from_rgb(4, 5, 8)); v.override_text_color = Some(TEXT); v.selection.bg_fill = fade(HOT, 0.45); v.selection.stroke = Stroke::new(1.0, HOT); v.slider_trailing_fill = true;
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] { w.corner_radius = CornerRadius::same(6); w.bg_fill = RAISED; w.weak_bg_fill = RAISED; w.expansion = 0.0 }
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, COOL); v.widgets.active.bg_stroke = Stroke::new(1.0, HOT); v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
            s.spacing.item_spacing = vec2(8.0, 9.0); s.spacing.button_padding = vec2(12.0, 6.0); s.spacing.slider_width = 150.0; s.spacing.interact_size.y = 26.0;
            s.text_styles.insert(TextStyle::Body, FontId::proportional(14.5)); s.text_styles.insert(TextStyle::Button, FontId::proportional(14.5)); s.text_styles.insert(TextStyle::Small, FontId::proportional(12.5)); s.text_styles.insert(TextStyle::Heading, FontId::proportional(19.0)); });
        let mut st = Settings::load(); if let Some(m) = std::env::var("ORBIT_SHOT_MODE").ok().and_then(|m| m.parse::<usize>().ok()) { st.mode = Mode::ALL[m.min(7)] }
        App { s: st, sh, tx, hrtf: Arc::new(Hrtf::load()), db: headphones::all(), tab: [Tab::Sound, Tab::Eq, Tab::Fit, Tab::Devices][tab.min(3)], tried: Instant::now(), ticks: 0, moves: vec![], key: [0; 8], render_rx: None, dirty: None, compare: false, latched: false, query: String::new(), hear: None, levels: [0.0; BED], out: [0.0; 2], spec: vec![0.0; 48], retry: None, was_running: false, demo: 0, last_fg: String::new(), shot: shot.map(|p| (p, 0)), started: false, active: None, tray, tray_rx, quit: false, auto: crate::win::autostart(), hidden, mark: cc.egui_ctx.load_texture("mark", ColorImage::from_rgba_unmultiplied([360, 360], MARK), TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear))) }
    }
    fn tray(ctx: &Context, tx: mpsc::Sender<u8>) -> Option<tray_icon::TrayIcon> {
        use tray_icon::{menu::*, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent}; let m = Menu::new(); let i = [MenuItem::with_id("open", "Open Orbit", true, None), MenuItem::with_id("toggle", "Turn on or off", true, None), MenuItem::with_id("quit", "Quit", true, None)]; for x in &i { m.append(x).ok()?; }
        let (c, t) = (ctx.clone(), tx.clone()); MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| { let _ = t.send(match e.id().0.as_str() { "open" => 0, "toggle" => 1, _ => 2 }); c.request_repaint() })));
        let c = ctx.clone(); TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e { let _ = tx.send(0); c.request_repaint() }));
        TrayIconBuilder::new().with_menu(Box::new(m)).with_menu_on_left_click(false).with_tooltip("Orbit 3D sound").with_icon(tray_icon::Icon::from_rgba(TRAY.to_vec(), 32, 32).ok()?).build().ok()
    }

    fn devices(&self) -> Vec<DeviceInfo> { self.sh.devices.lock().unwrap().clone() }
    /// The chosen output if it is connected, otherwise headphones, then speakers.
    fn out_dev(&self) -> Option<DeviceInfo> { let d = self.devices(); self.s.out.as_ref().and_then(|o| d.iter().find(|x| &x.id == o)).or(d.iter().filter(|x| !x.virt).min_by_key(|x| (rank(&x.name), !x.default))).or(d.first()).cloned() }
    /// The silent device Windows plays into. A virtual one is best; otherwise any output that is not in use.
    fn src_dev(&self) -> Option<DeviceInfo> { let o = self.out_dev()?.id; let d: Vec<_> = self.devices().into_iter().filter(|x| x.id != o).collect(); self.s.src.as_ref().and_then(|s| d.iter().find(|x| &x.id == s)).or(d.iter().find(|x| x.virt)).or(d.iter().find(|x| guess_kind(&x.name) == Output::Speakers)).or(d.first()).cloned() }
    fn prof(&mut self) -> &mut DeviceProfile { let d = self.out_dev().unwrap_or_default(); let n = d.name.clone(); self.s.devices.entry(d.id).or_insert_with(|| { let small = n.to_lowercase().contains("realtek"); DeviceProfile { kind: guess_kind(&n), small, angle: if small { 14.0 } else { 25.0 }, ..Default::default() } }) }
    fn kind(&mut self) -> Output { self.prof().kind }
    fn params(&mut self) -> Params { let k = self.kind(); let m = self.s.mode as usize; let mut p = if k == Output::Headphones { self.s.headphones[m].clone() } else { self.s.speakers[m].clone() }; p.output = k; let q = self.prof(); p.small_speakers = q.small; p.speaker_angle = q.angle; p }
    fn set(&mut self, p: Params) { let q = self.prof(); q.small = p.small_speakers; q.angle = p.speaker_angle; let k = self.kind(); let m = self.s.mode as usize; if k == Output::Headphones { self.s.headphones[m] = p } else { self.s.speakers[m] = p } self.push() }
    fn push(&mut self) { let p = self.params(); let _ = self.tx.send(Cmd::Update(Update { params: Some(p), ..Default::default() })); self.dirty = Some(Instant::now()) }
    fn correction(&mut self) -> Correction { let p = self.prof().clone(); let e = p.headphone.as_ref().and_then(|h| self.db.iter().find(|e| &e.id() == h)); Correction::build(if p.kind == Output::Headphones { e } else { None }, p.correction, if p.hearing_on && p.kind == Output::Headphones { p.hearing.as_ref() } else { None }) }
    fn push_corr(&mut self) { let c = self.correction(); let _ = self.tx.send(Cmd::Update(Update { correction: Some(c), ..Default::default() })); self.dirty = Some(Instant::now()) }
    /// `capture` false plays only demos and test tones, and changes nothing in Windows.
    fn start(&mut self, capture: bool) { self.tried = Instant::now();
        let Some(o) = self.out_dev() else { return }; let src = if capture { match self.src_dev() { Some(s) => Some(s.id), None => { self.s.on = false; self.tab = Tab::Devices; *self.sh.error.lock().unwrap() = "Windows has only one sound output. Orbit needs a second one to listen in on.".into(); return } } } else { None };
        let p = self.params(); let mut e = Box::new(Engine::new(p.clone(), Box::new(Render::build(&self.hrtf, &p)))); e.update(Update { correction: Some(self.correction()), ..Default::default() }); self.key = render_key(&p); self.active = Some((o.id.clone(), src.clone().unwrap_or_default())); let _ = self.tx.send(Cmd::Start { out: o.id, src, engine: e }); self.retry = None
    }
    fn set_on(&mut self, on: bool) { self.s.on = on; self.retry = None; if on { self.start(true) } else { let _ = self.tx.send(Cmd::Stop); } self.dirty = Some(Instant::now()) }
    fn set_demo(&mut self, d: u32) { self.demo = d; self.sh.demo_new.store(true, SeqCst); self.sh.demo.store(d, SeqCst); if d != 0 && !self.sh.running.load(SeqCst) { self.start(false) } else if d == 0 && !self.s.on && self.hear.is_none() { let _ = self.tx.send(Cmd::Stop); } }
    fn mode(&mut self, m: Mode) { self.s.mode = m; self.push() }
    fn tick(&mut self) {
        // rebuild the 3D filters off to the side once a slider settles on a new value
        if let Some(rx) = &self.render_rx { if let Ok(r) = rx.try_recv() { let _ = self.tx.send(Cmd::Update(Update { render: Some(r), ..Default::default() })); self.render_rx = None } }
        let p = self.params(); let k = render_key(&p); if self.render_rx.is_none() && k != self.key { self.key = k; let (t, r) = mpsc::channel(); let h = self.hrtf.clone(); std::thread::spawn(move || { let _ = t.send(Box::new(Render::build(&h, &p))); }); self.render_rx = Some(r) }
        let running = self.sh.running.load(SeqCst); if self.was_running && !running && self.s.on && self.retry.is_none() { self.retry = Some(Instant::now() + Duration::from_secs(2)) } self.was_running = running;
        if self.retry.is_some_and(|t| Instant::now() > t) { self.start(true) }
        // a start that failed, for example while Bluetooth is still connecting, is tried again
        if self.started && self.s.on && !running && self.retry.is_none() && self.tried.elapsed() > Duration::from_secs(8) { self.start(true) }
        // Windows now plays somewhere else: play there too, through Orbit
        let picked = self.sh.picked.lock().unwrap().take();
        if let Some(id) = picked.filter(|_| self.s.on && running) {
            self.moves.retain(|t| t.elapsed() < Duration::from_secs(12)); self.moves.push(Instant::now());
            if self.moves.len() > 4 { self.moves.clear(); self.set_on(false); *self.sh.error.lock().unwrap() = "Another program keeps changing the Windows output, so Orbit turned itself off.".into() }
            else { self.s.out = None; if self.out_dev().is_none_or(|o| o.id != id) { self.s.out = Some(id) } self.dirty = Some(Instant::now()); self.start(true) }
            return
        }
        // headphones came or went: move to the best output that is there now
        if self.s.on && running { if let (Some(a), Some(o), Some(i)) = (self.active.clone(), self.out_dev(), self.src_dev()) { if !a.1.is_empty() && (a.0 != o.id || a.1 != i.id) { self.start(true) } } }
        if !self.started && !self.devices().is_empty() { self.started = true; if self.s.on { self.start(true) } }
        let f = self.sh.foreground.lock().unwrap().clone(); let key = format!("{}|{:?}", f.0, guess_mode(&f.0, &f.1, &f.2)); if key != self.last_fg { self.last_fg = key; if self.s.auto_mode && !f.0.is_empty() { if let Some(m) = self.s.apps.get(&f.0).copied().or(guess_mode(&f.0, &f.1, &f.2)) { if m != self.s.mode { self.mode(m) } } } }
        if self.dirty.is_some_and(|t| t.elapsed() > Duration::from_millis(800)) { self.dirty = None; self.s.save() }
        let m = { let mut m = self.sh.meters.lock().unwrap(); let c = *m; m.bed = [0.0; BED]; m.out = [0.0; 2]; c }; let g = |o: f32, n: f32| if n > o { n } else { o * 0.88 }; for i in 0..BED { self.levels[i] = g(self.levels[i], m.bed[i]) } for i in 0..2 { self.out[i] = g(self.out[i], m.out[i]) }
    }
    fn stage(&mut self, ui: &mut Ui, h: f32) {
        let (r, p) = ui.allocate_painter(vec2(ui.available_width(), h), Sense::hover()); let c = r.rect.center() + vec2(0.0, 4.0); let rad = (r.rect.width().min(r.rect.height()) * 0.5 - 34.0).max(60.0); let par = self.params(); let sp = par.output == Output::Speakers; let live = self.sh.running.load(SeqCst);
        // stars, and a black hole around the listener that brightens with the sound
        let mut z = 7u32; let mut rnd = || { z = z.wrapping_mul(1664525).wrapping_add(1013904223); (z >> 8) as f32 / 16777216.0 };
        for _ in 0..150 { let (x, y, b) = (rnd(), rnd(), rnd()); p.circle_filled(pos2(r.rect.left() + x * r.rect.width(), r.rect.top() + y * r.rect.height()), 0.4 + b * b, fade(TEXT, 0.12 + 0.4 * b * b)); }
        let e = if live { ((orbit_dsp::to_db(self.out[0].max(self.out[1])) + 40.0) / 40.0).clamp(0.0, 1.0) } else { 0.0 };
p.image(self.mark.id(), Rect::from_center_size(c, Vec2::splat(rad * (0.92 + 0.06 * e))), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::from_white_alpha((130.0 + 125.0 * e) as u8));
        for (i, k) in [1.0, 0.72, 0.44].iter().enumerate() { p.circle_stroke(c, rad * k, Stroke::new(1.0, fade(LINE, 1.0 - i as f32 * 0.25))); }
        // room size shows as a soft floor
        if !sp && par.spatial && par.room > 0.01 { p.circle_filled(c, rad * (0.5 + 0.5 * par.room_size), fade(COOL, 0.03 + 0.07 * par.room)); }
        let pos = positions(par.width); let idx = [0usize, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11];
        for (i, &(az, el)) in pos.iter().enumerate() { if !par.spatial && i > 1 { continue } let k = if el > 0.0 { 0.58 } else { 1.0 }; let a = (-az).to_radians(); let q = c + vec2(a.sin(), -a.cos()) * rad * k; let l = ((orbit_dsp::to_db(self.levels[idx[i]]) + 50.0) / 50.0).clamp(0.0, 1.0); let col = if el > 0.0 { COOL } else { HOT };
            if live && l > 0.02 { for s in 1..6 { p.circle_filled(q, 9.0 + l * 7.0 * s as f32, fade(col, 0.09 * l)); } } p.circle(q, if el > 0.0 { 6.0 } else { 9.0 }, col.lerp_to_gamma(RAISED, 1.0 - l * 0.9), Stroke::new(1.2, fade(col, 0.55 + 0.45 * l)));
            let n = ["Left", "Right", "Centre", "Back left", "Back right", "Side left", "Side right", "", "", "", ""][i]; if !n.is_empty() { let up = q.y < c.y - rad * 0.5; p.text(q + vec2(0.0, if up { -16.0 } else { 17.0 }), if up { Align2::CENTER_BOTTOM } else { Align2::CENTER_TOP }, n, FontId::proportional(12.0), DIM); } }
        // listener, seen from above
        p.circle(c, 21.0, RAISED, Stroke::new(1.5, TEXT)); p.add(Shape::convex_polygon(vec![c + vec2(-5.0, -20.0), c + vec2(0.0, -29.0), c + vec2(5.0, -20.0)], RAISED, Stroke::new(1.5, TEXT)));
        for s in [-1.0f32, 1.0] { let l = self.out[if s < 0.0 { 0 } else { 1 }].min(1.0); let e = Rect::from_center_size(c + vec2(s * 23.0, 0.0), vec2(8.0, 20.0)); p.rect_filled(e, 4.0, HOT.lerp_to_gamma(LINE, 1.0 - l)); }
        if self.demo > 0 && live { let a = -(f32::from_bits(self.sh.demo_angle.load(Relaxed))).to_radians(); let q = c + vec2(a.sin(), -a.cos()) * rad * 0.86; p.line_segment([c + vec2(a.sin(), -a.cos()) * 34.0, q], Stroke::new(1.0, fade(TEXT, 0.35))); p.circle_filled(q, 7.0, TEXT); }
    }
    fn spectrum(&mut self, ui: &mut Ui) {
        const N: usize = 2048; let (r, p) = ui.allocate_painter(vec2(ui.available_width(), 56.0), Sense::hover()); let pos = self.sh.scope_pos.load(Relaxed); let mut x: Vec<f32> = (0..N).map(|i| f32::from_bits(self.sh.scope[(pos + SCOPE - N + i) % SCOPE].load(Relaxed)) * (std::f32::consts::PI * i as f32 / N as f32).sin()).collect(); let f = RealFftPlanner::<f32>::new().plan_fft_forward(N); let mut o = f.make_output_vec(); let _ = f.process(&mut x, &mut o);
        let n = self.spec.len(); let w = r.rect.width() / n as f32; let live = self.sh.running.load(SeqCst);
        for i in 0..n { let e = |k: f32| 30.0 * 2f32.powf(k / n as f32 * 9.2); let (a, b) = ((e(i as f32) / 48000.0 * N as f32) as usize, (e(i as f32 + 1.0) / 48000.0 * N as f32).ceil() as usize); let m = o[a.min(1022)..b.clamp(a.min(1022) + 1, 1024)].iter().map(|c| c.norm()).fold(0.0, f32::max) / (N as f32 * 0.32); let v = ((orbit_dsp::to_db(m) + 72.0 + i as f32 * 0.35) / 72.0).clamp(0.0, 1.0); let v = if live { v } else { 0.0 }; self.spec[i] = if v > self.spec[i] { v } else { self.spec[i] * 0.86 + v * 0.14 };
            let h = (self.spec[i] * r.rect.height()).max(2.0); p.rect_filled(Rect::from_min_max(pos2(r.rect.left() + i as f32 * w + 1.0, r.rect.bottom() - h), pos2(r.rect.left() + (i + 1) as f32 * w - 1.0, r.rect.bottom())), 1.5, COOL.lerp_to_gamma(HOT, i as f32 / n as f32)); }
    }
    fn sound(&mut self, ui: &mut Ui) {
        let mut p = self.params(); let old = p.clone(); let hp = p.output == Output::Headphones; let m = self.s.mode;
        ui.heading(m.name()); ui.label(RichText::new(match m { Mode::Dynamic => "Listens to what is playing and adapts by itself. Good for everything.", Mode::Game => "Exact positions all around you, with the least delay.", Mode::Movie => "A big room, deep bass and clear dialogue.", Mode::Music => "A wide stage that keeps the song as it was mixed.", Mode::Voice => "Speech up front, everything else held back.", _ => "Yours to shape." }).color(DIM)); ui.add_space(4.0);
        match m {
            Mode::Dynamic => { let (v, live) = (self.sh.meters.lock().unwrap().voice, self.sh.running.load(SeqCst) && self.s.on); row(ui, "Hearing now", |ui| { ui.label(if !live { "Nothing yet" } else if v > 0.6 { "Speech: voices lifted" } else if v < 0.3 { "Music and effects: full stage" } else { "A mix of both" }); }) }
            Mode::Game => { flip(ui, "Performance mode", &mut p.low_latency, "Puts exact positions and low delay first. The smart equalizer is off while this is on."); ui.add_enabled_ui(!p.low_latency, |ui| tones(ui, &mut p.tone)); }
            Mode::Movie | Mode::Music => tones(ui, &mut p.tone),
            Mode::Voice => {}
            _ => { flip(ui, "Surround virtualizer", &mut p.spatial, "Places the sound around you"); let mut l = p.leveler > 0.0; flip(ui, "Volume leveler", &mut l, "Keeps quiet and loud parts at a similar level"); if l != (p.leveler > 0.0) { p.leveler = if l { 0.6 } else { 0.0 } } ui.label(RichText::new("Graphic equalizer").color(DIM)); bands(ui, &mut p.eq, 130.0) }
        }
        ui.add_space(4.0); if ui.button(format!("Reset {} to default", m.name())).clicked() { let (a, b, h) = (p.small_speakers, p.speaker_angle, p.head); p = Params::preset(m, p.output); p.small_speakers = a; p.speaker_angle = b; p.head = h }
        ui.separator();
        CollapsingHeader::new("More control").id_salt("more").default_open(std::env::var_os("ORBIT_SHOT_MORE").is_some()).show_unindented(ui, |ui| {
            if !m.custom() { flip(ui, "3D sound", &mut p.spatial, "Places the sound around you") }
            ui.add_enabled_ui(p.spatial, |ui| {
                pct(ui, "Depth", &mut p.depth, "How far the sound moves out of your head"); pct(ui, "Surround", &mut p.surround, "How much of the ambience goes beside and behind you"); pct(ui, "Height", &mut p.height, "Ambience above you, when a stereo track is spread out"); pct(ui, "Stage width", &mut p.width, "How far apart the front speakers stand");
                if hp { pct(ui, "Room", &mut p.room, "Wall reflections: more feels like real speakers, less is drier"); pct(ui, "Room size", &mut p.room_size, "From a small den to a small cinema") } else { row(ui, "Speaker angle", |ui| { ui.add(Slider::new(&mut p.speaker_angle, 5.0..=45.0).suffix("°").fixed_decimals(0)).on_hover_text("Angle from straight ahead to one speaker. A laptop is about 12°, a desk pair about 25 to 30°."); }); } });
            if m != Mode::Game { flip(ui, "Fast response", &mut p.low_latency, "Removes 21 ms of delay with a simpler stereo spread. The smart equalizer is off while this is on.") }
            if matches!(m, Mode::Dynamic | Mode::Voice) || m.custom() { ui.add_enabled_ui(!p.low_latency, |ui| tones(ui, &mut p.tone)); }
            if p.tone != Tone::Off && !p.low_latency { pct(ui, "Smart strength", &mut p.tone_amount, "How firmly the balance is steered") }
            dbs(ui, "Bass", &mut p.bass, -6.0, 12.0); pct(ui, "Bass harmonics", &mut p.bass_punch, "Lets small drivers suggest notes they cannot play"); dbs(ui, "Clarity", &mut p.clarity, -6.0, 8.0); dbs(ui, "Dialogue", &mut p.dialogue, 0.0, 9.0);
            pct(ui, "Leveler", &mut p.leveler, "Evens out quiet and loud programmes"); pct(ui, "Fullness", &mut p.boost, "Lifts quiet detail so the sound is bigger at the same peak level"); dbs(ui, "Output gain", &mut p.gain, -12.0, 9.0); flip(ui, "Night mode", &mut p.night, "Tames loud peaks and lifts quiet detail"); if !hp { flip(ui, "Laptop speakers", &mut p.small_speakers, "Removes bass the drivers cannot play and replaces it with harmonics") }
        });
        if p != old { self.set(p) }
    }
    fn eq(&mut self, ui: &mut Ui) {
        let mut p = self.params(); let old = p.clone(); ui.heading("Equalizer"); ui.label(RichText::new(format!("Saved with {}", self.s.mode.name())).color(DIM));
        bands(ui, &mut p.eq, 210.0);
        ui.horizontal_wrapped(|ui| { for (n, v) in [("Flat", [0.0; 10]), ("Punch", [4.0, 5.0, 3.0, 0.0, -1.5, 0.0, 1.0, 2.0, 2.0, 1.0]), ("Vocal", [-3.0, -2.0, -1.0, 0.0, 2.0, 3.0, 3.0, 2.0, 0.0, 0.0]), ("Footsteps", [-6.0, -5.0, -2.0, 1.0, 1.0, 2.0, 5.0, 5.0, 2.0, 0.0]), ("Late night", [-4.0, -3.0, -1.0, 0.0, 1.0, 1.0, 1.0, 0.0, -2.0, -3.0])] { if ui.button(n).clicked() { p.eq = v } } });
        if p != old { self.set(p) }
        ui.separator(); ui.label("Smart equalizer right now"); let g = self.sh.meters.lock().unwrap().smart; let (r, q) = ui.allocate_painter(vec2(ui.available_width(), 60.0), Sense::hover()); let y = r.rect.center().y; q.hline(r.rect.x_range(), y, Stroke::new(1.0, LINE)); let w = r.rect.width() / 10.0; for i in 0..10 { let x = r.rect.left() + (i as f32 + 0.5) * w; q.rect_filled(Rect::from_two_pos(pos2(x - 6.0, y), pos2(x + 6.0, y - g[i] * 4.5 - if g[i] >= 0.0 { 1.0 } else { -1.0 })), 2.0, if g[i] >= 0.0 { HOT } else { COOL }); }
    }
    fn fit(&mut self, ui: &mut Ui) {
        if self.kind() == Output::Speakers { ui.heading("Speakers selected"); ui.label("Headphone correction and hearing tune apply when the output is set to headphones. You can change that under Devices."); return }
        let mut pr = self.prof().clone(); let mut ch = false; ui.heading("Headphone correction"); ui.label(RichText::new(format!("{} measured curves from the AutoEq project", self.db.len())).color(DIM));
        if let Some(h) = pr.headphone.clone() { ui.label(RichText::new(&h).color(HOT)); ui.horizontal(|ui| { if ui.button("Remove").clicked() { pr.headphone = None; ch = true } }); let o = pr.correction; pct(ui, "Strength", &mut pr.correction, "100% follows the measured target fully"); ch |= o != pr.correction }
        ui.add(TextEdit::singleline(&mut self.query).hint_text("Search your headphones, e.g. Sony WH-1000XM4").desired_width(f32::INFINITY));
        let hits: Vec<String> = headphones::search(&self.db, &self.query, 30).iter().map(|e| e.id()).collect(); if !self.query.trim().is_empty() { if hits.is_empty() { ui.label("No curve for that name. Try the brand and number only."); } ScrollArea::vertical().max_height(170.0).id_salt("hits").show(ui, |ui| { for h in hits { if ui.add(Button::selectable(pr.headphone.as_ref() == Some(&h), &h).wrap()).clicked() { pr.headphone = Some(h); self.query.clear(); ch = true } } }); }
        ui.separator(); ui.heading("Head size"); ui.label(RichText::new("Play the circling demo and pick the value where it moves smoothly and stays outside your head.").color(DIM)); let mut p = self.params(); let old = p.head; row(ui, "Head size", |ui| { ui.add(Slider::new(&mut p.head, 0.88..=1.12).custom_formatter(|v, _| format!("{:.0}%", v * 100.0))); });
        if p.head != old { for q in &mut self.s.headphones { q.head = p.head } self.push() }
        ui.separator(); ui.heading("Hearing tune"); let mut stop = false;
        if let Some(h) = &mut self.hear { ui.label(format!("{} ear, {} Hz. Lower the slider until you can only just hear the tone.", ["Left", "Right"][h.ear], HEAR_FREQS[h.f])); let v = &mut h.lvl[h.ear][h.f]; ui.spacing_mut().slider_width = 240.0; ui.add(Slider::new(v, -100.0..=-20.0).show_value(false)); *self.sh.tone.lock().unwrap() = (h.ear, HEAR_FREQS[h.f], orbit_dsp::db(*v));
            ui.horizontal(|ui| { if ui.button("Next").clicked() { h.f += 1; if h.f == 7 { h.f = 0; h.ear += 1 } if h.ear == 2 { pr.hearing = Some(tune(&h.lvl)); pr.hearing_on = true; ch = true; stop = true } } if ui.button("Cancel").clicked() { stop = true } ui.label(RichText::new(format!("{} of 14", h.ear * 7 + h.f + 1)).color(DIM)) }); }
        else { ui.label(RichText::new("Fourteen quiet tones, about two minutes. It adjusts each ear to what you hear. It is not a medical test.").color(DIM)); ui.horizontal(|ui| { if ui.button(if pr.hearing.is_some() { "Do it again" } else { "Start" }).clicked() { self.hear = Some(Hear { ear: 0, f: 0, lvl: [[-45.0; 7]; 2] }); if self.demo > 0 { self.set_demo(0) } if !self.sh.running.load(SeqCst) { self.start(false) } } if pr.hearing.is_some() { ch |= ui.checkbox(&mut pr.hearing_on, "Use it").changed() } }); }
        if stop { self.hear = None; *self.sh.tone.lock().unwrap() = (0, 0.0, 0.0); if !self.s.on { let _ = self.tx.send(Cmd::Stop); } }
        if ch { *self.prof() = pr; self.push_corr() }
    }
    fn devs(&mut self, ui: &mut Ui) {
        let d = self.devices(); let (o, s) = (self.out_dev(), self.src_dev()); let mut re = false; ui.heading("Listen on"); if ui.add(Button::selectable(self.s.out.is_none(), "Automatic: headphones when connected, else speakers").wrap()).clicked() { self.s.out = None; re = true }
        for x in d.iter().filter(|x| !x.virt) { if ui.add(Button::selectable(self.s.out.as_ref() == Some(&x.id), if o.as_ref().is_some_and(|o| o.id == x.id) { format!("{} (in use)", x.name) } else { x.name.clone() }).wrap()).clicked() { self.s.out = Some(x.id.clone()); re = true } }
        let mut k = self.kind(); let old = k; row(ui, "This is", |ui| { for (t, n) in [(Output::Headphones, "Headphones"), (Output::Speakers, "Speakers")] { if ui.add(Button::selectable(k == t, n)).clicked() { k = t } } }); if k != old { self.prof().kind = k; self.push(); self.push_corr() }
        ui.separator(); ui.heading("Windows plays into"); ui.label(RichText::new("Orbit makes this the default output, keeps it silent, and sends the improved sound to your device. Everything goes back when you turn Orbit off.").color(DIM));
        for x in d.iter().filter(|x| o.as_ref().is_none_or(|o| o.id != x.id)) { let t = if x.virt { format!("{} (virtual, best choice)", x.name) } else { x.name.clone() }; if ui.add(Button::selectable(s.as_ref().is_some_and(|s| s.id == x.id), t).wrap()).clicked() { self.s.src = Some(x.id.clone()); re = true } }
        if s.is_none() { ui.label(RichText::new("No second output found. Plug in a monitor with sound or another device, or install a virtual cable.").color(HOT)); }
        ui.separator(); let ch = self.sh.channels.load(Relaxed); if self.sh.running.load(SeqCst) { let l = self.sh.latency.load(Relaxed) as f32 / 48.0; ui.label(format!("Delay about {l:.0} ms, plus your device's own. Processor {:.0}% of the time available. {} dropouts. Windows reports {:.0} ms for this device.", f32::from_bits(self.sh.load.load(Relaxed)) * 100.0, self.sh.drops.load(Relaxed), f32::from_bits(self.sh.lag.load(Relaxed)))); if self.s.on { ui.label(format!("Receiving {} channels{}.", ch, if ch > 2 && self.sh.meters.lock().unwrap().surround_input { ", real surround" } else { "" })); } }
        ui.label(RichText::new("Turn off Dolby Atmos, Windows Sonic and other spatial sound for these devices, or the effect is applied twice.").color(DIM)); if ui.button("Open Windows sound settings").clicked() { let _ = std::process::Command::new("explorer.exe").arg("ms-settings:sound").spawn(); }
        ui.separator(); ui.heading("Orbit itself"); let was = self.auto; ui.checkbox(&mut self.auto, "Start with Windows"); if was != self.auto && !crate::win::set_autostart(self.auto) { self.auto = was } if ui.checkbox(&mut self.s.tray, "Keep running when the window is closed").changed() { self.dirty = Some(Instant::now()) }
        ui.separator(); ui.heading("Mode for each app"); ui.checkbox(&mut self.s.auto_mode, "Switch mode by app"); ui.label(RichText::new("Spotify gets Music, Netflix gets Movie, Roblox, GTA V and other games get Game, YouTube and Shorts get Dynamic. Your own choices win.").color(DIM)); let f = self.sh.foreground.lock().unwrap().0.clone(); if !f.is_empty() { let m = self.s.mode; if ui.button(format!("Always use {} for {f}", m.name())).clicked() { self.s.apps.insert(f, m); self.dirty = Some(Instant::now()) } }
        let mut del = None; let apps: HashMap<String, Mode> = self.s.apps.clone(); for (a, m) in &apps { ui.horizontal(|ui| { ui.label(format!("{a}: {}", m.name())); if ui.small_button("Remove").clicked() { del = Some(a.clone()) } }); } if let Some(a) = del { self.s.apps.remove(&a); self.dirty = Some(Instant::now()) }
        if re { self.dirty = Some(Instant::now()); if self.s.on { self.start(true) } else { self.push() } }
    }
}
/// Half the difference between this ear and a typical ear, kept within safe limits.
fn tune(l: &[[f32; 7]; 2]) -> [[f32; 7]; 2] { let typ = [12.0, 5.0, 0.0, 0.0, 3.0, 11.0, 15.0]; let d = l.map(|e| std::array::from_fn::<f32, 7, _>(|i| e[i] - typ[i])); let mean = d.iter().flatten().sum::<f32>() / 14.0; d.map(|e| e.map(|x| ((x - mean) * 0.45).clamp(-4.0, 8.0))) }
fn row(ui: &mut Ui, n: &str, f: impl FnOnce(&mut Ui)) { ui.horizontal(|ui| { let (r, _) = ui.allocate_exact_size(vec2(98.0, 24.0), Sense::hover()); ui.painter().text(r.left_center(), Align2::LEFT_CENTER, n, FontId::proportional(14.0), DIM); ui.spacing_mut().item_spacing.x = 5.0; ui.spacing_mut().button_padding.x = 6.0; f(ui) }); }
fn pct(ui: &mut Ui, n: &str, v: &mut f32, tip: &str) { row(ui, n, |ui| { ui.add(Slider::new(v, 0.0..=1.0).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)).custom_parser(|s| s.trim_end_matches('%').parse::<f64>().ok().map(|v| v / 100.0))).on_hover_text(tip); }) }
fn flip(ui: &mut Ui, n: &str, v: &mut bool, tip: &str) { ui.horizontal(|ui| { ui.label(n).on_hover_text(tip); ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.add_space(10.0); switch(ui, v).on_hover_text(tip) }) }); }
fn tones(ui: &mut Ui, v: &mut Tone) { ui.label(RichText::new("Smart equalizer").color(DIM)); ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 5.0; for (t, n) in [(Tone::Detailed, "Detailed"), (Tone::Balanced, "Balanced"), (Tone::Warm, "Warm"), (Tone::Off, "Off")] { if ui.add(Button::selectable(*v == t, n).min_size(vec2(0.0, 28.0))).clicked() { *v = t } } }); }
fn bands(ui: &mut Ui, eq: &mut [f32; 10], h: f32) { ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 0.0; let w = ui.available_width() / 10.0; for (i, v) in eq.iter_mut().enumerate() { ui.vertical(|ui| { ui.set_width(w); ui.vertical_centered(|ui| { ui.spacing_mut().slider_width = h; ui.label(RichText::new(format!("{v:+.0}")).small().color(DIM)); ui.add(Slider::new(v, -12.0..=12.0).vertical().show_value(false).trailing_fill(false)); ui.label(RichText::new(["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"][i]).small()); }); }); } }); }
fn dbs(ui: &mut Ui, n: &str, v: &mut f32, a: f32, b: f32) { row(ui, n, |ui| { ui.add(Slider::new(v, a..=b).fixed_decimals(1).suffix(" dB")); }) }
fn switch(ui: &mut Ui, on: &mut bool) -> Response { let (r, mut re) = ui.allocate_exact_size(vec2(46.0, 26.0), Sense::click()); if re.clicked() { *on = !*on; re.mark_changed() } let t = ui.ctx().animate_bool(re.id, *on); ui.painter().rect_filled(r, 13.0, HOT.lerp_to_gamma(RAISED, 1.0 - t)); ui.painter().circle_filled(pos2(r.left() + 13.0 + 20.0 * t, r.center().y), 9.0, TEXT); if re.has_focus() { ui.painter().rect_stroke(r.expand(2.0), 14.0, Stroke::new(1.5, COOL), StrokeKind::Outside); } let v = *on; re.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, v, "on or off")); re }
impl eframe::App for App {
    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) { self.tick(); self.ticks = self.ticks.saturating_add(1);
        // the window toolkit shows the window after its first frame, so a start in the tray has to hide it again
        if self.hidden && self.ticks < 8 { ctx.send_viewport_cmd(ViewportCommand::Visible(false)) }
        while let Some(m) = if self.sh.show.swap(false, SeqCst) { Some(0) } else { self.tray_rx.try_recv().ok() } { match m { 0 => { self.hidden = false; ctx.send_viewport_cmd(ViewportCommand::Visible(true)); ctx.send_viewport_cmd(ViewportCommand::Minimized(false)); ctx.send_viewport_cmd(ViewportCommand::Focus) } 1 => { let on = !self.s.on; self.set_on(on) } _ => { self.quit = true; ctx.send_viewport_cmd(ViewportCommand::Close) } } }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit && self.s.tray && self.tray.is_some() && self.shot.is_none() { ctx.send_viewport_cmd(ViewportCommand::CancelClose); ctx.send_viewport_cmd(ViewportCommand::Visible(false)); self.hidden = true; self.ticks = 0; if self.demo > 0 { self.set_demo(0) } self.s.save() } ctx.request_repaint_after(Duration::from_millis(if self.hidden || ctx.input(|i| i.viewport().minimized.unwrap_or(false)) { 500 } else { 33 })) }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone(); let running = self.sh.running.load(SeqCst); let err = self.sh.error.lock().unwrap().clone();
        Panel::top("top").exact_size(58.0).show_separator_line(false).show(ui, |ui| { ui.horizontal_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover()); ui.painter().image(self.mark.id(), r.expand(5.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE); ui.label(RichText::new("Orbit").size(23.0));
            let dev = self.out_dev().map(|d| d.name).unwrap_or("no sound device".into()); let dbl = running && self.s.on && self.sh.spatial_on.load(Relaxed); let st = if !err.is_empty() { err.clone() } else if dbl { "Windows spatial sound is also on, so 3D is applied twice. Turn it off:".into() } else if running && self.s.on { format!("Playing on {dev}") } else if self.s.on { "Starting".into() } else { format!("Off. Ready for {dev}") }; ui.add(Label::new(RichText::new(st).color(if err.is_empty() && !dbl { DIM } else { HOT })).truncate()); if dbl && ui.button("Open settings").clicked() { let _ = std::process::Command::new("explorer.exe").arg("ms-settings:sound").spawn(); }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| { let mut on = self.s.on; if switch(ui, &mut on).changed() { self.set_on(on) } ui.label(if on { "On" } else { "Off" }); ui.add_space(10.0);
                let b = ui.add_enabled(running, Button::new(if self.latched { "Original sound" } else { "Compare" }).selected(self.compare).min_size(vec2(110.0, 32.0))).on_hover_text("Hold to hear the original at the same loudness. Double-click to keep it."); if b.double_clicked() { self.latched = !self.latched } else if b.clicked() && self.latched { self.latched = false } let c = self.latched || b.is_pointer_button_down_on(); if c != self.compare { self.compare = c; let _ = self.tx.send(Cmd::Update(Update { bypass: Some(c), ..Default::default() })); } }) }) });
        Panel::left("modes").exact_size(150.0).show_separator_line(false).show(ui, |ui| { ui.add_space(4.0); for m in Mode::ALL { if m == Mode::Custom1 { ui.add_space(10.0); } let sel = self.s.mode == m; let (r, re) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click()); let p = ui.painter(); if sel || re.hovered() || re.has_focus() { p.rect_filled(r, 8.0, if sel { RAISED } else { PANEL }); } if sel { p.circle_filled(pos2(r.left() + 14.0, r.center().y), 4.0, HOT); } p.text(pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, m.name(), FontId::proportional(16.0), if sel { TEXT } else { DIM }); re.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, sel, m.name())); if re.clicked() { self.mode(m) } } });
        Panel::right("side").exact_size(372.0).show_separator_line(false).frame(Frame::new().fill(PANEL).inner_margin(Margin::same(16))).show(ui, |ui| { ui.horizontal(|ui| { ui.spacing_mut().item_spacing.x = 4.0; for (t, n) in [(Tab::Sound, "Sound"), (Tab::Eq, "Equalizer"), (Tab::Fit, "Fit to you"), (Tab::Devices, "Devices")] { if ui.add(Button::selectable(self.tab == t, n).min_size(vec2(0.0, 30.0))).clicked() { self.tab = t } } }); ui.add_space(6.0);
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| { ui.set_width(330.0); match self.tab { Tab::Sound => self.sound(ui), Tab::Eq => self.eq(ui), Tab::Fit => self.fit(ui), Tab::Devices => self.devs(ui) } }); });
        CentralPanel::default().show(ui, |ui| { let h = ui.available_height() - 122.0; self.stage(ui, h.max(200.0)); self.spectrum(ui); ui.add_space(4.0); ui.horizontal(|ui| { for (k, n) in [(1u32, "Circling demo"), (2, "Speaker check")] { let on = self.demo == k; if ui.add(Button::new(if on { "Stop demo" } else { n }).selected(on).min_size(vec2(120.0, 32.0))).clicked() { self.set_demo(if on { 0 } else { k }) } } }); });
        if let Some((path, n)) = &mut self.shot { *n += 1; if *n == 45 { let (path, c) = (path.clone(), ctx.clone()); ctx.request_screenshot(move |im| { let mut o = format!("P6 {} {} 255\n", im.resolution()[0], im.resolution()[1]).into_bytes(); for p in im.pixels().iter() { o.extend([p.r(), p.g(), p.b()]) } let _ = std::fs::write(path, o); c.send_viewport_cmd(ViewportCommand::Close) }) } }
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) { if self.shot.is_none() { self.s.save() } let (t, r) = mpsc::channel(); let _ = self.tx.send(Cmd::Quit(t)); let _ = r.recv_timeout(Duration::from_secs(4)); }
}
