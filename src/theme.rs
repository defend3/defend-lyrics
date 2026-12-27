//! defend's colors: the cover's main hue at a fixed lightness, so text always reads.
//! The same recipe as defend's settings panel (coverTint.ts and settings-panel.css).
pub type Rgb = [f32; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub field: Rgb,
    pub deep: Rgb,
    pub ink: Rgb,
    pub muted: Rgb,
    pub cta: Rgb,
    pub cta_ink: Rgb,
}

fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn ab(p: &[u8]) -> (f32, f32) {
    let [r, g, b] = [p[0], p[1], p[2]].map(|v| linear(v as f32 / 255.0));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s)
}

/// The cover's main hue in turns, and how strongly to use it: 0 for a gray cover, up to 1.
fn tint(rgb: &[u8]) -> (f32, f32) {
    const BINS: usize = 24;
    let mut bins = [(0f32, 0f32, 0f32); BINS];
    let mut n = 0f32;
    // Every 16th pixel is plenty for a main color
    for p in rgb.chunks_exact(3).step_by(16) {
        let (a, b) = ab(p);
        let w = a * a + b * b;
        let turn = (b.atan2(a) / std::f32::consts::TAU + 1.0).fract();
        let bin = &mut bins[((turn * BINS as f32) as usize).min(BINS - 1)];
        (bin.0, bin.1, bin.2) = (bin.0 + w, bin.1 + a * w, bin.2 + b * w);
        n += 1.0;
    }
    let around = |i: usize| [(i + BINS - 1) % BINS, i, (i + 1) % BINS].iter().fold((0.0, 0.0, 0.0), |s, k| (s.0 + bins[*k].0, s.1 + bins[*k].1, s.2 + bins[*k].2));
    let top = (0..BINS).max_by(|a, b| around(*a).0.total_cmp(&around(*b).0)).unwrap_or(0);
    let (w, a, b) = around(top);
    ((b.atan2(a) / std::f32::consts::TAU + 1.0).fract(), ((w / n.max(1.0)).sqrt() / 0.055).min(1.0))
}

fn oklch(l: f32, c: f32, turn: f32) -> Rgb {
    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
    let (a, b) = (c * cos, c * sin);
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_,
        -0.004_196_086 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
    .map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

impl Theme {
    fn new(hue: f32, strength: f32) -> Self {
        let c = |l, c: f32| oklch(l, c * strength, hue);
        Self { field: c(0.3, 0.095), deep: c(0.235, 0.08), ink: c(0.87, 0.08), muted: c(0.775, 0.058), cta: c(0.955, 0.022), cta_ink: c(0.25, 0.09) }
    }

    pub fn of(cover: &[u8]) -> Self {
        let (hue, strength) = tint(cover);
        Self::new(hue, strength)
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(280.0 / 360.0, 0.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_covers_hue() {
        let green = Theme::of(&[30, 160, 60].repeat(4096));
        assert!(green.field[1] > green.field[0] && green.ink[1] > green.ink[2]);
        let gray = Theme::of(&[120, 120, 120].repeat(4096));
        assert!((gray.ink[0] - gray.ink[2]).abs() < 0.02);
    }
}
