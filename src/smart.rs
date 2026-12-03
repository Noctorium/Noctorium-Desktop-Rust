//! Smart playlists: a playlist made from rules, its songs chosen afresh each time it is opened. Base's
//! `SmartPlaylist.kt` in Rust, kept in the same `smart` field of `playlists.json`, so either player keeps the other's.

use crate::domain::{LocalPlaylist, ProviderType, Track};
use crate::store::HistoryEntry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SmartRuleKind {
    Liked,
    NotLiked,
    PlayedWithinDays,
    NotPlayedWithinDays,
    NewWithinDays,
    PlayedAtLeast,
    Service,
    Artist,
    ShorterThanSeconds,
    LongerThanSeconds,
}

impl SmartRuleKind {
    pub const ALL: [SmartRuleKind; 10] = [
        SmartRuleKind::Liked, SmartRuleKind::NotLiked, SmartRuleKind::PlayedWithinDays, SmartRuleKind::NotPlayedWithinDays,
        SmartRuleKind::NewWithinDays, SmartRuleKind::PlayedAtLeast, SmartRuleKind::Service, SmartRuleKind::Artist,
        SmartRuleKind::ShorterThanSeconds, SmartRuleKind::LongerThanSeconds,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SmartRuleKind::Liked => "Liked",
            SmartRuleKind::NotLiked => "Not liked",
            SmartRuleKind::PlayedWithinDays => "Played in the last … days",
            SmartRuleKind::NotPlayedWithinDays => "Not played in the last … days",
            SmartRuleKind::NewWithinDays => "First played in the last … days",
            SmartRuleKind::PlayedAtLeast => "Played at least … times",
            SmartRuleKind::Service => "From the service",
            SmartRuleKind::Artist => "By the artist",
            SmartRuleKind::ShorterThanSeconds => "Shorter than … seconds",
            SmartRuleKind::LongerThanSeconds => "Longer than … seconds",
        }
    }

    /// A new rule of this kind, with a value to start from: the other players'.
    pub fn fresh(self) -> SmartRule {
        let number = match self {
            SmartRuleKind::PlayedWithinDays | SmartRuleKind::NotPlayedWithinDays => 30,
            SmartRuleKind::NewWithinDays => 7,
            SmartRuleKind::PlayedAtLeast => 3,
            SmartRuleKind::ShorterThanSeconds => 150,
            SmartRuleKind::LongerThanSeconds => 360,
            _ => 0,
        };
        let text = if self == SmartRuleKind::Service { "YOUTUBE_MUSIC".to_string() } else { String::new() };
        SmartRule { kind: self, number, text }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmartRule {
    pub kind: SmartRuleKind,
    #[serde(default)]
    pub number: i64,
    #[serde(default)]
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SmartOrder {
    MostPlayed,
    LastPlayed,
    LongestAgo,
    Random,
    Title,
}

impl SmartOrder {
    pub const ALL: [SmartOrder; 5] = [SmartOrder::MostPlayed, SmartOrder::LastPlayed, SmartOrder::LongestAgo, SmartOrder::Random, SmartOrder::Title];

    pub fn label(self) -> &'static str {
        match self {
            SmartOrder::MostPlayed => "Most played",
            SmartOrder::LastPlayed => "Played most lately",
            SmartOrder::LongestAgo => "Played longest ago",
            SmartOrder::Random => "Shuffled",
            SmartOrder::Title => "By title",
        }
    }
}

fn yes() -> bool {
    true
}
fn fifty() -> i64 {
    50
}
fn most_played() -> SmartOrder {
    SmartOrder::MostPlayed
}

/// The rules, every one or any, at most [`SmartRules::limit`] songs, in an order. Kotlin leaves out what is at its default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartRules {
    #[serde(default)]
    pub rules: Vec<SmartRule>,
    #[serde(default = "yes")]
    pub match_all: bool,
    #[serde(default = "fifty")]
    pub limit: i64,
    #[serde(default = "most_played")]
    pub order: SmartOrder,
}

impl Default for SmartRules {
    fn default() -> Self {
        SmartRules { rules: Vec::new(), match_all: true, limit: 50, order: SmartOrder::MostPlayed }
    }
}

pub const MAX_LIMIT: i64 = 500;

/// The services the service rule offers; YouTube Music stands for YouTube too.
pub const SERVICES: [ProviderType; 9] = [
    ProviderType::YoutubeMusic, ProviderType::Soundcloud, ProviderType::Spotify, ProviderType::Bandcamp, ProviderType::Vk,
    ProviderType::AppleMusic, ProviderType::Deezer, ProviderType::Tidal, ProviderType::Local,
];
const DAY: i64 = 86_400;

/// Six to start from, offered when one is made.
pub fn ready_made() -> Vec<(&'static str, SmartRules)> {
    use SmartRuleKind::*;
    let rule = |kind, number| SmartRule { kind, number, text: String::new() };
    let rules = |rules: Vec<SmartRule>, limit, order| SmartRules { rules, match_all: true, limit, order };
    vec![
        ("On repeat", rules(vec![rule(PlayedWithinDays, 30), rule(PlayedAtLeast, 3)], 50, SmartOrder::MostPlayed)),
        ("Forgotten likes", rules(vec![rule(Liked, 0), rule(NotPlayedWithinDays, 90)], 50, SmartOrder::Random)),
        ("New to you", rules(vec![rule(NewWithinDays, 7)], 50, SmartOrder::LastPlayed)),
        ("Rediscover", rules(vec![rule(PlayedAtLeast, 3), rule(NotPlayedWithinDays, 60)], 50, SmartOrder::Random)),
        ("Short songs", rules(vec![rule(ShorterThanSeconds, 150)], 50, SmartOrder::Random)),
        ("Liked mix", rules(vec![rule(Liked, 0)], 100, SmartOrder::Random)),
    ]
}

fn loose(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The songs [rules] choose from every song known here: the history's (`played_at` in seconds) and the playlists'.
pub fn tracks(rules: &SmartRules, history: &[HistoryEntry], playlists: &[LocalPlaylist], is_liked: impl Fn(&Track) -> bool, now: i64, seed: u64) -> Vec<Track> {
    // Each song once, in the order first met, with its listens newest first.
    let mut order: Vec<String> = Vec::new();
    let mut known: HashMap<String, (Track, Vec<i64>)> = HashMap::new();
    for entry in history {
        let key = entry.track.queue_key();
        known.entry(key.clone()).or_insert_with(|| { order.push(key); (entry.track.clone(), Vec::new()) }).1.push(entry.played_at);
    }
    for track in playlists.iter().filter(|p| p.smart.is_none()).flat_map(|p| &p.tracks) {
        let key = track.queue_key();
        known.entry(key.clone()).or_insert_with(|| { order.push(key); (track.clone(), Vec::new()) });
    }
    let matches = |rule: &SmartRule, (track, at): &(Track, Vec<i64>)| {
        let since = now - rule.number * DAY;
        let length = track.duration_ms.unwrap_or(0);
        match rule.kind {
            SmartRuleKind::Liked => is_liked(track),
            SmartRuleKind::NotLiked => !is_liked(track),
            SmartRuleKind::PlayedWithinDays => at.iter().any(|&t| t >= since),
            SmartRuleKind::NotPlayedWithinDays => !at.iter().any(|&t| t >= since),
            SmartRuleKind::NewWithinDays => at.iter().min().is_some_and(|&first| first >= since),
            SmartRuleKind::PlayedAtLeast => at.len() as i64 >= rule.number,
            SmartRuleKind::Service => {
                let youtube = ["YOUTUBE_MUSIC", "YOUTUBE_VIDEO"];
                let name = track.provider.key_name();
                name == rule.text || (youtube.contains(&name) && youtube.contains(&rule.text.as_str()))
            }
            SmartRuleKind::Artist => !rule.text.trim().is_empty() && track.artists.iter().any(|a| loose(&a.name) == loose(&rule.text)),
            SmartRuleKind::ShorterThanSeconds => length > 0 && length < rule.number * 1000,
            SmartRuleKind::LongerThanSeconds => length > rule.number * 1000,
        }
    };
    let mut chosen: Vec<&(Track, Vec<i64>)> = order
        .iter()
        .map(|key| &known[key])
        .filter(|song| {
            rules.rules.is_empty()
                || if rules.match_all { rules.rules.iter().all(|r| matches(r, song)) } else { rules.rules.iter().any(|r| matches(r, song)) }
        })
        .collect();
    let last = |song: &&(Track, Vec<i64>)| song.1.iter().copied().max().unwrap_or(0);
    match rules.order {
        SmartOrder::MostPlayed => chosen.sort_by_key(|s| std::cmp::Reverse(s.1.len())),
        SmartOrder::LastPlayed => chosen.sort_by_key(|s| std::cmp::Reverse(last(s))),
        SmartOrder::LongestAgo => chosen.sort_by_key(last),
        SmartOrder::Title => chosen.sort_by_key(|s| s.0.title.to_lowercase()),
        SmartOrder::Random => {
            // A small xorshift: no crate for a shuffle.
            let mut state = seed | 1;
            for i in (1..chosen.len()).rev() {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                chosen.swap(i, (state % (i as u64 + 1)) as usize);
            }
        }
    }
    chosen.into_iter().take(rules.limit.clamp(1, MAX_LIMIT) as usize).map(|s| s.0.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Artist;

    fn song(id: &str, seconds: i64, provider: ProviderType) -> Track {
        Track {
            provider,
            id: id.into(),
            title: id.into(),
            artists: vec![Artist { id: id.into(), name: format!("Artist {id}"), provider }],
            album: None,
            duration_ms: Some(seconds * 1000),
            artwork_url: None,
            source_url: String::new(),
        }
    }

    #[test]
    fn rules_choose_order_and_limit() {
        let now = 100 * DAY;
        let (a, b, c) = (song("a", 120, ProviderType::YoutubeMusic), song("b", 300, ProviderType::YoutubeMusic), song("c", 100, ProviderType::YoutubeVideo));
        let heard = |track: &Track, days: i64| HistoryEntry { track: track.clone(), played_at: now - days * DAY };
        let history = vec![heard(&a, 1), heard(&a, 2), heard(&b, 50), heard(&a, 200)];
        let mut mine = LocalPlaylist::create("P", 0);
        mine.tracks = vec![c.clone()];
        let liked = |t: &Track| t.id == "b";
        let keys = |rules: SmartRules| tracks(&rules, &history, std::slice::from_ref(&mine), liked, now, 7).into_iter().map(|t| t.id).collect::<Vec<_>>();
        let rule = |kind, number| SmartRule { kind, number, text: String::new() };
        let with = |rules, match_all, order| SmartRules { rules, match_all, limit: 50, order };
        use SmartRuleKind::*;

        assert_eq!(keys(with(vec![rule(PlayedWithinDays, 30), rule(PlayedAtLeast, 3)], true, SmartOrder::MostPlayed)), ["a"]);
        assert_eq!(keys(with(vec![rule(Liked, 0), rule(NotPlayedWithinDays, 30)], true, SmartOrder::MostPlayed)), ["b"]);
        assert_eq!(keys(with(vec![rule(Liked, 0), rule(ShorterThanSeconds, 110)], false, SmartOrder::Title)), ["b", "c"]);
        assert_eq!(keys(with(vec![SmartRule { kind: Service, number: 0, text: "YOUTUBE_MUSIC".into() }], true, SmartOrder::Title)), ["a", "b", "c"]);
        assert_eq!(keys(with(vec![rule(NewWithinDays, 60)], true, SmartOrder::MostPlayed)), ["b"]);
        assert_eq!(keys(with(vec![SmartRule { kind: Artist, number: 0, text: "artist C".into() }], true, SmartOrder::MostPlayed)), ["c"]);
        assert_eq!(keys(SmartRules { limit: 2, ..SmartRules::default() }), ["a", "b"]);
        let mut shuffled = keys(with(vec![], true, SmartOrder::Random));
        shuffled.sort();
        assert_eq!(shuffled, ["a", "b", "c"]);
    }

    #[test]
    fn reads_kotlins_rules_with_defaults_left_out() {
        let rules: SmartRules = serde_json::from_str(r#"{"rules":[{"kind":"LIKED"}],"order":"RANDOM"}"#).unwrap();
        assert_eq!(rules, SmartRules { rules: vec![SmartRule { kind: SmartRuleKind::Liked, number: 0, text: String::new() }], match_all: true, limit: 50, order: SmartOrder::Random });
    }
}
