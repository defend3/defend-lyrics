//! The Bloom style's timing: how words lift, held letters swell and the list follows the song.
//! The numbers are defend's (from Spicy Lyrics, AGPL-3.0).

/// How far a sung word rises, in em.
pub const LIFT: f32 = 0.0588;
/// The width of the soft edge between sung and not sung, in em.
pub const EDGE: f32 = 0.882;

/// 0 to 1: how far a word has risen `t` seconds after it was sung. A stiff, barely springy rise.
pub fn lift(t: f64) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    let (w, z) = (5.0f64, 0.93f64);
    let decay = (-z * w * t).exp();
    let wd = w * (1.0 - z * z).sqrt();
    (1.0 - decay * ((wd * t).cos() + (z * w / wd) * (wd * t).sin())) as f32
}

fn ease(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 0 to 1: how swollen a letter of a held word is. Letters set off one after another at the pace
/// they are sung, then ease back. A word held for one second only glows; at two it is full size.
pub fn swell(letter_start: f64, word: f64, t: f64) -> f32 {
    let phase = word.min(3.0);
    let x = t - letter_start;
    if x <= 0.0 || x >= phase * 2.0 {
        return 0.0;
    }
    (if x < phase * 0.6 { ease(x / (phase * 0.6)) } else { 1.0 - ease((x - phase * 0.6) / (phase * 1.4)) }) as f32
}

/// How much bigger a swollen letter gets, for a word held this long.
pub fn swell_scale(word: f64) -> f32 {
    0.14 * ((word - 1.0).clamp(0.0, 1.0) as f32)
}

/// A CSS cubic-bezier.
fn curve(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let at = |a: f32, b: f32, t: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..18 {
        let mid = (lo + hi) / 2.0;
        if at(x1, x2, mid) < x { lo = mid } else { hi = mid }
    }
    at(y1, y2, (lo + hi) / 2.0)
}

/// How visible each of the three dots is `t` seconds into a break that lasts `total`, and how big they
/// all are. Like Bloom's in Spicy Lyrics: they fade in one after another, light up in turn, and breathe.
/// To leave they swell, then shrink away.
pub fn dots(t: f32, total: f32) -> ([f32; 3], f32) {
    const GROW: f32 = 0.75;
    const SHRINK: f32 = 0.25;
    const DEEP: f32 = 0.2;
    let leave = (total - GROW - SHRINK).max(0.0);
    let share = (leave + GROW) / 3.0;
    let fill = |x: f32| curve(0.0, 0.25, 1.0, 0.58, x.clamp(0.0, 1.0));
    let breath = |t: f32| {
        // Whole breaths of four seconds or more
        let n = (leave / 4.0).floor();
        if n < 1.0 {
            return 1.0;
        }
        let x = (t.clamp(0.0, leave) / (leave / n)).fract();
        let ease = |x| curve(0.5, 0.02, 0.42, 0.98, x);
        1.0 + DEEP * if x < 0.5 { ease(x * 2.0) } else { 1.0 - ease(x * 2.0 - 1.0) }
    };
    let gone = curve(0.25, 0.0, 1.0, 0.2, ((t - leave - GROW) / SHRINK).clamp(0.0, 1.0));
    let each = std::array::from_fn(|k| {
        let from = k as f32 * share;
        let lit = if k < 2 {
            fill((t - from) / share)
        } else {
            // The last one finishes while they swell
            let room = (leave - from).max(0.001);
            let reached = (room / share).min(1.0);
            if t < leave { reached * fill((t - from) / room) } else { reached + (1.0 - reached) * ((t - leave) / GROW).min(1.0) }
        };
        let come = ((t - k as f32 * 0.05) / 0.75).clamp(0.0, 1.0).powi(2);
        (0.18 + 0.76 * lit) * come * (1.0 - gone)
    });
    let size = if t < leave {
        breath(t)
    } else if gone > 0.0 {
        1.0 + DEEP - (0.5 + DEEP) * gone
    } else {
        let from = breath(leave);
        from + (1.0 + DEEP - from) * curve(0.25, 0.1, 0.25, 1.0, ((t - leave) / GROW).min(1.0))
    };
    (each, size)
}

/// One row of the list. It springs home without overshooting, a moment after the row above it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Row {
    pub y: f32,
    speed: f32,
    goal: f32,
    next: f32,
    wait: f32,
}

impl Row {
    pub fn at(y: f32) -> Self {
        Self { y, goal: y, next: y, ..Default::default() }
    }

    /// `below`: how many rows under the active one it is. Those above leave at once.
    pub fn send(&mut self, to: f32, below: usize) {
        if (self.next - to).abs() > 0.01 {
            self.next = to;
            self.wait = (0..below.min(12)).map(|i| 0.042 * 0.9f32.powi(i as i32)).sum();
        }
    }

    /// How far it still has to move.
    pub fn to_go(&self) -> f32 {
        self.next - self.y
    }

    pub fn step(&mut self, dt: f32) -> bool {
        self.wait -= dt;
        if self.wait <= 0.0 {
            self.goal = self.next;
        }
        let w = std::f32::consts::TAU * 2.1;
        let (q, o) = ((-w * dt).exp(), self.y - self.goal);
        let k = self.speed + w * o;
        self.y = (o + k * dt) * q + self.goal;
        self.speed = (self.speed - w * k * dt) * q;
        if (self.y - self.goal).abs() < 0.2 && self.speed.abs() < 4.0 {
            self.y = self.goal;
            self.speed = 0.0;
        }
        self.y != self.goal || self.next != self.goal
    }
}

/// Moves a value toward another by the same share each second.
pub fn follow(v: &mut f32, to: f32, rate: f32, dt: f32) -> bool {
    *v += (to - *v) * (1.0 - (-rate * dt).exp());
    if (*v - to).abs() < 0.002 {
        *v = to;
    }
    *v != to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_rise_and_stay_up() {
        assert_eq!(lift(-1.0), 0.0);
        assert!(lift(0.1) < lift(0.4) && (lift(5.0) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn letters_swell_in_turn_and_settle() {
        assert!(swell(0.0, 2.0, 0.6) > swell(0.5, 2.0, 0.6));
        assert_eq!((swell(0.0, 2.0, 5.0), swell_scale(1.0)), (0.0, 0.0));
    }

    #[test]
    fn rows_ripple_and_arrive() {
        let (mut a, mut b) = (Row::at(100.0), Row::at(200.0));
        a.send(0.0, 0);
        b.send(100.0, 3);
        a.step(0.05);
        b.step(0.05);
        assert!(100.0 - a.y > 200.0 - b.y);
        for _ in 0..200 {
            a.step(0.016);
            b.step(0.016);
        }
        assert_eq!((a.y, b.y), (0.0, 100.0));
    }

    #[test]
    fn dots_light_up_in_turn_and_leave() {
        assert_eq!(dots(0.0, 12.0).0, [0.0; 3]);
        let (a, _) = dots(5.0, 12.0);
        assert!(a[0] > 0.9 && a[1] > 0.2 && a[1] < 0.9 && (a[2] - 0.18).abs() < 0.01, "{a:?}");
        let (a, size) = dots(11.74, 12.0);
        assert!(a.iter().all(|a| *a > 0.9) && size > 1.19, "{a:?} {size}");
        assert!(dots(12.0, 12.0).0.iter().all(|a| *a < 0.01));
        // Nothing jumps, however short the break
        for total in [1.5f32, 2.2, 5.0, 9.0, 40.0] {
            let mut last = dots(0.0, total);
            for i in 1..=(total * 60.0) as i32 {
                let now = dots(i as f32 / 60.0, total);
                assert!((now.1 - last.1).abs() < 0.3 && now.0.iter().zip(&last.0).all(|(a, b)| (a - b).abs() < 0.5), "{total} {i}");
                last = now;
            }
        }
    }
}
