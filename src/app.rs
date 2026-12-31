//! The windows on screen and the loop that keeps them moving.
use crate::draw::{with, Painter, Rect, WHITE};
use crate::burn::{Placed, Spot};
use crate::update::{self, Updates};
use crate::motion::{Cover, Frame};
use crate::hindsight::{self, Song, Tape};
use crate::looks::{self, Backdrop, Hit, Island, List, Scene};
use crate::lyrics::sources::{self, Meta};
use crate::lyrics::{Lyrics, Timing};
use crate::player::{Art, Command, Now, Player};
use crate::prefs::{self, Act, Control, Groups, Key, Prefs, Row};
use crate::settings::{IslandStyle, InClips, Look, Rate, Settings, Shape, ZOOM};
use crate::theme::Theme;
use crate::{bridge, cache, demo, options, setup};
use anyhow::Result;
use std::cell::{Cell, RefCell};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use windows::core::{w, HSTRING, PCSTR, PCWSTR};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_BELOW_NORMAL};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Has the version in it, so a newer one can tell it's replacing an older one.
const TITLE: &str = "lyrisle";
/// A mark on its windows, by which another copy tells whether this is the same version.
const VERSION: &str = concat!("lyrisle ", env!("CARGO_PKG_VERSION"));
const TRAY: u32 = WM_APP + 1;
const CLIP_READY: u32 = WM_APP + 2;
const SETTINGS: u32 = WM_APP + 3;

/// What the windows heard, for the loop to deal with.
enum Event {
    Down(isize, f32, f32),
    Move(isize, f32, f32),
    Up,
    Wheel(isize, f32),
    Menu,
    Settings,
    Close,
    Clip,
    /// The taskbar has started again, without the icons that were on it.
    Taskbar,
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// The window that shows a special cursor, and which one.
    static TASKBAR: Cell<u32> = Cell::new(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    static CURSOR: Cell<(isize, PCWSTR)> = const { Cell::new((0, IDC_ARROW)) };
}

fn tell(e: Event) {
    EVENTS.with_borrow_mut(|v| v.push(e));
}

extern "system" fn heard(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let xy = || ((lp.0 & 0xffff) as i16 as f32, (lp.0 >> 16 & 0xffff) as i16 as f32);
    unsafe {
        match msg {
            WM_LBUTTONDOWN => {
                SetCapture(h);
                tell(Event::Down(h.0 as isize, xy().0, xy().1));
            }
            WM_MOUSEMOVE => tell(Event::Move(h.0 as isize, xy().0, xy().1)),
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                tell(Event::Up);
            }
            WM_CAPTURECHANGED => tell(Event::Up),
            WM_MOUSEWHEEL => tell(Event::Wheel(h.0 as isize, (wp.0 >> 16 & 0xffff) as i16 as f32 / 120.0)),
            // A click must never take the keyboard away from the game
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR if CURSOR.get().0 == h.0 as isize => {
                SetCursor(LoadCursorW(None, CURSOR.get().1).ok());
                return LRESULT(1);
            }
            _ if msg == TASKBAR.get() && msg != 0 => tell(Event::Taskbar),
            // Closed from the taskbar
            WM_CLOSE if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_APPWINDOW.0 != 0 => tell(Event::Close),
            WM_CLOSE => {}
            TRAY if matches!(lp.0 as u32 & 0xffff, WM_RBUTTONUP | WM_CONTEXTMENU) => tell(Event::Menu),
            TRAY if lp.0 as u32 & 0xffff == WM_LBUTTONUP => tell(Event::Settings),
            SETTINGS => tell(Event::Settings),
            CLIP_READY => tell(Event::Clip),
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
    }
    LRESULT(0)
}

/// One see-through window that stays on top, takes no focus and isn't in the taskbar. Recorders
/// that capture the whole screen see it; nothing hides it from them.
struct Surface {
    hwnd: HWND,
    painter: Painter,
    at: (i32, i32),
    /// Fades the whole window in and out.
    shown: f32,
    through: Option<bool>,
}

impl Surface {
    fn new(font: &str, gpu: bool) -> Result<Self> {
        Self::with(font, gpu, WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, WS_POPUP)
    }

    fn with(font: &str, gpu: bool, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE) -> Result<Self> {
        unsafe {
            let ex = ex | WS_EX_LAYERED;
            let hwnd = CreateWindowExW(ex, w!("DefendLyrics"), &HSTRING::from(TITLE), style, 0, 0, 1, 1, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
            let _ = SetPropW(hwnd, &HSTRING::from(VERSION), Some(HANDLE(1 as _)));
            Ok(Self { hwnd, painter: Painter::new(font, gpu)?, at: (0, 0), shown: 0.0, through: None })
        }
    }

    /// On top of everything, or right behind another window.
    fn order(&self, behind: Option<HWND>) {
        unsafe {
            let on_top = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            // The lyrics and the island both go there, so one of them is right behind and the other after that
            let placed = |h: HWND| {
                let next = GetWindow(h, GW_HWNDNEXT);
                next.as_ref().is_ok_and(|n| *n == self.hwnd) || next.and_then(|n| GetWindow(n, GW_HWNDNEXT)).is_ok_and(|n| n == self.hwnd)
            };
            if !IsWindowVisible(self.hwnd).as_bool() || behind.map_or(on_top, |h| !on_top && placed(h)) {
                return;
            }
            let put = |after| drop(SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE));
            match behind {
                None => put(HWND_TOPMOST),
                Some(h) => {
                    put(HWND_NOTOPMOST);
                    put(h);
                }
            }
        }
    }

    /// Whether clicks go to whatever is underneath.
    fn click_through(&mut self, through: bool) {
        if self.through == Some(through) {
            return;
        }
        self.through = Some(through);
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
            let ex = if through { ex | WS_EX_TRANSPARENT.0 } else { ex & !WS_EX_TRANSPARENT.0 };
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex as isize);
        }
    }

    fn show(&mut self) {
        let Some((dc, w, h)) = self.painter.dc() else { return };
        unsafe {
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (self.shown * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
            let (at, size, from) = (POINT { x: self.at.0, y: self.at.1 }, SIZE { cx: w, cy: h }, POINT::default());
            let _ = UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), Some(dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
            if !IsWindowVisible(self.hwnd).as_bool() {
                let over = if GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_APPWINDOW.0 != 0 { HWND_TOP } else { HWND_TOPMOST };
                let _ = SetWindowPos(self.hwnd, Some(over), self.at.0, self.at.1, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
        }
    }

    fn hide(&self) {
        unsafe {
            if IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
}

fn cursor_shown() -> bool {
    let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    unsafe { GetCursorInfo(&mut c) }.is_ok() && c.flags == CURSOR_SHOWING
}

struct Screen {
    work: RECT,
    /// Windows' own scaling, and that with bigger screens allowed for.
    dpi: f32,
    scale: f32,
}

/// The screen a point is on, or the main one.
fn screen(at: Option<(i32, i32)>) -> Screen {
    unsafe {
        let on = at.map(|(x, y)| MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL)).filter(|m| !m.is_invalid());
        let m = on.unwrap_or_else(|| MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY));
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        // A 1440p or 4K screen at 100% still gets text that's readable in a game
        let tall = (i.rcMonitor.bottom - i.rcMonitor.top) as f32 / 1080.0;
        Screen { work: i.rcMonitor, dpi: dx as f32 / 96.0, scale: (dx as f32 / 96.0).max(tall.clamp(0.7, 2.5)) }
    }
}

/// Where the lyrics for the playing song stand.
#[derive(Default)]
struct Words {
    key: String,
    /// The lyrics as they're shown, and as they were found.
    lyrics: Option<Arc<Lyrics>>,
    found: Option<Arc<Lyrics>>,
    /// Whether ad-libs are left out of the shown ones.
    trimmed: bool,
    id: u64,
    searching: bool,
    since: Option<Instant>,
    asked: bool,
    song: (String, String),
    /// No source could be reached, this many times in a row.
    failed: u32,
    /// Which of defend's answers these are.
    sent: u64,
    /// Counts the searches, and the song's length as the last one was told.
    round: u32,
    length: f64,
}

/// Lyrics kept from an earlier time a song played. Its length tells recordings of the same name apart.
#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    length: f64,
    lyrics: Lyrics,
}

fn saved_as(m: &Meta) -> String {
    format!("song {}\n{}", m.title.to_lowercase(), m.artist.to_lowercase())
}

fn saved(m: &Meta) -> Option<Lyrics> {
    let s: Saved = serde_json::from_str(&cache::read(&saved_as(m), 30)?).ok()?;
    (s.length == 0.0 || m.duration == 0.0 || (s.length - m.duration).abs() <= 3.0).then_some(s.lyrics)
}

fn save(m: &Meta, lyrics: &Lyrics) {
    let s = Saved { length: m.duration, lyrics: lyrics.clone() };
    cache::write(&saved_as(m), &serde_json::to_string(&s).unwrap_or_default());
}

/// How the last clip went, or is going.
#[derive(Default)]
struct ClipState {
    text: String,
    part: Option<f32>,
    at: Option<Instant>,
}

impl ClipState {
    /// For the island: how far it is, and for a moment how it went.
    fn notice(&self) -> Option<String> {
        match self.part {
            Some(p) => Some(format!("Adding lyrics to your clip  ·  {:.0}%", p * 100.0)),
            // Just long enough to read, as the song goes on meanwhile
            None if self.text.contains("has its lyrics") && self.at?.elapsed() < Duration::from_millis(1500) => Some("Your clip is ready".into()),
            None if self.text.starts_with("Couldn't") && self.at?.elapsed() < Duration::from_secs(4) => Some("Couldn't add lyrics to your clip".into()),
            None => None,
        }
    }
}

struct Answer {
    key: String,
    /// Which search it's from.
    round: u32,
    lyrics: Option<Lyrics>,
    last: bool,
    failed: bool,
}

pub struct App {
    settings: Settings,
    options: Arc<Mutex<Settings>>,
    updates: Option<Updates>,
    /// How many seconds nothing has been playing or used.
    idle: f32,
    /// The song's cover that moves.
    cover: Option<Cover>,
    player: Option<Player>,
    link: bridge::Shared,
    tape: Arc<Mutex<Tape>>,
    main: Surface,
    top: Surface,
    /// The settings window.
    third: Surface,
    prefs: Prefs,
    /// The settings are being used, with the lyrics behind them.
    raised: bool,
    /// The mouse, whether anything was moving, and when, as the settings were last drawn.
    prefs_seen: ((i32, i32), bool, Instant),
    list: List,
    back: Backdrop,
    island: Island,
    words: Words,
    answers: (mpsc::Sender<Answer>, mpsc::Receiver<Answer>),
    now: Option<Now>,
    art: Option<Arc<Art>>,
    theme: Theme,
    time: f64,
    start: Instant,
    noted: Instant,
    paused: Option<Instant>,
    placing: bool,
    drag: Option<Grab>,
    /// The mouse is over the lyrics.
    over: bool,
    /// The song has synced lyrics, or the last one did while this one's are looked for.
    synced: bool,
    hidden: bool,
    away: f32,
    /// Whether Hindsight is open, and when that was last checked.
    hindsight: (bool, Instant),
    /// Where the bottom of Hindsight's island is while it's closed and open.
    dock: f32,
    tray: NOTIFYICONDATAW,
    /// Whether the icon is there.
    in_tray: bool,
    /// How lyrics went into clips before the icon's menu turned that off.
    clips_before: Option<InClips>,
    /// How the last clip went.
    clip_state: Arc<Mutex<ClipState>>,
    /// Where everything is on the screen, for the clips.
    placed: Placed,
    demo: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Thing {
    Lyrics,
    Island,
    Settings,
}

/// Something held by the mouse.
struct Grab {
    what: Thing,
    /// Which edges: -1 left or top, 1 right or bottom, 0 none. Neither means it's being moved.
    edges: (i32, i32),
    from: (i32, i32),
    rect: RECT,
    shape: Shape,
    /// Moved far enough to not be a click.
    moved: bool,
}

fn cursor() -> (i32, i32) {
    let mut m = POINT::default();
    let _ = unsafe { GetCursorPos(&mut m) };
    (m.x, m.y)
}

/// Has Windows draw the app's menus dark. There's no official way to ask, only the one Explorer uses
/// itself, so it's skipped where that isn't there.
fn dark_menus() {
    unsafe {
        let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        // Windows 10 from the end of 2018
        if RtlGetVersion(&mut v).is_err() || v.dwBuildNumber < 17763 {
            return;
        }
        let Ok(lib) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        if let Some(prefer) = GetProcAddress(lib, PCSTR(135 as _)) {
            let prefer: extern "system" fn(i32) -> i32 = std::mem::transmute(prefer);
            const ALWAYS_DARK: i32 = 2;
            prefer(ALWAYS_DARK);
        }
        if let Some(refresh) = GetProcAddress(lib, PCSTR(136 as _)) {
            let refresh: extern "system" fn() = std::mem::transmute(refresh);
            refresh();
        }
    }
}

/// The app's icon at the size Windows wants, rather than another size stretched to it.
fn icon(size: SYSTEM_METRICS_INDEX) -> Result<HICON, windows::core::Error> {
    unsafe {
        let n = GetSystemMetrics(size);
        LoadImageW(Some(GetModuleHandleW(None)?.into()), PCWSTR(1 as _), IMAGE_ICON, n, n, LR_DEFAULTCOLOR).map(|h| HICON(h.0))
    }
}

fn wide(text: &str, into: &mut [u16]) {
    let n = into.len() - 1;
    into.fill(0);
    text.encode_utf16().take(n).enumerate().for_each(|(i, c)| into[i] = c);
}

/// It was called defend lyrics up to 2.3. The names nobody sees stay, as they're how it finds an older
/// version that's running.
pub fn run(demo: bool, quiet: bool) -> Result<()> {
    unsafe {
        let mut _once = CreateMutexW(None, true, w!("defend-lyrics-running"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // One that's just quitting or starting has no window
            let mut found = FindWindowW(w!("DefendLyrics"), None);
            for _ in 0..20 {
                if found.is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
                found = FindWindowW(w!("DefendLyrics"), None);
            }
            let h = found.unwrap_or_default();
            let here = demo || setup::installed();
            if !GetPropW(h, &HSTRING::from(VERSION)).is_invalid() && here {
                // Running it again opens the settings of the one that's running
                let mut id = 0;
                GetWindowThreadProcessId(h, Some(&mut id));
                let _ = AllowSetForegroundWindow(id);
                let _ = PostMessageW(Some(h), SETTINGS, WPARAM(0), LPARAM(0));
                return Ok(());
            }
            // Another version, or this one being installed again: that one quits, and this one takes over
            let _ = PostThreadMessageW(GetWindowThreadProcessId(h, None), WM_QUIT, WPARAM(0), LPARAM(0));
            for left in (0..50).rev() {
                let _ = CloseHandle(_once);
                std::thread::sleep(Duration::from_millis(100));
                _once = CreateMutexW(None, true, w!("defend-lyrics-running"))?;
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    break;
                }
                if left == 0 {
                    return Ok(());
                }
            }
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        if !demo && !setup::installed() {
            // Downloaded: it moves in and carries on from there. If it can't, it just runs from here.
            if let Ok(exe) = setup::install() {
                let _ = CloseHandle(_once);
                // An update carries on where the old one was, without opening its window
                std::process::Command::new(exe).args(quiet.then_some(setup::QUIET)).spawn()?;
                return Ok(());
            }
        }
        dark_menus();
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(heard), hInstance: instance.into(), lpszClassName: w!("DefendLyrics"), hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: icon(SM_CXICON).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&class);
        if !demo {
            setup::carry_over();
        }
        let settings = Settings::load();
        let (main, top) = (Surface::new(settings.overlay_look.font.family(), settings.gpu)?, Surface::new("", settings.gpu)?);
        let third = Surface::with("", settings.gpu, WS_EX_APPWINDOW, WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX)?;

        let mut tray = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: main.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: icon(SM_CXSMICON).or_else(|_| LoadIconW(None, IDI_APPLICATION))?,
            ..Default::default()
        };
        wide("lyrisle", &mut tray.szTip);
        let in_tray = settings.tray && Shell_NotifyIconW(NIM_ADD, &tray).as_bool();
        let _ = ShowWindow(third.hwnd, if !quiet { SW_SHOWNORMAL } else if in_tray { SW_HIDE } else { SW_SHOWMINNOACTIVE });

        let link = bridge::Shared::default();
        let tape = Arc::new(Mutex::new(Tape::default()));
        let options = Arc::new(Mutex::new(settings.clone()));
        if !demo {
            sources::warm_up();
            let l = link.clone();
            std::thread::spawn(move || bridge::serve(l, bridge::PORT));
        }
        let (t, o, h) = (tape.clone(), options.clone(), main.hwnd.0 as isize);
        let clip_state = Arc::new(Mutex::new(ClipState::default()));
        let told = clip_state.clone();
        std::thread::spawn(move || {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let options = || o.lock().unwrap().clone();
            let say = |text: String, part: Option<f32>| {
                *told.lock().unwrap() = ClipState { text, part, at: Some(Instant::now()) };
                let _ = PostMessageW(Some(HWND(h as _)), CLIP_READY, WPARAM(0), LPARAM(0));
            };
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            hindsight::watch(t, options, say);
        });
        let mut app = App {
            cover: (!demo || std::env::var_os("COVER").is_some()).then(|| Cover::start(std::env::var_os("COVER").map(Into::into))),
            updates: (!demo).then(|| Updates::start(settings.updates)),
            idle: 0.0,
            player: (!demo).then(|| Player::start(link.clone())),
            settings,
            options,
            link,
            tape,
            main,
            top,
            third,
            prefs: Prefs::default(),
            raised: false,
            prefs_seen: ((0, 0), true, Instant::now()),
            list: List::default(),
            back: Backdrop::default(),
            island: Island::default(),
            words: Words::default(),
            answers: mpsc::channel(),
            now: demo.then(|| demo::now(0.0)),
            art: None,
            theme: Theme::default(),
            time: 0.0,
            start: Instant::now(),
            noted: Instant::now(),
            paused: None,
            placing: false,
            drag: None,
            over: false,
            synced: false,
            hidden: false,
            away: 0.0,
            hindsight: (hindsight::running().is_some(), Instant::now()),
            dock: 0.0,
            tray,
            in_tray,
            clips_before: None,
            clip_state,
            placed: Placed::default(),
            demo,
        };
        if demo {
            let a = demo::art();
            app.theme = Theme::of(&a.rgb());
            app.art = Some(Arc::new(a));
        }
        // A game that wants every core shouldn't make the words stutter
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        app.with_hindsight();
        app.turn();
        let _ = Shell_NotifyIconW(NIM_DELETE, &app.tray);
    }
    Ok(())
}

/// Quits whichever version is running, and takes the app off the PC.
pub fn uninstall() -> Result<()> {
    unsafe {
        if let Ok(h) = FindWindowW(w!("DefendLyrics"), None) {
            let _ = PostThreadMessageW(GetWindowThreadProcessId(h, None), WM_QUIT, WPARAM(0), LPARAM(0));
            std::thread::sleep(Duration::from_millis(1500));
        }
        setup::uninstall();
        MessageBoxW(None, w!("lyrisle has been removed. Lyrics made for clips are still in your Videos folder."), w!("lyrisle"), MB_OK | MB_ICONINFORMATION);
    }
    Ok(())
}

impl App {
    fn turn(&mut self) {
        let mut before = Instant::now();
        loop {
            let mut m = MSG::default();
            unsafe {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        return;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            for e in EVENTS.take() {
                if !self.event(e) {
                    return;
                }
            }
            let dt = before.elapsed().as_secs_f32();
            before = Instant::now();
            self.follow_player(dt as f64);
            self.follow_mouse();
            self.update_when_idle(dt);
            let busy = self.draw(dt.min(0.1));
            if busy {
                self.wait(before);
            } else {
                self.rest();
            }
        }
    }

    /// Puts a new version in at a good moment: nothing plays, no clip is being made, and the settings
    /// aren't open.
    fn update_when_idle(&mut self, dt: f32) {
        let Some(u) = &self.updates else { return };
        u.set(self.settings.updates);
        let used = self.now.as_ref().is_some_and(|n| n.playing) || self.prefs.open || self.drag.is_some() || self.clip_state.lock().unwrap().part.is_some();
        self.idle = if used { 0.0 } else { self.idle + dt };
        if self.settings.updates && self.idle > 20.0 {
            u.put_in(true);
        }
    }

    /// Nothing moves: pictures can wait, but the mouse reaching the island can't.
    fn rest(&self) {
        for _ in 0..7 {
            if unsafe { MsgWaitForMultipleObjects(None, false, 15, QS_ALLINPUT) } != WAIT_TIMEOUT {
                return;
            }
            let ((x, y), k) = (cursor(), self.top.painter.scale);
            let at = ((x - self.top.at.0) as f32 / k, (y - self.top.at.1) as f32 / k);
            if self.top.shown > 0.0 && self.island.shape().has(at.0, at.1) {
                return;
            }
        }
    }

    /// Until the screen is ready for the next picture. Going by the screen itself, rather than a
    /// timer, is what makes movement even.
    fn wait(&self, since: Instant) {
        let least = Duration::from_micros(match self.settings.rate {
            // Above 144 a second there's nothing left to see
            Rate::Screen => 6_200,
            Rate::Sixty => 15_000,
            Rate::Thirty => 31_000,
        });
        loop {
            let start = Instant::now();
            let _ = unsafe { DwmFlush() };
            if start.elapsed() < Duration::from_micros(300) {
                // No screen to go by
                std::thread::sleep(Duration::from_millis(4));
            }
            if since.elapsed() >= least {
                break;
            }
        }
    }

    /// Takes in what Spotify is doing, and gets the lyrics for it.
    fn follow_player(&mut self, dt: f64) {
        if let Some(p) = &self.player {
            let s = p.state.lock().unwrap();
            self.now = s.now().cloned();
            if s.art.as_ref().map(Arc::as_ptr) != self.art.as_ref().map(Arc::as_ptr) {
                self.art = s.art.clone();
                self.theme = self.art.as_ref().map_or_else(Theme::default, |a| Theme::of(&a.rgb()));
            }
        } else if self.now.as_ref().is_some_and(|n| n.time() > 44.0) {
            self.now = Some(demo::now(0.0));
        }
        if let Some(c) = &self.cover {
            c.follow(self.now.as_ref().filter(|_| self.settings.moving_covers).map(|n| &n.song));
        }
        let Some(now) = &self.now else { return };
        // Small differences are eased away, since the player's clock comes in steps
        let exact = now.time();
        self.time += if now.playing { dt } else { 0.0 };
        let off = exact - self.time;
        self.time += if off.abs() > 0.3 || !now.playing { off } else { off * (dt * 4.0).min(1.0) };
        self.paused = if now.playing { None } else { self.paused.or(Some(Instant::now())) };

        if self.words.key != now.key {
            let song = (now.song.title.clone(), now.song.artist.clone());
            // The same song under another name, once defend connects: its lyrics can stay up meanwhile
            let same = song == self.words.song;
            let (lyrics, found) = if same { (self.words.lyrics.take(), self.words.found.take()) } else { (None, None) };
            let trimmed = self.words.trimmed;
            self.words = Words { key: now.key.clone(), searching: true, since: Some(Instant::now()), id: self.words.id + 1, lyrics, found, trimmed, song, ..Default::default() };
            if self.demo {
                let mut l = demo::lyrics();
                if std::env::var_os("UNSYNCED").is_some() {
                    l.timing = Timing::None;
                }
                if std::env::var_os("ADLIBS").is_some() {
                    for line in &mut l.lines {
                        let (start, end) = (line.end - 0.3, line.end);
                        line.syllables.push(crate::lyrics::Syllable { text: "(yeah)".into(), start, end, joined: false, roman: None });
                    }
                }
                self.set_lyrics(Some(l));
                self.words.searching = false;
            } else if self.words.lyrics.is_none() {
                // Played before: they're up right away
                if let Some(l) = saved(&now.song.clone()) {
                    self.set_lyrics(Some(l));
                    self.words.searching = false;
                }
            }
        }
        if self.words.trimmed != self.settings.hide_adlibs {
            self.trim_lyrics();
            self.keep_for_clips();
        }
        let waited = self.words.since.map_or(Duration::ZERO, |s| s.elapsed());
        let (linked, sent) = {
            let l = self.link.lock().unwrap();
            let new = l.lyrics.as_ref().filter(|s| s.0 == self.words.key && l.sent != self.words.sent);
            (l.linked(), new.map(|s| (s.1.clone(), l.sent)))
        };
        if let Some((lyrics, n)) = sent {
            self.words.sent = n;
            // Its first answer may be a lesser one, with the better to follow
            let have = self.words.lyrics.as_ref().map(|l| l.timing);
            let lyrics = lyrics.filter(|l| have.is_none_or(|h| l.timing >= h));
            if let (Some(l), Some(n)) = (lyrics.as_ref().filter(|l| l.timing == Timing::Word), &self.now) {
                save(&n.song, l);
            }
            // When defend has nothing, this app still looks for itself
            if lyrics.is_some() || self.words.lyrics.is_none() {
                self.words.searching = lyrics.is_none() && self.words.lyrics.is_none();
                self.set_lyrics(lyrics);
            }
            if self.words.searching && !self.words.asked {
                self.words.asked = true;
                self.search();
            }
        }
        // defend looks by itself. Without it, or if it stays silent, the search happens here.
        let patience = if self.words.failed > 0 { 8.0 * self.words.failed as f64 } else if linked { 1.5 } else { 0.25 };
        // Windows can still say the last song's length for a moment, which finds nothing or the wrong recording
        let length = self.now.as_ref().map_or(0.0, |n| n.song.duration);
        if !linked && self.words.asked && self.words.failed == 0 && self.words.length > 0.0 && length > 0.0 && (length - self.words.length).abs() > 3.0 {
            self.words.searching = true;
            self.words.asked = false;
        }
        if self.words.searching && !self.words.asked && !self.demo && waited.as_secs_f64() > patience {
            self.words.asked = true;
            self.search();
        }
        while let Ok(a) = self.answers.1.try_recv() {
            if a.key == self.words.key && a.round == self.words.round && self.words.searching {
                if a.lyrics.is_some() {
                    self.set_lyrics(a.lyrics);
                }
                self.words.searching = !a.last;
                if a.last && a.failed && self.words.lyrics.is_none() && self.words.failed < 8 {
                    let failed = self.words.failed + 1;
                    self.words = Words { failed, searching: true, asked: false, since: Some(Instant::now()), ..std::mem::take(&mut self.words) };
                }
            }
        }
        if self.noted.elapsed() > Duration::from_millis(400) {
            self.noted = Instant::now();
            let (time, playing) = (self.time + self.early(), self.now.as_ref().is_some_and(|n| n.playing));
            let mut tape = self.tape.lock().unwrap();
            tape.history.note(hindsight::wall(SystemTime::now()), &self.words.key, time, playing);
            if tape.songs.len() > 40 {
                tape.songs.clear();
            }
            if let Some(n) = &self.now {
                // The cover comes a moment after the song
                let art = self.art.clone().filter(|a| a.key == n.key);
                let cover = self.cover.as_ref().filter(|_| self.settings.moving_covers).and_then(Cover::file);
                tape.songs.insert(n.key.clone(), Song { meta: n.song.clone(), art, cover });
            }
            if self.placed.overlay.is_some() || self.placed.island.is_some() {
                tape.placed = Some(self.placed);
            }
        }
    }

    /// How early the lyrics run, with the playing song's own offset.
    fn early(&self) -> f64 {
        self.settings.early + self.settings.song_early.get(&self.song_name()).copied().unwrap_or(0.0)
    }

    /// The same whether defend or Windows says what's playing.
    fn song_name(&self) -> String {
        self.now.as_ref().map_or_else(String::new, |n| format!("{} - {}", sources::main_artist(&n.song.artist), n.song.title))
    }

    fn set_lyrics(&mut self, lyrics: Option<Lyrics>) {
        // The same ones again shouldn't make the list start over
        if lyrics.is_none() || lyrics.as_ref() != self.words.found.as_deref() {
            self.words.found = lyrics.map(Arc::new);
            self.trim_lyrics();
        }
        self.keep_for_clips();
    }

    /// Makes the shown lyrics from the found ones.
    fn trim_lyrics(&mut self) {
        let w = &mut self.words;
        w.trimmed = self.settings.hide_adlibs;
        w.lyrics = w.found.as_ref().map(|l| if w.trimmed { Arc::new(l.without_adlibs()) } else { l.clone() });
        w.id += 1;
    }

    fn keep_for_clips(&mut self) {
        let mut t = self.tape.lock().unwrap();
        if t.lyrics.len() > 40 {
            t.lyrics.clear();
        }
        match &self.words.lyrics {
            Some(l) => drop(t.lyrics.insert(self.words.key.clone(), l.clone())),
            None => drop(t.lyrics.remove(&self.words.key)),
        }
    }

    fn search(&mut self) {
        let Some(now) = &self.now else { return };
        self.words.round += 1;
        self.words.length = now.song.duration;
        let round = self.words.round;
        let (key, song, tx) = (now.key.clone(), now.song.clone(), self.answers.0.clone());
        let off = self.settings.sources_off.clone();
        std::thread::spawn(move || {
            let send = |lyrics, last, failed| drop(tx.send(Answer { key: key.clone(), round, lyrics, last, failed }));
            if let Some(l) = saved(&song) {
                return send(Some(l), true, false);
            }
            let found = sources::search(&song, &off, |l| send(Some(l), false, false));
            if let (Some(l), false) = (&found.lyrics, found.failed) {
                save(&song, l);
            }
            send(found.lyrics, true, found.failed);
        });
    }

    /// Without Hindsight on this PC, nothing waits for it and its settings aren't shown.
    fn with_hindsight(&mut self) {
        self.prefs.hindsight = self.hindsight.0 || hindsight::here();
        if !self.prefs.hindsight && self.prefs.tab == prefs::HINDSIGHT {
            self.prefs.tab = 0;
        }
    }

    fn draw(&mut self, dt: f32) -> bool {
        if self.hindsight.1.elapsed() > Duration::from_secs(3) {
            self.hindsight = (hindsight::running().is_some(), Instant::now());
            self.with_hindsight();
        }
        // The settings are an ordinary window, that other windows can cover. While they're used, the lyrics
        // and the island go behind them, rather than them on top of everything.
        let front = self.prefs.open && unsafe { GetForegroundWindow() } == self.third.hwnd;
        if front && !self.raised {
            let _ = unsafe { SetWindowPos(self.third.hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        self.raised = front;
        let behind = self.raised.then_some(self.third.hwnd);
        self.main.order(behind);
        self.top.order(behind);
        let covered = self.prefs.open && self.raised && self.prefs.mouse.is_some_and(|(x, y)| Rect::new(0.0, 0.0, prefs::SIZE.0, prefs::SIZE.1).has(x, y)) && !self.drag.as_ref().is_some_and(|d| d.what == Thing::Lyrics);
        let (early, gpu) = (self.early(), self.settings.gpu);
        for p in [&mut self.main.painter, &mut self.top.painter, &mut self.third.painter] {
            p.case = self.settings.case;
        }
        let App { settings, main, top, list, back, island, words, now, art, cover, drag, .. } = self;
        let clock = self.start.elapsed().as_secs_f32();
        let playing = now.as_ref().is_some_and(|n| n.playing);
        let looks_of = (settings.overlay_look.clone(), settings.island_look.clone());
        let motion = settings.motion.clone();
        // Only while there's a cover to see. It holds still while the music is paused.
        let seen = (settings.island && settings.island_look.cover && top.shown > 0.0) || (matches!(settings.look, Look::Glass | Look::Panel) && main.shown > 0.0);
        let moving = cover.as_ref().filter(|_| settings.moving_covers && seen).and_then(|c| c.frame(playing)).map(|(n, px, shown)| Frame { n, bgra: px.to_vec(), shown });
        let scene = Scene {
            now: now.as_ref(),
            time: self.time + early,
            lyrics: words.lyrics.as_deref(),
            lyrics_id: words.id,
            searching: words.searching,
            failed: words.failed > 0 && words.lyrics.is_none(),
            art: art.as_ref(),
            moving: moving.as_ref(),
            o: &looks_of.0,
            i: &looks_of.1,
            trim: settings.trim_feat,
            mouse: None,
            dt,
            clock,
        };
        let on = now.is_some() && !self.hidden && (self.demo || self.hindsight.0 || !settings.with_hindsight || !self.prefs.hindsight);
        let mut busy = false;
        // Floating lyrics leave a few seconds after the music stops
        let resting = settings.look == Look::Floating && self.paused.is_some_and(|p| p.elapsed().as_secs_f32() > 6.0);
        // While a song's lyrics are looked for, the overlay stays as it was, so it doesn't come and go between songs
        self.synced = match &words.lyrics {
            Some(l) if l.timing != Timing::None => true,
            _ => words.searching && self.synced,
        };
        let empty = settings.overlay_look.hide_unsynced && !self.synced;
        let want_main = settings.look != Look::Off && on && !resting && !empty;
        let want_island = settings.island && (on || self.placing);
        if want_main || want_island || main.shown > 0.0 || top.shown > 0.0 || self.prefs.open {
            back.advance(&scene, &motion);
        }

        busy |= crate::bloom::follow(&mut main.shown, if want_main { 1.0 } else { 0.0 }, 9.0, dt);
        if main.shown > 0.0 {
            let place = *settings.place(settings.look);
            let s = screen(place);
            let look = settings.look;
            let shape = *settings.shape(look);
            // Never wider or taller than the screen it's on
            let (sw, sh) = ((s.work.right - s.work.left) as f32, (s.work.bottom - s.work.top) as f32);
            main.painter.scale = (s.scale * shape.zoom).min(sh / look.least().1);
            let k = main.painter.scale;
            let w = (shape.w * s.scale).min(sw) / k;
            let h = if look == Look::Glass { shape.h } else { (shape.h * s.scale).min(sh) / k };
            let (pw, ph) = ((w * k) as i32, (h * k) as i32);
            let (mid, bottom) = ((s.work.left + s.work.right) / 2, s.work.bottom);
            let height = s.work.bottom - s.work.top;
            let (x, y) = place.unwrap_or(match settings.look {
                Look::Panel => (s.work.right - pw / 2 - height / 40, s.work.top + (height - ph) / 2),
                Look::Glass => (mid, bottom - ph - height / 9),
                _ => (mid, bottom - ph - height / 14),
            });
            main.at = (x - pw / 2, y);
            // The mouse can click, move and resize it, unless it's locked or a game has hidden the cursor
            let (mx, my) = cursor();
            let mouse = ((mx - main.at.0) as f32 / k, (my - main.at.1) as f32 / k);
            let held = drag.as_ref().is_some_and(|d| d.what == Thing::Lyrics);
            let free = !covered && cursor_shown() && !(island.hovered && top.shown > 0.0);
            let usable = free && !settings.locked;
            let inside = Rect::new(0.0, 0.0, w, h).has(mouse.0, mouse.1);
            // Floating text has no box to see, so only its words wake it up
            let wakes = look != Look::Floating || self.over || list.areas.iter().any(|(r, _)| r.has(mouse.0, mouse.1));
            self.over = held || (usable && inside && wakes);
            // Pinned, clicks go through all of it but the pin that lets go of it again
            let pinned = settings.locked && look == Look::Panel && free && inside;
            main.click_through(!self.over && !(pinned && looks::panel_buttons(w)[0].has(mouse.0, mouse.1)));
            let edges = if self.over { edges_at(mouse, (w, h)) } else { (0, 0) };
            let busy_drag = drag.as_ref().is_some_and(|d| d.moved);
            let scene = Scene { mouse: (self.over && !busy_drag && edges == (0, 0)).then_some(mouse), ..scene };
            if main.painter.begin(w, h).is_ok() {
                let p = &mut main.painter;
                if self.over {
                    // Clicks only land where something is drawn, and the rounded corners are for grabbing too
                    p.round_rect(Rect::new(0.0, 0.0, w, h), 0.0, [0.0, 0.0, 0.0, 0.02]);
                }
                if self.over && look == Look::Floating {
                    p.round_rect(Rect::new(1.0, 1.0, w - 2.0, h - 2.0), 16.0, [0.0, 0.0, 0.0, 0.25]);
                }
                busy |= match look {
                    Look::Glass => looks::glass(p, list, back, &scene, w),
                    Look::Panel => looks::panel(p, list, back, &scene, w, h),
                    _ => looks::floating(p, list, back, &scene, w, h),
                };
                if pinned {
                    looks::pinned(p, w, mouse);
                }
                let shape = match drag.as_ref().filter(|_| held).map_or(edges, |d| d.edges) {
                    (0, 0) if held || (look == Look::Panel && looks::panel_buttons(w).iter().any(|b| b.has(mouse.0, mouse.1))) => IDC_ARROW,
                    (0, 0) if list.over_line() => IDC_HAND,
                    (0, 0) => IDC_SIZEALL,
                    (_, 0) => IDC_SIZEWE,
                    (0, _) => IDC_SIZENS,
                    (x, y) if x == y => IDC_SIZENWSE,
                    _ => IDC_SIZENESW,
                };
                CURSOR.set((main.hwnd.0 as isize, shape));
                if self.over {
                    let r = Rect::new(2.0, 2.0, w - 4.0, if look == Look::Glass { 80.0 } else { h - 4.0 });
                    let round = looks_of.0.corners.min(r.h / 2.0);
                    p.outline(r, round, 1.5, with(WHITE, if edges == (0, 0) { 0.3 } else { 0.75 }));
                    // Corner handles
                    let arm = round.max(10.0);
                    for (cx, cy, dx, dy) in [(r.x, r.y, 1.0, 1.0), (r.x + r.w, r.y, -1.0, 1.0), (r.x, r.y + r.h, 1.0, -1.0), (r.x + r.w, r.y + r.h, -1.0, -1.0)] {
                        let arc: Vec<_> = (0..=8).map(|i| (i as f32 / 8.0 * std::f32::consts::FRAC_PI_2).sin_cos()).map(|(sn, cs)| (cx + dx * arm * (1.0 - sn), cy + dy * arm * (1.0 - cs))).collect();
                        p.path(&arc, 3.0, with(WHITE, 0.95));
                    }
                }
                if p.end() {
                    main.show();
                    self.placed.overlay = Some((look, Spot { screen: s.work, at: main.at, scale: k, w, h }));
                } else if let Ok(new) = Painter::new(looks_of.0.font.family(), gpu) {
                    main.painter = new;
                    *list = List::default();
                }
            }
        } else {
            self.over = false;
            // Gone only for this song, it still belongs in clips of the last one
            if !empty {
                self.placed.overlay = None;
            }
            main.hide();
        }

        busy |= crate::bloom::follow(&mut top.shown, if want_island { 1.0 } else { 0.0 }, 9.0, dt);
        if top.shown > 0.0 {
            let s = screen(settings.island_at);
            let (w, h) = looks::ISLAND;
            top.painter.scale = s.scale * settings.size.clamp(0.75, 1.5);
            let k = top.painter.scale;
            let (pw, ph) = ((w * k) as i32, (h * k) as i32);
            let (mut x, mut y) = settings.island_at.unwrap_or(((s.work.left + s.work.right) / 2, s.work.top));
            // It holds on to Hindsight's island: right under it, and moving down when that one opens
            let host = hindsight::island();
            island.docked = host.is_some();
            island.up = false;
            if let Some(r) = host {
                let (hw, hh) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
                let hs = screen(Some(((r.left + r.right) / 2, (r.top + r.bottom) / 2)));
                let mut m = POINT::default();
                let _ = unsafe { GetCursorPos(&mut m) };
                let closed = hindsight::closed_height(hw, hh, hs.dpi);
                let over = m.x >= r.left && m.x < r.right && m.y >= r.top && m.y < r.bottom;
                let near = over && (self.dock > closed + 2.0 || m.y < r.top + closed as i32 + 4 || r.top > hs.work.top + (hs.work.bottom - hs.work.top) / 2);
                island.up = r.top > hs.work.top + (hs.work.bottom - hs.work.top) / 2;
                // It stays put while the mouse is on it
                let to = if island.hovered || island.held.is_some() { self.dock } else if near { hh } else { closed };
                if self.dock == 0.0 {
                    self.dock = to;
                }
                busy |= crate::bloom::follow(&mut self.dock, to, 16.0, dt);
                if settings.island_at.is_none() {
                    x = r.left + (hw / 2.0) as i32;
                    y = if island.up { r.bottom - self.dock as i32 - ph } else { r.top + self.dock as i32 - (6.0 * k) as i32 };
                }
            }
            if settings.island_look.style == IslandStyle::Notch && host.is_none() {
                // It's a part of the edge, so it only moves along it
                y = s.work.top;
            }
            top.at = (x - pw / 2, y);
            // The mouse opens it, unless a game has hidden the cursor
            let mut c = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
            let seen = !covered && unsafe { GetCursorInfo(&mut c) }.is_ok() && c.flags == CURSOR_SHOWING;
            let mouse = ((c.ptScreenPos.x - top.at.0) as f32 / k, (c.ptScreenPos.y - top.at.1) as f32 / k);
            let over = seen && !self.placing && island.shape().grow(if island.hovered { 8.0 } else { 0.0 }).has(mouse.0, mouse.1);
            self.away = if over { 0.0 } else { self.away + dt };
            // Just long enough to not flicker at the edge. Under Hindsight's island there's a gap to cross.
            let grace = if island.docked { 0.35 } else { 0.06 };
            island.hovered = over || (island.hovered && self.away < grace && seen);
            island.mouse = seen.then_some(mouse);
            top.click_through(!(over || island.held.is_some() || self.placing));
            island.lyrics_open = settings.look != Look::Off;
            island.notice = self.clip_state.lock().unwrap().notice().filter(|_| settings.clip_notice);
            if top.painter.begin(w, h).is_ok() {
                busy |= island.draw(&mut top.painter, back, &scene);
                if self.placing {
                    outline(&mut top.painter, Rect::new(1.0, 1.0, w - 2.0, 70.0));
                }
                if top.painter.end() {
                    top.show();
                    self.placed.island = Some(Spot { screen: s.work, at: top.at, scale: k, w, h });
                    (self.placed.docked, self.placed.up) = (island.docked, island.up);
                } else if let Ok(new) = Painter::new("", gpu) {
                    top.painter = new;
                    *island = Island::default();
                }
            }
        } else {
            self.placed.island = None;
            top.hide();
        }
        let busy = busy || (playing && (main.shown > 0.0 || top.shown > 0.0)) || island.hovered;
        self.draw_prefs(dt) || busy || self.over || self.drag.is_some() || self.placing
    }

    fn event(&mut self, e: Event) -> bool {
        let k = self.top.painter.scale;
        let looks_of = (self.settings.overlay_look.clone(), self.settings.island_look.clone());
        let scene = Scene {
            now: self.now.as_ref(),
            time: self.time,
            lyrics: None,
            lyrics_id: 0,
            searching: false,
            failed: false,
            art: None,
            moving: None,
            o: &looks_of.0,
            i: &looks_of.1,
            trim: true,
            mouse: None,
            dt: 0.0,
            clock: 0.0,
        };
        let command = match e {
            Event::Down(h, x, y) if h == self.main.hwnd.0 as isize => {
                let p = &self.main.painter;
                let (m, size) = ((x / p.scale, y / p.scale), p.dc().map_or((0.0, 0.0), |d| (d.1 as f32 / p.scale, d.2 as f32 / p.scale)));
                let button = looks::panel_buttons(size.0).iter().position(|b| b.has(m.0, m.1)).filter(|_| self.settings.look == Look::Panel);
                match button {
                    Some(0) => {
                        self.settings.locked = !self.settings.locked;
                        self.prefs_seen.1 = true;
                        self.save();
                    }
                    // The other buttons aren't there while it's pinned
                    _ if self.settings.locked => {}
                    Some(1) => self.open_prefs(),
                    Some(_) => self.toggle_lyrics(),
                    None => self.grab(Thing::Lyrics, edges_at(m, size)),
                }
                None
            }
            Event::Down(h, x, y) if h == self.third.hwnd.0 as isize => {
                let k = self.third.painter.scale;
                self.prefs.mouse = Some((x / k, y / k));
                return self.prefs_press();
            }
            Event::Down(_, _, _) if self.placing => {
                self.grab(Thing::Island, (0, 0));
                None
            }
            Event::Down(_, x, y) => {
                self.island.mouse = Some((x / k, y / k));
                let c = self.island.press(&scene);
                match self.island.pressed.take() {
                    Some(Hit::Lyrics) => self.toggle_lyrics(),
                    Some(_) => self.open_prefs(),
                    None => {}
                }
                c
            }
            Event::Move(h, x, y) if h == self.top.hwnd.0 as isize && self.island.held.is_some() => {
                self.island.mouse = Some((x / k, y / k));
                self.island.drag(&scene)
            }
            Event::Up => {
                let click = self.drag.take().map(|d| {
                    self.save();
                    d.what == Thing::Lyrics && !d.moved && d.edges == (0, 0)
                });
                if self.prefs.held.take().is_some() {
                    self.save();
                }
                let line = self.words.lyrics.clone().filter(|_| click == Some(true)).and_then(|l| self.list.pick(&l));
                // Clicking a line goes to it
                match line {
                    Some(t) if self.now.as_ref().is_some_and(|n| n.can_seek) => {
                        let t = (t - self.early() - if self.settings.seek_early { 0.3 } else { 0.0 }).max(0.0);
                        self.time = t;
                        Some(Command::Seek(t))
                    }
                    _ => self.island.release(),
                }
            }
            Event::Wheel(h, n) if h == self.top.hwnd.0 as isize && !self.placing => self.island.wheel(&scene, n),
            Event::Wheel(h, n) if h == self.main.hwnd.0 as isize => {
                self.list.wheel(n);
                None
            }
            Event::Wheel(h, n) if h == self.third.hwnd.0 as isize => {
                self.prefs.wheel(n);
                self.prefs_seen.1 = true;
                None
            }
            Event::Menu => return self.menu(),
            Event::Settings => {
                self.open_prefs();
                None
            }
            Event::Close => {
                self.put_away();
                None
            }
            // Every window hears it, so the icon can be back already
            Event::Taskbar => {
                let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.tray) };
                self.in_tray = false;
                self.set_tray();
                None
            }
            Event::Clip => {
                let text = self.clip_state.lock().unwrap().text.clone();
                if self.settings.tray && text.contains("has its lyrics") {
                    self.balloon("Your clip is ready", &text);
                }
                self.prefs_seen.1 = true;
                None
            }
            _ => None,
        };
        if let Some(c) = command {
            self.press(c);
        }
        true
    }

    fn press(&mut self, c: Command) {
        match (&self.player, &mut self.now) {
            (Some(p), _) => p.press(c),
            (None, Some(n)) => match c {
                Command::Toggle => {
                    (n.position, n.at) = (n.time(), Instant::now());
                    n.playing = !n.playing;
                }
                Command::Seek(t) => (n.position, n.at) = (t, Instant::now()),
                Command::Shuffle(on) => n.shuffle = Some(on),
                Command::Repeat(r) => n.repeat = Some(r),
                Command::Volume(v) => n.volume = Some(v),
                Command::Refresh => {}
                Command::Previous | Command::Next => (n.position, n.at) = (0.0, Instant::now()),
            },
            _ => {}
        }
    }

    fn balloon(&mut self, title: &str, text: &str) {
        let mut n = self.tray;
        n.uFlags = NIF_INFO;
        n.dwInfoFlags = NIIF_NONE;
        wide(title, &mut n.szInfoTitle);
        wide(text, &mut n.szInfo);
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
    }

    fn grab(&mut self, what: Thing, edges: (i32, i32)) {
        let surface = match what {
            Thing::Lyrics => &self.main,
            Thing::Island => &self.top,
            Thing::Settings => &self.third,
        };
        let ((l, t), (_, w, h)) = (surface.at, surface.painter.dc().unwrap_or_default());
        let shape = *self.settings.shape(self.settings.look);
        self.drag = Some(Grab { what, edges, from: cursor(), rect: RECT { left: l, top: t, right: l + w, bottom: t + h }, shape, moved: false });
    }

    /// Keeps what's held under the mouse: moves it, or pulls its edges.
    fn follow_mouse(&mut self) {
        let Some(d) = &mut self.drag else { return };
        let m = cursor();
        let (dx, dy) = (m.0 - d.from.0, m.1 - d.from.1);
        d.moved |= dx.abs().max(dy.abs()) > 4;
        if !d.moved {
            return;
        }
        let on = screen(Some(m)).work;
        let (r, look) = (d.rect, self.settings.look);
        if d.edges == (0, 0) {
            let mid = ((r.left + r.right) / 2 + dx).clamp(on.left, on.right - 1);
            let top = (r.top + dy).clamp(on.top, on.bottom - 40);
            match d.what {
                Thing::Lyrics => *self.settings.place(look) = Some((mid, top)),
                Thing::Island => *self.settings.place(Look::Off) = Some((mid, top)),
                Thing::Settings => self.prefs.at = Some((mid, top)),
            }
            return;
        }
        let base = screen(Some(((r.left + r.right) / 2, r.top))).scale;
        let (w0, h0) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let (ex, ey) = d.edges;
        let (mut w, mut h) = (w0 + (dx * ex) as f32, h0 + (dy * ey) as f32);
        let (lw, lh) = look.least();
        let mut zoom = d.shape.zoom;
        if ex != 0 && ey != 0 || look == Look::Glass && ey != 0 {
            // A corner makes everything bigger or smaller, words included
            let grown = if ex != 0 && look != Look::Glass { (w / w0 + h / h0) / 2.0 } else { h / h0 };
            zoom = (zoom * grown).clamp(ZOOM.0, ZOOM.1);
            let f = zoom / d.shape.zoom;
            h = h0 * f;
            if look != Look::Glass || ex != 0 {
                w = w0 * f;
            }
        }
        let k = base * zoom;
        (w, h) = (w.clamp(lw * k, (on.right - on.left) as f32), h.clamp(lh * k, (on.bottom - on.top) as f32));
        let left = if ex < 0 { r.right as f32 - w } else if ex == 0 { r.left as f32 + (w0 - w) / 2.0 } else { r.left as f32 };
        let top = if ey < 0 { r.bottom as f32 - h } else { r.top as f32 };
        *self.settings.shape(look) = Shape { w: w / base, h: if look == Look::Glass { d.shape.h } else { h / base }, zoom };
        *self.settings.place(look) = Some(((left + w / 2.0) as i32, top as i32));
    }

    /// Puts the icon by the clock, or takes it away.
    fn set_tray(&mut self) {
        if self.settings.tray != self.in_tray {
            let done = unsafe { Shell_NotifyIconW(if self.settings.tray { NIM_ADD } else { NIM_DELETE }, &self.tray) }.as_bool();
            self.in_tray = self.settings.tray && done;
        }
    }

    /// Closes the window. The app goes on by the clock, or on the taskbar when there's no icon to open it with.
    fn put_away(&mut self) {
        self.set_tray();
        let _ = unsafe { ShowWindow(self.third.hwnd, if self.in_tray { SW_HIDE } else { SW_MINIMIZE }) };
    }

    fn open_prefs(&mut self) {
        unsafe {
            if IsIconic(self.third.hwnd).as_bool() {
                let _ = ShowWindow(self.third.hwnd, SW_RESTORE);
            } else if !IsWindowVisible(self.third.hwnd).as_bool() {
                let _ = ShowWindow(self.third.hwnd, SW_SHOWNORMAL);
            }
            let _ = SetForegroundWindow(self.third.hwnd);
        }
    }

    fn draw_prefs(&mut self, dt: f32) -> bool {
        self.prefs.open = unsafe { IsWindowVisible(self.third.hwnd).as_bool() && !IsIconic(self.third.hwnd).as_bool() };
        if !self.prefs.open {
            self.third.shown = 0.0;
            return false;
        }
        // It only changes with the mouse and now and then by itself, so it isn't drawn with every picture
        // of the lyrics
        let m = cursor();
        if self.prefs_seen.0 == m && !self.prefs_seen.1 && self.prefs_seen.2.elapsed() < Duration::from_millis(120) && self.prefs.held.is_none() && self.third.shown == 1.0 {
            return false;
        }
        let dt = self.prefs_seen.2.elapsed().as_secs_f32().min(0.1).max(dt);
        let groups = self.groups();
        let App { third, prefs, back, theme, .. } = self;
        let mut busy = crate::bloom::follow(&mut third.shown, 1.0, 16.0, dt);
        let s = screen(prefs.at);
        let (w, h) = prefs::SIZE;
        let (sw, sh) = ((s.work.right - s.work.left) as f32, (s.work.bottom - s.work.top) as f32);
        third.painter.scale = s.dpi.max(sh / 1300.0).min(sw * 0.94 / w).min(sh * 0.9 / h);
        let k = third.painter.scale;
        let (mid, top) = prefs.at.unwrap_or(((s.work.left + s.work.right) / 2, s.work.top + ((sh - h * k) / 2.0) as i32));
        third.at = (mid - (w * k / 2.0) as i32, top);
        third.click_through(false);
        let (mx, my) = cursor();
        prefs.mouse = Some(((mx - third.at.0) as f32 / k, (my - third.at.1) as f32 / k));
        if third.painter.begin(w, h).is_ok() {
            busy |= prefs.draw(&mut third.painter, back, theme, &groups, dt);
            if third.painter.end() {
                third.painter.trim_corners(16.0);
                third.show();
            } else if let Ok(new) = Painter::new("", self.settings.gpu) {
                self.third.painter = new;
            }
        }
        self.prefs_seen = (m, busy, Instant::now());
        if let Some((key, part)) = self.prefs.slide() {
            self.slide(key, part);
        }
        busy
    }

    /// What the open tab of the settings shows.
    fn groups(&self) -> Groups {
        let s = &self.settings;
        let row = |key, label, note: &str, control| Row { key, label, note: note.into(), control };
        let set = |key, label, note: &str| options::row(s, key, label, note);
        let look = if s.look == Look::Off { s.last_look } else { s.look };
        let shape = match look {
            Look::Glass => s.glass_box,
            Look::Floating => s.floating_box,
            _ => s.panel_box,
        };
        let early = |v: f64| if v.abs() < 0.005 { "On time".to_string() } else { format!("{:.0} ms {}", v.abs() * 1000.0, if v > 0.0 { "earlier" } else { "later" }) };
        let offset = |v: f64| Control::Slider(((v + 2.0) / 4.0) as f32, early(v), 0.5);
        match self.prefs.tab {
            0 => {
                let source = match (&self.words.lyrics, self.words.searching) {
                    (Some(l), _) => format!("From {}.", l.credit),
                    (None, true) if self.words.failed > 0 => "The lyrics sources can't be reached. Trying again soon.".into(),
                    (None, true) => "Looking for lyrics…".into(),
                    (None, false) if self.now.is_none() => "Nothing is playing.".into(),
                    _ => "No source has lyrics for this song.".into(),
                };
                let name = self.song_name();
                let own = s.song_early.get(&name).copied().unwrap_or(0.0);
                let linked = self.link.lock().unwrap().linked();
                let off = if linked { "The extension in Spotify picks the source while it's connected. These are for when it isn't." } else { "" };
                let from = sources::SOURCES.iter().enumerate().map(|(i, (id, label))| {
                    row(Key::Source(i), label, if i == 0 { off } else { "" }, Control::Switch(!s.sources_off.iter().any(|o| o == id)))
                });
                vec![
                    ("This Song", vec![
                        row(Key::Refresh, "Lyrics", &source, Control::Button("Refresh")),
                        row(Key::SongEarly, "Offset for This Song", &if name.is_empty() { String::new() } else { format!("Only for {name}. Adds to the one for all songs.") }, offset(own)),
                    ]),
                    ("Timing", vec![
                        row(Key::Early, "Playback Offset", "For all songs. Move this if the words run ahead of the music or behind it.", offset(s.early)),
                        set(Key::Lead, "Early Scroll", "Lines move up this long before they're sung."),
                        set(Key::SeekEarly, "Seek Fade-in Compensation", "Clicking a line starts 300 ms before it, so Spotify's fade-in doesn't clip the first word."),
                        set(Key::AutoScroll, "Auto-scroll Unsynced Lyrics", "Lyrics without timing move along with the song's length."),
                    ]),
                    ("Words", vec![
                        set(Key::Words, "Visual Style", "Bloom lifts words as they're sung and makes held letters swell and glow. Simple only lights them."),
                        set(Key::HideAdlibs, "Hide Ad-libs", "Leaves out anything in ( ), like (yeah) and (ooh). The rest keeps its timing."),
                        set(Key::Merge, "Join Split Words", "Shows a word sung in syllables as one word. Steadily Sung keeps only words with no gap and an even pace; Held Words only those long enough to light up letter by letter."),
                        set(Key::Pace, "Keep Syllable Pace", "A word that lights up letter by letter follows each syllable's timing."),
                        set(Key::Lift, "Word Lift", "How far words rise as they're sung."),
                        set(Key::Glow, "Glow", "How strongly held letters glow."),
                        set(Key::Swell, "Held Letters Swell", ""),
                        set(Key::Romanize, "Romanization", "Shows Japanese, Korean, Chinese and others in Latin letters. Needs the extension connected in Spotify."),
                    ]),
                    ("Sources", from.collect()),
                ]
            }
            1 => vec![
                ("Overlay", vec![
                    row(Key::Overlay, "Lyrics Overlay", "Also the microphone button on the island. Drag the overlay to move it, an edge to resize it, or a corner to make the words bigger. Click a line to play from there, and scroll to see the others.", Control::Switch(s.look != Look::Off)),
                    row(Key::Style, "Style", "Each style remembers its own place and size.", Control::Choice(vec!["Panel", "Glass Bar", "Floating Text"], match look { Look::Glass => 1, Look::Floating => 2, _ => 0 })),
                    set(Key::Lock, "Pin in Place", "Clicks go through to the game, so the overlay can't be moved or clicked. The pin on the panel does the same, and lets go of it again."),
                    row(Key::ResetOverlay, "Place and Size", "Puts this style back where it started.", Control::Button("Reset")),
                ]),
                ("Text", vec![
                    row(Key::Zoom, "Lyrics Size", "", Control::Slider(((shape.zoom - 0.5) / 2.0).clamp(0.0, 1.0), format!("{:.0} %", shape.zoom * 100.0), 0.25)),
                    set(Key::Font, "Font", ""),
                    set(Key::Align, "Position", "Automatic puts the panel's lines at the left and the others in the middle."),
                    set(Key::Spacing, "Line Spacing", ""),
                    set(Key::Unsung, "Brightness Before It's Sung", ""),
                    set(Key::Coming, "Brightness of the Next Lines", ""),
                    set(Key::Shadow, "Text Shadow", "Floating text always has one."),
                ]),
                ("Lines", vec![
                    set(Key::Previous, "Previous Lines", "Lines that have already been sung. Show at the End brings them back once there are too few lines left to fill the panel."),
                    set(Key::Ahead, "Lines to Come", ""),
                    set(Key::Overlap, "Keep Overlapping Lines", "Two lines sung at once both stay up."),
                    set(Key::Hover, "Highlight on Hover", "Shows a soft box behind a line when you point at it."),
                    set(Key::Duet, "Duets on Both Sides", "The second singer's lines go on the other side."),
                    set(Key::DuetPadding, "Duet Line Padding", "Indents each singer's lines, so duets read as two columns."),
                ]),
                ("Song", vec![
                    set(Key::Info, "Song Info", "The cover, title and artist, above or below the panel's lyrics."),
                    set(Key::Cover, "Cover", "On the panel's song info and the glass bar."),
                    set(Key::MainArtist, "Main Artist Only", ""),
                    set(Key::Progress, "Progress Bar", ""),
                    set(Key::Credits, "Lyrics Source", "Says where the lyrics are from, at the bottom of the panel."),
                ]),
                ("When There Are No Synced Lyrics", vec![
                    set(Key::HideUnsynced, "Hide the Overlay", "It comes back by itself on the next song that has synced lyrics."),
                    set(Key::Notice, "No Lyrics Notice", ""),
                    set(Key::Skeleton, "Loading Skeleton", "Shows where lines will be while lyrics are being found."),
                ]),
            ],
            2 => vec![
                ("Overlay", vec![
                    set(Key::Fill, "Background", "Dynamic (Kawarp) swirls the cover. Glow is that over black. Cover Art is the cover itself, and Cover Colours a wash of its main colour."),
                    set(Key::Darkness, "Darkness", ""),
                    set(Key::Opacity, "Opacity", ""),
                    set(Key::Blur, "Image Blur", "For Cover Art, on the island as well."),
                    set(Key::Corners, "Round Corners", ""),
                    set(Key::Border, "Border", ""),
                ]),
                ("Dynamic (Kawarp)", vec![
                    set(Key::Speed, "Speed", "For the overlay and the island."),
                    set(Key::Saturation, "Saturation", ""),
                    set(Key::Brightness, "Brightness", ""),
                    set(Key::Readable, "Keep Text Readable", "Darkens pale covers until white text reads on them."),
                ]),
            ],
            3 => vec![
                ("Island", vec![
                    set(Key::Island, "Show the Island", if self.prefs.hindsight { "It goes under Hindsight's island when that's on, and only adds what that one lacks." } else { "At the top of the screen, with the line being sung. Point at it for more." }),
                    set(Key::IslandStyle, "Style", match s.island_look.style {
                        IslandStyle::Island => "The line being sung, beside the cover.",
                        IslandStyle::Notch => "Black and joined to the top edge, like a MacBook's. Background and gap don't change it.",
                        IslandStyle::Live => "Like one on an iPhone's Lock Screen: the cover, the line being sung, and how far the song is.",
                        IslandStyle::Card => "Two rows: the song, and the line being sung.",
                    }),
                    set(Key::IslandShows, "Shows", "While a line is being sung. The rest of the time it's the artist and title."),
                    set(Key::IslandArtist, "Main Artist Only", "Leaves the others out, so it doesn't get too long."),
                    set(Key::IslandCover, "Cover", ""),
                    set(Key::MovingCovers, "Animated Covers", &format!("Covers that move, on the island, the panel and the glass bar, for albums that have one on Apple Music. It looks up the song there. {}", self.cover.as_ref().filter(|_| s.moving_covers).map_or("", Cover::says))),
                    set(Key::IslandBars, "Music Bars", ""),
                    set(Key::IslandOpens, "Open When Pointed At", ""),
                ]),
                ("Size", vec![
                    set(Key::IslandSize, "Island Size", ""),
                    set(Key::IslandFit, "Width", "Artist and Title makes it as long as the song's name. Long names get smaller to fit. Lines too long for it slide along as they're sung."),
                    set(Key::IslandOpenFit, "Width When Open", "Short names still get enough room for the buttons."),
                    set(Key::IslandWidth, "Set Width", "For Set Width, and the most it grows to with lyrics."),
                    set(Key::IslandBounce, "Bounce", "How springy it is when it opens."),
                ]),
                ("Background", vec![
                    set(Key::IslandFill, "Background", ""),
                    set(Key::IslandDarkness, "Darkness", ""),
                    set(Key::IslandOpacity, "Opacity", ""),
                    set(Key::IslandBorder, "Border", ""),
                ]),
                ("Place", vec![
                    set(Key::IslandGap, "Gap from the Top", ""),
                    row(Key::MoveIsland, "Move the Island", "Turn this on, drag the island, then turn it off.", Control::Switch(self.placing)),
                    row(Key::ResetIsland, "Put It Back", if self.prefs.hindsight { "In the middle at the top, or under Hindsight's." } else { "In the middle at the top." }, Control::Button("Reset")),
                ]),
            ],
            4 => {
                let folder = hindsight::clips_folder(&s.clips_folder);
                let state = self.clip_state.lock().unwrap().text.clone();
                let found = if folder.exists() { "" } else { " This folder isn't there yet." };
                vec![
                    ("Hindsight", vec![set(Key::WithHindsight, "Only While Hindsight Is Open", if self.hindsight.0 { "Hindsight is open." } else { "Hindsight is closed." })]),
                    ("Clips", vec![
                        set(Key::Clips, "Lyrics in Clips", "Hindsight records the game without what's over it, so this adds them to each new clip a few seconds after it's saved. Wait for that before you open it. Choose Nothing if Hindsight's Capture is set to Monitor, as that has them already."),
                        row(Key::ClipState, "Last Clip", &if state.is_empty() { "None yet. Save a clip while music is playing.".to_string() } else { state }, Control::None),
                        set(Key::ClipOverlay, "Show the Lyrics Overlay", "When it was open."),
                        set(Key::ClipIsland, "Show the Island", "When it was on."),
                        set(Key::ClipNotice, "Progress on the Island", "It shows how far a clip is, and when it's ready."),
                        set(Key::KeepOriginals, "Keep the Originals", "Clips as they were before lyrics were added, in Videos, lyrisle, Originals. They take up as much space again."),
                        row(Key::OpenPictures, match s.in_clips { InClips::Copy => "Copies", InClips::Animation => "Lyrics for Clips", _ => "Originals" }, match s.in_clips { InClips::Copy => "In Hindsight's Exports folder. Hindsight shows them after a Scan in its Storage settings.", _ => "In Videos, in the folder lyrisle." }, Control::Button("Open Folder")),
                        row(Key::ChooseClips, "Hindsight's Clips", &format!("{}.{found}", folder.display()), Control::Button("Choose…")),
                    ]),
                ]
            }
            _ => {
                let linked = self.link.lock().unwrap().linked();
                let state = if linked { "Connected. Lyrics, picks and volume come from the extension in Spotify." } else { "Not connected. Lyrics are found without it. For Spotify's own lyrics, romanization and your picks, the lyrisle extension has to be in Spotify." };
                vec![
                    ("Spotify Extension", vec![row(Key::Info2, "Connection", state, Control::None)]),
                    ("App", vec![
                        row(Key::Startup, "Start with Windows", "Waits by the clock until you open it.", Control::Switch(setup::starts())),
                        set(Key::Tray, "Tray Icon", "Closing this window keeps lyrisle running as an icon by the clock. Without the icon it stays on the taskbar."),
                        row(Key::Hidden, "Hide Everything", "Hides the overlay and the island until this is off again.", Control::Switch(self.hidden)),
                        set(Key::Rate, "Frame Rate", "How often the lyrics are drawn."),
                        set(Key::Gpu, "Draw with the Graphics Card", "Usually less smooth while a game is using it."),
                        set(Key::Case, "Letter Case", "For all text: lyrics, titles and this window."),
                        set(Key::Trim, "Hide Featured Artists", "Leaves (feat. …) and (ft. …) out of song titles."),
                        set(Key::Updates, "Update Automatically", "Gets new versions from GitHub, and puts them in when no music is playing."),
                        match self.updates.as_ref().map(Updates::state).unwrap_or_default() {
                            update::State::Ready(_) => row(Key::UpdateNow, "Updates", "A new version is ready.", Control::Button("Update Now")),
                            state => row(Key::UpdateNow, "Updates", match state {
                                update::State::Starting => "Putting it in…",
                                update::State::Checking => "Looking…",
                                update::State::Newest => "This is the newest version.",
                                update::State::Failed => "Couldn't get updates. It tries again later.",
                                _ => "Not checked yet.",
                            }, Control::Button("Check Now")),
                        },
                        row(Key::ResetAll, "All Settings", "Puts every setting back, places and sizes included.", Control::Button("Reset All")),
                        row(Key::Quit, "Quit", "Closing this window doesn't quit it.", Control::Button("Quit")),
                    ]),
                ]
            }
        }
    }

    fn slide(&mut self, key: Key, part: f32) {
        // Settles on the usual value when close to it
        let snap = |v: f32, usual: f32, near: f32| if (v - usual).abs() < near { usual } else { v };
        match key {
            Key::Zoom => {
                let look = if self.settings.look == Look::Off { self.settings.last_look } else { self.settings.look };
                let zoom = snap((0.5 + part * 2.0 * 1.0).max(ZOOM.0), 1.0, 0.04);
                let b = self.settings.shape(look);
                // The box grows with the words
                let f = zoom / b.zoom;
                *b = Shape { w: b.w * f, h: if look == Look::Glass { b.h } else { b.h * f }, zoom };
            }
            Key::Early | Key::SongEarly => {
                let v = snap(((part * 4.0 - 2.0) * 100.0).round() / 100.0, 0.0, 0.03) as f64;
                let name = self.song_name();
                if key == Key::Early {
                    self.settings.early = v;
                } else if v == 0.0 {
                    self.settings.song_early.remove(&name);
                } else if !name.is_empty() {
                    self.settings.song_early.insert(name, v);
                }
            }
            _ => options::slide(&mut self.settings, key, part),
        }
    }

    /// False when it's time to quit.
    fn prefs_press(&mut self) -> bool {
        let act = self.prefs.press();
        self.prefs_seen.1 = true;
        let last = if self.settings.look == Look::Off { self.settings.last_look } else { self.settings.look };
        match act {
            Act::Close => {
                self.put_away();
            }
            Act::Drag => self.grab(Thing::Settings, (0, 0)),
            Act::Choose(key, i) if options::list(&mut self.settings, key, Some(i)).is_some() => {
                if key == Key::Font {
                    self.repaint();
                }
            }
            Act::Choose(Key::Style, i) => self.set_look([Look::Panel, Look::Glass, Look::Floating][i.min(2)]),
            Act::Press(key) => match key {
                Key::Overlay => self.toggle_lyrics(),
                Key::ResetOverlay => {
                    *self.settings.shape(last) = last.shape();
                    *self.settings.place(last) = None;
                }
                Key::Refresh => self.refresh(),
                Key::MoveIsland => self.placing = !self.placing,
                Key::ResetIsland => {
                    self.placing = false;
                    self.settings.island_at = None;
                }
                Key::OpenPictures => {
                    let clips = hindsight::clips_folder(&self.settings.clips_folder);
                    let folder = match (self.settings.in_clips, clips.parent()) {
                        (InClips::Copy, Some(p)) => p.join("Exports"),
                        (InClips::Animation, _) => hindsight::pictures_folder(),
                        _ => hindsight::originals_folder(),
                    };
                    let _ = std::fs::create_dir_all(&folder);
                    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(folder.as_os_str()), None, None, SW_SHOWNORMAL) };
                }
                Key::ChooseClips => {
                    if let Some(f) = pick_folder(self.third.hwnd) {
                        self.settings.clips_folder = f;
                    }
                }
                Key::Startup => setup::start_with_windows(!setup::starts()),
                Key::Tray => {
                    self.settings.tray = !self.settings.tray;
                    self.set_tray();
                }
                Key::Source(i) => {
                    let id = sources::SOURCES[i].0;
                    let off = &mut self.settings.sources_off;
                    match off.iter().position(|o| o == id) {
                        Some(at) => drop(off.remove(at)),
                        None => off.push(id.into()),
                    }
                    cache::clear();
                }
                Key::ResetAll => {
                    let s = &self.settings;
                    let kept = (s.clips_folder.clone(), s.tray);
                    self.settings = Settings { clips_folder: kept.0, tray: kept.1, ..Default::default() };
                    self.placing = false;
                    self.repaint();
                }
                Key::Hidden => self.hidden = !self.hidden,
                Key::UpdateNow => {
                    if let Some(u) = &self.updates {
                        match u.state() {
                            update::State::Ready(_) => u.put_in(false),
                            _ => u.check(),
                        }
                    }
                }
                Key::Quit => return false,
                _ => {
                    if let Some(on) = options::flag(&mut self.settings, key) {
                        *on = !*on;
                    }
                    if key == Key::Gpu {
                        self.repaint();
                    }
                }
            },
            _ => {}
        }
        self.save();
        true
    }

    /// Makes everything that draws again.
    fn repaint(&mut self) {
        let (font, gpu) = (self.settings.overlay_look.font.family(), self.settings.gpu);
        for (surface, font) in [(&mut self.main, font), (&mut self.top, ""), (&mut self.third, "")] {
            if let Ok(new) = Painter::new(font, gpu) {
                surface.painter = new;
            }
        }
        self.list = List::default();
        self.island = Island::default();
    }

    /// Looks for the lyrics again.
    fn refresh(&mut self) {
        if let Some(n) = &self.now {
            cache::remove(&saved_as(&n.song));
        }
        self.press(Command::Refresh);
        let sent = self.link.lock().unwrap().sent;
        if let Some(n) = &self.now {
            self.words = Words { key: n.key.clone(), searching: true, since: Some(Instant::now()), sent, id: self.words.id + 1, ..Default::default() };
        }
    }

    fn set_look(&mut self, look: Look) {
        self.settings.look = look;
        if look != Look::Off {
            self.settings.last_look = look;
        }
        self.list = List::default();
        self.main.shown = 0.0;
    }

    /// The island's lyrics button.
    fn toggle_lyrics(&mut self) {
        let open = self.settings.look != Look::Off;
        self.set_look(if open { Look::Off } else { self.settings.last_look });
        self.save();
    }

    fn save(&self) {
        self.settings.save();
        *self.options.lock().unwrap() = self.settings.clone();
    }

    /// The tray icon's menu. False when it's time to quit.
    fn menu(&mut self) -> bool {
        let chosen = unsafe {
            let Ok(m) = CreatePopupMenu() else { return true };
            let s = &self.settings;
            let items = [
                (1, "Open lyrisle", false), (0, "", false),
                (4, "Lyrics Overlay", s.look != Look::Off), (5, "Island", s.island), (7, "Pin the Overlay", s.locked), (2, "Hide Everything", self.hidden), (0, "", false),
                (8, "Animated Covers", s.moving_covers), (9, "Hide Ad-libs", s.hide_adlibs), (0, "", false),
                (10, "Lyrics in Clips", s.in_clips != InClips::Off), (11, "Only While Hindsight Is Open", s.with_hindsight), (0, "", false),
                (6, "Start with Windows", setup::starts()), (3, "Quit", false),
            ];
            // The part for Hindsight is only there when Hindsight is
            for (id, text, on) in items.into_iter().enumerate().filter(|(i, _)| self.prefs.hindsight || !(10..13).contains(i)).map(|i| i.1) {
                let kind = if id == 0 { MF_SEPARATOR } else if on { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(m, kind, id, &HSTRING::from(text));
            }
            let (x, y) = cursor();
            // Without this the menu stays open when you click elsewhere
            let _ = SetForegroundWindow(self.main.hwnd);
            let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, None, self.main.hwnd, None).0;
            let _ = DestroyMenu(m);
            id
        };
        match chosen {
            1 => self.open_prefs(),
            2 => self.hidden = !self.hidden,
            4 => self.toggle_lyrics(),
            5 | 7..=11 => {
                let s = &mut self.settings;
                match chosen {
                    5 => s.island = !s.island,
                    7 => s.locked = !s.locked,
                    8 => s.moving_covers = !s.moving_covers,
                    9 => s.hide_adlibs = !s.hide_adlibs,
                    11 => s.with_hindsight = !s.with_hindsight,
                    // Back to the way it was put in them before
                    _ if s.in_clips == InClips::Off => s.in_clips = self.clips_before.unwrap_or(InClips::Clip),
                    _ => self.clips_before = Some(std::mem::replace(&mut s.in_clips, InClips::Off)),
                }
                self.prefs_seen.1 = true;
                self.save();
            }
            6 => setup::start_with_windows(!setup::starts()),
            3 => return false,
            _ => {}
        }
        true
    }
}

/// Which edges of a box the mouse is on.
fn edges_at((x, y): (f32, f32), (w, h): (f32, f32)) -> (i32, i32) {
    let side = |v: f32, long: f32, near: f32| if v < near { -1 } else if v > long - near { 1 } else { 0 };
    let e = (side(x, w, 9.0), side(y, h, 9.0));
    // Corners are easier to catch
    let c = (side(x, w, 20.0), side(y, h, 20.0));
    if c.0 != 0 && c.1 != 0 { c } else { e }
}

fn outline(p: &mut Painter, r: Rect) {
    // Not quite see-through, so all of it can be grabbed
    p.round_rect(r, 14.0, [0.0, 0.0, 0.0, 0.25]);
    p.outline(r, 14.0, 2.0, with(WHITE, 0.8));
    let text = "Drag me, then turn off Move the Island in settings";
    let w = p.width(text, 13.0, true);
    p.text(text, r.x + (r.w - w).max(0.0) / 2.0, r.y + r.h - 22.0, 13.0, true, with(WHITE, 0.95));
}

fn pick_folder(owner: HWND) -> Option<String> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        d.Show(Some(owner)).ok()?;
        let name = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as _));
        s
    }
}
