//! The moving background: the cover, blurred and slowly warped by noise.
//! A port of Kawarp's shaders to the CPU (github.com/better-lyrics/kawarp, MIT, © 2026 Better Lyrics),
//! with the settings defend gives it and the filter defend puts over it, so both look the same.
//! The picture is all soft shapes, so a small one stretched to size loses nothing.

/// Kawarp blurs at this size.
const COVER: usize = 128;
pub const W: usize = 80;
pub const H: usize = 80;
/// One fewer than Kawarp does by itself, as on defend's lyrics page.
const PASSES: usize = 7;
const FADE: f32 = 0.5;
/// How fast it flows while music plays, and while it's paused.
const SPEED: (f32, f32) = (1.44, 0.1);

type Cover = Vec<[f32; 3]>;

pub struct Kawarp {
    from: Cover,
    to: Cover,
    blend: f32,
    time: f32,
    speed: f32,
}

/// Reads between pixels the way a graphics card does.
fn sample(c: &Cover, u: f32, v: f32) -> [f32; 3] {
    let edge = (COVER - 1) as f32;
    let (x, y) = ((u * COVER as f32 - 0.5).clamp(0.0, edge), (v * COVER as f32 - 0.5).clamp(0.0, edge));
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(COVER - 1), (y0 + 1).min(COVER - 1));
    let (fx, fy) = (x.fract(), y.fract());
    std::array::from_fn(|i| {
        let top = c[y0 * COVER + x0][i] * (1.0 - fx) + c[y0 * COVER + x1][i] * fx;
        let low = c[y1 * COVER + x0][i] * (1.0 - fx) + c[y1 * COVER + x1][i] * fx;
        top * (1.0 - fy) + low * fy
    })
}

/// A cover shrunk and blurred. `rgb` is `size` by `size` pixels of red, green, blue.
fn blurred(rgb: &[u8], size: usize) -> Cover {
    let n = (size / COVER).max(1);
    let mut c: Cover = (0..COVER * COVER)
        .map(|i| {
            let (x0, y0) = (i % COVER * size / COVER, i / COVER * size / COVER);
            let mut sum = [0f32; 3];
            for (x, y) in (0..n * n).map(|k| (x0 + k % n, y0 + k / n)) {
                (0..3).for_each(|k| sum[k] += rgb[(y * size + x) * 3 + k] as f32);
            }
            sum.map(|s| s / (n * n) as f32 / 255.0)
        })
        .collect();
    for pass in 0..PASSES {
        let o = (pass as f32 + 0.5) / COVER as f32;
        c = (0..COVER * COVER)
            .map(|i| {
                let (u, v) = (((i % COVER) as f32 + 0.5) / COVER as f32, ((i / COVER) as f32 + 0.5) / COVER as f32);
                let s = [sample(&c, u - o, v - o), sample(&c, u + o, v - o), sample(&c, u - o, v + o), sample(&c, u + o, v + o)];
                std::array::from_fn(|k| s.iter().map(|p| p[k]).sum::<f32>() / 4.0)
            })
            .collect();
    }
    c
}

fn permute(x: f32) -> f32 {
    ((x * 34.0 + 1.0) * x).rem_euclid(289.0)
}

/// Simplex noise by Ashima Arts and Stefan Gustavson (MIT), as in Kawarp's warp shader.
fn noise(x: f32, y: f32) -> f32 {
    const C: [f32; 4] = [0.211_324_87, 0.366_025_4, -0.577_350_26, 0.024_390_243];
    let s = (x + y) * C[1];
    let (ix, iy) = ((x + s).floor(), (y + s).floor());
    let t = (ix + iy) * C[0];
    let (x0, y0) = (x - ix + t, y - iy + t);
    let (i1x, i1y) = if x0 > y0 { (1.0, 0.0) } else { (0.0, 1.0) };
    let p = [(x0, y0), (x0 + C[0] - i1x, y0 + C[0] - i1y), (x0 + C[2], y0 + C[2])];
    let (ix, iy) = (ix.rem_euclid(289.0), iy.rem_euclid(289.0));
    let corners = [(0.0, 0.0), (i1x, i1y), (1.0, 1.0)];
    let mut sum = 0.0;
    for k in 0..3 {
        let h = permute(permute(iy + corners[k].1) + ix + corners[k].0);
        let g = 2.0 * (h * C[3]).fract() - 1.0;
        let hh = g.abs() - 0.5;
        let a0 = g - (g + 0.5).floor();
        let mut m = (0.5 - (p[k].0 * p[k].0 + p[k].1 * p[k].1)).max(0.0);
        m *= m;
        m *= m;
        m *= 1.792_842_9 - 0.853_734_73 * (a0 * a0 + hh * hh);
        sum += m * (a0 * p[k].0 + hh * p[k].1);
    }
    130.0 * sum
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Default for Kawarp {
    fn default() -> Self {
        let dark = vec![[0.11, 0.11, 0.13]; COVER * COVER];
        Self { from: dark.clone(), to: dark, blend: 1.0, time: 40.0, speed: SPEED.0 }
    }
}

impl Kawarp {
    pub fn set_cover(&mut self, rgb: &[u8], size: usize) {
        let k = self.blend;
        self.from = self.from.iter().zip(&self.to).map(|(a, b)| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)).collect();
        self.to = blurred(rgb, size);
        self.blend = 0.0;
    }

    /// Moves the picture on. It drifts slowly while the music is paused.
    pub fn advance(&mut self, dt: f32, playing: bool, speed: f32) {
        let to = if playing { SPEED.0 } else { SPEED.1 };
        self.speed += (to - self.speed) * (1.0 - (-3.0 * dt).exp());
        self.time += dt * self.speed * speed;
        self.blend = (self.blend + dt / FADE).min(1.0);
    }

    pub fn moving(&self) -> bool {
        self.blend < 1.0
    }

    /// `W` by `H` pixels, blue green red alpha.
    /// Returns how bright it is, 0 to 1.
    pub fn draw(&self, out: &mut Vec<u8>, saturation: f32, brightness: f32) -> f32 {
        let mut light = 0.0;
        out.clear();
        let t = self.time * 0.05;
        for i in 0..W * H {
            // Kawarp shows the cover upside down
            let (u, v) = (((i % W) as f32 + 0.5) / W as f32, 1.0 - ((i / W) as f32 + 0.5) / H as f32);
            let (cx, cy) = (u - 0.5, v - 0.5);
            let from_middle = cx * cx + cy * cy;
            let weight = 1.0 - smoothstep(0.0, 0.7, from_middle.sqrt());
            let n1 = noise(u * 0.35 + t, v * 0.35 + t * 0.7);
            let n2 = noise(u * 0.35 - t * 0.8 + 50.0, v * 0.35 + t * 0.5 + 50.0);
            let n3 = noise(u * 0.9 + t * 1.2 + 100.0, v * 0.9 - t);
            let n4 = noise(u * 0.9 - t, v * 0.9 + t * 1.1 + 100.0);
            let wu = (u + (n1 * 0.65 + n3 * 0.35) * weight).clamp(0.0, 1.0);
            let wv = (v + (n2 * 0.65 + n4 * 0.35) * weight).clamp(0.0, 1.0);
            let b = sample(&self.to, wu, wv);
            let c = if self.blend < 1.0 {
                let a = sample(&self.from, wu, wv);
                std::array::from_fn(|k| a[k] + (b[k] - a[k]) * self.blend)
            } else {
                b
            };
            // Kawarp's own vignette and saturation
            let c = c.map(|v| v * (1.0 - from_middle * 0.3));
            let gray = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
            let c = c.map(|v| (gray + (v - gray) * 1.5).clamp(0.0, 1.0));
            // Then defend's filter: saturate(2.5) brightness(0.65)
            let gray = 0.213 * c[0] + 0.715 * c[1] + 0.072 * c[2];
            let px = c.map(|v| ((gray + (v - gray) * 2.5 * saturation).clamp(0.0, 1.0) * (0.65 * brightness).min(1.0) * 255.0).round() as u8);
            light += 0.213 * px[0] as f32 + 0.715 * px[1] as f32 + 0.072 * px[2] as f32;
            out.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
        light / (W * H) as f32 / 255.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_stays_in_range_and_varies() {
        let v: Vec<f32> = (0..4000).map(|i| noise(i as f32 * 0.137, i as f32 * -0.071)).collect();
        assert!(v.iter().all(|n| n.abs() <= 1.05));
        assert!(v.iter().any(|n| *n > 0.5) && v.iter().any(|n| *n < -0.5));
    }

    #[test]
    fn takes_on_the_cover_and_moves() {
        let mut k = Kawarp::default();
        k.set_cover(&[200, 40, 20].repeat(64 * 64), 64);
        (0..60).for_each(|_| k.advance(0.02, true, 1.0));
        let mut px = Vec::new();
        k.draw(&mut px, 1.0, 1.0);
        let mid = &px[(H / 2 * W + W / 2) * 4..][..4];
        assert!(mid[2] > mid[1] * 2 && mid[2] > mid[0] * 2, "{mid:?}");
        let mut half = vec![0u8; 64 * 64 * 3];
        half[..64 * 32 * 3].fill(255);
        k.set_cover(&half, 64);
        k.advance(2.0, true, 1.0);
        k.draw(&mut px, 1.0, 1.0);
        let before = px.clone();
        k.advance(3.0, true, 1.0);
        k.draw(&mut px, 1.0, 1.0);
        assert_ne!(before, px);
    }

    /// Draws a cover at a set time, to compare with the real thing: COVER=in.rgb OUT=out.rgb AT=12
    #[test]
    #[ignore]
    fn compare() {
        let var = |k| std::env::var(k).unwrap();
        let mut k = Kawarp::default();
        k.set_cover(&std::fs::read(var("COVER")).unwrap(), 256);
        (k.blend, k.time) = (1.0, var("AT").parse().unwrap());
        let mut px = Vec::new();
        k.draw(&mut px, 1.0, 1.0);
        std::fs::write(var("OUT"), px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect::<Vec<_>>()).unwrap();
    }
}
