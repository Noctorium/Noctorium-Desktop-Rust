//! Noctorium Rust as a front-end of Noctorium.
//!
//! Noctorium -- the desktop app, which is the engine: the services, the sign-ins, the queue, the player -- opens
//! this from its Settings › Front end and hands it the address of the player's page it serves on this computer,
//! with its key, in `NOCTORIUM_ADDRESS`. The window then plays nothing itself: it says what it wants down the
//! page's own connection, `/api/live`, and shows what Noctorium says back. See FRONTEND-GAPS.md for what is not
//! carried over yet.

use crate::domain::Track;
use serde_json::{json, Value};
use std::net::TcpStream;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::time::Duration;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// What the window says when it was not opened by Noctorium.
pub const NOT_FROM_NOCTORIUM: &str = "Open this front end from Noctorium: Settings › Front end.";

/// Where Noctorium's page is: `given` (NOCTORIUM_ADDRESS), and only one on this computer, the only kind it hands out.
pub fn address(given: Option<String>) -> Result<String, String> {
    let address = given.unwrap_or_default().trim().to_string();
    let ours = ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"].iter().find_map(|p| address.strip_prefix(p));
    let port = ours.map(|rest| rest.split(['/', '?']).next().unwrap_or(""));
    match port {
        Some(port) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => Ok(address),
        _ => Err(NOT_FROM_NOCTORIUM.into()),
    }
}

/// The page's connection, from the address with its key: `http://127.0.0.1:7320/?key=k` → `ws://127.0.0.1:7320/api/live?key=k`.
fn live_address(address: &str) -> Option<String> {
    let mut url = url::Url::parse(address).ok()?;
    url.set_scheme("ws").ok()?;
    url.set_path("/api/live");
    Some(url.to_string())
}

/// What Noctorium said.
#[derive(Debug)]
pub enum News {
    /// One part of its state, by name, as the page gets it: `playback`, `queue`, `likes`...
    Part(String, Value),
    /// Something to show for a moment, and whether it went wrong.
    Notice(String, bool),
    /// The connection went; it is made again until Noctorium is back.
    Lost,
}

/// The connection to Noctorium, kept by a thread of its own.
pub struct Remote {
    commands: Sender<Value>,
}

impl Remote {
    pub fn connect(address: &str, tell: impl Fn(News) + Send + 'static) -> Remote {
        let (commands, receiver) = channel::<Value>();
        let live = live_address(address);
        let _ = std::thread::Builder::new().name("noctorium".into()).spawn(move || {
            let Some(live) = live else { return };
            loop {
                match tungstenite::connect(live.as_str()) {
                    Ok((socket, _)) => {
                        if !keep(socket, &receiver, &tell) {
                            return;
                        }
                        tell(News::Lost);
                    }
                    Err(_) => tell(News::Lost),
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        Remote { commands }
    }

    /// One of the page's commands: `{"type": "toggle"}`, `{"type": "seek", "positionMs": 1000}`...
    pub fn command(&self, command: Value) {
        let _ = self.commands.send(command);
    }
}

/// Reads and writes until the connection goes (true) or the window does (false).
fn keep(mut socket: WebSocket<MaybeTlsStream<TcpStream>>, commands: &Receiver<Value>, tell: &impl Fn(News)) -> bool {
    if let MaybeTlsStream::Plain(stream) = socket.get_ref() {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    }
    let mut id = 0u64;
    loop {
        loop {
            match commands.try_recv() {
                Ok(command) => {
                    id += 1;
                    let text = json!({ "kind": "command", "id": id, "command": command }).to_string();
                    if socket.send(Message::text(text)).is_err() {
                        return true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return false,
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if let Some(news) = news_in(text.as_str()) {
                    tell(news);
                }
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return true,
        }
    }
}

/// What one message from Noctorium says, if it is anything this window shows.
fn news_in(text: &str) -> Option<News> {
    let message: Value = serde_json::from_str(text).ok()?;
    match message["kind"].as_str()? {
        "part" => Some(News::Part(message["name"].as_str()?.to_string(), message["data"].clone())),
        "notice" => Some(News::Notice(message["text"].as_str()?.to_string(), message["tone"].as_str() == Some("bad"))),
        "reply" => message["error"].as_str().map(|e| News::Notice(e.to_string(), true)),
        _ => None,
    }
}

/// A song as the page sends one: the track, with the key and artist line the engine reads it by.
pub fn wire_track(track: &Track) -> Value {
    let mut wire = serde_json::to_value(track).unwrap_or(Value::Null);
    if let Value::Object(fields) = &mut wire {
        fields.insert("key".into(), track.queue_key().into());
        fields.insert("artistLine".into(), track.artist_line().into());
    }
    wire
}

/// A song as Noctorium sends one; none for a service this window does not know.
pub fn track_in(wire: &Value) -> Option<Track> {
    serde_json::from_value(wire.clone()).ok()
}

/// A list of songs as Noctorium sends one, less any from a service this window does not know.
pub fn tracks_in(list: &Value) -> Vec<Track> {
    list.as_array().map(|all| all.iter().filter_map(track_in).collect()).unwrap_or_default()
}

/// A playlist as Noctorium sends one; its songs, when it carries them, as [`tracks_in`] reads them.
pub fn playlist_in(wire: &Value) -> Option<crate::domain::Playlist> {
    let mut fields = wire.as_object()?.clone();
    let tracks = fields.remove("tracks");
    fields.retain(|_, v| !v.is_null());
    let mut playlist: crate::domain::Playlist = serde_json::from_value(Value::Object(fields)).ok()?;
    playlist.tracks = tracks.map(|t| tracks_in(&t)).unwrap_or_default();
    Some(playlist)
}

/// The page's `playback` part, as the window reads its own player's state, and the song it is about.
pub fn playback_in(part: &Value) -> (crate::mpv::PlaybackState, Option<Track>, Option<f32>, bool) {
    use crate::mpv::Status;
    let status = match part["status"].as_str().unwrap_or("") {
        "playing" => Status::Playing,
        "paused" => Status::Paused,
        "loading" | "buffering" => Status::Loading,
        _ => Status::Idle,
    };
    let state = crate::mpv::PlaybackState {
        status,
        position_ms: part["positionMs"].as_i64().unwrap_or(0),
        duration_ms: part["durationMs"].as_i64().unwrap_or(0),
        format: part["format"].as_str().map(str::to_string),
        ..Default::default()
    };
    let volume = part["volume"].as_f64().map(|v| v as f32);
    (state, track_in(&part["track"]), volume, part["muted"].as_bool().unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_address_on_this_computer_is_taken() {
        assert_eq!(address(Some("http://127.0.0.1:7320/?key=k".into())), Ok("http://127.0.0.1:7320/?key=k".into()));
        for bad in [None, Some(""), Some("nonsense"), Some("http://192.168.1.4:7320/"), Some("http://127.0.0.1:80@example.com/"), Some("https://127.0.0.1:7320/")] {
            assert_eq!(address(bad.map(str::to_string)), Err(NOT_FROM_NOCTORIUM.into()), "{bad:?}");
        }
    }

    #[test]
    fn the_connection_is_the_pages_own() {
        assert_eq!(live_address("http://127.0.0.1:7320/?key=abc").as_deref(), Some("ws://127.0.0.1:7320/api/live?key=abc"));
    }

    #[test]
    fn a_song_goes_there_and_back() {
        let wire = json!({
            "key": "YOUTUBE_MUSIC:abc", "provider": "YOUTUBE_MUSIC", "id": "abc", "title": "Song",
            "artists": [{ "id": "a", "name": "Someone", "provider": "YOUTUBE_MUSIC" }], "artistLine": "Someone",
            "durationMs": 1000, "sourceUrl": "https://music.youtube.com/watch?v=abc"
        });
        let track = track_in(&wire).expect("a track");
        assert_eq!(track.title, "Song");
        let back = wire_track(&track);
        assert_eq!(back["key"], json!(track.queue_key()));
        assert_eq!(back["artistLine"], "Someone");
        assert_eq!(back["sourceUrl"], wire["sourceUrl"]);
        assert!(track_in(&json!({ "provider": "SOMEWHERE_NEW", "id": "x" })).is_none());
    }

    #[test]
    fn a_playlist_reads_with_what_it_carries() {
        let song = json!({ "provider": "SOUNDCLOUD", "id": "1", "title": "S", "artists": [], "sourceUrl": "https://soundcloud.com/a/s" });
        let wire = json!({
            "key": "SOUNDCLOUD:p", "id": "p", "title": "Mix", "provider": "SOUNDCLOUD", "ownerName": null, "trackCount": 2,
            "editable": false, "sourceUrl": "https://soundcloud.com/a/sets/mix", "tracks": [song, { "provider": "SOMEWHERE_NEW", "id": "x" }]
        });
        let playlist = playlist_in(&wire).expect("a playlist");
        assert_eq!((playlist.title.as_str(), playlist.track_count, playlist.tracks.len()), ("Mix", Some(2), 1));
        assert!(playlist_in(&json!({ "id": "p", "title": "No tracks", "provider": "YOUTUBE_MUSIC", "tracks": null })).is_some_and(|p| p.tracks.is_empty()));
        assert!(playlist_in(&Value::Null).is_none());
    }

    #[test]
    fn playback_reads_as_the_players_own() {
        let (state, track, volume, muted) = playback_in(&json!({ "status": "playing", "positionMs": 5, "durationMs": 9, "volume": 0.5, "muted": true }));
        assert_eq!(state.status, crate::mpv::Status::Playing);
        assert_eq!((state.position_ms, state.duration_ms, volume, muted, track.is_none()), (5, 9, Some(0.5), true, true));
    }

    /// Against a running Noctorium: `NOCTORIUM_ADDRESS=… cargo test -- --ignored commands_reach_noctorium`. Mutes and
    /// unmutes it, so nothing is heard.
    #[test]
    #[ignore]
    fn commands_reach_noctorium() {
        let address = address(std::env::var("NOCTORIUM_ADDRESS").ok()).expect("NOCTORIUM_ADDRESS");
        let (tell, heard) = channel();
        let remote = Remote::connect(&address, move |news| {
            if let News::Part(name, data) = news {
                if name == "playback" {
                    let _ = tell.send(data["muted"].as_bool());
                }
            }
        });
        let next = || heard.recv_timeout(Duration::from_secs(10)).expect("playback from Noctorium");
        let before = next().expect("muted or not");
        remote.command(json!({ "type": "mute" }));
        while next() == Some(before) {}
        remote.command(json!({ "type": "mute" }));
        while next() != Some(before) {}
    }

    /// As [`commands_reach_noctorium`]: a search there answers with songs this window can show.
    #[test]
    #[ignore]
    fn noctorium_searches() {
        let address = address(std::env::var("NOCTORIUM_ADDRESS").ok()).expect("NOCTORIUM_ADDRESS");
        let (tell, heard) = channel();
        let remote = Remote::connect(&address, move |news| {
            if let News::Part(name, data) = news {
                if name == "search" && data["query"] == "daft punk" && data["loading"] == false {
                    let _ = tell.send(tracks_in(&data["tracks"]).len());
                }
            }
        });
        remote.command(json!({ "type": "search", "query": "daft punk" }));
        let found = heard.recv_timeout(Duration::from_secs(30)).expect("an answer from Noctorium");
        assert!(found > 0, "no songs");
    }

    #[test]
    fn what_noctorium_says_is_read() {
        assert!(matches!(news_in(r#"{"kind":"part","name":"queue","data":{"tracks":[]}}"#), Some(News::Part(n, _)) if n == "queue"));
        assert!(matches!(news_in(r#"{"kind":"reply","id":1,"error":"No track"}"#), Some(News::Notice(_, true))));
        assert!(news_in(r#"{"kind":"reply","id":1}"#).is_none());
    }
}
