#![cfg_attr(windows, windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]
mod bloom;
mod bridge;
mod cache;
mod clip;
mod demo;
mod kawarp;
mod lyrics;
mod motion;
mod update;
mod player;
mod settings;
mod theme;

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod burn;
#[cfg(windows)]
mod draw;
#[cfg(windows)]
mod hindsight;
#[cfg(windows)]
mod looks;
#[cfg(windows)]
mod options;
#[cfg(windows)]
mod prefs;
#[cfg(windows)]
mod setup;
#[cfg(windows)]
mod shot;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--shot") => shot::take(&args[1..]),
        Some("--find") => shot::find(&args[1..]),
        Some("--pace") => shot::pace(&args[1..]),
        Some("--burn") => shot::burn(&args[1..]),
        Some("--cover") => shot::cover(&args[1..]),
        Some("--clip") => shot::clip(&args[1..]),
        Some("--uninstall") => app::uninstall(),
        first => app::run(first == Some("--demo"), first == Some(setup::QUIET)),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("lyrisle runs on Windows.");
}
