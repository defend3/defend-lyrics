//! Every setting that's just a value: where it lives, its range and what it's called.
use crate::prefs::{Control, Key, Row};
use crate::settings::*;

/// A slider's value, its range, its usual value, and how it reads.
type Knob<'a> = (&'a mut f32, f32, f32, f32, fn(f32) -> String);

fn percent(v: f32) -> String {
    format!("{:.0} %", v * 100.0)
}

fn units(v: f32) -> String {
    format!("{v:.0} px")
}

pub fn knob(s: &mut Settings, key: Key) -> Option<Knob<'_>> {
    let (o, i, m) = (&mut s.overlay_look, &mut s.island_look, &mut s.motion);
    Some(match key {
        Key::Darkness => (&mut o.darkness, 0.0, 0.95, 0.2, percent),
        Key::Opacity => (&mut o.opacity, 0.0, 1.0, 1.0, percent),
        Key::Corners => (&mut o.corners, 0.0, 48.0, 20.0, units),
        Key::Blur => (&mut o.blur, 0.0, 1.0, 0.3, percent),
        Key::Spacing => (&mut o.spacing, 0.2, 3.0, 1.0, percent),
        Key::Ahead => (&mut o.ahead, 0.0, 14.0, 0.0, |v| if v < 0.5 { "As many as fit".into() } else { format!("{v:.0}") }),
        Key::Unsung => (&mut o.unsung, 0.1, 1.0, 0.5, percent),
        Key::Coming => (&mut o.coming, 0.0, 1.0, 0.85, percent),
        Key::Lift => (&mut o.lift, 0.0, 3.0, 1.0, percent),
        Key::Glow => (&mut o.glow, 0.0, 2.0, 1.0, percent),
        Key::Lead => (&mut o.lead, 0.0, 1.0, 0.35, |v| if v < 0.01 { "Off".into() } else { format!("{:.0} ms", v * 1000.0) }),
        Key::IslandSize => (&mut s.size, 0.5, 2.5, 1.0, percent),
        Key::IslandDarkness => (&mut i.darkness, 0.0, 0.95, 0.0, percent),
        Key::IslandOpacity => (&mut i.opacity, 0.0, 1.0, 1.0, percent),
        Key::IslandWidth => (&mut i.width, 160.0, 480.0, 340.0, units),
        Key::IslandGap => (&mut i.gap, 0.0, 40.0, 10.0, units),
        Key::IslandBounce => (&mut i.bounce, 0.0, 2.0, 1.0, percent),
        Key::Speed => (&mut m.speed, 0.0, 4.0, 1.0, percent),
        Key::Saturation => (&mut m.saturation, 0.0, 2.0, 1.0, percent),
        Key::Brightness => (&mut m.brightness, 0.3, 1.5, 1.0, percent),
        _ => return None,
    })
}

/// A switch's value.
pub fn flag(s: &mut Settings, key: Key) -> Option<&mut bool> {
    let (o, i) = (&mut s.overlay_look, &mut s.island_look);
    Some(match key {
        Key::Lock => &mut s.locked,
        Key::Trim => &mut s.trim_feat,
        Key::SeekEarly => &mut s.seek_early,
        Key::Border => &mut o.border,
        Key::Cover => &mut o.cover,
        Key::MainArtist => &mut o.main_artist,
        Key::Progress => &mut o.progress,
        Key::Duet => &mut o.duet,
        Key::DuetPadding => &mut o.duet_padding,
        Key::Overlap => &mut o.overlap,
        Key::Swell => &mut o.swell,
        Key::Shadow => &mut o.shadow,
        Key::Pace => &mut o.pace,
        Key::Romanize => &mut o.romanize,
        Key::Hover => &mut o.hover,
        Key::Credits => &mut o.credits,
        Key::AutoScroll => &mut o.auto_scroll,
        Key::Notice => &mut o.notice,
        Key::HideUnsynced => &mut o.hide_unsynced,
        Key::Skeleton => &mut o.skeleton,
        Key::Island => &mut s.island,
        Key::IslandBorder => &mut i.border,
        Key::IslandArtist => &mut i.main_artist,
        Key::IslandCover => &mut i.cover,
        Key::IslandBars => &mut i.bars,
        Key::IslandOpens => &mut i.opens,
        Key::Readable => &mut s.motion.readable,
        Key::WithHindsight => &mut s.with_hindsight,
        Key::ClipOverlay => &mut s.clip_overlay,
        Key::Updates => &mut s.updates,
        Key::MovingCovers => &mut s.moving_covers,
        Key::HideAdlibs => &mut s.hide_adlibs,
        Key::ClipNotice => &mut s.clip_notice,
        Key::KeepOriginals => &mut s.keep_originals,
        Key::ClipIsland => &mut s.clip_island,
        Key::Gpu => &mut s.gpu,
        Key::Tray => &mut s.tray,
        _ => return None,
    })
}

/// A list's names and which one is on. With `set`, that one is turned on first.
pub fn list(s: &mut Settings, key: Key, set: Option<usize>) -> Option<(Vec<&'static str>, usize)> {
    fn one<T: Copy + PartialEq>(all: &[(T, &'static str)], at: &mut T, set: Option<usize>) -> (Vec<&'static str>, usize) {
        if let Some((v, _)) = set.and_then(|i| all.get(i)) {
            *at = *v;
        }
        (all.iter().map(|a| a.1).collect(), all.iter().position(|a| a.0 == *at).unwrap_or(0))
    }
    let (o, i) = (&mut s.overlay_look, &mut s.island_look);
    Some(match key {
        Key::Clips => one(InClips::ALL, &mut s.in_clips, set),
        Key::Rate => one(Rate::ALL, &mut s.rate, set),
        Key::Case => one(Case::ALL, &mut s.case, set),
        Key::Fill => one(Fill::ALL, &mut o.fill, set),
        Key::Info => one(Info::ALL, &mut o.info, set),
        Key::Font => one(Font::ALL, &mut o.font, set),
        Key::Align => one(Align::ALL, &mut o.align, set),
        Key::Previous => one(Previous::ALL, &mut o.previous, set),
        Key::Words => one(Words::ALL, &mut o.words, set),
        Key::Merge => one(Merge::ALL, &mut o.merge, set),
        Key::IslandStyle => one(IslandStyle::ALL, &mut i.style, set),
        Key::IslandFill => one(Fill::ALL, &mut i.fill, set),
        Key::IslandFit => one(Fit::ALL, &mut i.fit, set),
        Key::IslandOpenFit => one(OpenFit::ALL, &mut i.open_fit, set),
        Key::IslandShows => one(Shows::ALL, &mut i.shows, set),
        _ => return None,
    })
}

/// The row for any of those.
pub fn row(s: &Settings, key: Key, label: &'static str, note: &str) -> Row {
    let mut s = s.clone();
    let control = if let Some((v, min, max, usual, says)) = knob(&mut s, key) {
        let along = |v: f32| ((v - min) / (max - min)).clamp(0.0, 1.0);
        Control::Slider(along(*v), says(*v), along(usual))
    } else if let Some((names, now)) = list(&mut s, key, None) {
        Control::Choice(names, now)
    } else if let Some(on) = flag(&mut s, key) {
        Control::Switch(*on)
    } else {
        Control::None
    };
    Row { key, label, note: note.into(), control }
}

/// Sets a slider from how far along it is, settling on the usual value when close to it.
pub fn slide(s: &mut Settings, key: Key, part: f32) {
    if let Some((v, min, max, usual, _)) = knob(s, key) {
        let to = min + part * (max - min);
        *v = if (to - usual).abs() < (max - min) * 0.015 { usual } else { to };
        if key == Key::Ahead {
            *v = v.round();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_reach_both_ends_and_settle() {
        let mut s = Settings::default();
        for (part, value) in [(0.0, 0.0), (1.0, 48.0), (0.42, 20.0)] {
            slide(&mut s, Key::Corners, part);
            assert_eq!(s.overlay_look.corners, value);
        }
        assert_eq!(list(&mut s, Key::Fill, Some(4)).unwrap().1, 4);
        assert_eq!(s.overlay_look.fill, Fill::Black);
    }
}
