//! Covers that move. Apple Music has a short looping video for many albums, and names it on the
//! album's public web page. Nothing is signed in to, and no key is used.
use crate::lyrics::align::norm;
use crate::lyrics::sources::{agent, clean_title, Meta};
use anyhow::{bail, Context, Result};
use std::path::PathBuf;

const WEB: &str = "https://music.apple.com/us";
/// Covers are drawn small, so the smallest versions do.
const WIDTH: u32 = 360;
/// How many are kept, at half a megabyte or so each.
const KEPT: usize = 60;

fn page(url: &str, query: Option<&str>) -> Result<String> {
    let mut req = agent().get(url).header("User-Agent", concat!("Mozilla/5.0 (compatible; lyrisle/", env!("CARGO_PKG_VERSION"), ")"));
    if let Some(q) = query {
        req = req.query("term", q);
    }
    let mut res = req.call()?;
    if res.status().as_u16() != 200 {
        bail!("HTTP {}", res.status());
    }
    Ok(res.body_mut().with_config().limit(8 << 20).read_to_string()?)
}

/// The albums a search page links to: their name in the link, their number, and whether it's for a song on it.
fn links(html: &str) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = vec![];
    for part in html.split("music.apple.com/us/album/").skip(1) {
        let link = part.split(['"', '\'', '<', ' ', '\\']).next().unwrap_or_default();
        let Some((name, rest)) = link.split_once('/') else { continue };
        let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let song = rest[id.len()..].starts_with("?i=");
        if !id.is_empty() && !out.iter().any(|o| o.1 == id && o.2 == song) {
            out.push((name.into(), id, song));
        }
    }
    out
}

/// An album's name without "(Deluxe)", "- Single" and the like.
fn plain(album: &str) -> String {
    let short = album.trim().trim_end_matches(" - Single").trim_end_matches(" - EP");
    let short = short.split(['(', '[']).next().filter(|s| !s.trim().is_empty()).unwrap_or(short);
    norm(short)
}

/// The album pages worth looking at, the album that's playing first.
fn candidates(html: &str, m: &Meta) -> Vec<String> {
    let (title, album) = (norm(&clean_title(&m.title)), plain(&m.album));
    let all = links(html);
    let same = |name: &str| {
        let name = norm(name);
        !album.is_empty() && (name == album || name.strip_prefix(&album).is_some_and(|r| ["single", "ep", "deluxe"].iter().any(|s| r.starts_with(s))))
    };
    let mut out: Vec<String> = vec![];
    let albums = all.iter().filter(|(n, _, song)| !song && same(n));
    let songs = all.iter().filter(|(n, _, song)| *song && !title.is_empty() && norm(n).starts_with(&title));
    for (_, id, _) in albums.take(4).chain(songs.take(2)) {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&#39;", "'").replace("&quot;", "\"")
}

/// The album's name and artist, from the page's title: "Name - Album by Artist - Apple Music".
fn about(html: &str) -> Option<(String, String)> {
    let title = unescape(html.split("<title").nth(1)?.split_once('>')?.1.split("</title>").next()?);
    let title = title.trim().trim_start_matches('\u{200e}').trim_end_matches(" - Apple Music");
    let (name, artist) = title.rsplit_once(" by ")?;
    let name = name.trim_end_matches("Album").trim_end_matches("Single").trim_end_matches("EP").trim_end_matches(" - ");
    Some((name.trim().into(), artist.into()))
}

/// Compilations and DJ mixes have the song too, but their cover is someone else's.
fn by_same(a: &str, b: &str) -> bool {
    let first = |s: &str| norm(s.split(", ").next().unwrap_or(s).split(" & ").next().unwrap_or(s));
    let (whole_a, whole_b) = (norm(a), norm(b));
    !whole_a.is_empty() && !whole_b.is_empty() && (whole_a == whole_b || (!first(a).is_empty() && first(a) == first(b)))
}

/// The video of an album page's own cover, rather than one of another album it links to.
fn video(html: &str) -> Option<String> {
    let tag = html.split("<amp-ambient-video").nth(1)?.split('>').next()?;
    let url = tag.split("src=\"").nth(1)?.split('"').next()?;
    url.contains(".m3u8").then(|| unescape(url))
}

fn join(base: &str, url: &str) -> String {
    if url.starts_with("https://") { url.into() } else { format!("{}/{url}", base.rsplit_once('/').map_or(base, |b| b.0)) }
}

/// The smallest square version that's big enough, of the kind every Windows can play.
fn version(list: &str) -> Option<&str> {
    let mut lines = list.lines();
    let mut best: Option<(u32, u64, &str)> = None;
    while let Some(line) = lines.next() {
        let Some(about) = line.strip_prefix("#EXT-X-STREAM-INF:").filter(|a| a.contains("\"avc1")) else { continue };
        let after = |key: &str| about.split(key).nth(1).map(|v| v.chars().take_while(|c| c.is_ascii_digit() || *c == 'x').collect::<String>());
        let size = after("RESOLUTION=")?;
        let rate = after(",BANDWIDTH=").and_then(|b| b.parse().ok()).unwrap_or(u64::MAX);
        let (w, h) = size.split_once('x')?;
        let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
        let url = lines.next()?.trim();
        if w == h && w >= WIDTH && best.is_none_or(|b| (w, rate) < (b.0, b.1)) {
            best = Some((w, rate, url));
        }
    }
    best.map(|b| b.2)
}

/// The one file all the pieces of a version are in.
fn file(list: &str) -> Option<&str> {
    list.split("#EXT-X-MAP:URI=\"").nth(1)?.split('"').next()
}

fn folder() -> PathBuf {
    crate::cache::dir("LOCALAPPDATA").join("covers")
}

fn saved_as(m: &Meta) -> String {
    format!("moving cover {}\n{}", norm(&m.artist), if m.album.is_empty() { norm(&m.title) } else { norm(&m.album) })
}

/// Whether two songs have the same cover: they're on one album, or they're the same song.
fn one_cover(a: &Meta, b: &Meta) -> bool {
    a.album == b.album && if a.album.is_empty() { a.title == b.title && a.artist == b.artist } else { a.artist == b.artist || by_same(&a.artist, &b.artist) }
}

/// The song's cover video on this computer, or none when its album has none. Found ones are kept.
pub fn find(m: &Meta) -> Result<Option<PathBuf>> {
    let key = saved_as(m);
    if let Some(name) = crate::cache::read(&key, 30) {
        let path = folder().join(&name);
        if !name.is_empty() && path.is_file() {
            return Ok(Some(path));
        }
        if name.is_empty() && crate::cache::read(&key, 2).is_some() {
            return Ok(None);
        }
    }
    let Some((id, list)) = search(m)? else {
        crate::cache::write(&key, "");
        return Ok(None);
    };
    let name = format!("{id}.mp4");
    let path = folder().join(&name);
    if !path.is_file() {
        let small = join(&list, version(&page(&list, None)?).context("no version of the cover will do")?);
        let url = join(&small, file(&page(&small, None)?).context("the cover's file isn't named")?);
        let mut res = agent().get(&url).call()?;
        if res.status().as_u16() != 200 {
            bail!("HTTP {}", res.status());
        }
        let video = res.body_mut().with_config().limit(24 << 20).read_to_vec()?;
        std::fs::create_dir_all(folder())?;
        // Under its real name only once it's whole
        let part = path.with_extension("part");
        std::fs::write(&part, video)?;
        std::fs::rename(&part, &path)?;
        tidy();
    }
    crate::cache::write(&key, &name);
    Ok(Some(path))
}

/// The album's number and its video's list of versions.
fn search(m: &Meta) -> Result<Option<(String, String)>> {
    if m.title.is_empty() || m.artist.is_empty() {
        return Ok(None);
    }
    let mut seen: Vec<String> = vec![];
    // The album that's playing has been found, and that page's cover doesn't move
    let mut still = false;
    let title = clean_title(&m.title);
    for words in [Some(&title), Some(&m.album).filter(|a| !a.is_empty() && plain(a) != norm(&title))].into_iter().flatten() {
        for id in candidates(&page(&format!("{WEB}/search"), Some(&format!("{} {words}", m.artist)))?, m) {
            if seen.contains(&id) {
                continue;
            }
            let html = page(&format!("{WEB}/album/{id}"), None)?;
            seen.push(id.clone());
            let Some((name, artist)) = about(&html) else { continue };
            if !by_same(&artist, &m.artist) {
                continue;
            }
            // There can be more pages for one album, like the clean one, and only some have the video.
            // Another album's cover won't do though.
            let own = !m.album.is_empty() && plain(&name) == plain(&m.album);
            if still && !own {
                continue;
            }
            if let Some(v) = video(&html) {
                return Ok(Some((id, v)));
            }
            still |= own;
        }
    }
    Ok(None)
}

/// Lets go of the ones that were fetched longest ago.
fn tidy() {
    let mut all: Vec<_> = std::fs::read_dir(folder()).into_iter().flatten().flatten().filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    all.sort();
    for (_, path) in all.iter().rev().skip(KEPT) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(windows)]
pub use playing::{Cover, Frame, Reel, SIDE};

#[cfg(windows)]
mod playing {
    use super::*;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// Pictures are made this wide and high, which is plenty for a cover on the island.
    pub const SIDE: usize = 180;
    const FIRST: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

    pub struct Frame {
        /// Tells pictures apart.
        pub n: u64,
        pub bgra: Vec<u8>,
        /// How far it has faded in over the still cover.
        pub shown: f32,
    }

    /// A video that plays over and over.
    pub struct Reel {
        path: PathBuf,
        reader: IMFSourceReader,
        size: (usize, usize),
        stride: usize,
        /// The time it plays, over all its rounds, of the picture before `next`.
        frame: Option<Vec<u8>>,
        next: Option<(f64, Vec<u8>)>,
        /// When this round started, and the time in the video of its first and latest pictures.
        round: f64,
        first: Option<f64>,
        last: f64,
    }

    impl Reel {
        pub fn open(path: &Path) -> Result<Self> {
            let reader = reader(path)?;
            let (size, stride) = layout(&reader)?;
            Ok(Self { path: path.into(), reader, size, stride, frame: None, next: None, round: 0.0, first: None, last: 0.0 })
        }

        /// The next picture and its time, starting over at the end.
        fn read(&mut self) -> Result<(f64, Vec<u8>)> {
            let mut ends = 0;
            loop {
                let (mut flags, mut time, mut sample) = (0u32, 0i64, None);
                unsafe { self.reader.ReadSample(FIRST, 0, None, Some(&mut flags), Some(&mut time), Some(&mut sample))? };
                // The decoder only knows the real layout once it has seen a picture
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    (self.size, self.stride) = layout(&self.reader)?;
                }
                if let Some(s) = sample {
                    self.last = time as f64 / 1e7;
                    // Some videos' clocks don't start at nothing
                    let first = *self.first.get_or_insert(self.last);
                    return Ok((self.round + (self.last - first).max(0.0), self.picture(&s)?));
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    ends += 1;
                    anyhow::ensure!(ends < 2, "nothing in it");
                    // The last picture gets as long as any other
                    self.round += self.first.take().map_or(0.0, |f| (self.last - f).max(0.0)) + 1.0 / 30.0;
                    // Opened again rather than wound back: these videos come in pieces without an index,
                    // which winding back needs
                    self.reader = reader(&self.path)?;
                    (self.size, self.stride) = layout(&self.reader)?;
                }
                anyhow::ensure!(flags & MF_SOURCE_READERF_ERROR.0 as u32 == 0, "it can't be read");
            }
        }

        fn picture(&self, sample: &IMFSample) -> Result<Vec<u8>> {
            unsafe {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut start, mut len) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut start, None, Some(&mut len))?;
                let out = shrink(std::slice::from_raw_parts(start, len as usize), self.stride, self.size);
                buffer.Unlock()?;
                out.context("a cut off picture")
            }
        }

        /// The picture for a time, which only goes forward. True when it's a new one.
        pub fn go_to(&mut self, t: f64) -> Result<bool> {
            let mut new = false;
            loop {
                if self.next.is_none() {
                    self.next = Some(self.read()?);
                }
                if self.frame.is_some() && self.next.as_ref().is_some_and(|n| n.0 > t) {
                    return Ok(new);
                }
                self.frame = self.next.take().map(|n| n.1);
                new = true;
            }
        }

        pub fn frame(&self) -> Option<&Vec<u8>> {
            self.frame.as_ref()
        }

        /// Seconds until the picture after `t`.
        fn wait(&self, t: f64) -> f64 {
            self.next.as_ref().map_or(0.0, |n| (n.0 - t).clamp(0.0, 0.2))
        }
    }

    fn reader(path: &Path) -> Result<IMFSourceReader> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(FIRST, true)?;
            let want = MFCreateMediaType()?;
            want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader.SetCurrentMediaType(FIRST, None, &want)?;
            Ok(reader)
        }
    }

    /// The size of what's to be seen, and how many bytes a row takes.
    fn layout(reader: &IMFSourceReader) -> Result<((usize, usize), usize)> {
        unsafe {
            let is = reader.GetCurrentMediaType(FIRST)?;
            let size = is.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let full = ((size >> 32) as usize, size as u32 as usize);
            let stride = is.GetUINT32(&MF_MT_DEFAULT_STRIDE).ok().map(|s| s as i32).filter(|s| *s > 0).map_or(full.0, |s| s as usize);
            // Decoders work in blocks of 16, so there can be rows at the bottom that aren't part of the picture
            let mut seen = MFVideoArea::default();
            let bytes = std::slice::from_raw_parts_mut((&raw mut seen).cast::<u8>(), size_of::<MFVideoArea>());
            let known = is.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None).is_ok();
            let (w, h) = (seen.Area.cx as usize, seen.Area.cy as usize);
            let size = if known && w >= 16 && h >= 16 { (w.min(full.0), h.min(full.1)) } else { full };
            anyhow::ensure!(size.0 >= 16 && size.1 >= 16 && stride >= size.0, "no picture");
            Ok((size, stride))
        }
    }

    /// Averages the pixels under each one of a smaller picture, which looks smoother than picking some.
    /// They come as NV12: brightness for every pixel, then two colors for every two by two of them.
    pub fn shrink(px: &[u8], stride: usize, (w, h): (usize, usize)) -> Option<Vec<u8>> {
        // Half as many rows of colors as of brightness, rows that aren't part of the picture included
        let rows = px.len() / stride * 2 / 3;
        if rows < h || stride < w {
            return None;
        }
        let colors = &px[stride * rows..];
        let mean = |from: &[u8], x: (usize, usize), y: (usize, usize), step: usize| {
            let sum: u32 = (y.0..y.1).map(|y| (x.0..x.1).map(|x| from[y * stride + x * step] as u32).sum::<u32>()).sum();
            sum as f32 / ((x.1 - x.0) * (y.1 - y.0)) as f32
        };
        let span = |i: usize, all: usize| (i * all / SIDE, ((i + 1) * all / SIDE).max(i * all / SIDE + 1));
        let mut out = Vec::with_capacity(SIDE * SIDE * 4);
        for y in 0..SIDE {
            for x in 0..SIDE {
                let l = (mean(px, span(x, w), span(y, h), 1) - 16.0) * 1.1644;
                let (cx, cy) = (span(x, w / 2), span(y, h / 2));
                let (u, v) = (mean(colors, cx, cy, 2) - 128.0, mean(&colors[1..], cx, cy, 2) - 128.0);
                let c = [l + 2.1124 * u, l - 0.2132 * u - 0.5329 * v, l + 1.7927 * v];
                out.extend(c.map(|c| c.round().clamp(0.0, 255.0) as u8));
                out.push(255);
            }
        }
        Some(out)
    }

    #[derive(Default)]
    struct Shared {
        song: Option<Meta>,
        /// Until when pictures are wanted.
        wanted: Option<Instant>,
        file: Option<PathBuf>,
        frame: Option<(u64, Arc<Vec<u8>>, Instant)>,
        state: State,
    }

    #[derive(Default, Clone, Copy, PartialEq)]
    pub enum State {
        #[default]
        Idle,
        Looking,
        Moves,
        Still,
        Failed,
    }

    /// The moving cover of the song that's playing, looked up and played on a thread of its own.
    #[derive(Clone, Default)]
    pub struct Cover(Arc<Mutex<Shared>>);

    impl Cover {
        /// `fixed` is a video to play for every song, to try things without the internet.
        pub fn start(fixed: Option<PathBuf>) -> Self {
            let me = Self::default();
            let it = me.clone();
            std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                it.run(fixed);
            });
            me
        }

        /// Says what's playing. `None` turns it off.
        pub fn follow(&self, song: Option<&Meta>) {
            let mut s = self.0.lock().unwrap();
            let same = match (&s.song, song) {
                (Some(a), Some(b)) => one_cover(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                *s = Shared { song: song.cloned(), wanted: s.wanted, ..Default::default() };
            }
        }

        /// The picture to show now. Asking keeps it playing for a moment more, unless the music is paused.
        pub fn frame(&self, playing: bool) -> Option<(u64, Arc<Vec<u8>>, f32)> {
            let mut s = self.0.lock().unwrap();
            if playing {
                s.wanted = Some(Instant::now() + Duration::from_millis(400));
            }
            s.frame.as_ref().map(|(n, px, since)| (*n, px.clone(), (since.elapsed().as_secs_f32() / 0.5).min(1.0)))
        }

        pub fn file(&self) -> Option<PathBuf> {
            self.0.lock().unwrap().file.clone()
        }

        pub fn says(&self) -> &'static str {
            match self.0.lock().unwrap().state {
                State::Idle => "Nothing is playing.",
                State::Looking => "Looking for this song's…",
                State::Moves => "This song's cover moves.",
                State::Still => "This song's album doesn't have one.",
                State::Failed => "This song's couldn't be fetched or played.",
            }
        }

        fn run(&self, fixed: Option<PathBuf>) {
            let same = |a: &Meta, b: &Option<Meta>| b.as_ref().is_some_and(|b| one_cover(a, b));
            let mut done: Option<Meta> = None;
            // After something went wrong: for which song, how often, and when to try again
            let mut failed: Option<(Meta, u32, Instant)> = None;
            loop {
                std::thread::sleep(Duration::from_millis(150));
                let song = self.0.lock().unwrap().song.clone();
                let Some(song) = song else {
                    done = None;
                    continue;
                };
                if same(&song, &done) {
                    continue;
                }
                failed = failed.filter(|f| one_cover(&song, &f.0));
                if failed.as_ref().is_some_and(|f| Instant::now() < f.2) {
                    continue;
                }
                // Skipping through songs shouldn't look every one of them up
                std::thread::sleep(Duration::from_millis(500));
                if !same(&song, &self.0.lock().unwrap().song) {
                    continue;
                }
                let tell = |state, file: Option<PathBuf>| {
                    let mut s = self.0.lock().unwrap();
                    if same(&song, &s.song) {
                        (s.state, s.file) = (state, file);
                    }
                };
                tell(State::Looking, None);
                match fixed.clone().map_or_else(|| find(&song), |f| Ok(Some(f))) {
                    Ok(Some(path)) => {
                        tell(State::Moves, Some(path.clone()));
                        if self.play(&path, &song).is_ok() {
                            // Another song took over
                            continue;
                        }
                        // It's fetched again, in case the file is what's wrong
                        if fixed.is_none() {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                    Ok(None) => {
                        tell(State::Still, None);
                        done = Some(song);
                        continue;
                    }
                    Err(_) => {}
                }
                tell(State::Failed, None);
                let times = failed.as_ref().map_or(0, |f| f.1) + 1;
                if times >= 6 {
                    // It won't work this time around
                    done = Some(song);
                    continue;
                }
                failed = Some((song, times, Instant::now() + Duration::from_secs(10 * times.min(12) as u64)));
            }
        }

        fn play(&self, path: &Path, song: &Meta) -> Result<()> {
            let mut reel = Reel::open(path)?;
            let (mut t, mut before, mut n) = (0.0, Instant::now(), 0u64);
            // Pictures of different songs shouldn't pass for each other
            let first = path.to_string_lossy().bytes().fold(7u64, |h, b| h.wrapping_mul(1099511628211) ^ b as u64) << 24;
            loop {
                let wanted = {
                    let s = self.0.lock().unwrap();
                    if !s.song.as_ref().is_some_and(|b| one_cover(song, b)) {
                        return Ok(());
                    }
                    s.wanted.is_some_and(|w| w > Instant::now())
                };
                if !wanted {
                    // Nobody is looking, so it holds still
                    std::thread::sleep(Duration::from_millis(60));
                    before = Instant::now();
                    continue;
                }
                t += before.elapsed().as_secs_f64().min(0.25);
                before = Instant::now();
                if reel.go_to(t)? {
                    n += 1;
                    let px = Arc::new(reel.frame().cloned().unwrap_or_default());
                    let mut s = self.0.lock().unwrap();
                    if s.song.as_ref().is_some_and(|b| one_cover(song, b)) {
                        let since = s.frame.as_ref().map_or_else(Instant::now, |f| f.2);
                        s.frame = Some((first | n, px, since));
                    }
                }
                std::thread::sleep(Duration::from_secs_f64(reel.wait(t).max(0.004)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, album: &str) -> Meta {
        Meta { title: title.into(), artist: artist.into(), album: album.into(), duration: 0.0 }
    }

    #[test]
    fn the_playing_album_comes_first() {
        let html = r#"<a href="https://music.apple.com/us/album/you-was-right/1116298635?i=1116298901">x</a>
            "https://music.apple.com/us/album/i-can-drive/1142356606?i=1142356817" "https://music.apple.com/us/album/sanguine-paradise-single/1459322716"
            "https://music.apple.com/us/album/blinding-lights/1488408555?i=1" "https://music.apple.com/us/album/after-hours-deluxe/1505683624""#;
        assert_eq!(candidates(html, &song("You Was Right", "Lil Uzi Vert", "Lil Uzi Vert vs. The World")), ["1116298635"]);
        assert_eq!(candidates(html, &song("Blinding Lights", "The Weeknd", "After Hours")), ["1505683624", "1488408555"]);
        assert_eq!(candidates(html, &song("Sanguine Paradise", "Lil Uzi Vert", "Sanguine Paradise")), ["1459322716"]);
        assert!(candidates(html, &song("Something Else", "Who", "")).is_empty());
    }

    #[test]
    fn songs_on_one_album_share_a_cover() {
        let on = |t, a, al| song(t, a, al);
        assert!(one_cover(&on("One", "Drake", "Her Loss"), &on("Two", "Drake, 21 Savage", "Her Loss")));
        assert!(!one_cover(&on("One", "Drake", "Her Loss"), &on("Two", "Drake", "Views")));
        assert!(!one_cover(&on("One", "Drake", "Hits"), &on("Two", "Future", "Hits")));
        assert!(!one_cover(&on("One", "Drake", ""), &on("Two", "Drake", "")));
        assert!(one_cover(&on("One", "Drake", ""), &on("One", "Drake", "")));
    }

    #[test]
    fn a_page_tells_whose_album_it_is() {
        let html = "<title>\u{200e}Lil Uzi Vert Vs. The World - Album by Lil Uzi Vert - Apple Music</title>";
        assert_eq!(about(html).unwrap(), ("Lil Uzi Vert Vs. The World".into(), "Lil Uzi Vert".into()));
        assert_eq!(about("<title>Stand by Me - Single by A &amp; B - Apple Music</title>").unwrap(), ("Stand by Me".into(), "A & B".into()));
        assert!(by_same("Future & Juice WRLD", "Future") && by_same("Tyler, The Creator", "Tyler, The Creator") && by_same("The Weeknd", "the weeknd"));
        assert!(!by_same("Various Artists", "Drake") && !by_same("", "Drake"));
        let page = r#"<amp-ambient-video class="editorial-video" src="https://mvod.itunes.apple.com/a/P1_default.m3u8" playing="false">"#;
        assert_eq!(video(page).unwrap(), "https://mvod.itunes.apple.com/a/P1_default.m3u8");
        assert_eq!(video("<picture>"), None);
    }

    #[test]
    fn the_smallest_version_that_plays_everywhere() {
        let list = "#EXTM3U\n#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=1,CODECS=\"avc1.64001f\",RESOLUTION=486x486,URI=\"x\"\n\
            #EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=9,_AVG-BANDWIDTH=9,BANDWIDTH=2165590,CODECS=\"avc1.64001f\",RESOLUTION=768x768\nhttps://a/768.m3u8\n\
            #EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=9,_AVG-BANDWIDTH=9,BANDWIDTH=276518,CODECS=\"avc1.64001f\",RESOLUTION=360x360\nhttps://a/360.m3u8\n\
            #EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=9,_AVG-BANDWIDTH=9,BANDWIDTH=212539,CODECS=\"hvc1.2\",RESOLUTION=360x360\nhttps://a/hevc.m3u8\n";
        assert_eq!(version(list), Some("https://a/360.m3u8"));
        assert_eq!(join("https://a/360.m3u8", file("#EXT-X-MAP:URI=\"P_360-.mp4\",BYTERANGE=\"897@0\"\n").unwrap()), "https://a/P_360-.mp4");
    }
}
