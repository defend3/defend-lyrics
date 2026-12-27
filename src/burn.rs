//! Puts the overlay and the island into a clip, where they were on the screen while it was recorded.
//! It uses the FFmpeg that Hindsight comes with, and leaves the clip itself as it was.
use crate::draw::Painter;
use crate::hindsight::Tape;
use crate::lyrics::Timing;
use crate::looks::{self, Backdrop, Island, List, Scene};
use crate::settings::{Look, Settings};
use anyhow::{bail, ensure, Context, Result};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, IDLE_PRIORITY_CLASS};

/// Where one of them was: its corner on the screen, its scale, and its size in units.
#[derive(Debug, Clone, Copy)]
pub struct Spot {
    pub screen: RECT,
    pub at: (i32, i32),
    pub scale: f32,
    pub w: f32,
    pub h: f32,
}

/// What was on the screen.
#[derive(Debug, Clone, Copy, Default)]
pub struct Placed {
    pub overlay: Option<(Look, Spot)>,
    pub island: Option<Spot>,
    pub docked: bool,
    pub up: bool,
}

const FPS: f64 = 30.0;

fn run(ffmpeg: &Path) -> Command {
    let mut c = Command::new(ffmpeg);
    // Nothing here is worth a stutter in a game
    c.creation_flags(CREATE_NO_WINDOW.0 | IDLE_PRIORITY_CLASS.0).args(["-hide_banner", "-nostdin"]);
    c
}

/// A video's width and height, from what FFmpeg says about it.
pub fn size_in(said: &str) -> Option<(u32, u32)> {
    let line = said.lines().find(|l| l.contains("Video:"))?;
    line.split([' ', ',']).find_map(|word| {
        let (w, h) = word.split_once('x')?;
        let (w, h) = (w.parse().ok()?, h.parse().ok()?);
        (w >= 64 && h >= 64).then_some((w, h))
    })
}

/// Whether the overlay shows for a song.
fn worded(tape: &Tape, set: &Settings, song: &str) -> bool {
    !set.overlay_look.hide_unsynced || tape.lyrics.get(song).is_some_and(|l| l.timing != Timing::None)
}

/// False when there was nothing to show.
pub fn burn(tape: &Tape, set: &Settings, ffmpeg: &Path, clip: &Path, end: f64, length: f64, out: &Path) -> Result<bool> {
    let placed = tape.placed.context("nothing was on the screen")?;
    let frames = (length * FPS).ceil() as i64;
    let at = |i: i64| tape.history.at(end - length + i as f64 / FPS);
    let anything = |song: &str| (set.clip_overlay && placed.overlay.is_some() && worded(tape, set, song)) || (set.clip_island && placed.island.is_some());
    if !(0..frames).step_by(15).any(|i| at(i).is_some_and(|(song, _)| anything(song))) {
        return Ok(false);
    }
    let said = run(ffmpeg).arg("-i").arg(clip).output()?;
    let (w, h) = size_in(&String::from_utf8_lossy(&said.stderr)).context("not a video")?;
    std::fs::create_dir_all(out.parent().context("no folder")?)?;
    let part = out.with_extension("part");

    const ENCODERS: [&[&str]; 4] = [
        &["h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "20", "-b:v", "0"],
        &["h264_amf", "-quality", "quality", "-rc", "cqp", "-qp_i", "19", "-qp_p", "21"],
        &["h264_qsv", "-global_quality", "20"],
        &["libx264", "-preset", "veryfast", "-crf", "18"],
    ];
    let mut last = String::new();
    for encoder in ENCODERS {
        let mut c = run(ffmpeg);
        c.args(["-y", "-loglevel", "error", "-i"]).arg(clip);
        // -nostdin only stops FFmpeg from reading keys; the pictures still come in through the pipe
        c.args(["-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{w}x{h}"), "-r", &FPS.to_string(), "-i", "pipe:0"]);
        c.args(["-filter_complex", "[1:v]scale=out_color_matrix=bt709:out_range=tv,format=yuva420p[words];[0:v][words]overlay=eof_action=pass,format=yuv420p[v]"]);
        c.args(["-map", "[v]", "-map", "0:a?", "-c:a", "copy", "-c:v"]).args(encoder).args(["-movflags", "+faststart", "-f", "mp4"]).arg(&part);
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
        let mut pipe = child.stdin.take().context("no way in")?;
        // It stops reading when it can't use this encoder, and the next one gets a turn
        let sent = draw(tape, set, &placed, (w, h), frames, &at, &mut pipe);
        drop(pipe);
        let done = child.wait_with_output()?;
        if done.status.success() && sent.is_ok() {
            std::fs::rename(&part, out)?;
            return Ok(true);
        }
        last = String::from_utf8_lossy(&done.stderr).lines().last().unwrap_or_default().to_string();
        let _ = std::fs::remove_file(&part);
    }
    bail!("{last}")
}

fn draw<'a>(tape: &'a Tape, set: &Settings, placed: &Placed, (w, h): (u32, u32), frames: i64, at: &dyn Fn(i64) -> Option<(&'a str, f64)>, pipe: &mut impl Write) -> Result<()> {
    let mut p = Painter::new(set.overlay_look.font.family(), false)?;
    p.case = set.case;
    let (mut list, mut back, mut island) = (List::default(), Backdrop::default(), Island::default());
    (island.docked, island.up) = (placed.docked, placed.up);
    // The game fills the screen or nearly so, which makes the video the screen at another size.
    // In a video of another shape, what was at an edge stays at that edge.
    let place = |spot: &Spot| {
        let s = spot.screen;
        let (sw, sh) = ((s.right - s.left).max(1) as f32, (s.bottom - s.top).max(1) as f32);
        let k = (w as f32 / sw).min(h as f32 / sh);
        let along = |at: i32, screen: f32, size: f32, video: f32| {
            let free = screen - size * spot.scale;
            let part = if free > 1.0 { (at as f32 / free).clamp(0.0, 1.0) } else { 0.0 };
            part * (video - size * spot.scale * k)
        };
        (spot.scale * k, (along(spot.at.0 - s.left, sw, spot.w, w as f32), along(spot.at.1 - s.top, sh, spot.h, h as f32)))
    };
    let (mut song, mut id) = ("", 0);
    let mut picture = Vec::new();
    // It runs a second ahead first, so everything is in place when the clip starts
    for i in -(FPS as i64)..frames {
        p.begin_pixels(w as i32, h as i32)?;
        if let Some((key, time)) = at(i) {
            if key != song {
                (song, id) = (key, id + 1);
            }
            let found = tape.songs.get(key);
            let now = found.map(|f| f.now(time));
            let scene = Scene {
                now: now.as_ref(),
                time,
                lyrics: tape.lyrics.get(key).map(|l| &**l),
                lyrics_id: id,
                searching: false,
                failed: false,
                art: found.and_then(|f| f.art.as_ref()),
                o: &set.overlay_look,
                i: &set.island_look,
                trim: set.trim_feat,
                mouse: None,
                dt: 1.0 / FPS as f32,
                clock: i as f32 / FPS as f32,
            };
            back.advance(&scene, &set.motion);
            if let Some((look, spot)) = placed.overlay.as_ref().filter(|_| set.clip_overlay && worded(tape, set, key)) {
                let (scale, origin) = place(spot);
                p.put(scale, origin);
                match look {
                    Look::Glass => looks::glass(&mut p, &mut list, &back, &scene, spot.w),
                    Look::Panel => looks::panel(&mut p, &mut list, &back, &scene, spot.w, spot.h),
                    _ => looks::floating(&mut p, &mut list, &back, &scene, spot.w, spot.h),
                };
            }
            if let Some(spot) = placed.island.as_ref().filter(|_| set.clip_island) {
                let (scale, origin) = place(spot);
                p.put(scale, origin);
                island.draw(&mut p, &back, &scene);
            }
        }
        ensure!(p.end(), "drawing stopped");
        if i >= 0 {
            p.straight(&mut picture);
            pipe.write_all(&picture)?;
        }
    }
    Ok(())
}
