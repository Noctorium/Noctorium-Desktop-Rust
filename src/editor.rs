//! The player bar and Now playing as the listener builds them in the editor, as Noctorium-Base's `PlayerEditor` and
//! `PlayerEditorOptions` have them: what each holds, in which order, at which size and in which colour, and how the
//! whole of it looks. Saved under the Kotlin names, so a look carrying them goes from one player to the other. Off
//! until turned on, so every bar and layout there was stays as it was.
//!
//! Parts are edited by their place in the list rather than by what they are, since a space or a divider can be there
//! more than once.

use crate::looks::{choice, Choice};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

choice!(
    /// What a player bar of one's own can hold.
    BarElement {
        #[default]
        Cover => ("Cover", ""),
        Title => ("Title and artist", ""),
        Like => ("Like", ""),
        Shuffle => ("Shuffle", ""),
        Previous => ("Previous", ""),
        Play => ("Play and pause", ""),
        Next => ("Next", ""),
        Repeat => ("Repeat", ""),
        Time => ("Time", ""),
        Volume => ("Volume", ""),
        Lyrics => ("Lyrics", ""),
        Queue => ("Queue", ""),
        Devices => ("Devices", ""),
        Visualiser => ("Visualiser", ""),
        Speed => ("Speed", ""),
        Sleep => ("Sleep timer", ""),
        /// A slider to seek with among the buttons, as the Toolbar bar has it.
        Seek => ("Seek bar", ""),
        Stop => ("Stop", ""),
        Add => ("Add to a playlist", ""),
        Menu => ("Song menu", ""),
        Clock => ("Clock", ""),
        #[serde(rename = "BACK_10")]
        Back10 => ("Back 10 s", ""),
        #[serde(rename = "FORWARD_10")]
        Forward10 => ("Forward 10 s", ""),
        Spacer => ("Space", ""),
        Divider => ("Divider", ""),
    }
);

/// The seconds the Back and Forward parts jump by, in milliseconds.
pub const JUMP_MS: u64 = 10_000;

impl BarElement {
    /// A space or a divider: there as many times as it was put there.
    pub fn repeatable(self) -> bool {
        matches!(self, BarElement::Spacer | BarElement::Divider)
    }
}

choice!(
    /// The bar's three places: from its left edge, its middle, and from its right edge.
    BarZone {
        #[default]
        Start => ("Left", ""),
        Centre => ("Middle", ""),
        End => ("Right", ""),
    }
);

choice!(
    PartSize {
        Small => ("Small", ""),
        #[default]
        Medium => ("Medium", ""),
        Large => ("Large", ""),
        Huge => ("Huge", ""),
    }
);

impl PartSize {
    pub fn scale(self) -> f32 {
        match self {
            PartSize::Small => 0.8,
            PartSize::Medium => 1.0,
            PartSize::Large => 1.25,
            PartSize::Huge => 1.5,
        }
    }
}

choice!(
    /// Where the bar shows how far into the song it is. Fill fills the bar's own background as the song plays.
    BarProgress {
        #[default]
        Top => ("Along the top", ""),
        Bottom => ("Along the bottom", ""),
        Fill => ("Fills the bar", ""),
        None => ("Nowhere", ""),
    }
);

choice!(
    /// A part's colour. Theme is the colours it had before there was a choice.
    PartColour {
        #[default]
        Theme => ("Theme", ""),
        Accent => ("Accent", ""),
        Muted => ("Quiet", ""),
        Cover => ("From the cover", ""),
        Custom => ("My colour", ""),
    }
);

choice!(
    /// The cover's corners. Rounded is how each app drew it before there was a choice.
    CoverShape {
        #[default]
        Rounded => ("Rounded", ""),
        Square => ("Square", ""),
        Circle => ("Circle", ""),
    }
);

choice!(
    TitleLines {
        #[default]
        Both => ("Title and artist", ""),
        Title => ("Title only", ""),
        Scrolling => ("Scrolling", ""),
    }
);

choice!(
    TimeShown {
        #[default]
        Both => ("Played / length", ""),
        Elapsed => ("Played", ""),
        Remaining => ("Left", ""),
    }
);

choice!(
    /// The play button. Standard is the app's own button.
    PlayStyle {
        #[default]
        Standard => ("The app's own", ""),
        Icon => ("Just the icon", ""),
        Filled => ("Filled circle", ""),
    }
);

choice!(
    /// Behind the bar. Theme is the bar as it was.
    BarBackground {
        #[default]
        Theme => ("Theme", ""),
        CoverColour => ("Cover colour", ""),
        BlurredCover => ("Blurred cover", ""),
        Clear => ("See-through", ""),
        Custom => ("My colour", ""),
    }
);

/// A colour of one's own's default: Noctorium's blue, as 0xAARRGGBB.
pub const EDITOR_BLUE: u32 = 0xFF8A_B4F8;

/// The colours the inspector offers as swatches.
pub const SWATCHES: [u32; 12] = [
    0xFF8AB4F8, 0xFF81C995, 0xFFFDD663, 0xFFF28B82, 0xFFFF8BCB, 0xFFC58AF9, 0xFF78D9EC, 0xFFFCAD70,
    0xFFFFFFFF, 0xFF9AA0A6, 0xFF202124, 0xFF000000,
];

fn blue() -> u32 {
    EDITOR_BLUE
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BarItem {
    pub element: BarElement,
    pub zone: BarZone,
    #[serde(default)]
    pub size: PartSize,
    #[serde(default = "yes")]
    pub shown: bool,
    #[serde(default)]
    pub colour: PartColour,
    #[serde(default = "blue")]
    pub argb: u32,
    /// For the cover.
    #[serde(default)]
    pub cover: CoverShape,
    /// For the cover: turns slowly while the song plays, like a record.
    #[serde(default)]
    pub spin: bool,
    /// For the title.
    #[serde(default)]
    pub title: TitleLines,
    /// For the time.
    #[serde(default)]
    pub time: TimeShown,
    /// For the play button.
    #[serde(default)]
    pub play: PlayStyle,
    /// For the seek bar: both times together after it, rather than one at each end.
    #[serde(default = "yes")]
    pub times_after: bool,
}

impl BarItem {
    pub fn new(element: BarElement, zone: BarZone) -> BarItem {
        BarItem {
            element,
            zone,
            size: PartSize::Medium,
            shown: true,
            colour: PartColour::Theme,
            argb: EDITOR_BLUE,
            cover: CoverShape::Rounded,
            spin: false,
            title: TitleLines::Both,
            time: TimeShown::Both,
            play: PlayStyle::Standard,
            times_after: true,
        }
    }
    fn hidden(element: BarElement, zone: BarZone) -> BarItem {
        BarItem {
            shown: false,
            ..BarItem::new(element, zone)
        }
    }
}

/// One of the editor's starting points.
pub struct Preset<T> {
    pub name: &'static str,
    pub about: &'static str,
    pub value: T,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomPlayerBar {
    /// Drawn in place of the bar chosen under Player bar.
    pub on: bool,
    /// In order; each shown part is drawn in its zone, in this order there.
    pub items: Vec<BarItem>,
    /// How tall, in points: LOWEST to HIGHEST.
    pub height: i32,
    pub progress: BarProgress,
    /// How thick the progress line is; None for the seek bar style's own.
    pub thickness: Option<i32>,
    pub background: BarBackground,
    pub background_argb: u32,
    /// Rounded corners, 0 to 32.
    pub corner: i32,
    /// Off the window's edges, as a card, `margin` from them.
    pub floating: bool,
    pub margin: i32,
    /// Room between parts.
    pub spacing: i32,
    /// Room at the bar's ends; None for the app's own.
    pub padding: Option<i32>,
}

impl Default for CustomPlayerBar {
    fn default() -> Self {
        CustomPlayerBar {
            on: false,
            items: default_items(),
            height: 64,
            progress: BarProgress::Top,
            thickness: None,
            background: BarBackground::Theme,
            background_argb: 0xFF1E_1F24,
            corner: 0,
            floating: false,
            margin: 10,
            spacing: 0,
            padding: None,
        }
    }
}

fn default_items() -> Vec<BarItem> {
    use BarElement::*;
    use BarZone::*;
    let mut today = vec![
        BarItem::new(Cover, Start),
        BarItem::new(Title, Start),
        BarItem::hidden(Shuffle, Centre),
        BarItem::hidden(Previous, Centre),
        BarItem::new(Play, Centre),
        BarItem::new(Next, Centre),
        BarItem::hidden(Repeat, Centre),
        BarItem::new(Like, End),
        BarItem::hidden(Time, End),
    ];
    for &e in BarElement::ALL {
        if !e.repeatable() && !today.iter().any(|i| i.element == e) {
            today.push(BarItem::hidden(e, End));
        }
    }
    today
}

/// Whether `x` is seen for the first time, noting it.
fn first<T: PartialEq>(seen: &mut Vec<T>, x: T) -> bool {
    if seen.contains(&x) {
        return false;
    }
    seen.push(x);
    true
}

/// The place `at` among `there` (indices of the list) comes to, with `len` the list's length.
fn insertion(there: &[usize], at: usize, len: usize) -> usize {
    match there.last() {
        None => len,
        Some(&last) if at >= there.len() => last + 1,
        _ => there[at],
    }
}

impl CustomPlayerBar {
    pub const LOWEST: i32 = 40;
    pub const HIGHEST: i32 = 120;

    /// Every part that can be there only once, there exactly once; spaces and dividers as many times as they were
    /// put there, and the hidden ones gone; every number within bounds.
    pub fn normalised(mut self) -> CustomPlayerBar {
        let mut unique = Vec::new();
        self.items.retain(|i| {
            if i.element.repeatable() {
                i.shown
            } else {
                first(&mut unique, i.element)
            }
        });
        for &e in BarElement::ALL {
            if !e.repeatable() && !unique.contains(&e) {
                self.items.push(BarItem::hidden(e, BarZone::End));
            }
        }
        self.height = self.height.clamp(Self::LOWEST, Self::HIGHEST);
        self.thickness = self.thickness.map(|t| t.clamp(1, 10));
        self.corner = self.corner.clamp(0, 32);
        self.margin = self.margin.clamp(0, 32);
        self.spacing = self.spacing.clamp(0, 24);
        self.padding = self.padding.map(|p| p.clamp(0, 40));
        self
    }

    /// Whether `zone` holds a part that takes what room is left: a space or a seek bar set to fill the gap.
    pub fn fills(&self, zone: BarZone) -> bool {
        self.placed(zone).iter().any(|(_, i)| {
            (i.element == BarElement::Spacer && spacer_width(i.size).is_none())
                || (i.element == BarElement::Seek && seek_width(i.size).is_none())
        })
    }

    /// Whether the title part `item` has room for the title over the artist; a lower bar puts them on one line, so
    /// the artist is not cut in half.
    pub fn two_line_title(&self, item: &BarItem) -> bool {
        self.height as f32 >= 36.0 * item.size.scale() + 8.0
    }

    /// What `zone` draws, each with its place in `items`.
    pub fn placed(&self, zone: BarZone) -> Vec<(usize, &BarItem)> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.zone == zone && i.shown)
            .collect()
    }

    /// The parts put away: in the editor's tray.
    pub fn hidden(&self) -> Vec<(usize, &BarItem)> {
        self.items
            .iter()
            .enumerate()
            .filter(|(_, i)| !i.shown)
            .collect()
    }

    /// The part at `index` changed by `change`.
    pub fn with(mut self, index: usize, change: impl FnOnce(&mut BarItem)) -> CustomPlayerBar {
        if let Some(item) = self.items.get_mut(index) {
            change(item);
        }
        self
    }

    /// The part at `index`, shown, and moved to be the `at`th part drawn in `zone` (past the end: the last).
    pub fn move_to(mut self, index: usize, zone: BarZone, at: usize) -> CustomPlayerBar {
        if index >= self.items.len() {
            return self;
        }
        let mut item = self.items.remove(index);
        let there: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.zone == zone && i.shown)
            .map(|(n, _)| n)
            .collect();
        let to = insertion(&there, at, self.items.len());
        item.zone = zone;
        item.shown = true;
        self.items.insert(to, item);
        self
    }

    /// The part at `index` put away; a space or a divider is taken out instead, since more can be added.
    pub fn hide(mut self, index: usize) -> CustomPlayerBar {
        match self.items.get(index) {
            Some(i) if i.element.repeatable() => {
                self.items.remove(index);
                self
            }
            Some(_) => self.with(index, |i| i.shown = false),
            None => self,
        }
    }

    /// `element` at the end of `zone`: a new one if it can repeat, else the one there is, moved there.
    pub fn add(mut self, element: BarElement, zone: BarZone) -> CustomPlayerBar {
        let at = self.placed(zone).len();
        if element.repeatable() {
            self.items.push(BarItem::new(element, zone));
            let last = self.items.len() - 1;
            return self.move_to(last, zone, at);
        }
        match self.items.iter().position(|i| i.element == element) {
            Some(index) => self.move_to(index, zone, at),
            None => {
                self.items.push(BarItem::new(element, zone));
                self
            }
        }
    }

    fn of(parts: &[(BarElement, BarZone)]) -> CustomPlayerBar {
        CustomPlayerBar {
            on: true,
            items: parts.iter().map(|&(e, z)| BarItem::new(e, z)).collect(),
            ..Default::default()
        }
        .normalised()
    }

    /// Where the editor can start from; the first is the bar it starts as.
    pub fn presets() -> Vec<Preset<CustomPlayerBar>> {
        use BarElement::*;
        use BarZone::{Centre as C, End as E, Start as S};
        let pill = {
            let b = CustomPlayerBar {
                floating: true,
                corner: 32,
                margin: 12,
                progress: BarProgress::Fill,
                ..Self::of(&[(Cover, S), (Title, S), (Play, E), (Next, E)])
            };
            b.with(0, |i| {
                i.cover = CoverShape::Circle;
                i.spin = true;
            })
        };
        let big = {
            let mut b = CustomPlayerBar {
                height: 88,
                ..Self::of(&[(Cover, S), (Title, S), (Previous, E), (Play, E), (Next, E)])
            };
            for i in b.items.iter_mut().filter(|i| i.shown) {
                i.size = PartSize::Large;
            }
            b
        };
        vec![
            Preset {
                name: "Like today",
                about: "Cover, title, play, next and like",
                value: CustomPlayerBar {
                    on: true,
                    ..Default::default()
                }
                .normalised(),
            },
            Preset {
                name: "Minimal",
                about: "Just the song and play",
                value: Self::of(&[(Cover, S), (Title, S), (Play, E)]),
            },
            Preset {
                name: "Full controls",
                about: "Every button in the middle",
                value: Self::of(&[
                    (Cover, S),
                    (Title, S),
                    (Shuffle, C),
                    (Previous, C),
                    (Play, C),
                    (Next, C),
                    (Repeat, C),
                    (Like, E),
                    (Time, E),
                ]),
            },
            Preset {
                name: "Floating pill",
                about: "A rounded card off the edges, round cover",
                value: pill,
            },
            Preset {
                name: "Big",
                about: "Taller, with large buttons",
                value: big,
            },
            Preset {
                name: "Desk",
                about: "Buttons in the middle, tools on the right",
                value: CustomPlayerBar {
                    height: 72,
                    ..Self::of(&[
                        (Cover, S),
                        (Title, S),
                        (Like, S),
                        (Shuffle, C),
                        (Previous, C),
                        (Play, C),
                        (Next, C),
                        (Repeat, C),
                        (Time, E),
                        (Lyrics, E),
                        (Queue, E),
                        (Volume, E),
                    ])
                },
            },
            Preset {
                name: "Toolbar style",
                about: "Buttons, the song, then a seek bar that fills the gap and the volume",
                value: {
                    let b = CustomPlayerBar {
                        progress: BarProgress::None,
                        ..Self::of(&[
                            (Previous, S),
                            (Play, S),
                            (Next, S),
                            (Divider, S),
                            (Cover, S),
                            (Title, S),
                            (Seek, E),
                            (Volume, E),
                        ])
                    };
                    let seek = b.items.iter().position(|i| i.element == Seek).unwrap_or(0);
                    b.with(seek, |i| i.size = PartSize::Huge)
                },
            },
            Preset {
                name: "Colourful",
                about: "The bar in the cover's colour",
                value: CustomPlayerBar {
                    background: BarBackground::CoverColour,
                    corner: 16,
                    floating: true,
                    margin: 8,
                    ..Self::of(&[(Cover, S), (Title, S), (Like, E), (Play, E), (Next, E)])
                },
            },
        ]
    }
}

choice!(
    /// What a Now playing of one's own is built of, top to bottom.
    NowPlayingBlock {
        #[default]
        Cover => ("Cover", ""),
        Title => ("Title and artist", ""),
        Seekbar => ("Seek bar", ""),
        Controls => ("Controls", ""),
        Tools => ("Buttons", ""),
        Lyrics => ("Lyrics", ""),
        UpNext => ("Up next", ""),
        Visualiser => ("Visualiser", ""),
        Artist => ("Follow the artist", ""),
        Info => ("Album", ""),
        Queue => ("Next songs", ""),
        Volume => ("Volume", ""),
        Like => ("Like and the song menu", ""),
        Spacer => ("Space", ""),
    }
);

choice!(
    /// Where the blocks sit up and down when none of them takes the room left.
    VerticalPlace {
        #[default]
        Top => ("Top", ""),
        Middle => ("Middle", ""),
        Bottom => ("Bottom", ""),
    }
);

impl NowPlayingBlock {
    pub fn repeatable(self) -> bool {
        self == NowPlayingBlock::Spacer
    }
}

choice!(
    /// Which way a block lines up.
    BlockAlign {
        Start => ("Left", ""),
        #[default]
        Centre => ("Middle", ""),
        End => ("Right", ""),
    }
);

choice!(
    /// Behind Now playing. AsSet is the backdrop chosen under Now playing.
    NowPlayingBackground {
        #[default]
        AsSet => ("As set in Now playing", ""),
        BlurredCover => ("Blurred cover", ""),
        CoverGradient => ("Cover colour", ""),
        Plain => ("Plain", ""),
        Custom => ("My colour", ""),
    }
);

fn two() -> i32 {
    2
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockItem {
    pub block: NowPlayingBlock,
    #[serde(default = "yes")]
    pub shown: bool,
    #[serde(default)]
    pub size: PartSize,
    /// None is the app's own way.
    #[serde(default)]
    pub align: Option<BlockAlign>,
    /// Room above it.
    #[serde(default)]
    pub gap_above: i32,
    #[serde(default)]
    pub colour: PartColour,
    #[serde(default = "blue")]
    pub argb: u32,
    #[serde(default)]
    pub cover: CoverShape,
    #[serde(default)]
    pub shadow: bool,
    #[serde(default)]
    pub spin: bool,
    /// For the title: how many lines it may take.
    #[serde(default = "two")]
    pub max_lines: i32,
    /// For the controls: shuffle and repeat either side; None for the app's own (the desktop has them not).
    #[serde(default)]
    pub side_buttons: Option<bool>,
    /// How much of the width it takes, in percent; None for the app's own.
    #[serde(default)]
    pub width: Option<i32>,
    /// Drawn in one row with the block above it rather than under it.
    #[serde(default)]
    pub beside: bool,
}

impl BlockItem {
    pub fn new(block: NowPlayingBlock) -> BlockItem {
        BlockItem {
            block,
            shown: true,
            size: PartSize::Medium,
            align: None,
            gap_above: 0,
            colour: PartColour::Theme,
            argb: EDITOR_BLUE,
            cover: CoverShape::Rounded,
            shadow: false,
            spin: false,
            max_lines: 2,
            side_buttons: None,
            width: None,
            beside: false,
        }
    }
    fn hidden(block: NowPlayingBlock) -> BlockItem {
        BlockItem {
            shown: false,
            ..BlockItem::new(block)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CustomNowPlaying {
    pub on: bool,
    /// Top to bottom.
    pub blocks: Vec<BlockItem>,
    pub background: NowPlayingBackground,
    pub background_argb: u32,
    /// Room at the sides; None for the app's own.
    pub padding: Option<i32>,
    /// How wide it may be on a big window.
    pub max_width: i32,
    /// How every block lines up unless it says otherwise; None for the app's own.
    pub align: Option<BlockAlign>,
    /// Up and down, when no block takes the room left; None for the app's own.
    pub vertical: Option<VerticalPlace>,
}

impl Default for CustomNowPlaying {
    fn default() -> Self {
        use NowPlayingBlock::*;
        let mut blocks = vec![
            BlockItem::new(Cover),
            BlockItem::new(Title),
            BlockItem::new(Seekbar),
            BlockItem::new(Controls),
            BlockItem::new(Tools),
            BlockItem::hidden(Lyrics),
            BlockItem::hidden(UpNext),
            BlockItem::hidden(Visualiser),
        ];
        for &b in NowPlayingBlock::ALL {
            if !b.repeatable() && !blocks.iter().any(|i| i.block == b) {
                blocks.push(BlockItem::hidden(b));
            }
        }
        CustomNowPlaying {
            on: false,
            blocks,
            background: NowPlayingBackground::AsSet,
            background_argb: 0xFF16_171B,
            padding: None,
            max_width: 720,
            align: None,
            vertical: None,
        }
    }
}

impl CustomNowPlaying {
    pub fn normalised(mut self) -> CustomNowPlaying {
        let mut unique = Vec::new();
        self.blocks.retain(|b| {
            if b.block.repeatable() {
                b.shown
            } else {
                first(&mut unique, b.block)
            }
        });
        for b in &mut self.blocks {
            b.gap_above = b.gap_above.clamp(0, 120);
            b.max_lines = b.max_lines.clamp(1, 4);
            b.width = b.width.map(|w| w.clamp(30, 100));
        }
        for &b in NowPlayingBlock::ALL {
            if !b.repeatable() && !unique.contains(&b) {
                self.blocks.push(BlockItem::hidden(b));
            }
        }
        self.padding = self.padding.map(|p| p.clamp(0, 64));
        self.max_width = self.max_width.clamp(360, 1600);
        self
    }

    /// The blocks drawn, each with its place in `blocks`.
    pub fn placed(&self) -> Vec<(usize, &BlockItem)> {
        self.blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| b.shown)
            .collect()
    }

    /// The blocks drawn, top to bottom, each row the blocks set beside the one above them; most rows hold one.
    pub fn rows(&self) -> Vec<Vec<(usize, &BlockItem)>> {
        let mut rows: Vec<Vec<(usize, &BlockItem)>> = Vec::new();
        for (i, b) in self.placed() {
            match rows.last_mut() {
                Some(row) if b.beside => row.push((i, b)),
                _ => rows.push(vec![(i, b)]),
            }
        }
        rows
    }

    pub fn hidden(&self) -> Vec<(usize, &BlockItem)> {
        self.blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.shown)
            .collect()
    }

    pub fn with(mut self, index: usize, change: impl FnOnce(&mut BlockItem)) -> CustomNowPlaying {
        if let Some(block) = self.blocks.get_mut(index) {
            change(block);
        }
        self
    }

    /// The block at `index`, shown, and moved to be the `at`th block drawn.
    pub fn move_to(mut self, index: usize, at: usize) -> CustomNowPlaying {
        if index >= self.blocks.len() {
            return self;
        }
        let mut block = self.blocks.remove(index);
        let there: Vec<usize> = self
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| b.shown)
            .map(|(n, _)| n)
            .collect();
        let to = if there.is_empty() {
            0
        } else {
            insertion(&there, at, self.blocks.len())
        };
        block.shown = true;
        self.blocks.insert(to, block);
        self
    }

    pub fn hide(mut self, index: usize) -> CustomNowPlaying {
        match self.blocks.get(index) {
            Some(b) if b.block.repeatable() => {
                self.blocks.remove(index);
                self
            }
            Some(_) => self.with(index, |b| b.shown = false),
            None => self,
        }
    }

    pub fn add_block(mut self, block: NowPlayingBlock) -> CustomNowPlaying {
        let at = self.placed().len();
        if block.repeatable() {
            self.blocks.push(BlockItem {
                gap_above: 24,
                ..BlockItem::new(block)
            });
            let last = self.blocks.len() - 1;
            return self.move_to(last, at);
        }
        match self.blocks.iter().position(|b| b.block == block) {
            Some(index) => self.move_to(index, at),
            None => {
                self.blocks.push(BlockItem::new(block));
                self
            }
        }
    }

    fn of(blocks: Vec<BlockItem>) -> CustomNowPlaying {
        CustomNowPlaying {
            on: true,
            blocks,
            ..Default::default()
        }
        .normalised()
    }

    pub fn presets() -> Vec<Preset<CustomNowPlaying>> {
        use NowPlayingBlock::*;
        let b = BlockItem::new;
        vec![
            Preset {
                name: "Like today",
                about: "Cover, title, seek bar, controls and buttons",
                value: CustomNowPlaying {
                    on: true,
                    ..Default::default()
                }
                .normalised(),
            },
            Preset {
                name: "Big cover",
                about: "The cover as big as it goes, round-cornered and lifted",
                value: Self::of(vec![
                    BlockItem {
                        size: PartSize::Huge,
                        shadow: true,
                        ..b(Cover)
                    },
                    BlockItem {
                        size: PartSize::Large,
                        ..b(Title)
                    },
                    b(Seekbar),
                    BlockItem {
                        size: PartSize::Large,
                        ..b(Controls)
                    },
                ]),
            },
            Preset {
                name: "Lyrics first",
                about: "Lyrics where the cover was",
                value: Self::of(vec![
                    BlockItem {
                        align: Some(BlockAlign::Start),
                        ..b(Title)
                    },
                    BlockItem {
                        size: PartSize::Huge,
                        ..b(Lyrics)
                    },
                    b(Seekbar),
                    b(Controls),
                    b(Tools),
                ]),
            },
            Preset {
                name: "Record",
                about: "A spinning round cover over the sound",
                value: CustomNowPlaying {
                    background: NowPlayingBackground::CoverGradient,
                    ..Self::of(vec![
                        BlockItem {
                            cover: CoverShape::Circle,
                            spin: true,
                            shadow: true,
                            ..b(Cover)
                        },
                        b(Visualiser),
                        b(Title),
                        b(Seekbar),
                        b(Controls),
                    ])
                },
            },
            Preset {
                name: "Minimal",
                about: "Cover, title and play",
                value: Self::of(vec![
                    b(Cover),
                    b(Title),
                    BlockItem {
                        side_buttons: Some(false),
                        ..b(Controls)
                    },
                ]),
            },
            Preset {
                name: "Side by side",
                about: "A small cover with the song and the controls beside it, lined up on the left",
                value: CustomNowPlaying {
                    align: Some(BlockAlign::Start),
                    vertical: Some(VerticalPlace::Top),
                    ..Self::of(vec![
                        BlockItem {
                            size: PartSize::Small,
                            ..b(Cover)
                        },
                        BlockItem {
                            beside: true,
                            ..b(Title)
                        },
                        BlockItem {
                            gap_above: 16,
                            ..b(Seekbar)
                        },
                        b(Controls),
                        BlockItem {
                            beside: true,
                            ..b(Like)
                        },
                        BlockItem {
                            gap_above: 16,
                            ..b(Queue)
                        },
                    ])
                },
            },
            Preset {
                name: "Everything",
                about: "Every block there is",
                value: Self::of(vec![
                    b(Cover),
                    b(Title),
                    b(Artist),
                    b(Info),
                    b(Seekbar),
                    b(Controls),
                    b(Tools),
                    BlockItem {
                        size: PartSize::Small,
                        ..b(Visualiser)
                    },
                    BlockItem {
                        size: PartSize::Small,
                        ..b(Queue)
                    },
                ]),
            },
        ]
    }
}

/// How many songs the Next songs block lists at `size`.
pub fn queue_length(size: PartSize) -> usize {
    match size {
        PartSize::Small => 2,
        PartSize::Medium => 3,
        PartSize::Large => 5,
        PartSize::Huge => 8,
    }
}

/// How tall a Space block is at `size`; None for one that takes what room is left.
pub fn spacer_height(size: PartSize) -> Option<f32> {
    match size {
        PartSize::Small => Some(12.0),
        PartSize::Medium => Some(24.0),
        PartSize::Large => Some(48.0),
        PartSize::Huge => None,
    }
}

/// The room a Seek bar part takes at `size`; None for one that takes what room is left.
pub fn seek_width(size: PartSize) -> Option<f32> {
    match size {
        PartSize::Small => Some(120.0),
        PartSize::Medium => Some(200.0),
        PartSize::Large => Some(320.0),
        PartSize::Huge => None,
    }
}

/// How wide a Space part is at `size`; None for one that takes what room is left.
pub fn spacer_width(size: PartSize) -> Option<f32> {
    match size {
        PartSize::Small => Some(6.0),
        PartSize::Medium => Some(12.0),
        PartSize::Large => Some(24.0),
        PartSize::Huge => None,
    }
}

/// The editor's undo and redo: what each change replaced, up to 50 of them. Changes that share a key one after
/// another -- a slider being dragged -- are one change.
#[derive(Clone, Debug, Default)]
pub struct History<T> {
    back: VecDeque<T>,
    ahead: VecDeque<T>,
    last_key: Option<String>,
}

impl<T> History<T> {
    const CAP: usize = 50;

    pub fn can_undo(&self) -> bool {
        !self.back.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.ahead.is_empty()
    }

    /// `before` is what the change about to be made replaces.
    pub fn record(&mut self, before: T, key: Option<&str>) {
        if key.is_some() && key.map(str::to_string) == self.last_key && !self.back.is_empty() {
            return;
        }
        self.last_key = key.map(str::to_string);
        self.back.push_back(before);
        if self.back.len() > Self::CAP {
            self.back.pop_front();
        }
        self.ahead.clear();
    }

    pub fn undo(&mut self, now: T) -> Option<T> {
        let before = self.back.pop_back()?;
        self.ahead.push_back(now);
        self.last_key = None;
        Some(before)
    }

    pub fn redo(&mut self, now: T) -> Option<T> {
        let after = self.ahead.pop_back()?;
        self.back.push_back(now);
        self.last_key = None;
        Some(after)
    }
}

// --- What the inspector offers, said once so every part's options come under the same names as on the other players.

/// One thing the inspector can change about a `T`.
pub struct EditorOption<T> {
    pub name: &'static str,
    /// Changes with the same key one after another are one change to undo.
    pub key: &'static str,
    /// Whether it means anything for the value as it is: the margin only while floating, say.
    pub shown_for: fn(&T) -> bool,
    pub kind: OptionKind<T>,
}

type Get<T, V> = Box<dyn Fn(&T) -> V>;
type Set<T, V> = Box<dyn Fn(&mut T, V)>;

pub enum OptionKind<T> {
    /// One of the labels, by its place.
    Choice {
        labels: Vec<String>,
        get: Get<T, usize>,
        set: Set<T, usize>,
    },
    /// A number in the range; `auto` names the app's own amount where None means that.
    Number {
        range: (i32, i32),
        get: Get<T, Option<i32>>,
        set: Set<T, Option<i32>>,
        auto: Option<&'static str>,
        fallback: i32,
        unit: &'static str,
    },
    Toggle {
        about: &'static str,
        get: Get<T, bool>,
        set: Set<T, bool>,
    },
    /// A colour, as 0xAARRGGBB.
    Colour { get: Get<T, u32>, set: Set<T, u32> },
}

fn always<T>(_: &T) -> bool {
    true
}

fn choice<T: 'static, E: Choice + PartialEq + 'static>(
    name: &'static str,
    key: &'static str,
    get: fn(&T) -> E,
    set: fn(&mut T, E),
    label: fn(E) -> String,
) -> EditorOption<T> {
    EditorOption {
        name,
        key,
        shown_for: always,
        kind: OptionKind::Choice {
            labels: E::ALL.iter().map(|&e| label(e)).collect(),
            get: Box::new(move |t| E::ALL.iter().position(|&e| e == get(t)).unwrap_or(0)),
            set: Box::new(move |t, i| set(t, E::ALL[i])),
        },
    }
}

fn plain<E: Choice>(e: E) -> String {
    e.label().into()
}

fn number<T: 'static>(
    name: &'static str,
    key: &'static str,
    range: (i32, i32),
    get: fn(&T) -> Option<i32>,
    set: fn(&mut T, Option<i32>),
) -> EditorOption<T> {
    EditorOption {
        name,
        key,
        shown_for: always,
        kind: OptionKind::Number {
            range,
            get: Box::new(get),
            set: Box::new(set),
            auto: None,
            fallback: range.0,
            unit: "",
        },
    }
}

fn toggle<T: 'static>(
    name: &'static str,
    key: &'static str,
    about: &'static str,
    get: fn(&T) -> bool,
    set: fn(&mut T, bool),
) -> EditorOption<T> {
    EditorOption {
        name,
        key,
        shown_for: always,
        kind: OptionKind::Toggle {
            about,
            get: Box::new(get),
            set: Box::new(set),
        },
    }
}

fn colour<T: 'static>(
    name: &'static str,
    key: &'static str,
    get: fn(&T) -> u32,
    set: fn(&mut T, u32),
    shown_for: fn(&T) -> bool,
) -> EditorOption<T> {
    EditorOption {
        name,
        key,
        shown_for,
        kind: OptionKind::Colour {
            get: Box::new(get),
            set: Box::new(set),
        },
    }
}

fn with_auto<T>(mut option: EditorOption<T>, auto: &'static str, fallback: i32) -> EditorOption<T> {
    if let OptionKind::Number {
        auto: a,
        fallback: f,
        ..
    } = &mut option.kind
    {
        *a = Some(auto);
        *f = fallback;
    }
    option
}

fn shown_when<T>(mut option: EditorOption<T>, shown_for: fn(&T) -> bool) -> EditorOption<T> {
    option.shown_for = shown_for;
    option
}

/// One of `E`, or none for `own`: the app's own, or the whole's.
fn optional_choice<T: 'static, E: Choice + PartialEq + 'static>(
    name: &'static str,
    key: &'static str,
    own: &'static str,
    get: fn(&T) -> Option<E>,
    set: fn(&mut T, Option<E>),
) -> EditorOption<T> {
    let mut labels = vec![own.to_string()];
    labels.extend(E::ALL.iter().map(|e| e.label().to_string()));
    EditorOption {
        name,
        key,
        shown_for: always,
        kind: OptionKind::Choice {
            labels,
            get: Box::new(move |t| {
                get(t).map_or(0, |e| E::ALL.iter().position(|&x| x == e).unwrap_or(0) + 1)
            }),
            set: Box::new(move |t, i| set(t, if i == 0 { None } else { Some(E::ALL[i - 1]) })),
        },
    }
}

/// What the inspector offers for the bar part `element`.
pub fn bar_part_options(element: BarElement) -> Vec<EditorOption<BarItem>> {
    let mut out = Vec::new();
    if element != BarElement::Divider {
        let label: fn(PartSize) -> String = if matches!(element, BarElement::Spacer | BarElement::Seek) {
            |s| {
                if s == PartSize::Huge {
                    "Fill the gap".into()
                } else {
                    s.label().into()
                }
            }
        } else {
            plain
        };
        out.push(choice(
            "Size",
            "size",
            |i: &BarItem| i.size,
            |i, v| i.size = v,
            label,
        ));
    }
    if element != BarElement::Cover && element != BarElement::Spacer {
        out.push(choice(
            "Colour",
            "colour",
            |i: &BarItem| i.colour,
            |i, v| i.colour = v,
            plain,
        ));
        out.push(colour(
            "My colour",
            "argb",
            |i: &BarItem| i.argb,
            |i, v| i.argb = v,
            |i| i.colour == PartColour::Custom,
        ));
    }
    match element {
        BarElement::Cover => {
            out.push(choice(
                "Shape",
                "cover",
                |i: &BarItem| i.cover,
                |i, v| i.cover = v,
                plain,
            ));
            out.push(toggle(
                "Spin while playing",
                "spin",
                "Turns slowly, like a record.",
                |i: &BarItem| i.spin,
                |i, v| i.spin = v,
            ));
        }
        BarElement::Title => out.push(choice(
            "Shows",
            "title",
            |i: &BarItem| i.title,
            |i, v| i.title = v,
            plain,
        )),
        BarElement::Time => out.push(choice(
            "Shows",
            "time",
            |i: &BarItem| i.time,
            |i, v| i.time = v,
            plain,
        )),
        BarElement::Play => out.push(choice(
            "Button",
            "play",
            |i: &BarItem| i.play,
            |i, v| i.play = v,
            plain,
        )),
        BarElement::Seek => out.push(toggle(
            "Times after it",
            "timesAfter",
            "Both times together after the bar, as a toolbar has them; off, one at each end.",
            |i: &BarItem| i.times_after,
            |i, v| i.times_after = v,
        )),
        _ => {}
    }
    out
}

/// What the inspector offers for the bar as a whole.
pub fn player_bar_options() -> Vec<EditorOption<CustomPlayerBar>> {
    type B = CustomPlayerBar;
    vec![
        number(
            "Height",
            "height",
            (B::LOWEST, B::HIGHEST),
            |b: &B| Some(b.height),
            |b, v| b.height = v.unwrap_or(64),
        ),
        choice(
            "Progress",
            "progress",
            |b: &B| b.progress,
            |b, v| b.progress = v,
            plain,
        ),
        shown_when(
            with_auto(
                number(
                    "Line thickness",
                    "thickness",
                    (1, 10),
                    |b: &B| b.thickness,
                    |b, v| b.thickness = v,
                ),
                "The seek bar style's own",
                3,
            ),
            |b| matches!(b.progress, BarProgress::Top | BarProgress::Bottom),
        ),
        choice(
            "Background",
            "background",
            |b: &B| b.background,
            |b, v| b.background = v,
            plain,
        ),
        colour(
            "Background colour",
            "backgroundArgb",
            |b: &B| b.background_argb,
            |b, v| b.background_argb = v,
            |b| b.background == BarBackground::Custom,
        ),
        number(
            "Corners",
            "corner",
            (0, 32),
            |b: &B| Some(b.corner),
            |b, v| b.corner = v.unwrap_or(0),
        ),
        toggle(
            "Floating",
            "floating",
            "Off the edges of the window, as a card.",
            |b: &B| b.floating,
            |b, v| b.floating = v,
        ),
        shown_when(
            number(
                "Room around it",
                "margin",
                (0, 32),
                |b: &B| Some(b.margin),
                |b, v| b.margin = v.unwrap_or(0),
            ),
            |b| b.floating,
        ),
        number(
            "Room between parts",
            "spacing",
            (0, 24),
            |b: &B| Some(b.spacing),
            |b, v| b.spacing = v.unwrap_or(0),
        ),
        with_auto(
            number(
                "Room at the ends",
                "padding",
                (0, 40),
                |b: &B| b.padding,
                |b, v| b.padding = v,
            ),
            "The app's own",
            12,
        ),
    ]
}

/// What the inspector offers for the Now playing block `block`.
pub fn block_options(block: NowPlayingBlock) -> Vec<EditorOption<BlockItem>> {
    use NowPlayingBlock::*;
    let mut out = Vec::new();
    if matches!(
        block,
        Cover | Title | Controls | Lyrics | UpNext | Visualiser | Info | Queue | Spacer | Like
    ) {
        let label: fn(PartSize) -> String = match block {
            Spacer => |s| {
                if s == PartSize::Huge {
                    "Fill the room".into()
                } else {
                    s.label().into()
                }
            },
            Queue => |s| format!("{} songs", queue_length(s)),
            _ => plain,
        };
        out.push(choice(
            "Size",
            "size",
            |b: &BlockItem| b.size,
            |b, v| b.size = v,
            label,
        ));
    }
    if block != Spacer {
        out.push(optional_choice(
            "Lined up",
            "align",
            "As the whole is",
            |b: &BlockItem| b.align,
            |b, v| b.align = v,
        ));
    }
    if matches!(
        block,
        Seekbar | Visualiser | Volume | Queue | Lyrics | Tools | UpNext
    ) {
        let mut width = with_auto(
            number(
                "Width",
                "width",
                (30, 100),
                |b: &BlockItem| b.width,
                |b, v| b.width = v,
            ),
            "The app's own",
            80,
        );
        if let OptionKind::Number { unit, .. } = &mut width.kind {
            *unit = "%";
        }
        out.push(width);
    }
    if block != Spacer {
        out.push(number(
            "Room above",
            "gap",
            (0, 120),
            |b: &BlockItem| Some(b.gap_above),
            |b, v| b.gap_above = v.unwrap_or(0),
        ));
        out.push(toggle(
            "Next to the one above",
            "beside",
            "In one row with the block above it, rather than under it.",
            |b: &BlockItem| b.beside,
            |b, v| b.beside = v,
        ));
    }
    if matches!(
        block,
        Title | Seekbar | Controls | Info | UpNext | Visualiser | Queue | Volume | Like
    ) {
        out.push(choice(
            "Colour",
            "colour",
            |b: &BlockItem| b.colour,
            |b, v| b.colour = v,
            plain,
        ));
        out.push(colour(
            "My colour",
            "argb",
            |b: &BlockItem| b.argb,
            |b, v| b.argb = v,
            |b| b.colour == PartColour::Custom,
        ));
    }
    match block {
        Cover => {
            out.push(choice(
                "Shape",
                "cover",
                |b: &BlockItem| b.cover,
                |b, v| b.cover = v,
                plain,
            ));
            out.push(toggle(
                "Shadow",
                "shadow",
                "Lifted off the page.",
                |b: &BlockItem| b.shadow,
                |b, v| b.shadow = v,
            ));
            out.push(toggle(
                "Spin while playing",
                "spin",
                "Turns slowly, like a record.",
                |b: &BlockItem| b.spin,
                |b, v| b.spin = v,
            ));
        }
        Title => out.push(number(
            "Title lines",
            "maxLines",
            (1, 4),
            |b: &BlockItem| Some(b.max_lines),
            |b, v| b.max_lines = v.unwrap_or(2),
        )),
        Controls => out.push(toggle(
            "Shuffle and repeat",
            "sideButtons",
            "Either side of the controls.",
            |b: &BlockItem| b.side_buttons.unwrap_or(false),
            |b, v| b.side_buttons = Some(v),
        )),
        _ => {}
    }
    out
}

/// What the inspector offers for Now playing as a whole.
pub fn now_playing_options() -> Vec<EditorOption<CustomNowPlaying>> {
    type N = CustomNowPlaying;
    vec![
        choice(
            "Background",
            "background",
            |n: &N| n.background,
            |n, v| n.background = v,
            plain,
        ),
        colour(
            "Background colour",
            "backgroundArgb",
            |n: &N| n.background_argb,
            |n, v| n.background_argb = v,
            |n| n.background == NowPlayingBackground::Custom,
        ),
        with_auto(
            number(
                "Room at the sides",
                "padding",
                (0, 64),
                |n: &N| n.padding,
                |n, v| n.padding = v,
            ),
            "The app's own",
            24,
        ),
        number(
            "Widest",
            "maxWidth",
            (360, 1600),
            |n: &N| Some(n.max_width),
            |n, v| n.max_width = v.unwrap_or(720),
        ),
        optional_choice(
            "Line everything up",
            "align",
            "The app's own",
            |n: &N| n.align,
            |n, v| n.align = v,
        ),
        optional_choice(
            "Up and down",
            "vertical",
            "The app's own",
            |n: &N| n.vertical,
            |n, v| n.vertical = v,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_bar_is_today_s() {
        let bar = CustomPlayerBar::default().normalised();
        let shown = |z| {
            bar.placed(z)
                .iter()
                .map(|(_, i)| i.element)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shown(BarZone::Start),
            [BarElement::Cover, BarElement::Title]
        );
        assert_eq!(shown(BarZone::Centre), [BarElement::Play, BarElement::Next]);
        assert_eq!(shown(BarZone::End), [BarElement::Like]);
        assert!(!bar.on);
        assert_eq!(
            bar.items.len(),
            BarElement::ALL.len() - 2,
            "every unique part once, no spaces"
        );
    }

    #[test]
    fn kotlin_s_bar_reads_here() {
        let json = r#"{"on":true,"items":[{"element":"PLAY","zone":"START","size":"LARGE","colour":"CUSTOM","argb":4287280376},{"element":"SPACER","zone":"END"}],"progress":"FILL","padding":20}"#;
        let bar: CustomPlayerBar = serde_json::from_str(json).unwrap();
        let bar = bar.normalised();
        assert!(bar.on);
        assert_eq!(bar.progress, BarProgress::Fill);
        assert_eq!(bar.padding, Some(20));
        assert_eq!(bar.items[0].size, PartSize::Large);
        assert_eq!(bar.items[0].argb, 0xFF8AB4F8);
        assert_eq!(bar.items[1].element, BarElement::Spacer);
        let back = serde_json::to_value(&bar).unwrap();
        assert_eq!(back["items"][0]["element"], "PLAY");
        assert_eq!(back["backgroundArgb"], 0xFF1E1F24u32);
    }

    #[test]
    fn parts_move_within_and_between_zones_and_into_the_tray() {
        let bar = CustomPlayerBar::default().normalised();
        let like = bar
            .items
            .iter()
            .position(|i| i.element == BarElement::Like)
            .unwrap();
        let bar = bar.move_to(like, BarZone::Centre, 0);
        let centre: Vec<_> = bar
            .placed(BarZone::Centre)
            .iter()
            .map(|(_, i)| i.element)
            .collect();
        assert_eq!(
            centre,
            [BarElement::Like, BarElement::Play, BarElement::Next]
        );
        let next = bar
            .items
            .iter()
            .position(|i| i.element == BarElement::Next)
            .unwrap();
        let bar = bar.move_to(next, BarZone::Centre, 0);
        assert_eq!(bar.placed(BarZone::Centre)[0].1.element, BarElement::Next);
        let play = bar
            .items
            .iter()
            .position(|i| i.element == BarElement::Play)
            .unwrap();
        let bar = bar.hide(play);
        assert!(bar
            .hidden()
            .iter()
            .any(|(_, i)| i.element == BarElement::Play));
        let time = bar
            .items
            .iter()
            .position(|i| i.element == BarElement::Time)
            .unwrap();
        let bar = bar.move_to(time, BarZone::End, 99);
        assert_eq!(
            bar.placed(BarZone::End).last().unwrap().1.element,
            BarElement::Time
        );
    }

    #[test]
    fn spaces_repeat_and_unique_parts_do_not() {
        let bar = CustomPlayerBar::default()
            .add(BarElement::Spacer, BarZone::Start)
            .add(BarElement::Spacer, BarZone::Start)
            .add(BarElement::Like, BarZone::Start);
        let start: Vec<_> = bar
            .placed(BarZone::Start)
            .iter()
            .map(|(_, i)| i.element)
            .collect();
        assert_eq!(
            start,
            [
                BarElement::Cover,
                BarElement::Title,
                BarElement::Spacer,
                BarElement::Spacer,
                BarElement::Like
            ]
        );
        let spacer = bar
            .items
            .iter()
            .position(|i| i.element == BarElement::Spacer)
            .unwrap();
        let bar = bar.hide(spacer).normalised();
        assert_eq!(
            bar.items
                .iter()
                .filter(|i| i.element == BarElement::Spacer)
                .count(),
            1,
            "a space put away is taken out"
        );
        assert_eq!(
            bar.items
                .iter()
                .filter(|i| i.element == BarElement::Like)
                .count(),
            1
        );
    }

    #[test]
    fn every_preset_is_whole() {
        for p in CustomPlayerBar::presets() {
            assert_eq!(p.value.clone().normalised(), p.value, "{}", p.name);
            assert!(p.value.on);
        }
        for p in CustomNowPlaying::presets() {
            assert_eq!(p.value.clone().normalised(), p.value, "{}", p.name);
        }
        assert_eq!(
            CustomPlayerBar::presets()[3].value.items[0].cover,
            CoverShape::Circle
        );
    }

    #[test]
    fn now_playing_blocks_move_and_hide() {
        let np = CustomNowPlaying::default().normalised();
        let order =
            |n: &CustomNowPlaying| n.placed().iter().map(|(_, b)| b.block).collect::<Vec<_>>();
        use NowPlayingBlock::*;
        assert_eq!(order(&np), [Cover, Title, Seekbar, Controls, Tools]);
        let lyrics = np.blocks.iter().position(|b| b.block == Lyrics).unwrap();
        let np = np.move_to(lyrics, 1);
        assert_eq!(order(&np), [Cover, Lyrics, Title, Seekbar, Controls, Tools]);
        let np = np.hide(0).add_block(Spacer);
        assert_eq!(
            order(&np),
            [Lyrics, Title, Seekbar, Controls, Tools, Spacer]
        );
        let json = serde_json::to_string(&np).unwrap();
        assert!(json.contains("\"gapAbove\":24") && json.contains("\"UP_NEXT\""));
    }

    #[test]
    fn blocks_beside_share_a_row_and_new_parts_start_put_away() {
        use NowPlayingBlock::*;
        let np = CustomNowPlaying {
            blocks: vec![
                BlockItem { beside: true, ..BlockItem::new(Title) },
                BlockItem::new(Cover),
                BlockItem { beside: true, width: Some(5), ..BlockItem::new(Controls) },
                BlockItem::new(Seekbar),
            ],
            ..Default::default()
        }
        .normalised();
        let rows: Vec<Vec<_>> = np.rows().iter().map(|r| r.iter().map(|(_, b)| b.block).collect()).collect();
        assert_eq!(rows, vec![vec![Title], vec![Cover, Controls], vec![Seekbar]]);
        assert_eq!(np.blocks[2].width, Some(30));
        let bar = CustomPlayerBar::default().normalised();
        for e in [BarElement::Seek, BarElement::Stop, BarElement::Back10, BarElement::Forward10] {
            assert!(!bar.items.iter().find(|i| i.element == e).unwrap().shown);
        }
        let json = serde_json::to_string(&bar).unwrap();
        assert!(json.contains("\"BACK_10\"") && json.contains("\"timesAfter\":true"));
        let low = CustomPlayerBar { height: CustomPlayerBar::LOWEST, ..bar.clone() };
        let title = BarItem::new(BarElement::Title, BarZone::Start);
        assert!(!low.two_line_title(&title) && bar.two_line_title(&title));
    }

    #[test]
    fn undo_and_redo_go_back_and_forth_and_a_slider_is_one_change() {
        let mut h = History::default();
        h.record(1, Some("height"));
        h.record(2, Some("height"));
        h.record(3, None);
        assert_eq!(h.undo(4), Some(3));
        assert_eq!(h.undo(3), Some(1));
        assert!(!h.can_undo());
        assert_eq!(h.redo(1), Some(3));
        assert_eq!(h.redo(3), Some(4));
        assert!(!h.can_redo());
    }

    #[test]
    fn options_change_what_they_say() {
        let mut bar = CustomPlayerBar::default();
        let options = player_bar_options();
        let thickness = options.iter().find(|o| o.key == "thickness").unwrap();
        bar.progress = BarProgress::Fill;
        assert!(!(thickness.shown_for)(&bar));
        let progress = options.iter().find(|o| o.key == "progress").unwrap();
        if let OptionKind::Choice { labels, get, set } = &progress.kind {
            assert_eq!(labels[2], "Fills the bar");
            assert_eq!(get(&bar), 2);
            set(&mut bar, 1);
            assert_eq!(bar.progress, BarProgress::Bottom);
        }
        let mut item = BlockItem::new(NowPlayingBlock::Title);
        let align = block_options(NowPlayingBlock::Title)
            .into_iter()
            .find(|o| o.key == "align")
            .unwrap();
        if let OptionKind::Choice { set, get, .. } = &align.kind {
            set(&mut item, 1);
            assert_eq!(item.align, Some(BlockAlign::Start));
            assert_eq!(get(&item), 1);
        }
    }
}
