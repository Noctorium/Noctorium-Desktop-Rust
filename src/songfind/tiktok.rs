//! A TikTok link's song, as Noctorium-Base's `TikTok` finds it: TikTok's own name for the sound when it is a song,
//! else Shazam on the sound itself, else the sound kept as a download under the video's caption. The page is read
//! as a browser reads it; TikTok changes its pages often, and one that cannot be read is said plainly.

use crate::domain::{Artist, ProviderType, Track};
use crate::downloads::{safe_name, Downloaded};
use crate::ytdlp::YtDlp;
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";
/// The playlist TikTok links' songs go into, in every Noctorium.
pub const FROM_TIKTOK: &str = "From TikTok";

#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub video_url: String,
    pub caption: String,
    pub title: String,
    pub author: String,
    pub original: bool,
    pub audio_url: Option<String>,
    pub id: String,
    pub cover_url: Option<String>,
    pub duration_ms: Option<i64>,
}

/// What a link came to: a song to play from its service, or the sound itself, kept.
pub enum Outcome {
    Song(Track),
    Kept(Downloaded),
}

/// The TikTok video link in `text`, if there is one.
pub fn find_link(text: &str) -> Option<String> {
    let link = regex::Regex::new(r"(?i)https?://(?:(?:www|m)\.)?(?:tiktok\.com/@[\w.-]+/(?:video|photo)/\d+|tiktok\.com/t/\w+|(?:vm|vt)\.tiktok\.com/\w+)\S*").unwrap();
    link.find(text).map(|m| m.as_str().trim_end_matches(['.', ',', ')', '"', '\'']).to_string())
}

/// The sound in a video page, or None when the page has none to give.
pub fn read(html: &str, video_url: &str) -> Option<Sound> {
    let start = html.find("<script id=\"__UNIVERSAL_DATA_FOR_REHYDRATION__\"")?;
    let body = &html[start..];
    let body = &body[body.find('>')? + 1..];
    let root: Value = serde_json::from_str(&body[..body.find("</script>")?]).ok()?;
    let item = &root["__DEFAULT_SCOPE__"]["webapp.video-detail"]["itemInfo"]["itemStruct"];
    let music = &item["music"];
    let title = music["title"].as_str().map(str::trim).filter(|t| !t.is_empty())?.to_string();
    let original = music["original"].as_bool() == Some(true) || title.to_lowercase().starts_with("original sound");
    Some(Sound {
        video_url: video_url.to_string(),
        caption: item["desc"].as_str().unwrap_or_default().to_string(),
        author: music["authorName"].as_str().unwrap_or_default().trim().to_string(),
        original,
        audio_url: music["playUrl"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string),
        id: music["id"].as_str().map(str::to_string).or_else(|| music["id"].as_i64().map(|i| i.to_string())).unwrap_or_default(),
        cover_url: music["coverLarge"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string),
        duration_ms: music["duration"].as_i64().filter(|&d| d > 0).map(|d| d * 1000),
        title,
    })
}

pub fn open(link: &str) -> Result<Sound, String> {
    let response = ureq::get(link)
        .set("User-Agent", BROWSER)
        .set("Accept", "text/html")
        .set("Accept-Language", "en-US,en;q=0.9")
        .timeout(Duration::from_secs(15))
        .call()
        .map_err(|e| format!("TikTok could not be reached ({e})."))?;
    // A short link lands on the video's own address, which is what is kept.
    let video_url = response.get_url().split('?').next().unwrap_or(link).to_string();
    let html = response.into_string().map_err(|e| format!("TikTok's page could not be read ({e})."))?;
    read(&html, &video_url).ok_or_else(|| "TikTok's page for that video could not be read: it may be private or removed.".into())
}

/// The name a kept sound starts with: the caption before its hashtags.
pub fn name_for(sound: &Sound) -> String {
    let name: String = sound.caption.split('#').next().unwrap_or_default().trim().chars().take(60).collect();
    if name.is_empty() { format!("TikTok sound {}", sound.id) } else { name }
}

/// `link`'s song, best matched on YouTube Music; or, when nobody knows the sound, the sound kept in `folder`.
pub fn find(link: &str, backend: &YtDlp, mpv: Option<&Path>, folder: Option<&Path>) -> Result<Outcome, String> {
    let sound = open(link)?;
    if !sound.original {
        return best_match(backend, &sound.author, &sound.title);
    }
    let folder = folder.ok_or("There is no folder to keep downloads in.")?;
    let audio = sound.audio_url.as_deref().ok_or("TikTok gives no audio for that sound.")?;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let file = format!("local-tiktok-{}.mp3", safe_name(&sound.id));
    let path = folder.join(&file);
    let mut reader = ureq::get(audio)
        .set("User-Agent", BROWSER)
        .set("Referer", "https://www.tiktok.com/")
        .timeout(Duration::from_secs(30))
        .call()
        .map_err(|e| format!("TikTok's sound could not be downloaded ({e})."))?
        .into_reader();
    let mut out = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    std::io::copy(&mut reader, &mut out).map_err(|e| format!("TikTok's sound could not be saved ({e})."))?;
    drop(out);
    if let Some(Ok(Some(song))) = mpv.and_then(|mpv| decode(mpv, &path).ok()).map(|samples| super::identify(&samples)) {
        let _ = std::fs::remove_file(&path);
        return best_match(backend, &song.artist, &song.title);
    }
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let track = Track {
        provider: ProviderType::Local,
        id: format!("tiktok-{}", sound.id),
        title: name_for(&sound),
        artists: vec![Artist { id: String::new(), name: sound.author.clone(), provider: ProviderType::Local }],
        album: None,
        duration_ms: sound.duration_ms,
        artwork_url: sound.cover_url.clone(),
        source_url: sound.video_url.clone(),
    };
    Ok(Outcome::Kept(Downloaded { track, file, bytes }))
}

fn best_match(backend: &YtDlp, artist: &str, title: &str) -> Result<Outcome, String> {
    let query = format!("{artist} {title}");
    let found = backend.search(ProviderType::YoutubeMusic, query.trim(), 1)?;
    found.into_iter().next().map(Outcome::Song).ok_or_else(|| format!("YouTube Music has no “{title}”."))
}

/// The first twelve seconds of `file` as 16 kHz mono, by mpv, for Shazam.
fn decode(mpv: &Path, file: &Path) -> Result<Vec<i16>, String> {
    let raw = file.with_extension("pcm");
    let mut command = std::process::Command::new(mpv);
    command.args([
        "--no-config",
        "--no-video",
        "--really-quiet",
        &format!("--length={}", super::SECONDS),
        "--audio-samplerate=16000",
        "--audio-channels=mono",
        "--of=s16le",
        "--oac=pcm_s16le",
        &format!("--o={}", raw.display()),
        "--",
    ]);
    command.arg(file);
    crate::ytdlp::hide_console(&mut command);
    let status = command.status().map_err(|e| e.to_string());
    let bytes = std::fs::read(&raw).unwrap_or_default();
    let _ = std::fs::remove_file(&raw);
    status?;
    Ok(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_links() {
        assert_eq!(
            find_link("look https://www.tiktok.com/@a.b/video/123?lang=en."),
            Some("https://www.tiktok.com/@a.b/video/123?lang=en".into())
        );
        assert_eq!(find_link("https://vm.tiktok.com/ZMabc/"), Some("https://vm.tiktok.com/ZMabc/".into()));
        assert_eq!(find_link("https://www.youtube.com/watch?v=x"), None);
    }

    #[test]
    fn reads_a_page() {
        let page = r#"<html><script id="__UNIVERSAL_DATA_FOR_REHYDRATION__" type="application/json">{"__DEFAULT_SCOPE__":{"webapp.video-detail":{"itemInfo":{"itemStruct":{"desc":"my cat #fyp","music":{"id":"77","title":"original sound","authorName":"tiff","original":true,"playUrl":"https://x/a.mp3","duration":12}}}}}}</script></html>"#;
        let sound = read(page, "https://www.tiktok.com/@t/video/1").unwrap();
        assert!(sound.original);
        assert_eq!((sound.id.as_str(), sound.author.as_str(), sound.duration_ms), ("77", "tiff", Some(12_000)));
        assert_eq!(name_for(&sound), "my cat");
        assert!(read("<html>a login page</html>", "").is_none());
    }

    /// NOCTORIUM_TIKTOK=<a video link> reads the real page.
    #[test]
    fn reads_a_real_page() {
        let Ok(link) = std::env::var("NOCTORIUM_TIKTOK") else { return };
        println!("{:?}", open(&link).unwrap());
        // With NOCTORIUM_MPV and NOCTORIUM_YTDLP too: the whole way, to a song or a kept sound.
        let (Ok(mpv), Ok(ytdlp)) = (std::env::var("NOCTORIUM_MPV"), std::env::var("NOCTORIUM_YTDLP")) else { return };
        let folder = std::env::temp_dir().join("noctorium-tiktok-check");
        match find(&link, &YtDlp::new(Some(ytdlp.into())), Some(Path::new(&mpv)), Some(&folder)).unwrap() {
            Outcome::Song(track) => println!("song: {} by {}", track.title, track.artist_line()),
            Outcome::Kept(kept) => println!("kept: {} as {}", kept.track.title, kept.file),
        }
    }
}
