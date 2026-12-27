//! What was playing when, so a clip Hindsight saves can get lyrics that match it.
use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
struct Mark {
    wall: f64,
    song: String,
    position: f64,
    playing: bool,
}

/// The last quarter of an hour of listening.
#[derive(Default, Clone)]
pub struct History(VecDeque<Mark>);

pub const LONGEST: f64 = 180.0;

impl History {
    pub fn note(&mut self, wall: f64, song: &str, position: f64, playing: bool) {
        self.0.push_back(Mark { wall, song: song.into(), position, playing });
        while self.0.front().is_some_and(|m| wall - m.wall > 900.0) {
            self.0.pop_front();
        }
    }

    /// The song and where it was at a moment, unless nothing was playing.
    pub fn at(&self, wall: f64) -> Option<(&str, f64)> {
        let i = self.0.partition_point(|m| m.wall <= wall).checked_sub(1)?;
        let m = &self.0[i];
        (m.playing && wall - m.wall < 3.0).then(|| (m.song.as_str(), m.position + wall - m.wall))
    }
}

/// The length of an MP4 in seconds, from its movie header.
pub fn mp4_length(path: &Path) -> Option<f64> {
    let mut f = std::fs::File::open(path).ok()?;
    let end = f.metadata().ok()?.len();
    boxes(&mut f, 0, end)
}

fn boxes(f: &mut std::fs::File, mut at: u64, end: u64) -> Option<f64> {
    while at + 8 <= end {
        let mut h = [0u8; 16];
        f.seek(SeekFrom::Start(at)).ok()?;
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = u32::from_be_bytes(h[..4].try_into().ok()?) as u64;
        let mut head = 8;
        if size == 1 {
            f.read_exact(&mut h[8..]).ok()?;
            size = u64::from_be_bytes(h[8..].try_into().ok()?);
            head = 16;
        }
        if size == 0 {
            size = end - at;
        }
        match &h[4..8] {
            b"moov" => return boxes(f, at + head, (at + size).min(end)),
            b"mvhd" => {
                let mut b = [0u8; 32];
                f.read_exact(&mut b).ok()?;
                let int = |r: std::ops::Range<usize>| b[r].iter().fold(0u64, |n, x| n << 8 | *x as u64);
                let (scale, length) = if b[0] == 1 { (int(20..24), int(24..32)) } else { (int(12..16), int(16..20)) };
                return (scale > 0).then(|| length as f64 / scale as f64);
            }
            _ => {}
        }
        at += size.max(8);
    }
    None
}

/// When to draw a new picture: steadily while something is sung, never more than Hindsight takes.
pub const MOST_FRAMES: usize = 580;

pub fn frame_rate(length: f64) -> f64 {
    (MOST_FRAMES as f64 / length.max(1.0)).min(15.0)
}

/// Moving pictures: one that repeats is kept once and shown longer. Each is compressed as it comes,
/// since a whole clip's worth wouldn't fit in memory otherwise.
pub struct Reel {
    frames: Vec<(Vec<u8>, u32)>,
    last: Vec<u8>,
    /// Nothing was ever drawn.
    pub blank: bool,
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[&[u8]]) {
    out.extend((body.iter().map(|b| b.len()).sum::<usize>() as u32).to_be_bytes());
    let from = out.len();
    out.extend(kind);
    body.iter().for_each(|b| out.extend(*b));
    let mut crc = !0u32;
    for b in &out[from..] {
        crc ^= *b as u32;
        for _ in 0..8 {
            crc = if crc & 1 == 1 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    out.extend((!crc).to_be_bytes());
}

impl Reel {
    pub fn new() -> Self {
        Self { frames: Vec::new(), last: Vec::new(), blank: true }
    }

    pub fn push(&mut self, rgba: Vec<u8>, (w, h): (u32, u32), ms: u32) -> anyhow::Result<()> {
        if let Some(f) = self.frames.last_mut().filter(|_| self.last == rgba) {
            f.1 += ms;
            return Ok(());
        }
        self.blank &= rgba.chunks_exact(4).all(|p| p[3] == 0);
        let mut file = Vec::new();
        let mut e = png::Encoder::new(&mut file, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.set_compression(png::Compression::Balanced);
        e.write_header()?.write_image_data(&rgba)?;
        // Only the compressed pixels are kept; save() wraps them again
        let (mut data, mut at) = (Vec::new(), 8);
        while at + 12 <= file.len() {
            let n = u32::from_be_bytes(file[at..at + 4].try_into()?) as usize;
            if &file[at + 4..at + 8] == b"IDAT" {
                data.extend(&file[at + 8..at + 8 + n]);
            }
            at += n + 12;
        }
        self.frames.push((data, ms));
        self.last = rgba;
        Ok(())
    }

    /// An animated PNG with transparency, which Hindsight's editor takes as a moving picture.
    pub fn save(&self, path: &Path, (w, h): (u32, u32)) -> anyhow::Result<()> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let int = u32::to_be_bytes;
        chunk(&mut out, b"IHDR", &[&int(w), &int(h), &[8, 6, 0, 0, 0]]);
        chunk(&mut out, b"acTL", &[&int(self.frames.len() as u32), &int(0)]);
        let mut n = 0u32;
        for (i, (data, ms)) in self.frames.iter().enumerate() {
            chunk(&mut out, b"fcTL", &[&int(n), &int(w), &int(h), &int(0), &int(0), &(*ms).min(65_000).to_be_bytes()[2..], &1000u16.to_be_bytes(), &[0, 0]]);
            n += 1;
            if i == 0 {
                chunk(&mut out, b"IDAT", &[data]);
            } else {
                chunk(&mut out, b"fdAT", &[&int(n), data]);
                n += 1;
            }
        }
        chunk(&mut out, b"IEND", &[]);
        let part = path.with_extension("part");
        std::fs::write(&part, out)?;
        std::fs::rename(part, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_what_was_playing() {
        let mut h = History::default();
        h.note(100.0, "a", 30.0, true);
        h.note(100.5, "a", 30.5, true);
        h.note(101.0, "b", 0.0, true);
        h.note(102.0, "b", 1.0, false);
        assert!(h.at(100.7).is_some_and(|(s, p)| s == "a" && (p - 30.7).abs() < 1e-6));
        assert_eq!(h.at(101.5), Some(("b", 0.5)));
        assert_eq!((h.at(102.5), h.at(99.0)), (None, None));
    }

    #[test]
    fn reads_the_length_of_an_mp4() {
        let mut moov = vec![];
        let mut mvhd = vec![1u8, 0, 0, 0];
        mvhd.extend([0u8; 16]);
        mvhd.extend(1000u32.to_be_bytes());
        mvhd.extend(30_500u64.to_be_bytes());
        moov.extend((8 + mvhd.len() as u32).to_be_bytes());
        moov.extend(b"mvhd");
        moov.extend(&mvhd);
        let mut file = vec![0, 0, 0, 12];
        file.extend(b"ftypisom");
        file.extend((8 + moov.len() as u32).to_be_bytes());
        file.extend(b"moov");
        file.extend(&moov);
        let p = std::env::temp_dir().join("defend-length.mp4");
        std::fs::write(&p, file).unwrap();
        assert_eq!(mp4_length(&p), Some(30.5));
    }

    #[test]
    fn a_reel_keeps_repeats_once() {
        let mut r = Reel::new();
        (0..3).for_each(|_| r.push(vec![1, 2, 3, 255], (1, 1), 100).unwrap());
        r.push(vec![9, 9, 9, 255], (1, 1), 100).unwrap();
        let p = std::env::temp_dir().join("defend-reel.png");
        r.save(&p, (1, 1)).unwrap();
        let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&p).unwrap())).read_info().unwrap();
        assert_eq!(d.info().animation_control().unwrap().num_frames, 2);
        let mut buf = [0; 4];
        d.next_frame(&mut buf).unwrap();
        assert_eq!((d.info().frame_control().unwrap().delay_num, buf), (300, [1, 2, 3, 255]));
        d.next_frame(&mut buf).unwrap();
        assert_eq!((d.info().frame_control().unwrap().delay_num, buf), (100, [9, 9, 9, 255]));
    }
}
