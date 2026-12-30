//! Puts the overlay and the island into a clip, where they were on the screen while it was recorded.
//! It uses the FFmpeg that Hindsight comes with, and leaves the clip itself as it was.
use crate::draw::{Painter, Rect};
use crate::hindsight::Tape;
use crate::motion::{Frame, Reel};
use crate::lyrics::Timing;
use crate::looks::{self, Backdrop, Island, List, Scene};
use crate::settings::{Look, Settings};
use anyhow::{bail, ensure, Context, Result};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, IDLE_PRIORITY_CLASS, THREAD_PRIORITY_BELOW_NORMAL};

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

fn run(ffmpeg: &Path, heavy: bool) -> Command {
    let mut c = Command::new(ffmpeg);
    // Nothing here is worth a stutter in a game, above all when the processor does the encoding
    let priority = if heavy { IDLE_PRIORITY_CLASS } else { BELOW_NORMAL_PRIORITY_CLASS };
    c.creation_flags(CREATE_NO_WINDOW.0 | priority.0).args(["-hide_banner", "-nostdin"]);
    c
}

/// The frame rate a clip was meant to have. A recorder skips pictures when the computer is too busy,
/// and then the clip has a little less. Repeating the one before fills those gaps.
fn rate_in(said: &str) -> Option<u32> {
    let line = said.lines().find(|l| l.contains("Video:"))?;
    let number = |unit: &str| line.split(", ").find_map(|p| p.trim().split_once(unit)?.0.parse::<f64>().ok());
    let (has, meant) = (number(" fps")?, number(" tbr")?);
    // Not for clips whose rate isn't steady at all
    ([24.0, 25.0, 30.0, 50.0, 60.0, 90.0, 120.0, 144.0, 165.0, 240.0].contains(&meant) && has <= meant && has > meant * 0.5).then_some(meant as u32)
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

/// A piece of the video that's drawn on, and what's in it: its corner and size, all even, and from
/// where in it things are drawn.
#[derive(Clone, Copy)]
struct Piece {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    scale: f32,
    inset: (f32, f32),
}

/// The game fills the screen or nearly so, which makes the video the screen at another size. In a
/// video of another shape, what was at an edge stays at that edge.
fn piece(spot: &Spot, (w, h): (u32, u32)) -> Piece {
    let s = spot.screen;
    let (sw, sh) = ((s.right - s.left).max(1) as f32, (s.bottom - s.top).max(1) as f32);
    let k = (w as f32 / sw).min(h as f32 / sh);
    let along = |at: i32, screen: f32, size: f32, video: f32| {
        let free = screen - size * spot.scale;
        let part = if free > 1.0 { (at as f32 / free).clamp(0.0, 1.0) } else { 0.0 };
        part * (video - size * spot.scale * k)
    };
    let (x, y) = (along(spot.at.0 - s.left, sw, spot.w, w as f32), along(spot.at.1 - s.top, sh, spot.h, h as f32));
    // Colors in a video are stored for two by two pixels
    let even = |v: f32| (v / 2.0).floor() as i32 * 2;
    let (left, top) = (even(x), even(y));
    let inset = (x - left as f32, y - top as f32);
    let size = |v: f32| (v / 2.0).ceil() as i32 * 2;
    let scale = spot.scale * k;
    Piece { x: left, y: top, w: size(inset.0 + spot.w * scale), h: size(inset.1 + spot.h * scale), scale, inset }
}

/// False when there was nothing to show. `part_done` hears how far it is, from 0 to 1.
pub fn burn(tape: &Tape, set: &Settings, ffmpeg: &Path, clip: &Path, end: f64, length: f64, out: &Path, part_done: &dyn Fn(f32)) -> Result<bool> {
    let placed = tape.placed.context("nothing was on the screen")?;
    let frames = (length * FPS).ceil() as i64;
    let at = |i: i64| tape.history.at(end - length + i as f64 / FPS);
    let anything = |song: &str| (set.clip_overlay && placed.overlay.is_some() && worded(tape, set, song)) || (set.clip_island && placed.island.is_some());
    if !(0..frames).step_by(15).any(|i| at(i).is_some_and(|(song, _)| anything(song))) {
        return Ok(false);
    }
    let said = run(ffmpeg, false).arg("-i").arg(clip).output()?;
    let said = String::from_utf8_lossy(&said.stderr);
    let (w, h) = size_in(&said).context("not a video")?;
    let steady = rate_in(&said).map_or("null".into(), |r| format!("fps={r}"));
    std::fs::create_dir_all(out.parent().context("no folder")?)?;
    let part = out.with_extension("part");
    // Only the pieces that are drawn on go through the pipe, one above the other. Whole pictures of
    // the screen are 8 MB each, and nearly all of that is empty.
    let overlay = placed.overlay.filter(|_| set.clip_overlay).map(|(look, spot)| (look, spot, piece(&spot, (w, h))));
    let island = placed.island.filter(|_| set.clip_island).map(|spot| (spot, piece(&spot, (w, h))));
    let pieces: Vec<Piece> = overlay.iter().map(|o| o.2).chain(island.iter().map(|i| i.1)).collect();
    let canvas = (pieces.iter().map(|p| p.w).max().unwrap_or(2), pieces.iter().map(|p| p.h).sum::<i32>());
    let mut filter = format!("[0:v]{steady}[clip];[1:v]scale=out_color_matrix=bt709:out_range=tv,format=yuva420p");
    match pieces[..] {
        [a, b] => {
            filter += &format!(",split[s][t];[s]crop={}:{}:0:0[a];[t]crop={}:{}:0:{}[b];", a.w, a.h, b.w, b.h, a.h);
            filter += &format!("[clip][a]overlay={}:{}:eof_action=pass[m];[m][b]overlay={}:{}:eof_action=pass,format=yuv420p[v]", a.x, a.y, b.x, b.y);
        }
        _ => filter += &format!("[a];[clip][a]overlay={}:{}:eof_action=pass,format=yuv420p[v]", pieces[0].x, pieces[0].y),
    }

    const ENCODERS: [&[&str]; 4] = [
        &["h264_nvenc", "-preset", "p3", "-rc", "vbr", "-cq", "20", "-b:v", "0"],
        &["h264_amf", "-quality", "balanced", "-rc", "cqp", "-qp_i", "19", "-qp_p", "21"],
        &["h264_qsv", "-global_quality", "20"],
        &["libx264", "-preset", "veryfast", "-crf", "18"],
    ];
    let mut last = String::new();
    for encoder in ENCODERS {
        let mut c = run(ffmpeg, encoder[0] == "libx264");
        c.args(["-y", "-loglevel", "error", "-i"]).arg(clip);
        // -nostdin only stops FFmpeg from reading keys; the pictures still come in through the pipe
        c.args(["-f", "rawvideo", "-pix_fmt", "bgra", "-s", &format!("{}x{}", canvas.0, canvas.1), "-r", &FPS.to_string(), "-i", "pipe:0"]);
        c.args(["-filter_complex", &filter]);
        c.args(["-map", "[v]", "-map", "0:a?", "-c:a", "copy", "-c:v"]).args(encoder).args(["-movflags", "+faststart", "-f", "mp4"]).arg(&part);
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
        let mut pipe = child.stdin.take().context("no way in")?;
        // It stops reading when it can't use this encoder, and the next one gets a turn
        let sent = draw(tape, set, &placed, (overlay, island), canvas, frames, &at, part_done, &mut pipe);
        drop(pipe);
        let done = child.wait_with_output()?;
        if done.status.success() && sent.is_ok() {
            std::fs::rename(&part, out)?;
            return Ok(true);
        }
        last = String::from_utf8_lossy(&done.stderr).lines().last().unwrap_or_default().to_string();
        if let (Err(e), true) = (sent, last.is_empty()) {
            last = e.to_string();
        }
        let _ = std::fs::remove_file(&part);
    }
    bail!("{last}")
}

/// The painting alone, to see how long it takes.
pub fn paint_only(tape: &Tape, set: &Settings, end: f64, frames: i64) -> Result<()> {
    let placed = tape.placed.context("nothing was on the screen")?;
    let over = placed.overlay.map(|(look, spot)| (look, spot, piece(&spot, (1920, 1080))));
    let top = placed.island.map(|spot| (spot, piece(&spot, (1920, 1080))));
    let canvas = (over.map_or(2, |o| o.2.w).max(top.map_or(2, |t| t.1.w)), over.map_or(0, |o| o.2.h) + top.map_or(0, |t| t.1.h));
    draw(tape, set, &placed, (over, top), canvas, frames, &|i| tape.history.at(end - (frames - i) as f64 / FPS), &|_| {}, &mut std::io::sink())
}

type Pieces = (Option<(Look, Spot, Piece)>, Option<(Spot, Piece)>);

/// How many threads paint. Most of the processor is left for the game and FFmpeg.
fn painters() -> usize {
    let all = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::env::var("PAINTERS").ok().and_then(|n| n.parse().ok()).unwrap_or((all / 2).clamp(1, 4))
}

/// Sends every picture to FFmpeg. Painting takes by far the longest, so threads take turns: each goes
/// through all of the clip, as every picture follows from the one before, but paints only its own.
#[allow(clippy::too_many_arguments)]
fn draw<'a>(tape: &'a Tape, set: &Settings, placed: &Placed, pieces: Pieces, canvas: (i32, i32), frames: i64, at: &(dyn Fn(i64) -> Option<(&'a str, f64)> + Sync), part_done: &dyn Fn(f32), pipe: &mut impl Write) -> Result<()> {
    let n = painters();
    std::thread::scope(|all| {
        let mut covers = Vec::new();
        let from: Vec<_> = (0..n).map(|k| {
            // A few pictures ahead is enough, they're big
            let (to, from) = sync_channel(3);
            let (cover_to, cover) = sync_channel(3);
            covers.push(cover_to);
            all.spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                if let Err(e) = paint(tape, set, placed, pieces, canvas, frames, at, (k as i64, n as i64), &cover, &to) {
                    let _ = to.send(Err(e));
                }
            });
            from
        }).collect();
        all.spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            play_covers(tape, set, frames, at, &covers);
        });
        for i in 0..frames {
            let picture = from[i as usize % n].recv().context("drawing stopped")??;
            if pipe.write_all(&picture).is_err() {
                // FFmpeg has stopped. That's fine when the video has ended a little before the last
                // pictures, and otherwise it says itself that it failed
                return Ok(());
            }
            if i % 15 == 0 {
                part_done(i as f32 / frames as f32);
            }
        }
        Ok(())
    })
}

/// Plays the songs' covers that move, once for all painters, and gives each the pictures for its turns.
fn play_covers<'a>(tape: &Tape, set: &Settings, frames: i64, at: &(dyn Fn(i64) -> Option<(&'a str, f64)> + Sync), to: &[SyncSender<Option<Arc<Vec<u8>>>>]) {
    let mut song = "";
    // The cover, and when it began to play
    let mut cover: Option<(Reel, i64)> = None;
    let mut picture = None;
    for i in -(FPS as i64)..frames {
        if let Some((key, _)) = at(i) {
            if key != song {
                (song, picture) = (key, None);
                let file = tape.songs.get(key).and_then(|s| s.cover.as_ref()).filter(|_| set.moving_covers);
                cover = file.and_then(|f| Reel::open(f).ok()).map(|r| (r, i));
            }
            if let Some((reel, from)) = &mut cover {
                match reel.go_to((i - *from) as f64 / FPS) {
                    Ok(false) => {}
                    Ok(true) => picture = reel.frame().cloned().map(Arc::new),
                    // One that can't be played leaves the still cover
                    Err(_) => (cover, picture) = (None, None),
                }
            }
        }
        if i >= 0 && to[i as usize % to.len()].send(picture.clone()).is_err() {
            return;
        }
    }
}

/// Paints every `n`th picture, from number `k`.
#[allow(clippy::too_many_arguments)]
fn paint<'a>(tape: &'a Tape, set: &Settings, placed: &Placed, (over, top): Pieces, canvas: (i32, i32), frames: i64, at: &(dyn Fn(i64) -> Option<(&'a str, f64)> + Sync), (k, n): (i64, i64), covers: &Receiver<Option<Arc<Vec<u8>>>>, to: &SyncSender<Result<Vec<u8>>>) -> Result<()> {
    let mut p = Painter::new(set.overlay_look.font.family(), false)?;
    p.case = set.case;
    let (mut list, mut back, mut island) = (List::default(), Backdrop::default(), Island::default());
    (island.docked, island.up) = (placed.docked, placed.up);
    let (mut song, mut id) = ("", 0);
    // It runs a second ahead first, so everything is in place when the clip starts
    for i in -(FPS as i64)..frames {
        let mine = i >= 0 && i % n == k;
        (p.dry, back.dry) = (!mine, !mine);
        p.begin_pixels(canvas.0, canvas.1)?;
        let cover = if mine { covers.recv().ok().flatten() } else { None };
        if let Some((key, time)) = at(i) {
            if key != song {
                (song, id) = (key, id + 1);
            }
            let moving = cover.map(|bgra| Frame { n: (id << 32) + (i + FPS as i64) as u64, bgra: bgra.to_vec(), shown: 1.0 });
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
                moving: moving.as_ref(),
                o: &set.overlay_look,
                i: &set.island_look,
                trim: set.trim_feat,
                mouse: None,
                dt: 1.0 / FPS as f32,
                clock: i as f32 / FPS as f32,
            };
            back.advance(&scene, &set.motion);
            if let Some((look, spot, piece)) = over.as_ref().filter(|_| worded(tape, set, key)) {
                p.put(piece.scale, piece.inset);
                p.clip(Rect::new(0.0, 0.0, spot.w, spot.h));
                match look {
                    Look::Glass => looks::glass(&mut p, &mut list, &back, &scene, spot.w),
                    Look::Panel => looks::panel(&mut p, &mut list, &back, &scene, spot.w, spot.h),
                    _ => looks::floating(&mut p, &mut list, &back, &scene, spot.w, spot.h),
                };
                p.unclip();
            }
            if let Some((spot, piece)) = &top {
                p.put(piece.scale, (piece.inset.0, piece.inset.1 + over.map_or(0, |o| o.2.h) as f32));
                p.clip(Rect::new(0.0, 0.0, spot.w, spot.h));
                island.draw(&mut p, &back, &scene);
                p.unclip();
            }
        }
        ensure!(p.end(), "drawing stopped");
        if mine {
            let mut picture = Vec::new();
            p.straight(&mut picture);
            if to.send(Ok(picture)).is_err() {
                // FFmpeg has stopped
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::rate_in;

    #[test]
    fn a_clip_gets_the_rate_it_was_meant_to_have() {
        let said = |fps: &str, tbr: &str| format!("Input #0\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1920x1080 [SAR 1:1 DAR 16:9], 14246 kb/s, {fps} fps, {tbr} tbr, 15360 tbn (default)\n");
        assert_eq!(rate_in(&said("119.53", "120")), Some(120));
        assert_eq!(rate_in(&said("60", "60")), Some(60));
        // These keep their own timing
        for (fps, tbr) in [("59.94", "59.94"), ("41.2", "1k"), ("20", "120"), ("30", "90k")] {
            assert_eq!(rate_in(&said(fps, tbr)), None, "{fps} {tbr}");
        }
    }
}
