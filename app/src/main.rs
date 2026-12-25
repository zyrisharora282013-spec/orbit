#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod shared;
#[cfg(windows)] mod ui;
#[cfg(windows)] mod win;
#[cfg(windows)] mod probe;
#[cfg(not(windows))] fn main() { println!("Orbit runs on Windows.") }
#[cfg(windows)] fn main() {
    use std::sync::{mpsc, Arc}; let a: Vec<String> = std::env::args().collect(); let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1).cloned());
    if let Some(p) = arg("--guard").and_then(|p| p.parse().ok()) { return win::guard(p) }
    if a.iter().any(|x| x == "--restore") { return win::restore() }
    if let Some(id) = arg("--set-default") { let _ = wasapi::initialize_mta(); let _ = win::set_default(&id); return } // for tests: does what the Windows output picker does
    if let Some(p) = arg("--probe") { return probe::run(&p, arg("--out"), arg("--src"), arg("--watch").and_then(|w| w.parse().ok())) }
    if arg("--shot").is_none() && !win::single() { return }
    let tray = a.iter().any(|x| x == "--tray"); let shot = arg("--shot"); let tab = arg("--tab").and_then(|t| t.parse().ok()).unwrap_or(0);
    let sh = Arc::new(shared::Shared::default()); let (tx, rx) = mpsc::channel(); let s2 = sh.clone(); let th = std::thread::spawn(move || win::manager(rx, s2));
    let o = eframe::NativeOptions { viewport: eframe::egui::ViewportBuilder::default().with_title("Orbit").with_icon(eframe::egui::IconData { rgba: ui::ICON.to_vec(), width: 256, height: 256 }).with_visible(!tray).with_inner_size([1120.0, 760.0]).with_min_inner_size([960.0, 600.0]), ..Default::default() };
    if let Err(e) = eframe::run_native("Orbit", o, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, tx, sh, shot, tab, tray))))) { let _ = std::fs::write(shared::data_dir().join("error.txt"), e.to_string()); } let _ = th.join();
}
