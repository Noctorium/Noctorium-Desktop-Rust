//! Lyrics you can sing: how much of the line being sung has been sung, so its words fill with the accent as they
//! come. Base's `lyrics/Karaoke.kt` in Rust; counts are in characters, not bytes.

use crate::lyrics::LyricLine;
use regex::Regex;
use std::sync::OnceLock;

/// Each word of [text] as a range of characters.
fn words(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, c) in text.chars().chain([' ']).enumerate() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(at),
            (true, Some(from)) => {
                out.push((from, at));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// How many of [line]'s characters are sung at [position], the next line starting at [next_start].
pub fn sung(line: &LyricLine, next_start: Option<i64>, position: i64) -> usize {
    let Some(start) = line.start_ms else { return 0 };
    let words = words(&line.text);
    if position < start || words.is_empty() {
        return 0;
    }
    let next = next_start.unwrap_or(i64::MAX);
    let timed = (line.words.len() == words.len()).then_some(&line.words);
    let (last_from, last_to) = words[words.len() - 1];
    // A long pause before the next line is not sung slowly: a line takes at most a fair singing time.
    let end = match timed {
        Some(t) => next.min(t[t.len() - 1] + 800.max((last_to - last_from) as i64 * 180)),
        None => next.min(start + 1500.max(line.text.chars().count() as i64 * 180)),
    };
    let starts = timed.cloned().unwrap_or_else(|| spread(&words, start, end));
    let at = starts.iter().rposition(|&s| s <= position).unwrap_or(0);
    let word_end = starts.get(at + 1).copied().unwrap_or(end.max(starts[at] + 1));
    let (from, to) = words[at];
    if position >= word_end {
        return to;
    }
    let part = (position - starts[at]) as f64 / (word_end - starts[at]) as f64;
    from + (((to - from) as f64 * part) as usize).min(to - from)
}

fn spread(words: &[(usize, usize)], start: i64, end: i64) -> Vec<i64> {
    let weights: Vec<usize> = words.iter().map(|(from, to)| to - from + 1).collect();
    let total: usize = weights.iter().sum();
    let mut before = 0;
    weights
        .iter()
        .map(|w| {
            let s = start + ((end - start) as f64 * (before as f64 / total as f64)) as i64;
            before += w;
            s
        })
        .collect()
}

/// When each word of [text] starts, from the `<mm:ss.xx>` stamps of an enhanced LRC [line] without its line
/// stamps; empty when it has none, or a word comes before the first.
pub fn word_starts(line: &str, text: &str) -> Vec<i64> {
    static STAMP: OnceLock<Regex> = OnceLock::new();
    let stamp = STAMP.get_or_init(|| Regex::new(r"<(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?>").unwrap());
    let mut letters = String::new();
    let mut times: Vec<Option<i64>> = Vec::new();
    let mut now = None;
    let mut at = 0;
    let mut any = false;
    for found in stamp.captures_iter(line).map(Some).chain([None]) {
        let end = found.as_ref().map_or(line.len(), |f| f.get(0).unwrap().start());
        for c in line[at..end].chars() {
            letters.push(c);
            times.push(now);
        }
        if let Some(f) = found {
            any = true;
            let fraction = f.get(3).map_or("", |m| m.as_str());
            let millis: i64 = match fraction.len() {
                0 => 0,
                1 => fraction.parse::<i64>().unwrap_or(0) * 100,
                2 => fraction.parse::<i64>().unwrap_or(0) * 10,
                _ => fraction[..3].parse().unwrap_or(0),
            };
            now = Some((f[1].parse::<i64>().unwrap_or(0) * 60 + f[2].parse::<i64>().unwrap_or(0)) * 1000 + millis);
            at = f.get(0).unwrap().end();
        }
    }
    let Some(lead) = any.then(|| letters.find(text)).flatten() else { return Vec::new() };
    let lead = letters[..lead].chars().count();
    words(text).iter().map(|(from, _)| times[lead + from]).collect::<Option<Vec<i64>>>().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::from_lrc;

    // The same cases as Base's KaraokeTest, so the words fill alike.
    #[test]
    fn spreads_the_line_over_its_words() {
        let line = LyricLine { text: "ab cd".into(), start_ms: Some(1000), words: Vec::new() };
        assert_eq!(sung(&line, Some(3000), 500), 0);
        assert_eq!(sung(&line, Some(3000), 1400), 1);
        assert_eq!(sung(&line, Some(3000), 1760), 3);
        assert_eq!(sung(&line, Some(3000), 2600), 5);
    }

    #[test]
    fn takes_word_times_from_enhanced_lrc() {
        let (lines, synced) = from_lrc(Some("[00:10.00]<00:10.00>Hello <00:11.00>bright <00:13.50>world\n[00:15.00]Next"), None);
        assert!(synced);
        assert_eq!(lines[0].text, "Hello bright world");
        assert_eq!(lines[0].words, [10000, 11000, 13500]);
        assert!(lines[1].words.is_empty());
        let at = |ms| sung(&lines[0], Some(15000), ms);
        assert_eq!([at(10500), at(11000), at(13499), at(13950), at(14400)], [2, 6, 11, 15, 18]);
    }
}
