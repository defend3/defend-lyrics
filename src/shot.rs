//! Draws the demo song to a picture, to check the looks without a screen:
//! `--shot out.png floating|glass|panel|island|open 10.5` `--clip out.png 20`
//! and `--burn ffmpeg.exe clip.mp4 out.mp4 8 panel`.
use crate::draw::Painter;
use crate::hindsight::{self, Tape};
use crate::settings::{Look, Settings};
use crate::looks::{self, Backdrop, Island, List, Scene};
use crate::demo;
use crate::lyrics::sources::{self, Meta};
use crate::lyrics::{whole_line, Timing};
use anyhow::{Context, Result};
use std::path::Path;
use std::sync::Arc;

pub fn take(args: &[String]) -> Result<()> {
    let [out, look, at] = args else { anyhow::bail!("--shot out.png look seconds") };
    let at: f64 = at.parse()?;
    let mut p = Painter::new("", false)?;
    p.scale = std::env::var("SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let art = Arc::new(demo::art());
    let mut set = Settings::default();
    if let Some(j) = std::env::var_os("SET") {
        set = serde_json::from_slice(&std::fs::read(j)?)?;
    }
    let mut lyrics = demo::lyrics();
    if std::env::var_os("LINE").is_some() {
        lyrics.lines = lyrics.lines.iter().map(|l| whole_line(&l.text(), l.start, l.end)).collect();
        lyrics.timing = Timing::Line;
    }
    if let Ok(text) = std::env::var("HELD") {
        // One line whose last word is held
        let words: Vec<_> = text.split(' ').collect();
        let one = |(i, w): (usize, &&str)| crate::lyrics::Syllable { text: w.to_string(), start: 1.0 + i as f64 * 0.3, end: 1.3 + i as f64 * 0.3 + if i + 1 == words.len() { 1.7 } else { 0.0 }, joined: false, roman: None };
        lyrics.lines = crate::lyrics::line_of(words.iter().enumerate().map(one).collect(), false).into_iter().collect();
    }
    if std::env::var_os("TIGHT").is_some() {
        // Each line starts the moment the last one ends
        let line = |start: f64, text: &str| crate::lyrics::line_of(text.split(' ').enumerate().map(|(i, w)| crate::lyrics::Syllable { text: w.into(), start: start + i as f64 * 0.4, end: start + (i + 1) as f64 * 0.4, joined: false, roman: None }).collect(), false);
        lyrics.lines = [line(1.0, "Hold on to me"), line(2.6, "Never let me go")].into_iter().flatten().collect();
    }
    p.case = set.case;
    let (mut list, mut back, mut island) = (List::default(), Backdrop::default(), Island::default());
    island.hovered = matches!(look.as_str(), "open" | "dockopen");
    island.docked = look.starts_with("dock");
    island.lyrics_open = true;
    island.mouse = Some((230.0, 160.0));
    let (w, h) = match look.as_str() {
        "glass" => (Look::Glass.shape().w, Look::Glass.shape().h),
        "panel" => (std::env::var("WIDE").ok().and_then(|w| w.parse().ok()).unwrap_or(Look::Panel.shape().w), Look::Panel.shape().h),
        "floating" => (Look::Floating.shape().w, Look::Floating.shape().h),
        _ => looks::ISLAND,
    };
    let mouse = std::env::var("MOUSE").ok().and_then(|m| m.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))));
    let loading = std::env::var_os("LOADING").is_some();
    let start = std::time::Instant::now();
    for i in 0..=90 {
        let time = at - (90 - i) as f64 / 60.0;
        let mut now = demo::now(time);
        if let Some((a, t)) = std::env::var("NAME").ok().and_then(|n| n.split_once('|').map(|(a, t)| (a.to_string(), t.to_string()))) {
            (now.song.artist, now.song.title) = (a, t);
        }
        let s = Scene { now: Some(&now), time, lyrics: (!loading).then_some(&lyrics), lyrics_id: 1, searching: loading, failed: false, art: Some(&art), moving: None, o: &set.overlay_look, i: &set.island_look, trim: true, mouse, dt: 1.0 / 60.0, clock: time as f32 };
        if let Some(steps) = std::env::var("WHEEL").ok().and_then(|w| w.parse::<f32>().ok()).filter(|_| (30..40).contains(&i)) {
            list.wheel(steps / 10.0);
        }
        back.advance(&s, &set.motion);
        p.begin(w, h)?;
        match look.as_str() {
            "glass" => looks::glass(&mut p, &mut list, &back, &s, w),
            "panel" => {
                let moving = looks::panel(&mut p, &mut list, &back, &s, w, h);
                if std::env::var_os("PINNED").is_some() {
                    looks::pinned(&mut p, w, (0.0, 0.0));
                }
                moving
            }
            "floating" => looks::floating(&mut p, &mut list, &back, &s, w, h),
            _ => island.draw(&mut p, &back, &s),
        };
        anyhow::ensure!(p.end());
    }
    let each = start.elapsed().as_secs_f64() * 1000.0 / 91.0;
    std::fs::write(Path::new(out).with_extension("txt"), format!("{each:.2} ms a picture"))?;
    let (_, w, h) = p.dc().context("nothing drawn")?;
    let mut e = png::Encoder::new(std::fs::File::create(out)?, w as u32, h as u32);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()?.write_image_data(&p.rgba())?;
    Ok(())
}

/// `--find title artist seconds out.txt`: what the app's own search finds.
pub fn find(args: &[String]) -> Result<()> {
    let [title, artist, length, out] = args else { anyhow::bail!("--find title artist seconds out.txt") };
    let song = Meta { title: title.clone(), artist: artist.clone(), album: String::new(), duration: length.parse()? };
    let found = sources::search(&song, &[], |_| {});
    let what = found.lyrics.map(|l| format!("{:?}, {} lines, {}", l.timing, l.lines.len(), l.credit));
    let page = sources::get("https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/README.md", &[]).map(|p| p.map(|p| p.len()));
    std::fs::write(out, format!("{what:?} failed: {}\nsecure page: {page:?}", found.failed))?;
    Ok(())
}

pub fn clip(args: &[String]) -> Result<()> {
    let [out, length] = args else { anyhow::bail!("--clip out.png seconds") };
    let length: f64 = length.parse()?;
    let mut tape = Tape::default();
    tape.lyrics.insert("demo".into(), Arc::new(demo::lyrics()));
    for i in 0..(length * 2.0) as i32 + 8 {
        tape.history.note(1000.0 + i as f64 / 2.0, "demo", i as f64 / 2.0, true);
    }
    hindsight::picture(&tape, &Default::default(), Default::default(), 1000.0 + length, length, Path::new(out))?;
    Ok(())
}

/// Puts the demo song into a video, as if the overlay and the island had been on a 1080p screen.
pub fn burn(args: &[String]) -> Result<()> {
    let [ffmpeg, clip, out, length, look] = args else { anyhow::bail!("--burn ffmpeg clip.mp4 out.mp4 seconds look") };
    let length: f64 = length.parse()?;
    let look = match look.as_str() { "glass" => Look::Glass, "panel" => Look::Panel, _ => Look::Floating };
    let tape = demo_tape(length, look);
    let made = crate::burn::burn(&tape, &Default::default(), Path::new(ffmpeg), Path::new(clip), 1000.0 + length, length, Path::new(out), &|_| {});
    std::fs::write(format!("{out}.txt"), format!("{made:?}"))?;
    Ok(())
}

/// Plays a cover's video for so many seconds, and saves pictures of it side by side.
pub fn cover(args: &[String]) -> Result<()> {
    use crate::motion::{Reel, SIDE};
    let [video, out, seconds] = args else { anyhow::bail!("--cover video.mp4 out.bgra seconds") };
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let told = |r: Result<String>| std::fs::write(format!("{out}.txt"), format!("{r:?}"));
    let start = std::time::Instant::now();
    let made = (|| {
        let mut reel = Reel::open(Path::new(video))?;
        let (mut all, mut new, n) = (vec![], 0, (seconds.parse::<f64>()? * 30.0) as usize);
        for i in 0..n {
            new += reel.go_to(i as f64 / 30.0)? as usize;
            if i % (n / 6).max(1) == 0 {
                all.extend_from_slice(reel.frame().map_or(&[][..], |f| &f[..]));
            }
        }
        std::fs::write(out, &all)?;
        Ok(format!("{SIDE} wide, {} pictures saved, {new} new of {n}, {:?}", all.len() / SIDE / SIDE / 4, start.elapsed()))
    })();
    Ok(told(made)?)
}

/// How long the painting for a clip takes, without FFmpeg: `--pace out.txt seconds`.
pub fn pace(args: &[String]) -> Result<()> {
    let [out, length] = args else { anyhow::bail!("--pace out.txt seconds") };
    let start = std::time::Instant::now();
    let (tape, frames) = (demo_tape(length.parse()?, crate::settings::Look::Panel), (length.parse::<f64>()? * 30.0) as i64);
    crate::burn::paint_only(&tape, &Default::default(), 1000.0 + length.parse::<f64>()?, frames)?;
    std::fs::write(out, format!("{frames} pictures, {:?}", start.elapsed()))?;
    Ok(())
}

fn demo_tape(length: f64, look: Look) -> Tape {
    use crate::burn::{Placed, Spot};
    let mut tape = Tape::default();
    tape.lyrics.insert("demo".into(), Arc::new(demo::lyrics()));
    for i in 0..(length * 2.0) as i32 + 8 {
        tape.history.note(1000.0 + i as f64 / 2.0, "demo", i as f64 / 2.0 + 3.0, true);
    }
    let now = demo::now(3.0);
    tape.songs.insert("demo".into(), hindsight::Song { meta: now.song.clone(), art: Some(Arc::new(demo::art())), cover: std::env::var_os("COVER").map(Into::into) });
    let screen = windows::Win32::Foundation::RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
    tape.placed = Some(Placed {
        overlay: Some((look, Spot { screen, at: (1400, 420), scale: 1.0, w: 460.0, h: 560.0 })),
        island: Some(Spot { screen, at: (700, 0), scale: 1.0, w: 520.0, h: 290.0 }),
        docked: false,
        up: false,
    });
    tape
}
