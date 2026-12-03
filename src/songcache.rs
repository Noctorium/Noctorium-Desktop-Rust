//! Songs kept on the disk once mpv has the whole of each, so the next play of one starts at once and needs no network.
//! As Base's `SongCache`: a file a song named by its service and id, last played as its modified time, and the songs
//! played longest ago deleted first once the folder is over its size. Never a station or a downloaded file.

use crate::domain::Track;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const DEFAULT_MB: u64 = 1024;
/// The sizes Settings offers, in megabytes.
pub const SIZES_MB: [u64; 5] = [256, 512, 1024, 2048, 4096];
const MB: u64 = 1024 * 1024;
/// Matroska takes every codec the services send, so mpv writes the song as it came, nothing re-encoded.
const EXTENSION: &str = "mka";
const PART: &str = ".part";
/// Less than this is not a song but a failed save.
const MIN_BYTES: u64 = 16 * 1024;

#[derive(Clone, Debug)]
pub struct SongCache {
    folder: Option<PathBuf>,
    pub on: bool,
    pub max_bytes: u64,
}

impl SongCache {
    pub fn new(folder: Option<PathBuf>) -> SongCache {
        SongCache { folder, on: true, max_bytes: DEFAULT_MB * MB }
    }

    pub fn set(&mut self, on: bool, mb: u64) {
        self.on = on;
        self.max_bytes = mb * MB;
    }

    fn keeps(track: &Track) -> bool {
        !track.provider.is_radio() && track.source_url.starts_with("http")
    }

    fn stem(track: &Track) -> String {
        let id: String = track.id.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).take(80).collect();
        format!("{}-{id}", track.provider.key_name())
    }

    /// The kept file for `track`, marked as just played; None when there is none or the cache is off.
    pub fn file_for(&self, track: &Track) -> Option<PathBuf> {
        if !self.on || !Self::keeps(track) {
            return None;
        }
        let path = self.folder.as_ref()?.join(format!("{}.{EXTENSION}", Self::stem(track)));
        if !path.is_file() {
            return None;
        }
        let _ = std::fs::File::options().append(true).open(&path).and_then(|f| f.set_modified(SystemTime::now()));
        Some(path)
    }

    /// Where mpv writes the song first, and where it goes once whole.
    pub fn target_for(&self, track: &Track) -> Option<(PathBuf, PathBuf)> {
        if !self.on || !Self::keeps(track) {
            return None;
        }
        let folder = self.folder.as_ref()?;
        std::fs::create_dir_all(folder).ok()?;
        let stem = Self::stem(track);
        Some((folder.join(format!("{stem}{PART}.{EXTENSION}")), folder.join(format!("{stem}.{EXTENSION}"))))
    }

    /// Deletes the songs played longest ago until the rest fit.
    pub fn trim(&self) {
        let mut kept: Vec<(PathBuf, u64, SystemTime)> = self
            .files()
            .into_iter()
            .filter_map(|p| {
                let meta = std::fs::metadata(&p).ok()?;
                Some((p, meta.len(), meta.modified().ok()?))
            })
            .collect();
        kept.sort_by_key(|(_, _, played)| *played);
        let mut total: u64 = kept.iter().map(|(_, size, _)| size).sum();
        for (path, size, _) in kept {
            if total <= self.max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= size;
            }
        }
    }

    pub fn bytes(&self) -> u64 {
        self.files().iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum()
    }

    pub fn clear(&self) {
        for path in self.listing() {
            let _ = std::fs::remove_file(path);
        }
    }

    fn listing(&self) -> Vec<PathBuf> {
        let Some(folder) = self.folder.as_ref() else { return vec![] };
        std::fs::read_dir(folder)
            .map(|entries| entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file()).collect())
            .unwrap_or_default()
    }

    fn files(&self) -> Vec<PathBuf> {
        self.listing().into_iter().filter(|p| !p.to_string_lossy().contains(PART)).collect()
    }
}

/// Moves a finished save into place, or drops it when it is too small to be the song.
pub fn finish(part: &Path, whole: &Path) -> bool {
    let size = std::fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    if size < MIN_BYTES {
        let _ = std::fs::remove_file(part);
        return false;
    }
    std::fs::rename(part, whole).is_ok()
}

/// "1.2 GB", "340 MB": how much the cache takes, for Settings.
pub fn describe(bytes: u64) -> String {
    if bytes >= 1024 * MB {
        format!("{:.1} GB", bytes as f64 / (1024 * MB) as f64)
    } else {
        format!("{} MB", bytes / MB)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ProviderType;

    fn song(id: &str) -> Track {
        Track {
            provider: ProviderType::YoutubeMusic,
            id: id.into(),
            title: id.into(),
            artists: vec![],
            album: None,
            duration_ms: None,
            artwork_url: None,
            source_url: format!("https://music.youtube.com/watch?v={id}"),
        }
    }

    fn keep(cache: &SongCache, id: &str, kb: usize, played_secs_ago: u64) -> Track {
        let track = song(id);
        let (part, whole) = cache.target_for(&track).unwrap();
        std::fs::write(&part, vec![0u8; kb * 1024]).unwrap();
        assert!(finish(&part, &whole));
        let when = SystemTime::now() - std::time::Duration::from_secs(played_secs_ago);
        std::fs::File::options().append(true).open(&whole).unwrap().set_modified(when).unwrap();
        cache.trim();
        track
    }

    #[test]
    fn the_songs_played_longest_ago_make_room() {
        let folder = std::env::temp_dir().join(format!("noctorium-song-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut cache = SongCache::new(Some(folder.clone()));
        cache.max_bytes = 200 * 1024;
        let old = keep(&cache, "old", 100, 300);
        let middle = keep(&cache, "middle", 100, 200);
        let new = keep(&cache, "new", 100, 100);
        assert!(cache.file_for(&old).is_none());
        assert!(cache.file_for(&middle).is_some());
        assert!(cache.file_for(&new).is_some());
        assert_eq!(cache.bytes(), 200 * 1024);
        cache.clear();
        assert_eq!(cache.bytes(), 0);
        cache.on = false;
        assert!(cache.target_for(&new).is_none());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_failed_save_is_not_kept() {
        let folder = std::env::temp_dir().join(format!("noctorium-song-cache-small-{}", std::process::id()));
        let cache = SongCache::new(Some(folder.clone()));
        let (part, whole) = cache.target_for(&song("x")).unwrap();
        std::fs::write(&part, b"tiny").unwrap();
        assert!(!finish(&part, &whole));
        assert!(!part.exists() && !whole.exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
