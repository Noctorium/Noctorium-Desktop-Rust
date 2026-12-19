//! mpv, driven over its JSON IPC: the player that makes the sound.
//!
//! As Noctorium-Base's `MpvPlaybackEngine` does it: one mpv per song, started with no config of its own, no
//! video, no window and no terminal, told where to listen for commands, and given the stream address yt-dlp
//! found -- never asked to run yt-dlp itself. mpv leaves when the song ends, and that is how the end of a
//! song is known.
//!
//! Everything happens on one thread of the engine's own. The window sends it commands and reads the state it
//! keeps, so a slow mpv can never freeze a frame, and two commands can never cross on the pipe.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    /// mpv is running and has not yet said it is playing.
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Debug, Default)]
pub struct PlaybackState {
    pub status: Status,
    pub position_ms: i64,
    pub duration_ms: i64,
    /// What is playing, as mpv reads it: "opus 48 kHz", for the status line.
    pub format: Option<String>,
    /// Which song this state is about.
    pub generation: u64,
    /// The visualiser's last frame, while the meter is in the filters.
    pub analysis: Option<crate::audio::Analysis>,
    /// What the meter's levels need taking back: the booster's gain, which it measures after.
    pub analysis_offset_db: f32,
}

/// What the engine tells the window about, besides the state it keeps.
#[derive(Clone, Debug)]
pub enum EngineEvent {
    /// The song of `generation` came to its end; `error` says why if it stopped rather than finished, and
    /// `at_ms` where.
    Ended { generation: u64, error: Option<String>, at_ms: i64 },
}

/// How the engine plays: mpv's volume (1 is mpv's hundred), mute, speed, repeat-one, and the audio filters
/// -- the equaliser, evening out, the booster -- as one `af` chain. See [`crate::audio::Shaping`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub volume: f32,
    pub muted: bool,
    pub speed: f32,
    pub looping: bool,
    pub filters: String,
    /// Each song kept measured for "Even out loudness": see [`crate::levels`].
    pub measure_levels: bool,
}

enum Cmd {
    Play {
        generation: u64,
        url: String,
        user_agent: Option<String>,
        start_ms: i64,
        paused: bool,
        keep: Option<(PathBuf, PathBuf)>,
    },
    Pause(bool),
    Seek(i64),
    Levels(Levels),
    Stop,
    SetPath(Option<PathBuf>),
    Crossfade(Duration),
    /// Noctorium's own player came to the end of a song, said from here like mpv's ends.
    OwnEnded { generation: u64, error: Option<String>, at_ms: i64 },
}

/// Noctorium's own player beside mpv: chosen in Settings, and followed from the next song. A song it cannot start
/// plays on mpv instead. What it does not do yet -- the filters, speed, crossfade, the visualiser, keeping the song
/// -- it leaves out.
#[derive(Default)]
struct Own {
    wanted: AtomicBool,
    /// Whether ours, not mpv, has the song now.
    playing: AtomicBool,
    player: OnceLock<noctorium_player::Player>,
    levels: Mutex<Levels>,
    /// The song ours was given: what mpv plays instead if ours cannot.
    last: Mutex<Option<OwnPlay>>,
}

struct OwnPlay {
    generation: u64,
    url: String,
    user_agent: Option<String>,
    start_ms: i64,
    paused: bool,
    keep: Option<(PathBuf, PathBuf)>,
    heard: bool,
}

/// What Settings offers for a crossfade, in seconds, Off first: as Base's `Crossfade.CHOICES`.
pub const CROSSFADE_CHOICES: [u32; 10] = [0, 1, 2, 3, 4, 5, 6, 8, 10, 12];

/// Whether the next song should start now, `fade_ms` before this one ends, so the two overlap: as Base's
/// `Crossfade.startNextNow`. Not for a song too short to fade out of and back into, nor a stream with no end.
pub fn start_next_now(fade_ms: i64, position_ms: i64, duration_ms: i64, playing: bool) -> bool {
    fade_ms > 0 && playing && duration_ms >= fade_ms * 3 && position_ms >= duration_ms - fade_ms
}

/// How often a crossfade moves the volume.
const FADE_STEP: Duration = Duration::from_millis(50);

pub struct Engine {
    commands: Sender<Cmd>,
    state: Arc<Mutex<PlaybackState>>,
    generation: AtomicU64,
    own: Arc<Own>,
    /// As a front-end (see [`crate::remote`]): what Noctorium says is playing, and when it said so. Nothing
    /// plays here then.
    mirrored: Mutex<Option<(PlaybackState, std::time::Instant)>>,
}

impl Engine {
    pub fn new(
        mpv: Option<PathBuf>,
        levels: Levels,
        notify: impl Fn(EngineEvent) + Send + 'static,
    ) -> Engine {
        let (commands, receiver) = channel::<Cmd>();
        let own = Arc::new(Own { levels: Mutex::new(levels.clone()), ..Default::default() });
        let state = Arc::new(Mutex::new(PlaybackState::default()));
        let shared = state.clone();
        std::thread::Builder::new()
            .name("mpv".into())
            .spawn(move || {
                let mut worker = Worker {
                    mpv,
                    levels,
                    crossfade: Duration::ZERO,
                    session: None,
                    state: shared,
                    notify: Box::new(notify),
                };
                loop {
                    // Thirty frames a second while the visualiser measures or a song fades in; five otherwise.
                    let fading = worker.session.as_ref().is_some_and(|s| s.fade_in.is_some());
                    let pace = if fading || worker.levels.filters.contains(crate::audio::METER_LABEL) { 33 } else { 200 };
                    match receiver.recv_timeout(Duration::from_millis(pace)) {
                        Ok(command) => worker.handle(command),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => {
                            worker.stop();
                            return;
                        }
                    }
                    worker.poll();
                }
            })
            .expect("the mpv thread could not be started");
        Engine {
            commands,
            state,
            generation: AtomicU64::new(0),
            own,
            mirrored: Mutex::new(None),
        }
    }

    pub fn state(&self) -> PlaybackState {
        if let Some((state, at)) = self.mirrored.lock().unwrap().clone() {
            return mirrored_now(state, at.elapsed().as_millis() as i64);
        }
        if self.own.playing.load(Ordering::SeqCst) {
            if let Some(player) = self.own.player.get() {
                return own_state(&player.state(), self.generation.load(Ordering::SeqCst));
            }
        }
        self.state.lock().unwrap().clone()
    }

    /// Shows state from now on, as Noctorium's, and plays nothing here again.
    pub fn mirror(&self, state: PlaybackState) {
        self.stop();
        *self.mirrored.lock().unwrap() = Some((state, std::time::Instant::now()));
    }

    pub fn mirroring(&self) -> bool {
        self.mirrored.lock().unwrap().is_some()
    }

    /// Whether songs are to play on Noctorium's own player rather than mpv, from the next song.
    pub fn set_own_player(&self, on: bool) {
        self.own.wanted.store(on, Ordering::SeqCst);
    }

    /// Ours, started the first time it is wanted, with a thread that tells the window when a song ends.
    fn own_player(&self) -> &noctorium_player::Player {
        self.own.player.get_or_init(|| {
            let own = self.own.clone();
            let commands = self.commands.clone();
            let _ = std::thread::Builder::new().name("own-player".into()).spawn(move || watch_own(own, commands));
            noctorium_player::Player::new()
        })
    }

    /// Plays `url`, and returns the number the song's end will be reported under.
    pub fn play(&self, url: String, user_agent: Option<String>, start_ms: i64, paused: bool) -> u64 {
        self.play_keeping(url, user_agent, start_ms, paused, None)
    }

    /// As [`Engine::play`], and once mpv holds the whole song it is written to the first path, then moved to the
    /// second: see [`crate::songcache`].
    pub fn play_keeping(&self, url: String, user_agent: Option<String>, start_ms: i64, paused: bool, keep: Option<(PathBuf, PathBuf)>) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if self.mirroring() {
            return generation;
        }
        if self.own.wanted.load(Ordering::SeqCst) {
            // mpv silent first: two players never sound at once.
            let _ = self.commands.send(Cmd::Stop);
            let player = self.own_player();
            let levels = self.own.levels.lock().unwrap().clone();
            player.set_volume(levels.volume.min(1.0));
            player.set_muted(levels.muted);
            player.set_looping(levels.looping);
            let source = if std::path::Path::new(&url).is_file() {
                noctorium_player::Source::File(PathBuf::from(&url))
            } else {
                noctorium_player::Source::Http {
                    url: url.clone(),
                    headers: user_agent.iter().map(|agent| ("User-Agent".to_string(), agent.clone())).collect(),
                }
            };
            // Held while ours is told, so the watcher never reads the last song's end as this one's.
            let mut last = self.own.last.lock().unwrap();
            player.play(source, start_ms.max(0) as u64, paused, 0);
            *last = Some(OwnPlay { generation, url, user_agent, start_ms, paused, keep, heard: false });
            self.own.playing.store(true, Ordering::SeqCst);
            return generation;
        }
        if self.own.playing.swap(false, Ordering::SeqCst) {
            if let Some(player) = self.own.player.get() {
                player.stop();
            }
        }
        let _ = self.commands.send(Cmd::Play {
            generation,
            url,
            user_agent,
            start_ms,
            paused,
            keep,
        });
        generation
    }

    /// Ours, while it has the song.
    fn own_now(&self) -> Option<&noctorium_player::Player> {
        self.own.playing.load(Ordering::SeqCst).then(|| self.own.player.get()).flatten()
    }

    pub fn set_paused(&self, paused: bool) {
        match self.own_now() {
            Some(player) if paused => player.pause(),
            Some(player) => player.resume(),
            None => {
                let _ = self.commands.send(Cmd::Pause(paused));
            }
        }
    }

    pub fn seek(&self, position_ms: i64) {
        match self.own_now() {
            Some(player) => player.seek(position_ms.max(0) as u64),
            None => {
                let _ = self.commands.send(Cmd::Seek(position_ms));
            }
        }
    }

    pub fn set_levels(&self, levels: Levels) {
        if let Some(player) = self.own.player.get() {
            player.set_volume(levels.volume.min(1.0));
            player.set_muted(levels.muted);
            player.set_looping(levels.looping);
        }
        *self.own.levels.lock().unwrap() = levels.clone();
        let _ = self.commands.send(Cmd::Levels(levels));
    }

    /// Lets go of whatever is playing: the player goes idle with nothing loaded.
    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if self.own.playing.swap(false, Ordering::SeqCst) {
            if let Some(player) = self.own.player.get() {
                player.stop();
            }
        }
        let _ = self.commands.send(Cmd::Stop);
    }

    pub fn set_path(&self, path: Option<PathBuf>) {
        let _ = self.commands.send(Cmd::SetPath(path));
    }

    /// How long a song playing fades out under the next one played; zero for none.
    pub fn set_crossfade(&self, seconds: u32) {
        let _ = self.commands.send(Cmd::Crossfade(Duration::from_secs(seconds as u64)));
    }
}

/// A mirrored state elapsed_ms after it was said: the position moves on while it plays, up to the end.
fn mirrored_now(mut state: PlaybackState, elapsed_ms: i64) -> PlaybackState {
    if state.status == Status::Playing {
        state.position_ms += elapsed_ms;
        if state.duration_ms > 0 {
            state.position_ms = state.position_ms.min(state.duration_ms);
        }
    }
    state
}

/// Ours' state as the window reads mpv's.
fn own_state(now: &noctorium_player::State, generation: u64) -> PlaybackState {
    use noctorium_player::Status as S;
    PlaybackState {
        status: match now.status {
            S::Loading => Status::Loading,
            S::Playing => Status::Playing,
            S::Paused => Status::Paused,
            S::Idle | S::Ended | S::Error => Status::Idle,
        },
        position_ms: now.position_ms as i64,
        duration_ms: now.duration_ms as i64,
        format: now.format.as_ref().map(|f| format!("{} {:.1} kHz", f.codec, f.rate as f64 / 1000.0).replace(".0 kHz", " kHz")),
        generation,
        ..Default::default()
    }
}

/// Watches ours for the end of each song: told to the window as mpv's ends are, or, for a song ours could not start
/// at all, played on mpv instead.
fn watch_own(own: Arc<Own>, commands: Sender<Cmd>) {
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if !own.playing.load(Ordering::SeqCst) {
            continue;
        }
        let Some(player) = own.player.get() else { continue };
        let mut last = own.last.lock().unwrap();
        let now = player.state();
        let Some(song) = last.as_mut() else { continue };
        let at_ms = now.position_ms as i64;
        let sent = match now.status {
            noctorium_player::Status::Playing | noctorium_player::Status::Paused => {
                song.heard = true;
                continue;
            }
            noctorium_player::Status::Ended => commands.send(Cmd::OwnEnded { generation: song.generation, error: None, at_ms }),
            noctorium_player::Status::Error if !song.heard => commands.send(Cmd::Play {
                generation: song.generation,
                url: song.url.clone(),
                user_agent: song.user_agent.clone(),
                start_ms: song.start_ms,
                paused: song.paused,
                keep: song.keep.take(),
            }),
            noctorium_player::Status::Error => {
                let why = now.error.as_ref().map(|e| e.message().to_string()).unwrap_or_else(|| "The song stopped.".into());
                commands.send(Cmd::OwnEnded { generation: song.generation, error: Some(why), at_ms })
            }
            _ => continue,
        };
        own.playing.store(false, Ordering::SeqCst);
        if sent.is_err() {
            return;
        }
    }
}

struct Session {
    generation: u64,
    child: Child,
    endpoint: String,
    connection: Option<Connection>,
    started: Instant,
    /// Set once mpv has said where in the song it is, which is when it is really playing.
    heard: bool,
    paused: bool,
    format_read: bool,
    /// Since when mpv has had nothing left to play, with the network gone.
    stalled: Option<Instant>,
    /// Since when it has been coming up from silence, while a crossfade brings it in.
    fade_in: Option<Instant>,
    /// Where the song is written once mpv has all of it, and where it goes then; None once settled.
    keep: Option<(PathBuf, PathBuf)>,
    keep_asked: Option<Instant>,
}

struct Worker {
    mpv: Option<PathBuf>,
    levels: Levels,
    crossfade: Duration,
    session: Option<Session>,
    state: Arc<Mutex<PlaybackState>>,
    notify: Box<dyn Fn(EngineEvent) + Send>,
}

impl Worker {
    fn handle(&mut self, command: Cmd) {
        match command {
            Cmd::Play {
                generation,
                url,
                user_agent,
                start_ms,
                paused,
                keep,
            } => {
                // Another song while one plays fades into it, with a crossfade set; a song carried on from where it
                // stopped never does.
                let fading = !self.crossfade.is_zero()
                    && start_ms == 0
                    && !paused
                    && self.session.as_ref().is_some_and(|s| s.heard && !s.paused);
                if fading {
                    self.fade_out();
                } else {
                    self.stop();
                }
                match self.start(generation, &url, user_agent.as_deref(), start_ms, paused, fading) {
                    Ok(mut session) => {
                        session.fade_in = fading.then(Instant::now);
                        session.keep = keep;
                        *self.state.lock().unwrap() = PlaybackState {
                            status: Status::Loading,
                            position_ms: start_ms,
                            generation,
                            ..Default::default()
                        };
                        self.session = Some(session);
                    }
                    Err(why) => (self.notify)(EngineEvent::Ended {
                        generation,
                        error: Some(why),
                        at_ms: start_ms,
                    }),
                }
            }
            Cmd::Pause(paused) => {
                if let Some(session) = self.session.as_mut() {
                    session.paused = paused;
                    send(session, serde_json::json!(["set_property", "pause", paused]));
                    let mut state = self.state.lock().unwrap();
                    if state.status != Status::Loading {
                        state.status = if paused { Status::Paused } else { Status::Playing };
                    }
                }
            }
            Cmd::Seek(position_ms) => {
                if let Some(session) = self.session.as_mut() {
                    let seconds = position_ms.max(0) as f64 / 1000.0;
                    send(session, serde_json::json!(["seek", seconds, "absolute"]));
                    self.state.lock().unwrap().position_ms = position_ms;
                }
            }
            Cmd::Levels(levels) => {
                let filters_changed = levels.filters != self.levels.filters;
                self.levels = levels.clone();
                if let Some(session) = self.session.as_mut() {
                    if filters_changed {
                        send(session, serde_json::json!(["set_property", "af", levels.filters]));
                    }
                    send(session, serde_json::json!(["set_property", "volume", levels.volume as f64 * 100.0]));
                    send(session, serde_json::json!(["set_property", "mute", levels.muted]));
                    send(session, serde_json::json!(["set_property", "speed", levels.speed as f64]));
                    send(
                        session,
                        serde_json::json!(["set_property", "loop-file", if levels.looping { "inf" } else { "no" }]),
                    );
                }
            }
            Cmd::Stop => {
                self.stop();
                *self.state.lock().unwrap() = PlaybackState::default();
            }
            Cmd::SetPath(path) => self.mpv = path,
            Cmd::Crossfade(fade) => self.crossfade = fade,
            Cmd::OwnEnded { generation, error, at_ms } => (self.notify)(EngineEvent::Ended { generation, error, at_ms }),
        }
    }

    /// Lets the song playing go on in its own mpv while its volume goes down over the crossfade, then lets it go,
    /// on a thread of its own: the next song has the engine to itself at once.
    fn fade_out(&mut self) {
        let Some(mut session) = self.session.take() else { return };
        let from = if self.levels.muted { 0.0 } else { self.levels.volume as f64 * 100.0 };
        let fade = self.crossfade;
        std::thread::spawn(move || {
            if session.connection.is_none() {
                session.connection = Connection::open(&session.endpoint).ok();
            }
            if let Some(connection) = session.connection.as_mut() {
                let started = Instant::now();
                loop {
                    let part = (started.elapsed().as_secs_f64() / fade.as_secs_f64()).min(1.0);
                    if connection.request(serde_json::json!(["set_property", "volume", from * (1.0 - part)])).is_none() || part >= 1.0 {
                        break;
                    }
                    std::thread::sleep(FADE_STEP);
                }
                let _ = connection.request(serde_json::json!(["quit"]));
            }
            let _ = session.child.kill();
            let _ = session.child.wait();
            #[cfg(unix)]
            let _ = std::fs::remove_file(&session.endpoint);
        });
    }

    fn start(
        &self,
        generation: u64,
        url: &str,
        user_agent: Option<&str>,
        start_ms: i64,
        paused: bool,
        from_silence: bool,
    ) -> Result<Session, String> {
        let mpv = self
            .mpv
            .as_ref()
            .ok_or("mpv is not installed. Settings › Playback tools can install it.")?;
        let endpoint = endpoint_for(generation);
        let mut arguments: Vec<String> = vec![
            "--no-config".into(),
            "--no-video".into(),
            "--force-window=no".into(),
            "--terminal=no".into(),
            "--input-terminal=no".into(),
            "--ytdl=no".into(),
            format!("--input-ipc-server={endpoint}"),
            format!("--volume={:.2}", if from_silence { 0.0 } else { self.levels.volume * 100.0 }),
            format!("--mute={}", if self.levels.muted { "yes" } else { "no" }),
            "--title=Noctorium".into(),
            "--network-timeout=20".into(),
            "--cache=yes".into(),
        ];
        if self.levels.looping {
            arguments.push("--loop-file=inf".into());
        }
        if !self.levels.filters.is_empty() {
            arguments.push(format!("--af={}", self.levels.filters));
        }
        if (self.levels.speed - 1.0).abs() > 0.001 {
            arguments.push(format!("--speed={:.2}", self.levels.speed));
        }
        if paused {
            arguments.push("--pause=yes".into());
        }
        if let Some(agent) = user_agent {
            arguments.push(format!("--user-agent={agent}"));
        }
        if start_ms > 0 {
            arguments.push(format!("--start=+{:.1}", start_ms as f64 / 1000.0));
        }
        arguments.push("--".into());
        arguments.push(url.to_string());
        #[cfg(unix)]
        let _ = std::fs::remove_file(&endpoint);
        let mut command = Command::new(mpv);
        command
            .args(&arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        crate::ytdlp::hide_console(&mut command);
        let child = command.spawn().map_err(|e| format!("mpv could not be started: {e}"))?;
        Ok(Session {
            generation,
            child,
            endpoint,
            connection: None,
            started: Instant::now(),
            heard: false,
            paused,
            format_read: false,
            stalled: None,
            fade_in: None,
            keep: None,
            keep_asked: None,
        })
    }

    /// Lets the song playing go. Told to quit, and its mpv left to end on a thread of its own: it once waited
    /// here up to a third of a second for it, and the next song's mpv waited with it. The new one has its
    /// own endpoint, so the two never meet.
    fn stop(&mut self) {
        if let Some(mut session) = self.session.take() {
            if let Some(connection) = session.connection.as_mut() {
                // Silent at once, whatever it takes it to exit.
                let _ = connection.request(serde_json::json!(["set_property", "mute", true]));
                let _ = connection.request(serde_json::json!(["quit"]));
            }
            std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_millis(300);
                while Instant::now() < deadline {
                    if matches!(session.child.try_wait(), Ok(Some(_))) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                let _ = session.child.kill();
                let _ = session.child.wait();
                #[cfg(unix)]
                let _ = std::fs::remove_file(&session.endpoint);
            });
        }
    }

    fn poll(&mut self) {
        let Some(session) = self.session.as_mut() else { return };
        // Gone: the song ended, or mpv could not play it.
        if let Ok(Some(status)) = session.child.try_wait() {
            let generation = session.generation;
            let quick = session.started.elapsed() < Duration::from_secs(3);
            let heard = session.heard;
            self.session = None;
            let mut state = self.state.lock().unwrap();
            let (at_ms, duration_ms) = (state.position_ms, state.duration_ms);
            *state = PlaybackState {
                generation,
                ..Default::default()
            };
            drop(state);
            let error = if status.success() && heard && cut_short(at_ms, duration_ms) && !self.levels.looping {
                Some(STOPPED_LOADING.to_string())
            } else if status.success() && heard {
                None
            } else if !heard || quick {
                Some("mpv could not play this stream.".to_string())
            } else {
                None
            };
            (self.notify)(EngineEvent::Ended { generation, error, at_ms });
            return;
        }
        if session.connection.is_none() {
            match Connection::open(&session.endpoint) {
                Ok(connection) => session.connection = Some(connection),
                Err(_) => return,
            }
        }
        let connection = session.connection.as_mut().unwrap();
        if let Some(since) = session.fade_in {
            let part = (since.elapsed().as_secs_f64() / self.crossfade.as_secs_f64().max(0.05)).min(1.0);
            let _ = connection.request(serde_json::json!(["set_property", "volume", self.levels.volume as f64 * 100.0 * part]));
            if part >= 1.0 {
                session.fade_in = None;
            }
        }
        let position = connection.number("time-pos");
        let duration = connection.number("duration");
        let paused = connection.boolean("pause").unwrap_or(session.paused);
        let stalled = !paused && connection.boolean("paused-for-cache").unwrap_or(false);
        if connection.broken {
            session.connection = None;
            return;
        }
        // mpv waits for ever on a connection that has gone silent.
        if !stalled {
            session.stalled = None;
        } else if session.heard && session.stalled.get_or_insert_with(Instant::now).elapsed() >= STALL {
            let generation = session.generation;
            self.stop();
            let mut state = self.state.lock().unwrap();
            let at_ms = state.position_ms;
            *state = PlaybackState {
                generation,
                ..Default::default()
            };
            drop(state);
            (self.notify)(EngineEvent::Ended { generation, error: Some(STOPPED_LOADING.to_string()), at_ms });
            return;
        }
        if !session.format_read && position.is_some() {
            let codec = connection.string("audio-codec-name");
            let rate = connection.number("audio-params/samplerate");
            session.format_read = true;
            let format = match (codec, rate) {
                (Some(c), Some(r)) => Some(format!("{c} {:.1} kHz", r / 1000.0).replace(".0 kHz", " kHz")),
                (Some(c), None) => Some(c),
                _ => None,
            };
            self.state.lock().unwrap().format = format;
        }
        let metering = self.levels.filters.contains(crate::audio::METER_LABEL);
        let analysis = if metering {
            connection
                .request(serde_json::json!(["get_property", format!("af-metadata/{}", crate::audio::METER_LABEL)]))
                .and_then(|v| crate::audio::analysis_from(&v, 0.0))
        } else {
            None
        };
        let mut state = self.state.lock().unwrap();
        state.analysis = analysis;
        if let Some(position) = position {
            session.heard = true;
            state.position_ms = (position * 1000.0) as i64;
            state.status = if paused { Status::Paused } else { Status::Playing };
        }
        if let Some(duration) = duration {
            state.duration_ms = (duration * 1000.0) as i64;
        }
        drop(state);
        // Once a second: once mpv holds the whole song, from its first byte to its last, it writes it out as it
        // came, so keeping it costs no second download. A song whose start mpv already let go of is not kept.
        if session.heard && session.keep.is_some() && session.keep_asked.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            session.keep_asked = Some(Instant::now());
            if let Some(cache) = connection.request(serde_json::json!(["get_property", "demuxer-cache-state"])) {
                if cache.get("eof-cached").and_then(|v| v.as_bool()) == Some(true) {
                    let (part, whole) = session.keep.take().unwrap();
                    let whole_song = cache.get("bof-cached").and_then(|v| v.as_bool()) == Some(true);
                    if let (true, Some(end)) = (whole_song, cache.get("cache-end").and_then(|v| v.as_f64())) {
                        // Times, not "no": the "no" mpv's manual offers writes nothing in mpv 0.42.
                        let written = connection.request(serde_json::json!(["dump-cache", 0, end + 1.0, part.to_string_lossy()]));
                        if written.is_some() {
                            if crate::songcache::finish(&part, &whole) && self.levels.measure_levels {
                                if let Some(mpv) = self.mpv.clone() {
                                    std::thread::spawn(move || crate::levels::measure(&mpv, &whole));
                                }
                            }
                        } else {
                            let _ = std::fs::remove_file(&part);
                        }
                    }
                }
            }
        }
    }
}

/// How long mpv may wait with nothing left to play before the song is started again.
const STALL: Duration = Duration::from_secs(20);

const STOPPED_LOADING: &str = "The song stopped loading. Check the connection and press play.";

/// Whether a song that ended did so before its end: mpv takes a dropped connection for the end of the file. A
/// station has no length, and is never judged.
fn cut_short(position_ms: i64, duration_ms: i64) -> bool {
    duration_ms > 0 && position_ms < duration_ms - 10_000
}

fn send(session: &mut Session, command: serde_json::Value) {
    if let Some(connection) = session.connection.as_mut() {
        let _ = connection.request(command);
        if connection.broken {
            session.connection = None;
        }
    }
}

fn endpoint_for(generation: u64) -> String {
    let process = std::process::id();
    if cfg!(windows) {
        format!(r"\\.\pipe\noctorium-rust-{process}-{generation}")
    } else {
        std::env::temp_dir()
            .join(format!("noctorium-rust-{process}-{generation}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// One connection to an mpv's IPC, told first to keep its events to itself, so every line read is an answer.
struct Connection {
    reader: BufReader<Box<dyn std::io::Read + Send>>,
    writer: Box<dyn Write + Send>,
    next_id: u64,
    broken: bool,
}

impl Connection {
    fn open(endpoint: &str) -> std::io::Result<Connection> {
        #[cfg(windows)]
        let (reader, writer): (Box<dyn std::io::Read + Send>, Box<dyn Write + Send>) = {
            let pipe = std::fs::OpenOptions::new().read(true).write(true).open(endpoint)?;
            let writer = pipe.try_clone()?;
            (Box::new(pipe), Box::new(writer))
        };
        #[cfg(unix)]
        let (reader, writer): (Box<dyn std::io::Read + Send>, Box<dyn Write + Send>) = {
            let socket = std::os::unix::net::UnixStream::connect(endpoint)?;
            socket.set_read_timeout(Some(Duration::from_secs(2)))?;
            let writer = socket.try_clone()?;
            (Box::new(socket), Box::new(writer))
        };
        let mut connection = Connection {
            reader: BufReader::new(reader),
            writer,
            next_id: 0,
            broken: false,
        };
        connection.request(serde_json::json!(["disable_event", "all"]));
        if connection.broken {
            return Err(std::io::Error::other("mpv did not answer"));
        }
        Ok(connection)
    }

    /// Sends a command and reads its answer: None when mpv said it could not, or has gone.
    fn request(&mut self, command: serde_json::Value) -> Option<serde_json::Value> {
        if self.broken {
            return None;
        }
        self.next_id += 1;
        let id = self.next_id;
        let line = serde_json::json!({"command": command, "request_id": id}).to_string() + "\n";
        if self.writer.write_all(line.as_bytes()).and_then(|_| self.writer.flush()).is_err() {
            self.broken = true;
            return None;
        }
        // Lines that are not the answer -- an event sent before mpv was told not to -- are skipped, a few.
        for _ in 0..100 {
            let mut reply = String::new();
            match self.reader.read_line(&mut reply) {
                Ok(0) | Err(_) => {
                    self.broken = true;
                    return None;
                }
                Ok(_) => {}
            }
            let Ok(answer) = serde_json::from_str::<serde_json::Value>(&reply) else { continue };
            if answer["request_id"].as_u64() != Some(id) {
                continue;
            }
            return (answer["error"].as_str() == Some("success")).then(|| answer["data"].clone());
        }
        self.broken = true;
        None
    }

    fn number(&mut self, name: &str) -> Option<f64> {
        self.request(serde_json::json!(["get_property", name]))?.as_f64()
    }

    fn boolean(&mut self, name: &str) -> Option<bool> {
        self.request(serde_json::json!(["get_property", name]))?.as_bool()
    }

    fn string(&mut self, name: &str) -> Option<String> {
        self.request(serde_json::json!(["get_property", name]))?
            .as_str()
            .map(String::from)
    }
}

#[cfg(test)]
mod tests {
    use super::{cut_short, start_next_now};

    #[test]
    fn a_mirrored_song_moves_on_while_it_plays_and_stops_at_its_end() {
        use super::{mirrored_now, PlaybackState, Status};
        let playing = PlaybackState { status: Status::Playing, position_ms: 1_000, duration_ms: 1_500, ..Default::default() };
        assert_eq!(mirrored_now(playing.clone(), 200).position_ms, 1_200);
        assert_eq!(mirrored_now(playing.clone(), 9_000).position_ms, 1_500);
        let paused = PlaybackState { status: Status::Paused, ..playing };
        assert_eq!(mirrored_now(paused, 200).position_ms, 1_000);
    }

    #[test]
    fn the_next_song_starts_the_fade_s_length_before_the_end() {
        assert!(!start_next_now(5_000, 194_999, 200_000, true));
        assert!(start_next_now(5_000, 195_000, 200_000, true));
        assert!(!start_next_now(0, 199_000, 200_000, true), "off");
        assert!(!start_next_now(5_000, 199_000, 200_000, false), "paused");
        assert!(!start_next_now(5_000, 14_000, 14_000, true), "too short to fade");
        assert!(!start_next_now(5_000, 9_000, 0, true), "a station has no end");
    }

    #[test]
    fn a_song_cut_off_is_told_from_one_that_finished() {
        assert!(cut_short(37_000, 240_000));
        assert!(!cut_short(239_000, 240_000));
        assert!(!cut_short(37_000, 0), "a station has no end to be short of");
    }
}
