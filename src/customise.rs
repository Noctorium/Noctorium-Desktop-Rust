//! 0.56's ways to make Noctorium one's own, as Noctorium-Base's `MoreCustomisation`, `Motion` and `UiSounds` have
//! them: the moving background, density, the seasons, the sidebar and the buttons' sounds. Saved under the Kotlin
//! names, and worked out the same way, so a moment of the moving background or a click sounds alike on every player.

use crate::looks::{choice, Choice};
use serde::{Deserialize, Serialize};

choice!(
    /// Something moving behind the pages.
    PageMotion {
        #[default]
        None => ("Still", "Nothing moves behind the pages, as it has always been."),
        Aurora => ("Aurora", "Slow curtains of light in the theme's colours."),
        Drift => ("Drift", "Soft colours from the cover, drifting."),
        Rain => ("Rain", "Rain running down the window."),
        Snow => ("Snow", "Snow falling slowly."),
        Stars => ("Stars", "A sky of stars, twinkling."),
    }
);

choice!(
    /// How close together rows and cards sit.
    LayoutDensity {
        Compact => ("Compact", "More on the screen, closer together."),
        #[default]
        Comfortable => ("Comfortable", "As it has always been."),
        Spacious => ("Spacious", "Room to breathe, and bigger covers."),
    }
);

impl LayoutDensity {
    /// Row height, spacing and cover size, each as a part of how they have always been.
    pub fn scales(self) -> (f32, f32, f32) {
        match self {
            LayoutDensity::Compact => (0.78, 0.6, 0.85),
            LayoutDensity::Comfortable => (1.0, 1.0, 1.0),
            LayoutDensity::Spacious => (1.2, 1.45, 1.15),
        }
    }
    pub fn row(self, px: f32) -> f32 {
        (px * self.scales().0).round()
    }
    pub fn space(self, px: f32) -> f32 {
        (px * self.scales().1).round()
    }
    pub fn cover(self, px: f32) -> f32 {
        (px * self.scales().2).round()
    }
}

choice!(
    /// The buttons' sounds.
    UiSoundPack {
        #[default]
        None => ("None", "Quiet, as it has always been."),
        Soft => ("Soft", "Gentle taps and chimes."),
        Retro => ("Retro", "Eight-bit blips, like an old console."),
        Typewriter => ("Typewriter", "Keys and a bell."),
    }
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiSoundsLook {
    pub pack: UiSoundPack,
    pub volume: u32,
    pub startup: bool,
}

impl Default for UiSoundsLook {
    fn default() -> Self {
        UiSoundsLook { pack: UiSoundPack::None, volume: 50, startup: false }
    }
}

// --- The seasons ---

/// A time of year with a theme of its own: its first and last days, its moving background and its colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Season {
    pub name: &'static str,
    pub from: (u32, u32),
    pub to: (u32, u32),
    pub motion: PageMotion,
    pub colours: crate::theme::Colours,
}

const fn colours(background: u32, panel: u32, card: u32, text: u32, subtext: u32, accent: u32, light: bool) -> crate::theme::Colours {
    crate::theme::Colours { background, panel, card, text, subtext, accent, light }
}

pub const SEASONS: [Season; 4] = [
    Season { name: "Winter", from: (12, 1), to: (1, 6), motion: PageMotion::Snow, colours: colours(0x07101C, 0x0B1624, 0x142236, 0xF0F6FF, 0xB4C4D8, 0x9FD8FF, false) },
    Season { name: "Spring", from: (4, 1), to: (4, 30), motion: PageMotion::Drift, colours: colours(0xF4FAF2, 0xFFFFFF, 0xE3F0DF, 0x1C2A1E, 0x55685A, 0x2F7D45, true) },
    Season { name: "Summer", from: (7, 1), to: (8, 31), motion: PageMotion::Drift, colours: colours(0x140C06, 0x1C1209, 0x2A1B0E, 0xFFF3E2, 0xDCC0A0, 0xFFB347, false) },
    Season { name: "Halloween", from: (10, 20), to: (10, 31), motion: PageMotion::Stars, colours: colours(0x0A0610, 0x110A18, 0x1E1228, 0xFFF1E6, 0xC9B4C8, 0xFF7A1A, false) },
];

/// The season the day (month, day) is in, the ends included.
pub fn season_for(month: u32, day: u32) -> Option<&'static Season> {
    let today = month * 100 + day;
    SEASONS.iter().find(|s| {
        let (from, to) = (s.from.0 * 100 + s.from.1, s.to.0 * 100 + s.to.1);
        if from <= to { today >= from && today <= to } else { today >= from || today <= to }
    })
}

/// Today's month and day, in the computer's own time zone.
pub fn today() -> (u32, u32) {
    use chrono::Datelike;
    let now = chrono::Local::now();
    (now.month(), now.day())
}

/// "6 January", the last day of [season].
pub fn season_until(season: &Season) -> String {
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    format!("{} {}", season.to.1, MONTHS[(season.to.0 - 1) as usize])
}

// --- The moving background ---

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoteKind {
    Glow,
    Dot,
    Streak,
}

/// One shape: x and y from 0 to 1 across and down the page, radius and length as parts of its shorter side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mote {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub alpha: f32,
    /// 0xRRGGBB; the alpha is [alpha].
    pub colour: u32,
    pub kind: MoteKind,
    pub length: f32,
}

fn wrap(v: f64) -> f32 {
    (v - v.floor()) as f32
}

/// Five numbers from 0 to 1 for shape [i], the same every time for a seed: Base's splitmix.
fn rand(seed: i64, i: i64) -> [f64; 5] {
    let mut s = (seed.wrapping_mul(0x9E3779B97F4A7C15u64 as i64)) ^ (i.wrapping_mul(0xBF58476D1CE4E5B9u64 as i64)) ^ 0x5DEECE66D;
    let mut out = [0.0; 5];
    for r in &mut out {
        s ^= ((s as u64) >> 30) as i64;
        s = s.wrapping_mul(-0x40a7b892e31b1a47);
        s ^= ((s as u64) >> 27) as i64;
        s = s.wrapping_mul(-0x6b2fb644ecceee15);
        s ^= ((s as u64) >> 31) as i64;
        *r = ((s as u64) >> 11) as f64 / (1u64 << 53) as f64;
    }
    out
}

/// The shapes of [motion] at [time_ms], as Base's `Motion.motes`; [beat] from 0 to 1 swells them a little.
pub fn motes(motion: PageMotion, time_ms: u64, seed: i64, beat: f32, accent: u32, base: u32) -> Vec<Mote> {
    use std::f64::consts::PI;
    let t = time_ms as f64 / 1000.0;
    let swell = 1.0 + beat.clamp(0.0, 1.0) * 0.35;
    let swell_f = swell as f64;
    let mote = |x: f32, y: f32, radius: f32, alpha: f32, colour: u32, kind: MoteKind, length: f32| Mote { x, y, radius, alpha: alpha.clamp(0.0, 1.0), colour, kind, length };
    match motion {
        PageMotion::None => vec![],
        PageMotion::Aurora => (0..5)
            .map(|i| {
                let r = rand(seed, i);
                mote(
                    wrap(r[0] + t * 0.012 * (1.0 + r[1])),
                    (0.15 + 0.25 * r[2] + 0.08 * (t * 0.2 + r[3] * 2.0 * PI).sin()) as f32,
                    ((0.35 + 0.25 * r[4]) * swell_f) as f32,
                    (0.18 + 0.12 * (0.5 + 0.5 * (t * 0.3 + i as f64).sin())) as f32 * swell.min(1.2),
                    if i % 2 == 0 { accent } else { base },
                    MoteKind::Glow,
                    0.0,
                )
            })
            .collect(),
        PageMotion::Drift => (0..4)
            .map(|i| {
                let r = rand(seed, i);
                mote(
                    (0.5 + 0.4 * (t * 0.05 * (1.0 + r[0]) + r[1] * 2.0 * PI).sin()) as f32,
                    (0.5 + 0.4 * (t * 0.04 * (1.0 + r[2]) + r[3] * 2.0 * PI).sin()) as f32,
                    ((0.45 + 0.2 * r[4]) * swell_f) as f32,
                    0.22,
                    if i % 2 == 0 { base } else { accent },
                    MoteKind::Glow,
                    0.0,
                )
            })
            .collect(),
        PageMotion::Rain => (0..70)
            .map(|i| {
                let r = rand(seed, i);
                let speed = 0.55 + 0.45 * r[1];
                mote(wrap(r[0] - t * 0.02), wrap(r[2] + t * speed), 0.0015, (0.18 + 0.2 * r[3]) as f32 * swell.min(1.2), 0xB8C7E0, MoteKind::Streak, (0.03 + 0.03 * r[4]) as f32)
            })
            .collect(),
        PageMotion::Snow => (0..80)
            .map(|i| {
                let r = rand(seed, i);
                mote(
                    wrap(r[0] + 0.02 * (t * (0.4 + r[1]) + r[3] * 2.0 * PI).sin()),
                    wrap(r[2] + t * (0.025 + 0.035 * r[1])),
                    ((0.002 + 0.004 * r[4]) * swell_f) as f32,
                    (0.45 + 0.4 * r[3]) as f32,
                    0xFFFFFF,
                    MoteKind::Dot,
                    0.0,
                )
            })
            .collect(),
        PageMotion::Stars => (0..90)
            .map(|i| {
                let r = rand(seed, i);
                mote(
                    r[0] as f32,
                    r[2] as f32,
                    ((0.001 + 0.003 * r[4]) * swell_f) as f32,
                    (0.25 + 0.65 * (0.5 + 0.5 * (t * (0.6 + 1.6 * r[1]) + r[3] * 2.0 * PI).sin())) as f32,
                    if i % 9 == 0 { accent } else { 0xFFFFFF },
                    MoteKind::Dot,
                    0.0,
                )
            })
            .collect(),
    }
}

// --- The buttons' sounds ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiSound {
    Click,
    Toggle,
    Like,
    Queue,
    Error,
    Startup,
}

pub const SAMPLE_RATE: u32 = 44_100;

#[derive(Clone, Copy)]
enum Wave {
    Sine,
    Square,
    Noise,
}

#[derive(Clone, Copy)]
struct Note {
    hz: f64,
    ms: u32,
    at_ms: u32,
    level: f64,
    wave: Wave,
    decay: f64,
}

const fn note(hz: f64, ms: u32, at_ms: u32, level: f64, wave: Wave, decay: f64) -> Note {
    Note { hz, ms, at_ms, level, wave, decay }
}

fn notes(pack: UiSoundPack, sound: UiSound) -> Vec<Note> {
    use UiSound::*;
    use Wave::*;
    match pack {
        UiSoundPack::None => vec![],
        UiSoundPack::Soft => match sound {
            Click => vec![note(1320.0, 45, 0, 0.3, Sine, 6.0)],
            Toggle => vec![note(880.0, 60, 0, 0.3, Sine, 8.0), note(1175.0, 70, 40, 0.25, Sine, 8.0)],
            Like => vec![note(1047.0, 120, 0, 0.3, Sine, 8.0), note(1319.0, 160, 70, 0.3, Sine, 8.0), note(1568.0, 220, 140, 0.25, Sine, 8.0)],
            Queue => vec![note(784.0, 90, 0, 0.3, Sine, 8.0), note(1047.0, 120, 60, 0.25, Sine, 8.0)],
            Error => vec![note(392.0, 140, 0, 0.35, Sine, 8.0), note(330.0, 180, 110, 0.35, Sine, 8.0)],
            Startup => vec![note(523.0, 400, 0, 0.25, Sine, 4.0), note(659.0, 400, 120, 0.25, Sine, 4.0), note(784.0, 600, 240, 0.25, Sine, 4.0)],
        },
        UiSoundPack::Retro => match sound {
            Click => vec![note(1760.0, 30, 0, 0.2, Square, 3.0)],
            Toggle => vec![note(988.0, 40, 0, 0.2, Square, 2.0), note(1319.0, 50, 40, 0.2, Square, 2.0)],
            Like => [988.0, 1319.0, 1760.0, 2637.0].iter().enumerate().map(|(i, hz)| note(*hz, 60, i as u32 * 50, 0.18, Square, 2.0)).collect(),
            Queue => vec![note(660.0, 50, 0, 0.2, Square, 2.0), note(990.0, 70, 50, 0.2, Square, 2.0)],
            Error => vec![note(196.0, 200, 0, 0.22, Square, 2.0)],
            Startup => [523.0, 659.0, 784.0, 1047.0].iter().enumerate().map(|(i, hz)| note(*hz, 110, i as u32 * 90, 0.18, Square, 1.5)).collect(),
        },
        UiSoundPack::Typewriter => match sound {
            Click => vec![note(0.0, 25, 0, 0.35, Noise, 10.0), note(180.0, 25, 0, 0.3, Sine, 10.0)],
            Toggle => vec![note(0.0, 25, 0, 0.35, Noise, 10.0), note(0.0, 30, 60, 0.3, Noise, 10.0)],
            Like | Startup => vec![note(0.0, 25, 0, 0.3, Noise, 10.0), note(2093.0, 500, 40, 0.3, Sine, 5.0)],
            Queue => vec![note(0.0, 60, 0, 0.3, Noise, 4.0), note(220.0, 60, 0, 0.2, Sine, 6.0)],
            Error => vec![note(0.0, 25, 0, 0.35, Noise, 10.0), note(0.0, 25, 70, 0.35, Noise, 10.0), note(0.0, 25, 140, 0.35, Noise, 10.0)],
        },
    }
}

/// [sound] in [pack]: mono at [SAMPLE_RATE], each sample from -1 to 1, as Base's `UiSounds.clip`.
pub fn sound_clip(pack: UiSoundPack, sound: UiSound) -> Vec<f32> {
    let notes = notes(pack, sound);
    let Some(length) = notes.iter().map(|n| (n.at_ms + n.ms) * SAMPLE_RATE / 1000).max() else { return vec![] };
    let mut out = vec![0f32; length as usize];
    let mut noise: i64 = 0x2545F491;
    let rate = SAMPLE_RATE as f64;
    for n in notes {
        let start = (n.at_ms * SAMPLE_RATE / 1000) as usize;
        let count = (n.ms * SAMPLE_RATE / 1000) as usize;
        for i in 0..count {
            let t = i as f64 / rate;
            let phase = (n.hz * t) % 1.0;
            let wave = match n.wave {
                Wave::Sine => (2.0 * std::f64::consts::PI * phase).sin(),
                Wave::Square => if phase < 0.5 { 0.6 } else { -0.6 },
                Wave::Noise => {
                    noise ^= noise << 13;
                    noise ^= ((noise as u64) >> 7) as i64;
                    noise ^= noise << 17;
                    (noise & 0xFFFF) as f64 / 32768.0 - 1.0
                }
            };
            // A 2 ms rise keeps it from clicking, then the fade.
            let envelope = (i as f64 / (rate * 0.002)).min(1.0) * (-n.decay * t / (n.ms as f64 / 1000.0)).exp();
            out[start + i] += (wave * envelope * n.level) as f32;
        }
    }
    let peak = out.iter().fold(0f32, |m, s| m.max(s.abs()));
    if peak > 0.95 {
        out.iter_mut().for_each(|s| *s *= 0.95 / peak);
    }
    out
}

/// Plays [sound] in [look]'s pack at its volume, on a thread of its own, on the computer's own speakers; nothing
/// where there are none.
pub fn play(look: UiSoundsLook, sound: UiSound) {
    if look.pack == UiSoundPack::None || look.volume == 0 {
        return;
    }
    std::thread::spawn(move || {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let clip = sound_clip(look.pack, sound);
        let gain = look.volume.min(100) as f32 / 100.0;
        let Some(device) = cpal::default_host().default_output_device() else { return };
        let Ok(config) = device.default_output_config() else { return };
        let channels = config.channels() as usize;
        let rate = config.sample_rate() as f32;
        // Played at the card's own rate by stepping through the clip at the ratio of the two.
        let step = SAMPLE_RATE as f32 / rate;
        let length = clip.len();
        let mut at = 0f32;
        let stream = device.build_output_stream(
            config.config(),
            move |data: &mut [f32], _| {
                for frame in data.chunks_mut(channels) {
                    let sample = clip.get(at as usize).copied().unwrap_or(0.0) * gain;
                    frame.iter_mut().for_each(|s| *s = sample);
                    at += step;
                }
            },
            |_| {},
            None,
        );
        let Ok(stream) = stream else { return };
        if stream.play().is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(length as u64 * 1000 / SAMPLE_RATE as u64 + 80));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seasons_start_and_end_on_their_days_over_the_turn_of_the_year_too() {
        assert_eq!(season_for(12, 1).map(|s| s.name), Some("Winter"));
        assert_eq!(season_for(1, 6).map(|s| s.name), Some("Winter"));
        assert_eq!(season_for(1, 7), None);
        assert_eq!(season_for(10, 20).map(|s| s.name), Some("Halloween"));
        assert_eq!(season_for(10, 19), None);
        assert_eq!(season_until(season_for(12, 5).unwrap()), "6 January");
    }

    #[test]
    fn the_moving_background_is_the_same_for_the_same_moment_and_stays_on_the_page() {
        assert!(motes(PageMotion::None, 1000, 0, 0.0, 0, 0).is_empty());
        for &motion in &PageMotion::ALL[1..] {
            let now = motes(motion, 123_456, 7, 1.0, 0x8B5CF6, 0x1E1B4B);
            assert_eq!(now, motes(motion, 123_456, 7, 1.0, 0x8B5CF6, 0x1E1B4B));
            assert!(!now.is_empty());
            assert!(now.iter().all(|m| (0.0..=1.0).contains(&m.x) && (0.0..=1.0).contains(&m.y) && m.alpha <= 1.0));
        }
    }

    #[test]
    fn each_shape_s_numbers_are_fractions() {
        let r = rand(0, 0);
        assert!(r.iter().all(|v| (0.0..1.0).contains(v)));
        assert_ne!(r[0], r[1]);
    }

    #[test]
    fn button_sounds_are_short_never_clip_and_are_silent_for_none() {
        let all = [UiSound::Click, UiSound::Toggle, UiSound::Like, UiSound::Queue, UiSound::Error, UiSound::Startup];
        for &pack in UiSoundPack::ALL {
            for sound in all {
                let clip = sound_clip(pack, sound);
                if pack == UiSoundPack::None {
                    assert!(clip.is_empty());
                    continue;
                }
                let peak = clip.iter().fold(0f32, |m, s| m.max(s.abs()));
                assert!(!clip.is_empty() && clip.len() < SAMPLE_RATE as usize * 2);
                assert!(peak <= 1.0 && peak > 0.05, "{pack:?} {sound:?} {peak}");
            }
        }
    }

    #[test]
    fn density_scales_from_comfortable() {
        assert_eq!(LayoutDensity::Comfortable.row(52.0), 52.0);
        assert!(LayoutDensity::Compact.row(52.0) < 52.0 && LayoutDensity::Spacious.cover(100.0) > 100.0);
    }
}
