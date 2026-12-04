//! The first-time setup, as Noctorium-Base's `SetupStep` has it: the same steps in the same words on every Noctorium.
//! Shown once -- on a first start, until it is finished or skipped -- by `Settings::setup_done`.

use crate::bangs::SearchMode;

/// Base's steps but RESTORE: the Noctorium account here is under Settings, and opening it would end the setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Look,
    Taste,
    Bring,
    Sound,
    Search,
    Done,
}

impl Step {
    pub const ALL: [Step; 7] = [Step::Welcome, Step::Look, Step::Taste, Step::Bring, Step::Sound, Step::Search, Step::Done];
    /// "Quick start": as Base's `SetupStep.QUICK`.
    pub const QUICK: [Step; 4] = [Step::Welcome, Step::Look, Step::Taste, Step::Done];

    pub fn title(self) -> &'static str {
        match self {
            Step::Welcome => "Welcome to Noctorium",
            Step::Look => "Pick a look",
            Step::Taste => "What do you like?",
            Step::Bring => "Bring your music",
            Step::Sound => "Sound",
            Step::Search => "Where to search",
            Step::Done => "You're all set",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Step::Welcome => "YouTube Music, SoundCloud, Spotify, Bandcamp and more, in one player. Tell it what you like and it starts playing \u{2014} or skip all of this, and choose later in Settings.",
            Step::Look => "A theme to start with. There are many more in Settings, and an accent of your own.",
            Step::Taste => "Tap a few moods and name artists you love. Your first mix is made from them.",
            Step::Bring => "Your playlists from elsewhere: sign in to YouTube Music, SoundCloud, Spotify and more.",
            Step::Sound => "Songs that blend into each other, or each on its own. Change it any time in Settings.",
            Step::Search => "Which services a search asks. A bang at the start or end \u{2014} !ytm, !sc, !sp \u{2014} sends one search to one service.",
            Step::Done => "Your first mix is ready. Search for anything, or paste a link from YouTube, SoundCloud, Spotify or TikTok.",
        }
    }

    pub fn path(quick: bool) -> &'static [Step] {
        if quick { &Step::QUICK } else { &Step::ALL }
    }

    /// Where it is on its path; a step off the quick path counts on the whole way.
    pub fn index(self, quick: bool) -> usize {
        let path = Step::path(quick && Step::QUICK.contains(&self));
        path.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn next(self, quick: bool) -> Option<Step> {
        let quick = quick && Step::QUICK.contains(&self);
        Step::path(quick).get(self.index(quick) + 1).copied()
    }

    pub fn previous(self, quick: bool) -> Option<Step> {
        let quick = quick && Step::QUICK.contains(&self);
        self.index(quick).checked_sub(1).map(|i| Step::path(quick)[i])
    }

    /// "Step 2 of 7".
    pub fn progress(self, quick: bool) -> String {
        let quick = quick && Step::QUICK.contains(&self);
        format!("Step {} of {}", self.index(quick) + 1, Step::path(quick).len())
    }
}

/// The sound choices: Base's `SoundPreset` without data saving, which a computer has no setting for.
pub const SOUND: [(&str, &str, u32); 2] = [
    ("Best sound", "Each song on its own, the best audio every service offers.", 0),
    ("Balanced", "Songs that blend into each other over four seconds.", 4),
];

/// Taps an artist in or out of the taste, as Base's `Taste.toggleArtist`: any case, trimmed, at most 30.
pub fn toggle_artist(artists: &mut Vec<String>, name: &str) {
    let name: String = name.trim().chars().take(80).collect();
    if name.is_empty() {
        return;
    }
    if let Some(at) = artists.iter().position(|a| a.eq_ignore_ascii_case(&name)) {
        artists.remove(at);
    } else if artists.len() < 30 {
        artists.push(name);
    }
}

/// Taps a mood, by its label in [`crate::moods::MOODS`], in or out of the taste.
pub fn toggle_mood(moods: &mut Vec<String>, label: &str) {
    if let Some(at) = moods.iter().position(|m| m == label) {
        moods.remove(at);
    } else if crate::moods::MOODS.iter().any(|(m, _)| *m == label) {
        moods.push(label.to_string());
    }
}

/// The themes the setup offers, by the names settings keep them under.
pub const THEMES: [&str; 8] = ["NOCTORIUM_NIGHT", "NOCTORIUM_DUSK", "NOCTORIUM_DAY", "CATPPUCCIN_MOCHA", "TOKYO_NIGHT", "ROSE_PINE", "NORD", "DRACULA"];

/// Where searches go: every service at once, or one of the two that need nothing set up.
pub const SEARCH_MODES: [SearchMode; 3] = [SearchMode::Hybrid, SearchMode::YoutubeMusic, SearchMode::Soundcloud];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{load_settings, save_settings, Places};

    #[test]
    fn steps_go_forward_and_back() {
        assert_eq!(Step::Welcome.next(false), Some(Step::Look));
        assert_eq!(Step::Done.next(false), None);
        assert_eq!(Step::Welcome.previous(false), None);
        assert_eq!(Step::Look.progress(false), "Step 2 of 7");
        // Quick start: look, taste, done.
        assert_eq!(Step::Taste.next(true), Some(Step::Done));
        assert_eq!(Step::Done.previous(true), Some(Step::Taste));
        assert_eq!(Step::Taste.progress(true), "Step 3 of 4");
        // A step off the quick path goes on the whole way.
        assert_eq!(Step::Sound.next(true), Some(Step::Search));
    }

    #[test]
    fn taste_toggles_in_and_out() {
        let mut artists = vec![];
        toggle_artist(&mut artists, "  Daft Punk ");
        toggle_artist(&mut artists, "");
        assert_eq!(artists, ["Daft Punk"]);
        toggle_artist(&mut artists, "daft punk");
        assert!(artists.is_empty());
        let mut moods = vec![];
        toggle_mood(&mut moods, "Chill");
        toggle_mood(&mut moods, "Not a mood");
        assert_eq!(moods, ["Chill"]);
        toggle_mood(&mut moods, "Chill");
        assert!(moods.is_empty());
    }

    #[test]
    fn the_setup_is_offered_on_a_first_start_only() {
        let folder = std::env::temp_dir().join(format!("noctorium-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let places = Places { root: Some(folder.clone()), neighbour: None };
        assert!(!load_settings(&places).setup_done, "no settings at all: a first start");
        // Something saved before finishing it: a restart offers it again.
        save_settings(&places, &load_settings(&places));
        assert!(!load_settings(&places).setup_done);
        // Finished: never again, whatever else is saved.
        let mut done = load_settings(&places);
        done.setup_done = true;
        save_settings(&places, &done);
        assert!(load_settings(&places).setup_done);
        // Settings from before there was a setup read as done, so an update does not show it.
        std::fs::write(folder.join("settings.json"), r#"{ "volume": 0.5 }"#).unwrap();
        assert!(load_settings(&places).setup_done);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
