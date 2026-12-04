//! Listen Together: a room with other people, hearing the same song at the same moment.
//!
//! The rules are Noctorium-Base's `TogetherManager`: a room says where its song was and when, by the server's clock,
//! and each player works out the rest and is put there when it has drifted further than anybody would hear. [`Sync`]
//! decides, with no player and no clock of its own; [`Rooms`] hears from the server and tells it things.

use crate::domain::{Artist, ProviderType, Track};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, ErrorKind};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The page where a party's guests add songs: what its QR code says.
pub fn party_link(code: &str) -> String {
    format!("{}/party/{code}", listen_url())
}

/// Where rooms are, or `NOCTORIUM_LISTEN_URL` while one is being made.
pub fn listen_url() -> String {
    std::env::var("NOCTORIUM_LISTEN_URL")
        .ok()
        .map(|u| u.trim().trim_end_matches('/').to_string())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "https://listen.noctorium.xyz".into())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSong {
    pub provider: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub duration_ms: Option<i64>,
    #[serde(default)]
    pub artwork: Option<String>,
    pub url: String,
    #[serde(default)]
    pub item: String,
    #[serde(default)]
    pub by: String,
}

impl RoomSong {
    /// The song to play, or none for one from a service this Noctorium does not know.
    pub fn track(&self) -> Option<Track> {
        let provider = match self.provider.as_str() {
            "YOUTUBE_MUSIC" => ProviderType::YoutubeMusic,
            "YOUTUBE_VIDEO" => ProviderType::YoutubeVideo,
            "SOUNDCLOUD" => ProviderType::Soundcloud,
            _ => return None,
        };
        let artists = if self.artist.is_empty() { vec![] } else { vec![Artist { id: self.artist.clone(), name: self.artist.clone(), provider }] };
        Some(Track {
            provider,
            id: self.id.clone(),
            title: self.title.clone(),
            artists,
            album: None,
            duration_ms: self.duration_ms,
            artwork_url: self.artwork.clone(),
            source_url: self.url.clone(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Room {
    pub host_id: i64,
    #[serde(default)]
    pub everyone: bool,
    #[serde(default)]
    pub queue: Vec<RoomSong>,
    #[serde(default)]
    pub at: usize,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub since: i64,
    /// A party: anybody with [`party_link`] may add songs from their phone's browser, signed in or not.
    #[serde(default)]
    pub party: bool,
}

impl Room {
    pub fn song(&self) -> Option<&RoomSong> {
        self.queue.get(self.at)
    }

    pub fn position_at(&self, server_now: i64) -> i64 {
        (if self.playing { self.position_ms + (server_now - self.since) } else { self.position_ms }).max(0)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Member {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub host: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct View {
    pub code: String,
    pub version: i64,
    pub room: Room,
    #[serde(default)]
    pub members: Vec<Member>,
}

/// [`track`] as a room holds it, or none when the others could not all play it.
pub fn song_of(track: &Track) -> Option<Value> {
    track.provider.playable_here().then(|| {
        json!({
            "provider": track.provider.key_name(), "id": track.id, "title": track.title, "artist": track.artist_line(),
            "durationMs": track.duration_ms, "artwork": track.artwork_url, "url": track.source_url,
        })
    })
}

/// The room code in what somebody typed or pasted -- the code, spaced or dashed, or the room's address.
pub fn code_in(text: &str) -> Option<String> {
    let last = text.trim().trim_end_matches('/').rsplit('/').next()?.split('?').next()?;
    let code: String = last.to_uppercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    (code.len() == 6 && code.chars().all(|c| "ABCDEFGHJKMNPQRSTUVWXYZ23456789".contains(c))).then_some(code)
}

/// What a player is doing, as much as a room needs to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Playing,
    Paused,
    /// Finding the song, or with none.
    Other,
}

/// What the player is to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Show { tracks: Vec<Track>, index: isize },
    Start(usize),
    Pause,
    Resume,
    Seek(i64),
    Stop,
}

/// Closer than this nobody in another place hears.
const CLOSE_ENOUGH_MS: i64 = 400;
/// A seek is a moment of loading itself: another is not tried until it has settled.
const SETTLE_MS: i64 = 3_000;
const MEASURE_AFTER_MS: i64 = 1_500;

/// Keeping one player where the room is.
#[derive(Debug, Default)]
pub struct Sync {
    loaded: Option<String>,
    shown: Vec<RoomSong>,
    was_playing: bool,
    seek_at: i64,
    unmeasured: bool,
    lag: i64,
}

impl Sync {
    /// What the player, `doing` this at `position`, is to do for `room`, `now` being this computer's clock in
    /// milliseconds and `server_now` the server's. Asked a few times a second, and at once when the room changes.
    pub fn follow(&mut self, room: &Room, now: i64, server_now: i64, doing: Doing, position: i64) -> Vec<Do> {
        let mut todo = vec![];
        let song = room.song();
        if room.queue != self.shown || self.loaded.as_ref() != song.map(|s| &s.item) {
            self.shown = room.queue.clone();
            let index = if song.is_some() { index_of(room) as isize } else { -1 };
            todo.push(Do::Show { tracks: room.queue.iter().filter_map(RoomSong::track).collect(), index });
        }
        let Some(song) = song else {
            if self.loaded.take().is_some() {
                todo.push(Do::Stop);
            }
            self.was_playing = false;
            return todo;
        };
        let wanted = room.position_at(server_now);
        if self.loaded.as_ref() != Some(&song.item) {
            if !room.playing {
                if self.loaded.is_some() || doing == Doing::Playing {
                    todo.push(Do::Pause);
                }
                self.was_playing = false;
                return todo;
            }
            self.loaded = Some(song.item.clone());
            self.was_playing = true;
            self.seek_at = now;
            self.unmeasured = false;
            todo.push(if song.track().is_some() { Do::Start(index_of(room)) } else { Do::Stop });
            return todo;
        }
        if room.playing != self.was_playing {
            self.was_playing = room.playing;
            if !room.playing {
                todo.push(Do::Pause);
                if (position - wanted).abs() > CLOSE_ENOUGH_MS {
                    todo.push(Do::Seek(wanted));
                }
                return todo;
            }
            self.seek_at = now - SETTLE_MS;
            todo.push(Do::Resume);
        }
        // Paused here alone, by the listener or the computer, is left paused.
        if !room.playing || doing != Doing::Playing {
            return todo;
        }
        if self.unmeasured && now - self.seek_at > MEASURE_AFTER_MS {
            self.lag = (self.lag + (wanted - position) / 2).clamp(0, 1_500);
            self.unmeasured = false;
        }
        let over = song.duration_ms.is_some_and(|ms| wanted >= ms - 1_000);
        if now - self.seek_at >= SETTLE_MS && (wanted - position).abs() >= CLOSE_ENOUGH_MS && !over {
            self.seek_at = now;
            self.unmeasured = true;
            todo.push(Do::Seek(wanted + self.lag));
        }
        todo
    }

    /// Back in time with the room at the next asking.
    pub fn catch_up(&mut self) {
        self.seek_at = 0;
    }

    /// The song from the start of looking for it.
    pub fn try_again(&mut self) {
        self.loaded = None;
    }

    pub fn loaded(&self) -> Option<&str> {
        self.loaded.as_deref()
    }

    /// The room's item at `index` of the queue the player shows.
    pub fn item_at(&self, index: usize) -> Option<String> {
        self.shown.iter().filter(|s| s.track().is_some()).nth(index).map(|s| s.item.clone())
    }
}

/// Where the room's song is among the songs this player can show.
fn index_of(room: &Room) -> usize {
    room.queue.iter().take(room.at).filter(|s| s.track().is_some()).count()
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64
}

/// What being in a room says to the player.
#[derive(Debug)]
pub enum News {
    Joined { my_id: i64 },
    View(Box<View>),
    /// The connection is being made again.
    Lost,
    /// Something was refused; the room goes on.
    Refused(String),
    /// The room is over for this player, and why.
    Over(String),
}

enum Failure {
    Over(String),
    Again(String),
}

/// Being in a room. Dropped, the room is left.
pub struct Rooms {
    left: Arc<AtomicBool>,
    code: Arc<Mutex<Option<String>>>,
    offset: Arc<AtomicI64>,
    actions: Sender<Value>,
    token: String,
}

impl Rooms {
    /// Joins `code`, or a new room, telling `tell` from threads of its own.
    pub fn enter(token: String, code: Option<String>, tell: impl Fn(News) + Send + Clone + 'static) -> Rooms {
        let (actions, queue) = channel();
        let rooms = Rooms { left: Arc::default(), code: Arc::default(), offset: Arc::default(), actions, token: token.clone() };
        let (left, kept, offset) = (rooms.left.clone(), rooms.code.clone(), rooms.offset.clone());
        std::thread::spawn(move || {
            let found = (|| {
                let me = ask("GET", "/api/me", Some(&token), None)?["user"]["id"].as_i64().unwrap_or_default();
                let code = match code {
                    Some(code) => code,
                    None => ask("POST", "/api/rooms", Some(&token), Some(json!({})))?["code"].as_str().unwrap_or_default().to_string(),
                };
                offset.store(clock_offset()?, Ordering::Relaxed);
                Ok((me, code))
            })();
            let (my_id, code) = match found {
                Ok(found) => found,
                Err(Failure::Over(why) | Failure::Again(why)) => return tell(News::Over(why)),
            };
            if left.load(Ordering::Relaxed) {
                return;
            }
            *kept.lock().unwrap() = Some(code.clone());
            tell(News::Joined { my_id });
            let (for_acts, acts_token, acts_code) = (tell.clone(), token.clone(), code.clone());
            std::thread::spawn(move || send_actions(queue, &acts_token, &acts_code, for_acts));
            stay(&token, &code, &left, tell);
        });
        rooms
    }

    pub fn server_now(&self) -> i64 {
        now_ms() + self.offset.load(Ordering::Relaxed)
    }

    pub fn act(&self, action: Value) {
        let _ = self.actions.send(action);
    }
}

impl Drop for Rooms {
    fn drop(&mut self) {
        self.left.store(true, Ordering::Relaxed);
        if let Some(code) = self.code.lock().unwrap().take() {
            let token = self.token.clone();
            std::thread::spawn(move || ask("DELETE", &format!("/api/rooms/{code}"), Some(&token), None));
        }
    }
}

/// In the order they were pressed.
fn send_actions(queue: Receiver<Value>, token: &str, code: &str, tell: impl Fn(News)) {
    while let Ok(action) = queue.recv() {
        let quiet = action["type"] == "ended";
        match ask("POST", &format!("/api/rooms/{code}"), Some(token), Some(action)) {
            Ok(said) => {
                if let Ok(view) = serde_json::from_value(said) {
                    tell(News::View(Box::new(view)));
                }
            }
            Err(Failure::Over(why) | Failure::Again(why)) if !quiet => tell(News::Refused(why)),
            Err(_) => {}
        }
    }
}

fn stay(token: &str, code: &str, left: &AtomicBool, tell: impl Fn(News)) {
    let mut wait = Duration::from_secs(1);
    let mut joined = false;
    while !left.load(Ordering::Relaxed) {
        let heard = listen(token, code, left, |view| {
            joined = true;
            wait = Duration::from_secs(1);
            tell(News::View(Box::new(view)));
        });
        if left.load(Ordering::Relaxed) {
            return;
        }
        match heard {
            Err(Failure::Over(why)) => return tell(News::Over(why)),
            Err(Failure::Again(why)) if !joined => return tell(News::Over(why)),
            Err(Failure::Again(_)) => {
                tell(News::Lost);
                std::thread::sleep(wait);
                wait = (wait * 2).min(Duration::from_secs(15));
            }
            // The server ends each stream after a few minutes, and is asked for another.
            Ok(()) => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

fn listen(token: &str, code: &str, left: &AtomicBool, mut on_view: impl FnMut(View)) -> Result<(), Failure> {
    // Reads give up every second or so, to look whether the room has been left.
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_millis(1_500)).build();
    let url = format!("{}/api/rooms/{code}/events", listen_url());
    let reply = match agent.get(&url).set("Authorization", &format!("Bearer {token}")).set("Accept", "text/event-stream").call() {
        Ok(reply) => reply,
        Err(ureq::Error::Status(status, r)) => return Err(failure(status, &r.into_json().unwrap_or_default())),
        Err(e) => return Err(Failure::Again(e.to_string())),
    };
    let mut lines = BufReader::new(reply.into_reader());
    let mut line = Vec::new();
    let mut heard = Instant::now();
    let mut event = String::new();
    while !left.load(Ordering::Relaxed) {
        match lines.read_until(b'\n', &mut line) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                // The server says it is there every twenty seconds.
                if heard.elapsed() > Duration::from_secs(45) {
                    return Err(Failure::Again("The room went quiet".into()));
                }
                continue;
            }
            Err(e) => return Err(Failure::Again(e.to_string())),
        }
        heard = Instant::now();
        let text = String::from_utf8_lossy(&line).trim_end().to_string();
        line.clear();
        if let Some(name) = text.strip_prefix("event:") {
            event = name.trim().to_string();
        } else if let Some(data) = text.strip_prefix("data:") {
            if event == "ended" {
                return Err(Failure::Over("The room has ended.".into()));
            }
            if let Ok(view) = serde_json::from_str(data) {
                on_view(view);
            }
        } else if text.is_empty() {
            event.clear();
        }
    }
    Ok(())
}

fn failure(status: u16, said: &Value) -> Failure {
    let why = said["error"].as_str().map_or_else(|| format!("Listen Together answered {status}."), String::from);
    if status == 401 || status == 404 {
        Failure::Over(why)
    } else {
        Failure::Again(why)
    }
}

fn ask(method: &str, path: &str, token: Option<&str>, body: Option<Value>) -> Result<Value, Failure> {
    let mut request = ureq::request(method, &format!("{}{path}", listen_url())).timeout(Duration::from_secs(12));
    if let Some(token) = token {
        request = request.set("Authorization", &format!("Bearer {token}"));
    }
    let reply = match body {
        Some(body) => request.send_json(body),
        None => request.call(),
    };
    match reply {
        Ok(reply) => reply.into_json().map_err(|_| Failure::Again("Listen Together said something that was not understood.".into())),
        Err(ureq::Error::Status(status, r)) => Err(failure(status, &r.into_json().unwrap_or_default())),
        Err(_) => Err(Failure::Again("The room could not be reached. Check your connection.".into())),
    }
}

/// How far the server's clock is ahead of this one's, from the quickest of a few answers.
fn clock_offset() -> Result<i64, Failure> {
    let mut best = (i64::MAX, 0);
    for _ in 0..5 {
        let sent = now_ms();
        let server = ask("GET", "/api/time", None, None)?["now"].as_i64().unwrap_or(sent);
        let received = now_ms();
        if received - sent < best.0 {
            best = (received - sent, server - (sent + received) / 2);
        }
    }
    Ok(best.1)
}

/// The line under Listen Together's name, in every player's words.
pub fn says(view: Option<&View>, my_id: i64, live: bool, busy: bool) -> String {
    let Some(view) = view else {
        return if busy { "Joining…".into() } else { "Hear the same song at the same moment as your friends.".into() };
    };
    if !live {
        return "Reconnecting to the room…".into();
    }
    let who = match view.members.len().saturating_sub(1) {
        0 => "Just you so far. Send the code to your friends.".to_string(),
        1 => "You and 1 other.".into(),
        n => format!("You and {n} others."),
    };
    let host = view.room.host_id == my_id;
    let controls = match (host, view.room.everyone) {
        (true, false) => "You have the controls. Anyone can add songs.",
        (_, true) => "Everyone has the controls.",
        (false, false) => "The host has the controls. You can add songs.",
    };
    let party = if view.room.party { " Party: guests add songs from the code." } else { "" };
    format!("{who} {controls}{party}")
}

/// [`text`] as a QR code: its width in modules, and whether each is dark, row by row, with the quiet zone round it.
pub fn qr_modules(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M).ok()?;
    let (inner, quiet) = (code.width(), 2);
    let width = inner + quiet * 2;
    let colours = code.to_colors();
    let dark = (0..width * width)
        .map(|at| {
            let (x, y) = (at % width, at / width);
            x >= quiet && y >= quiet && x < inner + quiet && y < inner + quiet && colours[(y - quiet) * inner + x - quiet] == qrcode::Color::Dark
        })
        .collect();
    Some((width, dark))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(n: u32) -> RoomSong {
        serde_json::from_value(json!({
            "provider": "YOUTUBE_MUSIC", "id": format!("video{n}"), "title": format!("Song {n}"), "artist": "A",
            "durationMs": 200_000, "artwork": null, "url": "https://music.youtube.com/watch?v=x", "item": format!("item{n}"), "by": "Bo",
        }))
        .unwrap()
    }

    fn room() -> Room {
        Room { host_id: 7, everyone: true, queue: vec![song(1), song(2)], at: 0, playing: true, position_ms: 0, since: 1_000, party: false }
    }

    fn without_show(todo: Vec<Do>) -> Vec<Do> {
        todo.into_iter().filter(|d| !matches!(d, Do::Show { .. })).collect()
    }

    #[test]
    fn joins_where_the_room_is_and_is_kept_there() {
        let mut sync = Sync::default();
        let todo = sync.follow(&room(), 0, 61_000, Doing::Other, 0);
        assert!(matches!(&todo[0], Do::Show { tracks, index: 0 } if tracks.len() == 2));
        assert_eq!(todo[1], Do::Start(0));
        // Still finding it; then playing from its start, and put where the room is.
        assert_eq!(sync.follow(&room(), 2_000, 63_000, Doing::Other, 0), vec![]);
        assert_eq!(sync.follow(&room(), 4_000, 65_000, Doing::Playing, 500), vec![Do::Seek(64_000)]);
        // Not again until it has settled, not when close, and once it ended up behind, further ahead.
        assert_eq!(sync.follow(&room(), 4_500, 65_500, Doing::Playing, 60_000), vec![]);
        assert_eq!(sync.follow(&room(), 6_000, 67_000, Doing::Playing, 65_400), vec![]);
        assert_eq!(sync.follow(&room(), 8_000, 69_000, Doing::Playing, 67_400), vec![Do::Seek(68_300)]);
        assert_eq!(sync.follow(&room(), 12_000, 73_000, Doing::Playing, 71_900), vec![]);
    }

    #[test]
    fn follows_the_rooms_changes() {
        let mut sync = Sync::default();
        sync.follow(&room(), 0, 1_000, Doing::Other, 0);
        let paused = Room { playing: false, position_ms: 30_000, ..room() };
        assert_eq!(sync.follow(&paused, 100, 31_500, Doing::Playing, 31_500), vec![Do::Pause, Do::Seek(30_000)]);
        assert_eq!(sync.follow(&paused, 5_000, 36_000, Doing::Paused, 30_000), vec![]);
        let on = Room { position_ms: 30_000, since: 40_000, ..room() };
        assert_eq!(sync.follow(&on, 9_000, 40_000, Doing::Paused, 30_000), vec![Do::Resume]);
        assert_eq!(without_show(sync.follow(&Room { at: 1, ..on.clone() }, 9_500, 40_500, Doing::Playing, 30_500)), vec![Do::Start(1)]);
        assert_eq!(without_show(sync.follow(&Room { at: 2, playing: false, ..on }, 9_900, 41_000, Doing::Playing, 1)), vec![Do::Stop]);
    }

    #[test]
    fn a_party_has_a_page_and_a_code_for_it() {
        assert!(party_link("ABCDEF").ends_with("/party/ABCDEF"));
        let (width, dark) = qr_modules(&party_link("ABCDEF")).unwrap();
        assert_eq!(dark.len(), width * width);
        assert!(!dark[0], "the quiet zone is light");
        assert!(dark[2 * width + 2], "a finder pattern's corner is dark");
    }

    #[test]
    fn a_pause_of_the_listeners_own_is_left_alone() {
        let mut sync = Sync::default();
        sync.follow(&room(), 0, 1_000, Doing::Other, 0);
        assert_eq!(sync.follow(&room(), 9_000, 10_000, Doing::Paused, 2_000), vec![]);
        sync.catch_up();
        assert_eq!(sync.follow(&room(), 9_500, 10_500, Doing::Playing, 2_000), vec![Do::Seek(9_500)]);
    }

    #[test]
    fn a_paused_room_starts_nothing() {
        let mut sync = Sync::default();
        let paused = Room { playing: false, ..room() };
        assert_eq!(without_show(sync.follow(&paused, 0, 0, Doing::Other, 0)), vec![]);
        assert_eq!(sync.follow(&room(), 1_000, 1_000, Doing::Other, 0).last(), Some(&Do::Start(0)));
    }

    #[test]
    fn a_service_not_known_is_left_out_and_the_rest_still_line_up() {
        let mut other = song(0);
        other.provider = "SOMETHING_NEW".into();
        let room = Room { queue: vec![other, song(1), song(2)], at: 2, ..room() };
        let mut sync = Sync::default();
        let todo = sync.follow(&room, 0, 1_000, Doing::Other, 0);
        assert!(matches!(&todo[0], Do::Show { tracks, index: 1 } if tracks.len() == 2));
        assert_eq!(todo[1], Do::Start(1));
        assert_eq!(sync.item_at(0).as_deref(), Some("item1"));
    }

    #[test]
    fn codes_songs_and_words() {
        assert_eq!(code_in(" abc def ").as_deref(), Some("ABCDEF"));
        assert_eq!(code_in("https://listen.noctorium.xyz/abcdef/").as_deref(), Some("ABCDEF"));
        assert_eq!(code_in("ABCDE0"), None);
        let track = song(1).track().unwrap();
        assert_eq!(song_of(&track).unwrap()["provider"], "YOUTUBE_MUSIC");
        assert!(song_of(&Track { provider: ProviderType::Bandcamp, ..track }).is_none());
        let view = View { code: "ABCDEF".into(), version: 1, room: Room { everyone: false, ..room() }, members: vec![] };
        assert!(says(Some(&view), 8, true, false).contains("The host has the controls"));
        assert!(says(Some(&view), 8, false, false).contains("Reconnecting"));
    }
}
