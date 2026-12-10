//! The visualiser as it moves on screen, the same on every player: Noctorium-Base's `VisualiserMotion`, ported.
//! Many bars spread smoothly from the ten measured bands, eased up, falling under gravity, a cap held over each.

pub const DEFAULT_BARS: usize = 48;
pub const RISE_PER_SECOND: f32 = 38.0;
pub const GRAVITY: f32 = 7.0;
pub const CAP_HOLD_SECONDS: f32 = 0.45;
pub const CAP_GRAVITY: f32 = 2.2;
/// The treble's lift: 3 dB an octave band of the 60 drawn, as music is that much quieter the higher it goes.
pub const TILT_PER_BAND: f32 = 3.0 / 60.0;

/// The measured `bands` as `count` heights: a Catmull-Rom curve through them, the treble lifted by [`TILT_PER_BAND`].
pub fn spread(bands: &[f32], count: usize) -> Vec<f32> {
    let mut out = vec![0.0; count];
    if bands.is_empty() || count == 0 {
        return out;
    }
    let tilted: Vec<f32> = bands.iter().enumerate().map(|(i, b)| if *b <= 0.0 { 0.0 } else { (b + TILT_PER_BAND * i as f32).clamp(0.0, 1.0) }).collect();
    if tilted.len() == 1 || count == 1 {
        out.fill(tilted.iter().sum::<f32>() / tilted.len() as f32);
        return out;
    }
    let last = tilted.len() - 1;
    let at = |i: isize| tilted[i.clamp(0, last as isize) as usize];
    for (j, value) in out.iter_mut().enumerate() {
        let x = j as f32 * last as f32 / (count - 1) as f32;
        let i = (x.floor() as usize).min(last - 1);
        let t = x - i as f32;
        let i = i as isize;
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let y = 0.5 * (2.0 * p1 + (-p0 + p2) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t * t * t);
        *value = y.clamp(0.0, 1.0);
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Motion {
    pub bars: Vec<f32>,
    pub caps: Vec<f32>,
    falling: Vec<f32>,
    cap_falling: Vec<f32>,
    cap_held: Vec<f32>,
}

impl Motion {
    pub fn new(count: usize) -> Self {
        Motion { bars: vec![0.0; count], caps: vec![0.0; count], falling: vec![0.0; count], cap_falling: vec![0.0; count], cap_held: vec![0.0; count] }
    }

    /// Moves on by `seconds` towards `bands`; without `moving` everything stands where they say.
    pub fn step(&mut self, bands: &[f32], seconds: f32, moving: bool) {
        let wanted = spread(bands, self.bars.len());
        let dt = seconds.clamp(0.0, 0.1);
        let rise = 1.0 - (-RISE_PER_SECOND * dt).exp();
        for (i, &want) in wanted.iter().enumerate() {
            if !moving || want >= self.bars[i] {
                self.falling[i] = 0.0;
                self.bars[i] = if moving { self.bars[i] + (want - self.bars[i]) * rise } else { want };
            } else {
                self.falling[i] += GRAVITY * dt;
                self.bars[i] = (self.bars[i] - self.falling[i] * dt).max(want);
            }
            if !moving || self.bars[i] >= self.caps[i] {
                self.caps[i] = self.bars[i];
                self.cap_held[i] = 0.0;
                self.cap_falling[i] = 0.0;
            } else if self.cap_held[i] < CAP_HOLD_SECONDS {
                self.cap_held[i] += dt;
            } else {
                self.cap_falling[i] += CAP_GRAVITY * dt;
                self.caps[i] = (self.caps[i] - self.cap_falling[i] * dt).max(self.bars[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_through_each_band() {
        let bands = [0.8, 0.6, 0.4, 0.2, 0.5, 0.5, 0.5, 0.5, 0.5, 0.0];
        let bars = spread(&bands, 10);
        assert!((bars[0] - 0.8).abs() < 1e-3);
        assert!((bars[1] - (0.6 + TILT_PER_BAND)).abs() < 1e-3);
        assert!(bars[9].abs() < 1e-5);
        assert!(spread(&bands, 48).iter().all(|b| (0.0..=1.0).contains(b)));
    }

    #[test]
    fn eases_up_falls_under_gravity_and_holds_caps() {
        let mut motion = Motion::new(4);
        let loud = [0.9; 10];
        motion.step(&loud, 1.0 / 60.0, true);
        assert!(motion.bars[0] > 0.3 && motion.bars[0] < 0.9);
        for _ in 0..30 {
            motion.step(&loud, 1.0 / 60.0, true);
        }
        assert!((motion.bars[0] - 0.9).abs() < 0.01);
        motion.step(&[], 1.0 / 60.0, true);
        let first = 0.9 - motion.bars[0];
        motion.step(&[], 1.0 / 60.0, true);
        assert!(0.9 - motion.bars[0] > first * 2.0);
        assert!(motion.caps[0] > 0.89);
    }
}