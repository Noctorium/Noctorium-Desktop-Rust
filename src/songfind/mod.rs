//! Song Find: twelve seconds of the microphone, Shazam's fingerprint of it, and Shazam asked which song it is,
//! as Noctorium Song Find does (the algorithm SongRec worked out, GPL-3.0). Only the fingerprint leaves the
//! computer, never the sound; Shazam's endpoint is not an official service, so it may change without warning.

pub mod signature;
pub mod tiktok;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde_json::{json, Value};
use signature::{Generator, SAMPLE_RATE};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SECONDS: u64 = 12;

/// What Shazam said the song is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundSong {
    pub title: String,
    pub artist: String,
}

/// The microphone for [SECONDS], as 16 kHz mono.
pub fn record_microphone() -> Result<Vec<i16>, String> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or("There is no microphone. Plug one in, or allow Noctorium to use it.")?;
    let supported = device.default_input_config().map_err(|e| explain(e.to_string()))?;
    let (rate, channels) = (supported.sample_rate(), supported.channels() as usize);
    let gathered: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    macro_rules! stream_of {
        ($t:ty) => {{
            let gathered = gathered.clone();
            device.build_input_stream::<$t, _, _>(
                supported.config(),
                move |data: &[$t], _| {
                    let mut out = gathered.lock().unwrap();
                    for frame in data.chunks(channels) {
                        out.push(frame.iter().map(|&s| <f32 as cpal::FromSample<$t>>::from_sample_(s)).sum::<f32>() / channels as f32);
                    }
                },
                |_| {},
                Some(Duration::from_secs(5)),
            )
        }};
    }
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => stream_of!(f32),
        cpal::SampleFormat::I16 => stream_of!(i16),
        cpal::SampleFormat::I32 => stream_of!(i32),
        cpal::SampleFormat::U16 => stream_of!(u16),
        other => return Err(format!("The microphone gives sound as {other}, which is not read here.")),
    }
    .map_err(|e| explain(e.to_string()))?;
    stream.play().map_err(|e| explain(e.to_string()))?;
    std::thread::sleep(Duration::from_secs(SECONDS));
    drop(stream);
    let samples = std::mem::take(&mut *gathered.lock().unwrap());
    Ok(to_16k(&samples, rate))
}

fn explain(why: String) -> String {
    let lower = why.to_lowercase();
    if lower.contains("permission") || lower.contains("denied") || lower.contains("access") {
        format!("Noctorium may not use the microphone ({why}). Allow it in the system's privacy settings, then try again.")
    } else {
        format!("The microphone could not be recorded ({why}).")
    }
}

/// Mono samples at `rate` as 16 kHz: each output sample the mean of the input samples it covers, which is
/// low-pass enough for a fingerprint that only looks below 5.5 kHz.
pub fn to_16k(samples: &[f32], rate: u32) -> Vec<i16> {
    let step = rate as f64 / SAMPLE_RATE as f64;
    let count = (samples.len() as f64 / step) as usize;
    (0..count)
        .map(|i| {
            let from = (i as f64 * step) as usize;
            let to = (((i + 1) as f64 * step) as usize).clamp(from + 1, samples.len());
            let mean = samples[from..to].iter().sum::<f32>() / (to - from) as f32;
            (mean.clamp(-1.0, 1.0) * 32767.0) as i16
        })
        .collect()
}

/// Shazam asked about `samples`: the song, None when it does not know it, or why it could not be asked.
pub fn identify(samples: &[i16]) -> Result<Option<FoundSong>, String> {
    let signature = Generator::of(samples);
    if signature.peak_count() == 0 {
        return Ok(None);
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let id = || uuid::Uuid::new_v4().to_string().to_uppercase();
    let url = format!("https://amp.shazam.com/discovery/v5/en/US/android/-/tag/{}/{}", id(), id());
    let reply: Value = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build()
        .post(&url)
        .query("sync", "true")
        .query("webv3", "true")
        .query("sampling", "true")
        .query("connected", "")
        .query("shazamapiversion", "v3")
        .query("sharehub", "true")
        .query("video", "v3")
        .set("User-Agent", "Dalvik/2.1.0 (Linux; U; Android 10; Pixel 3 Build/QQ3A.200805.001)")
        .set("Content-Language", "en_US")
        .send_json(json!({
            "geolocation": {"altitude": 300, "latitude": 45, "longitude": 2},
            "signature": {"samplems": signature.milliseconds(), "timestamp": now, "uri": signature.uri()},
            "timestamp": now,
            "timezone": "Europe/Paris",
        }))
        .map_err(|e| format!("Shazam could not be reached ({e})"))?
        .into_json()
        .map_err(|e| format!("Shazam's answer could not be read ({e})"))?;
    Ok(read(&reply))
}

/// The song in Shazam's answer, if it found one.
pub fn read(reply: &Value) -> Option<FoundSong> {
    let matched = reply["matches"].as_array().is_some_and(|m| !m.is_empty());
    let title = reply["track"]["title"].as_str().map(str::trim).filter(|t| !t.is_empty())?;
    matched.then(|| FoundSong { title: title.to_string(), artist: reply["track"]["subtitle"].as_str().unwrap_or_default().trim().to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_has_no_fingerprint_and_a_moving_chord_has_one() {
        assert_eq!(Generator::of(&vec![0; 16_000 * 5]).peak_count(), 0);
        let notes = [440.0f32, 659.25, 1174.66, 2349.3, 4186.0];
        let tune: Vec<i16> = (0..16_000 * 6)
            .map(|i| {
                let t = i as f32 / 16_000.0;
                let step = (t * 4.0) as usize;
                let v: f32 = notes.iter().enumerate().filter(|(n, _)| !(step + n).is_multiple_of(3)).map(|(_, f)| (std::f32::consts::TAU * f * t).sin() / 5.0).sum();
                (v * 20_000.0) as i16
            })
            .collect();
        let signature = Generator::of(&tune);
        assert!(signature.peak_count() > 20);
        let bytes = signature.encode();
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 0xcafe2580);
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), crc32fast::hash(&bytes[8..]));
    }

    #[test]
    fn reads_a_match_and_nothing_without_one() {
        let found = read(&json!({"matches": [{"id": "1"}], "track": {"title": "Midnight City", "subtitle": "M83"}}));
        assert_eq!(found, Some(FoundSong { title: "Midnight City".into(), artist: "M83".into() }));
        assert_eq!(read(&json!({"matches": [], "track": {"title": "x"}})), None);
    }

    #[test]
    fn forty_eight_kilohertz_comes_down_to_sixteen() {
        let out = to_16k(&vec![0.5; 48_000], 48_000);
        assert_eq!(out.len(), 16_000);
        assert_eq!(out[10], 16383);
    }

    /// NOCTORIUM_SONGFIND_CLIP=<16 kHz mono 16-bit raw file> asks the real Shazam.
    #[test]
    fn recognises_a_real_recording() {
        let Ok(path) = std::env::var("NOCTORIUM_SONGFIND_CLIP") else { return };
        let bytes = std::fs::read(path).unwrap();
        let samples: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        let song = identify(&samples).unwrap();
        println!("{song:?}");
        assert!(song.is_some());
    }
}
