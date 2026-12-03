//! Moods, and a radio's mix of new songs with the listener's own: Base's `radio/Radio.kt` in Rust.

use crate::domain::Track;
use std::collections::HashSet;

/// A mood's name, and what YouTube Music is searched for to find a song to start its radio from.
pub const MOODS: [(&str, &str); 7] = [
    ("Focus", "focus instrumental"),
    ("Gym", "workout motivation songs"),
    ("Chill", "chill vibes songs"),
    ("Party", "party hits"),
    ("Sleep", "calm sleep music"),
    ("Sad", "sad songs"),
    ("Happy", "happy upbeat songs"),
];

/// The choices of how much of a radio is the listener's own songs, out of a hundred.
pub const MIXES: [(u32, &str); 5] = [(0, "All new"), (25, "A quarter yours"), (50, "Half yours"), (75, "Mostly yours"), (100, "All yours")];

const MIN_SONGS: usize = 25;

fn loose(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// [fresh] with about [percent] in a hundred of the songs from [familiar] instead, spread evenly: the listener's own
/// songs by an artist the radio plays first, then the rest in their order. Nothing in [out], and no song twice.
pub fn mix(fresh: Vec<Track>, familiar: Vec<Track>, percent: u32, out: &HashSet<String>) -> Vec<Track> {
    let share = percent.min(100) as usize;
    let mut seen = HashSet::new();
    let mut once = |t: &Track| {
        let key = t.queue_key();
        !out.contains(&key) && seen.insert(key)
    };
    let radio: Vec<Track> = fresh.into_iter().filter(|t| once(t)).collect();
    if share == 0 {
        return radio;
    }
    let artists: HashSet<String> = radio.iter().flat_map(|t| t.artists.iter().map(|a| loose(&a.name))).collect();
    let mine: Vec<Track> = familiar.into_iter().filter(|t| once(t)).collect();
    let (near, far): (Vec<Track>, Vec<Track>) = mine.into_iter().partition(|t| t.artists.iter().any(|a| artists.contains(&loose(&a.name))));
    let own: Vec<Track> = near.into_iter().chain(far).collect();
    let total = radio.len().max(MIN_SONGS);
    let own_count = own.len().min((total * share + 50) / 100);
    let fresh_count = radio.len().min((total * (100 - share) + 50) / 100);
    let size = own_count + fresh_count;
    let (mut own_songs, mut radio_songs) = (own.into_iter(), radio.into_iter());
    let (mut placed_own, mut placed_fresh) = (0, 0);
    let mut result = Vec::with_capacity(size);
    while placed_own < own_count || placed_fresh < fresh_count {
        let step = placed_own + placed_fresh + 1;
        let own_due = placed_own < own_count && (placed_fresh >= fresh_count || step * own_count / size > placed_own);
        if own_due {
            result.extend(own_songs.next());
            placed_own += 1;
        } else {
            result.extend(radio_songs.next());
            placed_fresh += 1;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Artist, ProviderType};

    fn song(id: &str, artist: &str) -> Track {
        Track {
            provider: ProviderType::YoutubeMusic,
            id: id.into(),
            title: id.into(),
            artists: vec![Artist { id: artist.into(), name: artist.into(), provider: ProviderType::YoutubeMusic }],
            album: None,
            duration_ms: None,
            artwork_url: None,
            source_url: String::new(),
        }
    }

    // The same cases as Base's RadioMixTest, so the mixes agree.
    #[test]
    fn mixes_as_base_does() {
        let fresh: Vec<Track> = (1..=30).map(|i| song(&format!("n{i}"), &format!("Stranger {i}"))).chain([song("n0", "Saltmarsh")]).collect();
        let own = vec![song("o1", "Nobody"), song("o2", "Saltmarsh"), song("o3", "Nobody"), song("n1", "Stranger 1")];
        let none = HashSet::new();
        assert_eq!(mix(fresh.clone(), own.clone(), 0, &none), fresh);
        let mixed = mix(fresh.clone(), own.clone(), 10, &none);
        let ids: Vec<&str> = mixed.iter().filter(|t| t.id.starts_with('o')).map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["o2", "o1", "o3"]);
        assert_eq!(mixed.len(), 31);
        assert!(mixed.iter().position(|t| t.id.starts_with('o')).unwrap() > 3);
        let out: HashSet<String> = [own[0].queue_key()].into();
        let all_mine: Vec<String> = mix(fresh, own, 100, &out).into_iter().map(|t| t.id).collect();
        assert_eq!(all_mine, ["o2", "o3"]);
    }
}
