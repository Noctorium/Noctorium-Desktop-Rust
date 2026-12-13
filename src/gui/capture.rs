//! Pictures of the window, for working on it: with `NOCTORIUM_CAPTURE` set to a folder, Noctorium opens
//! each page named in `NOCTORIUM_CAPTURE_PAGES` in turn, saves a PNG of it there, and closes.
//!
//! ```text
//! NOCTORIUM_CAPTURE=shots NOCTORIUM_CAPTURE_PAGES="home,search:daft punk,settings" noctorium
//! ```
//!
//! A page is `home`, `search:<words>`, `library`, `queue` or `settings`. Three steps take no picture of
//! their own and change what the pages after them show: `theme:<KEY>` switches the theme, `play` plays the
//! search's first song, and `lyrics` opens the lyrics. `looks:<name>=<VALUE>;...` changes Settings ›
//! Personalisation by the names it is saved under, `looks:nowPlaying=STAGE;cover=RECORD`, and
//! `code:<typed>` enters a code in Settings › Experimental, `code:sh@d0w`, and
//! `settings:<words>` opens Settings searched for those words, and `settingspage:<Name>` one page of
//! Settings by its name in the code, `settingspage:Theme`. Each waits `NOCTORIUM_CAPTURE_WAIT` seconds (eight by default) for the
//! services to answer and the covers to arrive.
//!
//! `mini` turns to the mini player and pictures it. `editbar` and `editnowplaying` open the editors, and
//! `barpreset:<n>` / `nppreset:<n>` put the editor's nth starting point on, switched on.
//!
//! `artist:sc|<name>|<profile>` and `artist:ytm|<name>` open an artist's page.
//!
//! Radio has steps of its own that take no picture: `radio`, `music`, `artists` and `playlists` choose the search's kind, `ctrlf`
//! switches it as Ctrl+F in the quick search bar does, `country:<CODE>` picks a country (`country:` for
//! everywhere), `menu:<name>` holds the `kind`, `quickkind` or `country` menu open for the pictures after it
//! (`menu:` lets it go), and `playstation` tunes in to the first station found.

use super::{Action, App, Page};
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Capture {
    folder: PathBuf,
    steps: Vec<String>,
    next: usize,
    started: Instant,
    wait: Duration,
    requested: bool,
    /// Whether this step has done what it does, which it does once.
    acted: bool,
}

impl Capture {
    pub fn from_environment() -> Option<Capture> {
        let folder = PathBuf::from(std::env::var_os("NOCTORIUM_CAPTURE").filter(|v| !v.is_empty())?);
        let steps = std::env::var("NOCTORIUM_CAPTURE_PAGES")
            .unwrap_or_else(|_| "home".into())
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let wait = std::env::var("NOCTORIUM_CAPTURE_WAIT")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(8.0);
        let _ = std::fs::create_dir_all(&folder);
        Some(Capture {
            folder,
            steps,
            next: 0,
            started: Instant::now(),
            wait: Duration::from_secs_f32(wait),
            requested: false,
            acted: false,
        })
    }

    /// Moves to the next page, takes its picture once it has had time to fill in, and closes at the end.
    pub fn step(&mut self, app: &App, ctx: &egui::Context, actions: &mut Vec<Action>) {
        ctx.request_repaint_after(Duration::from_millis(100));
        let images: Vec<egui::ColorImage> = ctx.input(|i| {
            i.raw
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some((**image).clone()),
                    _ => None,
                })
                .collect()
        });
        if let Some(image) = images.into_iter().next() {
            let name = sanitise(&self.steps[self.next]);
            let path = self.folder.join(format!("{:02}-{name}.png", self.next + 1));
            let [w, h] = image.size;
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            if let Some(buffer) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buffer.save(&path);
                println!("Saved {}", path.display());
            }
            self.next += 1;
            self.requested = false;
            self.acted = false;
            self.started = Instant::now();
        }
        if self.next >= self.steps.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let step = self.steps[self.next].clone();
        let search_pending = app.search.results.iter().any(|(_, r)| r.is_none());
        if step == "play" && (app.search.results.is_empty() || search_pending) {
            return;
        }
        if step == "playstation" && (app.radio.loading || app.radio.stations.is_empty()) {
            return;
        }
        if !self.acted || app_page_differs(app, &step) {
            println!("Step {}: {step}", self.next + 1);
            open(&step, app, ctx, actions);
            self.acted = true;
        }
        let radio_step = matches!(step.as_str(), "radio" | "music" | "ctrlf" | "playstation") || step.starts_with("country:") || step.starts_with("menu:");
        if radio_step || step.starts_with("theme:") || step.starts_with("looks:") || step.starts_with("wear:") || step.starts_with("volume:") || step.starts_with("picture:") || step.starts_with("barpreset:") || step.starts_with("nppreset:") || step == "play" || step == "lyrics" || step == "diagnose" || step == "edit" {
            // Nothing to picture; the theme is for the pages after it.
            if self.started.elapsed() > Duration::from_millis(300) {
                self.next += 1;
                self.acted = false;
                self.started = Instant::now();
            }
            return;
        }
        if !self.requested && self.started.elapsed() > self.wait {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            self.requested = true;
        }
    }
}

fn app_page_differs(app: &App, step: &str) -> bool {
    match step {
        "mini" => !app.mini,
        "home" => app.page != Page::Home,
        "library" => app.page != Page::Library,
        "queue" => app.page != Page::Queue,
        "settings" => app.page != Page::Settings,
        s if s.starts_with("settings:") => app.page != Page::Settings,
        s if s.starts_with("settingspage:") => !matches!(app.page, Page::SettingsAt(_)),
        "nowplaying" => app.page != Page::NowPlaying,
        "editbar" | "editnowplaying" => !matches!(app.page, Page::Editor(_)),
        "shortcuts" => app.page != Page::Shortcuts,
        "services" => app.page != Page::Services,
        "connect" => app.page != Page::Connect,
        "profile" => app.page != Page::Profile,
        _ => false,
    }
}

fn open(step: &str, app: &App, ctx: &egui::Context, actions: &mut Vec<Action>) {
    if let Some(words) = step.strip_prefix("search:") {
        // Nothing typed searches nothing for music: the page as it opens.
        if words.trim().is_empty() && app.search_kind == super::SearchKind::Music {
            if app.page != Page::Search {
                actions.push(Action::Open(Page::Search));
            }
            return;
        }
        if app.search.query != words.trim() || app.page != Page::Search {
            actions.push(Action::CaptureSearch(words.to_string()));
        }
        return;
    }
    if step == "play" {
        for (provider, result) in &app.search.results {
            match result {
                Some(Ok(tracks)) => println!("  {}: {} songs", provider.display_name(), tracks.len()),
                Some(Err(why)) => println!("  {}: {why}", provider.display_name()),
                None => println!("  {}: still searching", provider.display_name()),
            }
        }
        let first = app.search.results.iter().find_map(|(_, r)| r.as_ref()?.as_ref().ok()?.first().cloned());
        if let (Some(track), true) = (first, app.loaded.is_none() && app.resolving.is_none()) {
            actions.push(Action::PlayList { tracks: vec![track], index: 0 });
        }
        return;
    }
    if let Some(words) = step.strip_prefix("quick:") {
        actions.push(Action::QuickSearchType(words.to_string()));
        return;
    }
    match step {
        "mini" => return actions.push(Action::Mini(true)),
        "radio" => return actions.push(Action::SetSearchKind(super::SearchKind::Radio)),
        "music" => return actions.push(Action::SetSearchKind(super::SearchKind::Music)),
        "artists" => return actions.push(Action::SetSearchKind(super::SearchKind::Artists)),
        "playlists" => return actions.push(Action::SetSearchKind(super::SearchKind::Playlists)),
        "lyrics" => return actions.push(Action::SetSearchKind(super::SearchKind::Lyrics)),
        "ctrlf" => return actions.push(Action::ToggleSearchKind),
        "playstation" => {
            if let Some(station) = app.radio.stations.first() {
                println!("  tuning in to {} ({})", station.title, station.source_url);
                actions.push(Action::PlayStation(station.clone()));
            }
            return;
        }
        _ => {}
    }
    // An artist's page: `artist:sc|ODESZA|https://soundcloud.com/odesza` or `artist:ytm|Daft Punk`.
    if let Some(action) = setup_capture_action(step) {
        return actions.push(action);
    }
    if let Some(spec) = step.strip_prefix("artist:") {
        let mut parts = spec.split('|');
        let provider = match parts.next().unwrap_or("") {
            "sc" => crate::domain::ProviderType::Soundcloud,
            _ => crate::domain::ProviderType::YoutubeMusic,
        };
        let name = parts.next().unwrap_or("").trim().to_string();
        let profile = parts.next().map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        let key = crate::artists::key(&crate::artists::ArtistRef { provider, name: name.clone(), profile: profile.clone(), artwork: None });
        if app.page != Page::Remote(key) {
            actions.push(Action::OpenArtist(crate::artists::ArtistRef { provider, name, profile, artwork: None }));
        }
        return;
    }
    if let Some(code) = step.strip_prefix("country:") {
        let code = code.trim().to_uppercase();
        return actions.push(Action::SetRadioCountry(Some(code).filter(|c| !c.is_empty())));
    }
    if let Some(menu) = step.strip_prefix("menu:") {
        return actions.push(Action::CaptureMenu(Some(menu.trim().to_string()).filter(|m| !m.is_empty())));
    }
    if step == "lyrics" {
        if !app.settings.lyrics_open {
            actions.push(Action::ToggleLyrics);
        }
        return;
    }
    if step == "edit" {
        if let Some(track) = app.queue.current() {
            actions.push(Action::EditDetails(track.clone(), track.title.clone(), track.artist_line()));
        }
        return;
    }
    // A code typed in Settings › Experimental, looked up as typing it there would: `code:sh@d0w`.
    if let Some(typed) = step.strip_prefix("code:") {
        match super::settings::ExperimentalCode::find(typed) {
            Some(code) => actions.push(Action::Code(code)),
            None => println!("  no code {typed}"),
        }
        return;
    }
    if step == "diagnose" {
        actions.push(Action::RunDiagnostics);
        return;
    }
    if let Some(name) = step.strip_prefix("settingspage:") {
        match super::settings::SettingsPage::ALL.iter().find(|p| format!("{p:?}").eq_ignore_ascii_case(name)) {
            Some(page) => actions.push(Action::Open(Page::SettingsAt(*page))),
            None => println!("  no settings page {name}"),
        }
        return;
    }
    if let Some(words) = step.strip_prefix("settings:") {
        actions.push(Action::CaptureSettingsQuery(words.to_string()));
        return;
    }
    // `wear:Neon` puts on a look that comes with Noctorium, and `wear:` takes it off.
    if let Some(name) = step.strip_prefix("wear:") {
        let mut settings = app.settings.clone();
        match crate::morelooks::built_in().iter().find(|l| crate::morelooks::look_name(l) == name) {
            Some(look) => crate::morelooks::wear(&mut settings, look),
            None => crate::morelooks::undo(&mut settings),
        }
        actions.push(Action::SetSettings(Box::new(settings)));
        return;
    }
    // `volume:DIAL|NEON|CLICK` is the volume's look, its pop-out held open in the pictures after it.
    if let Some(look) = step.strip_prefix("volume:") {
        let mut looks = app.settings.looks.clone();
        let parts: Vec<&str> = look.split('|').collect();
        if let [shape, style, opens] = parts[..] {
            let value = serde_json::json!({ "shape": shape, "style": style, "opens": opens, "quickLevels": true });
            match serde_json::from_value(value) {
                Ok(volume) => looks.volume = volume,
                Err(why) => println!("  volume: {why}"),
            }
        }
        actions.push(Action::SetLooks(Box::new(looks)));
        ctx.data_mut(|d| d.insert_temp(super::volume::open_id(), !look.ends_with("INLINE")));
        return;
    }
    if let Some(path) = step.strip_prefix("picture:") {
        actions.push(Action::SetPagePicture(path.to_string()));
        return;
    }
    // `barpreset:2` puts the editor's third bar on, `nppreset:0` the first Now playing.
    if let Some(n) = step.strip_prefix("barpreset:").and_then(|n| n.parse::<usize>().ok()) {
        let mut looks = app.settings.looks.clone();
        if let Some(p) = crate::editor::CustomPlayerBar::presets().into_iter().nth(n) {
            looks.custom_player_bar = crate::editor::CustomPlayerBar { on: true, ..p.value };
        }
        actions.push(Action::SetLooks(Box::new(looks)));
        return;
    }
    if let Some(n) = step.strip_prefix("nppreset:").and_then(|n| n.parse::<usize>().ok()) {
        let mut looks = app.settings.looks.clone();
        if let Some(p) = crate::editor::CustomNowPlaying::presets().into_iter().nth(n) {
            looks.custom_now_playing = crate::editor::CustomNowPlaying { on: true, ..p.value };
        }
        actions.push(Action::SetLooks(Box::new(looks)));
        return;
    }
    if let Some(pairs) = step.strip_prefix("looks:") {
        let mut looks = serde_json::to_value(&app.settings.looks).unwrap_or_default();
        for pair in pairs.split(';') {
            if let Some((name, value)) = pair.split_once('=') {
                looks[name.trim()] = match value.trim() {
                    "true" => serde_json::Value::Bool(true),
                    "false" => serde_json::Value::Bool(false),
                    // A list, its items between bars: playerButtons=SHUFFLE|STOP, or [] for none.
                    "[]" => serde_json::json!([]),
                    list if list.contains('|') => serde_json::json!(list.split('|').collect::<Vec<_>>()),
                    other => serde_json::Value::String(other.to_string()),
                };
            }
        }
        match serde_json::from_value::<crate::looks::Looks>(looks) {
            Ok(looks) => actions.push(Action::SetLooks(Box::new(looks))),
            Err(why) => println!("  looks: {why}"),
        }
        return;
    }
    if let Some(key) = step.strip_prefix("theme:") {
        if let Some(preset) = crate::theme::PRESETS.iter().find(|p| p.key == key) {
            if app.settings.theme != preset.key {
                actions.push(Action::SetTheme(preset.key));
            }
        }
        return;
    }
    let page = match step {
        "library" => Page::Library,
        "queue" => Page::Queue,
        "settings" => Page::Settings,
        "nowplaying" => Page::NowPlaying,
        "editbar" => Page::Editor(super::editor_page::Editing::PlayerBar),
        "editnowplaying" => Page::Editor(super::editor_page::Editing::NowPlaying),
        "shortcuts" => Page::Shortcuts,
        "services" => Page::Services,
        "connect" => Page::Connect,
        "profile" => Page::Profile,
        _ => Page::Home,
    };
    if app.page != page {
        actions.push(Action::Open(page));
    }
}

fn sanitise(step: &str) -> String {
    step.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect()
}

/// A capture step for the first-time setup: `setup:<step>` shows a step of it, `setup:skip` skips it.
pub fn setup_capture_action(step: &str) -> Option<Action> {
    let name = step.strip_prefix("setup:")?;
    if name == "skip" {
        return Some(Action::FinishSetup(None));
    }
    crate::setup::Step::ALL.into_iter().find(|s| format!("{s:?}").eq_ignore_ascii_case(name)).map(Action::SetupStep)
}
