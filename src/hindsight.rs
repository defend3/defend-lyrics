//! The attachment to Hindsight (github.com/surfzz/hindsight), which can't load addons itself: opening
//! and closing with it, holding on to its island, and putting lyrics in the clips it saves. Nothing of Hindsight's is changed.
use crate::clip::{frame_rate, mp4_length, History, Reel, LONGEST};
use crate::draw::Painter;
use crate::looks::{List, Scene, Style};
use crate::draw::Rect;
use crate::burn::Placed;
use crate::lyrics::sources::Meta;
use crate::player::{Art, Now};
use crate::settings::{Case, InClips, OverlayLook, Settings};
use crate::lyrics::{Lyrics, Timing};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{w, PWSTR};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::Foundation::{CloseHandle, FILETIME, RECT, SYSTEMTIME};
use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows::Win32::System::Time::SystemTimeToFileTime;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect, IsWindowVisible};

/// Where Hindsight's own now playing island is, when it's showing.
pub fn island() -> Option<RECT> {
    unsafe {
        let h = FindWindowW(w!("HindsightNowPlaying"), None).ok()?;
        let mut r = RECT::default();
        (IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && r.right > r.left).then_some(r)
    }
}

/// How far down its closed shape reaches, going by the size of its window, which always has room for
/// the open player. `dpi` is Windows' scaling there.
pub fn closed_height(w: f32, h: f32, dpi: f32) -> f32 {
    // Its three styles, with and without a seek bar: window width and height, closed height
    const STYLES: [(f32, f32, f32); 6] =
        [(366.0, 201.0, 43.0), (366.0, 163.0, 43.0), (404.0, 194.0, 50.0), (404.0, 164.0, 50.0), (404.0, 216.0, 102.0), (404.0, 180.0, 102.0)];
    let off = |(sw, sh, _): &(f32, f32, f32)| {
        let scale = w / sw;
        let size = SIZES.iter().map(|k| (scale / dpi - k).abs()).fold(1.0, f32::min);
        (h / scale - sh).abs() / sh + size
    };
    let best = STYLES.iter().min_by(|a, b| off(a).total_cmp(&off(b))).expect("styles");
    if off(best) < 0.1 { best.2 * w / best.0 } else { h }
}

/// Hindsight's exe, when it's open, in the tray included.
pub fn running() -> Option<PathBuf> {
    open_app("hindsight.exe")
}

/// Whether Hindsight is on this PC. It keeps its things in one place, wherever the app itself is.
pub fn here() -> bool {
    std::env::var_os("LOCALAPPDATA").is_some_and(|d| PathBuf::from(d).join("Hindsight").is_dir())
}

/// An app's exe, when it's open.
pub fn open_app(exe: &str) -> Option<PathBuf> {
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut p).is_ok();
        let mut found = None;
        while more && found.is_none() {
            let end = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            if String::from_utf16_lossy(&p.szExeFile[..end]).eq_ignore_ascii_case(exe) {
                found = Some(PathBuf::from(exe));
                if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, p.th32ProcessID) {
                    let mut name = [0u16; 1024];
                    let mut n = name.len() as u32;
                    if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut n).is_ok() {
                        found = Some(PathBuf::from(String::from_utf16_lossy(&name[..n as usize])));
                    }
                    let _ = CloseHandle(h);
                }
            }
            more = Process32NextW(all, &mut p).is_ok();
        }
        let _ = CloseHandle(all);
        found
    }
}

pub fn videos() -> PathBuf {
    unsafe {
        let known = SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok().and_then(|p| {
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as _));
            s
        });
        known.map_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Videos"), PathBuf::from)
    }
}

pub fn clips_folder(chosen: &str) -> PathBuf {
    if chosen.is_empty() { videos().join("Hindsight").join("Clips") } else { chosen.into() }
}

pub fn pictures_folder() -> PathBuf {
    videos().join("lyrisle")
}

pub fn wall(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// What was playing, and its lyrics, kept for the clips.
#[derive(Clone)]
pub struct Song {
    pub meta: Meta,
    pub art: Option<Arc<Art>>,
    /// Its cover that moves.
    pub cover: Option<PathBuf>,
}

impl Song {
    pub fn now(&self, time: f64) -> Now {
        Now { key: String::new(), song: self.meta.clone(), playing: true, position: time, at: Instant::now(), shuffle: None, repeat: None, volume: None, can_seek: false }
    }
}

#[derive(Default, Clone)]
pub struct Tape {
    pub songs: HashMap<String, Song>,
    pub placed: Option<Placed>,
    pub history: History,
    pub lyrics: HashMap<String, Arc<Lyrics>>,
}

/// Its size setting.
const SIZES: [f32; 3] = [0.8, 1.0, 1.3];

pub const SIZE: (u32, u32) = (1000, 200);

/// The lyrics sung during a clip that ended at `end`, as a see-through moving picture.
pub fn picture(tape: &Tape, o: &OverlayLook, case: Case, end: f64, length: f64, out: &Path) -> anyhow::Result<bool> {
    let fps = frame_rate(length);
    let step = 1.0 / fps;
    let mut p = Painter::new(o.font.family(), false)?;
    p.case = case;
    let (mut list, mut reel, mut song, mut id) = (List::default(), Reel::new(), String::new(), 0);
    // It starts a second early, so the first line is already in place
    let lead = (fps as i64).max(1);
    let island = Default::default();
    for i in -lead..(length * fps).ceil() as i64 {
        let playing = tape.history.at(end - length + i as f64 * step);
        let found = playing.and_then(|(s, t)| Some((s, t, tape.lyrics.get(s).filter(|l| l.timing != Timing::None)?)));
        p.begin(SIZE.0 as f32, SIZE.1 as f32)?;
        if let Some((s, time, lyrics)) = found {
            if song != s {
                song = s.into();
                id += 1;
            }
            let scene = Scene { now: None, time, lyrics: Some(lyrics), lyrics_id: id, searching: false, failed: false, art: None, moving: None, o, i: &island, trim: true, mouse: None, dt: step as f32, clock: i as f32 * step as f32 };
            let st = Style { look: o, area: Rect::new(15.0, 0.0, 970.0, 200.0), size: 38.0, align: 0.5, anchor: 48.0, ahead: 1, gap: 10.0, shadow: true, open: true, single: false };
            list.draw(&mut p, &st, &scene);
        }
        anyhow::ensure!(p.end(), "drawing stopped");
        if i >= 0 {
            reel.push(p.rgba(), SIZE, (step * 1000.0).round() as u32)?;
        }
    }
    if reel.blank {
        return Ok(false);
    }
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d)?;
    }
    reel.save(out, SIZE)?;
    Ok(true)
}

/// Every video in a folder. Hindsight keeps each game's clips in a folder of their own.
fn videos_in(folder: &Path, deep: usize, out: &mut Vec<(PathBuf, SystemTime)>) {
    for f in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = f.path();
        if path.is_dir() {
            if deep > 0 {
                videos_in(&path, deep - 1, out);
            }
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) {
            // What the folder itself says is enough here, and spares opening every clip there is
            if let Ok(m) = f.metadata() {
                out.push((path, m.created().or(m.modified()).unwrap_or(UNIX_EPOCH)));
            }
        }
    }
}

/// The FFmpeg that Hindsight comes with, or one that's installed.
pub fn ffmpeg() -> Option<PathBuf> {
    let beside = running().and_then(|exe| Some(exe.parent()?.join("ffmpeg").join("ffmpeg.exe")));
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Hindsight\\ffmpeg\\ffmpeg.exe");
    let path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join("ffmpeg.exe")).collect::<Vec<_>>()).unwrap_or_default();
    beside.into_iter().chain([local]).chain(path).find(|p| p.is_file())
}

/// Hindsight calls up when a clip is saved, a moment after the button that ends it.
const AFTER: f64 = 0.17;

pub fn originals_folder() -> PathBuf {
    pictures_folder().join("Originals")
}

/// Puts the finished video where the clip was. There's a whole file under the clip's name at every moment.
fn swap(clip: &Path, new: &Path, keep: bool) -> anyhow::Result<()> {
    if keep {
        let to = originals_folder().join(clip.file_name().unwrap_or_default());
        std::fs::create_dir_all(originals_folder())?;
        // A second name for the same file takes no time and no space. Another drive needs a real copy.
        if !to.exists() && std::fs::hard_link(clip, &to).is_err() {
            std::fs::copy(clip, &to)?;
        }
    }
    // Hindsight may be reading it
    let mut left = 20;
    while let Err(e) = std::fs::rename(new, clip) {
        left -= 1;
        anyhow::ensure!(left > 0, "{e}");
        std::thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}

/// The date and time at the end of a clip's name, in seconds. A second clip in the same second has " (2)" after it.
fn named_time(name: &str) -> Option<i64> {
    let name = name.rsplit_once(" (").filter(|(_, n)| n.trim_end_matches(')').parse::<u32>().is_ok()).map_or(name, |(n, _)| n);
    let at = name.get(name.len().checked_sub(19)?..)?;
    let n: Vec<u16> = at.split([' ', '-']).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [y, mo, d, h, mi, s] = n[..] else { return None };
    let t = SYSTEMTIME { wYear: y, wMonth: mo, wDay: d, wHour: h, wMinute: mi, wSecond: s, ..Default::default() };
    let mut f = FILETIME::default();
    unsafe { SystemTimeToFileTime(&t, &mut f) }.ok()?;
    Some(((f.dwHighDateTime as i64) << 32 | f.dwLowDateTime as i64) / 10_000_000)
}

/// Whether a file is a clip Hindsight just saved. Trimmed and shrunk ones are new files too, but of
/// something that happened earlier.
fn just_saved(name: &str, made: SystemTime) -> bool {
    let ticks = ((wall(made) + 11_644_473_600.0) * 1e7) as u64;
    let (utc, mut local) = (FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }, FILETIME::default());
    if unsafe { FileTimeToLocalFileTime(&utc, &mut local) }.is_err() {
        return false;
    }
    let made = ((local.dwHighDateTime as i64) << 32 | local.dwLowDateTime as i64) / 10_000_000;
    named_time(name).is_some_and(|n| (made - n).abs() < 60)
}

/// Removes unfinished videos, from when the app was closed while it was adding lyrics. Only its own:
/// they're beside the clip, under the clip's name.
fn tidy(folder: &Path) {
    let mut clips = Vec::new();
    videos_in(folder, 2, &mut clips);
    for (clip, _) in clips {
        if clip.file_stem().is_some_and(|n| named_time(&n.to_string_lossy()).is_some()) {
            for kind in ["part", "lyrics"] {
                let _ = std::fs::remove_file(clip.with_extension(kind));
            }
        }
    }
}

/// Waits for clips and puts lyrics in them. `say` is told how that's going.
pub fn watch(tape: Arc<Mutex<Tape>>, options: impl Fn() -> Settings, say: impl Fn(String, Option<f32>)) {
    let started = SystemTime::now();
    let mut done: HashSet<PathBuf> = HashSet::new();
    let mut sizes: HashMap<PathBuf, u64> = HashMap::new();
    // Nothing is being made yet
    tidy(&clips_folder(&options().clips_folder));
    loop {
        std::thread::sleep(Duration::from_millis(600));
        let set = options();
        if set.in_clips == InClips::Off {
            continue;
        }
        let folder = clips_folder(&set.clips_folder);
        let mut clips = Vec::new();
        videos_in(&folder, 2, &mut clips);
        for (path, made) in clips {
            if made < started || done.contains(&path) {
                continue;
            }
            let Ok(meta) = path.metadata() else { continue };
            // Still being written while it grows
            if sizes.insert(path.clone(), meta.len()) != Some(meta.len()) {
                continue;
            }
            let Some(length) = mp4_length(&path).filter(|l| *l > 0.5) else { continue };
            done.insert(path.clone());
            // Without a game Hindsight records the whole screen, which has the lyrics on it already
            if path.parent().and_then(|p| p.file_name()).is_some_and(|n| n == "Desktop") {
                continue;
            }
            let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
            if !just_saved(&name, made) {
                continue;
            }
            // A copy, so the rest of the app isn't kept waiting
            let tape = tape.lock().unwrap().clone();
            let end = wall(made) - AFTER;
            let part = |p: f32| say(format!("Adding lyrics to {name}, {:.0}% done.", p * 100.0), Some(p));
            part(0.0);
            let began = std::time::Instant::now();
            let tool = ffmpeg().filter(|_| set.in_clips != InClips::Animation);
            let copy = folder.parent().unwrap_or(&folder).join("Exports").join(format!("{name} with lyrics.mp4"));
            let result = match &tool {
                Some(f) if set.in_clips == InClips::Copy => crate::burn::burn(&tape, &set, f, &path, end, length, &copy, &part).map(|m| (m, "It's in Hindsight's Exports folder.")),
                Some(f) => {
                    let new = path.with_extension("lyrics");
                    crate::burn::burn(&tape, &set, f, &path, end, length, &new, &part).and_then(|m| {
                        if !m {
                            return Ok((false, ""));
                        }
                        if let Err(e) = swap(&path, &new, set.keep_originals) {
                            std::fs::create_dir_all(copy.parent().unwrap_or(&folder))?;
                            std::fs::rename(&new, &copy).map_err(|_| e)?;
                            return Ok((m, "The clip was in use, so a copy is in Hindsight's Exports folder."));
                        }
                        Ok((m, "Open it in Hindsight."))
                    })
                }
                None => {
                    let out = pictures_folder().join(format!("{name} lyrics.png"));
                    // Pictures longer than Hindsight takes would stutter, so long clips get their last minutes
                    picture(&tape, &set.overlay_look, set.case, end, length.min(LONGEST), &out).map(|m| (m, "It's in Videos, in the folder lyrisle."))
                }
            };
            say(match result {
                Ok((true, place)) => format!("{name} has its lyrics, after {:.0} seconds. {place}", began.elapsed().as_secs_f32().max(1.0)),
                Ok((false, _)) => format!("Nothing was playing during {name}."),
                Err(e) => format!("Couldn't add lyrics to {name}: {e}"),
            }, None);
        }
    }
}
