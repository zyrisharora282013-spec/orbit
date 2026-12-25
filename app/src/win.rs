//! Windows side: devices, default-device switching, volume keys, and the audio thread.
use crate::shared::*;
use orbit_dsp::{engine::*, stream::*, tone::LOOK};
use std::{collections::VecDeque, sync::{atomic::Ordering::*, mpsc, Arc}, time::{Duration, Instant}};
use wasapi::*;
use windows::{core::{Interface, GUID, HRESULT, PCWSTR, PWSTR}, Win32::{Foundation::*, Media::Audio::{Endpoints::IAudioEndpointVolume, IMMDevice}, System::{Com::{CoCreateInstance, CLSCTX_ALL}, Threading::*}, UI::WindowsAndMessaging::{AllowSetForegroundWindow, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, ASFW_ANY}}};
type R<T> = Result<T, String>;
fn e<E: std::fmt::Display>(what: &'static str) -> impl Fn(E) -> String { move |x| format!("{what}: {x}") }
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
/// The same call the Windows sound settings make when you pick a default device.
pub fn set_default(id: &str) -> R<()> {
    if std::env::var_os("ORBIT_KEEP_DEFAULT").is_some() { return Ok(()) } // for tests
    const CLS: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9); const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    unsafe {
        let u: windows::core::IUnknown = CoCreateInstance(&CLS, None, CLSCTX_ALL).map_err(e("policy"))?; let mut p = std::ptr::null_mut(); u.query(&IID, &mut p).ok().map_err(e("policy"))?;
        let vt = *(p as *const *const usize); let f: unsafe extern "system" fn(*mut core::ffi::c_void, PCWSTR, i32) -> HRESULT = std::mem::transmute(*vt.add(13)); let rel: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 = std::mem::transmute(*vt.add(2));
        let w = wide(id); let mut r = Ok(()); for role in [0, 1] { if let Err(x) = f(p, PCWSTR(w.as_ptr()), role).ok() { r = Err(format!("could not change the default device: {x}")) } } rel(p); r
    }
}
fn device(id: &str) -> R<Device> { DeviceEnumerator::new().and_then(|d| d.get_device(id)).map_err(e("device")) }
fn volume(d: &Device) -> R<IAudioEndpointVolume> { let m: &IMMDevice = d.as_immdevice(); unsafe { m.Activate(CLSCTX_ALL, None).map_err(e("volume")) } }
/// Self-test: play a quiet tone into a device the way any other program would.
pub fn test_tone(id: String, stop: Arc<std::sync::atomic::AtomicBool>) -> R<()> {
    let _ = initialize_mta(); let d = device(&id)?; let mut c = d.get_iaudioclient().map_err(e("tone"))?; let f = WaveFormat::new(32, 32, SampleType::Float, 48000, 2, None); c.initialize_client(&f, Direction::Render, StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 1_000_000 }, None).map_err(e("tone"))?; let r = c.get_audiorenderclient().map_err(e("tone"))?; let n = c.get_buffer_size().map_err(e("tone"))?; let mut ph = 0f32; let mut on = false;
    while !stop.load(Relaxed) { let k = n - c.get_current_padding().map_err(e("tone"))?; let mut b = vec![]; for _ in 0..k { ph = (ph + 1000.0 / 48000.0).fract(); let s = 0.1 * (ph * std::f32::consts::TAU).sin(); b.extend_from_slice(&s.to_le_bytes()); b.extend_from_slice(&0f32.to_le_bytes()) } if k > 0 { r.write_to_device(&b, None).map_err(e("tone"))? } if !on { c.start_stream().map_err(e("tone"))?; on = true } std::thread::sleep(Duration::from_millis(20)) } let _ = c.stop_stream(); Ok(())
}
pub fn test_volume(id: &str, v: f32, mute: bool) { let _ = initialize_mta(); if let Ok(x) = device(id).and_then(|d| volume(&d)) { unsafe { let _ = x.SetMasterVolumeLevelScalar(v, std::ptr::null()); let _ = x.SetMute(mute, std::ptr::null()); } } }
/// True when Windows applies its own spatial sound (Dolby Atmos, Windows Sonic, DTS) to this device.
pub fn spatial(id: &str) -> bool { use windows::Win32::Media::Audio::ISpatialAudioClient; device(id).ok().and_then(|d| unsafe { let m: &IMMDevice = d.as_immdevice(); let c: ISpatialAudioClient = m.Activate(CLSCTX_ALL, None).ok()?; c.GetMaxDynamicObjectCount().ok() }).is_some_and(|n| n > 0) }
pub fn set_volume(id: &str, x: f32) { if let Ok(v) = device(id).and_then(|d| volume(&d)) { unsafe { let _ = v.SetMasterVolumeLevelScalar(x, std::ptr::null()); } } }
pub fn get_volume(id: &str) -> Option<f32> { let _ = initialize_mta(); device(id).and_then(|d| volume(&d)).ok().and_then(|v| unsafe { v.GetMasterVolumeLevelScalar().ok() }) }
/// Gain that brings captured sound back to full level.
fn undo(v: &IAudioEndpointVolume) -> f32 { unsafe { let hw = v.QueryHardwareSupport().unwrap_or(0) & 1 != 0; if hw || v.GetMute().map(|b| b.as_bool()).unwrap_or(false) { 1.0 } else { orbit_dsp::db(-v.GetMasterVolumeLevel().unwrap_or(0.0).clamp(-60.0, 0.0)) } } }
fn is_virtual(n: &str) -> bool { let n = n.to_lowercase(); ["cable", "virtual", "vb-audio", "voicemeeter", "steam streaming speakers"].iter().any(|k| n.contains(k)) }
fn list() -> R<Vec<DeviceInfo>> {
    let en = DeviceEnumerator::new().map_err(e("devices"))?; let def = en.get_default_device(Direction::Render).ok().and_then(|d| d.get_id().ok()); let c = en.get_device_collection(Direction::Render).map_err(e("devices"))?; let mut v = vec![];
    for i in 0..c.get_nbr_devices().map_err(e("devices"))? { let Ok(d) = c.get_device_at_index(i) else { continue }; let (Ok(id), Ok(name)) = (d.get_id(), d.get_friendlyname()) else { continue };
        if name.to_lowercase().contains("steam streaming microphone") || name.to_lowercase().contains("hands-free") { continue }
        let f = d.get_iaudioclient().and_then(|c| c.get_mixformat()).ok(); v.push(DeviceInfo { virt: is_virtual(&name), default: Some(&id) == def.as_ref(), channels: f.as_ref().map(|f| f.get_nchannels()).unwrap_or(2), rate: f.as_ref().map(|f| f.get_samplespersec()).unwrap_or(48000), id, name }) } Ok(v)
}
#[derive(serde::Serialize, serde::Deserialize, Clone)] struct Restore { default: String, source: String, mute: bool, vol: f32 }
fn restore_path() -> std::path::PathBuf { data_dir().join("restore.json") }
/// Put Windows back the way it was. Safe to call twice.
pub fn restore() {
    let _ = initialize_mta(); let Ok(t) = std::fs::read_to_string(restore_path()) else { return }; let Ok(r) = serde_json::from_str::<Restore>(&t) else { return };
    // only touch the default if it is still the one Orbit set
    let cur = DeviceEnumerator::new().and_then(|d| d.get_default_device(Direction::Render)).and_then(|d| d.get_id()).unwrap_or_default(); if cur == r.source && set_default(&r.default).is_err() | device(&r.default).map(|d| !matches!(d.get_state(), Ok(DeviceState::Active))).unwrap_or(true) {
        // the old device is gone (headphones switched off): any real output is better than silence
        if let Some(d) = list().ok().and_then(|l| l.into_iter().filter(|d| !d.virt && d.id != r.source).min_by_key(|d| rank(&d.name))) { let _ = set_default(&d.id); } }
    if let Ok(v) = device(&r.source).and_then(|d| volume(&d)) { unsafe { let _ = v.SetMasterVolumeLevelScalar(r.vol, std::ptr::null()); let _ = v.SetMute(r.mute, std::ptr::null()); } }
    let _ = std::fs::remove_file(restore_path());
}
/// Runs as a second tiny process: if Orbit crashes or is killed, sound goes back to normal.
pub fn guard(pid: u32) { unsafe { if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) { WaitForSingleObject(h, INFINITE); let _ = CloseHandle(h); } } restore() }
/// Program in front: exe name, full path, window title.
fn foreground() -> Option<(String, String, String)> { unsafe { let w = GetForegroundWindow(); let mut pid = 0; GetWindowThreadProcessId(w, Some(&mut pid)); if pid == std::process::id() { return None } let mut t = [0u16; 300]; let tn = GetWindowTextW(w, &mut t).max(0) as usize; let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?; let mut b = [0u16; 1024]; let mut n = 1024; let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n); let _ = CloseHandle(h); r.ok()?; let p = String::from_utf16_lossy(&b[..n as usize]); Some((p.rsplit('\\').next()?.to_lowercase(), p.clone(), String::from_utf16_lossy(&t[..tn]))) } }
/// True when this is the only Orbit window; otherwise the running one is brought forward.
pub fn single() -> bool { unsafe { let n = wide("Local\\OrbitAudioApp"); let h = CreateMutexW(None, false, PCWSTR(n.as_ptr())); if h.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS { std::mem::forget(h); return true } raise(); false } }
/// Asks the running Orbit to show itself. It has to do that on its own, or its window toolkit loses track of what is visible.
fn show_event() -> Option<HANDLE> { let n = wide("Local\\OrbitAudioAppShow"); unsafe { CreateEventW(None, false, false, PCWSTR(n.as_ptr())).ok() } }
pub fn raise() { unsafe { let _ = AllowSetForegroundWindow(ASFW_ANY); if let Some(h) = show_event() { let _ = SetEvent(h); } } }
fn reg(a: &[&str]) -> bool { use std::os::windows::process::CommandExt; std::process::Command::new("reg.exe").args(a).creation_flags(0x08000000).output().is_ok_and(|o| o.status.success()) }
const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
pub fn autostart() -> bool { reg(&["query", RUN, "/v", "Orbit"]) }
pub fn set_autostart(on: bool) -> bool { if on { let Ok(x) = std::env::current_exe() else { return false }; reg(&["add", RUN, "/v", "Orbit", "/t", "REG_SZ", "/d", &format!("\"{}\" --tray", x.display()), "/f"]) } else { reg(&["delete", RUN, "/v", "Orbit", "/f"]) } }
struct Running { stop: Arc<std::sync::atomic::AtomicBool>, th: Option<std::thread::JoinHandle<R<()>>>, tx: mpsc::Sender<Update>, src: Option<(String, IAudioEndpointVolume, bool)>, user_mute: bool, out: String, out_vol: Option<IAudioEndpointVolume>, level: f32 }
impl Running { fn stop(mut self) -> Option<String> { self.stop.store(true, SeqCst); self.th.take().and_then(|t| t.join().unwrap_or_else(|_| Err("the audio thread stopped unexpectedly".into())).err()) } }
/// Owns every Windows handle; the window only sends commands and reads `Shared`.
pub fn manager(rx: mpsc::Receiver<Cmd>, sh: Arc<Shared>) {
    let _ = initialize_mta(); restore(); let mut run: Option<Running> = None; let mut last = Instant::now() - Duration::from_secs(9); let show = show_event();
    loop {
        let cmd = rx.recv_timeout(Duration::from_millis(40));
        if show.is_some_and(|h| unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0) { sh.show.store(true, SeqCst) }
        match cmd {
            Ok(Cmd::Start { out, src, engine }) => { if let Some(r) = run.take() { r.stop(); } restore(); sh.error.lock().unwrap().clear();
                match start(out, src, engine, sh.clone()) { Ok(r) => { run = Some(r); sh.running.store(true, SeqCst) } Err(x) => { *sh.error.lock().unwrap() = x; sh.running.store(false, SeqCst); restore() } } }
            Ok(Cmd::Stop) => { if let Some(r) = run.take() { r.stop(); } restore(); sh.running.store(false, SeqCst) }
            Ok(Cmd::Update(u)) => { if let Some(r) = &run { let _ = r.tx.send(u); } }
            Ok(Cmd::Quit(done)) => { if let Some(r) = run.take() { r.stop(); } restore(); let _ = done.send(()); return }
            Err(mpsc::RecvTimeoutError::Disconnected) => { restore(); return }
            Err(_) => {}
        }
        if run.as_ref().is_some_and(|r| r.th.as_ref().is_some_and(|t| t.is_finished())) { let x = run.take().unwrap().stop(); restore(); sh.running.store(false, SeqCst); *sh.error.lock().unwrap() = x.unwrap_or("the sound device went away".into()) }
        if let Some(r) = &mut run { if let Some((_, v, virt)) = &r.src { unsafe {
            // the Windows volume belongs to the silent device, so it is linked to the real one in both directions
            // without hardware volume, what is captured is already turned down by the silent device (but not by its mute), so that is undone
            sh.undo.store(undo(v).to_bits(), Relaxed);
            let now = v.GetMasterVolumeLevelScalar().unwrap_or(r.level); let turned = (now - r.level).abs() > 0.004;
            if turned { r.level = now; if let Some(o) = &r.out_vol { let _ = o.SetMasterVolumeLevelScalar(now, std::ptr::null()); } }
            else if let Some(o) = &r.out_vol { let x = o.GetMasterVolumeLevelScalar().unwrap_or(r.level); if (x - r.level).abs() > 0.004 { r.level = x; let _ = v.SetMasterVolumeLevelScalar(x, std::ptr::null()); } }
            let m = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            // a real source has to stay silent, so the mute key is read as a request and the mute is put back; turning the volume also unmutes
            let mute = if *virt { m } else { if !m { r.user_mute = !turned && !r.user_mute; let _ = v.SetMute(true, std::ptr::null()); } r.user_mute };
            sh.volume.store(if mute { 0f32 } else { 1.0 }.to_bits(), Relaxed) } } }
        if last.elapsed() > Duration::from_millis(1000) { last = Instant::now(); if let Ok(v) = list() {
            // someone chose another output in Windows, or headphones took over when they connected: follow that choice
            if let Some((src, _, _)) = run.as_ref().and_then(|r| r.src.as_ref()) { if let Some(d) = v.iter().find(|d| d.default && !d.virt && d.id != *src) { if std::env::var_os("ORBIT_KEEP_DEFAULT").is_none() { *sh.picked.lock().unwrap() = Some(d.id.clone()) } } }
            *sh.devices.lock().unwrap() = v } if let Some(r) = &run { sh.spatial_on.store(spatial(&r.out), Relaxed) } if let Some(f) = foreground() { *sh.foreground.lock().unwrap() = f } }
    }
}
fn start(out: String, src: Option<String>, engine: Box<Engine>, sh: Arc<Shared>) -> R<Running> {
    let mut s = None; let out_vol = device(&out).and_then(|d| volume(&d)).ok(); let level = out_vol.as_ref().and_then(|v| unsafe { v.GetMasterVolumeLevelScalar().ok() }).unwrap_or(1.0); let oid = out.clone(); sh.spatial_on.store(spatial(&out), Relaxed);
    if let Some(id) = &src { if *id == out { return Err("pick two different devices".into()) }
        let d = device(id)?; let v = volume(&d)?; let virt = is_virtual(&d.get_friendlyname().unwrap_or_default());
        let def = DeviceEnumerator::new().and_then(|x| x.get_default_device(Direction::Render)).and_then(|x| x.get_id()).unwrap_or(out.clone()); let def = if def == *id { out.clone() } else { def };
        let r = unsafe { Restore { default: def, source: id.clone(), mute: v.GetMute().map(|b| b.as_bool()).unwrap_or(false), vol: v.GetMasterVolumeLevelScalar().unwrap_or(1.0) } };
        std::fs::write(restore_path(), serde_json::to_string(&r).unwrap()).map_err(e("could not save the restore point"))?;
        // one guard for the life of this process, however often the output changes
        static GUARD: std::sync::Once = std::sync::Once::new(); GUARD.call_once(|| if let Ok(exe) = std::env::current_exe() { let _ = std::process::Command::new(exe).args(["--guard", &std::process::id().to_string()]).spawn(); });
        unsafe { v.SetMute(!virt, std::ptr::null()).map_err(e("mute"))?; let _ = v.SetMasterVolumeLevelScalar(level, std::ptr::null()); } sh.undo.store(undo(&v).to_bits(), Relaxed); set_default(id)?; s = Some((id.clone(), v, virt)) }
    sh.volume.store(1f32.to_bits(), Relaxed); let stop = Arc::new(std::sync::atomic::AtomicBool::new(false)); let (tx, rx) = mpsc::channel(); let st = stop.clone();
    let th = std::thread::Builder::new().name("orbit-audio".into()).spawn(move || { let _ = initialize_mta(); audio(out, src, engine, sh, st, rx) }).map_err(e("thread"))?;
    Ok(Running { stop, th: Some(th), tx, src: s, user_mute: false, out: oid, out_vol, level })
}
fn floats(q: &mut VecDeque<u8>, out: &mut Vec<f32>) { out.clear(); let (a, b) = q.as_slices(); if b.is_empty() && a.len() % 4 == 0 { out.extend(a.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()))) } else { let v = q.make_contiguous(); out.extend(v.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()))) } q.clear() }
fn audio(out: String, src: Option<String>, mut eng: Box<Engine>, sh: Arc<Shared>, stop: Arc<std::sync::atomic::AtomicBool>, rx: mpsc::Receiver<Update>) -> R<()> {
    let od = device(&out)?; let mut oc = od.get_iaudioclient().map_err(e("output"))?; let of = WaveFormat::new(32, 32, SampleType::Float, 48000, 2, None); let (per, _) = oc.get_device_period().map_err(e("output"))?;
    oc.initialize_client(&of, Direction::Render, StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: per * 2 }, None).map_err(e("output"))?; let ev = oc.set_get_eventhandle().map_err(e("output"))?; let rc = oc.get_audiorenderclient().map_err(e("output"))?; let clk = oc.get_audioclock().ok(); let freq = clk.as_ref().and_then(|c| c.get_frequency().ok()).unwrap_or(1).max(1); let mut sent = 0u64; let mut lagk = 0u32; let bufn = oc.get_buffer_size().map_err(e("output"))? as usize;
    // capture what Windows plays to the source device; a silent stream there keeps its clock running
    struct Cap { c: AudioClient, r: AudioCaptureClient, k: AudioClient, kr: AudioRenderClient, ch: usize, kn: usize }
    let cap = match &src { None => None, Some(id) => { let d = device(id)?; let mut c = d.get_iaudioclient().map_err(e("source"))?; let mix = c.get_mixformat().map_err(e("source"))?; let ch = (mix.get_nchannels() as usize).clamp(1, 8); let f = WaveFormat::new(32, 32, SampleType::Float, 48000, ch, if ch == mix.get_nchannels() as usize { Some(mix.get_dwchannelmask()) } else { None });
        let mut k = d.get_iaudioclient().map_err(e("source"))?; k.initialize_client(&f, Direction::Render, StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 2_000_000 }, None).map_err(e("source"))?; let kr = k.get_audiorenderclient().map_err(e("source"))?;
        c.initialize_client(&f, Direction::Capture, StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 2_000_000 }, None).map_err(e("source"))?; let r = c.get_audiocaptureclient().map_err(e("source"))?; k.start_stream().map_err(e("source"))?; c.start_stream().map_err(e("source"))?; let kn = k.get_buffer_size().map_err(e("source"))? as usize; Some(Cap { c, r, k, kr, ch, kn }) } };
    let ch = cap.as_ref().map(|c| c.ch).unwrap_or(2); let mut br = Bridge::new(ch, 480 + 96); let mut raw = VecDeque::with_capacity(1 << 20); let mut fl: Vec<f32> = Vec::with_capacity(1 << 17); let mut inp: Vec<f32> = Vec::with_capacity(1 << 17); let mut o: Vec<f32> = Vec::with_capacity(1 << 16); let mut bytes: Vec<u8> = Vec::with_capacity(1 << 18); let silence = vec![0u8; ch * 4 * 48000];
    let mut task = 0u32; let tn = wide("Pro Audio"); let _mm = unsafe { AvSetMmThreadCharacteristicsW(PCWSTR(tn.as_ptr()), &mut task) };
    let mut demo: Option<DemoGen> = None; let mut tone = (0f32, 0f32); let quiet = std::env::var_os("ORBIT_SILENT").is_some(); let mut vol = if quiet { 0.0 } else { 1f32 }; let mut und = f32::from_bits(sh.undo.load(Relaxed)); let mut trash = vec![]; let mut first = true; let mut scope = 0usize;
    // Engine state is large; avoid denormal slowdowns in long silences
    #[cfg(target_arch = "x86_64")] #[allow(deprecated)] unsafe { use std::arch::x86_64::*; _mm_setcsr(_mm_getcsr() | 0x8040) }
    while !stop.load(Relaxed) {
        if !first && ev.wait_for_event(2000).is_err() { return Err("the output device stopped responding".into()) }
        while let Ok(u) = rx.try_recv() { eng.update(u) }
        if let Some(c) = &cap {
            while c.r.get_next_packet_size().map_err(e("source"))?.unwrap_or(0) > 0 { c.r.read_from_device_to_deque(&mut raw).map_err(e("source"))?; } floats(&mut raw, &mut fl);
            // falls quickly and rises slowly, so sound still in the buffer at the old volume never jumps up
            let t = f32::from_bits(sh.undo.load(Relaxed)); for f in fl.chunks_exact_mut(ch) { und += if t < und { 0.004 } else { 0.0004 } * (t - und); for x in f { *x *= und } } br.push(&fl);
            let room = c.kn - c.k.get_current_padding().map_err(e("source"))? as usize; if room > 480 { c.kr.write_to_device(&silence[..room.min(48000) * ch * 4], None).map_err(e("source"))? }
        }
        let n = bufn - oc.get_current_padding().map_err(e("output"))? as usize; if n == 0 { first = false; continue }
        let t0 = Instant::now(); o.clear(); inp.clear();
        let want = sh.demo.load(Relaxed); match want { 0 => demo = None, k if demo.is_none() || sh.demo_new.swap(false, Relaxed) => demo = Some(DemoGen::new(if k == 1 { Demo::Orbit } else { Demo::Speakers })), _ => {} }
        if let Some(d) = &mut demo { if cap.is_some() { br.pull(n, &mut inp) } inp.clear(); for _ in 0..n { inp.extend(d.frame()) } sh.demo_angle.store(d.position().to_bits(), Relaxed); eng.process(&inp, 8, &mut o) }
        else if cap.is_some() { br.pull(n, &mut inp); eng.process(&inp, ch, &mut o) } else { inp.resize(n * 2, 0.0); eng.process(&inp, 2, &mut o) }
        let v = if quiet { 0.0 } else { f32::from_bits(sh.volume.load(Relaxed)) }; let (ear, hz, lvl) = *sh.tone.lock().unwrap();
        for f in o.chunks_exact_mut(2) { vol += 0.002 * (v - vol); f[0] *= vol; f[1] *= vol; tone.1 += 0.001 * (if hz > 0.0 { lvl } else { 0.0 } - tone.1); if hz > 0.0 || tone.1 > 1e-7 { tone.0 = (tone.0 + hz / 48000.0).fract(); let s = (tone.0 * std::f32::consts::TAU).sin() * tone.1; if hz > 0.0 { f[0] = 0.0; f[1] = 0.0 } f[ear.min(1)] += s }
            sh.scope[scope % SCOPE].store(((f[0] + f[1]) * 0.5).to_bits(), Relaxed); scope += 1 }
        sh.scope_pos.store(scope, Relaxed);
        bytes.clear(); for x in &o { bytes.extend_from_slice(&x.to_le_bytes()) } rc.write_to_device(&bytes, None).map_err(e("output"))?;
        sent += n as u64; lagk += 1; if lagk % 50 == 0 { if let Some(Ok((p, _))) = clk.as_ref().map(|c| c.get_position()) { let l = sent as f64 / 48.0 - p as f64 * 1000.0 / freq as f64; sh.lag.store((l as f32).to_bits(), Relaxed) } }
        if first { oc.start_stream().map_err(e("output"))?; first = false }
        if let Ok(mut m) = sh.meters.try_lock() { let q = eng.meters; for (a, b) in m.bed.iter_mut().zip(q.bed) { *a = a.max(b) } for (a, b) in m.out.iter_mut().zip(q.out) { *a = a.max(b) } m.reduction = q.reduction; m.loud_in = q.loud_in; m.loud_out = q.loud_out; m.smart = q.smart; m.surround_input = q.surround_input; m.voice = q.voice; eng.meters.bed = [0.0; BED]; eng.meters.out = [0.0; 2]; eng.meters.reduction = 0.0 }
        sh.load.store((t0.elapsed().as_secs_f32() / (n as f32 / 48000.0)).to_bits(), Relaxed); sh.drops.store(br.drops, Relaxed); sh.latency.store((eng.latency() + bufn + if cap.is_some() { br.fill() + 240 } else { 0 }) as u32, Relaxed); sh.channels.store(ch as u32, Relaxed);
        trash.append(&mut eng.trash); if trash.len() > 4 { let t = std::mem::take(&mut trash); std::thread::spawn(move || drop(t)); }
    }
    let _ = LOOK; if let Some(c) = cap { let _ = c.c.stop_stream(); let _ = c.k.stop_stream(); } let _ = oc.stop_stream(); Ok(())
}
