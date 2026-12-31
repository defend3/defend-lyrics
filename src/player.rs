//! What Spotify is playing, and pressing its buttons. defend sends it when it runs inside Spotify.
//! Without defend it comes from Windows' media controls and volume mixer.
use crate::bridge;
use crate::lyrics::sources::Meta;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Previous,
    Toggle,
    Next,
    Shuffle(bool),
    /// 0 off, 1 all, 2 one song
    Repeat(u8),
    Seek(f64),
    Volume(f32),
    /// Look the lyrics up again. Only defend knows this one.
    Refresh,
}

#[derive(Debug, Clone)]
pub struct Now {
    /// Tells songs apart: a track URI from defend, otherwise the title and artist.
    pub key: String,
    pub song: Meta,
    pub playing: bool,
    /// Seconds into the song at `at`.
    pub position: f64,
    pub at: Instant,
    /// Nothing when the player doesn't say, which leaves the button dimmed.
    pub shuffle: Option<bool>,
    pub repeat: Option<u8>,
    pub volume: Option<f32>,
    pub can_seek: bool,
}

impl Now {
    pub fn time(&self) -> f64 {
        let t = self.position + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
        if self.song.duration > 0.0 { t.min(self.song.duration) } else { t }
    }
}

/// Whether a song should have ended a while ago.
#[cfg_attr(not(windows), allow(dead_code))]
fn ran_out(position: f64, duration: f64) -> bool {
    duration > 0.0 && position > duration + 5.0
}

/// A cover as 256 by 256 pixels, premultiplied blue green red alpha.
#[derive(Debug)]
pub struct Art {
    pub key: String,
    pub bgra: Vec<u8>,
}

pub const ART: usize = 256;

impl Art {
    pub fn rgb(&self) -> Vec<u8> {
        self.bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect()
    }
}

#[cfg(windows)]
pub use win::Player;

#[cfg(windows)]
mod win {
    use super::*;
    use anyhow::{Context, Result};
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::Duration;
    use windows::core::{Interface, RuntimeType, PWSTR};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;
    use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
    use windows::Win32::Foundation::{CloseHandle, ERROR_TIMEOUT};
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Threading::*;
    use windows_future::{AsyncStatus, IAsyncOperation, IAsyncOperationWithProgress};

    /// Waits for Windows to answer, but not forever: a player that has just closed never does.
    trait Soon<T> {
        fn soon(&self) -> windows::core::Result<T>;
    }
    impl<T: RuntimeType> Soon<T> for IAsyncOperation<T> {
        fn soon(&self) -> windows::core::Result<T> {
            answered(|| self.Status(), || drop(self.Cancel()))?;
            self.GetResults()
        }
    }
    impl<T: RuntimeType, P: RuntimeType> Soon<T> for IAsyncOperationWithProgress<T, P> {
        fn soon(&self) -> windows::core::Result<T> {
            answered(|| self.Status(), || drop(self.Cancel()))?;
            self.GetResults()
        }
    }

    fn answered(status: impl Fn() -> windows::core::Result<AsyncStatus>, stop: impl Fn()) -> windows::core::Result<()> {
        let start = Instant::now();
        while status()? == AsyncStatus::Started {
            if start.elapsed() > Duration::from_secs(2) {
                stop();
                return Err(ERROR_TIMEOUT.into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }

    /// This long without a look at the player means that whatever looks has got stuck.
    const STUCK: Duration = Duration::from_secs(12);

    #[derive(Default)]
    pub struct State {
        now: Option<Now>,
        /// When the player was last looked at.
        seen: Option<Instant>,
        /// Which thread is looking. An older one that got stuck stops when it wakes up.
        turn: u64,
        pub art: Option<Arc<Art>>,
    }

    impl State {
        pub fn now(&self) -> Option<&Now> {
            self.now.as_ref().filter(|_| self.seen.is_some_and(|s| s.elapsed() < STUCK))
        }
    }

    #[derive(Clone)]
    pub struct Player {
        pub state: Arc<Mutex<State>>,
        link: bridge::Shared,
        press: Arc<Mutex<mpsc::Sender<Command>>>,
    }

    impl Player {
        pub fn start(link: bridge::Shared) -> Self {
            let (press, presses) = mpsc::channel();
            let p = Self { state: Default::default(), link, press: Arc::new(Mutex::new(press)) };
            let mine = p.clone();
            std::thread::spawn(move || mine.run(presses, 0));
            let watch = p.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(2));
                let turn = {
                    let mut s = watch.state.lock().unwrap();
                    if s.seen.is_none_or(|s| s.elapsed() < STUCK) {
                        continue;
                    }
                    s.turn += 1;
                    (s.now, s.seen) = (None, Some(Instant::now()));
                    s.turn
                };
                let (press, presses) = mpsc::channel();
                *watch.press.lock().unwrap() = press;
                let next = watch.clone();
                std::thread::spawn(move || next.run(presses, turn));
            });
            p
        }

        /// Shows the change at once; the player confirms it a moment later.
        pub fn press(&self, c: Command) {
            if let Some(n) = self.state.lock().unwrap().now.as_mut() {
                match c {
                    Command::Toggle => {
                        n.position = n.time();
                        n.at = Instant::now();
                        n.playing = !n.playing;
                    }
                    Command::Seek(t) => {
                        n.position = t;
                        n.at = Instant::now();
                    }
                    Command::Shuffle(on) => n.shuffle = Some(on),
                    Command::Repeat(r) => n.repeat = Some(r),
                    Command::Volume(v) => n.volume = Some(v),
                    _ => {}
                }
            }
            let _ = self.press.lock().unwrap().send(c);
        }

        fn run(self, presses: mpsc::Receiver<Command>, turn: u64) {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let mut manager: Option<Manager> = None;
            let mut quiet_until = Instant::now();
            // Whether Spotify is open, and when that was looked up
            let mut open = (false, None::<Instant>);
            loop {
                {
                    let mut s = self.state.lock().unwrap();
                    if s.turn != turn {
                        return;
                    }
                    s.seen = Some(Instant::now());
                }
                let first = presses.recv_timeout(Duration::from_millis(250));
                // Dragging the volume sends many in a row: only the last of each kind counts
                let mut queue: Vec<Command> = first.into_iter().collect();
                for c in presses.try_iter() {
                    if queue.last().is_some_and(|l| std::mem::discriminant(l) == std::mem::discriminant(&c) && matches!(c, Command::Volume(_) | Command::Seek(_))) {
                        queue.pop();
                    }
                    queue.push(c);
                }
                if manager.is_none() {
                    manager = Manager::RequestAsync().and_then(|o| o.soon()).ok();
                }
                if open.1.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
                    open = (crate::hindsight::open_app("spotify.exe").is_some(), Some(Instant::now()));
                }
                let session = manager.as_ref().and_then(|m| spotify(m, open.0));
                for c in queue {
                    quiet_until = Instant::now() + Duration::from_millis(600);
                    if !self.link.lock().unwrap().send(c) {
                        let _ = act(session.as_ref(), c);
                    }
                }
                // The player still reports the old state for a moment after a press
                if Instant::now() < quiet_until {
                    continue;
                }
                self.look(session.as_ref(), turn);
            }
        }

        fn look(&self, session: Option<&Session>, turn: u64) {
            let (linked, cover) = {
                let l = self.link.lock().unwrap();
                (l.now.clone().filter(|_| l.linked()), l.cover.clone())
            };
            let from_defend = linked.is_some();
            let now = linked.or_else(|| session.and_then(|s| read(s).ok()));
            let (new_art, key) = {
                let mut s = self.state.lock().unwrap();
                if s.turn != turn {
                    return;
                }
                let key = now.as_ref().map(|n| n.key.clone());
                let new = key.is_some() && s.art.as_ref().map(|a| &a.key) != key.as_ref();
                s.now = now;
                (new, key.unwrap_or_default())
            };
            if !new_art {
                return;
            }
            let bytes = if from_defend { cover.and_then(|c| download(&c)) } else { None };
            let bytes = bytes.or_else(|| session.and_then(|s| thumbnail(s).ok()));
            // Without a cover yet, the last one stays and this is tried again
            if let Some(bgra) = bytes.and_then(|b| decode(&b).ok()) {
                self.state.lock().unwrap().art = Some(Arc::new(Art { key, bgra }));
            }
        }
    }

    fn download(url: &str) -> Option<Vec<u8>> {
        let mut res = crate::lyrics::sources::agent().get(url).call().ok().filter(|r| r.status() == 200)?;
        res.body_mut().with_config().limit(8 << 20).read_to_vec().ok()
    }

    /// Spotify's session. Windows can keep one for a while after the app has closed, and then have a
    /// second when it's opened again, so the app has to be open and the latest one counts.
    fn spotify(m: &Manager, open: bool) -> Option<Session> {
        let told = |s: &Session| s.GetTimelineProperties().and_then(|t| t.LastUpdatedTime()).map_or(0, |t| t.UniversalTime);
        m.GetSessions().ok()?.into_iter().filter(|s| {
            let id = s.SourceAppUserModelId().map(|id| id.to_string().to_lowercase()).unwrap_or_default();
            // In a browser it goes by another name
            let app = id.ends_with("spotify.exe") || id.starts_with("spotifyab.");
            id.contains("spotify") && (open || !app)
        }).max_by_key(told)
    }

    fn read(s: &Session) -> Result<Now> {
        let p = s.TryGetMediaPropertiesAsync()?.soon()?;
        let song = Meta { title: p.Title()?.to_string(), artist: p.Artist()?.to_string(), album: p.AlbumTitle()?.to_string(), duration: 0.0 };
        anyhow::ensure!(!song.title.is_empty(), "nothing playing");
        let info = s.GetPlaybackInfo()?;
        let mut playing = info.PlaybackStatus()? == Status::Playing;
        let line = s.GetTimelineProperties()?;
        let secs = |t: windows::Foundation::TimeSpan| t.Duration as f64 / 1e7;
        let duration = secs(line.EndTime()?);
        // Windows' clock counts from 1601. A stamp far off means the player didn't set one.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs_f64() + 11_644_473_600.0;
        let age = now - line.LastUpdatedTime()?.UniversalTime as f64 / 1e7;
        let position = secs(line.Position()?) + if playing && (0.0..3600.0).contains(&age) { age } else { 0.0 };
        // Well past its own end, it isn't really playing any more: the player has stopped telling
        if ran_out(position, duration) {
            playing = false;
        }
        let controls = info.Controls()?;
        let shuffle = controls.IsShuffleEnabled()?.then(|| info.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false));
        let repeat = controls.IsRepeatEnabled()?.then(|| match info.AutoRepeatMode().and_then(|v| v.Value()) {
            Ok(Repeat::List) => 1,
            Ok(Repeat::Track) => 2,
            _ => 0,
        });
        Ok(Now {
            key: format!("{}\n{}", song.title, song.artist),
            song: Meta { duration, ..song },
            playing,
            position,
            at: Instant::now(),
            shuffle,
            repeat,
            volume: volume(None),
            can_seek: controls.IsPlaybackPositionEnabled()?,
        })
    }

    fn act(s: Option<&Session>, c: Command) -> Result<()> {
        if let Command::Volume(v) = c {
            volume(Some(v));
            return Ok(());
        }
        let s = s.context("Spotify isn't running")?;
        match c {
            Command::Previous => s.TrySkipPreviousAsync()?.soon()?,
            Command::Toggle => s.TryTogglePlayPauseAsync()?.soon()?,
            Command::Next => s.TrySkipNextAsync()?.soon()?,
            Command::Shuffle(on) => s.TryChangeShuffleActiveAsync(on)?.soon()?,
            Command::Repeat(r) => s.TryChangeAutoRepeatModeAsync([Repeat::None, Repeat::List, Repeat::Track][r.min(2) as usize])?.soon()?,
            Command::Seek(t) => s.TryChangePlaybackPositionAsync((t * 1e7) as i64)?.soon()?,
            Command::Volume(_) | Command::Refresh => true,
        };
        Ok(())
    }

    fn thumbnail(s: &Session) -> Result<Vec<u8>> {
        let stream = s.TryGetMediaPropertiesAsync()?.soon()?.Thumbnail()?.OpenReadAsync()?.soon()?;
        let size = stream.Size()? as u32;
        anyhow::ensure!(size > 0 && size < 8 << 20, "no cover");
        let buffer = Buffer::Create(size)?;
        let filled = stream.ReadAsync(&buffer, size, InputStreamOptions::None)?.soon()?;
        let mut bytes = vec![0; filled.Length()? as usize];
        DataReader::FromBuffer(&filled)?.ReadBytes(&mut bytes)?;
        Ok(bytes)
    }

    /// Any picture Windows can read, as `ART` by `ART` pixels.
    pub fn decode(bytes: &[u8]) -> Result<Vec<u8>> {
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = f.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            let frame = f.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            let scaler = f.CreateBitmapScaler()?;
            scaler.Initialize(&frame, ART as u32, ART as u32, WICBitmapInterpolationModeFant)?;
            let c = f.CreateFormatConverter()?;
            c.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let mut out = vec![0; ART * ART * 4];
            c.CopyPixels(std::ptr::null(), (ART * 4) as u32, &mut out)?;
            Ok(out)
        }
    }

    /// Spotify's own volume in Windows' mixer: sets it when given one, and returns it.
    fn volume(set: Option<f32>) -> Option<f32> {
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let devices = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).ok()?;
            let mut found = None;
            for d in 0..devices.GetCount().ok()? {
                let Ok(m) = devices.Item(d).and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
                let Ok(sessions) = m.GetSessionEnumerator() else { continue };
                for i in 0..sessions.GetCount().unwrap_or(0) {
                    let Ok(c) = sessions.GetSession(i).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
                    if !c.GetProcessId().is_ok_and(is_spotify) {
                        continue;
                    }
                    let Ok(v) = c.cast::<ISimpleAudioVolume>() else { continue };
                    if let Some(to) = set {
                        let _ = v.SetMasterVolume(to, std::ptr::null());
                        let _ = v.SetMute(false, std::ptr::null());
                    }
                    let muted = v.GetMute().is_ok_and(|m| m.as_bool());
                    found = if muted { Some(0.0) } else { v.GetMasterVolume().ok() }.or(found);
                }
            }
            found
        }
    }

    fn is_spotify(pid: u32) -> bool {
        unsafe {
            let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
            let mut name = [0u16; 512];
            let mut n = name.len() as u32;
            let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut n).is_ok();
            let _ = CloseHandle(p);
            ok && String::from_utf16_lossy(&name[..n as usize]).to_lowercase().ends_with("\\spotify.exe")
        }
    }

}

#[cfg(test)]
mod tests {
    use super::ran_out;

    #[test]
    fn a_song_past_its_end_has_stopped() {
        assert!(!ran_out(100.0, 200.0) && !ran_out(203.0, 200.0) && ran_out(230.0, 200.0));
        // Not every player says how long a song is
        assert!(!ran_out(500.0, 0.0));
    }
}
