use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Off,
    Floating,
    Glass,
    Panel,
}

/// The overlay's box in units, and how much bigger than usual everything in it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub w: f32,
    pub h: f32,
    pub zoom: f32,
}

pub const ZOOM: (f32, f32) = (0.5, 3.0);

impl Look {
    pub fn shape(self) -> Shape {
        let (w, h) = match self {
            Self::Panel => (400.0, 560.0),
            Self::Glass => (860.0, 84.0),
            _ => (1040.0, 250.0),
        };
        Shape { w, h, zoom: 1.0 }
    }

    /// The smallest box, before zoom.
    pub fn least(self) -> (f32, f32) {
        match self {
            Self::Panel => (240.0, 220.0),
            Self::Glass => (380.0, 84.0),
            _ => (320.0, 150.0),
        }
    }
}

macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $first:ident => $first_label:literal $(, $item:ident => $label:literal)* $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { #[default] $first $(, $item)* }
        impl $name {
            pub const ALL: &'static [(Self, &'static str)] = &[(Self::$first, $first_label) $(, (Self::$item, $label))*];
        }
    };
}

choices!(IslandStyle { Island => "Dynamic Island", Notch => "Notch", Live => "Live Activity", Card => "Card" });
choices!(
    /// What's behind the words.
    Fill { Glow => "Glow", Colors => "Dynamic (Kawarp)", Cover => "Cover Art", Palette => "Cover Colours", Black => "Black", Clear => "None" }
);
choices!(Rate { Screen => "Match the Screen", Sixty => "60", Thirty => "30" });
choices!(Case { Normal => "Normal", Lower => "Lowercase", Upper => "Uppercase" });
choices!(
    /// How wide the island is. Lines too long for it slide along as they're sung.
    Fit { Name => "Artist and Title", Set => "Set Width", Grow => "Grow with Lyrics" }
);
choices!(
    /// How wide the island is once it opens.
    OpenFit { Same => "Same as Closed", Wide => "Wider" }
);
choices!(Shows { Lyrics => "Lyrics", Name => "Artist and Title" });
choices!(
    /// Whether lines that have been sung stay. At the end they come back to fill the box, which would
    /// empty out otherwise.
    Previous { End => "Show at the End", Hide => "Hide", Show => "Show" }
);
choices!(
    /// Where the lyrics go: in the clip itself, a copy of it, or an animation to add by hand.
    InClips { Clip => "In the Clip", Copy => "In a Copy", Animation => "Separate Animation", Off => "Nothing" }
);
choices!(Align { Auto => "Automatic", Left => "Left", Middle => "Middle", Right => "Right" });
choices!(Words { Bloom => "Bloom", Simple => "Simple" });
choices!(
    /// Which words sung in syllables are drawn as one.
    Merge { Held => "Held Words", Off => "Off", Full => "All Words", Steady => "Steadily Sung" }
);
choices!(Info { Hidden => "Hidden", Above => "Above", Below => "Below" });
choices!(Font { Inter => "Inter", Segoe => "Segoe UI", Bahnschrift => "Bahnschrift", Georgia => "Georgia", Consolas => "Consolas" });

impl Font {
    pub fn family(self) -> &'static str {
        match self {
            Self::Inter => "",
            Self::Segoe => "Segoe UI",
            Self::Bahnschrift => "Bahnschrift",
            Self::Georgia => "Georgia",
            Self::Consolas => "Consolas",
        }
    }
}

/// How the lyrics overlay looks. Shares are 0 to 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OverlayLook {
    pub fill: Fill,
    pub darkness: f32,
    pub opacity: f32,
    pub corners: f32,
    pub border: bool,
    pub info: Info,
    pub cover: bool,
    pub main_artist: bool,
    pub progress: bool,
    pub font: Font,
    pub align: Align,
    pub duet: bool,
    pub spacing: f32,
    /// Lines to come. Zero fits as many as the box has room for.
    pub ahead: f32,
    pub previous: Previous,
    /// How bright words are before they're sung, and lines before they come up.
    pub unsung: f32,
    pub coming: f32,
    pub lift: f32,
    pub glow: f32,
    pub swell: bool,
    pub shadow: bool,
    pub words: Words,
    pub merge: Merge,
    pub pace: bool,
    pub romanize: bool,
    pub hover: bool,
    pub duet_padding: bool,
    /// Two lines sung at once both stay up.
    pub overlap: bool,
    pub credits: bool,
    /// Seconds the lines move up before they're sung.
    pub lead: f32,
    pub auto_scroll: bool,
    pub notice: bool,
    pub hide_unsynced: bool,
    pub skeleton: bool,
    /// For the cover art background.
    pub blur: f32,
}

impl Default for OverlayLook {
    fn default() -> Self {
        Self {
            fill: Fill::Colors,
            darkness: 0.2,
            opacity: 1.0,
            corners: 20.0,
            border: false,
            info: Info::Hidden,
            cover: true,
            main_artist: false,
            progress: false,
            font: Font::Inter,
            align: Align::Auto,
            duet: true,
            spacing: 1.0,
            ahead: 0.0,
            previous: Previous::End,
            unsung: 0.5,
            coming: 0.85,
            lift: 1.0,
            glow: 1.0,
            swell: true,
            shadow: false,
            words: Words::Bloom,
            merge: Merge::Held,
            pace: true,
            romanize: false,
            hover: true,
            duet_padding: false,
            overlap: true,
            credits: false,
            lead: 0.35,
            auto_scroll: true,
            notice: true,
            hide_unsynced: true,
            skeleton: true,
            blur: 0.3,
        }
    }
}

/// How the island looks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IslandLook {
    pub style: IslandStyle,
    pub fill: Fill,
    pub darkness: f32,
    pub opacity: f32,
    pub border: bool,
    pub shows: Shows,
    pub main_artist: bool,
    pub cover: bool,
    pub bars: bool,
    pub fit: Fit,
    pub open_fit: OpenFit,
    /// For a set width, and the most it grows to.
    pub width: f32,
    /// How far it sits from the top of the screen.
    pub gap: f32,
    pub bounce: f32,
    pub opens: bool,
}

impl Default for IslandLook {
    fn default() -> Self {
        Self {
            style: IslandStyle::Island,
            fill: Fill::Glow,
            darkness: 0.0,
            opacity: 1.0,
            border: false,
            shows: Shows::Lyrics,
            main_artist: true,
            cover: true,
            bars: true,
            fit: Fit::Name,
            open_fit: OpenFit::Same,
            width: 340.0,
            gap: 10.0,
            bounce: 1.0,
            opens: true,
        }
    }
}

/// The moving background of both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Motion {
    pub speed: f32,
    pub saturation: f32,
    pub brightness: f32,
    /// Darkens pale covers so white words stay readable.
    pub readable: bool,
}

impl Default for Motion {
    fn default() -> Self {
        Self { speed: 1.0, saturation: 1.0, brightness: 1.0, readable: true }
    }
}

/// The whole of `%APPDATA%\lyrisle\settings.json`. All of it
/// can be set in the settings window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub look: Look,
    /// What the island's lyrics button opens: the look used last.
    pub last_look: Look,
    /// Clicks go through the lyrics, and they can't be dragged.
    pub locked: bool,
    pub island: bool,
    pub overlay_look: OverlayLook,
    pub island_look: IslandLook,
    pub motion: Motion,
    /// For every word the app shows, lyrics included.
    pub case: Case,
    /// Leaves out what's in brackets.
    pub hide_adlibs: bool,
    /// Covers that move, from Apple Music.
    pub moving_covers: bool,
    /// Puts new versions in by itself.
    pub updates: bool,
    pub rate: Rate,
    /// Draw with the graphics card rather than the processor.
    pub gpu: bool,
    /// An icon by the clock, where it goes when its window is closed. It was off at first, under another name.
    #[serde(rename = "trayIcon")]
    pub tray: bool,
    /// Only show while Hindsight is open.
    pub with_hindsight: bool,
    /// The island's size.
    pub size: f32,
    pub floating_box: Shape,
    pub glass_box: Shape,
    pub panel_box: Shape,
    /// Leave "(feat. …)" out of titles.
    pub trim_feat: bool,
    /// Seconds the lyrics run early. Negative is late.
    pub early: f64,
    /// The same for single songs, on top of that one.
    pub song_early: std::collections::BTreeMap<String, f64>,
    /// Clicking a line starts a moment before it, since Spotify fades in.
    pub seek_early: bool,
    /// Sources this app's own search leaves out.
    pub sources_off: Vec<String>,
    pub in_clips: InClips,
    pub keep_originals: bool,
    /// The island tells how a clip is coming along.
    pub clip_notice: bool,
    pub clip_overlay: bool,
    pub clip_island: bool,
    /// Where Hindsight saves clips, when that's not `Videos\Hindsight\Clips`.
    pub clips_folder: String,
    /// Where each thing was dragged to: the middle of its top edge, in screen pixels.
    pub floating_at: Option<(i32, i32)>,
    pub glass_at: Option<(i32, i32)>,
    pub panel_at: Option<(i32, i32)>,
    pub island_at: Option<(i32, i32)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            look: Look::Panel,
            last_look: Look::Panel,
            locked: false,
            island: true,
            overlay_look: Default::default(),
            island_look: Default::default(),
            motion: Default::default(),
            case: Case::Normal,
            hide_adlibs: false,
            moving_covers: true,
            updates: true,
            rate: Rate::Screen,
            gpu: false,
            tray: true,
            with_hindsight: true,
            size: 1.0,
            floating_box: Look::Floating.shape(),
            glass_box: Look::Glass.shape(),
            panel_box: Look::Panel.shape(),
            trim_feat: true,
            early: 0.0,
            song_early: Default::default(),
            seek_early: false,
            sources_off: Vec::new(),
            in_clips: InClips::Clip,
            keep_originals: true,
            clip_notice: true,
            clip_overlay: true,
            clip_island: true,
            clips_folder: String::new(),
            floating_at: None,
            glass_at: None,
            panel_at: None,
            island_at: None,
        }
    }
}

fn path() -> PathBuf {
    crate::cache::dir("APPDATA").join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        let mut saved: serde_json::Value = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // Styles that were only in 2.3
        if saved["islandLook"]["style"] == "minimal" || saved["islandLook"]["style"] == "player" {
            saved["islandLook"]["style"] = "island".into();
        }
        // How 2.1 saved it. Copies weren't seen in Hindsight, and nobody had picked them.
        if saved["inClips"] == "video" {
            saved["inClips"] = "clip".into();
        }
        let mut s: Self = serde_json::from_value(saved.clone()).unwrap_or_default();
        // How 1.2.1 saved it
        if saved["islandLyrics"] == false && saved["islandLook"].is_null() {
            s.island_look.shows = Shows::Name;
        }
        if saved["clipLyrics"] == false && saved["inClips"].is_null() {
            s.in_clips = InClips::Off;
        }
        s.size = s.size.clamp(0.5, 3.0);
        for look in [Look::Floating, Look::Glass, Look::Panel] {
            let (least, b) = (look.least(), s.shape(look));
            *b = Shape { w: b.w.clamp(least.0 * 0.5, 9000.0), h: b.h.clamp(least.1 * 0.5, 9000.0), zoom: b.zoom.clamp(ZOOM.0, ZOOM.1) };
        }
        s
    }

    pub fn save(&self) {
        let p = path();
        let _ = p.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(p, serde_json::to_string_pretty(self).unwrap_or_default());
    }

    pub fn shape(&mut self, look: Look) -> &mut Shape {
        match look {
            Look::Glass => &mut self.glass_box,
            Look::Panel => &mut self.panel_box,
            _ => &mut self.floating_box,
        }
    }

    pub fn place(&mut self, look: Look) -> &mut Option<(i32, i32)> {
        match look {
            Look::Floating => &mut self.floating_at,
            Look::Glass => &mut self.glass_at,
            Look::Panel => &mut self.panel_at,
            Look::Off => &mut self.island_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_and_partial_files_still_load() {
        let s: Settings = serde_json::from_str(r#"{"look":"glass","font":"","islandLook":{"style":"card"},"overlayLook":{"fill":"clear"}}"#).unwrap();
        assert_eq!((s.look, s.island_look.style, s.island_look.main_artist, s.overlay_look.fill), (Look::Glass, IslandStyle::Card, true, Fill::Clear));
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(s, back);
    }
}
