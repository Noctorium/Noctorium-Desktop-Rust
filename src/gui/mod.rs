//! The window.
//!
//! Immediate mode, as Noctorium Stats is: every frame draws whatever the state is now, and the state changes
//! only here -- from what the listener did, collected as [`Action`]s while the frame is drawn and carried out
//! after it, and from what the threads talking to yt-dlp, mpv and LRCLIB have sent back as [`Event`]s.
//! Nothing waits on the network or on a program on the thread that draws.

mod capture;
mod custom;
mod editor_page;
mod drawing;
pub mod host;
mod icons;
mod pages;
mod player;
mod radio;
mod settings;
mod stats;
mod shadow;
pub mod slint_ui;
mod volume;
mod widgets;

use crate::bangs::{self, SearchMode};
use crate::domain::{LocalPlaylist, Playlist, ProviderType, Track};
use crate::lyrics::{self, Lyrics};
use crate::mpv::{Engine, EngineEvent, Levels, Status};
use crate::queue::{Queue, RepeatMode};
pub use radio::SearchKind;
use crate::store::{self, Library, Places, Settings};
use crate::theme::{self, Palette};
use crate::tools::{self, Tool};
use crate::ytdlp::{self, Backend, Resolved, YtDlp};
use eframe::egui::{self, Color32, Key, Modifiers};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

pub const TITLE: &str = "Noctorium";

/// Opens the window, and returns when it is closed.
///
/// With wgpu first, and with OpenGL if wgpu cannot open one: each has machines the other does not run on.
/// `NOCTORIUM_RENDERER=glow` asks for OpenGL straight away.
pub fn run(listener: Option<std::net::TcpListener>, in_tray: bool) -> Result<(), String> {
    let listener = std::sync::Arc::new(std::sync::Mutex::new(listener));
    let places = Places::system();
    let wanted_glow = std::env::var("NOCTORIUM_RENDERER").is_ok_and(|r| r.eq_ignore_ascii_case("glow"));
    let order = if wanted_glow {
        vec![eframe::Renderer::Glow]
    } else {
        vec![eframe::Renderer::Wgpu, eframe::Renderer::Glow]
    };
    let mut failures = Vec::new();
    for renderer in order {
        match open_window(places.clone(), renderer, listener.clone(), in_tray) {
            Ok(()) => return Ok(()),
            Err(why) => failures.push(format!("{renderer:?}: {why}")),
        }
    }
    Err(failures.join("
"))
}

fn open_window(
    places: Places,
    renderer: eframe::Renderer,
    listener: std::sync::Arc<std::sync::Mutex<Option<std::net::TcpListener>>>,
    in_tray: bool,
) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id("noctorium-rust")
            .with_inner_size([1240.0, 800.0])
            .with_min_inner_size([860.0, 560.0])
            .with_icon(widgets::app_icon()),
        renderer,
        #[cfg(windows)]
        wgpu_options: {
            use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
            let mut setup = WgpuSetupCreateNew::default();
            // Vulkan kept a core busy with the window idle (AMD, 2026-12); DirectX 12 does not. WGPU_BACKEND still wins,
            // and a machine without DirectX 12 falls back to OpenGL in `run`.
            setup.instance_descriptor.backends = eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::DX12);
            WgpuConfiguration { wgpu_setup: WgpuSetup::CreateNew(setup), ..Default::default() }
        },
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let mut app = App::new(std::sync::Arc::new(host::EguiHost(cc.egui_ctx.clone())), places);
            // Before the first frame, which already writes in bold.
            theme::install_fonts(&cc.egui_ctx, app.settings.looks.font, app.settings.looks.lyrics_font);
            app.applied_font = Some((app.settings.looks.font, app.settings.looks.lyrics_font));
            if app.settings.looks.ui_sounds.startup && app.settings.setup_done {
                app.sound(crate::customise::UiSound::Startup);
            }
            if in_tray {
                cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                app.window_minimised = true;
            }
            if let Some(listener) = listener.lock().unwrap().take() {
                let (events, ctx) = (app.events.clone(), cc.egui_ctx.clone());
                crate::instance::listen(listener, move || {
                    let _ = events.send(Event::ShowWindow);
                    ctx.request_repaint();
                });
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Home,
    Search,
    Library,
    Liked,
    Recent,
    Playlist(String),
    Remote(String),
    Queue,
    Downloads,
    Settings,
    /// One page of Settings.
    SettingsAt(settings::SettingsPage),
    Shortcuts,
    NowPlaying,
    Connect,
    /// The likes of the listener's own account on a service.
    ServiceLikes(ProviderType),
    /// The services beyond YouTube and SoundCloud: Deezer, Spotify, Apple Music, Tidal, Bandcamp, VK.
    Services,
    /// The profile: its name, and the history of what was played here, by day.
    Profile,
    /// The Noctorium account: signing in and out, its picture, name, email and password, and deleting it.
    Account,
    /// The account's statistics: streaks, charts, tops, the split by service and the latest.
    Stats,
    /// The editor for one's own player bar or Now playing.
    Editor(editor_page::Editing),
}

/// What a frame's drawing asked for.
#[derive(Clone, Debug)]
pub enum Action {
    PlayList { tracks: Vec<Track>, index: usize },
    PlayShuffled(Vec<Track>),
    PlayNext(Track),
    AddToQueue(Track),
    AddAllToQueue(Vec<Track>),
    ToggleLike(Track),
    StartRadio(Track),
    /// A radio for one of [`crate::moods::MOODS`], by its place there.
    MoodRadio(usize),
    /// A radio from an artist, by name.
    ArtistRadio(String),
    /// Thumbs down in a radio: skipped, and kept out of it.
    NotForRadio(Track),
    AddToPlaylist { id: String, track: Track },
    AddToNewPlaylist(Track),
    RemoveFromPlaylist { id: String, index: usize },
    MoveInPlaylist { id: String, from: usize, to: usize },
    /// A new playlist: a Noctorium playlist on every device, or a local one on this computer.
    CreatePlaylist { title: String, noctorium: bool },
    /// Makes a smart playlist, local, and opens it.
    CreateSmart { title: String, rules: crate::smart::SmartRules },
    /// Changes a smart playlist's rules, and chooses its songs again.
    SetSmartRules { id: String, rules: crate::smart::SmartRules },
    /// Makes a playlist a Noctorium playlist, or a local one again.
    SetPlaylistNoctorium { id: String, noctorium: bool },
    /// Where Noctorium playlists are kept.
    SetPlaylistCloud(crate::noctplaylists::CloudSettings),
    /// The listener's own Google OAuth client, its id and secret.
    SetGoogleApp { client_id: String, client_secret: String },
    GoogleSignIn,
    GoogleSignOut,
    /// Syncs Noctorium playlists now.
    SyncPlaylists,
    RenamePlaylist { id: String, title: String },
    DeletePlaylist(String),
    SaveAsLocal(Playlist),
    Open(Page),
    /// Stats over another span, by its code.
    StatsRange(String),
    Back,
    Search,
    OpenLink(String),
    /// Pins a playlist to the top of the Library, or unpins it, by its key in [`store::LibraryOrder`].
    TogglePin(String),
    /// An artist's page on their service, as their songs: see [`crate::artists`].
    OpenArtist(crate::artists::ArtistRef),
    Follow(Playlist),
    Unfollow(String),
    TogglePlay,
    /// The small window that stays on top, or back to the full one.
    Mini(bool),
    Next,
    Previous,
    Seek(i64),
    SetVolume(f32),
    ToggleMute,
    ToggleShuffle,
    CycleRepeat,
    Stop,
    QueueJump(usize),
    QueueRemove(usize),
    QueueMove { from: usize, to: usize },
    QueueShuffleUpcoming,
    QueueClearUpcoming,
    QueueClear,
    PlaySuggestion(usize),
    KeepSuggestion(usize),
    SetTheme(&'static str),
    /// The first-time setup: to a step of it, or done with it (finished or skipped), and then perhaps to a page.
    SetupStep(crate::setup::Step),
    /// Welcome's two ways on: `true` for quick start (look, taste, done), `false` for every step.
    SetupPath(bool),
    FinishSetup(Option<Page>),
    /// Done with the setup, and a radio from the taste it chose: the first artist's, or else the first mood's.
    FirstMix,
    SetAutoplay(bool),
    SetRestoreQueue(bool),
    SetSpeed(f32),
    SetCookies(Option<String>),
    SetSearchMode(SearchMode),
    InstallTool(Tool),
    ImportNeighbour,
    OpenFolder,
    OpenUrl(String),
    Copy(String),
    ToggleLyrics,
    RefreshHome,
    ShowShortcuts(bool),
    /// A search typed for the window's pictures, see [`capture`].
    CaptureSearch(String),
    SetSleep(Option<u64>),
    SleepAtEndOfSong,
    SetEqualizer(crate::audio::Equalizer),
    SetBoost(u32),
    SetEvenLoudness(bool),
    SetSponsorBlock(bool),
    SetVisualiser(bool),
    Download(Track),
    DownloadAll(Vec<Track>),
    RemoveDownload(Track),
    Export(Track, crate::downloads::ExportFormat),
    SetExportFolder(Option<String>),
    SetExportFormat(crate::downloads::ExportFormat),
    OpenDownloadsFolder,
    SetDiscord(crate::discord::PresenceSettings),
    OpenQuickSearch,
    CloseQuickSearch,
    /// Types into the quick search bar, for the window's pictures.
    QuickSearchType(String),
    ConnectScrobbler(crate::scrobble::Site),
    SignIn(ProviderType),
    AccountLogIn { email: String, password: String },
    AccountSignUp { email: String, password: String, name: String },
    AccountSignOut,
    /// The codes two-step verification asks for after the password; asking Telegram to send one; giving up.
    AccountVerify { totp: String, telegram: String, backup: String },
    AccountTelegramCode,
    AccountVerifyCancel,
    /// Sign in from a browser, with Discord, Telegram or email; and giving that up.
    AccountBrowserSignIn,
    AccountBrowserSignInCancel,
    /// One change to the account, as `account::change_profile` sends it.
    AccountProfile(serde_json::Value),
    /// A picture from this computer, chosen in the system's dialog, as the account's.
    AccountPickAvatar,
    /// Asks Telegram for the code a change to the account needs.
    AccountChangeCode,
    SetDeezerProfile(Option<String>),
    SpotifySignIn,
    SetShortcut { id: &'static str, global: bool, chord: Option<String> },
    FocusSearch,
    ResetShortcut(&'static str),
    SetGlobalShortcuts(bool),
    Capture(Option<(&'static str, bool)>),
    StopAtStart,
    QueueClearAllButCurrent,
    SetBoostBy(i32),
    ToggleWindow,
    SetCloseToTray(bool),
    SetWidgets(crate::widgets::Preferences),
    ConnectSend(crate::connect::Peer),
    ConnectBringBack(crate::connect::Peer),
    ConnectCommand(crate::connect::Peer, crate::connect::CommandType),
    SetStartup(crate::startup::Mode),
    AppleSignIn,
    VkSignIn,
    VkSignOut,
    AppleSignOut,
    SetTidalApp { client_id: String, client_secret: String },
    TidalSignIn,
    TidalSignOut,
    SpotifySignOut,
    ImportSpotifyData(String),
    SignOut(ProviderType),
    AddToServicePlaylist { playlist_id: String, title: String, track: Track },
    CancelAuthorization,
    ConnectListenBrainz(String),
    DisconnectScrobbler(crate::scrobble::Site),
    QuickSearchAll(String),
    SetLooks(Box<crate::looks::Looks>),
    /// The picture at this path behind the pages; empty for none.
    SetPagePicture(String),
    /// Every plain setting at once, from Settings: saved, with whatever changing it needs done.
    SetSettings(Box<Settings>),
    /// A song picked on Home or from a search: a radio from it, or the rest of its shelf, as Settings say.
    PlayPicked { tracks: Vec<Track>, index: usize },
    ClearHistory,
    /// Saves what the listener calls a song here; None for both forgets the edit.
    EditTrack { track: Track, title: Option<String>, artist: Option<String> },
    ToggleStopAfter,
    /// Opens the edit details dialog for a song, with what it is called now.
    EditDetails(Track, String, String),
    AddConnectAddress(String),
    /// Looks for people, or shows one of the listener's own lists.
    People { query: String, list: crate::people::List },
    /// Somebody's profile, opened or (with none) closed.
    OpenPerson(Option<String>),
    /// `follow`, `unfollow` or `remove`.
    ActOnPerson { username: String, action: &'static str },
    /// Listen Together: a new room, one joined by its code or address, leaving it, and whose the controls are.
    StartRoom,
    JoinRoom(String),
    LeaveRoom,
    RoomForEveryone(bool),
    /// Starts or ends a party in the room this computer hosts: see [`crate::together::party_link`].
    RoomParty(bool),
    RemoveConnectAddress(String),
    /// Follows the artist of a YouTube song, or stops.
    SetFollowing { video_id: String, channel_id: String, follow: bool },
    RunDiagnostics,
    InstallUpdate,
    /// A code entered in Settings › Experimental.
    Code(settings::ExperimentalCode),
    /// Keep the picture at this path behind the Shadow theme; empty takes it away.
    SetShadowPicture(String),
    /// Hide the close-match note above the lyrics for the song, by its queue key.
    HideCloseMatch(String),
    /// The pointer rests on a song: look it up now, so a click on it plays at once.
    LookAhead(Track),
    /// Look for a newer version now.
    CheckUpdates,
    /// Close, and start again as the version put in place.
    RestartToUpdate,
    LoadSpotifyDevices,
    /// Looks up the artist of a YouTube song, for the follow button.
    LoadArtist(String),
    /// Finds songs like the one playing, for Now playing's Related.
    LoadRelated(Track),
    /// Shows another source's lyrics for the song playing.
    ChooseLyrics(crate::lyrics::Provider),
    SetLyricsSource(crate::lyrics::Provider),
    /// Searches Settings, for the window's pictures, see [`capture`].
    CaptureSettingsQuery(String),
    /// Makes a playlist on YouTube Music with these songs (the YouTube ones among them).
    YouTubeCreate { title: String, tracks: Vec<Track> },
    YouTubeEdit { id: String, url: String, edit: crate::accounts::PlaylistEdit },
    YouTubeRemove { id: String, url: String, track: Track },
    YouTubeDelete { id: String, url: String },
    /// Music or Radio, from the search box's own menu. See [`SearchKind`].
    SetSearchKind(SearchKind),
    /// Music to Radio and back: what Ctrl+F does a second time, in the quick search bar.
    ToggleSearchKind,
    /// The visualiser large over Now playing's cover, or the cover again.
    ToggleBigVisualiser,
    /// The country radio is looked for in, by its ISO code; None for the whole world.
    SetRadioCountry(Option<String>),
    /// A station picked from the radio search: played on its own, with nothing queued after a stream that does not end.
    PlayStation(Track),
    /// Holds a menu open, or none, for the window's pictures.
    CaptureMenu(Option<String>),
}

/// A Spotify device: its id, its name, and whether it is the one playing.
pub type SpotifyDevice = (String, String, bool);

/// What Settings › Diagnostics looks at, gathered on the window's thread and checked on another.
struct Diagnose {
    yt_dlp: Option<std::path::PathBuf>,
    mpv: Option<std::path::PathBuf>,
    folder: Option<std::path::PathBuf>,
    connect: Result<u16, String>,
    widgets: Option<String>,
}

impl Diagnose {
    /// Each check: its name, whether it passed, and what was found.
    fn run(self) -> Vec<(String, bool, String)> {
        // The two programs answer side by side: each can take a while to start on a busy computer.
        let mut checks: Vec<(String, bool, String)> = std::thread::scope(|scope| {
            [(Tool::YtDlp, self.yt_dlp.clone()), (Tool::Mpv, self.mpv.clone())]
                .map(|(tool, path)| {
                    scope.spawn(move || match path {
                        Some(path) => match tools::version(tool, &path) {
                            Some(version) => (tool.name().to_string(), true, format!("{version} at {}", path.display())),
                            None => (tool.name().to_string(), false, format!("Found at {} but it would not start", path.display())),
                        },
                        None => (tool.name().to_string(), false, "Not installed: Settings › Playback tools installs it".into()),
                    })
                })
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| ("Tools".into(), false, "The check failed".into())))
                .collect()
        });
        checks.push(match self.folder {
            Some(folder) => {
                let probe = folder.join(".noctorium-write-test");
                let ok = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(&probe, b"ok")).is_ok();
                let _ = std::fs::remove_file(&probe);
                ("Storage".into(), ok, if ok { format!("Writes to {}", folder.display()) } else { format!("Cannot write to {}", folder.display()) })
            }
            None => ("Storage".into(), false, "No folder for the library".into()),
        });
        // The services all at once, each with its own time.
        let reached: Vec<(String, bool, String)> = std::thread::scope(|scope| {
            [
                ("YouTube Music", "https://music.youtube.com/"),
                ("SoundCloud", "https://soundcloud.com/"),
                ("LRCLIB lyrics", "https://lrclib.net/api/search?q=hello"),
                ("Noctorium service", "https://service.noctorium.xyz/"),
                ("GitHub (updates, tools)", "https://api.github.com/"),
            ]
            .map(|(name, url)| {
                scope.spawn(move || {
                    let started = Instant::now();
                    let answer = ureq::get(url).timeout(Duration::from_secs(10)).call();
                    let took = started.elapsed().as_millis();
                    match answer {
                        Ok(_) | Err(ureq::Error::Status(..)) => (name.to_string(), true, format!("Answered in {took} ms")),
                        Err(e) => (name.to_string(), false, format!("Unreachable: {e}")),
                    }
                })
            })
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| ("Network".into(), false, "The check failed".into())))
            .collect()
        });
        checks.extend(reached);
        checks.push(match self.connect {
            Ok(port) => ("Connect".into(), true, format!("Listening on port {port}")),
            Err(why) => ("Connect".into(), false, why),
        });
        checks.push(match self.widgets {
            Some(address) => ("Stream widgets".into(), true, format!("Served at {address}")),
            None => ("Stream widgets".into(), true, "Off".into()),
        });
        checks
    }
}

/// What the threads send back.
pub enum Event {
    /// What Noctorium said, as this window is a front-end of it: see [`crate::remote`].
    Noctorium(crate::remote::News),
    Search { id: u64, provider: ProviderType, result: Result<Vec<Track>, String> },
    Home { id: u64, slot: usize, row: HomeRow },
    /// `note` says what was done on the way: a SoundCloud song SoundCloud would not play, played from YouTube Music.
    Resolved { request: u64, track: Track, start_ms: i64, paused: bool, result: Result<Resolved, String>, note: Option<String> },
    Engine(EngineEvent),
    Remote { url: String, result: Result<Playlist, String> },
    ArtistExtras { key: String, extras: crate::artists::Extras },
    Playlists { id: u64, result: Result<Vec<Playlist>, String> },
    Link { result: Result<Track, String> },
    Radio { seed: String, result: Result<Vec<Track>, String> },
    /// A mood's or an artist's radio, its songs found.
    RadioFound { name: String, result: Result<Vec<Track>, String> },
    Stations { id: u64, result: Result<Vec<Track>, String> },
    TikTok(Result<crate::songfind::tiktok::Outcome, String>),
    RadioCountries(Result<Vec<crate::radio::RadioCountry>, String>),
    Lyrics { key: String, result: Result<Option<Lyrics>, String> },
    Enriched(Track),
    ArtworkColour { url: String, colour: Option<Color32> },
    ToolProgress(Tool, f32),
    ToolDone { tool: Tool, result: Result<String, String> },
    ToolVersions { yt_dlp: Option<String>, mpv: Option<String> },
    Segments { key: String, segments: Vec<crate::sponsorblock::Segment> },
    HotKey(crate::platform::Pressed),
    Tray(crate::tray::Command),
    ConnectKey(Result<String, String>),
    PeopleFound { id: u64, result: Result<Vec<crate::people::Person>, String> },
    /// Somebody's profile to open, or as they are after being followed or not; and the account again, for its counts.
    Person { open: bool, result: Result<crate::people::Person, String>, me: Option<crate::account::User> },
    /// From the room numbered, so that word from one already left is let go.
    Together(u64, crate::together::News),
    /// A song matched on YouTube Music, for the room.
    TogetherAdd { track: Track, next: bool, now: bool },
    ConnectAsked(crate::connect::Asked),
    ConnectDone { message: Result<String, String>, handover: Option<crate::connect::Handover> },
    JobProgress { key: String, progress: f32 },
    ShowWindow,
    QuickResults { id: u64, result: Result<Vec<Track>, String> },
    Scrobbled { site: crate::scrobble::Site, failed: Option<(crate::scrobble::Pending, String)> },
    AuthorizationBegun { site: crate::scrobble::Site, result: Result<(String, String), String> },
    AuthorizationAnswered { site: crate::scrobble::Site, result: Result<(String, String), String> },
    ListenBrainzChecked { token: String, result: Result<String, String> },
    SignedIn { provider: ProviderType, result: Result<SignedIn, String> },
    ServiceLibrary(ServicePiece),
    ServiceDone { message: Result<String, String> },
    /// Work whose answer needs nothing done.
    Quiet,
    Artist { video_id: String, result: Result<crate::accounts::FollowedArtist, String> },
    ConnectAdded { address: String, result: Result<crate::connect::Peer, String>, quiet: bool },
    Diagnostics(Vec<(String, bool, String)>),
    UpdateStarted(Result<(), String>),
    /// A song looked at ahead of time could not be looked up then.
    LookAheadMissed(String),
    /// A sync of Noctorium playlists finished: what it found, against the playlists as they were when it began.
    PlaylistsSynced { version: u64, result: Result<crate::noctplaylists::Merge, String> },
    GoogleSignedIn(Result<crate::noctplaylists::GoogleTokens, String>),
    /// The new version is in place of this one, ready at the next start: its version, or why not.
    UpdateStaged(Result<String, String>),
    SpotifyDevices(Result<Vec<(String, String, bool)>, String>),
    Related { key: String, result: Result<Vec<Track>, String> },
    /// A YouTube playlist changed: the library is read again, and the playlist itself if it was open.
    YouTubeChanged { message: Result<String, String>, url: Option<String>, gone: bool },
    AccountSignedIn { result: Result<(crate::account::User, String), String>, quietly: bool },
    AccountBrowserCode(Result<crate::account::DeviceStart, String>),
    /// What Last.fm and ListenBrainz the account has linked, asked on signing in, with the token it was asked with.
    LinkedScrobblers(String, Result<crate::account::LinkedScrobblers, String>),
    /// A sign-in waiting for its two-step codes.
    AccountVerify(crate::account::Challenge),
    AccountStats(Result<crate::account::Stats, String>),
    /// The full statistics for a span, by its code.
    FullStats(String, Result<crate::account::FullStats, String>),
    /// What a change to the account came to: its `action` ("avatar" for an upload, "code" for a Telegram code) and the
    /// service's answer. An empty error is a cancelled picture, said nothing about.
    AccountProfile { action: String, result: Result<serde_json::Value, String> },
    DeezerChart(Result<Chart, String>),
    DeezerProfile(Result<crate::deezer::Profile, String>),
    BandcampDiscover { newest: bool, result: Result<Vec<Track>, String> },
    SpotifySignedIn(Result<(crate::spotify::Tokens, String), String>),
    AppleCharts(Result<Chart, String>),
    VkSignedIn(Result<(crate::vk::Cookies, String), String>),
    VkLibrary { music: Result<Vec<Track>, String>, playlists: Vec<Playlist>, recommended: Vec<Track> },
    AppleSignedIn(Result<(String, crate::applemusic::Library), String>),
    TidalReady { result: Result<crate::tidal::Tokens, String>, signed_in: bool },
    TidalCollection(Result<(String, Vec<Track>, Vec<Playlist>), String>),
    SpotifyLibrary(SpotifyPiece),
    SpotifyImported(Result<crate::spotify::Export, String>),
    PlaysReported { sent: Vec<crate::account::PlayReport>, ok: bool },
    Update(Option<crate::update::Newer>),
    Downloaded { key: String, result: Result<crate::downloads::Downloaded, String> },
    Exported { key: String, title: String, result: Result<std::path::PathBuf, String> },
}

/// One part of the Spotify library, as it arrives.
pub enum SpotifyPiece {
    Name(String),
    Playlists(Vec<Playlist>),
    Likes(Result<Vec<Track>, String>),
    Top(Vec<Track>),
    Recent(Vec<Track>),
}

/// A service the listener has just signed in to.
pub enum SignedIn {
    YouTube(crate::accounts::YouTube, String),
    SoundCloud(crate::accounts::SoundCloud, crate::accounts::SoundCloudProfile),
}

/// One part of an account's library, as it arrives.
pub enum ServicePiece {
    YouTubePlaylists(Vec<Playlist>),
    YouTubeLikes(Result<Vec<Track>, String>),
    SoundCloudPlaylists(Vec<Playlist>),
    SoundCloudLikes(Result<Vec<Track>, String>),
    YouTubeHome(Result<Vec<(String, Vec<Track>)>, String>),
}

fn sign_in_soundcloud(session: crate::accounts::SoundCloud) -> Result<SignedIn, String> {
    let profile = session.profile()?;
    Ok(SignedIn::SoundCloud(session, profile))
}

/// The sleep timer: a time to pause at, or the end of the song playing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sleep {
    At(Instant),
    EndOfSong,
}

/// The minutes the sleep timer offers, as the Kotlin players do.
pub const SLEEP_PRESETS: [u64; 5] = [15, 30, 45, 60, 90];

fn levels_for(settings: &Settings, repeat: RepeatMode, meter: bool, level_db: Option<f64>) -> Levels {
    let shaping = crate::audio::Shaping {
        equalizer: settings.equalizer.clone(),
        boost_percent: settings.boost_percent,
        volume: settings.volume,
        even_loudness: settings.even_loudness,
        level_db,
    };
    Levels {
        volume: (shaping.mpv_volume() / 100.0) as f32,
        muted: settings.muted,
        speed: settings.speed,
        looping: repeat == RepeatMode::One,
        filters: {
            let chain = shaping.filters();
            match (meter, chain.is_empty()) {
                (false, _) => chain,
                (true, true) => crate::audio::spectrum_meter(),
                (true, false) => format!("{chain},{}", crate::audio::spectrum_meter()),
            }
        },
        measure_levels: settings.even_loudness,
    }
}

#[derive(Clone, Debug)]
pub struct HomeRow {
    /// The service the row is from, for hiding the rows of a service in Settings › Browsing.
    pub provider: ProviderType,
    pub title: String,
    pub subtitle: String,
    pub tracks: Result<Vec<Track>, String>,
}

/// One service's answer to a search: None while it is still being asked.
pub type ProviderResults = (ProviderType, Option<Result<Vec<Track>, String>>);

/// The radio search: the words it was for, and the stations found, most listened-to first.
#[derive(Default)]
pub struct RadioSearch {
    pub id: u64,
    pub query: String,
    pub loading: bool,
    pub stations: Vec<Track>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct SearchState {
    pub id: u64,
    pub query: String,
    pub mode: Option<SearchMode>,
    pub results: Vec<ProviderResults>,
    /// A Playlists search's answer: None while it is asked.
    pub playlists: Option<Result<Vec<Playlist>, String>>,
}

pub enum Loadable<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// What text fields and open dialogs hold between frames.
#[derive(Default)]
pub struct Inputs {
    pub settings_query: String,
    /// An artist being typed into the setup's taste step.
    pub setup_artist: String,
    pub listenbrainz_token: String,
    pub tidal_client_id: String,
    pub tidal_client_secret: String,
    pub spotify_export: String,
    pub deezer_profile: String,
    pub room_code: String,
    pub account_username: Option<String>,
    pub people_query: String,
    pub account_email: String,
    pub account_password: String,
    pub account_name: String,
    pub account_new: bool,
    pub verify_totp: String,
    pub verify_telegram: String,
    pub verify_backup: String,
    pub verify_with_backup: bool,
    pub verify_choice: Option<String>,
    /// The account page's fields: a new name, email and password, the password and code that prove a change, and the
    /// words that confirm deleting.
    pub account_rename: Option<String>,
    pub account_new_email: String,
    pub account_new_password: String,
    pub account_current: String,
    pub account_code: String,
    pub account_confirm: String,
    pub search: String,
    pub focus_search: bool,
    /// What is typed in the radio country picker's box.
    pub country_filter: String,
    pub new_playlist: String,
    pub follow_link: String,
    pub renaming: Option<(String, String)>,
    /// The smart playlist whose rules are being changed: its id, and the rules so far.
    pub smart_edit: Option<(String, crate::smart::SmartRules)>,
    /// The YouTube playlist being edited: its id, name, description and privacy.
    pub youtube_edit: Option<(String, String, String, crate::accounts::Privacy)>,
    pub confirm_delete: Option<String>,
    pub scrubbing: Option<f32>,
    pub profile_name: Option<String>,
    /// The song whose details are being edited, with the title and artist typed so far.
    pub editing: Option<(Track, String, String)>,
    pub connect_address: String,
    pub connect_name: Option<String>,
    /// The folder typed for Noctorium playlists, while it is being typed.
    pub playlist_folder: Option<String>,
    /// The Google OAuth client's id and secret, while they are being typed.
    pub google_app: Option<(String, String)>,
    /// What is typed in Settings › Experimental's code box, and what it last said back.
    pub code: String,
    pub code_answer: Option<String>,
    /// The picture's path typed for the Shadow theme, and what came of the last one.
    pub shadow_path: String,
    pub shadow_answer: Option<String>,
    /// How much of the history the profile shows; more on asking.
    pub history_shown: usize,
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}

pub struct ToolInfo {
    pub path: Option<std::path::PathBuf>,
    pub version: Option<String>,
    pub installing: Option<f32>,
}

pub struct App {
    /// Where the first-time setup is, while it is shown: see [`crate::setup`].
    pub setup_step: crate::setup::Step,
    /// Whether the setup goes the quick way: see [`crate::setup::Step::QUICK`].
    pub setup_quick: bool,
    host: host::Host,
    places: Places,
    pub settings: Settings,
    pub library: Library,
    pub queue: Queue,
    backend: Backend,
    engine: Engine,
    events: Sender<Event>,
    receiver: Receiver<Event>,

    pub page: Page,
    history: Vec<Page>,
    inputs: Inputs,
    pub search: SearchState,
    /// Songs or radio stations: Music unless the listener picks Radio, and Music again each time Noctorium
    /// starts -- a search box that had quietly stayed on radio would read as every service having gone quiet.
    pub search_kind: SearchKind,
    /// The visualiser button's view: the sound large where Now playing's cover was.
    pub visualiser_open: bool,
    radio_browser: crate::radio::RadioBrowser,
    /// The country radio stations are looked for in, as an ISO code; None for the whole world.
    pub radio_country: Option<String>,
    /// Every country with stations, for the country picker; empty until Radio is first chosen.
    pub radio_countries: Vec<crate::radio::RadioCountry>,
    /// What the radio search found.
    pub radio: RadioSearch,
    /// A menu held open for the window's pictures, by its name: "kind", "quickkind" or "country".
    pub capture_menu: Option<String>,
    next_id: u64,
    pub home: Vec<Option<HomeRow>>,
    home_id: u64,
    pub remote: HashMap<String, Loadable<Playlist>>,
    /// What artists' pages show besides their songs, by the page's key: see [`crate::artists::extras`].
    pub artist_extras: HashMap<String, crate::artists::Extras>,

    /// The newest ask for a stream address; older answers are thrown away.
    play_request: u64,
    /// The song whose address is being looked up.
    pub resolving: Option<Track>,
    /// The engine's number for the song playing, to know whose end it reports.
    generation: u64,
    /// The song mpv has, which is the queue's current one unless the queue moved since.
    pub loaded: Option<Track>,
    /// Where to start the queue's current song when play is pressed, after a restore.
    resume_at: i64,
    /// The song the next one was started early for, by a crossfade: once for each.
    crossfaded: Option<u64>,
    retried: HashSet<String>,
    prefetched: HashSet<String>,
    /// The songs whose close-match note above the lyrics was closed, until Noctorium is next opened.
    pub closed_close_matches: HashSet<String>,

    pub lyrics: HashMap<String, Loadable<Option<Lyrics>>>,
    artwork_colours: HashMap<String, Option<Color32>>,
    glow_colour: Option<Color32>,
    pub toasts: Vec<Toast>,
    pub yt_dlp: ToolInfo,
    pub mpv: ToolInfo,
    pub show_shortcuts: bool,
    pub palette: Palette,
    /// The palette, corners and skin egui was last dressed in, and the typeface; done again when they change.
    applied_look: Option<(Palette, crate::looks::CornerStyle, theme::Skin)>,
    applied_font: Option<(crate::looks::FontChoice, Option<crate::looks::FontChoice>)>,
    applied_text_size: Option<f32>,
    applied_animations: Option<bool>,
    /// What was played here, newest first, for the profile.
    pub play_history: Vec<store::HistoryEntry>,
    /// What each smart playlist chose when it was last opened, by its id.
    pub smart_now: HashMap<String, Vec<Track>>,
    /// The radio playing ("Chill radio"), and the songs thumbed down in it.
    pub radio_now: Option<String>,
    radio_out: HashSet<String>,
    /// The Connect key, kept so Connect can start again when it is switched on or renamed.
    connect_key: Option<String>,
    last_connect_probe: Instant,
    /// How loud the sleep timer's fade has left the music: 1 until it starts.
    sleep_fade: f32,
    /// The artists of YouTube songs, by video, for the follow button.
    pub artists: HashMap<String, Loadable<crate::accounts::FollowedArtist>>,
    pub diagnostics: Option<Loadable<Vec<(String, bool, String)>>>,
    pub spotify_devices: Option<Result<Vec<SpotifyDevice>, String>>,
    pub installing_update: bool,
    /// The version put in place of this one, ready at the next start.
    pub update_ready: Option<String>,
    /// A check for a newer version is under way.
    pub checking_update: bool,
    /// A newer yt-dlp has been fetched, or tried, in this run.
    yt_dlp_renewed: bool,
    /// When a newer version was last looked for, so one left open for days still finds it.
    pub update_checked: Instant,
    /// How syncing Noctorium playlists stands.
    pub playlist_sync: crate::noctplaylists::SyncStatus,
    /// The deletions of Noctorium playlists this computer remembers, so they reach the other devices.
    playlist_tombstones: std::collections::BTreeMap<String, i64>,
    /// Goes up with every change to the playlists here, so a sync that finds them changed under it goes again.
    playlists_version: u64,
    /// When the next sync is due: soon after a change, and every few minutes.
    playlist_sync_at: Option<Instant>,
    /// Songs like each song, by its key, for Now playing's Related.
    pub related: HashMap<String, Loadable<Vec<Track>>>,
    /// What the listener calls songs here, by their key.
    pub track_edits: HashMap<String, store::TrackEdit>,
    /// When the page in view was opened, for it to fade in.
    pub page_opened: Instant,
    queue_dirty: Option<Instant>,
    last_title: String,
    capture: Option<capture::Capture>,
    pub sleep: Option<Sleep>,
    skipper: crate::sponsorblock::Skipper,
    /// The media keys the system let Noctorium have.
    pub media_keys: Vec<&'static str>,
    hot_keys: Option<crate::platform::HotKeys>,
    /// The actions behind the global chords registered, by their order in the registration.
    pub global_actions: Vec<usize>,
    /// Which of those the system granted.
    pub global_granted: Vec<bool>,
    /// A shortcut being changed: the action's id, and whether it is the global chord.
    pub capturing: Option<(&'static str, bool)>,
    window_minimised: bool,
    tray: Option<crate::tray::Tray>,
    pub widget_server: Option<crate::widgets::Server>,
    pub connect: Option<std::sync::Arc<crate::connect::Connect>>,
    pub connect_problem: Option<String>,
    pub people: crate::people::People,
    /// The room this player is in, with other people, and what is known of it.
    pub together: Option<crate::together::Rooms>,
    /// Opened by Noctorium as a front-end: what is played goes there, and what plays is shown from there.
    pub noctorium: Option<crate::remote::Remote>,
    /// Noctorium's playlists by their address, to open there: its keys for them.
    noctorium_playlists: HashMap<String, String>,
    pub together_view: Option<crate::together::View>,
    pub together_me: i64,
    pub together_live: bool,
    together_sync: crate::together::Sync,
    /// Which room word is from: one more each time one is entered or left.
    together_number: u64,
    /// The song that was on when a room was started here, to go in it, and how far in.
    together_first: Option<(Track, i64)>,
    /// The device being driven from here, by its id, and the name it went by.
    pub driving: Option<(String, String)>,
    /// Who is driving this device, by name.
    pub driven_by: Option<String>,
    widgets_fed_at: Option<Instant>,
    tray_shown: (Option<String>, bool),
    /// Set by Quit in the tray: the window really closes, rather than going to the tray.
    quitting: bool,
    /// When the code "sh@d0w" started its takeover, which closes Noctorium when it is over.
    shadow_takeover: Option<Instant>,
    /// The Shadow theme's picture: the path it was loaded from, and the texture, None if unreadable.
    shadow_picture: Option<(String, Option<egui::TextureHandle>)>,
    /// The listener's own picture behind the pages, as it was last read: where it is, its blur, and it.
    page_picture: Option<(String, u32, Option<egui::TextureHandle>)>,
    /// Whether the system is dark, where it says.
    system_dark: Option<bool>,
    told_about_tray: bool,
    /// The mini player: the window small and on top, with the song and its controls only.
    pub mini: bool,
    pub startup_mode: crate::startup::Mode,
    pub downloads: crate::downloads::Store,
    /// Songs kept as they play; its switch and size are the settings', set again before each song.
    pub song_cache: crate::songcache::SongCache,
    /// The gain the song playing started with, from its measured level, for "Even out loudness".
    song_level: Option<f64>,
    /// Downloads and saves under way, by song, with how far along each is.
    pub jobs: HashMap<String, (String, f32)>,
    pub presence: crate::discord::Presence,
    /// What the Discord card was last made from: the song, whether it played, and when it was sent.
    presence_sent: Option<(Option<String>, bool, i64, Instant)>,
    /// The song the account was last told about (None: nothing playing), and when; see update_account_presence.
    now_playing_sent: Option<(Option<String>, Instant)>,
    /// What is playing now and since when, so a song is only reported once the music has settled on it.
    now_playing_seen: (Option<String>, Instant),
    pub newer: Option<crate::update::Newer>,
    pub quick: Option<QuickSearch>,
    pub scrobblers: std::collections::BTreeMap<crate::scrobble::Site, crate::scrobble::Account>,
    /// A Last.fm or Libre.fm connection waiting for the listener to allow it in the browser.
    pub authorizing: Option<Authorizing>,
    listening: Listening,
    pending_scrobbles: Vec<crate::scrobble::Pending>,
    pub youtube: Option<crate::accounts::YouTube>,
    pub soundcloud: Option<(crate::accounts::SoundCloud, crate::accounts::SoundCloudProfile)>,
    pub youtube_name: Option<String>,
    /// The service being signed in to, while it is.
    pub signing_in: Option<ProviderType>,
    pub service_library: ServiceLibrary,
    pub services: ServicesData,
    matches: std::sync::Arc<std::sync::Mutex<crate::matching::Store>>,
    /// The Noctorium account: who, its token, and its statistics once read.
    pub account: Option<(crate::account::User, String)>,
    pub account_stats: Option<crate::account::Stats>,
    /// The Stats page's span, and what came back for it: None while it is asked for.
    pub stats_range: String,
    pub full_stats: Option<Result<crate::account::FullStats, String>>,
    pub account_busy: bool,
    /// A browser sign-in waiting to be allowed, and the switch that stops its wait.
    pub account_browser: Option<(crate::account::DeviceStart, std::sync::Arc<std::sync::atomic::AtomicBool>)>,
    /// After the password, while two-step verification waits for its codes.
    pub account_verify: Option<crate::account::Challenge>,
    unreported_plays: Vec<crate::account::PlayReport>,
}

/// A chart: its songs, and its playlists.
pub type Chart = (Vec<Track>, Vec<Playlist>);

/// What the Services page shows, read when it is first opened.
#[derive(Default)]
#[allow(clippy::type_complexity)]
pub struct ServicesData {
    pub loaded: bool,
    pub deezer_chart: Option<Result<Chart, String>>,
    pub deezer_profile: Option<Result<crate::deezer::Profile, String>>,
    pub bandcamp_top: Option<Result<Vec<Track>, String>>,
    pub spotify_name: Option<String>,
    pub vk_name: Option<String>,
    pub vk_signing_in: bool,
    pub vk_music: Option<Result<Vec<Track>, String>>,
    pub vk_playlists: Vec<Playlist>,
    pub vk_recommended: Vec<Track>,
    pub apple_charts: Option<Result<Chart, String>>,
    pub apple_signed_in: bool,
    pub apple_library: Option<Result<(Vec<Playlist>, Vec<Track>), String>>,
    pub tidal_ready: bool,
    pub tidal_name: Option<String>,
    pub tidal_signing_in: bool,
    pub tidal_collection: Option<Result<(Vec<Track>, Vec<Playlist>), String>>,
    pub spotify_signing_in: bool,
    pub spotify_playlists: Vec<Playlist>,
    pub spotify_likes: Option<Result<Vec<Track>, String>>,
    pub spotify_top: Vec<Track>,
    pub spotify_recent: Vec<Track>,
    pub bandcamp_new: Option<Result<Vec<Track>, String>>,
}

/// What the listener's own accounts hold.
#[derive(Default)]
pub struct ServiceLibrary {
    pub youtube_playlists: Vec<Playlist>,
    pub youtube_likes: Option<Result<Vec<Track>, String>>,
    pub soundcloud_playlists: Vec<Playlist>,
    pub soundcloud_likes: Option<Result<Vec<Track>, String>>,
}

pub struct Authorizing {
    pub site: crate::scrobble::Site,
    pub token: Option<String>,
    pub url: Option<String>,
    pub asked_at: Instant,
    pub attempts: u32,
    pub asking: bool,
}

/// How much of the song playing has been heard, for scrobbling.
#[derive(Default)]
struct Listening {
    key: Option<String>,
    generation: u64,
    heard_ms: i64,
    duration_ms: i64,
    track: Option<Track>,
    started_at: i64,
    last_tick: Option<Instant>,
    scrobbled: bool,
}

/// The quick search bar, Ctrl+F: results as you type, over whatever page is open.
pub struct QuickSearch {
    pub text: String,
    pub searched: String,
    /// The kind the words in `searched` were searched as; None before the first search.
    pub searched_kind: Option<SearchKind>,
    pub id: u64,
    pub typed_at: Instant,
    pub results: Option<Result<Vec<Track>, String>>,
    pub selected: usize,
    pub focus: bool,
}

impl App {
    fn new(host: host::Host, places: Places) -> App {
        let mut settings = store::load_settings(&places);
        let mut library = store::load_library(&places);
        if !settings.imported_neighbour {
            let brought = store::import_neighbour(&places, &mut library);
            settings.imported_neighbour = true;
            store::save_settings(&places, &settings);
            if brought > 0 {
                store::save_playlists(&places, &library);
                store::save_liked(&places, &library);
                store::save_recent(&places, &library);
            }
        }
        let (events, receiver) = channel();
        let yt_dlp_path = tools::find(Tool::YtDlp, &places);
        let mpv_path = tools::find(Tool::Mpv, &places);
        let backend = YtDlp::new(yt_dlp_path.clone());
        backend.set_cookies_browser(settings.cookies_browser.clone());
        let notify = {
            let events = events.clone();
            let ctx = host.clone();
            move |event: EngineEvent| {
                let _ = events.send(Event::Engine(event));
                ctx.wake();
            }
        };
        let levels = levels_for(&settings, settings.repeat, false, None);
        let engine = Engine::new(mpv_path.clone(), levels, notify);
        engine.set_crossfade(settings.crossfade_seconds);
        engine.set_own_player(settings.own_player);
        let mut queue = Queue::default();
        queue.repeat = settings.repeat;
        queue.shuffle = settings.shuffle;
        let mut resume_at = 0;
        if settings.restore_queue {
            let saved = store::load_queue(&places);
            resume_at = saved.position_ms.max(0);
            queue.restore(saved.tracks, saved.current_index, settings.repeat);
            queue.shuffle = settings.shuffle;
        }
        let palette = theme::palette_for(&settings.theme, &settings.looks, None);
        let places_for_downloads = places.clone();
        let mut app = App {
            host: host.clone(),
            places,
            library,
            queue,
            backend,
            engine,
            events,
            receiver,
            page: match settings.start_page {
                store::StartPage::Home => Page::Home,
                store::StartPage::Search => Page::Search,
                store::StartPage::Library => Page::Library,
                store::StartPage::NowPlaying => Page::NowPlaying,
            },
            history: Vec::new(),
            inputs: Inputs::default(),
            search: SearchState::default(),
            setup_step: crate::setup::Step::Welcome,
            setup_quick: true,
            search_kind: SearchKind::Music,
            visualiser_open: false,
            radio_browser: crate::radio::RadioBrowser::default(),
            radio_country: None,
            radio_countries: Vec::new(),
            radio: RadioSearch::default(),
            capture_menu: None,
            next_id: 0,
            home: Vec::new(),
            home_id: 0,
            remote: HashMap::new(),
            artist_extras: HashMap::new(),
            play_request: 0,
            resolving: None,
            generation: 0,
            loaded: None,
            resume_at,
            crossfaded: None,
            retried: HashSet::new(),
            prefetched: HashSet::new(),
            closed_close_matches: HashSet::new(),
            lyrics: HashMap::new(),
            artwork_colours: HashMap::new(),
            glow_colour: None,
            toasts: Vec::new(),
            yt_dlp: ToolInfo { path: yt_dlp_path, version: None, installing: None },
            mpv: ToolInfo { path: mpv_path, version: None, installing: None },
            show_shortcuts: false,
            palette,
            applied_look: None,
            applied_font: None,
            applied_text_size: None,
            applied_animations: None,
            play_history: store::load_history(&places_for_downloads),
            smart_now: HashMap::new(),
            radio_now: None,
            radio_out: HashSet::new(),
            connect_key: None,
            last_connect_probe: Instant::now(),
            sleep_fade: 1.0,
            artists: HashMap::new(),
            diagnostics: None,
            spotify_devices: None,
            installing_update: false,
            update_ready: None,
            checking_update: false,
            yt_dlp_renewed: false,
            update_checked: Instant::now(),
            playlist_sync: crate::noctplaylists::SyncStatus::default(),
            playlist_tombstones: std::collections::BTreeMap::new(),
            playlists_version: 0,
            // A moment after opening, once the window is up.
            playlist_sync_at: Some(Instant::now() + std::time::Duration::from_secs(2)),
            related: HashMap::new(),
            page_opened: Instant::now(),
            track_edits: store::load_track_edits(&places_for_downloads),
            queue_dirty: None,
            last_title: String::new(),
            capture: capture::Capture::from_environment(),
            sleep: None,
            skipper: crate::sponsorblock::Skipper::default(),
            media_keys: Vec::new(),
            hot_keys: None,
            global_actions: Vec::new(),
            global_granted: Vec::new(),
            capturing: None,
            window_minimised: false,
            tray: None,
            widget_server: None,
            connect: None,
            connect_problem: None,
            people: Default::default(),
            together: None,
            noctorium: None,
            noctorium_playlists: HashMap::new(),
            together_view: None,
            together_me: 0,
            together_live: false,
            together_sync: Default::default(),
            together_number: 0,
            together_first: None,
            driving: None,
            driven_by: None,
            widgets_fed_at: None,
            tray_shown: (None, false),
            quitting: false,
            shadow_takeover: None,
            shadow_picture: None,
            page_picture: None,
            system_dark: None,
            told_about_tray: false,
            mini: false,
            startup_mode: crate::startup::Mode::Off,
            song_cache: crate::songcache::SongCache::new(places_for_downloads.file("song-cache")),
            song_level: None,
            downloads: crate::downloads::Store::open(&places_for_downloads),
            jobs: HashMap::new(),
            presence: crate::discord::Presence::start(),
            presence_sent: None,
            now_playing_sent: None,
            now_playing_seen: (None, Instant::now()),
            newer: None,
            quick: None,
            scrobblers: std::collections::BTreeMap::new(),
            authorizing: None,
            listening: Listening::default(),
            pending_scrobbles: Vec::new(),
            youtube: None,
            soundcloud: None,
            youtube_name: None,
            signing_in: None,
            service_library: ServiceLibrary::default(),
            services: ServicesData::default(),
            matches: std::sync::Arc::new(std::sync::Mutex::new(crate::matching::Store::open(&places_for_downloads))),
            account: None,
            account_stats: None,
            stats_range: "30d".to_string(),
            full_stats: None,
            account_busy: false,
            account_browser: None,
            account_verify: None,
            unreported_plays: Vec::new(),
            settings,
        };
        app.read_tool_versions();
        app.load_home();
        if app.settings.check_updates {
            app.checking_update = true;
            app.spawn(|| Event::Update(crate::update::check()));
        }
        for site in crate::scrobble::Site::ALL {
            if let Some(account) = crate::secrets::load(&app.places, site.secret_name())
                .and_then(|text| serde_json::from_str::<crate::scrobble::Account>(&text).ok())
            {
                app.scrobblers.insert(site, account);
            }
        }
        if let Some(cookies) = crate::secrets::load(&app.places, "youtube.cookies") {
            app.youtube = Some(crate::accounts::YouTube { cookies });
            app.youtube_name = crate::secrets::load(&app.places, "youtube.name");
        }
        if let Some(tokens) = crate::secrets::load(&app.places, "spotify.tokens")
            .and_then(|t| serde_json::from_str::<crate::spotify::Tokens>(&t).ok())
        {
            crate::spotify::set_current(Some(crate::spotify::Account::new(tokens)));
            app.load_spotify();
        }
        crate::services::sessions().apple_storefront = app.settings.apple_storefront.clone();
        if let Some(cookies) = crate::secrets::load(&app.places, "vk.cookies")
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| Some(crate::vk::Cookies { p: v["p"].as_str()?.to_string(), remixsid: v["remixsid"].as_str()?.to_string() }))
        {
            let session = crate::vk::Session::new(cookies.clone());
            crate::vk::set_current(Some(session.clone()));
            app.spawn(move || Event::VkSignedIn(session.name().map(|name| (cookies, name))));
        }
        if let Some(token) = crate::secrets::load(&app.places, "applemusic.token") {
            crate::services::sessions().apple_token = Some(token.clone());
            app.services.apple_signed_in = true;
            app.spawn(move || Event::AppleSignedIn(crate::applemusic::library(&token).map(|library| (token, library))));
        }
        if let Some(tokens) = crate::secrets::load(&app.places, "tidal.tokens").and_then(|t| serde_json::from_str::<crate::tidal::Tokens>(&t).ok()) {
            app.spawn(move || Event::TidalReady { result: Ok(tokens), signed_in: true });
        } else {
            app.start_tidal_catalogue();
        }
        if let Some(token) = crate::secrets::load(&app.places, "soundcloud.token") {
            let session = crate::accounts::SoundCloud { token };
            app.spawn(move || Event::SignedIn { provider: ProviderType::Soundcloud, result: sign_in_soundcloud(session) });
        }
        if let Some(token) = crate::secrets::load(&app.places, "noctorium.token") {
            app.spawn(move || Event::AccountSignedIn { result: crate::account::who_am_i(&token).map(|user| (user, token)), quietly: true });
        }
        app.unreported_plays = app
            .places
            .file("plays-queue.json")
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        app.load_service_library();
        if app.youtube.is_some() {
            app.load_home();
        }
        app.pending_scrobbles = app
            .places
            .file("scrobble-queue.json")
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        app.start_hot_keys();
        let icon = widgets::app_icon();
        let (events, ctx) = (app.events.clone(), app.host.clone());
        app.tray = crate::tray::Tray::start(icon.rgba, icon.width, move |command| {
            let _ = events.send(Event::Tray(command));
            ctx.wake();
        });
        app.startup_mode = crate::startup::mode();
        if app.settings.widgets.enabled {
            app.start_widgets();
        }
        // Opened by Noctorium: nothing plays here, and the queue is Noctorium's.
        if let Some(given) = std::env::var_os("NOCTORIUM_ADDRESS") {
            match crate::remote::address(given.into_string().ok()) {
                Ok(address) => {
                    app.engine.mirror(crate::mpv::PlaybackState::default());
                    app.queue = Queue::default();
                    let (events, ctx) = (app.events.clone(), app.host.clone());
                    app.noctorium = Some(crate::remote::Remote::connect(&address, move |news| {
                        let _ = events.send(Event::Noctorium(news));
                        ctx.wake();
                    }));
                }
                Err(why) => app.toast(why, true),
            }
        }
        if app.yt_dlp.path.is_none() || (app.noctorium.is_none() && app.mpv.path.is_none()) {
            app.toast("yt-dlp or mpv is missing. Settings › Playback tools can install them.", true);
        }
        app
    }

    // ---- threads ----------------------------------------------------------------------------------

    /// Runs `work` on a thread of its own and posts what it answers.
    /// A Last.fm or ListenBrainz connection made here, saved to the Noctorium account when signed in to one, so every
    /// other Noctorium signed in takes it too. Fire and forget: a missed one is saved at the next sign-in.
    fn save_scrobbler_to_account(&self, site: crate::scrobble::Site, account: crate::scrobble::Account, token: Option<String>) {
        let Some(token) = token.or_else(|| self.account.as_ref().map(|(_, t)| t.clone())) else { return };
        if site == crate::scrobble::Site::LastFm && !crate::scrobble::own_application() {
            return;
        }
        std::thread::spawn(move || {
            crate::account::save_scrobbler(&token, site, &account);
        });
    }

    fn spawn(&self, work: impl FnOnce() -> Event + Send + 'static) {
        let events = self.events.clone();
        let ctx = self.host.clone();
        std::thread::spawn(move || {
            let event = work();
            let _ = events.send(event);
            ctx.wake();
        });
    }

    fn fresh_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// One of the buttons' sounds, in the pack chosen; nothing while it is None.
    pub fn sound(&self, sound: crate::customise::UiSound) {
        crate::customise::play(self.settings.looks.ui_sounds, sound);
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if error {
            self.sound(crate::customise::UiSound::Error);
        }
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast { text, error, at: Instant::now() });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn read_tool_versions(&self) {
        let (yt, mpv) = (self.yt_dlp.path.clone(), self.mpv.path.clone());
        self.spawn(move || Event::ToolVersions {
            yt_dlp: yt.and_then(|p| tools::version(Tool::YtDlp, &p)),
            mpv: mpv.and_then(|p| tools::version(Tool::Mpv, &p)),
        });
    }

    // ---- home and search --------------------------------------------------------------------------

    fn load_home(&mut self) {
        self.home_id += 1;
        let id = self.home_id;
        let mut searches: Vec<(String, String, ProviderType, String)> = Vec::new();
        if let Some(artist) = self
            .library
            .recent
            .iter()
            .find(|t| t.provider.playable_here() && !ytdlp::has_placeholder_artist(t))
            .and_then(|t| t.artists.first())
        {
            searches.push((
                format!("More from {}", artist.name),
                "From what you played last".into(),
                ProviderType::YoutubeMusic,
                artist.name.clone(),
            ));
        }
        // Each row says what it is: the same fixed searches as the Kotlin players without an account.
        searches.extend([
            ("Indie electronic".into(), "Fresh on YouTube Music".into(), ProviderType::YoutubeMusic, "indie electronic music".into()),
            ("New electronic".into(), "Rising on SoundCloud".into(), ProviderType::Soundcloud, "new electronic music".into()),
            ("Ambient and focus".into(), "Long players, no vocals".into(), ProviderType::YoutubeMusic, "ambient focus music".into()),
            ("Lo-fi and remixes".into(), "Uploads and edits".into(), ProviderType::Soundcloud, "lofi remix".into()),
        ]);
        let looks = &self.settings.looks;
        searches.retain(|(_, _, provider, _)| crate::looks::HomePart::of(*provider).is_none_or(|part| looks.shows_home(part)));
        let genres: Vec<(String, String)> = if looks.shows_home(crate::looks::HomePart::Bandcamp) {
            self.settings
                .bandcamp_genres
                .iter()
                .filter_map(|tag| crate::bandcamp::GENRES.iter().find(|(t, _)| t == tag).map(|(t, n)| (t.to_string(), n.to_string())))
                .collect()
        } else {
            vec![]
        };
        self.home = vec![None; searches.len() + genres.len()];
        // Bandcamp's best-sellers in each genre picked, after the searches; they need no yt-dlp.
        for (offset, (tag, name)) in genres.into_iter().enumerate() {
            let slot = searches.len() + offset;
            self.spawn(move || Event::Home {
                id,
                slot,
                row: HomeRow {
                    provider: ProviderType::Bandcamp,
                    title: format!("{name} on Bandcamp"),
                    subtitle: "Best-selling this week".into(),
                    tracks: crate::bandcamp::discover_in(false, Some(&tag)),
                },
            });
        }
        if self.yt_dlp.path.is_none() {
            return;
        }
        if let Some(session) = self.youtube.clone().filter(|_| self.settings.looks.shows_home(crate::looks::HomePart::YoutubeMusic)) {
            self.spawn(move || Event::ServiceLibrary(ServicePiece::YouTubeHome(session.home())));
        }
        for (slot, (title, subtitle, provider, query)) in searches.into_iter().enumerate() {
            let backend = self.backend.clone();
            self.spawn(move || Event::Home {
                id,
                slot,
                row: HomeRow { provider, title, subtitle, tracks: crate::services::search(&backend, provider, &query, 12) },
            });
        }
    }

    fn find_people(&mut self, query: String, list: crate::people::List) {
        let Some((_, token)) = self.account.clone() else { return };
        let id = self.people.id + 1;
        self.people = crate::people::People { query, list, id, loading: true, asked: true, ..Default::default() };
        let path = self.people.path();
        self.spawn(move || Event::PeopleFound { id, result: crate::people::list(&token, &path) });
    }

    fn run_search(&mut self) {
        let text = self.inputs.search.trim().to_string();
        if self.search_kind == SearchKind::Users {
            let list = self.people.list;
            self.find_people(text, list);
            self.open(Page::Search);
            return;
        }
        if self.search_kind == SearchKind::Radio {
            self.search_radio(text);
            self.open(Page::Search);
            return;
        }
        if text.is_empty() {
            return;
        }
        if text.starts_with("http://") || text.starts_with("https://") || crate::sharelink::is_link(&text) {
            self.open_link(text);
            return;
        }
        // As a front-end, Noctorium searches, bangs and all, and its answer comes back as its `search` part.
        if self.noctorium.is_some() && self.search_kind == SearchKind::Music {
            let id = self.fresh_id();
            self.search = SearchState { id, query: text.clone(), mode: None, results: vec![(ProviderType::YoutubeMusic, None)], playlists: None };
            if let Some(noctorium) = &self.noctorium {
                noctorium.command(serde_json::json!({ "type": "search", "query": text }));
            }
            self.open(Page::Search);
            return;
        }
        let parsed = bangs::parse(&text);
        // A line of the words is YouTube Music's to find, whatever service is chosen.
        let lyrics = self.search_kind == SearchKind::Lyrics;
        let mode = if lyrics { SearchMode::YoutubeMusic } else { parsed.mode().unwrap_or(self.settings.search_mode) };
        if !mode.offered_here() {
            self.toast(
                format!("{} needs a sign-in this version does not have yet. Try !ytm or !sc.", mode.display_name()),
                true,
            );
            return;
        }
        let providers: Vec<ProviderType> = if mode == SearchMode::Hybrid {
            let chosen: Vec<ProviderType> = self
                .settings
                .hybrid_search
                .iter()
                .copied()
                .filter(|p| match p {
                    ProviderType::Spotify => crate::spotify::current().is_some(),
                    ProviderType::Vk => crate::vk::current().is_some(),
                    ProviderType::Tidal => crate::services::sessions().tidal.is_some(),
                    _ => true,
                })
                .collect();
            if chosen.is_empty() { crate::services::provider_for(mode) } else { chosen }
        } else {
            crate::services::provider_for(mode)
        };
        let id = self.fresh_id();
        if self.search_kind == SearchKind::Playlists {
            self.search = SearchState { id, query: parsed.query.clone(), mode: Some(mode), results: vec![], playlists: None };
            let query = parsed.query.clone();
            self.spawn(move || Event::Playlists { id, result: crate::artists::search_playlists(&query, 12) });
            self.open(Page::Search);
            return;
        }
        self.search = SearchState {
            id,
            query: parsed.query.clone(),
            mode: Some(mode),
            results: providers.iter().map(|p| (*p, None)).collect(),
            playlists: None,
        };
        for provider in providers {
            let backend = self.backend.clone();
            let (query, matches) = (parsed.query.clone(), self.matches.clone());
            self.spawn(move || Event::Search {
                id,
                provider,
                result: crate::services::search(&backend, provider, &query, 20).map(|found| crate::matching::findable(&matches, found)),
            });
        }
        self.open(Page::Search);
    }

    /// Radio stations for what was typed, in the country chosen. Nothing typed is still a search: the country's --
    /// or the world's -- most listened-to stations, so Radio is something to browse as well as to look things up in.
    /// Bangs belong to the music services and mean nothing here; they are searched as the words they are.
    fn search_radio(&mut self, text: String) {
        let id = self.fresh_id();
        self.radio = RadioSearch { id, query: text.clone(), loading: true, stations: std::mem::take(&mut self.radio.stations), error: None };
        let (radio, country) = (self.radio_browser.clone(), self.radio_country.clone());
        self.spawn(move || Event::Stations { id, result: radio.search(&text, country.as_deref(), 80) });
    }

    /// Music or Radio. The words typed stay, and are searched again as the other kind; radio's countries are
    /// fetched the first time Radio is chosen.
    fn set_search_kind(&mut self, kind: SearchKind) {
        if self.search_kind == kind {
            return;
        }
        self.search_kind = kind;
        if kind == SearchKind::Radio && self.radio_countries.is_empty() {
            let radio = self.radio_browser.clone();
            self.spawn(move || Event::RadioCountries(radio.countries()));
        }
        if let Some(quick) = self.quick.as_mut() {
            // The bar's words, searched as the other kind, at once.
            quick.results = None;
            quick.selected = 0;
            quick.typed_at = Instant::now() - Duration::from_secs(1);
            return;
        }
        if kind == SearchKind::Radio || !self.inputs.search.trim().is_empty() {
            self.run_search();
        }
    }

    fn open_link(&mut self, url: String) {
        if let Some(link) = crate::songfind::tiktok::find_link(&url) {
            self.toast("Finding the TikTok's song…", false);
            let (backend, mpv, folder) = (self.backend.clone(), self.mpv.path.clone(), self.downloads.folder().map(std::path::Path::to_path_buf));
            self.spawn(move || Event::TikTok(crate::songfind::tiktok::find(&link, &backend, mpv.as_deref(), folder.as_deref())));
            return;
        }
        if crate::sharelink::is_link(&url) {
            // A playlist somebody sent: all of it is in the link, so it opens at once.
            let url: String = url.chars().filter(|c| !c.is_whitespace()).collect();
            match crate::sharelink::decode(&url) {
                Some((title, tracks)) => {
                    let playlist = Playlist {
                        id: crate::domain::new_id(),
                        title,
                        provider: ProviderType::Local,
                        owner_name: Some("Shared with you".into()),
                        artwork_url: tracks.iter().find_map(|t| t.artwork_url.clone()),
                        track_count: Some(tracks.len() as i64),
                        tracks,
                        source_url: None,
                    };
                    self.remote.insert(url.clone(), Loadable::Ready(playlist));
                    self.open(Page::Remote(url));
                }
                None => self.toast("That playlist link is damaged or from a newer Noctorium.", true),
            }
            return;
        }
        if !crate::services::recognises(&url) {
            self.toast("That is not a link Noctorium can open.", true);
            return;
        }
        if ytdlp::is_playlist_link(&url) || ytdlp::provider_of(&url).is_none() {
            self.load_remote(&url);
            self.open(Page::Remote(url));
        } else {
            self.toast("Opening the link…", false);
            let backend = self.backend.clone();
            self.spawn(move || Event::Link { result: backend.track(&url) });
        }
    }

    /// An artist's page, read on a thread into the opened lists: see [`crate::artists::load`].
    fn load_remote_artist(&mut self, key: &str, artist: crate::artists::ArtistRef) {
        if matches!(self.remote.get(key), Some(Loadable::Ready(_)) | Some(Loadable::Loading)) {
            return;
        }
        self.remote.insert(key.to_string(), Loadable::Loading);
        let backend = self.backend.clone();
        let url = key.to_string();
        let (for_extras, extras_key) = (artist.clone(), key.to_string());
        self.spawn(move || Event::ArtistExtras { extras: crate::artists::extras(&for_extras), key: extras_key });
        self.spawn(move || Event::Remote { result: crate::artists::load(&backend, &artist), url });
    }

    fn load_remote(&mut self, url: &str) {
        if crate::artists::is_key(url) {
            if let Some(artist) = crate::artists::parse(url) {
                self.load_remote_artist(url, artist);
            }
            return;
        }
        if matches!(self.remote.get(url), Some(Loadable::Ready(_)) | Some(Loadable::Loading)) {
            return;
        }
        if let (Some(noctorium), Some(key)) = (&self.noctorium, self.noctorium_playlists.get(url)) {
            noctorium.command(serde_json::json!({ "type": "openPlaylist", "key": key }));
            self.remote.insert(url.to_string(), Loadable::Loading);
            return;
        }
        self.remote.insert(url.to_string(), Loadable::Loading);
        let backend = self.backend.clone();
        let url = url.to_string();
        let youtube = self.youtube.clone().filter(|_| url.contains("youtube.com") && url.contains("list="));
        if ytdlp::provider_of(&url).is_none() && crate::services::recognises(&url) {
            // A service read through its own interface, on a thread, so the window does not wait.
            let url_for_thread = url.clone();
            self.spawn(move || Event::Remote {
                result: crate::services::open_link(&url_for_thread).unwrap_or_else(|| Err("That link could not be opened.".into())),
                url: url_for_thread,
            });
            return;
        }
        let known = self.service_library.youtube_playlists.iter().find(|p| p.source_url.as_deref() == Some(url.as_str())).cloned();
        self.spawn(move || {
            // Signed in, a YouTube playlist is read as the listener: their private ones open too.
            if let Some(session) = youtube {
                let id = url.split("list=").nth(1).unwrap_or("").split('&').next().unwrap_or("").to_string();
                if let Ok(tracks) = session.playlist_tracks(&id, 500) {
                    if !tracks.is_empty() {
                        let base = known.unwrap_or(Playlist {
                            id: id.clone(),
                            title: "Playlist".into(),
                            provider: ProviderType::YoutubeMusic,
                            owner_name: None,
                            artwork_url: None,
                            tracks: vec![],
                            source_url: Some(url.clone()),
                            track_count: None,
                        });
                        let playlist = Playlist {
                            artwork_url: base.artwork_url.clone().or_else(|| tracks.first().and_then(|t| t.artwork_url.clone())),
                            track_count: Some(tracks.len() as i64),
                            tracks,
                            ..base
                        };
                        return Event::Remote { result: Ok(playlist), url };
                    }
                }
            }
            Event::Remote { result: backend.playlist(&url, 300), url }
        });
    }

    fn open(&mut self, page: Page) {
        if let Page::Playlist(id) = &page {
            self.choose_smart(id);
        }
        let metering = self.page == Page::NowPlaying;
        self.open_page(page);
        // The meter costs mpv something, so it is in the filters only while Now playing shows it.
        if metering != (self.page == Page::NowPlaying) {
            self.engine.set_levels(self.levels());
        }
    }

    /// A mood's or an artist's radio: YouTube Music's radio from a song found for [query], one of the first five when
    /// [pick] is, the first otherwise.
    fn radio_from(&mut self, name: String, query: String, pick: bool) {
        self.radio_out.clear();
        self.toast(format!("Starting {name}…"), false);
        let pick_at = if pick { (store::now_seconds() as usize) % 5 } else { 0 };
        self.spawn(move || {
            let result = crate::ytmusic::search_songs(&query, 5).and_then(|found| {
                let seed = found.get(pick_at.min(found.len().saturating_sub(1))).cloned().ok_or("Nothing found")?;
                let mut songs = vec![seed.clone()];
                songs.extend(crate::ytmusic::radio(&seed.id, 25)?.into_iter().filter(|t| t.id != seed.id));
                Ok(songs)
            });
            Event::RadioFound { name, result }
        });
    }

    /// The listener's own songs, for a radio's familiar share: liked first, then the most played, then the playlists'.
    fn familiar(&self) -> Vec<Track> {
        let mut counts: HashMap<String, (usize, &Track)> = HashMap::new();
        for entry in &self.play_history {
            counts.entry(entry.track.queue_key()).or_insert((0, &entry.track)).0 += 1;
        }
        let mut heard: Vec<(usize, &Track)> = counts.into_values().collect();
        heard.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
        let kept = self.library.playlists.iter().filter(|p| p.smart.is_none()).flat_map(|p| p.tracks.iter());
        self.library.liked.iter().chain(heard.into_iter().map(|(_, t)| t)).chain(kept).cloned().collect()
    }

    /// Chooses a smart playlist's songs afresh, from the history here and the other playlists. Nothing for another kind.
    fn choose_smart(&mut self, id: &str) {
        let Some(rules) = self.library.playlists.iter().find(|p| p.id == id).and_then(|p| p.smart.clone()) else { return };
        let now = store::now_seconds();
        let chosen = crate::smart::tracks(&rules, &self.play_history, &self.library.playlists, |t| self.library.is_liked(t), now, now as u64);
        self.smart_now.insert(id.to_string(), chosen);
    }

    fn open_page(&mut self, page: Page) {
        if self.page != page {
            self.page_opened = Instant::now();
            let previous = std::mem::replace(&mut self.page, page.clone());
            self.history.push(previous);
            if self.history.len() > 50 {
                self.history.remove(0);
            }
        }
        let reads_services = match &page {
            Page::Services => true,
            Page::SettingsAt(at) => at.reads_services(),
            _ => false,
        };
        if reads_services && !self.services.loaded {
            self.services.loaded = true;
            self.spawn(|| Event::DeezerChart(crate::deezer::chart()));
            let storefront = self.settings.apple_storefront.clone();
            self.spawn(move || Event::AppleCharts(crate::applemusic::charts(&storefront)));
            self.spawn(|| Event::BandcampDiscover { newest: false, result: crate::bandcamp::discover(false) });
            self.spawn(|| Event::BandcampDiscover { newest: true, result: crate::bandcamp::discover(true) });
            self.load_deezer_profile();
        }
        if let Page::Remote(url) = &page {
            let url = url.clone();
            self.load_remote(&url);
        }
    }

    // ---- playback ---------------------------------------------------------------------------------

    fn levels(&self) -> Levels {
        let mut levels = levels_for(&self.settings, self.queue.repeat, self.page == Page::NowPlaying && (self.settings.visualiser || self.visualiser_open), self.song_level);
        levels.volume *= self.sleep_fade;
        levels
    }

    fn apply_levels(&self) {
        self.engine.set_levels(self.levels());
        self.save_settings();
    }

    /// Counts what is heard of the song playing -- only while it plays -- and tells the connected services:
    /// now playing as it starts, a scrobble once enough of it has been heard.
    fn track_listening(&mut self) {
        let state = self.engine.state();
        let key = self.loaded.as_ref().map(Track::queue_key);
        if key != self.listening.key || self.generation != self.listening.generation {
            self.record_listen();
            self.listening = Listening {
                key: key.clone(),
                generation: self.generation,
                started_at: store::now_seconds(),
                ..Listening::default()
            };
            if let (Some(track), false) = (self.loaded.clone().filter(|t| !t.provider.is_radio()), self.scrobblers.is_empty()) {
                let scrobble = crate::scrobble::ScrobbleTrack::from(&track, 0);
                for site in self.scrobblers.keys().copied().collect::<Vec<_>>() {
                    self.send_scrobble(site, scrobble.clone(), None);
                }
            }
        }
        let now = Instant::now();
        if state.status == Status::Playing && key.is_some() {
            if let Some(last) = self.listening.last_tick {
                // Bounded, so a frame held up by a sleeping computer does not count the sleep.
                let speed = self.settings.speed.clamp(0.5, 2.0) as f64;
                self.listening.heard_ms += (now.duration_since(last).as_millis().min(2_000) as f64 * speed) as i64;
            }
            self.listening.last_tick = Some(now);
        } else {
            self.listening.last_tick = None;
        }
        let duration = if state.duration_ms > 0 { state.duration_ms } else { 0 };
        if duration > 0 {
            self.listening.duration_ms = duration;
        }
        if self.listening.track.is_none() {
            self.listening.track = self.loaded.clone();
        }
        let due = crate::scrobble::threshold_ms(duration).is_some_and(|t| self.listening.heard_ms >= t);
        let station = self.loaded.as_ref().is_some_and(|t| t.provider.is_radio());
        if due && !station && !self.listening.scrobbled && !self.scrobblers.is_empty() {
            self.listening.scrobbled = true;
            if let Some(track) = self.loaded.clone() {
                let scrobble = crate::scrobble::ScrobbleTrack::from(&track, duration);
                let started_at = self.listening.started_at;
                for site in self.scrobblers.keys().copied().collect::<Vec<_>>() {
                    self.send_scrobble(site, scrobble.clone(), Some(started_at));
                }
            }
        }
    }

    /// Notes the listen just left for the Noctorium account, if enough of it was heard to be one.
    fn record_listen(&mut self) {
        let Some(track) = self.listening.track.clone() else { return };
        if !crate::account::listen_counts(self.listening.heard_ms, self.listening.duration_ms) {
            return;
        }
        if self.settings.keep_history {
            self.play_history.insert(0, store::HistoryEntry { track: track.clone(), played_at: self.listening.started_at });
            self.play_history.truncate(store::HISTORY_LIMIT);
            store::save_history(&self.places, &self.play_history);
        }
        if self.account.is_none() {
            return;
        }
        let artist = track.artist_line();
        self.unreported_plays.push(crate::account::PlayReport {
            client_id: crate::domain::new_id(),
            provider: track.provider.key_name().into(),
            track_id: track.id.clone(),
            title: track.title.clone(),
            artist: if artist.trim().is_empty() { "Unknown artist".into() } else { artist },
            ms_played: self.listening.heard_ms.max(0),
            played_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        });
        self.report_plays();
    }

    fn report_plays(&mut self) {
        let Some((_, token)) = self.account.clone() else { return };
        if self.unreported_plays.is_empty() {
            return;
        }
        let batch: Vec<_> = std::mem::take(&mut self.unreported_plays);
        self.save_unreported_plays();
        self.spawn(move || {
            let ok = crate::account::submit(&batch, &token);
            Event::PlaysReported { sent: batch, ok }
        });
    }

    fn save_unreported_plays(&self) {
        if let Some(path) = self.places.file("plays-queue.json") {
            if let Ok(text) = serde_json::to_string(&self.unreported_plays) {
                let _ = std::fs::write(path, text);
            }
        }
    }

    /// Asks for the Stats page's span afresh.
    fn load_full_stats(&mut self) {
        self.full_stats = None;
        let range = self.stats_range.clone();
        match self.account.clone() {
            Some((_, token)) => self.spawn(move || {
                let result = crate::account::full_stats(&token, &range);
                Event::FullStats(range, result)
            }),
            None => self.full_stats = Some(Err("Sign in to your Noctorium account to see your stats.".into())),
        }
    }

    fn refresh_account_stats(&self) {
        if let Some((_, token)) = self.account.clone() {
            self.spawn(move || Event::AccountStats(crate::account::stats(&token)));
        }
    }

    fn send_scrobble(&self, site: crate::scrobble::Site, track: crate::scrobble::ScrobbleTrack, started_at: Option<i64>) {
        let Some(account) = self.scrobblers.get(&site).cloned() else { return };
        self.spawn(move || {
            let result = crate::scrobble::send(site, &account, &track, started_at);
            // Only a scrobble is worth keeping to send again; a missed "now playing" is out of date anyway.
            let failed = match (result, started_at) {
                (Err(why), Some(at)) => Some((crate::scrobble::Pending { site, track, started_at: at }, why)),
                (Err(why), None) if why.contains("connecting again") => {
                    Some((crate::scrobble::Pending { site, track, started_at: 0 }, why))
                }
                _ => None,
            };
            Event::Scrobbled { site, failed }
        });
    }

    fn save_pending_scrobbles(&self) {
        if let Some(path) = self.places.file("scrobble-queue.json") {
            if let Ok(text) = serde_json::to_string_pretty(&self.pending_scrobbles) {
                let _ = std::fs::write(path, text);
            }
        }
    }

    /// While a Last.fm or Libre.fm connection waits in the browser, asks every two seconds, for two minutes.
    fn poll_authorization(&mut self) {
        let Some(auth) = self.authorizing.as_mut() else { return };
        let Some(token) = auth.token.clone() else { return };
        if auth.asking || auth.asked_at.elapsed() < Duration::from_secs(2) {
            return;
        }
        if auth.attempts >= 60 {
            let site = auth.site;
            self.authorizing = None;
            self.toast(format!("{} was not allowed in time. Connect again to try once more.", site.name()), true);
            return;
        }
        auth.attempts += 1;
        auth.asking = true;
        auth.asked_at = Instant::now();
        let site = auth.site;
        self.host.wake_after(Duration::from_secs(2));
        self.spawn(move || Event::AuthorizationAnswered { site, result: crate::scrobble::complete_authorization(site, &token) });
    }

    /// Keeps the Discord card in step: sent when the song, or playing and pausing, changes, and when the
    /// position has drifted from where the card's clock says it is -- a seek.
    fn update_presence(&mut self) {
        if !self.settings.discord.enabled {
            return;
        }
        let state = self.engine.state();
        let track = self.loaded.clone();
        let key = track.as_ref().map(Track::queue_key);
        let playing = state.status == Status::Playing;
        let now = store::now_seconds();
        let expected_start = now - state.position_ms / 1000;
        let changed = match &self.presence_sent {
            None => true,
            Some((sent_key, sent_playing, sent_start, _)) => {
                *sent_key != key || *sent_playing != playing || (playing && (sent_start - expected_start).abs() > 3)
            }
        };
        if !changed || (track.is_some() && state.status == Status::Loading) {
            return;
        }
        let card = track.as_ref().and_then(|t| {
            let duration = if state.duration_ms > 0 { state.duration_ms } else { t.duration_ms.unwrap_or(0) };
            crate::discord::activity(&self.settings.discord, t, state.position_ms, duration, playing, now)
        });
        self.presence.show(card, self.settings.discord.application());
        self.presence_sent = Some((key, playing, expected_start, Instant::now()));
    }

    /// Tells the Noctorium account what is playing, for the Discord status and Telegram bio its servers show with no
    /// desktop needed: three seconds after the music settles on a song or stops -- so skipping sends only the last --
    /// and again every five minutes while it plays, which keeps Discord's 20-minute session alive. Only when signed in.
    fn update_account_presence(&mut self) {
        let Some((_, token)) = self.account.clone() else { return };
        let state = self.engine.state();
        let playing = matches!(state.status, Status::Playing | Status::Loading);
        let key = self.loaded.as_ref().filter(|_| playing).map(Track::queue_key);
        if self.now_playing_seen.0 != key {
            self.now_playing_seen = (key, Instant::now());
            return;
        }
        if self.now_playing_seen.1.elapsed() < Duration::from_secs(3) {
            return;
        }
        let due = match &self.now_playing_sent {
            // Nothing playing since launch: nothing to clear.
            None => key.is_some(),
            Some((sent, at)) => *sent != key || (key.is_some() && at.elapsed() >= Duration::from_secs(5 * 60)),
        };
        if !due {
            return;
        }
        self.now_playing_sent = Some((key.clone(), Instant::now()));
        let track = key.and(self.loaded.as_ref()).map(|t| {
            let duration = if state.duration_ms > 0 { state.duration_ms } else { t.duration_ms.unwrap_or(0) };
            crate::account::now_playing_track(t, state.position_ms, duration)
        });
        std::thread::spawn(move || crate::account::now_playing(&token, track));
    }

    /// The quick search bar searches once typing has paused for a moment.
    fn run_quick_search(&mut self) {
        let mode = self.settings.search_mode;
        let kind = self.search_kind;
        let Some(quick) = self.quick.as_mut() else { return };
        let text = quick.text.trim().to_string();
        if (text == quick.searched && quick.searched_kind == Some(kind)) || quick.typed_at.elapsed() < Duration::from_millis(400) {
            return;
        }
        quick.searched = text.clone();
        quick.searched_kind = Some(kind);
        quick.results = None;
        if text.is_empty() && kind == SearchKind::Music {
            return;
        }
        self.next_id += 1;
        let id = self.next_id;
        quick.id = id;
        if kind == SearchKind::Radio {
            // Radio with nothing typed is still a list: the most listened-to stations, so Ctrl+F twice is
            // something to pick from.
            let (radio, country) = (self.radio_browser.clone(), self.radio_country.clone());
            self.spawn(move || Event::QuickResults { id, result: radio.search(&text, country.as_deref(), 7) });
            return;
        }
        let parsed = bangs::parse(&text);
        let chosen = if kind == SearchKind::Lyrics { SearchMode::YoutubeMusic } else { parsed.mode().filter(|m| m.offered_here()).unwrap_or(mode) };
        let provider = crate::services::provider_for(chosen).first().copied().unwrap_or(ProviderType::YoutubeMusic);
        let (backend, matches) = (self.backend.clone(), self.matches.clone());
        self.spawn(move || Event::QuickResults {
            id,
            result: crate::services::search(&backend, provider, &parsed.query, 8).map(|found| crate::matching::findable(&matches, found)),
        });
    }

    fn load_vk(&mut self) {
        let Some(session) = crate::vk::current() else { return };
        self.spawn(move || Event::VkLibrary {
            music: session.my_audio(1_000),
            playlists: session.playlists().unwrap_or_default(),
            recommended: session.recommendations().unwrap_or_default(),
        });
    }

    fn tidal_app(&self) -> crate::tidal::App {
        crate::tidal::App {
            client_id: Some(self.settings.tidal_client_id.clone()).filter(|id| !id.is_empty()).unwrap_or_else(|| crate::tidal::BUILT_IN_CLIENT_ID.into()),
            client_secret: crate::secrets::load(&self.places, "tidal.secret").unwrap_or_default(),
        }
    }

    /// Tidal's catalogue, through the listener's own application.
    fn start_tidal_catalogue(&mut self) {
        let app = self.tidal_app();
        if app.reads_catalogue() {
            self.spawn(move || Event::TidalReady { result: crate::tidal::catalogue_token(&app), signed_in: false });
        }
    }

    fn save_spotify_tokens(&self) {
        if let Some(account) = crate::spotify::current() {
            let tokens = account.tokens.lock().unwrap().clone();
            if let Ok(text) = serde_json::to_string(&tokens) {
                crate::secrets::save(&self.places, "spotify.tokens", &text);
            }
        }
    }

    fn load_spotify(&mut self) {
        let Some(account) = crate::spotify::current() else { return };
        let a = account.clone();
        self.spawn(move || Event::SpotifyLibrary(SpotifyPiece::Playlists(a.playlists().unwrap_or_default())));
        let a = account.clone();
        self.spawn(move || Event::SpotifyLibrary(SpotifyPiece::Likes(a.liked_songs(2_000))));
        let a = account.clone();
        self.spawn(move || Event::SpotifyLibrary(SpotifyPiece::Top(a.top_tracks().unwrap_or_default())));
        let a = account.clone();
        self.spawn(move || Event::SpotifyLibrary(SpotifyPiece::Recent(a.recently_played().unwrap_or_default())));
        if self.services.spotify_name.is_none() {
            self.spawn(move || match account.display_name() {
                Ok(name) => Event::SpotifyLibrary(SpotifyPiece::Name(name)),
                Err(why) => Event::SpotifyLibrary(SpotifyPiece::Likes(Err(why))),
            });
        }
    }

    fn load_deezer_profile(&mut self) {
        if let Some(profile) = self.settings.deezer_profile.clone() {
            self.spawn(move || Event::DeezerProfile(crate::deezer::profile(&profile)));
        }
    }

    /// Reads what the signed-in accounts hold, each part on its own thread.
    fn load_service_library(&mut self) {
        if let Some(session) = self.youtube.clone() {
            let s = session.clone();
            self.spawn(move || Event::ServiceLibrary(ServicePiece::YouTubePlaylists(s.playlists().unwrap_or_default())));
            let s = session.clone();
            self.spawn(move || Event::ServiceLibrary(ServicePiece::YouTubeLikes(s.liked_songs(500))));
        }
        if let Some((session, profile)) = self.soundcloud.clone() {
            let (s, id) = (session.clone(), profile.id);
            self.spawn(move || Event::ServiceLibrary(ServicePiece::SoundCloudPlaylists(s.playlists(id).unwrap_or_default())));
            self.spawn(move || Event::ServiceLibrary(ServicePiece::SoundCloudLikes(session.likes(id, 200))));
        }
    }

    fn start_download(&mut self, track: Track) {
        let key = track.queue_key();
        if !track.provider.downloadable() || self.downloads.file_for(&track).is_some() || self.jobs.contains_key(&key) {
            return;
        }
        self.jobs.insert(key.clone(), (format!("Downloading “{}”", track.title), 0.0));
        let (backend, places) = (self.backend.clone(), self.places.clone());
        let (events, ctx) = (self.events.clone(), self.host.clone());
        self.spawn(move || {
            let progress_key = key.clone();
            let progress = |p: f32| {
                let _ = events.send(Event::JobProgress { key: progress_key.clone(), progress: p });
                ctx.wake();
            };
            Event::Downloaded { key, result: crate::downloads::download(&backend, &places, &track, &progress) }
        });
    }

    /// The sleep timer's word for the player bar: "23m", "40s", "End".
    pub fn sleep_label(&self) -> Option<String> {
        match self.sleep? {
            Sleep::EndOfSong => Some("End".into()),
            Sleep::At(at) => {
                let seconds = at.saturating_duration_since(Instant::now()).as_secs() + 1;
                Some(if seconds >= 60 { format!("{}m", seconds.div_ceil(60)) } else { format!("{seconds}s") })
            }
        }
    }

    /// The sleep timer and SponsorBlock, looked at every frame.
    fn watch(&mut self) {
        if let Some(Sleep::At(at)) = self.sleep {
            if Instant::now() >= at {
                self.sleep = None;
                self.engine.set_paused(true);
                self.toast("Sleep timer: paused. Good night.", false);
                if self.sleep_fade < 1.0 {
                    // Back to the volume it was, for whenever the music is played again.
                    self.sleep_fade = 1.0;
                    self.engine.set_levels(self.levels());
                }
            } else if self.settings.sleep_fade_seconds > 0 {
                // Quieter over the timer's last seconds rather than stopping dead.
                let left = at.saturating_duration_since(Instant::now()).as_secs_f32();
                let fade = (left / self.settings.sleep_fade_seconds as f32).clamp(0.0, 1.0);
                if (fade - self.sleep_fade).abs() > 0.02 || (fade == 0.0 && self.sleep_fade != 0.0) {
                    self.sleep_fade = fade;
                    self.engine.set_levels(self.levels());
                }
            }
        }
        if self.settings.sponsorblock && self.loaded.is_some() && !self.in_room() {
            let state = self.engine.state();
            if state.status == Status::Playing {
                if let Some(segment) = self.skipper.skip_from(state.position_ms) {
                    self.engine.seek(segment.end_ms);
                    self.toast(format!("Skipped {}", segment.description()), false);
                }
            }
        }
    }

    /// Moves the playlist whose page is open up the Library: a song played from its page is played from it.
    fn mark_page_played(&mut self) {
        let key = match &self.page {
            Page::Playlist(id) => store::local_key(id),
            Page::Remote(url) => store::remote_key(url),
            _ => return,
        };
        self.library.order.mark_played(key, crate::together::now_ms().max(0) as u64);
        store::save_order(&self.places, &self.library);
    }

    fn play_tracks(&mut self, tracks: Vec<Track>, index: usize) {
        if tracks.is_empty() {
            return;
        }
        // Anything else chosen ends a radio; a radio names itself again once its songs are playing.
        self.radio_now = None;
        self.queue.play_queue(tracks, index);
        self.queue.clear_suggestions();
        self.start_current(0, false);
        self.queue_changed();
    }

    /// Looks up the queue's current song and plays it from `start_ms`.
    fn start_current(&mut self, start_ms: i64, paused: bool) {
        let Some(track) = self.queue.current().cloned() else { return };
        if !track.provider.plays_here() {
            self.toast(format!("{} songs cannot be played by this version yet.", track.provider.display_name()), true);
            return;
        }
        self.resume_at = 0;
        self.play_request += 1;
        let request = self.play_request;
        // "Even out loudness": the song's own gain when it has been measured, set before it starts.
        let level = if self.settings.even_loudness { self.song_cache.levels_store().and_then(|store| crate::levels::level(&store, &crate::songcache::SongCache::stem(&track))) } else { None };
        if self.song_level != level.map(crate::levels::gain_db) {
            self.song_level = level.map(crate::levels::gain_db);
            self.engine.set_levels(self.levels());
        }
        // Kept before it was ever measured: measured now, for its next play.
        if self.settings.even_loudness && level.is_none() {
            if let (Some(file), Some(mpv)) = (self.song_cache.file_for(&track), self.mpv.path.clone()) {
                std::thread::spawn(move || crate::levels::measure(&mpv, &file));
            }
        }
        // A station's stream is played as it is: nothing for yt-dlp to look up, and no end to it.
        if track.provider.is_radio() {
            self.resolving = None;
            self.generation = self.engine.play(track.source_url.clone(), None, 0, paused);
            self.started(track.clone());
            // Radio Browser orders stations by how often they are played, and asks to be told.
            let radio = self.radio_browser.clone();
            self.spawn(move || {
                radio.played(&track);
                Event::Quiet
            });
            return;
        }
        // A downloaded song plays from its file: no lookup, and no network.
        if let Some(file) = self.downloads.file_for(&track) {
            self.resolving = None;
            self.generation = self.engine.play(file.to_string_lossy().into_owned(), None, start_ms, paused);
            self.started(track);
            self.fetch_lyrics_if_open();
            return;
        }
        // Kept whole when it last played: as good as downloaded.
        self.song_cache.set(self.settings.song_cache, self.settings.song_cache_mb);
        if let Some(file) = self.song_cache.file_for(&track) {
            self.resolving = None;
            self.generation = self.engine.play(file.to_string_lossy().into_owned(), None, start_ms, paused);
            self.started(track);
            self.fetch_lyrics_if_open();
            return;
        }
        if track.provider == ProviderType::Spotify && self.settings.spotify_playback == store::SpotifyPlayback::OnSpotify {
            if let Some(account) = crate::spotify::current() {
                self.engine.stop();
                self.loaded = None;
                self.resolving = None;
                let device = self.settings.spotify_device.clone();
                let title = track.title.clone();
                self.spawn(move || Event::ServiceDone { message: account.play(&track.id, &device).map(|_| format!("Playing “{title}” on Spotify")) });
                return;
            }
        }
        self.resolving = Some(track.clone());
        self.engine.stop();
        self.loaded = None;
        let backend = self.backend.clone();
        let matches = self.matches.clone();
        self.spawn(move || {
            // A song from a service that plays only in its own players is matched on YouTube Music first.
            let track = if track.provider.is_reference() {
                match crate::matching::find(&matches, &backend, &track) {
                    Ok(matched) => matched,
                    Err(why) => return Event::Resolved { request, track, start_ms, paused, result: Err(why), note: None },
                }
            } else {
                track
            };
            let result = backend.resolve_audio(&track.source_url);
            // A SoundCloud song SoundCloud will not play here -- locked, Go+ only, not offered in this country, or
            // gone -- is the same song from YouTube Music, said so. Anything else fails in its own words.
            let refusal = match (&result, track.provider) {
                (Err(why), ProviderType::Soundcloud) => crate::soundcloud::refusal(why),
                _ => None,
            };
            if let Some(reason) = refusal {
                let elsewhere = crate::matching::find(&matches, &backend, &track)
                    .and_then(|matched| backend.resolve_audio(&matched.source_url).map(|resolved| (matched, resolved)));
                return match elsewhere {
                    Ok((matched, resolved)) => Event::Resolved {
                        request,
                        track: matched,
                        start_ms,
                        paused,
                        result: Ok(resolved),
                        note: Some(format!("{reason} Playing it from YouTube Music instead.")),
                    },
                    Err(_) => Event::Resolved { request, track, start_ms, paused, result: Err(reason.to_string()), note: None },
                };
            }
            Event::Resolved { request, track, start_ms, paused, result, note: None }
        });
        self.fetch_lyrics_if_open();
    }

    fn started(&mut self, track: Track) {
        self.skipper = crate::sponsorblock::Skipper::default();
        if self.settings.sponsorblock
            && matches!(track.provider, ProviderType::YoutubeMusic | ProviderType::YoutubeVideo)
        {
            let (key, id) = (track.queue_key(), track.id.clone());
            self.spawn(move || Event::Segments { key, segments: crate::sponsorblock::segments_for(&id) });
        }
        self.library.played(&track);
        store::save_recent(&self.places, &self.library);
        self.loaded = Some(track.clone());
        if let Some(url) = track.artwork_url.clone() {
            self.fetch_artwork_colour(url);
        }
        if ytdlp::has_placeholder_artist(&track) {
            let backend = self.backend.clone();
            let unenriched = track.clone();
            self.spawn(move || Event::Enriched(backend.enrich(&unenriched)));
        }
        if self.settings.youtube_history && matches!(track.provider, ProviderType::YoutubeMusic | ProviderType::YoutubeVideo) {
            if let Some(session) = self.youtube.clone() {
                let id = track.id.clone();
                self.spawn(move || {
                    if let Err(why) = session.record_play(&id) {
                        eprintln!("YouTube Music history: {why}");
                    }
                    Event::Quiet
                });
            }
        }
        if self.settings.announce_tracks && (self.window_minimised || !self.host.focused()) {
            crate::platform::announce(&track.title, &track.artist_line());
        }
        self.prefetch_upcoming();
        self.maybe_fetch_radio();
    }

    /// Looks up what plays next while this song plays, so the step to it is immediate.
    fn prefetch_upcoming(&mut self) {
        let Some(next) = self.queue.upcoming().cloned() else { return };
        if !next.provider.playable_here() || !self.prefetched.insert(next.source_url.clone()) {
            return;
        }
        let backend = self.backend.clone();
        // With "Load the next song ahead", the whole of it too, so the step to it starts from the disk.
        let ahead = (self.settings.load_next_ahead && self.settings.song_cache).then(|| {
            let mut cache = self.song_cache.clone();
            cache.set(self.settings.song_cache, self.settings.song_cache_mb);
            cache
        });
        let measure_with = self.settings.even_loudness.then(|| self.mpv.path.clone()).flatten();
        std::thread::spawn(move || {
            backend.prefetch_audio(&next.source_url);
            if let (Some(cache), Ok(found)) = (ahead, backend.resolve_audio(&next.source_url)) {
                if crate::songcache::load_ahead(&cache, &next, &found.url, found.user_agent.as_deref()) == Ok(true) {
                    // Measured before it plays, so it starts at its own level.
                    if let (Some(mpv), Some(file)) = (measure_with, cache.file_for(&next)) {
                        crate::levels::measure(&mpv, &file);
                    }
                }
            }
        });
    }

    /// The playlists were changed here: saved, and, where a Noctorium playlist was among them, synced soon.
    fn playlists_changed(&mut self) {
        self.playlists_version += 1;
        store::save_playlists(&self.places, &self.library);
        if self.settings.playlist_cloud.kind != crate::noctplaylists::CloudKind::None {
            let soon = Instant::now() + std::time::Duration::from_secs(2);
            if self.playlist_sync_at.is_none_or(|at| at > soon) {
                self.playlist_sync_at = Some(soon);
            }
        }
    }

    /// A Noctorium playlist deleted here, remembered so the deletion reaches the other devices -- always later than
    /// the copy deleted was last changed, even where another device's clock ran ahead of this one's.
    fn remember_deleted(&mut self, id: &str, last_changed: i64) {
        let at = (store::now_seconds() * 1000).max(last_changed + 1);
        self.playlist_tombstones.insert(id.to_string(), at);
        crate::noctplaylists::save_tombstones(self.places.file("noctorium-playlists-sync.json").as_deref(), &self.playlist_tombstones);
    }

    /// Whether this computer is signed in to Google Drive for Noctorium playlists.
    pub fn google_signed_in(&self) -> bool {
        crate::secrets::load(&self.places, crate::noctplaylists::GOOGLE_TOKENS).is_some()
    }

    /// Syncs Noctorium playlists with where they are kept, off the window's thread. Nothing when nowhere is chosen.
    fn sync_playlists(&mut self) {
        use crate::noctplaylists::{CloudKind, DriveCloud, FolderCloud};
        let cloud = self.settings.playlist_cloud.clone();
        if cloud.kind == CloudKind::None || self.playlist_sync.syncing {
            return;
        }
        if self.playlist_tombstones.is_empty() {
            self.playlist_tombstones = crate::noctplaylists::load_tombstones(self.places.file("noctorium-playlists-sync.json").as_deref());
        }
        let places = self.places.clone();
        let local = self.library.playlists.clone();
        let tombstones = self.playlist_tombstones.clone();
        let version = self.playlists_version;
        let device = if self.settings.connect_device_name.trim().is_empty() {
            std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "Noctorium Rust".into())
        } else {
            self.settings.connect_device_name.clone()
        };
        self.playlist_sync.syncing = true;
        self.spawn(move || {
            let now = store::now_seconds() * 1000;
            let result = match cloud.kind {
                CloudKind::Folder if cloud.folder.trim().is_empty() => Err("Choose the folder to keep them in.".to_string()),
                CloudKind::Folder => crate::noctplaylists::sync(&mut FolderCloud::new(cloud.folder.trim()), &local, &tombstones, &device, now),
                CloudKind::GoogleDrive => google_token(&places, &cloud).and_then(|token| crate::noctplaylists::sync(&mut DriveCloud::new(token), &local, &tombstones, &device, now)),
                CloudKind::None => Err(String::new()),
            };
            Event::PlaylistsSynced { version, result }
        });
    }

    /// The song the pointer rests on, looked up while it is still being pointed at, so the click that usually
    /// follows plays it at once rather than waiting for yt-dlp. Only when a turn is free: a pointer sweeping
    /// down a list does not leave a queue of lookups behind it.
    fn look_ahead(&mut self, track: Track) {
        if !track.provider.playable_here()
            || track.provider.is_reference()
            || self.downloads.file_for(&track).is_some()
            || self.backend.knows_audio(&track.source_url)
            || self.prefetched.contains(&track.source_url)
        {
            return;
        }
        self.prefetched.insert(track.source_url.clone());
        let backend = self.backend.clone();
        let events = self.events.clone();
        std::thread::spawn(move || {
            if !backend.prefetch_audio_if_free(&track.source_url) {
                // Not looked up after all: the next time the pointer rests on it, try again.
                let _ = events.send(Event::LookAheadMissed(track.source_url));
            }
        });
    }

    /// Autoplay: when the queue is down to its last song, finds songs to carry on with.
    fn maybe_fetch_radio(&mut self) {
        if self.in_room() || !self.settings.autoplay || self.queue.repeat != RepeatMode::Off {
            return;
        }
        let Some(current) = self.queue.current().cloned() else { return };
        if !self.queue.up_next().is_empty() || !current.provider.playable_here() {
            return;
        }
        let seed = current.queue_key();
        if self.queue.suggestions_seed.as_deref() == Some(seed.as_str()) {
            return;
        }
        self.queue.suggestions_seed = Some(seed.clone());
        let backend = self.backend.clone();
        let matches = self.matches.clone();
        let from_youtube = self.settings.autoplay_from == store::AutoplaySource::YoutubeMusic
            && !matches!(current.provider, ProviderType::YoutubeMusic | ProviderType::YoutubeVideo);
        self.spawn(move || {
            // YouTube Music's radio after every song: a song from elsewhere is found there first.
            let seed_track = if from_youtube {
                let matched = if current.provider.is_reference() {
                    crate::matching::find(&matches, &backend, &current).ok()
                } else {
                    backend.search(ProviderType::YoutubeMusic, &format!("{} {}", current.title, current.artist_line()), 1).ok().and_then(|mut f| f.pop())
                };
                matched.unwrap_or(current)
            } else {
                current
            };
            Event::Radio { seed, result: backend.radio(&seed_track, 20) }
        });
    }

    // ---- as a front-end of Noctorium ---------------------------------------------------------------

    /// What an action is as a front-end: a command to Noctorium, which plays. The action back for what is this
    /// window's own: its pages, its looks, its library.
    fn to_noctorium(&mut self, action: Action) -> Option<Action> {
        use crate::remote::wire_track as wire;
        use serde_json::json;
        if self.noctorium.is_none() {
            return Some(action);
        }
        let command = match &action {
            Action::PlayList { tracks, index } if *index < tracks.len() => {
                json!({ "type": "play", "track": wire(&tracks[*index]), "list": tracks.iter().map(wire).collect::<Vec<_>>() })
            }
            Action::PlayShuffled(tracks) if !tracks.is_empty() => {
                let mut tracks = tracks.clone();
                rand::seq::SliceRandom::shuffle(tracks.as_mut_slice(), &mut rand::rng());
                json!({ "type": "play", "track": wire(&tracks[0]), "list": tracks.iter().map(wire).collect::<Vec<_>>() })
            }
            Action::PlayNext(track) => json!({ "type": "playNext", "track": wire(track) }),
            Action::AddToQueue(track) => json!({ "type": "addToQueue", "track": wire(track) }),
            Action::AddAllToQueue(tracks) => json!({ "type": "addToQueue", "tracks": tracks.iter().map(wire).collect::<Vec<_>>() }),
            Action::ToggleLike(track) if !track.provider.is_radio() => {
                // The heart here at once; the like itself, on the service too, is Noctorium's.
                let liked = self.library.toggle_like(track);
                store::save_liked(&self.places, &self.library);
                self.toast(if liked { "Added to Liked songs" } else { "Removed from Liked songs" }, false);
                json!({ "type": "like", "track": wire(track) })
            }
            Action::StartRadio(track) if !track.provider.is_radio() => json!({ "type": "radio", "track": wire(track) }),
            Action::ArtistRadio(name) => json!({ "type": "artistRadio", "name": name }),
            Action::NotForRadio(track) => json!({ "type": "notForRadio", "track": wire(track) }),
            Action::TogglePlay => json!({ "type": "toggle" }),
            Action::Next => json!({ "type": "next" }),
            Action::Previous => json!({ "type": "previous" }),
            Action::Seek(ms) => json!({ "type": "seek", "positionMs": ms }),
            Action::SetVolume(volume) => json!({ "type": "volume", "value": volume.clamp(0.0, 1.0) }),
            Action::ToggleMute => json!({ "type": "mute" }),
            Action::ToggleShuffle => json!({ "type": "shuffle" }),
            Action::CycleRepeat => json!({ "type": "repeat" }),
            Action::Stop => json!({ "type": "stop" }),
            Action::SetSpeed(speed) => json!({ "type": "speed", "value": speed }),
            Action::QueueJump(index) => json!({ "type": "jump", "index": index }),
            Action::QueueRemove(index) => json!({ "type": "removeQueue", "index": index }),
            Action::QueueMove { from, to } => json!({ "type": "moveQueue", "from": from, "to": to }),
            Action::QueueShuffleUpcoming => json!({ "type": "shuffleUpcoming" }),
            Action::QueueClearUpcoming => json!({ "type": "clearUpcoming" }),
            Action::QueueClear => json!({ "type": "clearQueue" }),
            Action::PlaySuggestion(index) => json!({ "type": "playSuggestion", "index": index }),
            Action::KeepSuggestion(index) => json!({ "type": "keepSuggestion", "index": index }),
            Action::RefreshHome => json!({ "type": "refreshHome" }),
            // Not carried over yet: see FRONTEND-GAPS.md.
            Action::MoodRadio(_) | Action::PlayStation(_) | Action::StartRadio(_) | Action::FirstMix | Action::StartRoom | Action::JoinRoom(_) => {
                self.toast("Not in this front end yet. Use it in Noctorium itself.", true);
                return None;
            }
            _ => return Some(action),
        };
        if let Some(noctorium) = &self.noctorium {
            noctorium.command(command);
        }
        None
    }

    /// Shows what Noctorium said: what plays, the queue, its notices.
    fn noctorium_news(&mut self, news: crate::remote::News) {
        use crate::remote::{News, track_in};
        match news {
            News::Part(name, data) if name == "playback" => {
                let (state, track, volume, muted) = crate::remote::playback_in(&data);
                self.engine.mirror(state);
                self.loaded = track;
                if let Some(volume) = volume {
                    self.settings.volume = volume;
                }
                self.settings.muted = muted;
            }
            News::Part(name, data) if name == "queue" => {
                let wire = data["tracks"].as_array().cloned().unwrap_or_default();
                let current = data["currentIndex"].as_i64().unwrap_or(-1);
                // A song from a service this window does not know is left out, and the place counted without it.
                let kept: Vec<(usize, Track)> = wire.iter().enumerate().filter_map(|(i, w)| track_in(w).map(|t| (i, t))).collect();
                let index = kept.iter().position(|(i, _)| *i as i64 == current).map_or(-1, |p| p as isize);
                self.queue.mirror(kept.into_iter().map(|(_, t)| t).collect(), index);
                self.queue.shuffle = data["shuffle"].as_bool().unwrap_or(false);
                self.queue.repeat = match data["repeat"].as_str() {
                    Some("all") => RepeatMode::All,
                    Some("one") => RepeatMode::One,
                    _ => RepeatMode::Off,
                };
                self.queue.suggestions = data["suggestions"].as_array().map(|s| s.iter().filter_map(track_in).collect()).unwrap_or_default();
            }
            News::Part(name, data) if name == "search" => {
                if self.search_kind != SearchKind::Music {
                    return;
                }
                // Its songs, by service in the order they came, as this window's own search has them.
                let mut results: Vec<ProviderResults> = Vec::new();
                for track in crate::remote::tracks_in(&data["tracks"]) {
                    match results.iter_mut().find(|(p, _)| *p == track.provider) {
                        Some((_, Some(Ok(list)))) => list.push(track),
                        _ => results.push((track.provider, Some(Ok(vec![track])))),
                    }
                }
                if results.is_empty() {
                    let loading = data["loading"].as_bool().unwrap_or(false);
                    results.push((ProviderType::YoutubeMusic, (!loading).then(|| Ok(vec![]))));
                }
                self.search.query = data["query"].as_str().unwrap_or_default().to_string();
                self.search.results = results;
            }
            News::Part(name, data) if name == "home" => {
                // Noctorium's rows of songs; this window's own, still coming, are not shown.
                self.home_id += 1;
                let sections = data["sections"].as_array().cloned().unwrap_or_default();
                self.home = sections
                    .iter()
                    .filter_map(|section| {
                        let provider: ProviderType = serde_json::from_value(section["provider"].clone()).ok()?;
                        let tracks = crate::remote::tracks_in(&section["tracks"]);
                        (!tracks.is_empty()).then(|| HomeRow {
                            provider,
                            title: section["title"].as_str().unwrap_or_default().to_string(),
                            subtitle: section["subtitle"].as_str().unwrap_or_default().to_string(),
                            tracks: Ok(tracks),
                        })
                    })
                    .map(Some)
                    .collect();
            }
            News::Part(name, data) if name == "library" => {
                let playlists: Vec<(String, Playlist)> = data["playlists"]
                    .as_array()
                    .map(|all| all.iter().filter_map(|w| Some((w["key"].as_str()?.to_string(), crate::remote::playlist_in(w)?))).collect())
                    .unwrap_or_default();
                self.noctorium_playlists = playlists.iter().filter_map(|(key, p)| Some((p.source_url.clone()?, key.clone()))).collect();
                let of = |wanted: &[ProviderType]| playlists.iter().filter(|(_, p)| wanted.contains(&p.provider)).map(|(_, p)| p.clone()).collect::<Vec<_>>();
                self.service_library.youtube_playlists = of(&[ProviderType::YoutubeMusic, ProviderType::YoutubeVideo]);
                self.service_library.soundcloud_playlists = of(&[ProviderType::Soundcloud]);
                // The playlist opened there, for the page waiting on it here.
                if let Some(open) = crate::remote::playlist_in(&data["open"]).filter(|p| !p.tracks.is_empty()) {
                    if let Some(url) = open.source_url.clone().filter(|u| matches!(self.remote.get(u), Some(Loadable::Loading))) {
                        self.remote.insert(url, Loadable::Ready(open));
                    }
                } else if let Some(why) = data["openError"].as_str() {
                    let waiting: Vec<String> = self.noctorium_playlists.keys().filter(|u| matches!(self.remote.get(*u), Some(Loadable::Loading))).cloned().collect();
                    for url in waiting {
                        self.remote.insert(url, Loadable::Failed(why.to_string()));
                    }
                }
            }
            News::Part(..) => {}            News::Notice(text, bad) => self.toast(text, bad),
            News::Lost => {
                self.engine.mirror(crate::mpv::PlaybackState::default());
                self.loaded = None;
            }
        }
    }

    // ---- listening together -----------------------------------------------------------------------

    pub fn in_room(&self) -> bool {
        self.together_view.is_some()
    }

    /// Whether this listener may play, pause, skip and change the room's queue.
    pub fn may_control(&self) -> bool {
        self.together_view.as_ref().is_some_and(|v| v.room.everyone || v.room.host_id == self.together_me)
    }

    fn enter_room(&mut self, code: Option<String>) {
        self.leave_room();
        let Some(token) = self.account.as_ref().map(|(_, token)| token.clone()) else {
            self.toast("Sign in to your Noctorium account to listen together.", true);
            return;
        };
        self.driving = None;
        let number = self.together_number;
        let (events, host) = (self.events.clone(), self.host.clone());
        self.together = Some(crate::together::Rooms::enter(token, code, move |news| {
            let _ = events.send(Event::Together(number, news));
            host.wake();
        }));
    }

    /// The music plays on here, as this listener's own.
    fn leave_room(&mut self) {
        self.together_number += 1;
        self.together = None;
        self.together_view = None;
        self.together_live = false;
        self.together_sync = Default::default();
        self.together_first = None;
    }

    fn room_news(&mut self, number: u64, news: crate::together::News) {
        use crate::together::News;
        if number != self.together_number {
            return;
        }
        match news {
            News::Joined { my_id } => self.together_me = my_id,
            News::Lost => self.together_live = false,
            News::Refused(why) => self.toast(why, true),
            News::Over(why) => {
                self.leave_room();
                self.toast(why, true);
            }
            News::View(view) => {
                self.together_live = true;
                if self.together_view.as_ref().is_some_and(|v| v.version > view.version) {
                    return;
                }
                let empty = view.room.queue.is_empty();
                self.together_view = Some(*view);
                if let Some((track, at)) = self.together_first.take().filter(|_| empty) {
                    self.add_to_room(track, false, false);
                    if at > 0 {
                        self.room_act(serde_json::json!({ "type": "seek", "positionMs": at }));
                    }
                }
                self.follow_room();
            }
        }
    }

    /// Makes the player what the room is.
    fn follow_room(&mut self) {
        use crate::together::{Do, Doing};
        let (Some(rooms), Some(view)) = (&self.together, &self.together_view) else { return };
        let state = self.engine.state();
        let doing = match state.status {
            Status::Playing if self.loaded.is_some() && state.generation == self.generation => Doing::Playing,
            Status::Paused if self.loaded.is_some() => Doing::Paused,
            _ => Doing::Other,
        };
        let todo = self.together_sync.follow(&view.room, crate::together::now_ms(), rooms.server_now(), doing, state.position_ms);
        for step in todo {
            match step {
                Do::Show { tracks, index } => {
                    self.queue.mirror(tracks, index);
                    self.queue_changed();
                }
                Do::Start(index) => {
                    self.queue.jump_to(index);
                    self.start_current(0, false);
                    self.queue_changed();
                }
                Do::Pause => self.engine.set_paused(true),
                Do::Resume => self.engine.set_paused(false),
                Do::Seek(ms) => self.engine.seek(ms),
                Do::Stop => self.stop(),
            }
        }
    }

    fn room_act(&self, action: serde_json::Value) {
        if let Some(rooms) = &self.together {
            rooms.act(action);
        }
    }

    /// An action only for whoever has the controls.
    fn room_control(&mut self, action: serde_json::Value) {
        if self.may_control() {
            self.room_act(action);
        } else {
            self.toast("Only the host has the controls in this room. You can still add songs.", true);
        }
    }

    fn room_item(&mut self, index: usize, kind: &str, to: Option<usize>) {
        if let Some(item) = self.together_sync.item_at(index) {
            self.room_control(serde_json::json!({ "type": kind, "item": item, "to": to }));
        }
    }

    fn add_to_room(&mut self, track: Track, next: bool, now: bool) {
        if track.provider.is_reference() {
            let (backend, matches) = (self.backend.clone(), self.matches.clone());
            self.spawn(move || match crate::matching::find(&matches, &backend, &track) {
                Ok(track) => Event::TogetherAdd { track, next, now },
                Err(why) => Event::ServiceDone { message: Err(why) },
            });
            return;
        }
        match crate::together::song_of(&track) {
            Some(song) => self.room_act(serde_json::json!({ "type": "add", "track": song, "next": next, "now": now })),
            None => self.toast(format!("A room plays songs from YouTube Music, YouTube and SoundCloud. {} is from {}.", track.title, track.provider.display_name()), true),
        }
    }

    fn room_toggle(&mut self) {
        let Some(room) = self.together_view.as_ref().map(|v| &v.room) else { return };
        let (has_song, playing) = (room.song().is_some(), room.playing);
        let state = self.engine.state();
        if !has_song {
            self.toast("Add a song to start.", false);
        } else if !playing {
            self.room_control(serde_json::json!({ "type": "play" }));
        } else if self.loaded.is_some() && state.status == Status::Paused {
            // Paused here and not in the room: this listener's own pause, undone.
            self.together_sync.catch_up();
            self.engine.set_paused(false);
        } else if self.loaded.is_none() && self.resolving.is_none() {
            self.together_sync.try_again();
            self.follow_room();
        } else if self.may_control() {
            self.room_act(serde_json::json!({ "type": "pause" }));
        } else {
            self.engine.set_paused(true);
        }
    }

    /// What an action is in a room, whose queue and playing are everyone's. The action back for what is the same in one.
    fn in_the_room(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::PlayList { mut tracks, index } if index < tracks.len() => self.add_to_room(tracks.swap_remove(index), false, true),
            Action::PlayNext(track) => self.add_to_room(track, true, false),
            Action::AddToQueue(track) => self.add_to_room(track, false, false),
            Action::AddAllToQueue(tracks) => tracks.into_iter().for_each(|t| self.add_to_room(t, false, false)),
            Action::Seek(ms) => self.room_control(serde_json::json!({ "type": "seek", "positionMs": ms })),
            Action::Stop => {
                self.room_control(serde_json::json!({ "type": "pause" }));
                if self.may_control() {
                    self.room_act(serde_json::json!({ "type": "seek", "positionMs": 0 }));
                }
            }
            Action::QueueJump(index) => self.room_item(index, "jump", None),
            Action::QueueRemove(index) => self.room_item(index, "remove", None),
            Action::QueueMove { from, to } => self.room_item(from, "move", Some(to)),
            Action::PlayShuffled(_) | Action::StartRadio(_) | Action::MoodRadio(_) | Action::ArtistRadio(_) | Action::NotForRadio(_) | Action::PlayStation(_) | Action::ToggleShuffle | Action::CycleRepeat
            | Action::QueueShuffleUpcoming | Action::QueueClearUpcoming | Action::QueueClear | Action::PlaySuggestion(_) => {
                self.toast("That is for your own queue. Leave the room to use it.", true)
            }
            other => return Some(other),
        }
        None
    }

    fn toggle_play(&mut self) {
        if self.in_room() {
            return self.room_toggle();
        }
        let state = self.engine.state();
        match state.status {
            Status::Playing | Status::Loading if self.loaded.is_some() => self.engine.set_paused(true),
            Status::Paused => self.engine.set_paused(false),
            _ if self.resolving.is_some() => {}
            _ => {
                if self.queue.current().is_some() {
                    let at = self.resume_at;
                    self.start_current(at, false);
                }
            }
        }
    }

    fn next(&mut self) {
        if self.in_room() {
            return self.room_control(serde_json::json!({ "type": "next" }));
        }
        if self.queue.next(false).is_some() {
            self.start_current(0, false);
            self.queue_changed();
        }
    }

    fn previous(&mut self) {
        if self.in_room() {
            return self.room_control(serde_json::json!({ "type": "previous" }));
        }
        // A few seconds in, Previous goes back to the start of this song; earlier, to the one before.
        let state = self.engine.state();
        if self.loaded.is_some() && state.position_ms > 4_000 {
            self.engine.seek(0);
            return;
        }
        if self.queue.previous().is_some() {
            self.start_current(0, false);
            self.queue_changed();
        } else if self.loaded.is_some() {
            self.engine.seek(0);
        }
    }

    fn stop(&mut self) {
        self.play_request += 1;
        self.resolving = None;
        self.loaded = None;
        self.engine.stop();
    }

    fn song_ended(&mut self, generation: u64, error: Option<String>, at_ms: i64) {
        if generation != self.generation {
            return;
        }
        if let Some(why) = error {
            let Some(track) = self.loaded.clone() else { return };
            self.loaded = None;
            // Where the next press of play carries on from.
            self.resume_at = at_ms;
            // An address can be refused once it is old or bound to a network the computer has left. Once
            // more, from the service, before anybody is told.
            if self.retried.insert(track.queue_key()) {
                self.backend.forget_audio(&track.source_url);
                self.start_current(at_ms, false);
            } else if at_ms == 0 && matches!(track.provider, ProviderType::YoutubeMusic | ProviderType::YoutubeVideo) {
                // What a refused YouTube stream nearly always means: YouTube changed, and yt-dlp has not.
                self.toast(
                    format!("YouTube refused “{}”. Updating yt-dlp in Settings › Playback tools usually fixes this.", track.title),
                    true,
                );
            } else {
                self.toast(format!("{}: {why}", track.title), true);
            }
            return;
        }
        self.loaded = None;
        if self.sleep == Some(Sleep::EndOfSong) {
            self.sleep = None;
            self.toast("Sleep timer: stopped at the end of the song. Good night.", false);
            return;
        }
        if self.in_room() {
            // What plays next is the room's to say.
            if let Some(item) = self.together_sync.loaded().map(String::from) {
                self.room_act(serde_json::json!({ "type": "ended", "item": item }));
            }
            return;
        }
        if self.queue.next(true).is_some() {
            self.start_current(0, false);
            self.queue_changed();
        }
    }

    /// Starts the next song the crossfade's length before this one ends, for the engine to fade the two together,
    /// and does here what the song's end would otherwise do. Not on repeat-one, in a room, or with the sleep timer
    /// waiting for the end of the song.
    fn crossfade_if_due(&mut self) {
        let state = self.engine.state();
        let fade_ms = self.settings.crossfade_seconds as i64 * 1000;
        if state.generation != self.generation
            || self.crossfaded == Some(self.generation)
            || self.loaded.is_none()
            || !self.queue.has_next()
            || self.settings.repeat == RepeatMode::One
            || self.sleep == Some(Sleep::EndOfSong)
            || self.in_room()
            || !crate::mpv::start_next_now(fade_ms, state.position_ms, state.duration_ms, state.status == Status::Playing)
        {
            return;
        }
        self.crossfaded = Some(self.generation);
        self.loaded = None;
        if self.queue.next(true).is_some() {
            self.start_current(0, false);
            self.queue_changed();
        }
    }

    fn queue_changed(&mut self) {
        self.queue_dirty = Some(Instant::now());
    }

    fn save_queue(&mut self) {
        let position = if self.loaded.is_some() { self.engine.state().position_ms } else { self.resume_at };
        store::save_queue(
            &self.places,
            &store::SavedQueue {
                tracks: self.queue.tracks.clone(),
                current_index: self.queue.current_index,
                position_ms: position,
            },
        );
        self.queue_dirty = None;
    }

    fn save_settings(&self) {
        store::save_settings(&self.places, &self.settings);
    }

    // ---- lyrics and artwork -----------------------------------------------------------------------

    fn fetch_lyrics_if_open(&mut self) {
        if self.settings.lyrics_open {
            self.fetch_lyrics();
        }
    }

    /// Asks for the lyrics of the song playing, unless they are here or on their way.
    pub fn fetch_lyrics(&mut self) {
        let Some(track) = self.queue.current().cloned().filter(|t| !t.provider.is_radio()) else { return };
        let key = track.queue_key();
        if self.lyrics.contains_key(&key) {
            return;
        }
        self.lyrics.insert(key.clone(), Loadable::Loading);
        let preferred = self.settings.lyrics_source;
        self.spawn(move || Event::Lyrics { key, result: lyrics::fetch(&track, preferred) });
    }

    fn fetch_artwork_colour(&mut self, url: String) {
        if self.artwork_colours.contains_key(&url) {
            return;
        }
        let wanted = theme::preset(&self.settings.theme).glow.is_some_and(|g| g.follows_artwork)
            || self.settings.looks.wants_artwork_colour();
        if !wanted {
            return;
        }
        self.artwork_colours.insert(url.clone(), None);
        self.spawn(move || {
            let colour = ureq::get(&url)
                .timeout(Duration::from_secs(15))
                .call()
                .ok()
                .and_then(|r| {
                    let mut bytes = Vec::new();
                    let mut limited = std::io::Read::take(r.into_reader(), 4 << 20);
                    std::io::Read::read_to_end(&mut limited, &mut bytes).ok()?;
                    Some(bytes)
                })
                .and_then(|bytes| theme::artwork_colour(&bytes));
            Event::ArtworkColour { url, colour }
        });
    }

    /// How much of the page the rail and the player hide: less under a Glow theme, whose light should show.
    pub fn panel_opacity(&self) -> f32 {
        if self.glow_colour.is_some() { 0.55 } else { 0.86 }
    }

    /// The song as the listener has it: their own title and artist where they edited them.
    pub fn edited(&self, track: &Track) -> Track {
        match self.track_edits.get(&track.queue_key()) {
            Some(edit) => edit.apply(track),
            None => track.clone(),
        }
    }

    /// The listener's edits on songs about to be played or queued, so the queue, the lyrics and the
    /// scrobbles all use them.
    fn with_edits(&self, action: Action) -> Action {
        if self.track_edits.is_empty() {
            return action;
        }
        let all = |tracks: Vec<Track>| tracks.iter().map(|t| self.edited(t)).collect::<Vec<_>>();
        match action {
            Action::PlayList { tracks, index } => Action::PlayList { tracks: all(tracks), index },
            Action::PlayPicked { tracks, index } => Action::PlayPicked { tracks: all(tracks), index },
            Action::PlayShuffled(tracks) => Action::PlayShuffled(all(tracks)),
            Action::AddAllToQueue(tracks) => Action::AddAllToQueue(all(tracks)),
            Action::PlayNext(track) => Action::PlayNext(self.edited(&track)),
            Action::AddToQueue(track) => Action::AddToQueue(self.edited(&track)),
            Action::StartRadio(track) => Action::StartRadio(self.edited(&track)),
            other => other,
        }
    }

    /// The colour sampled from the cover playing, once it has been.
    pub fn artwork_colour(&self) -> Option<Color32> {
        let track = self.loaded.as_ref().or(self.queue.current())?;
        self.artwork_colours.get(track.artwork_url.as_ref()?).copied().flatten()
    }

    /// The colour of the light the page is lit by now: the cover's for Afterglow, the theme's otherwise.
    pub fn glow_target(&self) -> Option<(Color32, theme::Glow)> {
        let glow = theme::preset(&self.settings.theme).glow?;
        let own = theme::rgb(glow.colour);
        if glow.follows_artwork {
            let cover = self
                .queue
                .current()
                .and_then(|t| t.artwork_url.as_ref())
                .and_then(|url| self.artwork_colours.get(url).copied().flatten());
            return Some((cover.unwrap_or(own), glow));
        }
        Some((own, glow))
    }

    // ---- events -----------------------------------------------------------------------------------

    fn receive(&mut self) {
        while let Ok(event) = self.receiver.try_recv() {
            self.handle(event);
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Search { id, provider, result } => {
                if id == self.search.id {
                    if let Some(slot) = self.search.results.iter_mut().find(|(p, _)| *p == provider) {
                        slot.1 = Some(result);
                    }
                }
            }
            Event::Playlists { id, result } => {
                if id == self.search.id {
                    self.search.playlists = Some(result);
                }
            }
            // The song, or the sound nobody knew (kept as a download, named by its caption), goes into "From TikTok".
            Event::TikTok(result) => {
                let track = match result {
                    Ok(crate::songfind::tiktok::Outcome::Song(track)) => track,
                    Ok(crate::songfind::tiktok::Outcome::Kept(kept)) => {
                        let track = kept.track.clone();
                        self.downloads.add(kept);
                        track
                    }
                    Err(why) => return self.toast(why, true),
                };
                let from = crate::songfind::tiktok::FROM_TIKTOK;
                if !self.library.playlists.iter().any(|p| p.title == from && p.smart.is_none()) {
                    self.library.playlists.push(LocalPlaylist::create(from, store::now_seconds()));
                }
                let playlist = self.library.playlists.iter_mut().find(|p| p.title == from && p.smart.is_none()).unwrap();
                if !playlist.tracks.iter().any(|t| t.queue_key() == track.queue_key()) {
                    playlist.tracks.push(track.clone());
                    playlist.touch();
                }
                let id = playlist.id.clone();
                self.playlists_changed();
                self.toast(format!("“{}” is in {from}", track.title), false);
                self.open(Page::Playlist(id));
            }
            Event::ArtistExtras { key, extras } => {
                self.artist_extras.insert(key, extras);
            }
            Event::Home { id, slot, row } => {
                if self.noctorium.is_none() && id == self.home_id && slot < self.home.len() {
                    self.home[slot] = Some(row);
                }
            }
            Event::Resolved { request, track, start_ms, paused, result, note } => {
                if request != self.play_request {
                    return;
                }
                self.resolving = None;
                match result {
                    Ok(resolved) => {
                        // Room made first, then kept as it plays.
                        self.song_cache.set(self.settings.song_cache, self.settings.song_cache_mb);
                        let keep = self.song_cache.target_for(&track);
                        if keep.is_some() {
                            let cache = self.song_cache.clone();
                            std::thread::spawn(move || cache.trim());
                        }
                        self.generation = self.engine.play_keeping(resolved.url, resolved.user_agent, start_ms, paused, keep);
                        self.started(track);
                        if let Some(note) = note {
                            self.toast(note, false);
                        }
                    }
                    Err(why) => {
                        self.resume_at = start_ms;
                        self.toast(format!("{}: {why}", track.title), true);
                    }
                }
            }
            Event::Engine(EngineEvent::Ended { generation, error, at_ms }) => self.song_ended(generation, error, at_ms),
            Event::Noctorium(news) => self.noctorium_news(news),
            Event::Remote { url, result } => {
                let loaded = match result {
                    Ok(playlist) => Loadable::Ready(playlist),
                    Err(why) => Loadable::Failed(why),
                };
                // A followed playlist keeps what it was last read as, for its card.
                if let Loadable::Ready(playlist) = &loaded {
                    if let Some(followed) = self.library.followed.iter_mut().find(|p| p.source_url.as_deref() == Some(&url)) {
                        followed.title = playlist.title.clone();
                        followed.artwork_url = playlist.artwork_url.clone();
                        followed.track_count = playlist.track_count;
                        store::save_followed(&self.places, &self.library);
                    }
                }
                self.remote.insert(url, loaded);
            }
            Event::Link { result } => match result {
                Ok(track) => self.play_tracks(vec![track], 0),
                Err(why) => self.toast(why, true),
            },
            Event::RadioFound { name, result } => {
                let found = result.unwrap_or_default();
                let list = crate::moods::mix(found, self.familiar(), self.settings.radio_mix, &self.radio_out);
                if list.is_empty() {
                    return self.toast(format!("Nothing came back for {name}. Is the internet there?"), true);
                }
                self.play_tracks(list, 0);
                self.radio_now = Some(name);
            }
            Event::Radio { seed, result } => {
                if self.queue.suggestions_seed.as_deref() != Some(seed.as_str()) {
                    return;
                }
                match result {
                    Ok(mut tracks) => {
                        if self.settings.autoplay_avoid_recent {
                            // What was played lately stays out, unless that would leave nothing.
                            let recent: std::collections::HashSet<String> = self.library.recent.iter().take(60).map(Track::queue_key).collect();
                            let fresh: Vec<Track> = tracks.iter().filter(|t| !recent.contains(&t.queue_key())).cloned().collect();
                            if !fresh.is_empty() {
                                tracks = fresh;
                            }
                        }
                        // In a radio, its thumbs down stay out and its share of the listener's own songs goes in.
                        if self.radio_now.is_some() {
                            tracks = crate::moods::mix(tracks, self.familiar(), self.settings.radio_mix, &self.radio_out);
                        }
                        self.queue.set_suggestions(seed, tracks);
                        self.prefetch_upcoming();
                    }
                    Err(why) => eprintln!("Autoplay found nothing: {why}"),
                }
            }
            Event::Lyrics { key, result } => {
                let loaded = match result {
                    Ok(found) => Loadable::Ready(found),
                    Err(why) => Loadable::Failed(why),
                };
                self.lyrics.insert(key, loaded);
            }
            Event::Enriched(track) => {
                let key = track.queue_key();
                for slot in self.queue.tracks.iter_mut().chain(self.library.recent.iter_mut()) {
                    if slot.queue_key() == key {
                        *slot = track.clone();
                    }
                }
                if self.loaded.as_ref().is_some_and(|t| t.queue_key() == key) {
                    self.loaded = Some(track);
                }
                store::save_recent(&self.places, &self.library);
            }
            Event::ArtworkColour { url, colour } => {
                self.artwork_colours.insert(url, colour);
            }
            Event::ToolProgress(tool, progress) => self.tool_mut(tool).installing = Some(progress),
            Event::ToolDone { tool, result } => {
                self.tool_mut(tool).installing = None;
                match result {
                    Ok(message) => {
                        self.toast(message, false);
                        let path = tools::find(tool, &self.places);
                        match tool {
                            Tool::YtDlp => {
                                self.backend.set_path(path.clone());
                                self.yt_dlp.path = path;
                                self.load_home();
                            }
                            Tool::Mpv => {
                                self.engine.set_path(path.clone());
                                self.mpv.path = path;
                            }
                        }
                        self.read_tool_versions();
                    }
                    Err(why) => self.toast(why, true),
                }
            }
            Event::ShowWindow => {
                self.host.command(host::WindowCommand::Show);
                self.host.command(host::WindowCommand::Minimise(false));
                self.host.command(host::WindowCommand::Focus);
            }
            Event::Update(newer) => {
                self.checking_update = false;
                match &newer {
                    // Fetched, checked and put in place by itself, where it can be.
                    Some(found) if self.settings.auto_update && found.package.is_some() && self.update_ready.as_deref() != Some(found.version.as_str()) => {
                        if !self.installing_update {
                            self.installing_update = true;
                            let package = found.package.clone().unwrap();
                            let version = found.version.clone();
                            self.spawn(move || Event::UpdateStaged(crate::update::stage(&package).map(|()| version)));
                        }
                    }
                    Some(found) if self.update_ready.as_deref() != Some(found.version.as_str()) => {
                        self.toast(format!("Noctorium {} is out. Settings › Updates installs it.", found.version), false);
                    }
                    _ => {}
                }
                self.newer = newer;
            }
            Event::PlaylistsSynced { version, result } => {
                self.playlist_sync.syncing = false;
                match result {
                    // Changed here while it ran: what it found is left, and it goes again with the change.
                    Ok(_) if version != self.playlists_version => self.playlist_sync_at = Some(Instant::now()),
                    Ok(merge) => {
                        self.playlist_tombstones = merge.tombstones;
                        crate::noctplaylists::save_tombstones(self.places.file("noctorium-playlists-sync.json").as_deref(), &self.playlist_tombstones);
                        if merge.local != self.library.playlists {
                            self.library.playlists = merge.local;
                            store::save_playlists(&self.places, &self.library);
                        }
                        self.playlist_sync.problem = None;
                        self.playlist_sync.last_synced_ms = Some(store::now_seconds() * 1000);
                    }
                    Err(why) => self.playlist_sync.problem = Some(why),
                }
            }
            Event::GoogleSignedIn(result) => {
                self.playlist_sync.signing_in = false;
                match result {
                    Ok(tokens) => {
                        if let Ok(text) = serde_json::to_string(&tokens) {
                            crate::secrets::save(&self.places, crate::noctplaylists::GOOGLE_TOKENS, &text);
                        }
                        self.playlist_sync.problem = None;
                        self.playlist_sync_at = Some(Instant::now());
                        self.toast("Signed in to Google Drive", false);
                    }
                    Err(why) => self.playlist_sync.problem = Some(why),
                }
            }
            Event::LookAheadMissed(source_url) => {
                self.prefetched.remove(&source_url);
            }
            Event::UpdateStaged(result) => {
                self.installing_update = false;
                match result {
                    Ok(version) => {
                        self.toast(format!("Noctorium {version} is installed. It opens next time, or restart from Settings › Updates."), false);
                        self.update_ready = Some(version);
                    }
                    Err(why) => self.toast(format!("The update could not be installed: {why}"), true),
                }
            }
            Event::Scrobbled { site, failed } => match failed {
                None => {
                    // Sent: whatever waited for this site goes now.
                    let waiting: Vec<_> = self.pending_scrobbles.iter().filter(|p| p.site == site).cloned().collect();
                    if !waiting.is_empty() {
                        self.pending_scrobbles.retain(|p| p.site != site);
                        self.save_pending_scrobbles();
                        for pending in waiting {
                            self.send_scrobble(site, pending.track, Some(pending.started_at));
                        }
                    }
                }
                Some((pending, why)) => {
                    if why.contains("connecting again") {
                        self.scrobblers.remove(&site);
                        crate::secrets::forget(&self.places, site.secret_name());
                        self.toast(why, true);
                    } else if !self.pending_scrobbles.contains(&pending) {
                        self.pending_scrobbles.push(pending);
                        self.pending_scrobbles.truncate(500);
                        self.save_pending_scrobbles();
                    }
                }
            },
            Event::AuthorizationBegun { site, result } => {
                let Some(auth) = self.authorizing.as_mut().filter(|a| a.site == site) else { return };
                match result {
                    Ok((token, url)) => {
                        open_externally(&url);
                        auth.token = Some(token);
                        auth.url = Some(url);
                        auth.asked_at = Instant::now();
                    }
                    Err(why) => {
                        self.authorizing = None;
                        self.toast(why, true);
                    }
                }
            }
            Event::AuthorizationAnswered { site, result } => {
                let Some(auth) = self.authorizing.as_mut().filter(|a| a.site == site) else { return };
                auth.asking = false;
                if let Ok((username, key)) = result {
                    let account = crate::scrobble::Account { username: username.clone(), secret: key };
                    if let Ok(text) = serde_json::to_string(&account) {
                        crate::secrets::save(&self.places, site.secret_name(), &text);
                    }
                    self.save_scrobbler_to_account(site, account.clone(), None);
                    self.scrobblers.insert(site, account);
                    self.authorizing = None;
                    self.toast(format!("{} connected as {username}", site.name()), false);
                }
            }
            Event::ListenBrainzChecked { token, result } => match result {
                Ok(username) => {
                    let account = crate::scrobble::Account { username: username.clone(), secret: token };
                    if let Ok(text) = serde_json::to_string(&account) {
                        crate::secrets::save(&self.places, crate::scrobble::Site::ListenBrainz.secret_name(), &text);
                    }
                    self.save_scrobbler_to_account(crate::scrobble::Site::ListenBrainz, account.clone(), None);
                    self.scrobblers.insert(crate::scrobble::Site::ListenBrainz, account);
                    self.toast(format!("ListenBrainz connected as {username}"), false);
                }
                Err(why) => self.toast(why, true),
            },
            Event::SignedIn { provider, result } => {
                if self.signing_in == Some(provider) {
                    self.signing_in = None;
                }
                match result {
                    Ok(SignedIn::YouTube(session, name)) => {
                        crate::secrets::save(&self.places, "youtube.cookies", &session.cookies);
                        crate::secrets::save(&self.places, "youtube.name", &name);
                        self.toast(format!("Signed in to YouTube Music as {name}"), false);
                        self.youtube = Some(session);
                        self.youtube_name = Some(name);
                        self.load_service_library();
                        self.load_home();
                    }
                    Ok(SignedIn::SoundCloud(session, profile)) => {
                        let fresh = self.soundcloud.is_none() && crate::secrets::load(&self.places, "soundcloud.token").as_deref() != Some(session.token.as_str());
                        crate::secrets::save(&self.places, "soundcloud.token", &session.token);
                        if fresh {
                            self.toast(format!("Signed in to SoundCloud as {}", profile.name), false);
                        }
                        self.soundcloud = Some((session, profile));
                        self.load_service_library();
                    }
                    Err(why) => self.toast(why, true),
                }
            }
            Event::ServiceLibrary(piece) => match piece {
                ServicePiece::YouTubePlaylists(_) | ServicePiece::SoundCloudPlaylists(_) if self.noctorium.is_some() => {}
                ServicePiece::YouTubePlaylists(p) => self.service_library.youtube_playlists = p,
                ServicePiece::YouTubeLikes(l) => self.service_library.youtube_likes = Some(l),
                ServicePiece::SoundCloudPlaylists(p) => self.service_library.soundcloud_playlists = p,
                ServicePiece::SoundCloudLikes(l) => self.service_library.soundcloud_likes = Some(l),
                ServicePiece::YouTubeHome(Ok(shelves)) if !shelves.is_empty() => {
                    // The account's own home page takes the place of the fixed rows.
                    let keep: Vec<Option<HomeRow>> = self.home.iter().take(1).cloned().collect();
                    let mine: Vec<Option<HomeRow>> = shelves
                        .into_iter()
                        .take(8)
                        .map(|(title, tracks)| Some(HomeRow { provider: ProviderType::YoutubeMusic, title, subtitle: "On your YouTube Music".into(), tracks: Ok(tracks) }))
                        .collect();
                    self.home = mine.into_iter().chain(keep.into_iter().filter(|r| r.as_ref().is_some_and(|r| r.title.starts_with("More from")))).collect();
                    self.home_id += 1;
                }
                ServicePiece::YouTubeHome(_) => {}
            },
            Event::LinkedScrobblers(token, Ok(linked)) => {
                // What the account has and this program has not, connected here; what this program has and the account
                // has not, saved to it. Disconnecting here later leaves the account's link alone.
                use crate::scrobble::{Account, Site};
                let wanted = [(Site::LastFm, linked.last_fm), (Site::ListenBrainz, linked.listen_brainz)];
                for (site, link) in wanted {
                    match (link, self.scrobblers.get(&site).cloned()) {
                        (Some((username, secret)), None) => {
                            if site == Site::LastFm && !crate::scrobble::own_application() {
                                continue;
                            }
                            let account = Account { username: username.clone(), secret };
                            if let Ok(text) = serde_json::to_string(&account) {
                                crate::secrets::save(&self.places, site.secret_name(), &text);
                            }
                            self.scrobblers.insert(site, account);
                            self.toast(format!("{} connected from your Noctorium account as {username}", site.name()), false);
                        }
                        (None, Some(here)) => self.save_scrobbler_to_account(site, here, Some(token.clone())),
                        _ => {}
                    }
                }
            }
            Event::LinkedScrobblers(_, Err(_)) => {}
            Event::AccountBrowserCode(result) => {
                self.account_busy = false;
                match result {
                    Ok(start) => {
                        open_externally(&start.url);
                        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                        let (waiting, stop) = (start.clone(), cancelled.clone());
                        self.account_browser = Some((start, cancelled));
                        self.spawn(move || match crate::account::wait_for_device_sign_in(&waiting, &stop) {
                            Ok(Some(signed_in)) => Event::AccountSignedIn { result: Ok(signed_in), quietly: false },
                            // Cancelled: said quietly, and ignored below if a newer wait has begun.
                            Ok(None) => Event::AccountSignedIn { result: Err(String::new()), quietly: true },
                            Err(why) => Event::AccountSignedIn { result: Err(why), quietly: false },
                        });
                    }
                    Err(why) => self.toast(why, true),
                }
            }
            Event::AccountProfile { action, result } => {
                self.account_busy = false;
                match result {
                    Err(why) if why.is_empty() => {}
                    Err(why) => self.toast(why, true),
                    Ok(_) if action == "code" => self.toast("Sent. Check Telegram for the code.", false),
                    Ok(_) if action == "delete" => {
                        self.perform(Action::AccountSignOut);
                        self.toast("Your Noctorium account is deleted", false);
                    }
                    Ok(answer) => {
                        if let Some((user, token)) = &mut self.account {
                            if let Some(name) = answer["name"].as_str() {
                                user.display_name = name.into();
                            }
                            if let Some(email) = answer["email"].as_str() {
                                user.email = email.into();
                            }
                            if let Some(username) = answer["username"].as_str() {
                                user.username = Some(username.into());
                            }
                            if let Some(private) = answer["private"].as_bool() {
                                user.private = private;
                            }
                            if answer.get("avatarUrl").is_some() {
                                user.avatar_url = answer["avatarUrl"].as_str().map(String::from);
                            }
                            // An email or password change ended every sign-in: this one carries on with the new token.
                            if let Some(fresh) = answer["token"].as_str().filter(|t| !t.is_empty()) {
                                *token = fresh.into();
                                crate::secrets::save(&self.places, "noctorium.token", fresh);
                            }
                        }
                        let inputs = &mut self.inputs;
                        inputs.account_rename = None;
                        inputs.account_username = None;
                        for field in [&mut inputs.account_new_email, &mut inputs.account_new_password, &mut inputs.account_current, &mut inputs.account_code] {
                            field.clear();
                        }
                        self.toast("Saved to your Noctorium account", false);
                    }
                }
            }
            Event::AccountVerify(asked) => {
                self.account_busy = false;
                if let Some(words) = &asked.message {
                    self.toast(words.clone(), true);
                }
                self.account_verify = Some(asked);
            }
            Event::AccountSignedIn { result, quietly } => {
                self.account_busy = false;
                if result.is_ok() {
                    self.account_verify = None;
                }
                if !(quietly && result.as_ref().is_err_and(String::is_empty)) {
                    self.account_browser = None;
                }
                match result {
                    Ok((user, token)) => {
                        // Connect's key comes with the account: every device of the listener's has the same.
                        let for_key = token.clone();
                        self.spawn(move || Event::ConnectKey(crate::account::connect_key(&for_key)));
                        crate::secrets::save(&self.places, "noctorium.token", &token);
                        if !quietly {
                            let for_links = token.clone();
                            self.spawn(move || {
                                let linked = crate::account::scrobblers(&for_links);
                                Event::LinkedScrobblers(for_links, linked)
                            });
                            self.toast(format!("Signed in to Noctorium as {}", user.display_name), false);
                        }
                        self.account = Some((user, token));
                        self.refresh_account_stats();
                        self.report_plays();
                    }
                    Err(why) => {
                        if why.contains("signing in again") {
                            crate::secrets::forget(&self.places, "noctorium.token");
                        }
                        if !quietly || why.contains("signing in again") {
                            self.toast(why, true);
                        }
                    }
                }
            }
            Event::DeezerChart(result) => self.services.deezer_chart = Some(result),
            Event::AppleCharts(result) => self.services.apple_charts = Some(result),
            Event::VkSignedIn(result) => {
                self.services.vk_signing_in = false;
                match result {
                    Ok((cookies, name)) => {
                        let fresh = self.services.vk_name.is_none();
                        let kept = serde_json::json!({"p": cookies.p, "remixsid": cookies.remixsid}).to_string();
                        crate::secrets::save(&self.places, "vk.cookies", &kept);
                        crate::vk::set_current(Some(crate::vk::Session::new(cookies)));
                        if fresh {
                            self.toast(format!("Signed in to VK as {name}"), false);
                        }
                        self.services.vk_name = Some(name);
                        self.load_vk();
                    }
                    Err(why) => self.toast(why, true),
                }
            }
            Event::VkLibrary { music, playlists, recommended } => {
                self.services.vk_music = Some(music);
                self.services.vk_playlists = playlists;
                self.services.vk_recommended = recommended;
            }
            Event::AppleSignedIn(result) => match result {
                Ok((token, library)) => {
                    crate::secrets::save(&self.places, "applemusic.token", &token);
                    {
                        let mut sessions = crate::services::sessions();
                        sessions.apple_token = Some(token);
                        sessions.apple_storefront = library.storefront.clone();
                    }
                    if !self.services.apple_signed_in {
                        self.toast("Apple Music library read", false);
                    }
                    self.services.apple_signed_in = true;
                    self.settings.apple_storefront = library.storefront;
                    self.save_settings();
                    self.services.apple_library = Some(Ok((library.playlists, library.songs)));
                }
                Err(why) => {
                    if self.services.apple_signed_in || crate::services::sessions().apple_token.is_none() {
                        self.toast(why.clone(), true);
                    }
                    self.services.apple_library = Some(Err(why));
                }
            },
            Event::TidalReady { result, signed_in } => {
                self.services.tidal_signing_in = false;
                match result {
                    Ok(tokens) => {
                        if signed_in {
                            if let Ok(text) = serde_json::to_string(&tokens) {
                                crate::secrets::save(&self.places, "tidal.tokens", &text);
                            }
                        }
                        let session = crate::tidal::Session {
                            app: self.tidal_app(),
                            tokens: std::sync::Arc::new(std::sync::Mutex::new(tokens)),
                            country: "US".into(),
                        };
                        crate::services::sessions().tidal = Some(session.clone());
                        self.services.tidal_ready = true;
                        if signed_in {
                            self.spawn(move || {
                                Event::TidalCollection(session.me().and_then(|(id, name, country)| {
                                    let session = crate::tidal::Session { country, ..session };
                                    crate::services::sessions().tidal = Some(session.clone());
                                    session.collection(&id).map(|(tracks, playlists)| (name, tracks, playlists))
                                }))
                            });
                        }
                    }
                    Err(why) => self.toast(why, true),
                }
            }
            Event::TidalCollection(result) => match result {
                Ok((name, tracks, playlists)) => {
                    self.services.tidal_name = Some(name);
                    self.services.tidal_collection = Some(Ok((tracks, playlists)));
                }
                Err(why) => {
                    self.toast(why.clone(), true);
                    self.services.tidal_collection = Some(Err(why));
                }
            },
            Event::SpotifySignedIn(result) => {
                self.services.spotify_signing_in = false;
                match result {
                    Ok((tokens, name)) => {
                        crate::spotify::set_current(Some(crate::spotify::Account::new(tokens)));
                        self.save_spotify_tokens();
                        self.toast(format!("Signed in to Spotify as {name}"), false);
                        self.services.spotify_name = Some(name);
                        self.load_spotify();
                    }
                    Err(why) => self.toast(why, true),
                }
            }
            Event::SpotifyLibrary(piece) => {
                match piece {
                    SpotifyPiece::Name(name) => self.services.spotify_name = Some(name),
                    SpotifyPiece::Playlists(p) => self.services.spotify_playlists = p,
                    SpotifyPiece::Likes(l) => {
                        if let Err(why) = &l {
                            if why.contains("signing in again") {
                                self.toast(why.clone(), true);
                            }
                        }
                        self.services.spotify_likes = Some(l);
                    }
                    SpotifyPiece::Top(t) => self.services.spotify_top = t,
                    SpotifyPiece::Recent(t) => self.services.spotify_recent = t,
                }
                // A refresh along the way may have brought new tokens; Spotify retires the old ones.
                self.save_spotify_tokens();
            }
            Event::SpotifyImported(result) => match result {
                Ok(export) => {
                    let (made, updated) = crate::spotify::import_into(export, &mut self.library.playlists, store::now_seconds());
                    store::save_playlists(&self.places, &self.library);
                    self.toast(format!("Spotify's data imported: {made} playlists made, {updated} brought up to date."), false);
                }
                Err(why) => self.toast(why, true),
            },
            Event::BandcampDiscover { newest, result } => {
                if newest {
                    self.services.bandcamp_new = Some(result);
                } else {
                    self.services.bandcamp_top = Some(result);
                }
            }
            Event::DeezerProfile(result) => {
                if let Err(why) = &result {
                    self.toast(why.clone(), true);
                }
                self.services.deezer_profile = Some(result);
            }
            Event::FullStats(range, result) => {
                // Only the span still asked for: a slow answer for one clicked past is dropped.
                if range == self.stats_range {
                    self.full_stats = Some(result);
                }
            }
            Event::AccountStats(result) => {
                if let Ok(stats) = result {
                    self.account_stats = Some(stats);
                }
            }
            Event::PlaysReported { sent, ok } => {
                if ok {
                    self.refresh_account_stats();
                } else {
                    // Kept for the next attempt, newest last, and not without end.
                    let mut kept = sent;
                    kept.append(&mut self.unreported_plays);
                    self.unreported_plays = kept;
                    let excess = self.unreported_plays.len().saturating_sub(1000);
                    self.unreported_plays.drain(..excess);
                }
                self.save_unreported_plays();
            }
            Event::YouTubeChanged { message, url, gone } => {
                let worked = message.is_ok();
                match message {
                    Ok(text) => self.toast(text, false),
                    Err(why) => self.toast(why, true),
                }
                if worked {
                    if let Some(url) = url {
                        self.remote.remove(&url);
                        let showing = self.page == Page::Remote(url.clone());
                        if gone && showing {
                            self.perform(Action::Back);
                        } else if showing {
                            self.load_remote(&url);
                        }
                    }
                    self.load_service_library();
                }
            }
            Event::Quiet => {}
            Event::Artist { video_id, result } => {
                self.artists.insert(video_id, match result {
                    Ok(artist) => Loadable::Ready(artist),
                    Err(why) => Loadable::Failed(why),
                });
            }
            Event::ConnectAdded { address, result, quiet } => match result {
                Ok(peer) if !quiet => self.toast(format!("Found {} at {address}", peer.name), false),
                Ok(_) => {}
                Err(why) if !quiet => self.toast(why, true),
                Err(_) => {}
            },
            Event::Diagnostics(checks) => self.diagnostics = Some(Loadable::Ready(checks)),
            Event::UpdateStarted(result) => {
                self.installing_update = false;
                match result {
                    Ok(()) => {
                        self.toast("The installer has started. Noctorium closes so it can be replaced.", false);
                        self.quitting = true;
                        self.host.command(host::WindowCommand::Close);
                    }
                    Err(why) => self.toast(why, true),
                }
            }
            Event::SpotifyDevices(result) => self.spotify_devices = Some(result),
            Event::Related { key, result } => {
                self.related.insert(key, match result {
                    Ok(tracks) => Loadable::Ready(tracks),
                    Err(why) => Loadable::Failed(why),
                });
            }
            Event::ServiceDone { message } => match message {
                Ok(text) => self.toast(text, false),
                Err(why) => self.toast(why, true),
            },
            Event::Stations { id, result } => {
                if id == self.radio.id {
                    self.radio.loading = false;
                    match result {
                        Ok(stations) => {
                            self.radio.stations = stations;
                            self.radio.error = None;
                        }
                        Err(why) => {
                            self.radio.stations.clear();
                            self.radio.error = Some(why);
                        }
                    }
                }
            }
            Event::RadioCountries(result) => match result {
                Ok(countries) => self.radio_countries = countries,
                Err(why) => eprintln!("Radio countries: {why}"),
            },
            Event::QuickResults { id, result } => {
                if let Some(quick) = self.quick.as_mut().filter(|q| q.id == id) {
                    quick.results = Some(result);
                    quick.selected = 0;
                }
            }
            Event::JobProgress { key, progress } => {
                if let Some(job) = self.jobs.get_mut(&key) {
                    job.1 = progress;
                }
            }
            Event::Downloaded { key, result } => {
                self.jobs.remove(&key);
                match result {
                    Ok(entry) => {
                        let title = entry.track.title.clone();
                        self.downloads.add(entry);
                        self.toast(format!("“{title}” is downloaded and plays offline"), false);
                    }
                    Err(why) => self.toast(format!("The download failed: {why}"), true),
                }
            }
            Event::Exported { key, title, result } => {
                self.jobs.remove(&key);
                match result {
                    Ok(path) => self.toast(format!("“{title}” saved as {}", path.display()), false),
                    Err(why) => self.toast(format!("“{title}” could not be saved: {why}"), true),
                }
            }
            Event::ConnectKey(result) => match result {
                Ok(key) => self.start_connect(key),
                Err(why) => self.connect_problem = Some(why),
            },
            Event::PeopleFound { id, result } => {
                if id == self.people.id {
                    self.people.loading = false;
                    match result {
                        Ok(found) => self.people.found = found,
                        Err(why) => self.people.error = Some(why),
                    }
                }
            }
            Event::Person { open, result, me } => {
                match result {
                    Ok(person) if open => self.people.opened = Some(person),
                    Ok(person) => self.people.replace(person),
                    Err(why) => self.people.error = Some(why),
                }
                if let (Some(me), Some((user, _))) = (me, &mut self.account) {
                    *user = me;
                }
            }
            Event::Together(number, news) => self.room_news(number, news),
            Event::TogetherAdd { track, next, now } => self.add_to_room(track, next, now),
            Event::ConnectAsked(asked) => {
                let reply = self.answer_connect(asked.command);
                let _ = asked.reply.send(reply);
            }
            Event::ConnectDone { message, handover } => {
                if let Some(handover) = handover {
                    let tracks: Vec<Track> = handover.tracks.iter().map(|t| t.track()).collect();
                    if !tracks.is_empty() {
                        let index = (handover.index.max(0) as usize).min(tracks.len() - 1);
                        self.queue.play_queue(tracks, index);
                        self.queue.clear_suggestions();
                        self.start_current(handover.position_ms.max(0), false);
                        self.queue_changed();
                    }
                }
                match message {
                    Ok(text) => self.toast(text, false),
                    Err(why) => self.toast(why, true),
                }
            }
            Event::Tray(command) => match command {
                crate::tray::Command::Mini => {
                    self.set_mini(true);
                    self.window_minimised = false;
                    self.host.command(host::WindowCommand::Minimise(false));
                    self.host.command(host::WindowCommand::Focus);
                }
                crate::tray::Command::Open => {
                    self.set_mini(false);
                    self.window_minimised = false;
                    self.host.command(host::WindowCommand::Minimise(false));
                    self.host.command(host::WindowCommand::Focus);
                }
                crate::tray::Command::PlayPause => self.toggle_play(),
                crate::tray::Command::Next => self.next(),
                crate::tray::Command::Previous => self.previous(),
                crate::tray::Command::Quit => {
                    self.quitting = true;
                    self.host.command(host::WindowCommand::Close);
                }
            },
            Event::HotKey(pressed) => match pressed {
                crate::platform::Pressed::Media(crate::platform::MediaKey::PlayPause) => self.toggle_play(),
                crate::platform::Pressed::Media(crate::platform::MediaKey::Next) => self.next(),
                crate::platform::Pressed::Media(crate::platform::MediaKey::Previous) => self.previous(),
                crate::platform::Pressed::Global(index) => {
                    if let Some(action) = self.global_actions.get(index).map(|i| &crate::shortcuts::ACTIONS[*i]) {
                        let mut actions = Vec::new();
                        self.shortcut(action.does, &mut actions);
                        for action in actions {
                            self.perform(action);
                        }
                    }
                }
            },
            Event::Segments { key, segments } => {
                if self.loaded.as_ref().is_some_and(|t| t.queue_key() == key) {
                    self.skipper = crate::sponsorblock::Skipper::new(segments);
                }
            }
            Event::ToolVersions { yt_dlp, mpv } => {
                // Once a run: versions are read again when the new one is in place.
                let age = yt_dlp.as_deref().and_then(tools::yt_dlp_age_days);
                if let (false, Some(path), Some(age)) = (self.yt_dlp_renewed, self.yt_dlp.path.clone(), age) {
                    if tools::fetches_itself(Tool::YtDlp) && tools::yt_dlp_is_stale(&path, age, &self.places) {
                        self.yt_dlp_renewed = true;
                        self.perform(Action::InstallTool(Tool::YtDlp));
                    }
                }
                self.yt_dlp.version = yt_dlp;
                self.mpv.version = mpv;
            }
        }
    }

    fn tool_mut(&mut self, tool: Tool) -> &mut ToolInfo {
        match tool {
            Tool::YtDlp => &mut self.yt_dlp,
            Tool::Mpv => &mut self.mpv,
        }
    }

    // ---- actions ----------------------------------------------------------------------------------

    fn perform(&mut self, action: Action) {
        let action = self.with_edits(action);
        let action = if self.in_room() {
            match self.in_the_room(action) {
                Some(action) => action,
                None => return,
            }
        } else {
            action
        };
        let action = match self.to_noctorium(action) {
            Some(action) => action,
            None => return,
        };
        match action {
            Action::People { query, list } => self.find_people(query, list),
            Action::OpenPerson(None) => self.people.opened = None,
            Action::OpenPerson(Some(username)) => {
                let Some((_, token)) = self.account.clone() else { return };
                self.spawn(move || Event::Person { open: true, result: crate::people::person(&token, &username, None), me: None });
            }
            Action::ActOnPerson { username, action } => {
                let Some((_, token)) = self.account.clone() else { return };
                self.people.error = None;
                self.spawn(move || {
                    let result = crate::people::person(&token, &username, Some(action));
                    let me = result.is_ok().then(|| crate::account::who_am_i(&token).ok()).flatten();
                    Event::Person { open: false, result, me }
                });
            }
            Action::StartRoom => {
                let on = self.loaded.clone().map(|track| (track, self.engine.state().position_ms));
                self.enter_room(None);
                self.together_first = on;
            }
            Action::JoinRoom(text) => match crate::together::code_in(&text) {
                Some(code) => self.enter_room(Some(code)),
                None => self.toast("A room's code is six letters and numbers.", true),
            },
            Action::LeaveRoom => self.leave_room(),
            Action::RoomForEveryone(on) => self.room_act(serde_json::json!({ "type": "everyone", "on": on })),
            Action::RoomParty(on) => self.room_act(serde_json::json!({ "type": "party", "on": on })),
            Action::PlayList { tracks, index } => {
                self.mark_page_played();
                self.play_tracks(tracks, index)
            }
            Action::TogglePin(key) => {
                self.library.order.toggle_pin(&key);
                store::save_order(&self.places, &self.library);
            }
            Action::PlayShuffled(tracks) => {
                if tracks.is_empty() {
                    return;
                }
                self.mark_page_played();
                let start = rand::random_range(0..tracks.len());
                self.queue.play_queue(tracks, start);
                self.queue.set_shuffle(true);
                self.settings.shuffle = true;
                self.save_settings();
                self.queue.clear_suggestions();
                self.start_current(0, false);
                self.queue_changed();
            }
            Action::PlayNext(track) => {
                self.sound(crate::customise::UiSound::Queue);
                let empty = self.queue.tracks.is_empty();
                self.queue.play_next(track.clone());
                if empty {
                    self.queue.current_index = 0;
                    self.start_current(0, false);
                }
                self.toast(format!("“{}” plays next", track.title), false);
                self.queue_changed();
                self.prefetched.clear();
                self.prefetch_upcoming();
            }
            Action::AddToQueue(track) => {
                self.sound(crate::customise::UiSound::Queue);
                let empty = self.queue.tracks.is_empty();
                self.queue.add(track.clone());
                if empty {
                    self.queue.current_index = 0;
                    self.start_current(0, false);
                } else {
                    self.toast(format!("“{}” added to the queue", track.title), false);
                }
                self.queue_changed();
            }
            Action::AddAllToQueue(tracks) => {
                let count = tracks.len();
                let empty = self.queue.tracks.is_empty();
                for track in tracks {
                    self.queue.add(track);
                }
                if empty && count > 0 {
                    self.queue.current_index = 0;
                    self.start_current(0, false);
                }
                self.toast(format!("{count} songs added to the queue"), false);
                self.queue_changed();
            }
            Action::ToggleLike(track) if track.provider.is_radio() => self.toast("Radio stations cannot be liked.", true),
            Action::ToggleLike(track) => {
                let liked = self.library.toggle_like(&track);
                if liked {
                    self.sound(crate::customise::UiSound::Like);
                }
                store::save_liked(&self.places, &self.library);
                self.toast(if liked { "Added to Liked songs" } else { "Removed from Liked songs" }, false);
                // And on the service the song is from, where the listener is signed in to it.
                match track.provider {
                    ProviderType::YoutubeMusic | ProviderType::YoutubeVideo => {
                        if let Some(session) = self.youtube.clone() {
                            let id = track.id.clone();
                            self.spawn(move || Event::ServiceDone {
                                message: session.set_liked(&id, liked).map(|_| {
                                    if liked { "Liked on YouTube Music too".into() } else { "Removed from your YouTube Music likes too".into() }
                                }),
                            });
                        }
                    }
                    ProviderType::Spotify => {
                        if let Some(account) = crate::spotify::current() {
                            let id = track.id.clone();
                            self.spawn(move || Event::ServiceDone {
                                message: account.set_saved(&id, liked).map(|_| {
                                    if liked { "Saved in your Spotify library too".into() } else { "Removed from your Spotify library too".into() }
                                }),
                            });
                        }
                    }
                    ProviderType::Soundcloud => {
                        if let Some((session, profile)) = self.soundcloud.clone() {
                            let id = track.id.clone();
                            self.spawn(move || Event::ServiceDone {
                                message: session.set_liked(profile.id, &id, liked).map(|_| {
                                    if liked { "Liked on SoundCloud too".into() } else { "Removed from your SoundCloud likes too".into() }
                                }),
                            });
                        }
                    }
                    _ => {}
                }
            }
            Action::StartRadio(track) if track.provider.is_radio() => self.perform(Action::PlayStation(track)),
            Action::MoodRadio(at) => {
                let Some(&(label, search)) = crate::moods::MOODS.get(at) else { return };
                self.radio_from(format!("{label} radio"), search.to_string(), true);
            }
            Action::ArtistRadio(name) => self.radio_from(format!("{name} radio"), name, false),
            Action::NotForRadio(track) => {
                let key = track.queue_key();
                self.radio_out.insert(key.clone());
                let current = self.queue.current_index;
                let later: Vec<usize> = self.queue.tracks.iter().enumerate().filter(|(at, t)| *at as isize > current && t.queue_key() == key).map(|(at, _)| at).collect();
                for at in later.into_iter().rev() {
                    self.queue.remove_at(at);
                }
                if self.queue.current().is_some_and(|t| t.queue_key() == key) {
                    self.next();
                }
                self.queue_changed();
            }
            Action::StartRadio(track) => {
                self.radio_now = Some(format!("{} radio", track.title));
                self.radio_out.clear();
                self.queue.play_queue(vec![track.clone()], 0);
                self.queue.clear_suggestions();
                self.start_current(0, false);
                let seed = track.queue_key();
                self.queue.suggestions_seed = Some(seed.clone());
                let backend = self.backend.clone();
                self.spawn(move || Event::Radio { seed, result: backend.radio(&track, 25) });
                self.toast("Radio started", false);
                self.queue_changed();
            }
            Action::CreateSmart { title, rules } => {
                let mut playlist = LocalPlaylist::create(&title, store::now_seconds());
                playlist.smart = Some(rules);
                playlist.touch();
                let id = playlist.id.clone();
                self.library.playlists.push(playlist);
                self.playlists_changed();
                self.open(Page::Playlist(id));
            }
            Action::SetSmartRules { id, rules } => {
                if let Some(playlist) = self.library.playlist_mut(&id).filter(|p| p.smart.is_some()) {
                    playlist.smart = Some(rules);
                    playlist.touch();
                }
                self.playlists_changed();
                self.choose_smart(&id);
            }
            Action::AddToPlaylist { id, track } => {
                // A smart playlist's songs are its rules'.
                if let Some(playlist) = self.library.playlist_mut(&id).filter(|p| p.smart.is_none()) {
                    playlist.tracks.push(track.clone());
                    playlist.touch();
                    let title = playlist.title.clone();
                    self.playlists_changed();
                    self.toast(format!("Added to {title}"), false);
                }
            }
            Action::AddToNewPlaylist(track) => {
                let title = format!("My playlist #{}", self.library.playlists.len() + 1);
                let mut playlist = LocalPlaylist::create(&title, store::now_seconds());
                playlist.tracks.push(track);
                self.library.playlists.push(playlist);
                store::save_playlists(&self.places, &self.library);
                self.toast(format!("Added to {title}"), false);
            }
            Action::RemoveFromPlaylist { id, index } => {
                if let Some(playlist) = self.library.playlist_mut(&id) {
                    if index < playlist.tracks.len() {
                        playlist.tracks.remove(index);
                        playlist.touch();
                    }
                }
                self.playlists_changed();
            }
            Action::MoveInPlaylist { id, from, to } => {
                if let Some(playlist) = self.library.playlist_mut(&id) {
                    if from < playlist.tracks.len() && to < playlist.tracks.len() {
                        let track = playlist.tracks.remove(from);
                        playlist.tracks.insert(to, track);
                        playlist.touch();
                    }
                }
                self.playlists_changed();
            }
            Action::CreatePlaylist { title, noctorium } => {
                let title = title.trim();
                if title.is_empty() {
                    return;
                }
                let mut playlist = LocalPlaylist::create(title, store::now_seconds());
                playlist.synced = noctorium;
                playlist.touch();
                let id = playlist.id.clone();
                self.library.playlists.push(playlist);
                self.playlists_changed();
                self.open(Page::Playlist(id));
            }
            Action::SetPlaylistNoctorium { id, noctorium } => {
                let mut was = None;
                if let Some(playlist) = self.library.playlist_mut(&id).filter(|p| p.synced != noctorium) {
                    was = Some(playlist.updated_millis());
                    playlist.synced = noctorium;
                    playlist.touch();
                }
                if let Some(was) = was {
                    // Made local again: taken off the other devices, left on this one.
                    if !noctorium {
                        self.remember_deleted(&id, was);
                    }
                    self.playlists_changed();
                    self.toast(if noctorium { "A Noctorium playlist now: on every device you use Noctorium on" } else { "A local playlist now, on this computer only" }, false);
                }
            }
            Action::SetPlaylistCloud(cloud) => {
                let mut settings = self.settings.clone();
                settings.playlist_cloud = cloud;
                self.settings = settings;
                self.save_settings();
                self.playlist_sync.problem = None;
                self.playlist_sync_at = Some(Instant::now());
            }
            Action::SetGoogleApp { client_id, client_secret } => {
                if !client_secret.trim().is_empty() {
                    crate::secrets::save(&self.places, crate::noctplaylists::GOOGLE_SECRET, client_secret.trim());
                }
                self.settings.playlist_cloud.google_client_id = client_id.trim().to_string();
                self.save_settings();
            }
            Action::GoogleSignIn => {
                let id = self.settings.playlist_cloud.google_client_id.clone();
                let secret = crate::secrets::load(&self.places, crate::noctplaylists::GOOGLE_SECRET).unwrap_or_default();
                self.playlist_sync.signing_in = true;
                self.spawn(move || Event::GoogleSignedIn(crate::noctplaylists::google_sign_in(&id, &secret, open_externally)));
            }
            Action::GoogleSignOut => {
                crate::secrets::forget(&self.places, crate::noctplaylists::GOOGLE_TOKENS);
            }
            Action::SyncPlaylists => self.playlist_sync_at = Some(Instant::now()),
            Action::RenamePlaylist { id, title } => {
                if let Some(playlist) = self.library.playlist_mut(&id).filter(|_| !title.trim().is_empty()) {
                    playlist.title = title.trim().to_string();
                    playlist.touch();
                }
                self.playlists_changed();
            }
            Action::DeletePlaylist(id) => {
                // Gone from every device, not only this one.
                if let Some(was) = self.library.playlists.iter().find(|p| p.id == id && p.synced).map(|p| p.updated_millis()) {
                    self.remember_deleted(&id, was);
                }
                self.library.playlists.retain(|p| p.id != id);
                self.playlists_changed();
                if self.page == Page::Playlist(id) {
                    self.page = Page::Library;
                }
                self.toast("Playlist deleted", false);
            }
            Action::SaveAsLocal(playlist) => {
                let mut local = LocalPlaylist::create(&playlist.title, store::now_seconds());
                local.tracks = playlist.tracks;
                let id = local.id.clone();
                self.library.playlists.push(local);
                store::save_playlists(&self.places, &self.library);
                self.toast("Saved to your playlists", false);
                self.open(Page::Playlist(id));
            }
            Action::Open(page) => {
                self.sound(crate::customise::UiSound::Click);
                let stats = page == Page::Stats;
                self.open(page);
                if stats {
                    self.load_full_stats();
                }
            }
            Action::StatsRange(range) => {
                self.stats_range = range;
                self.load_full_stats();
            }
            Action::Back => {
                if let Some(previous) = self.history.pop() {
                    let metering = self.page == Page::NowPlaying;
                    self.page = previous;
                    if metering != (self.page == Page::NowPlaying) {
                        self.engine.set_levels(self.levels());
                    }
                }
            }
            Action::Search => self.run_search(),
            Action::OpenLink(url) => self.open_link(url),
            Action::OpenArtist(artist) => {
                let key = crate::artists::key(&artist);
                // A fresh read each time it is opened: an artist's songs change, and a page kept from earlier may be
                // one that failed.
                if !matches!(self.remote.get(&key), Some(Loadable::Loading)) {
                    self.remote.remove(&key);
                }
                self.load_remote_artist(&key, artist);
                self.open(Page::Remote(key));
            }
            Action::Follow(playlist) => {
                let url = playlist.source_url.clone().unwrap_or_default();
                if !self.library.followed.iter().any(|p| p.source_url.as_deref() == Some(url.as_str())) {
                    self.library.followed.push(Playlist { tracks: vec![], ..playlist });
                    store::save_followed(&self.places, &self.library);
                    self.toast("Following this playlist", false);
                }
            }
            Action::Unfollow(url) => {
                self.library.followed.retain(|p| p.source_url.as_deref() != Some(url.as_str()));
                store::save_followed(&self.places, &self.library);
            }
            Action::TogglePlay => self.toggle_play(),
            Action::Mini(on) => self.set_mini(on),
            Action::Next => self.next(),
            Action::Previous => self.previous(),
            Action::Seek(ms) => {
                if self.loaded.is_some() {
                    self.engine.seek(ms);
                } else {
                    self.resume_at = ms;
                }
            }
            Action::SetVolume(volume) => {
                self.settings.volume = volume.clamp(0.0, 1.0);
                self.settings.muted = false;
                self.engine.set_levels(self.levels());
                self.save_settings();
            }
            Action::ToggleMute => {
                self.settings.muted = !self.settings.muted;
                self.engine.set_levels(self.levels());
                self.save_settings();
            }
            Action::ToggleShuffle => {
                self.queue.toggle_shuffle();
                self.settings.shuffle = self.queue.shuffle;
                self.save_settings();
                self.prefetched.clear();
                self.prefetch_upcoming();
                self.queue_changed();
            }
            Action::CycleRepeat => {
                self.queue.repeat = self.queue.repeat.next();
                self.settings.repeat = self.queue.repeat;
                self.engine.set_levels(self.levels());
                self.save_settings();
                self.maybe_fetch_radio();
            }
            Action::Stop => self.stop(),
            Action::QueueJump(index) => {
                if self.queue.jump_to(index).is_some() {
                    self.start_current(0, false);
                    self.queue_changed();
                }
            }
            Action::QueueRemove(index) => {
                let was_current = index as isize == self.queue.current_index;
                self.queue.remove_at(index);
                if was_current {
                    if self.queue.current().is_some() {
                        self.start_current(0, false);
                    } else {
                        self.stop();
                    }
                }
                self.queue_changed();
            }
            Action::QueueMove { from, to } => {
                self.queue.move_track(from, to);
                self.queue_changed();
            }
            Action::QueueShuffleUpcoming => {
                self.queue.shuffle_upcoming();
                self.queue_changed();
            }
            Action::QueueClearUpcoming => {
                self.queue.clear_upcoming();
                self.queue_changed();
            }
            Action::QueueClear => {
                self.stop();
                self.queue.clear();
                self.queue_changed();
            }
            Action::PlaySuggestion(index) => {
                if self.queue.play_suggestion(index).is_some() {
                    self.start_current(0, false);
                    self.queue_changed();
                }
            }
            Action::KeepSuggestion(index) => {
                self.queue.keep_suggestion(index);
                self.queue_changed();
            }
            Action::SetupStep(step) => self.setup_step = step,
            Action::SetupPath(quick) => {
                self.setup_quick = quick;
                self.setup_step = crate::setup::Step::Look;
            }
            Action::FirstMix => {
                self.perform(Action::FinishSetup(None));
                let mood = self.settings.taste_moods.first().and_then(|m| crate::moods::MOODS.iter().position(|(label, _)| label == m));
                match (self.settings.taste_artists.first().cloned(), mood) {
                    (Some(artist), _) => self.perform(Action::ArtistRadio(artist)),
                    (None, Some(at)) => self.perform(Action::MoodRadio(at)),
                    _ => {}
                }
            }
            Action::FinishSetup(then) => {
                self.settings.setup_done = true;
                self.save_settings();
                if let Some(page) = then {
                    self.open(page);
                }
            }
            Action::SetTheme(key) => {
                self.settings.theme = key.to_string();
                self.settings.looks.day_and_night.picked(key, crate::morelooks::minute_of_day(), self.system_dark);
                self.save_settings();
                if let Some(url) = self.queue.current().and_then(|t| t.artwork_url.clone()) {
                    self.fetch_artwork_colour(url);
                }
            }
            Action::SetAutoplay(on) => {
                self.settings.autoplay = on;
                if !on {
                    self.queue.clear_suggestions();
                }
                self.save_settings();
                self.maybe_fetch_radio();
            }
            Action::SetRestoreQueue(on) => {
                self.settings.restore_queue = on;
                self.save_settings();
            }
            Action::SetSpeed(speed) => {
                self.settings.speed = speed.clamp(0.5, 2.0);
                self.engine.set_levels(self.levels());
                self.save_settings();
            }
            Action::SetCookies(browser) => {
                self.settings.cookies_browser = browser.clone();
                self.backend.set_cookies_browser(browser);
                self.save_settings();
            }
            Action::SetSearchMode(mode) => {
                self.settings.search_mode = mode;
                self.save_settings();
                if !self.search.query.is_empty() && self.inputs.search.trim() == self.search.query {
                    self.run_search();
                }
            }
            Action::InstallTool(tool) => {
                if self.tool_mut(tool).installing.is_some() {
                    return;
                }
                self.tool_mut(tool).installing = Some(0.0);
                let places = self.places.clone();
                let (events, ctx) = (self.events.clone(), self.host.clone());
                self.spawn(move || {
                    let last = std::sync::Mutex::new(Instant::now());
                    let progress = |fraction: f32| {
                        let mut last = last.lock().unwrap();
                        if last.elapsed() > Duration::from_millis(150) {
                            *last = Instant::now();
                            let _ = events.send(Event::ToolProgress(tool, fraction));
                            ctx.wake();
                        }
                    };
                    Event::ToolDone { tool, result: tools::install(tool, &places, &progress) }
                });
            }
            Action::ImportNeighbour => {
                let brought = store::import_neighbour(&self.places, &mut self.library);
                store::save_playlists(&self.places, &self.library);
                store::save_liked(&self.places, &self.library);
                store::save_recent(&self.places, &self.library);
                self.toast(
                    if brought == 0 {
                        "Nothing new to bring over from Noctorium.".to_string()
                    } else {
                        format!("{brought} things brought over from Noctorium.")
                    },
                    false,
                );
            }
            Action::OpenFolder => {
                if let Some(root) = &self.places.root {
                    let _ = std::fs::create_dir_all(root);
                    open_externally(&root.to_string_lossy());
                }
            }
            Action::OpenUrl(url) => open_externally(&url),
            Action::Copy(text) => {
                self.host.copy_text(text);
                self.toast("Link copied", false);
            }
            Action::ToggleLyrics => {
                self.settings.lyrics_open = !self.settings.lyrics_open;
                self.save_settings();
                self.fetch_lyrics_if_open();
            }
            Action::RefreshHome => self.load_home(),
            Action::ShowShortcuts(on) => self.show_shortcuts = on,
            Action::SetSleep(minutes) => {
                self.sleep = minutes.map(|m| Sleep::At(Instant::now() + Duration::from_secs(m * 60)));
                if let Some(m) = minutes {
                    self.toast(format!("Sleep timer: pausing in {m} minutes"), false);
                }
            }
            Action::SleepAtEndOfSong => {
                self.sleep = Some(Sleep::EndOfSong);
                self.toast("Sleep timer: stopping at the end of this song", false);
            }
            Action::SetEqualizer(equalizer) => {
                self.settings.equalizer = equalizer;
                self.apply_levels();
            }
            Action::SetBoost(percent) => {
                self.settings.boost_percent = crate::audio::boost::clamp(percent);
                self.apply_levels();
            }
            Action::SetEvenLoudness(on) => {
                self.settings.even_loudness = on;
                self.apply_levels();
            }
            Action::CaptureSettingsQuery(words) => {
                self.inputs.settings_query = words;
                self.open(Page::Settings);
            }
            Action::SetSettings(settings) => {
                let old = std::mem::replace(&mut self.settings, *settings);
                self.save_settings();
                let connect_changed = old.connect_enabled != self.settings.connect_enabled
                    || old.connect_device_name.trim() != self.settings.connect_device_name.trim();
                if connect_changed {
                    match (self.settings.connect_enabled, self.connect_key.clone()) {
                        (true, Some(key)) => self.start_connect(key),
                        (false, _) => {
                            self.connect = None;
                            self.connect_problem = Some("Connect is off. Switch it on under Settings › Noctorium account.".into());
                        }
                        _ => {}
                    }
                }
                if old.crossfade_seconds != self.settings.crossfade_seconds {
                    self.engine.set_crossfade(self.settings.crossfade_seconds);
                }
                self.engine.set_own_player(self.settings.own_player);
                if old.sleep_fade_seconds != self.settings.sleep_fade_seconds && self.sleep_fade < 1.0 {
                    self.sleep_fade = 1.0;
                    self.engine.set_levels(self.levels());
                }
                if old.bandcamp_genres != self.settings.bandcamp_genres || old.looks.hidden_home != self.settings.looks.hidden_home {
                    self.load_home();
                }
            }
            Action::PlayPicked { tracks, index } => match self.settings.home_play {
                store::HomePlay::Shelf => self.play_tracks(tracks, index),
                store::HomePlay::Autoplay => {
                    if let Some(track) = tracks.get(index).cloned() {
                        self.perform(Action::StartRadio(track));
                    }
                }
            },
            Action::EditTrack { track, title, artist } => {
                let key = track.queue_key();
                // The service's own details, from the first edit on: what "Use the service's" goes back to.
                let original = self
                    .track_edits
                    .get(&key)
                    .and_then(|e| e.original.clone())
                    .map(|t| *t)
                    .unwrap_or_else(|| track.clone());
                let edit = store::TrackEdit { title, artist, original: Some(Box::new(original.clone())) };
                if edit.is_empty() {
                    self.track_edits.remove(&key);
                } else {
                    self.track_edits.insert(key.clone(), edit);
                }
                store::save_track_edits(&self.places, &self.track_edits);
                // The song as it now is, wherever it already sits: the queue, and what is playing.
                let now = self.edited(&original);
                for queued in self.queue.tracks.iter_mut().filter(|t| t.queue_key() == key) {
                    *queued = now.clone();
                }
                if self.loaded.as_ref().is_some_and(|l| l.queue_key() == key) {
                    self.loaded = Some(now.clone());
                    // The lyrics are looked for again under the new name.
                    self.lyrics.remove(&key);
                    self.fetch_lyrics_if_open();
                }
                self.queue_changed();
                self.toast(if self.track_edits.contains_key(&key) { "Details saved" } else { "Back to the service's details" }, false);
            }
            Action::EditDetails(track, title, artist) => self.inputs.editing = Some((track, title, artist)),
            Action::ToggleStopAfter => {
                if self.sleep == Some(Sleep::EndOfSong) {
                    self.sleep = None;
                    self.toast("Carries on after this song", false);
                } else {
                    self.sleep = Some(Sleep::EndOfSong);
                    self.toast("Stops after this song", false);
                }
            }
            Action::ClearHistory => {
                self.play_history.clear();
                store::save_history(&self.places, &self.play_history);
                self.toast("History cleared", false);
            }
            Action::AddConnectAddress(address) => {
                let address = address.trim().to_string();
                if address.is_empty() {
                    return;
                }
                if !self.settings.connect_addresses.contains(&address) {
                    self.settings.connect_addresses.push(address.clone());
                    self.save_settings();
                }
                if let Some(connect) = self.connect.clone() {
                    self.spawn(move || Event::ConnectAdded { result: connect.add_address(&address), address, quiet: false });
                }
            }
            Action::RemoveConnectAddress(address) => {
                self.settings.connect_addresses.retain(|a| *a != address);
                self.save_settings();
            }
            Action::SetFollowing { video_id, channel_id, follow } => {
                if let Some(session) = self.youtube.clone() {
                    if let Some(Loadable::Ready(artist)) = self.artists.get_mut(&video_id) {
                        artist.following = follow;
                    }
                    let name = match self.artists.get(&video_id) {
                        Some(Loadable::Ready(a)) => a.name.clone(),
                        _ => "the artist".into(),
                    };
                    self.spawn(move || Event::ServiceDone {
                        message: session
                            .set_following(&channel_id, follow)
                            .map(|_| if follow { format!("Following {name} on YouTube Music") } else { format!("No longer following {name}") }),
                    });
                }
            }
            Action::RunDiagnostics => {
                self.diagnostics = Some(Loadable::Loading);
                let checks = Diagnose {
                    yt_dlp: self.yt_dlp.path.clone(),
                    mpv: self.mpv.path.clone(),
                    folder: self.places.root.clone(),
                    connect: self.connect.as_ref().map(|c| c.port).ok_or_else(|| self.connect_problem.clone().unwrap_or_else(|| "Not signed in".into())),
                    widgets: self.widget_server.as_ref().map(|w| w.address.clone()),
                };
                self.spawn(move || Event::Diagnostics(checks.run()));
            }
            Action::InstallUpdate => {
                if let Some(newer) = self.newer.clone() {
                    self.installing_update = true;
                    match newer.package.clone() {
                        // Swapped in place: the program carries on, and the new one opens next time.
                        Some(package) => {
                            let version = newer.version.clone();
                            self.spawn(move || Event::UpdateStaged(crate::update::stage(&package).map(|()| version)));
                        }
                        None => self.spawn(move || Event::UpdateStarted(crate::update::install(&newer))),
                    }
                }
            }
            Action::LookAhead(track) => self.look_ahead(track),
            // "crash": closes Noctorium as the tray's Quit does. Nothing actually crashes.
            Action::Code(settings::ExperimentalCode::Crash) => {
                self.quitting = true;
                self.host.command(host::WindowCommand::Close);
            }
            // "sh@d0w": the secret theme, saved at once and there when Noctorium opens again, under five seconds of
            // takeover, after which the window closes.
            Action::Code(settings::ExperimentalCode::Shadow) => {
                self.settings.theme = shadow::KEY.to_string();
                self.save_settings();
                self.shadow_takeover = Some(Instant::now());
            }
            Action::SetShadowPicture(path) => {
                let Some(folder) = self.places.root.clone() else { return };
                if path.trim().is_empty() {
                    shadow::forget(&folder);
                    self.settings.looks.shadow_picture.clear();
                    self.inputs.shadow_answer = None;
                } else {
                    match shadow::keep(std::path::Path::new(path.trim().trim_matches('"')), &folder) {
                        Ok(kept) => {
                            self.settings.looks.shadow_picture = kept.to_string_lossy().into_owned();
                            self.inputs.shadow_path.clear();
                            self.inputs.shadow_answer = None;
                        }
                        Err(why) => self.inputs.shadow_answer = Some(why),
                    }
                }
                self.shadow_picture = None;
                self.save_settings();
            }
            Action::SetPagePicture(path) => {
                let Some(folder) = self.places.root.clone() else { return };
                if path.trim().is_empty() {
                    drawing::forget_picture(&folder);
                    self.settings.looks.page_picture.clear();
                } else {
                    match drawing::keep_picture(std::path::Path::new(path.trim().trim_matches('"')), &folder) {
                        Ok(kept) => self.settings.looks.page_picture = kept.to_string_lossy().into_owned(),
                        Err(why) => return self.toast(&why, true),
                    }
                }
                self.page_picture = None;
                self.save_settings();
            }
            Action::HideCloseMatch(key) => {
                self.closed_close_matches.insert(key);
            }
            Action::CheckUpdates => {
                self.update_checked = Instant::now();
                if !self.checking_update {
                    self.checking_update = true;
                    self.spawn(|| Event::Update(crate::update::check()));
                }
            }
            Action::RestartToUpdate => match crate::update::relaunch() {
                Ok(()) => {
                    self.quitting = true;
                    self.host.command(host::WindowCommand::Close);
                }
                Err(why) => self.toast(why, true),
            },
            Action::LoadArtist(video_id) => {
                if let (Some(session), false) = (self.youtube.clone(), self.artists.contains_key(&video_id)) {
                    self.artists.insert(video_id.clone(), Loadable::Loading);
                    self.spawn(move || Event::Artist { result: session.artist_of(&video_id), video_id });
                }
            }
            Action::LoadRelated(track) => {
                let key = track.queue_key();
                if !self.related.contains_key(&key) {
                    self.related.insert(key.clone(), Loadable::Loading);
                    let backend = self.backend.clone();
                    self.spawn(move || Event::Related { key, result: backend.radio(&track, 20) });
                }
            }
            Action::LoadSpotifyDevices => {
                if let Some(account) = crate::spotify::current() {
                    self.spawn(move || Event::SpotifyDevices(account.devices()));
                }
            }
            Action::ChooseLyrics(provider) => {
                let Some(key) = self.queue.current().map(Track::queue_key) else { return };
                if let Some(Loadable::Ready(Some(shown))) = self.lyrics.get(&key) {
                    let other = shown.outcomes.iter().find(|o| o.provider == provider).and_then(|o| o.lyrics.clone());
                    if let Some(mut other) = other {
                        other.outcomes = shown.outcomes.clone();
                        self.lyrics.insert(key, Loadable::Ready(Some(other)));
                    }
                }
            }
            Action::SetLyricsSource(provider) => {
                self.settings.lyrics_source = provider;
                self.save_settings();
            }
            Action::SetLooks(looks) => {
                self.settings.looks = *looks;
                self.save_settings();
                if let Some(url) = self.queue.current().and_then(|t| t.artwork_url.clone()) {
                    self.fetch_artwork_colour(url);
                }
            }
            Action::SetVisualiser(on) => {
                self.settings.visualiser = on;
                self.apply_levels();
            }
            Action::ToggleBigVisualiser => {
                self.visualiser_open = !self.visualiser_open;
                self.engine.set_levels(self.levels());
            }
            Action::SetSponsorBlock(on) => {
                self.settings.sponsorblock = on;
                if !on {
                    self.skipper = crate::sponsorblock::Skipper::default();
                }
                self.save_settings();
            }
            Action::Download(track) => self.start_download(track),
            Action::DownloadAll(tracks) => {
                let count = tracks.iter().filter(|t| self.downloads.file_for(t).is_none()).count();
                for track in tracks {
                    self.start_download(track);
                }
                self.toast(format!("Downloading {count} songs"), false);
            }
            Action::RemoveDownload(track) => {
                self.downloads.remove(&track);
                self.toast("Download removed", false);
            }
            Action::Export(track, format) => {
                let key = format!("export:{}", track.queue_key());
                if self.jobs.contains_key(&key) {
                    return;
                }
                let folder = self
                    .settings
                    .export_folder
                    .clone()
                    .map(std::path::PathBuf::from)
                    .or_else(crate::downloads::default_export_folder);
                let Some(folder) = folder else {
                    self.toast("There is no folder to save into. Choose one in Settings › Downloads.", true);
                    return;
                };
                self.jobs.insert(key.clone(), (format!("Saving “{}”", track.title), 0.0));
                let (backend, mpv) = (self.backend.clone(), self.mpv.path.clone());
                let (events, ctx) = (self.events.clone(), self.host.clone());
                self.spawn(move || {
                    let progress_key = key.clone();
                    let progress = |p: f32| {
                        let _ = events.send(Event::JobProgress { key: progress_key.clone(), progress: p });
                        ctx.wake();
                    };
                    let result = crate::downloads::export(&backend, mpv.as_deref(), &track, &folder, format, &progress);
                    Event::Exported { key, title: track.title.clone(), result }
                });
            }
            Action::SetExportFolder(folder) => {
                self.settings.export_folder = folder.filter(|f| !f.trim().is_empty());
                self.save_settings();
            }
            Action::SetExportFormat(format) => {
                self.settings.export_format = format;
                self.save_settings();
            }
            Action::SetDiscord(discord) => {
                let was = self.settings.discord.enabled;
                self.settings.discord = discord;
                if was && !self.settings.discord.enabled {
                    self.presence.off();
                }
                self.presence_sent = None;
                self.save_settings();
            }
            Action::OpenQuickSearch => {
                self.quick = Some(QuickSearch {
                    text: String::new(),
                    searched: String::new(),
                    searched_kind: None,
                    id: 0,
                    typed_at: Instant::now(),
                    results: None,
                    selected: 0,
                    focus: true,
                });
            }
            Action::CloseQuickSearch => self.quick = None,
            Action::ConnectScrobbler(site) => {
                self.authorizing = Some(Authorizing {
                    site,
                    token: None,
                    url: None,
                    asked_at: Instant::now(),
                    attempts: 0,
                    asking: false,
                });
                self.spawn(move || Event::AuthorizationBegun { site, result: crate::scrobble::begin_authorization(site) });
            }
            Action::CancelAuthorization => self.authorizing = None,
            Action::SignIn(provider) => {
                let Some(browser) = self.settings.cookies_browser.clone() else {
                    self.toast("Choose the browser you are signed in with first, just above.", true);
                    return;
                };
                let Some(yt_dlp) = self.yt_dlp.path.clone() else {
                    self.toast("yt-dlp is needed to read the browser's sign-in. Settings › Playback tools.", true);
                    return;
                };
                self.signing_in = Some(provider);
                self.spawn(move || {
                    let result = match provider {
                        ProviderType::Soundcloud => {
                            crate::accounts::export_browser_cookies(&yt_dlp, &browser, "scsearch1:noctorium session")
                                .and_then(|jar| crate::accounts::SoundCloud::from_cookies(&jar))
                                .and_then(sign_in_soundcloud)
                        }
                        _ => crate::accounts::export_browser_cookies(&yt_dlp, &browser, "https://music.youtube.com/watch?v=jNQXAC9IVRw")
                            .and_then(|jar| crate::accounts::YouTube::from_cookies(&jar))
                            .and_then(|session| session.account_name().map(|name| SignedIn::YouTube(session, name))),
                    };
                    Event::SignedIn { provider, result }
                });
            }
            Action::AccountLogIn { email, password } => {
                self.account_busy = true;
                self.spawn(move || outcome_event(crate::account::log_in(&email, &password)));
            }
            Action::AccountVerify { totp, telegram, backup } => {
                let Some(asked) = self.account_verify.clone() else { return };
                self.account_busy = true;
                self.spawn(move || outcome_event(crate::account::verify(&asked, &totp, &telegram, &backup)));
            }
            Action::AccountTelegramCode => {
                if let Some(asked) = self.account_verify.clone() {
                    match crate::account::send_telegram_code(&asked) {
                        Ok(()) => self.toast("Sent. Check Telegram for the code.", false),
                        Err(why) => self.toast(why, true),
                    }
                }
            }
            Action::AccountVerifyCancel => self.account_verify = None,
            Action::AccountBrowserSignIn => {
                self.account_busy = true;
                self.spawn(|| Event::AccountBrowserCode(crate::account::start_device_sign_in()));
            }
            Action::AccountBrowserSignInCancel => {
                if let Some((_, stop)) = self.account_browser.take() {
                    stop.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            Action::AccountProfile(change) => {
                let Some((_, token)) = self.account.clone() else { return };
                self.account_busy = true;
                let action = change["action"].as_str().unwrap_or_default().to_string();
                self.spawn(move || Event::AccountProfile { action, result: crate::account::change_profile(&token, change) });
            }
            Action::AccountPickAvatar => {
                let Some((_, token)) = self.account.clone() else { return };
                self.account_busy = true;
                self.spawn(move || {
                    let result = match crate::platform::pick_picture() {
                        None => Err(String::new()),
                        Some(path) => std::fs::read(&path)
                            .map_err(|e| format!("Could not read that picture: {e}"))
                            .and_then(|bytes| crate::account::avatar_jpeg(&bytes))
                            .and_then(|jpeg| crate::account::upload_avatar(&token, &jpeg))
                            .map(|url| serde_json::json!({ "avatarUrl": url })),
                    };
                    Event::AccountProfile { action: "avatar".into(), result }
                });
            }
            Action::AccountChangeCode => {
                let Some((_, token)) = self.account.clone() else { return };
                self.spawn(move || Event::AccountProfile {
                    action: "code".into(),
                    result: crate::account::send_change_code(&token).map(|()| serde_json::Value::Null),
                });
            }
            Action::AccountSignUp { email, password, name } => {
                self.account_busy = true;
                self.spawn(move || outcome_event(crate::account::sign_up(&email, &password, &name)));
            }
            Action::AppleSignIn => {
                let Some(browser) = self.settings.cookies_browser.clone() else {
                    self.toast("Choose the browser you are signed in with first: Settings › Accounts.", true);
                    return;
                };
                let Some(yt_dlp) = self.yt_dlp.path.clone() else { return };
                self.services.apple_signed_in = true;
                self.spawn(move || {
                    Event::AppleSignedIn(
                        crate::accounts::export_browser_cookies(&yt_dlp, &browser, "https://music.youtube.com/watch?v=jNQXAC9IVRw")
                            .and_then(|jar| crate::applemusic::user_token_from(&jar))
                            .and_then(|token| crate::applemusic::library(&token).map(|library| (token, library))),
                    )
                });
            }
            Action::VkSignIn => {
                let Some(browser) = self.settings.cookies_browser.clone() else {
                    self.toast("Choose the browser you are signed in with first: Settings › Accounts.", true);
                    return;
                };
                let Some(yt_dlp) = self.yt_dlp.path.clone() else { return };
                self.services.vk_signing_in = true;
                self.spawn(move || {
                    Event::VkSignedIn(
                        crate::accounts::export_browser_cookies(&yt_dlp, &browser, "https://music.youtube.com/watch?v=jNQXAC9IVRw")
                            .and_then(|jar| crate::vk::Cookies::from_jar(&jar))
                            .and_then(|cookies| crate::vk::Session::new(cookies.clone()).name().map(|name| (cookies, name))),
                    )
                });
            }
            Action::VkSignOut => {
                crate::vk::set_current(None);
                crate::secrets::forget(&self.places, "vk.cookies");
                self.services.vk_name = None;
                self.services.vk_music = None;
                self.services.vk_playlists.clear();
                self.services.vk_recommended.clear();
                self.toast("Signed out of VK", false);
            }
            Action::AppleSignOut => {
                crate::secrets::forget(&self.places, "applemusic.token");
                crate::services::sessions().apple_token = None;
                self.services.apple_signed_in = false;
                self.services.apple_library = None;
                self.toast("Signed out of Apple Music", false);
            }
            Action::SetTidalApp { client_id, client_secret } => {
                self.settings.tidal_client_id = client_id.trim().to_string();
                self.save_settings();
                crate::secrets::save(&self.places, "tidal.secret", client_secret.trim());
                self.start_tidal_catalogue();
            }
            Action::TidalSignIn => {
                let app = self.tidal_app();
                self.services.tidal_signing_in = true;
                self.spawn(move || Event::TidalReady { result: crate::tidal::sign_in(&app, open_externally), signed_in: true });
            }
            Action::TidalSignOut => {
                crate::secrets::forget(&self.places, "tidal.tokens");
                self.services.tidal_name = None;
                self.services.tidal_collection = None;
                self.start_tidal_catalogue();
                self.toast("Signed out of Tidal", false);
            }
            Action::SetShortcut { id, global, chord } => {
                let map = if global { &mut self.settings.shortcuts.global } else { &mut self.settings.shortcuts.in_app };
                match chord {
                    Some(chord) => map.insert(id.to_string(), chord),
                    None => map.insert(id.to_string(), String::new()),
                };
                self.capturing = None;
                self.save_settings();
                if global {
                    self.start_hot_keys();
                }
            }
            Action::ResetShortcut(id) => {
                self.settings.shortcuts.in_app.remove(id);
                self.save_settings();
            }
            Action::SetGlobalShortcuts(on) => {
                self.settings.shortcuts.global_enabled = on;
                if on {
                    // The Kotlin desktop's suggestions, where nothing is chosen yet.
                    for action in crate::shortcuts::ACTIONS.iter().filter(|a| a.global) {
                        if let Some(suggestion) = action.global_suggestion {
                            self.settings.shortcuts.global.entry(action.id.to_string()).or_insert_with(|| suggestion.to_string());
                        }
                    }
                }
                self.save_settings();
                self.start_hot_keys();
            }
            Action::Capture(what) => self.capturing = what,
            Action::FocusSearch => {
                self.inputs.focus_search = true;
                self.open(Page::Search);
            }
            Action::StopAtStart => {
                if self.loaded.is_some() {
                    self.engine.set_paused(true);
                    self.engine.seek(0);
                }
            }
            Action::QueueClearAllButCurrent => {
                self.queue.clear_all_but_current();
                self.queue_changed();
            }
            Action::SetBoostBy(step) => {
                let wanted = (self.settings.boost_percent as i32 + step).max(0) as u32;
                self.perform(Action::SetBoost(wanted));
                self.toast(
                    if crate::audio::boost::is_on(self.settings.boost_percent) {
                        format!("Volume booster {}", crate::audio::boost::times_label(self.settings.boost_percent))
                    } else {
                        "Volume booster off".to_string()
                    },
                    false,
                );
            }
            Action::ConnectSend(peer) => {
                let Some(connect) = self.connect.clone() else { return };
                if self.queue.tracks.is_empty() {
                    self.toast("There is nothing playing here to send.", true);
                    return;
                }
                let mut command = crate::connect::Command::new(crate::connect::CommandType::TakeOver);
                command.tracks = self.queue.tracks.iter().map(crate::connect::WireTrack::of).collect();
                command.index = self.queue.current_index.max(0) as i32;
                command.position_ms = Some(if self.loaded.is_some() { self.engine.state().position_ms } else { self.resume_at });
                // The music goes; here it stops.
                self.stop();
                self.driving = Some((peer.id.clone(), peer.name.clone()));
                self.spawn(move || Event::ConnectDone {
                    message: connect.command(&peer, command).and_then(|r| if r.ok { Ok(format!("Playing on {} now", peer.name)) } else { Err(r.message.unwrap_or_else(|| format!("{} would not take it.", peer.name))) }),
                    handover: None,
                });
            }
            Action::ConnectBringBack(peer) => {
                let Some(connect) = self.connect.clone() else { return };
                self.driving = None;
                self.spawn(move || match connect.command(&peer, crate::connect::Command::new(crate::connect::CommandType::HandBack)) {
                    Ok(reply) if reply.ok => Event::ConnectDone { message: Ok(format!("Brought back from {}", peer.name)), handover: reply.handover },
                    Ok(reply) => Event::ConnectDone { message: Err(reply.message.unwrap_or_else(|| format!("{} would not hand it back.", peer.name))), handover: None },
                    Err(why) => Event::ConnectDone { message: Err(why), handover: None },
                });
            }
            Action::ConnectCommand(peer, kind) => {
                let Some(connect) = self.connect.clone() else { return };
                self.spawn(move || Event::ConnectDone {
                    message: connect
                        .command(&peer, crate::connect::Command::new(kind))
                        .and_then(|r| if r.ok { Ok(String::new()) } else { Err(r.message.unwrap_or_default()) })
                        .map(|_| String::new()),
                    handover: None,
                });
            }
            Action::SetWidgets(preferences) => {
                let before = self.settings.widgets.clone();
                self.settings.widgets = preferences.clone();
                self.save_settings();
                let restart = before.enabled != preferences.enabled || before.port != preferences.port || before.allow_network != preferences.allow_network;
                if restart {
                    self.widget_server = None;
                    if preferences.enabled {
                        self.start_widgets();
                    }
                } else if let Some(server) = &self.widget_server {
                    server.set_preferences(preferences);
                }
            }
            Action::SetCloseToTray(on) => {
                self.settings.close_to_tray = on;
                self.save_settings();
            }
            Action::SetStartup(mode) => {
                if crate::startup::set(mode) {
                    self.startup_mode = mode;
                } else {
                    self.toast("Noctorium could not change how it opens at sign-in.", true);
                    self.startup_mode = crate::startup::mode();
                }
            }
            Action::ToggleWindow => {
                self.window_minimised = !self.window_minimised;
                self.host.command(host::WindowCommand::Minimise(self.window_minimised));
                if !self.window_minimised {
                    self.host.command(host::WindowCommand::Focus);
                }
            }
            Action::SpotifySignIn => {
                self.services.spotify_signing_in = true;
                self.spawn(|| {
                    let result = crate::spotify::sign_in(open_externally).and_then(|tokens| {
                        let account = crate::spotify::Account::new(tokens);
                        let name = account.display_name()?;
                        let tokens = account.tokens.lock().unwrap().clone();
                        Ok((tokens, name))
                    });
                    Event::SpotifySignedIn(result)
                });
            }
            Action::SpotifySignOut => {
                crate::spotify::set_current(None);
                crate::secrets::forget(&self.places, "spotify.tokens");
                let keep_bandcamp = (self.services.bandcamp_top.take(), self.services.bandcamp_new.take());
                self.services.spotify_name = None;
                self.services.spotify_playlists.clear();
                self.services.spotify_likes = None;
                self.services.spotify_top.clear();
                self.services.spotify_recent.clear();
                (self.services.bandcamp_top, self.services.bandcamp_new) = keep_bandcamp;
                self.toast("Signed out of Spotify", false);
            }
            Action::ImportSpotifyData(path) => {
                let path = std::path::PathBuf::from(path.trim().trim_matches('"'));
                self.toast("Reading Spotify's data…", false);
                self.spawn(move || Event::SpotifyImported(crate::spotify::read_export(&path)));
            }
            Action::SetDeezerProfile(profile) => {
                self.settings.deezer_profile = profile.filter(|p| !p.trim().is_empty());
                self.save_settings();
                self.services.deezer_profile = None;
                self.load_deezer_profile();
            }
            Action::AccountSignOut => {
                self.leave_room();
                self.people = Default::default();
                self.connect = None;
                self.account = None;
                self.account_stats = None;
                crate::secrets::forget(&self.places, "noctorium.token");
                self.toast("Signed out of Noctorium", false);
            }
            Action::SignOut(provider) => {
                match provider {
                    ProviderType::Soundcloud => {
                        self.soundcloud = None;
                        crate::secrets::forget(&self.places, "soundcloud.token");
                        self.service_library.soundcloud_playlists.clear();
                        self.service_library.soundcloud_likes = None;
                    }
                    _ => {
                        self.youtube = None;
                        self.youtube_name = None;
                        crate::secrets::forget(&self.places, "youtube.cookies");
                        crate::secrets::forget(&self.places, "youtube.name");
                        self.service_library.youtube_playlists.clear();
                        self.service_library.youtube_likes = None;
                        self.load_home();
                    }
                }
                self.toast(format!("Signed out of {}", provider.display_name()), false);
            }
            Action::AddToServicePlaylist { playlist_id, title, track } => {
                if let Some(session) = self.youtube.clone() {
                    self.spawn(move || Event::ServiceDone {
                        message: session.add_to_playlist(&playlist_id, &track.id).map(|_| format!("Added to {title} on YouTube Music")),
                    });
                }
            }
            Action::YouTubeCreate { title, tracks } => {
                let Some(session) = self.youtube.clone() else {
                    self.toast("Sign in to YouTube Music in Settings › Accounts first.", true);
                    return;
                };
                let ids: Vec<String> = tracks
                    .iter()
                    .filter(|t| matches!(t.provider, ProviderType::YoutubeMusic | ProviderType::YoutubeVideo))
                    .map(|t| t.id.clone())
                    .collect();
                let left_out = tracks.len() - ids.len();
                self.spawn(move || Event::YouTubeChanged {
                    message: session.create_playlist(&title, &ids, crate::accounts::Privacy::Private).map(|_| {
                        if left_out == 0 {
                            format!("Made \"{title}\" on YouTube Music")
                        } else {
                            format!("Made \"{title}\" on YouTube Music, without the {left_out} songs from other services")
                        }
                    }),
                    url: None,
                    gone: false,
                });
            }
            Action::YouTubeEdit { id, url, edit } => {
                if let Some(session) = self.youtube.clone() {
                    self.spawn(move || Event::YouTubeChanged {
                        message: session.edit_playlist(&id, &edit).map(|_| "Saved on YouTube Music".to_string()),
                        url: Some(url),
                        gone: false,
                    });
                }
            }
            Action::YouTubeRemove { id, url, track } => {
                if let Some(session) = self.youtube.clone() {
                    self.spawn(move || Event::YouTubeChanged {
                        message: session.remove_from_playlist(&id, &track.id).map(|_| format!("Removed {} from the playlist", track.title)),
                        url: Some(url),
                        gone: false,
                    });
                }
            }
            Action::YouTubeDelete { id, url } => {
                if let Some(session) = self.youtube.clone() {
                    self.library.followed.retain(|p| p.source_url.as_deref() != Some(url.as_str()));
                    store::save_followed(&self.places, &self.library);
                    self.spawn(move || Event::YouTubeChanged {
                        message: session.delete_playlist(&id).map(|_| "Playlist deleted from YouTube Music".to_string()),
                        url: Some(url),
                        gone: true,
                    });
                }
            }
            Action::ConnectListenBrainz(token) => {
                let token = token.trim().to_string();
                if !token.is_empty() {
                    self.spawn(move || Event::ListenBrainzChecked {
                        result: crate::scrobble::validate_listenbrainz(&token),
                        token,
                    });
                }
            }
            Action::DisconnectScrobbler(site) => {
                self.scrobblers.remove(&site);
                crate::secrets::forget(&self.places, site.secret_name());
                self.pending_scrobbles.retain(|p| p.site != site);
                self.save_pending_scrobbles();
                self.toast(format!("{} disconnected", site.name()), false);
            }
            Action::QuickSearchType(text) => {
                self.perform(Action::OpenQuickSearch);
                if let Some(quick) = self.quick.as_mut() {
                    quick.text = text;
                    quick.typed_at = Instant::now() - Duration::from_secs(1);
                }
            }
            Action::QuickSearchAll(text) => {
                self.quick = None;
                self.inputs.search = text;
                self.run_search();
            }
            Action::OpenDownloadsFolder => {
                if let Some(folder) = self.downloads.folder() {
                    let _ = std::fs::create_dir_all(folder);
                    open_externally(&folder.to_string_lossy());
                }
            }
            Action::CaptureSearch(words) => {
                self.inputs.search = words;
                self.run_search();
            }
            Action::SetSearchKind(kind) => self.set_search_kind(kind),
            Action::CaptureMenu(menu) => self.capture_menu = menu,
            Action::ToggleSearchKind => self.set_search_kind(self.search_kind.other()),
            Action::SetRadioCountry(code) => {
                if self.radio_country != code {
                    self.radio_country = code;
                    if let Some(quick) = self.quick.as_mut() {
                        quick.searched_kind = None;
                    }
                    if self.search_kind == SearchKind::Radio {
                        self.search_radio(self.inputs.search.trim().to_string());
                    }
                }
            }
            Action::PlayStation(station) => {
                self.queue.play_queue(vec![station], 0);
                self.queue.clear_suggestions();
                self.start_current(0, false);
                self.queue_changed();
            }
        }
    }

    // ---- keyboard ---------------------------------------------------------------------------------

    fn start_connect(&mut self, key: String) {
        self.connect_key = Some(key.clone());
        if !self.settings.connect_enabled {
            self.connect = None;
            self.connect_problem = Some("Connect is off. Switch it on under Settings › Noctorium account.".into());
            return;
        }
        if self.settings.connect_device_id.is_empty() {
            self.settings.connect_device_id = crate::domain::new_id();
            self.save_settings();
        }
        let chosen = self.settings.connect_device_name.trim().to_string();
        let name = Some(chosen)
            .filter(|n| !n.is_empty())
            .ok_or(())
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .or_else(|_| std::env::var("HOSTNAME"))
            .map(|n| n.trim().to_string())
            .ok()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "This computer".into());
        let identity = crate::connect::Identity { id: self.settings.connect_device_id.clone(), name };
        let (events, ctx) = (self.events.clone(), self.host.clone());
        self.connect = None;
        match crate::connect::Connect::start(identity, key, move |asked| {
            let _ = events.send(Event::ConnectAsked(asked));
            ctx.wake();
        }) {
            Ok(connect) => {
                self.connect = Some(std::sync::Arc::new(connect));
                self.connect_problem = None;
            }
            Err(why) => self.connect_problem = Some(why),
        }
    }

    /// What this device says of itself to the others, twice a second.
    fn feed_connect(&mut self) {
        // The devices added by their address are asked again every few seconds, as the others announce themselves.
        if self.connect.is_some() && !self.settings.connect_addresses.is_empty() && self.last_connect_probe.elapsed() > Duration::from_secs(8) {
            self.last_connect_probe = Instant::now();
            for address in self.settings.connect_addresses.clone() {
                let connect = self.connect.clone().unwrap();
                self.spawn(move || Event::ConnectAdded { result: connect.add_address(&address), address, quiet: true });
            }
        }
        let Some(connect) = &self.connect else { return };
        let state = self.engine.state();
        let track = self.loaded.clone().or_else(|| self.queue.current().cloned());
        let playing = state.status == Status::Playing;
        let wire = track.as_ref().map(crate::connect::WireTrack::of);
        connect.show(crate::connect::Here {
            now_playing: wire.as_ref().map(|t| crate::connect::NowPlaying {
                title: t.title.clone(),
                artist: t.artists.iter().map(|a| a.name.clone()).collect::<Vec<_>>().join(", "),
                provider: Some(t.provider.key_name().into()),
                artwork_url: t.artwork_url.clone(),
                playing,
                position_ms: state.position_ms,
                duration_ms: state.duration_ms,
            }),
            state: Some(crate::connect::RemoteState {
                device_id: connect.identity.id.clone(),
                device_name: connect.identity.name.clone(),
                kind: crate::connect::DeviceKind::Desktop,
                playing,
                track: wire,
                position_ms: state.position_ms,
                duration_ms: state.duration_ms,
                volume: self.settings.volume,
                queue_size: self.queue.tracks.len() as i32,
                queue_index: self.queue.current_index as i32,
                shuffle: self.queue.shuffle,
                repeat: match self.queue.repeat {
                    RepeatMode::Off => "OFF".into(),
                    RepeatMode::All => "ALL".into(),
                    RepeatMode::One => "ONE".into(),
                },
                controlled_by: self.driven_by.clone(),
                controlled_by_id: None,
                driving: self.driving.as_ref().map(|(id, name)| crate::connect::DeviceRef { id: id.clone(), name: name.clone() }),
                terminal: false,
                queue_key: Some(crate::connect::queue_key(&self.queue.tracks)),
                tells_whom_it_drives: true,
            }),
            queue: Some(crate::connect::RemoteQueue {
                tracks: self.queue.tracks.iter().map(crate::connect::WireTrack::of).collect(),
                index: self.queue.current_index as i32,
                key: crate::connect::queue_key(&self.queue.tracks),
            }),
        });
    }

    /// Carries out what another device asked of this one, and says how it went.
    fn answer_connect(&mut self, command: crate::connect::Command) -> crate::connect::CommandReply {
        use crate::connect::CommandType as C;
        let from = command.from_device_name.clone();
        let mut handover = None;
        match command.kind {
            C::TakeOver => {
                let tracks: Vec<Track> = command.tracks.iter().map(|t| t.track()).collect();
                if tracks.is_empty() {
                    return crate::connect::CommandReply { ok: false, message: Some("There was nothing to play.".into()), state: None, handover: None };
                }
                let index = (command.index.max(0) as usize).min(tracks.len() - 1);
                self.driving = None;
                self.queue.play_queue(tracks, index);
                self.queue.clear_suggestions();
                self.start_current(command.position_ms.unwrap_or(0).max(0), false);
                self.queue_changed();
                if let Some(name) = &from {
                    self.toast(format!("{name} sent its music here"), false);
                }
            }
            C::HandBack => {
                handover = Some(crate::connect::Handover {
                    tracks: self.queue.tracks.iter().map(crate::connect::WireTrack::of).collect(),
                    index: self.queue.current_index.max(0) as i32,
                    position_ms: if self.loaded.is_some() { self.engine.state().position_ms } else { self.resume_at },
                });
                self.stop();
            }
            C::Play => {
                if self.engine.state().status != Status::Playing {
                    self.toggle_play();
                }
            }
            C::Pause => {
                if self.engine.state().status == Status::Playing {
                    self.engine.set_paused(true);
                }
            }
            C::Next => self.next(),
            C::Previous => self.previous(),
            C::Seek => self.engine.seek(command.position_ms.unwrap_or(0)),
            C::Volume => self.perform(Action::SetVolume(command.volume.unwrap_or(self.settings.volume))),
            C::Shuffle => {
                self.queue.set_shuffle(command.enabled.unwrap_or(false));
                self.queue_changed();
            }
            C::Repeat => {
                self.queue.repeat = match command.repeat.as_deref() {
                    Some("ALL") => RepeatMode::All,
                    Some("ONE") => RepeatMode::One,
                    _ => RepeatMode::Off,
                };
                self.engine.set_levels(self.levels());
            }
            C::Jump => {
                if command.index >= 0 {
                    self.perform(Action::QueueJump(command.index as usize));
                }
            }
            C::Add => {
                for wire in command.tracks.iter().rev() {
                    if command.enabled == Some(true) {
                        self.queue.play_next(wire.track());
                    } else {
                        self.queue.add(wire.track());
                    }
                }
                self.queue_changed();
            }
            C::Remove => {
                if command.index >= 0 {
                    self.perform(Action::QueueRemove(command.index as usize));
                }
            }
            C::Move => {
                if let (Ok(from), Some(Ok(to))) = (usize::try_from(command.index), command.to_index.map(usize::try_from)) {
                    self.perform(Action::QueueMove { from, to });
                }
            }
        }
        if !matches!(command.kind, C::HandBack | C::TakeOver) {
            self.driven_by = from;
        }
        self.feed_connect();
        crate::connect::CommandReply { ok: true, message: None, state: None, handover }
    }

    fn start_widgets(&mut self) {
        match crate::widgets::Server::start(self.settings.widgets.clone()) {
            Ok(server) => self.widget_server = Some(server),
            Err(why) => {
                self.toast(why, true);
                self.settings.widgets.enabled = false;
            }
        }
    }

    /// What the stream widgets show, twice a second.
    fn feed_widgets(&mut self) {
        let Some(server) = &self.widget_server else { return };
        if self.widgets_fed_at.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
            return;
        }
        self.widgets_fed_at = Some(Instant::now());
        let state = self.engine.state();
        let (track, kind) = match (&self.loaded, &self.resolving) {
            (Some(t), _) => (Some(t.clone()), if state.status == Status::Paused { "paused" } else { "playing" }),
            (None, Some(t)) => (Some(t.clone()), "loading"),
            _ => (None, "stopped"),
        };
        let accent = self.glow_colour.unwrap_or(self.palette.accent);
        server.show(crate::widgets::Playing {
            track,
            state: kind,
            position_ms: state.position_ms,
            duration_ms: state.duration_ms,
            accent: format!("#{:02X}{:02X}{:02X}", accent.r(), accent.g(), accent.b()),
            accent_from_artwork: self.glow_colour.is_some(),
        });
    }

    fn set_mini(&mut self, on: bool) {
        if self.mini != on {
            self.mini = on;
            self.host.command(host::WindowCommand::Mini(on));
        }
    }

    fn keep_tray_in_step(&mut self) {
        let Some(tray) = &self.tray else { return };
        let song = self.loaded.as_ref().map(|t| format!("{} · {}", t.title, t.artist_line()));
        let playing = self.engine.state().status == Status::Playing;
        if self.tray_shown != (song.clone(), playing) {
            tray.show(song.as_deref(), playing);
            self.tray_shown = (song, playing);
        }
    }

    /// (Re)registers the media keys and the listener's global chords with the system.
    fn start_hot_keys(&mut self) {
        self.hot_keys = None;
        let mut chords = Vec::new();
        self.global_actions.clear();
        for (index, action) in crate::shortcuts::ACTIONS.iter().enumerate() {
            if let Some(hot) = self.settings.shortcuts.global_chord(action).and_then(|c| crate::shortcuts::windows_hot_key(&c)) {
                chords.push(hot);
                self.global_actions.push(index);
            }
        }
        let (events, ctx) = (self.events.clone(), self.host.clone());
        let keys = crate::platform::listen(chords, move |pressed| {
            let _ = events.send(Event::HotKey(pressed));
            ctx.wake();
        });
        self.media_keys = keys.media.clone();
        self.global_granted = keys.global.clone();
        self.hot_keys = Some(keys);
    }

    /// What one shortcut does.
    fn shortcut(&self, does: crate::shortcuts::Does, actions: &mut Vec<Action>) {
        use crate::shortcuts::Does;
        let state = self.engine.state();
        actions.push(match does {
            Does::PlayPause => Action::TogglePlay,
            Does::Stop => Action::StopAtStart,
            Does::StopAfterCurrent => Action::SleepAtEndOfSong,
            Does::Next => Action::Next,
            Does::Previous => Action::Previous,
            Does::Seek(by) => {
                if self.loaded.is_none() {
                    return;
                }
                Action::Seek((state.position_ms + by).max(0))
            }
            Does::Shuffle => Action::ToggleShuffle,
            Does::Repeat => Action::CycleRepeat,
            Does::Like => match self.loaded.clone().or_else(|| self.queue.current().cloned()) {
                Some(track) => Action::ToggleLike(track),
                None => return,
            },
            Does::Volume(by) => Action::SetVolume(self.settings.volume + by as f32 / 100.0),
            Does::Mute => Action::ToggleMute,
            Does::Boost(by) => Action::SetBoostBy(by),
            Does::ClearAllButCurrent => Action::QueueClearAllButCurrent,
            Does::QuickSearch => {
                if self.quick.is_some() {
                    // Pressed again in the bar: Music to Radio and back, as the menu at the start of the bar does.
                    Action::ToggleSearchKind
                } else {
                    Action::OpenQuickSearch
                }
            }
            Does::Search => Action::FocusSearch,
            Does::GoHome => Action::Open(Page::Home),
            Does::GoSearch => Action::Open(Page::Search),
            Does::GoLibrary => Action::Open(Page::Library),
            Does::GoDownloads => Action::Open(Page::Downloads),
            Does::GoNowPlaying => Action::Open(Page::NowPlaying),
            Does::GoQueue => Action::Open(Page::Queue),
            Does::GoSettings => Action::Open(Page::Settings),
            Does::GoServices => Action::Open(Page::Services),
            Does::Lyrics => Action::ToggleLyrics,
            Does::PasteLink => return,
            Does::Help => Action::ShowShortcuts(!self.show_shortcuts),
            Does::ToggleWindow => Action::ToggleWindow,
        });
    }

    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let typing = ctx.wants_keyboard_input();
        let presses: Vec<(Key, Modifiers)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key { key, pressed: true, repeat, modifiers, .. } if !*repeat || matches!(key, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown) => {
                        Some((*key, *modifiers))
                    }
                    _ => None,
                })
                .collect()
        });
        // Changing a shortcut: the next chord pressed is the new one. Escape leaves it as it was; Backspace
        // leaves it with none.
        if let Some((id, global)) = self.capturing {
            for (key, modifiers) in presses {
                match key {
                    Key::Escape => actions.push(Action::Capture(None)),
                    Key::Backspace | Key::Delete if !modifiers.any() => {
                        actions.push(Action::SetShortcut { id, global, chord: None })
                    }
                    _ => {
                        if let Some(chord) = crate::shortcuts::chord_of(key, modifiers) {
                            // A global chord without a modifier would take the key from every program.
                            if global && !chord.has_modifier() {
                                self.toast("A global shortcut needs Ctrl, Alt, Shift or Win with it.", true);
                                continue;
                            }
                            actions.push(Action::SetShortcut { id, global, chord: Some(chord.to_string()) });
                        }
                    }
                }
                break;
            }
            return;
        }
        // A link pasted anywhere but into a text box is played.
        if !typing {
            let pasted: Option<String> = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(text) => Some(text.trim().to_string()),
                    _ => None,
                })
            });
            if let Some(text) = pasted.filter(|t| t.starts_with("http://") || t.starts_with("https://") || crate::sharelink::is_link(t)) {
                actions.push(Action::OpenLink(text));
            }
        }
        for (key, modifiers) in presses {
            let Some(chord) = crate::shortcuts::chord_of(key, modifiers) else { continue };
            // In a text box, keys without a modifier are the box's, and so are its own: copy, paste, undo.
            if typing && (!chord.has_modifier() || ["A", "C", "V", "X", "Z", "Y"].contains(&chord.key.as_str()) || matches!(key, Key::ArrowLeft | Key::ArrowRight)) {
                continue;
            }
            if !typing && ((key == Key::Backspace && !modifiers.any()) || (key == Key::ArrowLeft && modifiers.alt)) {
                actions.push(Action::Back);
                continue;
            }
            let found = crate::shortcuts::ACTIONS
                .iter()
                .find(|action| self.settings.shortcuts.in_app_chords(action).contains(&chord));
            if let Some(action) = found {
                self.shortcut(action.does, actions);
            }
        }
    }

    fn update_title(&mut self) {
        let title = match self.loaded.as_ref().or(self.resolving.as_ref()) {
            Some(track) => format!("{} · {} — Noctorium", track.title, track.artist_line()),
            None => TITLE.to_string(),
        };
        if title != self.last_title {
            self.host.command(host::WindowCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    // ---- each frame, whichever window draws it ---------------------------------------------------

    /// Before the window is drawn: what the threads sent, the timers that are due, and the colours to draw in.
    pub fn tick(&mut self) {
        self.receive();
        // Noctorium playlists: soon after a change, and every three minutes for what another device changed.
        if self.playlist_sync_at.is_some_and(|at| Instant::now() >= at) {
            self.playlist_sync_at = Some(Instant::now() + std::time::Duration::from_secs(180));
            self.sync_playlists();
        }
        // Every six hours, for a Noctorium left playing in the tray.
        if self.settings.check_updates && !self.checking_update && self.update_ready.is_none() && self.update_checked.elapsed() > std::time::Duration::from_secs(6 * 3600) {
            self.update_checked = Instant::now();
            self.checking_update = true;
            self.spawn(|| Event::Update(crate::update::check()));
        }
        // The day and the night turn by themselves.
        let due = self.settings.looks.day_and_night.due(crate::morelooks::minute_of_day(), self.system_dark);
        if let Some(due) = due.filter(|d| *d != self.settings.theme).map(str::to_string) {
            self.settings.theme = due;
            self.save_settings();
            if let Some(url) = self.queue.current().and_then(|t| t.artwork_url.clone()) {
                self.fetch_artwork_colour(url);
            }
        }
        // Worked out every frame: the accent may follow the cover.
        let artwork = self.artwork_colour();
        self.palette = theme::palette_for(&self.settings.theme, &self.settings.looks, artwork);
    }

    /// After the window is drawn and what the listener did is done: everything that keeps the app in step with
    /// the player, the services and the system. Asks to be woken again while there is something to keep up with.
    pub fn settle(&mut self) {
        if self.settings.lyrics_open {
            self.fetch_lyrics_if_open();
        }
        // As a front-end, Noctorium keeps the timers, the presence, Connect and the scrobbles of what it plays.
        if self.noctorium.is_none() {
            self.watch();
            self.update_presence();
            self.update_account_presence();
        }
        self.keep_tray_in_step();
        self.feed_widgets();
        if self.noctorium.is_none() {
            self.feed_connect();
            self.track_listening();
            self.crossfade_if_due();
        }
        self.poll_authorization();
        self.run_quick_search();
        if self.in_room() {
            self.follow_room();
            self.host.wake_after(Duration::from_millis(500));
        }
        if self.sleep.is_some() || self.authorizing.is_some() {
            self.host.wake_after(Duration::from_millis(500));
        }
        self.update_title();
        if self.queue_dirty.is_some_and(|at| at.elapsed() > Duration::from_secs(2)) {
            self.save_queue();
        }
        self.toasts.retain(|t| t.at.elapsed() < Duration::from_secs(if t.error { 7 } else { 3 }));
        let state = self.engine.state();
        if matches!(state.status, Status::Playing | Status::Loading) || self.resolving.is_some() || !self.toasts.is_empty() {
            let pace = if self.page == Page::NowPlaying && (self.settings.visualiser || self.visualiser_open) && state.status == Status::Playing { 33 } else { 200 };
            self.host.wake_after(Duration::from_millis(pace));
        }
    }

    /// The window was asked to close. True when it should stay open: closing to the tray leaves the music playing.
    pub fn close_to_tray(&mut self) -> bool {
        if !(self.settings.close_to_tray && self.tray.is_some() && !self.quitting) {
            return false;
        }
        self.host.command(host::WindowCommand::Minimise(true));
        self.window_minimised = true;
        if !self.told_about_tray {
            self.told_about_tray = true;
            self.toast("Noctorium is still playing, in the tray. Quit it from there.", false);
        }
        true
    }

    /// What closing does, whichever window: everything saved, and mpv let go.
    pub fn shut_down(&mut self) {
        self.save_spotify_tokens();
        // Noctorium's queue is its own to keep.
        if self.noctorium.is_none() {
            self.save_queue();
        }
        self.save_settings();
        self.engine.stop();
        // A moment for the mpv thread to let go of its player before the process ends.
        std::thread::sleep(Duration::from_millis(150));
    }

    /// Carries out what the listener did.
    pub fn act(&mut self, action: Action) {
        self.perform(action);
    }

    pub fn engine_state(&self) -> crate::mpv::PlaybackState {
        self.engine.state()
    }

    pub fn events_sender(&self) -> Sender<Event> {
        self.events.clone()
    }

    /// The window was minimised or brought back by the listener, not by the app.
    pub fn set_window_minimised(&mut self, minimised: bool) {
        self.window_minimised = minimised;
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick();
        // egui is dressed in the palette only when it changed.
        let palette = self.palette;
        let look = (palette, self.settings.looks.corners, theme::skin_of(&self.settings.theme));
        if self.applied_look != Some(look) {
            theme::apply(ctx, &palette, look.1, look.2);
            self.applied_look = Some(look);
        }
        widgets::BADGE_MARKS.store(
            self.settings.looks.badges == crate::looks::ServiceBadgeStyle::Marks,
            std::sync::atomic::Ordering::Relaxed,
        );
        // The App icon setting: the mark inside reads CLASSIC_ICON as it draws; the window and the tray are told on a change.
        let classic = self.settings.looks.app_icon == crate::looks::AppIconStyle::Classic;
        if widgets::CLASSIC_ICON.swap(classic, std::sync::atomic::Ordering::Relaxed) != classic {
            let icon = widgets::app_icon();
            if let Some(tray) = &self.tray {
                tray.set_icon(icon.rgba.clone(), icon.width);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(std::sync::Arc::new(icon))));
        }
        icons::set_icon_set(self.settings.looks.icons);
        icons::set_buttons(self.settings.looks.like_icon, self.settings.looks.button_shape);
        widgets::set_browsing(&self.settings.looks);
        let text_size = self.settings.looks.text_size.scale();
        if self.applied_text_size != Some(text_size) {
            ctx.set_zoom_factor(text_size);
            self.applied_text_size = Some(text_size);
        }
        let animations = self.settings.looks.animations;
        if self.applied_animations != Some(animations) {
            ctx.all_styles_mut(|style| style.animation_time = if animations { 1.0 / 12.0 } else { 0.0 });
            self.applied_animations = Some(animations);
        }
        let fonts = (self.settings.looks.font, self.settings.looks.lyrics_font);
        if self.applied_font != Some(fonts) {
            theme::install_fonts(ctx, fonts.0, fonts.1);
            self.applied_font = Some(fonts);
        }
        self.system_dark = ctx.system_theme().map(|t| t == egui::Theme::Dark);
        // The light eases from one cover's colour to the next rather than jumping.
        let target = self.glow_target();
        self.glow_colour = match (self.glow_colour, target) {
            (Some(now), Some((wanted, _))) if now != wanted && self.settings.looks.animations => {
                let dt = ctx.input(|i| i.stable_dt).min(0.1);
                ctx.request_repaint();
                Some(theme::mix(now, wanted, (dt * 3.0).min(1.0)).max_towards(wanted))
            }
            (_, Some((wanted, _))) => Some(self.glow_colour.unwrap_or(wanted)),
            (_, None) => None,
        };

        let mut actions: Vec<Action> = Vec::new();
        self.shortcuts(ctx, &mut actions);
        if let Some(mut capture) = self.capture.take() {
            capture.step(self, ctx, &mut actions);
            self.capture = Some(capture);
        }
        let mut inputs = std::mem::take(&mut self.inputs);
        widgets::paint_background(ctx, &self.palette, self.glow_colour.zip(target.map(|(_, g)| g)));
        let (wanted, blur) = (&self.settings.looks.page_picture, self.settings.looks.page_blur.min(40));
        if !wanted.is_empty() {
            if self.page_picture.as_ref().is_none_or(|(path, at, _)| path != wanted || *at != blur) {
                self.page_picture = Some((wanted.clone(), blur, drawing::load_picture(ctx, wanted, blur)));
            }
            if let Some((_, _, Some(picture))) = &self.page_picture {
                drawing::paint_picture(ctx, picture, self.palette.page, self.settings.looks.page_dim);
            }
        }
        // What moves behind the pages, over their picture; not under the Windows themes, which are skins.
        if theme::skin_of(&self.settings.theme) == theme::Skin::Standard {
            let looks = &self.settings.looks;
            let beat = if looks.motion_with_beat { drawing::beat_of(self.engine.state().analysis.as_ref()) } else { 0.0 };
            let painter = ctx.layer_painter(egui::LayerId::background());
            drawing::paint_motion(ctx, &painter, ctx.screen_rect(), looks.page_motion_now(), beat, self.palette.accent, self.palette.card, looks.animations);
        }
        if self.settings.theme == shadow::KEY {
            let wanted = &self.settings.looks.shadow_picture;
            if self.shadow_picture.as_ref().is_none_or(|(path, _)| path != wanted) {
                self.shadow_picture = Some((wanted.clone(), shadow::load(ctx, wanted)));
            }
            shadow::paint_backdrop(ctx, self.shadow_picture.as_ref().and_then(|(_, t)| t.as_ref()));
        }
        if let Some(started) = self.shadow_takeover {
            shadow::paint_takeover(ctx, started);
            if started.elapsed() >= shadow::TAKEOVER {
                self.shadow_takeover = None;
                self.quitting = true;
                self.host.command(host::WindowCommand::Close);
            }
        }
        pages::skin_title_bar(self, ctx);
        // A first start: the setup, in place of the player and the pages, until it is finished or skipped.
        if !self.settings.setup_done {
            pages::first_time_setup(self, ctx, &mut inputs, &mut actions);
        } else if self.mini {
            player::mini_player(self, ctx, &mut inputs, &mut actions);
        } else {
            player::player_bar(self, ctx, &mut inputs, &mut actions);
            pages::rail(self, ctx, &mut actions);
            if self.settings.lyrics_open {
                player::lyrics_panel(self, ctx, &mut actions);
            }
            pages::central(self, ctx, &mut inputs, &mut actions);
        }
        widgets::toasts(self, ctx);
        let mut quick = self.quick.take();
        pages::quick_search(self, ctx, quick.as_mut(), &mut actions);
        self.quick = quick;
        if self.show_shortcuts {
            pages::shortcuts_window(self, ctx, &mut actions);
        }
        self.inputs = inputs;
        if self.inputs.editing.is_some() {
            pages::edit_details_window(self, ctx, &mut actions);
        }
        for action in actions {
            self.perform(action);
        }

        self.settle();
        // Closing with "close to the tray" on leaves Noctorium playing there.
        if ctx.input(|i| i.viewport().close_requested()) && self.close_to_tray() {
            self.host.command(host::WindowCommand::CancelClose);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shut_down();
    }
}

trait Towards {
    fn max_towards(self, target: Color32) -> Color32;
}

impl Towards for Color32 {
    /// Snaps the last step, so easing ends rather than creeping a unit at a time for ever.
    fn max_towards(self, target: Color32) -> Color32 {
        let close = |a: u8, b: u8| (a as i16 - b as i16).abs() <= 2;
        if close(self.r(), target.r()) && close(self.g(), target.g()) && close(self.b(), target.b()) {
            target
        } else {
            self
        }
    }
}

/// Opens a link in the browser, or a folder in the file manager.
fn open_externally(target: &str) {
    let mut command = if cfg!(windows) {
        let mut c = std::process::Command::new("explorer");
        c.arg(target);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(target);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };
    let _ = command.spawn();
}

/// A Google Drive access token good for now, refreshed first where it has run out, for Noctorium playlists.
fn google_token(places: &store::Places, cloud: &crate::noctplaylists::CloudSettings) -> Result<String, String> {
    use crate::noctplaylists::{GoogleTokens, GOOGLE_SECRET, GOOGLE_TOKENS};
    let tokens: GoogleTokens = crate::secrets::load(places, GOOGLE_TOKENS)
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or("Sign in to Google Drive to sync.")?;
    if tokens.expires_at_epoch_seconds > store::now_seconds() {
        return Ok(tokens.access_token);
    }
    let secret = crate::secrets::load(places, GOOGLE_SECRET).ok_or("Paste your Google client's secret in Settings first.")?;
    let refresh = tokens.refresh_token.ok_or("Sign in to Google Drive again.")?;
    let fresh = crate::noctplaylists::google_refresh(&cloud.google_client_id, &secret, &refresh)?;
    if let Ok(text) = serde_json::to_string(&fresh) {
        crate::secrets::save(places, GOOGLE_TOKENS, &text);
    }
    Ok(fresh.access_token)
}

/// What a sign-in came to, as the window's events: signed in, refused, or two-step verification asking for a code.
fn outcome_event(result: Result<crate::account::Outcome, String>) -> Event {
    match result {
        Ok(crate::account::Outcome::SignedIn(user, token)) => Event::AccountSignedIn { result: Ok((user, token)), quietly: false },
        Ok(crate::account::Outcome::Verify(asked)) => Event::AccountVerify(asked),
        Err(why) => Event::AccountSignedIn { result: Err(why), quietly: false },
    }
}
