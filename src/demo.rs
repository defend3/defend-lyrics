//! A made-up song, to try the app without Spotify and to draw the preview pictures.
use crate::lyrics::{line_of, sources::Meta, Lyrics, Syllable};
use crate::player::{Art, Now, ART};
use std::time::Instant;

/// `+` joins syllables. Numbers are each syllable's length in tenths of a second.
const WORDS: [(f64, &str, &str); 8] = [
    (1.0, "Neon on the win+dow, rain a+gainst the glass", "3 2 2 2 4 5 2 4 2 9"),
    (5.2, "I count the streets we ne+ver learned to pass", "2 3 2 5 2 2 3 4 2 9"),
    (9.4, "Hold the light", "4 3 18"),
    (12.6, "E+ven when the morn+ing co+mes a+round", "2 3 2 2 3 3 5 9 2 10"),
    (24.0, "Stay a lit+tle lon+ger", "9 2 2 3 6 12"),
    (28.4, "We can let the cit+y sleep with+out a sound", "2 2 3 2 2 2 5 2 4 2 11"),
    (33.4, "Hold the light", "4 3 18"),
    (36.8, "I'll be the one who's sing+ing in the crowd", "3 2 2 4 3 3 3 2 2 11"),
];

pub fn lyrics() -> Lyrics {
    let lines = WORDS.iter().enumerate().filter_map(|(i, (start, text, times))| {
        let mut t = *start;
        let mut times = times.split(' ').map(|n| n.parse::<f64>().unwrap_or(2.0) / 10.0);
        let syllables = text.split(' ').flat_map(|w| {
            let n = w.split('+').count();
            w.split('+').enumerate().map(move |(k, s)| (s, k + 1 < n)).collect::<Vec<_>>()
        });
        let timed = syllables.map(|(s, joined)| {
            let from = t;
            t += times.next().unwrap_or(0.2);
            Syllable { text: s.into(), start: from, end: t, joined, roman: None }
        });
        line_of(timed.collect(), i == 5)
    });
    Lyrics::new(lines.collect(), "defend").expect("a demo song")
}

pub fn now(position: f64) -> Now {
    Now {
        key: "demo".into(),
        song: Meta { title: "Hold the Light".into(), artist: "Demo Song".into(), album: String::new(), duration: 192.0 },
        playing: true,
        position,
        at: Instant::now(),
        shuffle: Some(true),
        repeat: Some(2),
        volume: Some(0.62),
        can_seek: true,
    }
}

pub fn art() -> Art {
    let mut bgra = Vec::with_capacity(ART * ART * 4);
    for i in 0..ART * ART {
        let (x, y) = ((i % ART) as f32 / ART as f32, (i / ART) as f32 / ART as f32);
        let sun = 1.0 - (((x - 0.62).powi(2) + (y - 0.4).powi(2)).sqrt() * 9.0 - 1.6).clamp(0.0, 1.0);
        let wave = ((x * 7.0).sin() * 0.04 + 0.68 - y).signum() * 0.5 + 0.5;
        let c = [0.95 - 0.55 * y, 0.32 + 0.2 * x - 0.25 * y, 0.42 + 0.5 * y];
        let c: [f32; 3] = std::array::from_fn(|k| (c[k] * (0.45 + 0.55 * wave)) * (1.0 - sun * wave) + [1.0, 0.86, 0.6][k] * sun * wave);
        bgra.extend([(c[2] * 255.0) as u8, (c[1] * 255.0) as u8, (c[0] * 255.0) as u8, 255]);
    }
    Art { key: "demo".into(), bgra }
}
