use orbit_dsp::{engine::*, params::*};
use std::{collections::HashMap, sync::{atomic::*, mpsc, Mutex}};
pub const SCOPE: usize = 4096;
#[derive(Clone, Debug, Default)] pub struct DeviceInfo { pub id: String, pub name: String, pub virt: bool, pub default: bool, pub channels: u16, pub rate: u32 }
pub enum Cmd { Start { out: String, src: Option<String>, engine: Box<Engine> }, Stop, Update(Update), Quit(mpsc::Sender<()>) }
pub struct Shared {
    pub devices: Mutex<Vec<DeviceInfo>>, pub error: Mutex<String>, pub foreground: Mutex<(String, String, String)>, pub picked: Mutex<Option<String>>, pub lag: AtomicU32, pub meters: Mutex<Meters>, pub tone: Mutex<(usize, f32, f32)>, pub running: AtomicBool, pub spatial_on: AtomicBool, pub show: AtomicBool, pub volume: AtomicU32, pub undo: AtomicU32, pub demo: AtomicU32, pub demo_new: AtomicBool, pub demo_angle: AtomicU32,
    pub load: AtomicU32, pub drops: AtomicU32, pub latency: AtomicU32, pub channels: AtomicU32, pub scope: Vec<AtomicU32>, pub scope_pos: AtomicUsize,
}
impl Default for Shared { fn default() -> Self { Shared { devices: Default::default(), error: Default::default(), foreground: Default::default(), picked: Default::default(), lag: Default::default(), meters: Default::default(), tone: Default::default(), running: Default::default(), spatial_on: Default::default(), show: Default::default(), volume: AtomicU32::new(1f32.to_bits()), undo: AtomicU32::new(1f32.to_bits()), demo: Default::default(), demo_new: Default::default(), demo_angle: Default::default(), load: Default::default(), drops: Default::default(), latency: Default::default(), channels: Default::default(), scope: (0..SCOPE).map(|_| AtomicU32::new(0)).collect(), scope_pos: Default::default() } } }
pub fn data_dir() -> std::path::PathBuf { let d = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or(".".into())).join("Orbit"); let _ = std::fs::create_dir_all(&d); d }
#[derive(Clone, serde::Serialize, serde::Deserialize)] #[serde(default)]
pub struct DeviceProfile { pub kind: Output, pub headphone: Option<String>, pub correction: f32, pub hearing: Option<[[f32; 7]; 2]>, pub hearing_on: bool, pub small: bool, pub angle: f32 }
impl Default for DeviceProfile { fn default() -> Self { DeviceProfile { kind: Output::Headphones, headphone: None, correction: 1.0, hearing: None, hearing_on: true, small: false, angle: 25.0 } } }
#[derive(Clone, serde::Serialize, serde::Deserialize)] #[serde(default)]
pub struct Settings { pub on: bool, pub mode: Mode, pub out: Option<String>, pub src: Option<String>, pub headphones: Vec<Params>, pub speakers: Vec<Params>, pub devices: HashMap<String, DeviceProfile>, pub apps: HashMap<String, Mode>, pub auto_mode: bool, pub tray: bool, pub told_tray: bool }
impl Default for Settings { fn default() -> Self { let f = |o| Mode::ALL.iter().map(|m| Params::preset(*m, o)).collect(); Settings { on: false, mode: Mode::Dynamic, out: None, src: None, headphones: f(Output::Headphones), speakers: f(Output::Speakers), devices: Default::default(), apps: Default::default(), auto_mode: true, tray: true, told_tray: false } } }
impl Settings {
    pub fn load() -> Self { let s: Settings = std::fs::read_to_string(data_dir().join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(); if s.headphones.len() == Mode::ALL.len() && s.speakers.len() == Mode::ALL.len() { s } else { Settings::default() } }
    pub fn save(&self) { let p = data_dir().join("settings.json"); let t = p.with_extension("tmp"); if std::fs::write(&t, serde_json::to_string_pretty(self).unwrap()).is_ok() { let _ = std::fs::rename(t, p); } }
}
/// First guess from the device name; the person can change it.
pub fn guess_kind(name: &str) -> Output { let n = name.to_lowercase(); if ["speaker", "monitor", "tv", "hdmi", "display", "nvidia", "soundbar"].iter().any(|k| n.contains(k)) && !["head", "ear", "buds", "airpods", "airdopes"].iter().any(|k| n.contains(k)) { Output::Speakers } else { Output::Headphones } }
/// Rough order for choosing an output by itself: headphones first, then speakers, screens last.
pub fn rank(name: &str) -> u8 { let n = name.to_lowercase(); if guess_kind(name) == Output::Headphones { 0 } else if n.contains("speaker") { 1 } else { 2 } }
/// Built-in guess from the program in front: its exe name, its folder and its window title.
pub fn guess_mode(exe: &str, path: &str, title: &str) -> Option<Mode> {
    let (e, p, t) = (exe.to_lowercase(), path.to_lowercase(), title.to_lowercase()); let has = |s: &str, k: &[&str]| k.iter().any(|x| s.contains(x));
    if has(&e, &["spotify", "applemusic", "tidal", "deezer", "foobar", "musicbee"]) || has(&t, &["youtube music", "jiosaavn", "gaana", "soundcloud"]) { return Some(Mode::Music) }
    if has(&t, &["netflix", "prime video", "disney+", "hotstar", "crunchyroll", "hulu", "sonyliv", "zee5"]) || has(&e, &["netflix", "vlc", "mpv", "potplayer", "mpc-hc"]) { return Some(Mode::Movie) }
    if has(&p, &["\\steamapps\\common\\", "\\epic games\\", "\\xboxgames\\", "\\riot games\\", "\\ubisoft game launcher\\games\\", "\\rockstar games\\", "\\roblox\\"]) && !has(&e, &["launcher", "helper", "crash", "studio"]) || has(&e, &["robloxplayer", "gta5", "gtav", "valorant", "minecraft", "fortnite"]) || (e.starts_with("javaw") && t.contains("minecraft")) { return Some(Mode::Game) }
    // YouTube and Shorts jump between talking and songs, so the mode that listens and adapts fits best
    if has(&t, &["youtube", "instagram", "tiktok", "twitch"]) { return Some(Mode::Dynamic) }
    if has(&e, &["zoom", "teams"]) || has(&t, &["google meet", "podcast"]) { return Some(Mode::Voice) } None
}
#[cfg(test)] mod t { use super::*; #[test] fn modes() { assert_eq!(guess_mode("chrome.exe", "c:\\x\\chrome.exe", "Netflix - Google Chrome"), Some(Mode::Movie)); assert_eq!(guess_mode("Spotify.exe", "", "A - B"), Some(Mode::Music)); assert_eq!(guess_mode("game.exe", "D:\\SteamLibrary\\steamapps\\common\\X\\game.exe", "X"), Some(Mode::Game)); assert_eq!(guess_mode("EpicGamesLauncher.exe", "C:\\Program Files\\Epic Games\\Launcher\\EpicGamesLauncher.exe", ""), None); assert_eq!(guess_mode("chrome.exe", "", "News"), None);
    for (e, t, m) in [("RobloxPlayerBeta.exe", "Roblox", Mode::Game), ("GTA5.exe", "Grand Theft Auto V", Mode::Game), ("GTA5_Enhanced.exe", "", Mode::Game), ("chrome.exe", "funny clip - YouTube - Google Chrome", Mode::Dynamic), ("brave.exe", "Song - YouTube Music", Mode::Music)] { assert_eq!(guess_mode(e, "", t), Some(m), "{e} {t}") } }
#[test] fn kinds() { for (n, k) in [("Headphones (Buzz X10 Pro)", 0), ("Speakers (Realtek(R) Audio)", 1), ("EK221Q E3 (NVIDIA High Definition Audio)", 2)] { assert_eq!(rank(n), k, "{n}") } } }
