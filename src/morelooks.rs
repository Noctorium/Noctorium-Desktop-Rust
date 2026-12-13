//! What came with 0.50, as Noctorium-Base's `VolumeLook`, `OwnThemes` and `WholeLook` put it: the volume's look, day and
//! night themes, the listener's own themes and their codes, whole looks and their files, the buttons and the lyrics.

use crate::looks::{choice, contrast_ratio, parse_hex, to_hex, Choice, CustomTheme, FontChoice, Looks, PlayerButton};
use crate::store::Settings;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

choice!(
    /// What the volume is drawn as.
    VolumeShape {
        #[default]
        Card => ("Card", "A slider lying across a small card, as it has always been."),
        Vertical => ("Vertical", "A tall slider, up for louder."),
        Dial => ("Dial", "A round dial, turned like a stereo's."),
        Steps => ("Steps", "Ten bars rising from quiet to loud."),
        Pill => ("Pill", "One thick pill that fills as it gets louder."),
        Number => ("Big number", "The percentage, large, between a minus and a plus."),
    }
);

choice!(
    /// What the volume is drawn in, whatever the rest of Noctorium is in.
    VolumeStyle {
        #[default]
        Theme => ("Follow the theme", "In the theme's own colours."),
        Glass => ("Liquid glass", "Clear glass with a bright rim and the page showing through it."),
        Neon => ("Neon", "A lit tube on black, glowing in the accent."),
        Retro => ("Retro", "Bevelled grey, like a nineties mixer."),
        Studio => ("Studio", "A mixing desk's fader in brushed metal, with green, amber and red."),
        Paper => ("Paper", "Ink on cream paper."),
        Cover => ("Cover colours", "In the colour of the cover that is playing."),
        Terminal => ("Terminal", "Green letters on black."),
    }
);

choice!(
    /// What it takes to see it. This player has always had its slider beside the speaker.
    VolumeOpens {
        Click => ("On click", "The speaker opens it."),
        Hover => ("On pointing", "It opens while you point at the speaker, and the speaker itself mutes."),
        #[default]
        Inline => ("Always beside the speaker", "No pop-out: a slider in the player, and the speaker mutes."),
    }
);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VolumeLook {
    pub shape: VolumeShape,
    pub style: VolumeStyle,
    pub opens: VolumeOpens,
    pub percentage: bool,
    pub mute: bool,
    pub boost: bool,
    pub speed: bool,
    pub quick_levels: bool,
    pub scroll: bool,
    pub step: u32,
}

impl Default for VolumeLook {
    fn default() -> Self {
        VolumeLook {
            shape: VolumeShape::default(),
            style: VolumeStyle::default(),
            opens: VolumeOpens::default(),
            percentage: true,
            mute: true,
            boost: true,
            speed: false,
            quick_levels: false,
            scroll: true,
            step: 5,
        }
    }
}

impl VolumeLook {
    pub const STEPS: [u32; 4] = [1, 2, 5, 10];
    pub const QUICK_LEVELS: [u32; 4] = [25, 50, 75, 100];

    /// `volume` moved by `notches`, landing on whole steps rather than drifting between them.
    pub fn stepped(&self, volume: f32, notches: i32) -> f32 {
        let by = if Self::STEPS.contains(&self.step) { self.step as i32 } else { 5 };
        let percent = (volume.clamp(0.0, 1.0) * 100.0).round() as i32;
        (percent + notches * by).clamp(0, 100) as f32 / 100.0
    }
}

/// A style's colours: what it lies on, what is written on it, and what is lit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeColours {
    pub face: u32,
    pub edge: u32,
    pub text: u32,
    pub quiet: u32,
    pub lit: u32,
    pub track: u32,
}

impl VolumeStyle {
    pub fn colours(self, theme: crate::theme::Colours, accent: u32, cover: Option<u32>) -> VolumeColours {
        let c = |face, edge, text, quiet, lit, track| VolumeColours { face, edge, text, quiet, lit, track };
        match self {
            VolumeStyle::Theme | VolumeStyle::Glass => c(theme.panel, theme.card, theme.text, theme.subtext, accent, theme.card),
            VolumeStyle::Neon => readable(c(0x050507, accent, 0xF6F4FF, 0xA9A4B8, accent, 0x1C1A24)),
            VolumeStyle::Retro => c(0xC0C0C0, 0x808080, 0x000000, 0x3A3A3A, 0x000080, 0xFFFFFF),
            VolumeStyle::Studio => c(0x2A2D31, 0x4A4F55, 0xF1F3F5, 0xB5BBC2, 0x4ADE80, 0x15171A),
            VolumeStyle::Paper => c(0xF7F3EA, 0xD8CFBC, 0x2B2620, 0x6B6156, 0x8A4B2A, 0xE3DAC7),
            VolumeStyle::Cover => readable(c(theme.panel, theme.card, theme.text, theme.subtext, cover.unwrap_or(accent), theme.card)),
            VolumeStyle::Terminal => c(0x020602, 0x1B5E20, 0xB9F6CA, 0x69C77D, 0x00E676, 0x0B2A12),
        }
    }
}

/// A level that cannot be told from what it lies on is no use: it is moved towards the writing until it can.
fn readable(mut colours: VolumeColours) -> VolumeColours {
    for _ in 0..10 {
        if contrast_ratio(colours.lit, colours.face) >= 3.0 {
            return colours;
        }
        let part = |shift: u32| {
            let (a, b) = (((colours.lit >> shift) & 255) as f32, ((colours.text >> shift) & 255) as f32);
            ((a + (b - a) * 0.15) as u32) << shift
        };
        colours.lit = part(16) | part(8) | part(0);
    }
    colours.lit = colours.text;
    colours
}

/// A Studio fader's colour at `level`, 0 to 1: green, then amber, then red at the top.
pub fn studio_colour(level: f32) -> u32 {
    if level > 0.9 {
        0xFF5252
    } else if level > 0.7 {
        0xFFC53D
    } else {
        0x4ADE80
    }
}

choice!(
    /// What likes a song.
    LikeIcon {
        #[default]
        Heart => ("Heart", ""),
        Star => ("Star", ""),
        Thumb => ("Thumb", ""),
    }
);

choice!(
    /// The shape behind the player's buttons.
    ButtonShape {
        #[default]
        Round => ("Round", "Round buttons, as they have always been."),
        Square => ("Square", "Square buttons with softened corners."),
        Plain => ("Plain", "The icon by itself, with nothing behind it."),
    }
);

choice!(
    LyricsSpacing {
        Tight => ("Tight", ""),
        #[default]
        Default => ("Default", ""),
        Wide => ("Wide", ""),
    }
);

impl LyricsSpacing {
    pub fn scale(self) -> f32 {
        match self {
            LyricsSpacing::Tight => 0.5,
            LyricsSpacing::Default => 1.0,
            LyricsSpacing::Wide => 1.9,
        }
    }
}

choice!(
    /// How the line being sung is told from the rest.
    LyricsHighlight {
        #[default]
        Colour => ("Colour", "The line in bright writing, as it has always been."),
        Pill => ("Pill", "The line on a soft pill of the accent."),
        Larger => ("Larger", "The line a size up from the rest."),
        Words => ("Word by word", "Each word fills with the accent as it is sung, to sing along."),
    }
);

choice!(
    /// Which theme is on: the one chosen, or one for the day and another for the night.
    ThemeMode {
        #[default]
        One => ("One theme", "The theme you chose, day and night."),
        System => ("With the system", "Your day theme while the system is light, and your night theme while it is dark."),
        Clock => ("By the clock", "Your day theme and your night theme, each from the time you say."),
    }
);

/// Two themes and when each is on. Times are minutes after midnight.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DayAndNight {
    pub mode: ThemeMode,
    pub day: String,
    pub night: String,
    pub day_starts: u32,
    pub night_starts: u32,
}

impl Default for DayAndNight {
    fn default() -> Self {
        DayAndNight { mode: ThemeMode::One, day: "NOCTORIUM_DAY".into(), night: "NOCTORIUM_NIGHT".into(), day_starts: 7 * 60, night_starts: 20 * 60 }
    }
}

impl DayAndNight {
    /// Whether it is day now, or None where that cannot be told: one theme, or a system that does not say.
    pub fn day_now(&self, minute: u32, system_dark: Option<bool>) -> Option<bool> {
        match self.mode {
            ThemeMode::One => None,
            ThemeMode::System => system_dark.map(|dark| !dark),
            // Two equal times are a day with no night.
            ThemeMode::Clock if self.day_starts == self.night_starts => Some(true),
            ThemeMode::Clock if self.day_starts < self.night_starts => Some((self.day_starts..self.night_starts).contains(&minute)),
            ThemeMode::Clock => Some(minute >= self.day_starts || minute < self.night_starts),
        }
    }

    /// The theme that is due now, or None to leave the one that is on.
    pub fn due(&self, minute: u32, system_dark: Option<bool>) -> Option<&str> {
        self.day_now(minute, system_dark).map(|day| if day { self.day.as_str() } else { self.night.as_str() })
    }

    /// `theme`, picked by hand, in the place of the one on now.
    pub fn picked(&mut self, theme: &str, minute: u32, system_dark: Option<bool>) {
        match self.day_now(minute, system_dark) {
            Some(true) => self.day = theme.into(),
            Some(false) => self.night = theme.into(),
            None => {}
        }
    }
}

pub fn minute_of_day() -> u32 {
    use chrono::Timelike;
    let now = chrono::Local::now();
    now.hour() * 60 + now.minute()
}

/// One of the listener's own themes, kept under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTheme {
    pub name: String,
    pub colours: CustomTheme,
}

/// A name as it is kept: one line, no control characters, not too long, and never empty.
pub fn clean_name(name: &str) -> String {
    let one_line: String = name.chars().filter(|c| !c.is_control()).collect();
    let words = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    // Counted as Kotlin counts, in UTF-16, and never half a character.
    let mut length = 0;
    let short: String = words
        .chars()
        .take_while(|c| {
            length += c.len_utf16();
            length <= 24
        })
        .collect();
    let short = short.trim();
    if short.is_empty() { "My theme".into() } else { short.into() }
}

pub const CODE_PREFIX: &str = "NOCT1-";
const COLOUR_BYTES: usize = 1 + 6 * 3;

fn fletcher(bytes: &[u8]) -> [u8; 2] {
    let (mut a, mut b) = (0u32, 0u32);
    for byte in bytes {
        a = (a + *byte as u32) % 255;
        b = (b + a) % 255;
    }
    [a as u8, b as u8]
}

/// A theme as a short line of text to send to somebody: the same code every Noctorium reads and writes.
pub fn write_theme_code(name: &str, theme: &CustomTheme) -> String {
    let c = theme.colours();
    let mut body = vec![c.light as u8];
    for colour in [c.background, c.panel, c.card, c.text, c.subtext, c.accent] {
        body.extend_from_slice(&colour.to_be_bytes()[1..]);
    }
    body.extend_from_slice(clean_name(name).as_bytes());
    body.extend(fletcher(&body.clone()));
    format!("{CODE_PREFIX}{}", crate::oauth::base64url(&body))
}

/// The theme `text` holds, whatever spaces came with it, or None when it is not one.
pub fn read_theme_code(text: &str) -> Option<SavedTheme> {
    let line: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let body = line.strip_prefix(CODE_PREFIX).filter(|_| line.len() <= 200)?;
    let bytes = crate::sharelink::base64url_decode(body)?;
    if bytes.len() < COLOUR_BYTES + 2 {
        return None;
    }
    let (body, sum) = bytes.split_at(bytes.len() - 2);
    if fletcher(body) != sum || body[0] & 0xFE != 0 {
        return None;
    }
    let colour = |i: usize| to_hex(u32::from_be_bytes([0, body[1 + i * 3], body[2 + i * 3], body[3 + i * 3]]));
    // Whether a page is a light one is seen from the page: a code that says otherwise would be drawn wrong.
    let background = colour(0);
    let light = is_light(parse_hex(&background)?);
    Some(SavedTheme {
        name: clean_name(&String::from_utf8_lossy(&body[COLOUR_BYTES..])),
        colours: CustomTheme { background, panel: colour(1), card: colour(2), text: colour(3), subtext: colour(4), accent: colour(5), light },
    })
}

pub fn is_light(background: u32) -> bool {
    contrast_ratio(0x000000, background) > contrast_ratio(0xFFFFFF, background)
}

/// What is hard to read in these colours, said plainly; empty when nothing is.
pub fn hard_to_read(c: &crate::theme::Colours) -> Vec<String> {
    let mut out: Vec<String> = [("page", c.background), ("panels", c.panel), ("cards", c.card)]
        .iter()
        .filter(|(_, on)| contrast_ratio(c.text, *on) < 4.5)
        .map(|(place, _)| format!("The writing is hard to read on the {place}."))
        .collect();
    if contrast_ratio(c.subtext, c.background) < 3.0 {
        out.push("The quieter writing is hard to read on the page.".into());
    }
    if contrast_ratio(c.accent, c.background) < 2.0 {
        out.push("The accent can hardly be told from the page.".into());
    }
    out
}

/// Keeps `one` in place of any of its name, the oldest let go past `most`.
pub fn keep<T>(list: &mut Vec<T>, one: T, most: usize, name: impl Fn(&T) -> String) {
    let wanted = name(&one).to_lowercase();
    list.retain(|x| name(x).to_lowercase() != wanted);
    list.push(one);
    if list.len() > most {
        list.drain(..list.len() - most);
    }
}

/// `group` of a bar's buttons in the listener's `order`; those the order says nothing of stay after the ones it does.
pub fn in_order(group: &[PlayerButton], order: &[PlayerButton]) -> Vec<PlayerButton> {
    let mut out = group.to_vec();
    out.sort_by_key(|b| order.iter().position(|o| o == b).unwrap_or(order.len() + group.iter().position(|g| g == b).unwrap_or(0)));
    out
}

// --- Whole looks: kept as Kotlin's `WholeLook` is written, so a file goes from one to the other, and each part read by
// itself, so one that is not known here is left as it is.

/// The looks that come with Noctorium.
pub const BUILT_IN: &str = r#"[
{"name":"Minimal","theme":"NOCTORIUM_NIGHT","accent":"THEME","surface":"SOLID","font":"DEFAULT","corners":"SOFT","seekBar":"MINIMAL","playerBar":"SLIM","volume":{"shape":"PILL","percentage":false},"lyrics":{},"visualiser":"OFF","icons":"LINE","likeIcon":"HEART","buttons":"PLAIN","home":"COMPACT","cover":"ROUNDED","backdrop":"PLAIN"},
{"name":"Retro","theme":"WINDOWS_98_NOCTORIUM","accent":"THEME","surface":"SOLID","font":"DEFAULT","corners":"SHARP","seekBar":"CLASSIC","playerBar":"TASKBAR","volume":{"shape":"VERTICAL","style":"RETRO"},"lyrics":{},"visualiser":"BARS","icons":"SHARP","likeIcon":"STAR","buttons":"SQUARE","home":"CLASSIC","cover":"SQUARE","backdrop":"PLAIN"},
{"name":"Studio","theme":"SMOKE","accent":"MINT","surface":"SOLID","font":"MONO","corners":"SHARP","seekBar":"RULER","playerBar":"DISPLAY","volume":{"shape":"VERTICAL","style":"STUDIO"},"lyrics":{},"visualiser":"LEVEL_METER","icons":"OUTLINED","likeIcon":"STAR","buttons":"SQUARE","home":"COMPACT","cover":"SQUARE","backdrop":"PLAIN"},
{"name":"Neon","theme":"SYNTHWAVE","accent":"THEME","surface":"SOLID","font":"DEFAULT","corners":"ROUND","seekBar":"NEON","playerBar":"FLOATING","volume":{"shape":"DIAL","style":"NEON"},"lyrics":{"glow":true},"visualiser":"MIRROR","icons":"OUTLINED","likeIcon":"HEART","buttons":"ROUND","home":"CLASSIC","cover":"ROUNDED","backdrop":"WASH"},
{"name":"Cosy","theme":"NOCTORIUM_PAPER","accent":"THEME","surface":"SOLID","font":"SERIF","corners":"ROUND","seekBar":"THICK","playerBar":"CENTERED","volume":{"shape":"PILL","style":"PAPER"},"lyrics":{"spacing":"WIDE"},"visualiser":"WAVE","icons":"ROUNDED","likeIcon":"HEART","buttons":"ROUND","home":"TILES","cover":"ROUNDED","backdrop":"PLAIN"},
{"name":"Cinema","theme":"AFTERGLOW","accent":"ARTWORK","surface":"GLASS","font":"DEFAULT","corners":"ROUND","seekBar":"GRADIENT","playerBar":"ISLAND","volume":{"shape":"VERTICAL","style":"GLASS"},"lyrics":{"size":"LARGE","highlight":"LARGER"},"visualiser":"RING","icons":"ROUNDED","likeIcon":"HEART","buttons":"PLAIN","home":"TILES","cover":"ROUNDED","backdrop":"COVER"}
]"#;

pub fn built_in() -> Vec<Value> {
    serde_json::from_str(BUILT_IN).unwrap_or_default()
}

pub fn look_name(look: &Value) -> String {
    clean_name(look["name"].as_str().unwrap_or(""))
}

/// The look's theme's colours, to show it by.
pub fn look_colours(look: &Value) -> Option<crate::theme::Colours> {
    match look["theme"].as_str() {
        Some(crate::theme::CUSTOM) => custom_theme(&look["customTheme"]).map(|t| t.colours()),
        Some(key) => crate::theme::PRESETS.iter().find(|p| p.key == key).map(|p| p.colours),
        None => None,
    }
}

/// Everything about how Noctorium is drawn now, as one look called `name`.
pub fn as_look(s: &Settings, name: &str) -> Value {
    let l = &s.looks;
    let colour = |hex: &str| 0xFF00_0000u32 + parse_hex(hex).unwrap_or(0);
    let t = &l.custom_theme;
    let mut look = json!({
        "name": clean_name(name),
        "accent": l.accent, "surface": l.surface, "font": l.font, "corners": l.corners, "seekBar": l.progress, "playerBar": l.player_bar,
        "volume": l.volume,
        "lyrics": {
            "size": l.lyrics_size, "alignment": l.lyrics_alignment, "dimOtherLines": l.dim_lyrics, "font": l.lyrics_font,
            "spacing": l.lyrics_spacing, "glow": l.lyrics_glow, "highlight": l.lyrics_highlight,
        },
        "visualiser": if s.visualiser { json!(l.visualiser) } else { json!("OFF") },
        "icons": l.icons, "likeIcon": l.like_icon, "buttons": l.button_shape, "home": l.home_layout, "cover": l.cover, "backdrop": l.backdrop,
        "animations": l.animations,
        "customBar": l.custom_player_bar, "customNowPlaying": l.custom_now_playing,
    });
    if !crate::theme::hidden(&s.theme) {
        look["theme"] = json!(s.theme);
    }
    if s.theme == crate::theme::CUSTOM {
        // Noctorium keeps a colour as a number, with the solid alpha in front.
        look["customTheme"] = json!({
            "background": colour(&t.background), "panel": colour(&t.panel), "card": colour(&t.card), "text": colour(&t.text),
            "subtext": colour(&t.subtext), "accent": colour(&t.accent), "light": t.light,
        });
    }
    if let Some(rgb) = parse_hex(&l.custom_accent) {
        look["customAccent"] = json!(0xFF00_0000u32 + rgb);
    }
    look
}

fn custom_theme(value: &Value) -> Option<CustomTheme> {
    let colour = |name: &str| value.get(name)?.as_u64().map(|n| to_hex(n as u32));
    let background = colour("background")?;
    let light = is_light(parse_hex(&background)?);
    Some(CustomTheme { background, panel: colour("panel")?, card: colour("card")?, text: colour("text")?, subtext: colour("subtext")?, accent: colour("accent")?, light })
}

fn take<T: DeserializeOwned>(look: &Value, name: &str, slot: &mut T) {
    if let Some(value) = look.get(name).filter(|v| !v.is_null()) {
        if let Ok(value) = serde_json::from_value(value.clone()) {
            *slot = value;
        }
    }
}

/// Puts `look` on. A part it does not have, or that is not known here, is left as it is.
fn put_on(s: &mut Settings, look: &Value) {
    if let Some(theme) = custom_theme(&look["customTheme"]) {
        s.looks.custom_theme = theme;
        if look["theme"] == crate::theme::CUSTOM {
            s.theme = crate::theme::CUSTOM.into();
        }
    }
    if let Some(key) = look["theme"].as_str() {
        // A secret theme is reached by its code, not by somebody else's file.
        if crate::theme::PRESETS.iter().any(|p| p.key == key) && !crate::theme::hidden(key) {
            s.theme = key.into();
        }
    }
    if let Some(n) = look["customAccent"].as_u64() {
        s.looks.custom_accent = to_hex(n as u32);
    }
    match look["visualiser"].as_str() {
        Some("OFF") => s.visualiser = false,
        Some(_) => s.visualiser = true,
        None => {}
    }
    let l = &mut s.looks;
    take(look, "accent", &mut l.accent);
    take(look, "surface", &mut l.surface);
    take(look, "font", &mut l.font);
    take(look, "corners", &mut l.corners);
    take(look, "seekBar", &mut l.progress);
    take(look, "playerBar", &mut l.player_bar);
    take(look, "visualiser", &mut l.visualiser);
    take(look, "icons", &mut l.icons);
    take(look, "likeIcon", &mut l.like_icon);
    take(look, "buttons", &mut l.button_shape);
    take(look, "home", &mut l.home_layout);
    take(look, "cover", &mut l.cover);
    take(look, "backdrop", &mut l.backdrop);
    take(look, "animations", &mut l.animations);
    take(look, "customBar", &mut l.custom_player_bar);
    l.custom_player_bar = l.custom_player_bar.clone().normalised();
    take(look, "customNowPlaying", &mut l.custom_now_playing);
    l.custom_now_playing = l.custom_now_playing.clone().normalised();
    if let Some(volume) = look.get("volume").filter(|v| v.is_object()) {
        let mut wanted = VolumeLook { opens: l.volume.opens, ..VolumeLook::default() };
        take(volume, "shape", &mut wanted.shape);
        take(volume, "style", &mut wanted.style);
        take(volume, "opens", &mut wanted.opens);
        take(volume, "percentage", &mut wanted.percentage);
        take(volume, "mute", &mut wanted.mute);
        take(volume, "boost", &mut wanted.boost);
        take(volume, "speed", &mut wanted.speed);
        take(volume, "quickLevels", &mut wanted.quick_levels);
        take(volume, "scroll", &mut wanted.scroll);
        take(volume, "step", &mut wanted.step);
        l.volume = wanted;
    }
    if let Some(lyrics) = look.get("lyrics").filter(|v| v.is_object()) {
        let plain = Looks::default();
        l.lyrics_size = plain.lyrics_size;
        l.lyrics_alignment = plain.lyrics_alignment;
        l.dim_lyrics = plain.dim_lyrics;
        l.lyrics_font = None;
        l.lyrics_spacing = plain.lyrics_spacing;
        l.lyrics_glow = plain.lyrics_glow;
        l.lyrics_highlight = plain.lyrics_highlight;
        take(lyrics, "size", &mut l.lyrics_size);
        take(lyrics, "alignment", &mut l.lyrics_alignment);
        take(lyrics, "dimOtherLines", &mut l.dim_lyrics);
        let mut font = FontChoice::Default;
        take(lyrics, "font", &mut font);
        l.lyrics_font = lyrics.get("font").filter(|v| !v.is_null()).map(|_| font);
        take(lyrics, "spacing", &mut l.lyrics_spacing);
        take(lyrics, "glow", &mut l.lyrics_glow);
        take(lyrics, "highlight", &mut l.lyrics_highlight);
    }
}

/// Puts `look` on, with how everything was kept for Undo, and one theme from then on.
pub fn wear(s: &mut Settings, look: &Value) {
    let mut before = as_look(s, "Before");
    before["mode"] = json!(s.looks.day_and_night.mode);
    put_on(s, look);
    s.looks.look_before = Some(before);
    s.looks.day_and_night.mode = ThemeMode::One;
}

/// Everything as it was before the last look was put on.
pub fn undo(s: &mut Settings) {
    if let Some(before) = s.looks.look_before.take() {
        put_on(s, &before);
        take(&before, "mode", &mut s.looks.day_and_night.mode);
    }
}

pub fn write_look(look: &Value) -> String {
    serde_json::to_string_pretty(&json!({ "noctoriumLook": 1, "look": look })).unwrap_or_default()
}

/// The look a file's `text` holds, or None when it is not one.
pub fn read_look(text: &str) -> Option<Value> {
    if text.len() > 64 * 1024 {
        return None;
    }
    let file: Value = serde_json::from_str(text).ok()?;
    if file["noctoriumLook"] != 1 {
        return None;
    }
    let mut look = file.get("look")?.clone();
    let name = look.get("name")?.as_str()?.to_string();
    look["name"] = json!(clean_name(&name));
    Some(look)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mine() -> CustomTheme {
        CustomTheme {
            background: "#101010".into(),
            panel: "#181818".into(),
            card: "#202020".into(),
            text: "#EEEEEE".into(),
            subtext: "#AAAAAA".into(),
            accent: "#00FF88".into(),
            light: false,
        }
    }

    #[test]
    fn a_theme_code_is_every_noctoriums() {
        let code = "NOCT1-ABAQEBgYGCAgIO7u7qqqqgD_iE1pbmW4pg";
        assert_eq!(write_theme_code("Mine", &mine()), code);
        assert_eq!(read_theme_code(&format!(" {}\n{}", &code[..12], &code[12..])), Some(SavedTheme { name: "Mine".into(), colours: mine() }));
        for broken in ["", "NOCT1-", &code[..code.len() - 1], &code.replace('A', "B"), &code[6..], &format!("NOCT1-{}", "A".repeat(400)), "NOCT1-%%%%"] {
            assert_eq!(read_theme_code(broken), None, "{broken}");
        }
        assert_eq!(clean_name("  a\u{7}\n b  "), "a b");
        assert_eq!(clean_name("\n"), "My theme");
        assert!(hard_to_read(&mine().colours()).is_empty());
    }

    #[test]
    fn the_volume_steps_whole_and_every_level_shows() {
        let look = VolumeLook::default();
        assert_eq!(look.stepped(0.72, 1), 0.77);
        assert_eq!(look.stepped(0.98, 1), 1.0);
        assert_eq!(VolumeLook { step: 37, ..look }.stepped(0.5, -1), 0.45);
        for style in VolumeStyle::ALL.iter().filter(|s| !matches!(s, VolumeStyle::Theme | VolumeStyle::Glass)) {
            for preset in crate::theme::PRESETS {
                let c = style.colours(preset.colours, preset.colours.accent, Some(0x101010));
                assert!(contrast_ratio(c.lit, c.face) >= 3.0, "{style:?} in {}", preset.key);
            }
        }
    }

    #[test]
    fn themes_turn_with_the_clock_and_the_system() {
        let mut clock = DayAndNight { mode: ThemeMode::Clock, ..Default::default() };
        assert_eq!([clock.due(419, None), clock.due(420, None), clock.due(1200, None)], [Some("NOCTORIUM_NIGHT"), Some("NOCTORIUM_DAY"), Some("NOCTORIUM_NIGHT")]);
        clock.picked("NORD", 600, None);
        assert_eq!(clock.day, "NORD");
        let system = DayAndNight { mode: ThemeMode::System, ..Default::default() };
        assert_eq!([system.due(0, None), system.due(0, Some(true))], [None, Some("NOCTORIUM_NIGHT")]);
        assert_eq!(DayAndNight::default().due(600, Some(true)), None);
    }

    #[test]
    fn a_whole_look_goes_on_and_comes_off() {
        let mut s = Settings { theme: "NORD".into(), ..Settings::default() };
        s.looks.progress = crate::looks::ProgressBarStyle::Beads;
        let before = s.clone();
        for look in built_in() {
            wear(&mut s, &look);
        }
        // Every name in the built-in looks is one this player knows.
        assert_eq!(s.theme, "AFTERGLOW");
        assert_eq!(s.looks.volume.style, VolumeStyle::Glass);
        assert_eq!(s.looks.volume.opens, VolumeOpens::Inline, "a look that does not say leaves it");
        assert_eq!(s.looks.lyrics_highlight, LyricsHighlight::Larger);
        for look in built_in() {
            let mut worn = before.clone();
            wear(&mut worn, &look);
            let back = as_look(&worn, &look_name(&look));
            for (name, value) in look.as_object().unwrap() {
                if !value.is_object() {
                    assert_eq!(&back[name], value, "{name} of {}", look_name(&look));
                }
            }
            undo(&mut worn);
            assert_eq!(as_look(&worn, "x"), as_look(&before, "x"));
            assert!(worn.looks.look_before.is_none());
        }
    }

    #[test]
    fn a_look_file_is_read_and_anything_else_is_not() {
        let mut s = Settings { theme: crate::theme::CUSTOM.into(), ..Settings::default() };
        s.looks.custom_theme = mine();
        let text = write_look(&as_look(&s, " Mine "));
        let look = read_look(&text).unwrap();
        assert_eq!(look_name(&look), "Mine");
        assert_eq!(look["customTheme"]["background"], 0xFF101010u32);
        let mut other = Settings::default();
        wear(&mut other, &look);
        assert_eq!((other.theme.as_str(), &other.looks.custom_theme), (crate::theme::CUSTOM, &mine()));
        for broken in ["", "{}", "[]", "null", r#"{"noctoriumLook":2,"look":{"name":"x"}}"#, r#"{"noctoriumLook":1,"look":7}"#] {
            assert!(read_look(broken).is_none(), "{broken}");
        }
        let odd = read_look(r#"{"noctoriumLook":1,"look":{"name":"x","theme":"SHADOW","seekBar":"NOPE","volume":{"shape":9,"style":"NEON"}}}"#).unwrap();
        wear(&mut other, &odd);
        assert_eq!(other.theme, crate::theme::CUSTOM);
        assert_eq!((other.looks.volume.shape, other.looks.volume.style), (VolumeShape::Card, VolumeStyle::Neon));
    }

    #[test]
    fn buttons_go_in_the_order_asked_for() {
        use PlayerButton::*;
        assert_eq!(in_order(&[Queue, Lyrics, Speed], &[]), [Queue, Lyrics, Speed]);
        assert_eq!(in_order(&[Queue, Lyrics, Speed], &[Speed, Like]), [Speed, Queue, Lyrics]);
    }
}
