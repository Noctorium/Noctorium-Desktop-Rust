//! How loud each song measured, for "Even out loudness": as Base's `SongLevels`. A song kept in the song cache is
//! measured once with mpv's ebur128 filter (about a second), and from then on plays at -14 LUFS through a plain gain
//! instead of `loudnorm` working it out as it goes. Kept beside the song cache as `song-levels.json`, by the cache
//! file's name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const TARGET_LUFS: f64 = -14.0;
const MOST_DOWN_DB: f64 = -12.0;
const MOST_UP_DB: f64 = 6.0;
/// Room left above the loudest sample when a song is brought up, so nothing clips.
const HEADROOM_DB: f64 = -1.0;

/// One measurement written at a time, so two never lose each other's.
static WRITING: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub lufs: f64,
    pub peak_db: f64,
}

/// The gain that brings `level` to [`TARGET_LUFS`], in dB.
pub fn gain_db(level: Level) -> f64 {
    let wanted = (TARGET_LUFS - level.lufs).clamp(MOST_DOWN_DB, MOST_UP_DB);
    if wanted > 0.0 { wanted.min((HEADROOM_DB - level.peak_db).max(0.0)) } else { wanted }
}

/// The store beside a song cache folder.
pub fn store_for(cache_folder: &Path) -> Option<PathBuf> {
    cache_folder.parent().map(|p| p.join("song-levels.json"))
}

fn load(store: &Path) -> HashMap<String, [f64; 2]> {
    std::fs::read_to_string(store).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// The level measured for the kept song named `stem`, if it has been.
pub fn level(store: &Path, stem: &str) -> Option<Level> {
    load(store).get(stem).map(|[lufs, peak_db]| Level { lufs: *lufs, peak_db: *peak_db })
}

/// The level FFmpeg's ebur128 filter reports at its end, from mpv's log.
pub fn from_ebur128(log: &str) -> Option<Level> {
    let summary = &log[log.rfind("Integrated loudness:")?..];
    let value = |label: &str| -> Option<f64> {
        let after = &summary[summary.find(label)? + label.len()..];
        after.split_whitespace().next()?.parse().ok()
    };
    Some(Level { lufs: value("I:")?, peak_db: value("Peak:").unwrap_or(0.0) })
}

/// Measures the kept song at `song` with `mpv`, and remembers its level under the file's name. Blocks for about a
/// second a song: call it off the window's thread.
pub fn measure(mpv: &Path, song: &Path) {
    let (Some(store), Some(stem)) = (song.parent().and_then(store_for), song.file_stem().map(|s| s.to_string_lossy().into_owned())) else { return };
    let log = std::env::temp_dir().join(format!("noctorium-level-{}-{stem}.log", std::process::id()));
    let mut command = std::process::Command::new(mpv);
    command
        .args(["--no-config", "--no-video", "--ao=null", "--ao-null-untimed", "--terminal=no", "--af=lavfi=[ebur128=peak=true]"])
        // The log file is always verbose, which is where ebur128's summary is said.
        .arg(format!("--log-file={}", log.display()))
        .arg("--")
        .arg(song)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let Ok(mut child) = command.spawn() else { return };
    // A broken file is not to leave an mpv running for ever.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while matches!(child.try_wait(), Ok(None)) {
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // Lossy: song tags in the log are not always valid UTF-8, and only the numbers are wanted.
    let measured = std::fs::read(&log).ok().and_then(|bytes| from_ebur128(&String::from_utf8_lossy(&bytes)));
    let _ = std::fs::remove_file(&log);
    let Some(level) = measured.filter(|l| l.lufs.is_finite() && l.lufs > -70.0) else { return };
    let _writing = WRITING.lock().unwrap();
    let mut all = load(&store);
    all.insert(stem, [level.lufs, level.peak_db]);
    if let Ok(text) = serde_json::to_string(&all) {
        let _ = std::fs::write(&store, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_brought_to_the_target_and_never_clipped() {
        assert_eq!(gain_db(Level { lufs: -8.0, peak_db: 0.0 }), -6.0);
        assert_eq!(gain_db(Level { lufs: -30.0, peak_db: -20.0 }), 6.0, "at most six up");
        assert_eq!(gain_db(Level { lufs: -18.0, peak_db: -2.0 }), 1.0, "no further up than its loudest sample allows");
        assert_eq!(gain_db(Level { lufs: -18.0, peak_db: 0.5 }), 0.0);
        assert_eq!(gain_db(Level { lufs: 0.0, peak_db: 0.0 }), -12.0, "at most twelve down");
    }

    #[test]
    fn the_summary_is_read_from_mpvs_log() {
        let log = "[ffmpeg] Summary:\n[ffmpeg]   Integrated loudness:\n[ffmpeg]     I:         -33.8 LUFS\n[ffmpeg]     Threshold: -43.8 LUFS\n[ffmpeg]   True peak:\n[ffmpeg]     Peak:      -29.5 dBFS\n";
        assert_eq!(from_ebur128(log), Some(Level { lufs: -33.8, peak_db: -29.5 }));
        assert_eq!(from_ebur128("nothing measured"), None);
    }
}
