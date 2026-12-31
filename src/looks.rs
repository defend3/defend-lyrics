//! The four looks: floating text, the glass bar, the lyrics panel and the island.
use crate::bloom::{self, follow, Row};
use crate::draw::{with, Laid, Light, Painter, Rect, WHITE};
use crate::kawarp::{self, Kawarp};
use crate::lyrics::sources::trim_feat;
use crate::lyrics::{at_alone, at_list, units, At, Join, Lyrics, Timing, Unit, EARLY};
use crate::lyrics::sources::main_artist;
use crate::theme::Theme;
use crate::settings::{Align, Fit, OpenFit, Words, Fill, Info, IslandLook, IslandStyle, Motion, OverlayLook, Previous, Shows};
use crate::motion::{Frame, SIDE};
use crate::player::{Art, Command, Now, ART};
use std::sync::Arc;

/// What there is to show right now.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub now: Option<&'a Now>,
    /// Seconds into the song.
    pub time: f64,
    pub lyrics: Option<&'a Lyrics>,
    /// Changes with the lyrics.
    pub lyrics_id: u64,
    pub searching: bool,
    /// No source could be reached.
    pub failed: bool,
    pub art: Option<&'a Arc<Art>>,
    /// The cover's picture right now, when it's one that moves.
    pub moving: Option<&'a Frame>,
    pub o: &'a OverlayLook,
    pub i: &'a IslandLook,
    /// Leave "(feat. …)" out of the title.
    pub trim: bool,
    /// Where the mouse is over the lyrics, when it can click them.
    pub mouse: Option<(f32, f32)>,
    /// Seconds since the last picture, and since the start.
    pub dt: f32,
    pub clock: f32,
}

impl Scene<'_> {
    fn title(&self, main: bool) -> (String, String) {
        let Some(n) = self.now else { return Default::default() };
        let artist = if main { main_artist(&n.song.artist) } else { &n.song.artist };
        (if self.trim { trim_feat(&n.song.title) } else { n.song.title.clone() }, artist.to_string())
    }
    fn synced(&self) -> Option<&Lyrics> {
        self.lyrics.filter(|l| l.timing != Timing::None)
    }
    fn playing(&self) -> bool {
        self.now.is_some_and(|n| n.playing)
    }
}

/// The moving background, shared by everything that has one.
#[derive(Default)]
pub struct Backdrop {
    /// Only moves on, without making the picture.
    pub dry: bool,
    kawarp: Kawarp,
    pixels: Vec<u8>,
    version: u64,
    since: f32,
    art: String,
    /// How bright it is now, 0 to 1.
    light: f32,
    readable: bool,
    theme: Theme,
    /// The cover itself, blurred this much, and how bright it is.
    wall: Vec<u8>,
    blur: f32,
    wall_light: f32,
    walls: u64,
}

const WALL: usize = 128;

impl Backdrop {
    pub fn advance(&mut self, s: &Scene, m: &Motion) {
        if let Some(a) = s.art.filter(|a| a.key != self.art) {
            self.art = a.key.clone();
            self.kawarp.set_cover(&a.rgb(), ART);
            self.theme = Theme::of(&a.rgb());
            self.blur = -1.0;
            self.since = 1.0;
        }
        self.kawarp.advance(s.dt, s.playing(), m.speed);
        self.readable = m.readable;
        if let (true, Some(a)) = (s.o.fill == Fill::Cover || s.i.fill == Fill::Cover, s.art) {
            if self.blur != s.o.blur {
                self.blur = s.o.blur;
                self.hang(&a.rgb());
            }
        }
        self.since += s.dt;
        // Slow shapes: thirty pictures a second look as smooth as sixty
        let step = if s.playing() || self.kawarp.moving() { 0.03 } else { 0.12 };
        if self.since >= step || self.pixels.is_empty() {
            self.since = 0.0;
            if !self.dry {
                self.light = self.kawarp.draw(&mut self.pixels, m.saturation, m.brightness);
            }
            self.version += 1;
        }
    }

    /// Makes the cover art background: shrunk, blurred, and with the filter defend gives it.
    fn hang(&mut self, rgb: &[u8]) {
        let step = ART / WALL;
        let mut px: Vec<[f32; 3]> = (0..WALL * WALL)
            .map(|i| {
                let (x, y) = (i % WALL * step, i / WALL * step);
                let mut sum = [0f32; 3];
                for k in 0..step * step {
                    let at = ((y + k / step) * ART + x + k % step) * 3;
                    (0..3).for_each(|c| sum[c] += rgb[at + c] as f32);
                }
                sum.map(|v| v / (step * step) as f32)
            })
            .collect();
        let r = (self.blur.clamp(0.0, 1.0) * 14.0).round() as isize;
        for pass in 0..if r > 0 { 6 } else { 0 } {
            // Along rows, then along columns
            let at = |a: usize, b: usize| if pass % 2 == 0 { a * WALL + b } else { b * WALL + a };
            let from = px.clone();
            for a in 0..WALL {
                for b in 0..WALL {
                    let mut sum = [0f32; 3];
                    for d in -r..=r {
                        let v = from[at(a, (b as isize + d).clamp(0, WALL as isize - 1) as usize)];
                        (0..3).for_each(|c| sum[c] += v[c]);
                    }
                    px[at(a, b)] = sum.map(|v| v / (2 * r + 1) as f32);
                }
            }
        }
        let mut light = 0.0;
        self.wall = px
            .iter()
            .flat_map(|c| {
                let c = c.map(|v| ((v / 255.0 * 0.55 - 0.5) * 1.05 + 0.5).clamp(0.0, 1.0));
                let gray = 0.213 * c[0] + 0.715 * c[1] + 0.072 * c[2];
                let c = c.map(|v| ((gray + (v - gray) * 1.7).clamp(0.0, 1.0) * 255.0) as u8);
                light += gray;
                [c[2], c[1], c[0], 255]
            })
            .collect();
        self.wall_light = light / (WALL * WALL) as f32;
        self.walls += 1;
    }

    pub fn fill(&self, p: &mut Painter, r: Rect, radius: f32, opacity: f32) {
        if !self.pixels.is_empty() {
            // A long thin shape shows a band of it, so the shapes in it aren't squashed flat
            let band = (r.h / r.w * 2.5).clamp(0.3, 1.0);
            p.picture("backdrop", self.version, &self.pixels, (kawarp::W, kawarp::H), Rect::new(0.0, (1.0 - band) / 2.0, 1.0, band), r, radius, opacity);
        }
    }

    /// Everything behind the words.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, p: &mut Painter, r: Rect, radius: f32, fill: Fill, darkness: f32, opacity: f32) {
        // Pale covers are darkened until white reads on them
        let auto = if self.readable { ((self.light - 0.2) * 1.7).clamp(0.0, 0.6) } else { 0.0 };
        let shade = |p: &mut Painter, a: f32| {
            if a > 0.005 {
                p.round_rect(r, radius, [0.0, 0.0, 0.0, a]);
            }
        };
        match fill {
            Fill::Clear => {}
            Fill::Black => shade(p, opacity),
            Fill::Glow => {
                shade(p, opacity);
                self.fill(p, r, radius, 0.5 * (1.0 - darkness) * (1.0 - auto * 0.6) * opacity);
            }
            Fill::Cover => {
                shade(p, opacity);
                if !self.wall.is_empty() {
                    // Cropped to the shape, never stretched
                    let (tall, wide) = ((r.h / r.w).min(1.0), (r.w / r.h).min(1.0));
                    let part = Rect::new((1.0 - wide) / 2.0, (1.0 - tall) / 2.0, wide, tall);
                    p.picture("wall", self.walls, &self.wall, (WALL, WALL), part, r, radius, opacity);
                }
                let auto = if self.readable { ((self.wall_light - 0.2) * 1.7).clamp(0.0, 0.6) } else { 0.0 };
                shade(p, (1.0 - (1.0 - darkness) * (1.0 - auto)) * opacity);
            }
            Fill::Palette => {
                // The brighter tone washes down from the top
                p.round_rect(r, radius, with(self.theme.deep, opacity));
                p.wash(r, radius, with(self.theme.field.map(|v| (v * 1.35).min(1.0)), opacity));
                shade(p, darkness * opacity);
            }
            Fill::Colors => {
                self.fill(p, r, radius, opacity);
                shade(p, (1.0 - (1.0 - darkness) * (1.0 - auto)) * opacity);
            }
        }
    }
}

/// White that isn't the main thing to read.
const SOFT: f32 = 0.66;

/// How a list of lines is laid out.
pub struct Style<'a> {
    pub look: &'a OverlayLook,
    pub area: Rect,
    pub size: f32,
    /// 0 left, 0.5 middle, 1 right.
    pub align: f32,
    /// Where the line being sung starts, from the top of the area.
    pub anchor: f32,
    /// How many lines to come are shown.
    pub ahead: usize,
    pub gap: f32,
    pub shadow: bool,
    /// Nothing to dissolve into at the edges.
    pub open: bool,
    /// Lines never wrap; one that's too long slides along as it's sung.
    pub single: bool,
}

struct ListRow {
    row: Row,
    show: f32,
    whole: f32,
    /// How lit up by the mouse it is.
    hot: f32,
    units: Vec<Unit>,
    laid: Option<Laid>,
}

/// Lines that follow the song. A line that's been sung lifts away and fades.
#[derive(Default)]
pub struct List {
    id: u64,
    shape: (u32, u32, u32),
    rows: Vec<ListRow>,
    dots: f32,
    /// Where each line was last drawn, and the one under the mouse.
    pub areas: Vec<(Rect, usize)>,
    hover: Option<usize>,
    /// How far it's been scrolled by hand, how far it has got, and for how long it's been left alone.
    scroll: f32,
    scrolled: f32,
    /// How far earlier lines push it down at the end of a song.
    shift: f32,
    idle: f32,
}

/// The second voice of a duet goes on the other side.
fn side_of(st: &Style, opposite: bool) -> f32 {
    if opposite && st.look.duet { 1.0 - st.align } else { st.align }
}

impl List {
    pub fn wheel(&mut self, steps: f32) {
        self.scroll += steps * 80.0;
        self.idle = 0.0;
    }

    /// The start of the line under the mouse.
    pub fn pick(&mut self, l: &Lyrics) -> Option<f64> {
        let start = l.lines.get(self.hover?)?.start;
        self.scroll = 0.0;
        (l.timing != Timing::None).then_some(start)
    }

    pub fn over_line(&self) -> bool {
        self.hover.is_some()
    }

    pub fn draw(&mut self, p: &mut Painter, st: &Style, s: &Scene) -> bool {
        let Some(l) = s.lyrics else {
            self.rows.clear();
            self.id = 0;
            return false;
        };
        let look = st.look;
        let join = Join { merge: look.merge, pace: look.pace, romanize: look.romanize };
        let ways = look.merge as u32 * 64 + (look.align as u32) * 8 + u32::from(look.pace) + 2 * u32::from(look.romanize) + 4 * u32::from(look.duet) + 1024 * u32::from(look.duet_padding) + 2048 * p.case as u32;
        let shape = ((st.size * 10.0) as u32, if st.single { 0 } else { st.area.w as u32 }, ways);
        let fresh = self.id != s.lyrics_id || self.rows.len() != l.lines.len();
        if self.shape != shape {
            // Resized: the lines break differently, and stay as lit as they were
            self.shape = shape;
            self.rows.iter_mut().zip(&l.lines).for_each(|(r, line)| (r.laid, r.units) = (None, units(line, join)));
        }
        if fresh {
            self.id = s.lyrics_id;
            (self.scroll, self.scrolled) = (0.0, 0.0);
            self.rows = l.lines.iter().map(|line| ListRow { row: Row::default(), show: 0.0, whole: 0.0, hot: 0.0, units: units(line, join), laid: None }).collect();
        }
        let (words, plain) = (l.timing == Timing::Word, l.timing == Timing::None);
        let place = if plain {
            let length = s.now.map_or(0.0, |n| n.song.duration).max(1.0);
            At::Line(if look.auto_scroll { (s.time / length * l.lines.len() as f64) as usize } else { 0 })
        } else {
            if st.single { at_alone(&l.lines, s.time) } else { at_list(&l.lines, s.time, look.lead as f64) }
        };
        let last = self.rows.len().saturating_sub(1);
        let (active, on, pause) = match place {
            At::Line(i) => (i.min(last), true, None),
            At::After(i) => (i, l.lines[i].start <= s.time && (i < last || s.time < l.lines[i].end + 2.0), None),
            At::Break { next, start, end } => (next, false, Some((start, end))),
            At::Nothing => return false,
        };
        let waiting = place == At::After(active) && l.lines[active].start > s.time;
        let mut moving = false;

        // Dots count an instrumental break down, and are gone when the next line comes in
        moving |= follow(&mut self.dots, if pause.is_some() { 1.0 } else { 0.0 }, 14.0, s.dt);
        if let Some((start, end)) = pause {
            moving |= s.playing();
            let early = if st.single { EARLY } else { look.lead as f64 };
            let (each, grown) = bloom::dots((s.time - start) as f32, (end - early - start) as f32);
            let r = st.size * if st.single { 0.2 } else { 0.17 };
            // Far enough in for the first one to stay in place while they grow
            let x = st.area.x + r * 1.2 + (st.area.w - r * 9.6) * st.align + r * 3.6;
            let y = st.area.y + st.anchor + self.shift + st.size * 0.62;
            for (k, lit) in each.into_iter().enumerate() {
                let (x, a) = (x + (k as f32 - 1.0) * r * 3.6 * grown, lit * self.dots);
                if st.shadow {
                    p.dot(x, y + 1.0, r * grown + 1.6, [0.0, 0.0, 0.0, a * 0.35]);
                }
                p.dot(x, y, r * grown, with(WHITE, a));
            }
        }

        // Only the lines around the active one matter; the rest wait where they'd come from
        self.hover = s.mouse.filter(|_| !plain).and_then(|(x, y)| self.areas.iter().find(|(r, _)| r.has(x, y)).map(|a| a.1));
        self.areas.clear();
        self.idle += s.dt;
        if self.idle > if s.mouse.is_some() { 5.0 } else { 1.5 } {
            self.scroll = 0.0;
        }
        let keep = look.previous == Previous::Show && !st.single;
        // Once what's left is short enough, earlier lines may fill the space
        let fills = look.previous != Previous::Hide && !st.single && !plain && st.ahead > 2;
        // Scrolled by hand, every line can come up
        let browsing = self.scroll != 0.0 || self.scrolled.abs() > 2.0;
        let (from, to) = if browsing { (0, last) } else { (active.saturating_sub(if keep || fills { 14 } else { 4 }), (active + st.ahead + 3).min(last)) };
        // Each singer's lines keep to their own side
        let pad = if look.duet_padding && !st.single && l.lines.iter().any(|l| l.opposite) { st.area.w * 0.14 } else { 0.0 };
        let wrap = if st.single { 1e6 } else { st.area.w - pad };
        for i in from..=to {
            if self.rows[i].laid.is_none() {
                let align = if st.single { 0.0 } else { side_of(st, l.lines[i].opposite) };
                self.rows[i].laid = Some(p.lay(&self.rows[i].units, st.size, wrap, align));
            }
        }
        let height = |r: &ListRow| r.laid.as_ref().map_or(0.0, Laid::height) + st.gap;
        let dots_room = if pause.is_some() { st.size * 1.25 + st.gap } else { 0.0 };
        let above = self.rows[from..active].iter().map(height).sum::<f32>();
        let left = self.rows[active..=to].iter().map(height).sum::<f32>() + dots_room;
        let room = st.area.h - st.anchor;
        let shift = if (fills || browsing) && to == last { (room - left).clamp(0.0, above) } else { 0.0 };
        self.shift = shift;
        if browsing {
            // As far as the first line at its usual place, or the last one at the bottom
            self.scroll = self.scroll.clamp(-(left - room).max(0.0), (above - shift).max(0.0));
        }
        moving |= follow(&mut self.scrolled, self.scroll, 14.0, s.dt) || self.scroll != 0.0;
        let (scrolled, hover) = (self.scrolled, self.hover);
        let (keep, over) = (keep || shift > 1.0, fills || keep);
        for i in from..=to {
            let mut y = st.anchor + shift;
            if i < active {
                y -= self.rows[i..active].iter().map(height).sum::<f32>();
            } else {
                y += self.rows[active..i].iter().map(height).sum::<f32>() + dots_room;
            }
            // The other voice of a duet may still be singing
            let sung = i < active && look.overlap && !st.single && st.ahead > 0 && !plain && s.time < l.lines[i].end;
            // The next line can begin before this one is done
            let sung = sung || i > active && !st.single && !plain && l.lines[i].start <= s.time && s.time < l.lines[i].end;
            let ahead = i.saturating_sub(active) + usize::from(pause.is_some());
            let goal = if plain {
                if i >= from { 0.92 } else { 0.0 }
            } else if i < active {
                if sung { 1.0 } else if browsing || keep { 0.45 } else { 0.0 }
            } else if sung {
                1.0
            } else if ahead == 0 {
                if on || waiting || browsing { 1.0 } else if over { 0.45 } else { 0.0 }
            } else if ahead <= st.ahead {
                st.look.coming * (1.0 - 0.75 * (ahead - 1) as f32 / st.ahead as f32)
            } else if browsing {
                st.look.coming * 0.8
            } else {
                0.0
            };
            let e = &mut self.rows[i];
            if fresh || (e.show == 0.0 && e.row.y == 0.0) {
                e.row = Row::at(y + if fresh { 0.0 } else { st.gap });
            }
            e.row.send(y, i.saturating_sub(active));
            moving |= e.row.step(s.dt);
            let rate = if goal > e.show { 9.0 } else { 7.0 };
            moving |= follow(&mut e.show, goal, rate, s.dt);
            moving |= follow(&mut e.whole, if plain || (ahead == 0 && on && i >= active && l.lines[i].start <= s.time) || sung { 1.0 } else { 0.0 }, 10.0, s.dt);
            moving |= follow(&mut e.hot, if hover == Some(i) { 1.0 } else { 0.0 }, 18.0, s.dt);
            let Some(laid) = &e.laid else { continue };
            let (h, y) = (laid.height(), e.row.y + scrolled);
            if y > st.area.h || y + h < 0.0 {
                continue;
            }
            // Lines dissolve toward the edges of the area
            let soft = st.size * 0.9;
            let near = if st.single || st.open { 1.0 } else { ((st.area.h - y - h * 0.5) / soft).min((y + h * 0.7) / soft).clamp(0.0, 1.0) };
            let mut x = st.area.x + pad * side_of(st, l.lines[i].opposite);
            if st.single {
                x += if laid.width <= st.area.w {
                    (st.area.w - laid.width) * st.align
                } else {
                    let lit = if words { laid.lit(&e.units, 0, s.time) } else { laid.width * ((s.time - l.lines[i].start) / (l.lines[i].end - l.lines[i].start).max(0.5)).clamp(0.0, 1.0) as f32 };
                    -(lit - st.area.w * 0.55).clamp(0.0, laid.width - st.area.w)
                };
            }
            let side = if st.single { 0.0 } else { (wrap - laid.width) * side_of(st, l.lines[i].opposite) };
            let bounds = Rect::new(x + side, st.area.y + y, laid.width.min(st.area.w), h).grow(6.0);
            if e.show * near > 0.25 {
                self.areas.push((bounds, i));
            }
            if e.hot > 0.01 && look.hover {
                p.round_rect(bounds, 10.0, with(WHITE, 0.13 * e.hot));
            }
            let simple = look.words == Words::Simple;
            let dim = if st.shadow { st.look.unsung.max(0.6) } else { st.look.unsung };
            let light = Light {
                time: s.time,
                words,
                whole: e.whole,
                opacity: (e.show + (1.0 - e.show) * 0.6 * e.hot) * near,
                dim: dim + (0.9f32.max(dim) - dim) * e.hot,
                shadow: st.shadow,
                lift: if simple { 0.0 } else { look.lift },
                to_go: e.row.to_go(),
                glow: if simple { 0.0 } else { look.glow },
                swell: look.swell && !simple,
                window: (st.single && laid.width > st.area.w).then_some((st.area.x, st.area.w)),
            };
            p.lyric(laid, &e.units, x, st.area.y + y, &light);
        }
        for (i, e) in self.rows.iter_mut().enumerate() {
            if i < from || i > to {
                (e.show, e.whole, e.hot, e.row) = (0.0, 0.0, 0.0, Row::default());
            }
        }
        moving
    }
}

// ─── Floating text ───────────────────────────────────────────────────────────

fn aligned(o: &OverlayLook, usual: f32) -> f32 {
    match o.align {
        Align::Auto => usual,
        Align::Left => 0.0,
        Align::Middle => 0.5,
        Align::Right => 1.0,
    }
}

pub fn floating(p: &mut Painter, list: &mut List, back: &Backdrop, s: &Scene, w: f32, h: f32) -> bool {
    if s.synced().is_none() {
        return false;
    }
    let o = s.o;
    let room = if o.ahead > 0.0 { o.ahead as usize } else { ((h - 110.0) / 60.0).max(1.0) as usize };
    // Floating text has nothing behind it unless that's asked for
    let backed = matches!(o.fill, Fill::Black | Fill::Glow);
    if backed {
        back.paint(p, Rect::new(2.0, 2.0, w - 4.0, h - 4.0), o.corners, o.fill, o.darkness, o.opacity * 0.8);
    }
    let anchor = if o.previous == Previous::Show { h * 0.45 } else { 58.0f32.min(h * 0.3) };
    let st = Style { look: o, area: Rect::new(20.0, 0.0, w - 40.0, h), size: 40.0, align: aligned(o, 0.5), anchor, ahead: room, gap: 12.0 * o.spacing, shadow: true, open: true, single: false };
    list.draw(p, &st, s)
}

// ─── Glass bar ───────────────────────────────────────────────────────────────

pub fn glass(p: &mut Painter, list: &mut List, back: &Backdrop, s: &Scene, w: f32) -> bool {
    let (o, r) = (s.o, Rect::new(2.0, 2.0, w - 4.0, 80.0));
    back.paint(p, r, o.corners, o.fill, o.darkness, o.opacity);
    if o.border {
        p.outline(r, o.corners.min(40.0), 1.0, with(WHITE, 0.2));
    }
    let left = if o.cover { 88.0 } else { 28.0 };
    if o.cover {
        cover(p, s, Rect::new(14.0, 14.0, 56.0, 56.0), (o.corners * 0.6).min(28.0));
    }
    let area = Rect::new(left, 2.0, w - left - 28.0, 80.0);
    p.clip(area.grow(6.0));
    let moving = if s.synced().is_some() {
        let st = Style { look: o, area, size: 30.0, align: aligned(o, 0.5), anchor: 21.0, ahead: 0, gap: 34.0, shadow: o.shadow, open: true, single: true };
        list.draw(p, &st, s)
    } else {
        let (title, artist) = s.title(o.main_artist);
        let (title, artist) = (p.fit(&title, 22.0, true, area.w), p.fit(&artist, 15.0, false, area.w));
        p.text(&title, area.x, 14.0, 22.0, true, with(WHITE, 1.0));
        p.text(&artist, area.x, 45.0, 15.0, false, with(WHITE, SOFT));
        false
    };
    p.unclip();
    if o.progress {
        progress(p, s, 30.0, 76.0, w - 60.0);
    }
    moving
}

fn progress(p: &mut Painter, s: &Scene, x: f32, y: f32, w: f32) {
    let Some(n) = s.now.filter(|n| n.song.duration > 0.0) else { return };
    let part = (s.time / n.song.duration).clamp(0.0, 1.0) as f32;
    p.round_rect(Rect::new(x, y, w, 3.0), 1.5, with(WHITE, 0.18));
    p.round_rect(Rect::new(x, y, (w * part).max(3.0), 3.0), 1.5, with(WHITE, 0.9));
}

fn cover(p: &mut Painter, s: &Scene, r: Rect, radius: f32) {
    p.round_rect(r, radius, with(WHITE, 0.1));
    if let Some(a) = s.art {
        p.picture("cover", Arc::as_ptr(a) as u64, &a.bgra, (ART, ART), Rect::ALL, r, radius, 1.0);
    }
    if let Some(f) = s.moving {
        p.picture("moving", f.n, &f.bgra, (SIDE, SIDE), Rect::ALL, r, radius, f.shown);
    }
}

// ─── Lyrics panel ────────────────────────────────────────────────────────────

/// The panel's settings and close buttons, which show while the mouse is over it.
/// Its pin, settings and close buttons.
pub fn panel_buttons(w: f32) -> [Rect; 3] {
    [Rect::new(w - 118.0, 14.0, 34.0, 34.0), Rect::new(w - 82.0, 14.0, 34.0, 34.0), Rect::new(w - 46.0, 14.0, 34.0, 34.0)]
}

pub fn panel(p: &mut Painter, list: &mut List, back: &Backdrop, s: &Scene, w: f32, h: f32) -> bool {
    let (o, r) = (s.o, Rect::new(2.0, 2.0, w - 4.0, h - 4.0));
    back.paint(p, r, o.corners, o.fill, o.darkness, o.opacity);
    if o.border {
        p.outline(r, o.corners, 1.0, with(WHITE, 0.2));
    }
    let bar = if o.progress { 18.0 } else { 0.0 };
    let (above, below) = match o.info {
        Info::Hidden => (0.0, bar),
        Info::Above => (74.0, bar),
        Info::Below => (0.0, 78.0 + bar),
    };
    if o.info != Info::Hidden {
        let y = if o.info == Info::Above { 20.0 } else { h - 70.0 - bar };
        let x = if o.cover { 86.0 } else { 24.0 };
        if o.cover {
            cover(p, s, Rect::new(22.0, y, 50.0, 50.0), 9.0);
        }
        let (title, artist) = s.title(o.main_artist);
        let room = w - x - if o.info == Info::Above && s.mouse.is_some() { 132.0 } else { 24.0 };
        let (title, artist) = (p.fit(&title, 17.0, true, room), p.fit(&artist, 14.0, false, room));
        p.text(&title, x, y + 4.0, 17.0, true, with(WHITE, 1.0));
        p.text(&artist, x, y + 27.0, 14.0, false, with(WHITE, SOFT));
    }
    if o.progress {
        progress(p, s, 24.0, h - 20.0, w - 48.0);
    }

    let below = if let Some(l) = s.lyrics.filter(|_| o.credits) {
        let text = p.fit(&format!("Lyrics from {}", l.credit), 12.5, false, w - 48.0);
        p.text(&text, 24.0, h - below - 32.0, 12.5, false, with(WHITE, 0.55));
        below + 26.0
    } else {
        below
    };
    let area = Rect::new(24.0, 14.0 + above, w - 48.0, h - 26.0 - above - below);
    p.clip(Rect::new(2.0, 4.0 + above, w - 4.0, area.h + 16.0));
    let top = area.y + 50.0;
    let moving = if s.lyrics.is_some() {
        let plain = s.synced().is_none();
        let ahead = if o.ahead > 0.0 { o.ahead as usize } else { (area.h / 50.0).clamp(3.0, 16.0) as usize };
        let anchor = if plain || o.previous == Previous::Show { area.h * 0.36 } else { 44.0 };
        let gap = if plain { 8.0 } else { 20.0 } * o.spacing;
        let st = Style { look: o, area, size: if plain { 21.0 } else { 27.0 }, align: aligned(o, 0.0), anchor, ahead, gap, shadow: o.shadow || o.fill == Fill::Clear, open: o.fill == Fill::Clear, single: false };
        list.draw(p, &st, s)
    } else if s.failed {
        p.text("Can't reach the lyrics sources", 24.0, top, 19.0, true, with(WHITE, 0.9));
        p.text("Trying again soon", 24.0, top + 28.0, 15.0, false, with(WHITE, SOFT));
        false
    } else if s.searching && !o.skeleton {
        false
    } else if s.searching {
        // As many as there's room for, spread so the last one ends as far from the edge as the first starts
        let (first, tall) = (area.y + 24.0, 26.0);
        let room = (area.h - 48.0 - tall).max(0.0);
        let gaps = (room / 52.0).round().max(1.0);
        for i in 0..=gaps as usize {
            let part = [0.85, 0.65, 0.9, 0.5, 0.76, 0.6, 0.82, 0.55][i % 8];
            let a = 0.12 + 0.05 * (s.clock * 3.0 - i as f32 * 0.6).sin();
            let wide = (w - 48.0) * part;
            p.round_rect(Rect::new(24.0 + (w - 48.0 - wide) * aligned(o, 0.0), first + i as f32 * room / gaps, wide, tall), 8.0, with(WHITE, a));
        }
        true
    } else if !o.notice {
        false
    } else {
        p.text("No lyrics found", 24.0, top, 22.0, true, with(WHITE, 0.7));
        false
    };
    p.unclip();
    if let Some((x, y)) = s.mouse {
        let all = panel_buttons(w);
        pill(p, &all, (x, y));
        let [pin, gear, close] = all;
        icon::pin(p, pin, false, with(WHITE, 0.95));
        icon::gear(p, gear, with(WHITE, 0.95));
        icon::close(p, close, with(WHITE, 0.95));
    }
    moving
}

/// One pill behind buttons next to each other, like on defend's lyrics page.
fn pill(p: &mut Painter, buttons: &[Rect], (x, y): (f32, f32)) {
    let (Some(first), Some(last)) = (buttons.first(), buttons.last()) else { return };
    let pill = Rect::new(first.x - 2.0, first.y - 2.0, last.x + last.w - first.x + 4.0, first.h + 4.0);
    p.round_rect(pill, 19.0, [0.0, 0.0, 0.0, 0.45]);
    p.round_rect(pill, 19.0, with(WHITE, 0.1));
    for b in buttons.iter().filter(|b| b.has(x, y)) {
        p.round_rect(*b, 17.0, with(WHITE, 0.18));
    }
}

/// Once the panel is pinned, the pin is the only button left on it.
pub fn pinned(p: &mut Painter, w: f32, mouse: (f32, f32)) {
    let pin = panel_buttons(w)[0];
    pill(p, &[pin], mouse);
    icon::pin(p, pin, true, with(WHITE, 0.95));
}

/// Line icons in the style of defend's.
pub mod icon {
    use super::*;
    use crate::draw::Color;

    fn mid(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    pub fn close(p: &mut Painter, r: Rect, c: Color) {
        let (x, y) = mid(r);
        p.line(&[(x - 4.8, y - 4.8), (x + 4.8, y + 4.8)], 1.7, c);
        p.line(&[(x + 4.8, y - 4.8), (x - 4.8, y + 4.8)], 1.7, c);
    }

    /// A pushpin: tilted, or straight and filled once it's in.
    pub fn pin(p: &mut Painter, r: Rect, set: bool, c: Color) {
        let (x, y) = mid(r);
        let k = if set { 0.0 } else { std::f32::consts::FRAC_1_SQRT_2 };
        let at = |(px, py): (f32, f32)| if set { (x + px, y + py) } else { (x + (px - py) * k, y + (px + py) * k) };
        let body = [(-3.6, -7.6), (3.6, -7.6), (2.6, -6.2), (2.6, -2.0), (5.2, 1.4), (-5.2, 1.4), (-2.6, -2.0), (-2.6, -6.2), (-3.6, -7.6)].map(at);
        if set {
            p.shape(&body, c);
        }
        p.line(&body, 1.5, c);
        p.line(&[at((0.0, 1.4)), at((0.0, 7.8))], 1.6, c);
    }

    pub fn gear(p: &mut Painter, r: Rect, c: Color) {
        let (x, y) = mid(r);
        let around = |radius: f32, turn: f32| {
            let (s, o) = (turn * std::f32::consts::TAU).sin_cos();
            (x + o * radius, y + s * radius)
        };
        // Eight teeth in one outline
        let mut points = Vec::new();
        for k in 0..8 {
            for (radius, off) in [(6.2, -0.041), (8.2, -0.026), (8.2, 0.026), (6.2, 0.041)] {
                points.push(around(radius, k as f32 / 8.0 + off));
            }
        }
        points.push(points[0]);
        p.line(&points, 1.5, c);
        p.outline(Rect::new(x - 3.4, y - 3.4, 6.8, 6.8), 3.4, 1.5, c);
    }

    /// A tilted microphone, for lyrics.
    pub fn microphone(p: &mut Painter, r: Rect, c: Color) {
        let (x, y) = mid(r);
        p.outline(Rect::new(x - 1.6, y - 8.6, 10.2, 10.2), 5.1, 1.6, c);
        p.line(&[(x - 1.2, y - 2.6), (x - 8.2, y + 6.4), (x - 6.2, y + 8.4), (x + 2.8, y + 1.4)], 1.6, c);
    }

    /// The app's own mark, `size` across: the microphone of its icon, as one line.
    pub fn mark(p: &mut Painter, x: f32, y: f32, size: f32, c: Color) {
        let mut points = vec![(3.2, -2.0), (1.7, 8.0), (-1.7, 8.0), (-3.2, -2.0)];
        // Around the head from where the handle meets it, and back
        let from = 2.4f32.atan2(-3.2);
        points.extend((0..=40).map(|k| (from + k as f32 / 40.0 * std::f32::consts::TAU).sin_cos()).map(|(sn, cs)| (cs * 4.0, -4.4 + sn * 4.0)));
        let k = std::f32::consts::FRAC_1_SQRT_2;
        let points: Vec<_> = points.iter().map(|(px, py)| (x + size * (0.5 + (px - py) * k / 24.0), y + size * (0.5 + (px + py) * k / 24.0))).collect();
        p.path(&points, size * 1.75 / 24.0, c);
    }
}

// ─── Island ──────────────────────────────────────────────────────────────────

pub const ISLAND: (f32, f32) = (520.0, 290.0);
/// The most it grows to for a long name. Past that the words get smaller, down to a size that's still
/// readable, and then the title goes above the artist.
const MOST: f32 = 300.0;
const READABLE: f32 = 11.0;
/// Its height when open, the least width its buttons need, and its width when set to be wider.
const OPEN: f32 = 200.0;
const LEAST: f32 = 264.0;
const WIDER: f32 = 392.0;
/// How tall Live Activity is.
const LIVE: f32 = 110.0;
/// Attached to Hindsight's island, it only has what that one lacks.
const DOCKED: f32 = 92.0;
const DOCKED_LEAST: f32 = 330.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Shuffle,
    Previous,
    Toggle,
    Next,
    Repeat,
    Seek,
    Mute,
    Volume,
    Lyrics,
    Settings,
}

const CONTROLS: [Hit; 10] = [Hit::Shuffle, Hit::Previous, Hit::Toggle, Hit::Next, Hit::Repeat, Hit::Seek, Hit::Mute, Hit::Volume, Hit::Lyrics, Hit::Settings];

#[derive(Default)]
pub struct Island {
    w: Spring,
    h: Spring,
    open: f32,
    lyric: f32,
    top: f32,
    /// How wide it is once it's open.
    full: f32,
    pub hovered: bool,
    /// Where the mouse is, and what it's holding.
    pub mouse: Option<(f32, f32)>,
    pub held: Option<Hit>,
    seeking: Option<f64>,
    /// The volume before muting.
    loud: f32,
    glow: [f32; 10],
    /// Whether the lyrics overlay is open, and the button just pressed that's for the app itself.
    pub lyrics_open: bool,
    /// Said instead of the song's name for a while.
    pub notice: Option<String>,
    pub pressed: Option<Hit>,
    volume: f32,
    list: List,
    /// Attached to Hindsight's island, which already has the cover, the name, the seek bar and the
    /// play buttons.
    pub docked: bool,
    /// Opens upward, at the bottom of the screen.
    pub up: bool,
}

/// Grows with a little overshoot and settles, like something soft.
#[derive(Default, Clone, Copy)]
struct Spring {
    v: f32,
    speed: f32,
}

impl Spring {
    fn step(&mut self, to: f32, bounce: f32, growing: bool, dt: f32) -> bool {
        let (rate, damping) = if growing { (19.0, 1.0 - 0.3 * bounce) } else { (15.5, 1.0 - 0.24 * bounce) };
        let steps = (dt / 0.004).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as usize {
            self.speed += (rate * rate * (to - self.v) - 2.0 * damping * rate * self.speed) * h;
            self.v += self.speed * h;
        }
        if (self.v - to).abs() < 0.15 && self.speed.abs() < 4.0 {
            (self.v, self.speed) = (to, 0.0);
        }
        self.v != to
    }
}

impl Island {
    /// The shape as it is now.
    pub fn shape(&self) -> Rect {
        let (w, h) = (self.w.v, self.h.v);
        Rect::new((ISLAND.0 - w) / 2.0, if self.up { ISLAND.1 - self.top - h } else { self.top }, w, h)
    }

    fn at(&self, hit: Hit) -> Rect {
        let w = self.full;
        let (mid, x0) = (ISLAND.0 / 2.0, (ISLAND.0 - w) / 2.0);
        if self.docked {
            let y = if self.up { ISLAND.1 - self.top - DOCKED } else { self.top } + 64.0;
            return match hit {
                Hit::Shuffle => Rect::new(x0 + 10.0, y - 18.0, 36.0, 36.0),
                Hit::Mute => Rect::new(x0 + 48.0, y - 16.0, 32.0, 32.0),
                Hit::Volume => Rect::new(x0 + 84.0, y - 10.0, w - 216.0, 20.0),
                Hit::Repeat => Rect::new(x0 + w - 122.0, y - 18.0, 36.0, 36.0),
                Hit::Lyrics => Rect::new(x0 + w - 84.0, y - 18.0, 36.0, 36.0),
                Hit::Settings => Rect::new(x0 + w - 46.0, y - 18.0, 36.0, 36.0),
                _ => Rect::default(),
            };
        }
        // The buttons spread out with the width, up to a point
        let spread = (w - 60.0).min(332.0) / 2.0;
        let button = |part: f32, size: f32| Rect::new(mid + part * spread - size / 2.0, self.top + 132.0 - size / 2.0, size, size);
        let row = self.top + 173.0;
        match hit {
            Hit::Shuffle => button(-0.9, 36.0),
            Hit::Previous => button(-0.46, 42.0),
            Hit::Toggle => button(0.0, 46.0),
            Hit::Next => button(0.46, 42.0),
            Hit::Repeat => button(0.9, 36.0),
            Hit::Seek => Rect::new(x0 + 56.0, self.top + 86.0, w - 112.0, 20.0),
            Hit::Lyrics => Rect::new(x0 + 12.0, row - 17.0, 34.0, 34.0),
            Hit::Mute => Rect::new(x0 + 48.0, row - 15.0, 30.0, 30.0),
            Hit::Volume => Rect::new(x0 + 82.0, row - 10.0, w - 164.0, 20.0),
            Hit::Settings => Rect::new(x0 + w - 46.0, row - 17.0, 34.0, 34.0),
        }
    }

    fn hit(&self) -> Option<Hit> {
        let (x, y) = self.mouse?;
        (self.open > 0.6).then(|| CONTROLS.into_iter().find(|h| self.at(*h).has(x, y)))?
    }

    fn along(&self, hit: Hit, x: f32) -> f32 {
        let r = self.at(hit);
        ((x - r.x) / r.w).clamp(0.0, 1.0)
    }

    pub fn press(&mut self, s: &Scene) -> Option<Command> {
        self.held = self.hit();
        self.pressed = self.held.filter(|h| matches!(h, Hit::Lyrics | Hit::Settings));
        let now = s.now?;
        match self.held? {
            Hit::Shuffle => now.shuffle.map(|on| Command::Shuffle(!on)),
            Hit::Repeat => now.repeat.map(|r| Command::Repeat((r + 1) % 3)),
            Hit::Previous => Some(Command::Previous),
            Hit::Toggle => Some(Command::Toggle),
            Hit::Next => Some(Command::Next),
            Hit::Mute => now.volume.map(|v| {
                if v > 0.0 {
                    self.loud = v;
                }
                Command::Volume(if v > 0.0 { 0.0 } else if self.loud > 0.0 { self.loud } else { 0.5 })
            }),
            Hit::Seek | Hit::Volume => self.drag(s),
            Hit::Lyrics | Hit::Settings => None,
        }
    }

    /// The mouse moved while holding a slider. The song only jumps once it's let go.
    pub fn drag(&mut self, s: &Scene) -> Option<Command> {
        let (now, (x, _)) = (s.now?, self.mouse?);
        match self.held? {
            Hit::Volume if now.volume.is_some() => Some(Command::Volume(self.along(Hit::Volume, x))),
            Hit::Seek if now.can_seek => {
                self.seeking = Some(self.along(Hit::Seek, x) as f64 * now.song.duration);
                None
            }
            _ => None,
        }
    }

    pub fn release(&mut self) -> Option<Command> {
        self.held = None;
        self.seeking.take().map(Command::Seek)
    }

    /// The wheel turns the volume up and down anywhere on the island.
    pub fn wheel(&self, s: &Scene, steps: f32) -> Option<Command> {
        let v = s.now?.volume?;
        Some(Command::Volume((v + steps * 0.05).clamp(0.0, 1.0)))
    }

    pub fn draw(&mut self, p: &mut Painter, back: &Backdrop, s: &Scene) -> bool {
        let look = s.i;
        let style = if self.docked { IslandStyle::Island } else { look.style };
        let notch = style == IslandStyle::Notch;
        let live = style == IslandStyle::Live;
        let open = (self.hovered && look.opens) || self.held.is_some();
        self.top = if self.docked { 8.0 } else if notch { 0.0 } else { look.gap.clamp(0.0, 40.0) };
        let (docked, card) = (self.docked, live || style == IslandStyle::Card);
        // Small, it shows the line being sung, and the song's name when there's none
        let mut rest = false;
        let line = s.synced().and_then(|l| match at_alone(&l.lines, s.time) {
            At::Line(i) => Some((l, i)),
            // It stays through a short pause. After the last one the song's name comes back.
            At::After(i) if i + 1 < l.lines.len() || s.time < l.lines[i].end + 2.0 => Some((l, i)),
            // Dots, before the first line as well
            At::Break { next, .. } => {
                rest = true;
                Some((l, next))
            }
            _ => None,
        });
        let line = line.filter(|_| s.playing() && look.shows == Shows::Lyrics && self.notice.is_none());
        // Hindsight's island already has the song's name, so under it only the bars are left
        let bare = docked && look.shows != Shows::Lyrics && self.notice.is_none();
        let (song, by) = s.title(look.main_artist);
        let (title, artist) = self.notice.clone().map_or_else(|| (song.clone(), by.clone()), |n| (n, String::new()));
        let name = if artist.is_empty() { title.clone() } else { format!("{artist}  ·  {title}") };
        let size = if card { 17.0 } else { 15.5 };
        let total = look.width.clamp(160.0, 480.0);
        let text_w = match line {
            Some(_) if rest => size * 2.0,
            Some((l, i)) => {
                let u = units(&l.lines[i], Join { merge: s.o.merge, pace: s.o.pace, romanize: s.o.romanize });
                p.lay(&u, size, 1e6, 0.0).width
            }
            None => p.width(if card { &title } else { &name }, 15.0, true),
        };
        // Room for the cover at the left and the bars at the right
        let bars = look.bars;
        let tall: f32 = if live { LIVE } else if card { 66.0 } else { 37.0 };
        let left: f32 = if !look.cover { 18.0 } else if live { 82.0 } else if card { 70.0 } else { 43.0 };
        let right = if bars { if card { 54.0 } else { 46.0 } } else { 18.0 };
        // A title that wouldn't be readable even on a row of its own may stretch it after all
        let most = (p.width(&title, READABLE, true).max(p.width(&artist, READABLE, false)) + 1.0 + if docked { 32.0 } else { left + right }).clamp(if live { 345.0 } else { MOST }, 490.0);
        let limit = if look.fit == Fit::Set { total } else { MOST } - if docked { 32.0 } else { left + right };
        let stacked = !card && !docked && !artist.is_empty() && p.width(&name, READABLE, true) > limit;
        let small = if bare {
            (58.0, 26.0)
        } else {
            let sides = if docked { 32.0 } else { left + right };
            let named = if card {
                p.width(&title, 15.0, true).max(p.width(&name, 13.0, false) + 2.0)
            } else if stacked {
                p.width(&title, 13.0, true).max(p.width(&artist, 11.0, false))
            } else {
                p.width(&name, 15.0, true)
            } + sides;
            let wide = match look.fit {
                // Under Hindsight's island there's no name to go by
                Fit::Name if !docked => named.clamp(if live { 280.0 } else if card { 230.0 } else { 170.0 }, most),
                Fit::Grow => if card || line.is_none() { (if line.is_some() { text_w.min(total - sides) } else { 0.0 } + sides).max(named).clamp(140.0, most) } else { (text_w + sides).clamp(140.0, total) },
                _ => total,
            };
            (wide, if docked { 34.0 } else { tall })
        };
        // Open, it drops down at the width it already has
        let named = if stacked { p.width(&title, 13.0, true).max(p.width(&artist, 11.0, false)) } else { p.width(&name, 15.0, true) } + left + right;
        let same = if look.fit == Fit::Grow { named.clamp(140.0, most) } else { small.0 };
        // The room the song's name has, whatever is showing now
        let named_room = if look.fit == Fit::Grow { same } else { small.0 } - if docked { 32.0 } else { left + right } + 1.0;
        self.full = match look.open_fit {
            OpenFit::Wide if !docked => WIDER.max(same),
            _ => same.max(if docked { DOCKED_LEAST } else { LEAST }),
        };
        let widest = small.0 - if docked { 32.0 } else { left + right };
        let (w, h) = if !open { small } else { (self.full, if docked { DOCKED } else { OPEN }) };
        if self.w.v == 0.0 {
            (self.w.v, self.h.v) = small;
        }
        let mut moving = self.w.step(w, look.bounce, open, s.dt);
        moving |= self.h.step(h, look.bounce, open, s.dt);
        moving |= follow(&mut self.open, if open { 1.0 } else { 0.0 }, 12.0, s.dt);
        moving |= follow(&mut self.lyric, if line.is_some() { 1.0 } else { 0.0 }, 9.0, s.dt);

        let r = self.shape();
        let e = self.open;
        let full = if docked { 24.0 } else { 36.0 };
        let round = if live { 28.0 } else { small.1 / 2.0 };
        let radius = round + (full - round) * e;
        if notch {
            // A part of the screen's edge: black, whatever the background is
            let (ear, corner) = (6.0 + 8.0 * e, 11.0 + 21.0 * e);
            for k in (1..12).filter(|_| e > 0.02) {
                let g = k as f32;
                p.shape(&notch_shape(Rect::new(r.x - g, r.y, r.w + g * 2.0, r.h + g), (ear - g).max(0.5), corner + g), [0.0, 0.0, 0.0, 0.024 * e]);
            }
            p.shape(&notch_shape(r, ear, corner), [0.0, 0.0, 0.0, 1.0]);
        } else if look.fill != Fill::Clear {
            for k in 0..5 {
                let g = k as f32 * 1.5;
                let under = Rect::new(r.x, r.y + 1.5, r.w, r.h).grow(g);
                p.round_rect(under, radius + g, [0.0, 0.0, 0.0, 0.07 * look.opacity]);
            }
        }
        if !notch {
            back.paint(p, r, radius, look.fill, look.darkness, look.opacity);
        }
        if look.border && !notch {
            p.outline(r, radius, 1.0, with(WHITE, 0.16));
        }
        if !docked && look.cover {
            let (small_art, small_in) = if live { (56.0, 14.0) } else if card { (48.0, 9.0) } else { (26.0, 5.5) };
            let (art, inset) = (small_art + (54.0 - small_art) * e, small_in + (18.0 - small_in) * e);
            // Open, it's a square with corners just soft enough to leave the cover whole
            let corner = (if live { 10.0 } else if notch { 6.5 } else { small_art / 2.0 } * (1.0 - e) + 7.0 * e).max(0.0);
            cover(p, s, Rect::new(r.x + inset, r.y + inset, art, art), corner);
        }
        p.clip(r.grow(-1.0));
        let part = s.now.map_or(0.0, |n| if n.song.duration > 0.0 { (s.time / n.song.duration).clamp(0.0, 1.0) as f32 } else { 0.0 });
        // Docked, the line being sung stays while the controls open under it
        let closed = if docked { 1.0 } else { (1.0 - e * 2.2).clamp(0.0, 1.0) };
        if closed <= 0.0 {
            // Out of sight it doesn't follow the song, so it starts over with the line that's sung by then
            self.list = List::default();
        } else {
            let (left, right) = if docked { (16.0, 16.0) } else { (left, right) };
            let area = Rect::new(r.x + left, r.y + if docked { 4.0 * e } else if live { 8.0 } else { 0.0 }, (r.w - left - right).max(1.0), if live { 66.0 } else { tall.max(38.0) });
            let line_y = if docked { 7.0 } else if card { 32.0 } else { 9.0 };
            // Held words swell and glow past the line's ends
            p.clip(Rect::new(area.x - 8.0, area.y, area.w + 16.0, area.h));
            if self.lyric > 0.01 && line.is_some() {
                // The list's own width stays put while the island changes size around it
                let room = widest;
                let (x, align) = if card { (area.x, 0.0) } else { (area.x + (area.w - room) / 2.0, 0.5) };
                let st = Style { look: s.o, area: Rect::new(x, area.y, room + 1.0, 70.0), size, align, anchor: line_y, ahead: 0, gap: if card { 40.0 } else { 20.0 }, shadow: false, open: true, single: true };
                moving |= self.list.draw(p, &st, s);
            }
            let a = closed * (1.0 - self.lyric) * if bare { e } else { 1.0 };
            if card {
                // Two rows: the song's name, or who and what in small above the line being sung
                let (over, size) = p.squeeze(&name, 13.0, false, named_room, 9.0);
                p.text(&over, area.x, area.y + 13.0 + (13.0 - size) * 0.6, size, false, with(WHITE, SOFT * closed * self.lyric));
                let ((t, a), (w, b)) = (p.squeeze(&title, 15.0, true, named_room, 9.0), p.squeeze(&artist, 13.5, false, named_room, 9.0));
                p.text(&t, area.x, area.y + 13.0 + (15.0 - a) * 0.6, a, true, with(WHITE, closed * (1.0 - self.lyric)));
                p.text(&w, area.x, area.y + 34.0 + (13.5 - b) * 0.6, b, false, with(WHITE, SOFT * closed * (1.0 - self.lyric)));
            } else if a > 0.01 && stacked {
                for (words, size, bold, y, soft) in [(&title, 13.0, true, 3.5, 1.0), (&artist, 11.0, false, 18.5, SOFT)] {
                    let (words, fits) = p.squeeze(words, size, bold, named_room, 9.0);
                    let x = area.x + (area.w - p.width(&words, fits, bold)).max(0.0) / 2.0;
                    p.text(&words, x, area.y + y + (size - fits) * 0.6, fits, bold, with(WHITE, soft * a));
                }
            } else if a > 0.01 {
                let (name, size) = p.squeeze(&name, 15.0, true, named_room, 9.0);
                let x = area.x + (area.w - p.width(&name, size, true)).max(0.0) / 2.0;
                p.text(&name, x, area.y + line_y + (15.0 - size) * 0.6, size, true, with(WHITE, a));
            }
            p.unclip();
            if bare {
                self.bars(p, s, r.x + r.w / 2.0 - 11.0, r.y + r.h / 2.0, (1.0 - e * 3.0).max(0.0));
            } else if !docked && bars {
                self.bars(p, s, r.x + r.w - if card { 44.0 } else { 36.0 }, r.y + if live { 42.0 } else { small.1 / 2.0 }, closed);
            }
            if let (true, Some(now)) = (live, s.now) {
                let clock = |t: f64| format!("{}:{:02}", t as u64 / 60, t as u64 % 60);
                let (gone, rest) = (clock(s.time.max(0.0)), format!("-{}", clock((now.song.duration - s.time).max(0.0))));
                let (y, w) = (r.y + 83.0, p.width(&rest, 11.5, false));
                p.text(&gone, r.x + 16.0, y, 11.5, false, with(WHITE, 0.7 * closed));
                p.text(&rest, r.x + r.w - 16.0 - w, y, 11.5, false, with(WHITE, 0.7 * closed));
                let (x, long) = (r.x + 52.0, r.w - 104.0);
                p.round_rect(Rect::new(x, y + 5.0, long, 6.0), 3.0, with(WHITE, 0.24 * closed));
                p.round_rect(Rect::new(x, y + 5.0, (long * part).max(6.0), 6.0), 3.0, with(WHITE, 0.9 * closed));
            }
        }
        let shown = ((e - 0.4) / 0.6).clamp(0.0, 1.0);
        if shown > 0.0 {
            moving |= self.controls(p, s, r, shown, &song, &by);
        }
        p.unclip();
        moving
    }

    /// Six thin bars that move with the music's pace, tallest in the middle.
    fn bars(&self, p: &mut Painter, s: &Scene, x: f32, y: f32, a: f32) {
        const TALL: [f32; 6] = [0.55, 0.85, 1.0, 0.8, 0.95, 0.5];
        for (k, most) in TALL.into_iter().enumerate() {
            let t = s.clock * (4.6 + (k * 5 % 4) as f32 * 1.1) + k as f32 * 2.3;
            let h = if s.playing() { 3.0 + 13.0 * most * (0.5 + 0.5 * t.sin() * (t * 0.41).cos()) } else { 3.0 };
            p.round_rect(Rect::new(x + k as f32 * 4.0, y - h / 2.0, 2.4, h), 1.2, with(WHITE, a * 0.95));
        }
    }

    fn controls(&mut self, p: &mut Painter, s: &Scene, r: Rect, a: f32, title: &str, artist: &str) -> bool {
        let Some(now) = s.now else { return false };
        let mut moving = false;
        let hover = self.held.or_else(|| self.hit());
        for (g, h) in self.glow.iter_mut().zip(CONTROLS) {
            moving |= follow(g, if hover == Some(h) { 1.0 } else { 0.0 }, 16.0, s.dt);
        }
        let glow = self.glow;
        let lit = |h: Hit| glow[h as usize];
        let docked = self.docked;
        let places = CONTROLS.map(|h| self.at(h));
        let at = |h: Hit| places[h as usize];
        if !docked {
            let x0 = r.x + if s.i.cover { 84.0 } else { 22.0 };
            // A narrow island needs the room for the name
            let room = self.full - (x0 - r.x) - 20.0;
            let bars = s.i.bars && self.full >= 300.0 && p.width(title, 17.0, true).max(p.width(artist, 14.0, false)) <= room - 36.0;
            let ((title, t), (artist, b)) = (p.squeeze(title, 17.0, true, room, 9.0), p.squeeze(artist, 14.0, false, room, 9.0));
            p.text(&title, x0, r.y + 23.0 + (17.0 - t) * 0.6, t, true, with(WHITE, a));
            p.text(&artist, x0, r.y + 46.0 + (14.0 - b) * 0.6, b, false, with(WHITE, SOFT * a));
            if bars {
                self.bars(p, s, r.x + r.w - 42.0, r.y + 45.0, a);
            }
        }

        let bar = |p: &mut Painter, h: Hit, part: f32, usable: bool| {
            let b = at(h);
            let thick = 6.0 + 4.0 * lit(h);
            let y = b.y + (b.h - thick) / 2.0;
            let k = a * if usable { 1.0 } else { 0.4 };
            p.round_rect(Rect::new(b.x, y, b.w, thick), 5.0, with(WHITE, 0.24 * k));
            p.round_rect(Rect::new(b.x, y, (b.w * part).max(thick), thick), 5.0, with(WHITE, k * (0.8 + 0.2 * lit(h))));
        };
        // Where the song is
        if !docked {
            let time = self.seeking.unwrap_or(s.time);
            let length = now.song.duration;
            bar(p, Hit::Seek, if length > 0.0 { (time / length).clamp(0.0, 1.0) as f32 } else { 0.0 }, now.can_seek);
            let clock = |t: f64| format!("{}:{:02}", t as u64 / 60, t as u64 % 60);
            let y = r.y + 88.5;
            p.text(&clock(time.max(0.0)), r.x + 18.0, y, 12.0, false, with(WHITE, 0.7 * a));
            let left = format!("-{}", clock((length - time).max(0.0)));
            let w = p.width(&left, 12.0, false);
            p.text(&left, r.x + r.w - 18.0 - w, y, 12.0, false, with(WHITE, 0.7 * a));
        }

        // Buttons
        for h in [Hit::Shuffle, Hit::Previous, Hit::Toggle, Hit::Next, Hit::Repeat, Hit::Mute, Hit::Lyrics, Hit::Settings] {
            let b = at(h);
            if lit(h) > 0.01 && b.w > 0.0 {
                p.round_rect(b, b.w / 2.0, with(WHITE, 0.13 * lit(h) * a));
            }
        }
        let mid = |h: Hit| {
            let b = at(h);
            (b.x + b.w / 2.0, b.y + b.h / 2.0)
        };
        let white = with(WHITE, a);
        let steps = [(Hit::Previous, -1.0f32), (Hit::Next, 1.0)];
        for (h, d) in steps.into_iter().filter(|_| !docked) {
            let (x, y) = mid(h);
            for k in [-11.0, 0.5] {
                let k = if d > 0.0 { k } else { -k };
                p.shape(&[(x + k, y - 7.6), (x + k + d * 10.0, y), (x + k, y + 7.6)], white);
            }
        }
        let (x, y) = mid(Hit::Toggle);
        if docked {
        } else if now.playing {
            for k in [-9.5, 2.5] {
                p.round_rect(Rect::new(x + k, y - 12.5, 7.0, 25.0), 2.4, white);
            }
        } else {
            p.shape(&[(x - 7.5, y - 11.5), (x + 11.5, y), (x - 7.5, y + 11.5)], white);
        }
        let tone = |state: Option<bool>| match state {
            Some(true) => with(WHITE, a),
            Some(false) => with(WHITE, 0.7 * a),
            None => with(WHITE, 0.25 * a),
        };
        let (x, y) = mid(Hit::Shuffle);
        let c = tone(now.shuffle);
        for m in [1.0, -1.0] {
            p.line(&[(x - 9.0, y + 5.0 * m), (x - 5.0, y + 5.0 * m), (x + 3.0, y - 5.0 * m), (x + 9.0, y - 5.0 * m)], 1.9, c);
            p.line(&[(x + 6.5, y - 5.0 * m - 2.8), (x + 9.3, y - 5.0 * m), (x + 6.5, y - 5.0 * m + 2.8)], 1.9, c);
        }
        let (x, y) = mid(Hit::Repeat);
        let c = tone(now.repeat.map(|r| r > 0));
        p.line(&[(x - 9.0, y - 0.5), (x - 9.0, y - 3.0), (x - 7.0, y - 5.5), (x + 8.5, y - 5.5)], 1.9, c);
        p.line(&[(x + 5.7, y - 8.3), (x + 8.7, y - 5.5), (x + 5.7, y - 2.7)], 1.9, c);
        p.line(&[(x + 9.0, y + 0.5), (x + 9.0, y + 3.0), (x + 7.0, y + 5.5), (x - 8.5, y + 5.5)], 1.9, c);
        p.line(&[(x - 5.7, y + 2.7), (x - 8.7, y + 5.5), (x - 5.7, y + 8.3)], 1.9, c);
        if now.repeat == Some(2) {
            p.dot(x + 11.0, y - 10.0, 6.5, with(WHITE, a));
            let w = p.width("1", 10.0, true);
            p.text("1", x + 11.0 - w / 2.0, y - 16.4, 10.0, true, with([0.0; 3], a));
        }
        icon::microphone(p, at(Hit::Lyrics), tone(Some(self.lyrics_open)));
        icon::gear(p, at(Hit::Settings), tone(Some(false)));
        for h in [(Hit::Lyrics, self.lyrics_open), (Hit::Shuffle, now.shuffle == Some(true)), (Hit::Repeat, now.repeat.is_some_and(|r| r > 0))] {
            if h.1 {
                let (x, y) = mid(h.0);
                p.dot(x, y + 14.0, 1.8, with(WHITE, a));
            }
        }

        // Volume
        let v = now.volume.unwrap_or(0.0);
        moving |= follow(&mut self.volume, v, 25.0, s.dt);
        let (x, y) = mid(Hit::Mute);
        let c = tone(now.volume.map(|_| false));
        speaker(p, x, y, if now.volume == Some(0.0) { 0 } else if docked && v > 0.5 { 2 } else { 1 }, c);
        let level = self.volume;
        bar(p, Hit::Volume, level, now.volume.is_some());
        if !docked {
            // A louder speaker at the far end
            let (x, y) = (r.x + r.w - 62.0, r.y + 173.0);
            speaker(p, x - 4.0, y, 3, tone(now.volume.map(|_| false)));
        }
        moving
    }
}

/// Hangs from the top edge: it curves out of it at both sides, and is rounded at the bottom. The
/// corners bend in gradually rather than being parts of a circle.
fn notch_shape(r: Rect, ear: f32, corner: f32) -> Vec<(f32, f32)> {
    let corner = corner.min(r.h - ear).max(1.0);
    let bend: Vec<(f32, f32)> = (0..=20).map(|i| (i as f32 / 20.0 * std::f32::consts::FRAC_PI_2).sin_cos()).map(|(s, c)| (s.max(0.0).powf(0.78), c.max(0.0).powf(0.78))).collect();
    let mut left = vec![(r.x - ear, r.y - 2.0)];
    left.extend(bend.iter().map(|(s, c)| (r.x - ear + ear * s, r.y + ear - ear * c)));
    left.extend(bend.iter().map(|(s, c)| (r.x + corner - corner * c, r.y + r.h - corner + corner * s)));
    let right: Vec<_> = left.iter().rev().map(|(x, y)| (r.x * 2.0 + r.w - x, *y)).collect();
    left.extend(right);
    left
}

/// A speaker with some waves, or crossed out with none.
fn speaker(p: &mut Painter, x: f32, y: f32, waves: usize, c: [f32; 4]) {
    p.shape(&[(x - 9.0, y - 2.4), (x - 5.8, y - 2.4), (x - 1.6, y - 6.0), (x - 1.6, y + 6.0), (x - 5.8, y + 2.4), (x - 9.0, y + 2.4)], c);
    if waves == 0 {
        p.line(&[(x + 2.5, y - 3.0), (x + 8.5, y + 3.0)], 1.8, c);
        p.line(&[(x + 8.5, y - 3.0), (x + 2.5, y + 3.0)], 1.8, c);
    }
    for k in 0..waves {
        let radius = 3.6 + k as f32 * 3.4;
        let arc: Vec<_> = (-4..=4).map(|i| (i as f32 * 0.2f32).sin_cos()).map(|(sn, cs)| (x + 0.4 + cs * radius, y + sn * radius)).collect();
        p.line(&arc, 1.7, c);
    }
}
