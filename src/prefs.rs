//! The settings window, laid out and colored like defend's own settings inside Spotify.
use crate::bloom::follow;
use crate::draw::{with, Painter, Rect, WHITE};
use crate::looks::{icon, Backdrop};
use crate::theme::Theme;
use std::collections::HashMap;

pub const SIZE: (f32, f32) = (940.0, 700.0);
const SIDE: f32 = 216.0;
pub const TABS: [&str; 6] = ["Lyrics", "Overlay", "Background", "Island", "Hindsight", "General"];
/// Which of them is only there with Hindsight.
pub const HINDSIGHT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    // Lyrics
    Refresh,
    Early,
    SongEarly,
    SeekEarly,
    Lead,
    AutoScroll,
    Words,
    Lift,
    Glow,
    Swell,
    Merge,
    HideAdlibs,
    MovingCovers,
    Updates,
    UpdateNow,
    Pace,
    Romanize,
    Source(usize),
    // Overlay
    Overlay,
    Style,
    Zoom,
    Lock,
    ResetOverlay,
    Font,
    Align,
    Spacing,
    Ahead,
    Previous,
    Overlap,
    Unsung,
    Coming,
    Duet,
    DuetPadding,
    Hover,
    Shadow,
    Fill,
    Darkness,
    Opacity,
    Blur,
    Corners,
    Border,
    Info,
    Cover,
    MainArtist,
    Progress,
    Credits,
    Notice,
    HideUnsynced,
    Skeleton,
    // Background
    Speed,
    Saturation,
    Brightness,
    Readable,
    // Island
    Island,
    IslandStyle,
    IslandShows,
    IslandArtist,
    IslandCover,
    IslandBars,
    IslandOpens,
    IslandSize,
    IslandFit,
    IslandOpenFit,
    IslandWidth,
    IslandBounce,
    IslandFill,
    IslandDarkness,
    IslandOpacity,
    IslandBorder,
    IslandGap,
    MoveIsland,
    ResetIsland,
    // The rest
    WithHindsight,
    Clips,
    ClipOverlay,
    ClipIsland,
    KeepOriginals,
    ClipNotice,
    ClipState,
    OpenPictures,
    ChooseClips,
    Trim,
    Case,
    Rate,
    Gpu,
    Startup,
    Tray,
    Hidden,
    ResetAll,
    Quit,
    Info2,
}

pub enum Control {
    Switch(bool),
    Choice(Vec<&'static str>, usize),
    /// How far along it is, what it says, and where its usual value is.
    Slider(f32, String, f32),
    Button(&'static str),
    None,
}

pub struct Row {
    pub key: Key,
    pub label: &'static str,
    pub note: String,
    pub control: Control,
}

pub type Groups = Vec<(&'static str, Vec<Row>)>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Close,
    Tab(usize),
    Press(Key),
    Open(Key),
    Choose(Key, usize),
    Slide(Key),
    /// Nothing to press here, so the window moves.
    Drag,
}

#[derive(Default)]
pub struct Prefs {
    /// Whether Hindsight is on this PC.
    pub hindsight: bool,
    pub open: bool,
    pub tab: usize,
    /// Zero until it's first opened.
    pub at: Option<(i32, i32)>,
    pub mouse: Option<(f32, f32)>,
    /// The slider being dragged.
    pub held: Option<(Key, Rect)>,
    list: Option<Key>,
    areas: Vec<(Rect, Act)>,
    switches: HashMap<Key, f32>,
    scroll: f32,
    scrolled: f32,
    tall: f32,
}

impl Prefs {
    pub fn hit(&self) -> Act {
        let Some((x, y)) = self.mouse else { return Act::Drag };
        self.areas.iter().rev().find(|(r, _)| r.has(x, y)).map_or(Act::Drag, |a| a.1)
    }

    /// What a press does. Opening lists and dragging sliders stays in here.
    pub fn press(&mut self) -> Act {
        let act = self.hit();
        let open = self.list.take();
        match act {
            Act::Open(k) if open != Some(k) => self.list = Some(k),
            Act::Slide(k) => self.held = self.areas.iter().find(|a| a.1 == act).map(|a| (k, a.0)),
            Act::Tab(t) => {
                self.tab = t;
                (self.scroll, self.scrolled) = (0.0, 0.0);
            }
            _ => {}
        }
        act
    }

    /// Where the held slider has been dragged to.
    pub fn slide(&self) -> Option<(Key, f32)> {
        let ((k, r), (x, _)) = (self.held?, self.mouse?);
        Some((k, ((x - r.x) / r.w).clamp(0.0, 1.0)))
    }

    pub fn wheel(&mut self, steps: f32) {
        self.list = None;
        self.scroll = (self.scroll - steps * 80.0).clamp(0.0, (self.tall - SIZE.1 + 110.0).max(0.0));
    }

    pub fn draw(&mut self, p: &mut Painter, back: &Backdrop, t: &Theme, groups: &Groups, dt: f32) -> bool {
        let (w, h) = SIZE;
        let (ink, muted) = (with(t.ink, 1.0), with(t.muted, 1.0));
        let hair = with(t.ink, 0.12);
        let mouse = self.mouse;
        let over = |r: Rect| mouse.is_some_and(|(x, y)| r.has(x, y));
        self.areas.clear();
        let mut moving = follow(&mut self.scrolled, self.scroll, 18.0, dt);

        // The frame: the cover's color, very dark, with a little of the moving background
        let all = Rect::new(0.0, 0.0, w, h);
        p.round_rect(all, 16.0, with(t.deep.map(|v| v * 0.62), 1.0));
        back.fill(p, all, 16.0, 0.1);
        p.clip(Rect::new(0.0, 0.0, w, h));
        icon::mark(p, w - 196.0, -84.0, 270.0, with(WHITE, 0.06));
        p.unclip();
        p.clip(Rect::new(0.0, 0.0, SIDE, h));
        p.round_rect(Rect::new(0.0, 0.0, SIDE + 40.0, h), 16.0, with(t.deep, 0.62));
        p.unclip();
        p.round_rect(Rect::new(SIDE - 1.0, 0.0, 1.0, h), 0.0, hair);

        icon::mark(p, 19.0, 18.0, 23.0, with(WHITE, 0.85));
        p.text("lyrisle", 46.0, 20.0, 13.0, true, muted);
        p.text("Settings", 22.0, 44.0, 24.0, true, ink);
        for (at, (i, name)) in TABS.iter().enumerate().filter(|(i, _)| *i != HINDSIGHT || self.hindsight).enumerate() {
            let r = Rect::new(12.0, 92.0 + at as f32 * 36.0, SIDE - 24.0, 34.0);
            if i == self.tab {
                p.round_rect(r, 8.0, with(t.ink, 0.14));
            } else if over(r) {
                p.round_rect(r, 8.0, with(t.ink, 0.07));
            }
            let c = if i == self.tab { ink } else { muted };
            tab_icon(p, i, r.x + 18.0, r.y + 17.0, c);
            p.text(name, r.x + 36.0, r.y + 8.0, 14.0, false, c);
            self.areas.push((r, Act::Tab(i)));
        }

        // Rows, under the title
        let (left, wide) = (SIDE + 32.0, w - SIDE - 64.0);
        p.clip(Rect::new(SIDE, 70.0, w - SIDE, h - 71.0));
        let top = 78.0 - self.scrolled;
        let mut y = top;
        let mut list = None;
        for (title, rows) in groups {
            p.text(title, left + 4.0, y, 13.0, true, muted);
            y += 25.0;
            // Heights first, so the card can go behind its rows
            let measured: Vec<_> = rows
                .iter()
                .map(|r| {
                    let room = match r.control {
                        Control::Slider(..) | Control::None => wide - 32.0,
                        _ => wide - 32.0 - 190.0,
                    };
                    let note = if r.note.is_empty() { vec![] } else { p.wrap(&r.note, 13.0, room.min(460.0)) };
                    let tall = 26.0 + 18.0 + note.len() as f32 * 18.0 + if note.is_empty() { 0.0 } else { 4.0 } + if matches!(r.control, Control::Slider(..)) { 54.0 } else { 0.0 };
                    (note, tall)
                })
                .collect();
            let card = Rect::new(left, y, wide, measured.iter().map(|m| m.1).sum());
            p.round_rect(card, 12.0, with(t.ink, 0.08));
            p.outline(card, 12.0, 1.0, hair);
            for (i, (r, (note, tall))) in rows.iter().zip(measured).enumerate() {
                if i > 0 {
                    p.round_rect(Rect::new(left + 16.0, y, wide - 16.0, 1.0), 0.0, hair);
                }
                p.text(r.label, left + 16.0, y + 12.0, 14.0, false, ink);
                for (k, n) in note.iter().enumerate() {
                    p.text(n, left + 16.0, y + 34.0 + k as f32 * 18.0, 13.0, false, muted);
                }
                let right = left + wide - 16.0;
                // Rows scrolled under the title can't be pressed
                let live = |r: Rect| r.y > 66.0;
                match &r.control {
                    Control::Switch(on) => {
                        let b = Rect::new(right - 42.0, y + tall / 2.0 - 12.0, 42.0, 24.0);
                        let k = self.switches.entry(r.key).or_insert(if *on { 1.0 } else { 0.0 });
                        moving |= follow(k, if *on { 1.0 } else { 0.0 }, 18.0, dt);
                        let k = *k;
                        p.round_rect(b, 12.0, [0.0, 0.0, 0.0, 0.42 * (1.0 - k)]);
                        p.round_rect(b, 12.0, with(WHITE, (if over(b) { 0.52 } else { 0.42 }) * k));
                        p.outline(b, 12.0, 1.0, with(WHITE, 0.06 + 0.18 * k));
                        p.dot(b.x + 12.0 + 18.0 * k, b.y + 13.0, 10.0, [0.0, 0.0, 0.0, 0.25]);
                        p.dot(b.x + 12.0 + 18.0 * k, b.y + 12.0, 10.0, with(WHITE, 0.78 + 0.22 * k));
                        if live(b) {
                            self.areas.push((Rect::new(left, y, wide, tall), Act::Press(r.key)));
                        }
                    }
                    Control::Button(name) => {
                        let bw = p.width(name, 13.0, false) + 26.0;
                        let b = Rect::new(right - bw, y + tall / 2.0 - 15.0, bw, 30.0);
                        p.round_rect(b, 8.0, with(t.ink, if over(b) { 0.16 } else { 0.08 }));
                        p.outline(b, 8.0, 1.0, hair);
                        p.text(name, b.x + 13.0, b.y + 6.5, 13.0, false, ink);
                        if live(b) {
                            self.areas.push((b, Act::Press(r.key)));
                        }
                    }
                    Control::Choice(names, now) => {
                        let widest = names.iter().map(|n| p.width(n, 13.0, false)).fold(0.0, f32::max);
                        let b = Rect::new(right - widest - 44.0, y + tall / 2.0 - 15.0, widest + 44.0, 30.0);
                        p.round_rect(b, 8.0, with(t.ink, if over(b) { 0.16 } else { 0.08 }));
                        p.outline(b, 8.0, 1.0, hair);
                        p.text(names[*now], b.x + 12.0, b.y + 6.5, 13.0, false, ink);
                        let (cx, cy) = (b.x + b.w - 16.0, b.y + 15.0);
                        p.line(&[(cx - 3.5, cy - 1.5), (cx, cy + 2.0), (cx + 3.5, cy - 1.5)], 1.5, muted);
                        if live(b) {
                            self.areas.push((b, Act::Open(r.key)));
                        }
                        if self.list == Some(r.key) {
                            list = Some((b, r.key, names, *now));
                        }
                    }
                    Control::Slider(part, says, usual) => {
                        let b = Rect::new(left + 16.0, y + tall - 60.0, wide - 32.0, 20.0);
                        let mid = b.y + 10.0;
                        p.round_rect(Rect::new(b.x, mid - 2.0, b.w, 4.0), 2.0, with(WHITE, 0.2));
                        p.round_rect(Rect::new(b.x + b.w * usual - 1.0, mid - 6.0, 2.0, 12.0), 1.0, with(t.ink, 0.2));
                        let (from, to) = if *usual == 0.5 { (part.min(0.5), part.max(0.5)) } else { (0.0, *part) };
                        p.round_rect(Rect::new(b.x + b.w * from, mid - 2.0, b.w * (to - from), 4.0), 2.0, with(t.cta, 1.0));
                        p.dot(b.x + b.w * part, mid + 1.0, 8.5, [0.0, 0.0, 0.0, 0.3]);
                        p.dot(b.x + b.w * part, mid, 8.0, with(WHITE, 1.0));
                        p.text(says, b.x, y + tall - 32.0, 13.0, true, ink);
                        if live(b) {
                            self.areas.push((b, Act::Slide(r.key)));
                        }
                    }
                    Control::None => {}
                }
                y += tall;
            }
            y += 24.0;
        }
        self.tall = y - top;
        if self.tall > h - 110.0 {
            let (room, part) = (h - 90.0, (h - 110.0) / self.tall);
            let far = self.scrolled / (self.tall - h + 110.0).max(1.0);
            p.round_rect(Rect::new(w - 9.0, 76.0 + (room - 12.0) * (1.0 - part) * far.clamp(0.0, 1.0), 4.0, (room - 12.0) * part), 2.0, with(t.ink, 0.25));
        }
        p.unclip();

        p.text(TABS[self.tab], left, 21.0, 24.0, true, ink);
        if self.scrolled > 1.0 {
            p.round_rect(Rect::new(SIDE, 69.0, w - SIDE, 1.0), 0.0, hair);
        }
        let close = Rect::new(w - 48.0, 22.0, 30.0, 30.0);
        p.round_rect(close, 15.0, with(t.ink, if over(close) { 0.2 } else { 0.08 }));
        icon::close(p, close, muted);
        self.areas.push((close, Act::Close));

        if let Some((b, key, names, now)) = list {
            let tall = names.len() as f32 * 32.0 + 8.0;
            let top = if b.y + 36.0 + tall > h - 10.0 { b.y - tall - 6.0 } else { b.y + 36.0 };
            let m = Rect::new(b.x, top, b.w, tall);
            for k in 1..5 {
                p.round_rect(m.grow(k as f32 * 2.0), 12.0 + k as f32 * 2.0, [0.0, 0.0, 0.0, 0.08]);
            }
            p.round_rect(m, 12.0, with(t.deep, 1.0));
            p.outline(m, 12.0, 1.0, with(t.ink, 0.2));
            self.areas.push((m, Act::Open(Key::Info2)));
            for (i, n) in names.iter().enumerate() {
                let r = Rect::new(m.x + 4.0, m.y + 4.0 + i as f32 * 32.0, m.w - 8.0, 32.0);
                if over(r) {
                    p.round_rect(r, 8.0, with(t.ink, 0.12));
                }
                p.text(n, r.x + 8.0, r.y + 7.5, 13.0, false, if i == now { ink } else { muted });
                if i == now {
                    let (cx, cy) = (r.x + r.w - 14.0, r.y + 16.0);
                    p.line(&[(cx - 4.0, cy), (cx - 1.0, cy + 3.0), (cx + 4.5, cy - 3.5)], 1.6, ink);
                }
                self.areas.push((r, Act::Choose(key, i)));
            }
        }
        p.outline(all, 16.0, 1.0, with(t.ink, 0.16));
        moving || self.held.is_some()
    }
}

fn tab_icon(p: &mut Painter, i: usize, x: f32, y: f32, c: [f32; 4]) {
    match i {
        0 => {
            for (dy, len) in [(-4.0, 12.0), (0.0, 7.0), (4.0, 9.0)] {
                p.line(&[(x - 6.0, y + dy), (x - 6.0 + len, y + dy)], 1.6, c);
            }
        }
        1 => {
            // A window with a line of text in it
            p.outline(Rect::new(x - 7.0, y - 6.5, 14.0, 13.0), 3.5, 1.5, c);
            p.line(&[(x - 3.5, y - 0.8), (x + 3.5, y - 0.8)], 1.5, c);
            p.line(&[(x - 3.5, y + 2.6), (x + 0.8, y + 2.6)], 1.5, c);
        }
        2 => {
            p.outline(Rect::new(x - 7.0, y - 6.5, 14.0, 13.0), 3.5, 1.5, c);
            p.line(&[(x - 6.0, y + 4.0), (x - 2.0, y - 0.5), (x + 1.0, y + 2.5), (x + 3.0, y + 0.8), (x + 6.0, y + 3.6)], 1.5, c);
            p.dot(x + 2.6, y - 2.8, 1.3, c);
        }
        3 => p.outline(Rect::new(x - 7.5, y - 4.0, 15.0, 8.0), 4.0, 1.6, c),
        4 => {
            p.outline(Rect::new(x - 7.0, y - 5.5, 14.0, 11.0), 2.5, 1.5, c);
            p.shape(&[(x - 1.6, y - 2.2), (x + 2.2, y), (x - 1.6, y + 2.2)], c);
        }
        _ => {
            for (dy, knob) in [(-3.5, 2.5), (3.5, -2.5)] {
                p.line(&[(x - 6.5, y + dy), (x + 6.5, y + dy)], 1.5, c);
                p.dot(x + knob, y + dy, 2.6, c);
            }
        }
    }
}
