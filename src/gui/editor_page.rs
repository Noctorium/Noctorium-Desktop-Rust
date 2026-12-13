//! The editor pages for one's own player bar and Now playing: the real thing as the preview at the top, its parts in
//! lanes to drag about below, and what the picked part (or, with none picked, the whole) can change on the right.
//! Every change is saved as it is made and can be undone.

use super::custom;
use super::{settings::SettingsPage, Action, App, Inputs, Page};
use crate::editor::*;
use crate::looks::{Choice, Looks};
use crate::theme;
use eframe::egui::{
    self, emath::TSTransform, pos2, vec2, Align, Color32, CornerRadius, Id, Layout, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui,
};

/// Which editor a page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editing {
    PlayerBar,
    NowPlaying,
}

/// What the two editors have in common, so the header, lanes and inspector are written once.
trait Edited: Clone + PartialEq + Default + Send + Sync + 'static {
    type Part: Clone;
    const TITLE: &'static str;
    /// What "start again" starts from, and the button's words: the look in use now.
    fn today(looks: &Looks) -> (String, Self);
    const SWITCH: &'static str;
    const SETTINGS: SettingsPage;
    fn of(looks: &Looks) -> &Self;
    fn put(self, looks: &mut Looks);
    fn on(&self) -> bool;
    fn set_on(&mut self, on: bool);
    fn presets() -> Vec<Preset<Self>>;
    fn part(&self, index: usize) -> Option<&Self::Part>;
    fn part_name(part: &Self::Part) -> &'static str;
    fn part_options(part: &Self::Part) -> Vec<EditorOption<Self::Part>>;
    fn options() -> Vec<EditorOption<Self>>;
    fn with(self, index: usize, change: impl FnOnce(&mut Self::Part)) -> Self;
    fn hide(self, index: usize) -> Self;
    fn hidden(&self) -> Vec<usize>;
}

impl Edited for CustomPlayerBar {
    type Part = BarItem;
    const TITLE: &'static str = "Player bar editor";
    fn today(looks: &Looks) -> (String, Self) {
        (format!("Start from the bar I use now ({})", looks.player_bar.label()), CustomPlayerBar::of_style(looks.player_bar))
    }
    const SWITCH: &'static str = "Use my own player bar";
    const SETTINGS: SettingsPage = SettingsPage::PlayerBar;
    fn of(looks: &Looks) -> &Self {
        &looks.custom_player_bar
    }
    fn put(self, looks: &mut Looks) {
        looks.custom_player_bar = self;
    }
    fn on(&self) -> bool {
        self.on
    }
    fn set_on(&mut self, on: bool) {
        self.on = on;
    }
    fn presets() -> Vec<Preset<Self>> {
        CustomPlayerBar::presets()
    }
    fn part(&self, index: usize) -> Option<&BarItem> {
        self.items.get(index)
    }
    fn part_name(part: &BarItem) -> &'static str {
        part.element.label()
    }
    fn part_options(part: &BarItem) -> Vec<EditorOption<BarItem>> {
        bar_part_options(part.element)
    }
    fn options() -> Vec<EditorOption<Self>> {
        player_bar_options()
    }
    fn with(self, index: usize, change: impl FnOnce(&mut BarItem)) -> Self {
        CustomPlayerBar::with(self, index, change)
    }
    fn hide(self, index: usize) -> Self {
        CustomPlayerBar::hide(self, index)
    }
    fn hidden(&self) -> Vec<usize> {
        CustomPlayerBar::hidden(self)
            .into_iter()
            .map(|(i, _)| i)
            .collect()
    }
}

impl Edited for CustomNowPlaying {
    type Part = BlockItem;
    const TITLE: &'static str = "Now playing editor";
    fn today(looks: &Looks) -> (String, Self) {
        match CustomNowPlaying::of_layout(looks.now_playing) {
            Some(n) => (format!("Start from the Now playing I use now ({})", looks.now_playing.label()), n),
            None => ("Start again from Like today".into(), CustomNowPlaying::default()),
        }
    }
    const SWITCH: &'static str = "Use my own Now playing";
    const SETTINGS: SettingsPage = SettingsPage::NowPlaying;
    fn of(looks: &Looks) -> &Self {
        &looks.custom_now_playing
    }
    fn put(self, looks: &mut Looks) {
        looks.custom_now_playing = self;
    }
    fn on(&self) -> bool {
        self.on
    }
    fn set_on(&mut self, on: bool) {
        self.on = on;
    }
    fn presets() -> Vec<Preset<Self>> {
        CustomNowPlaying::presets()
    }
    fn part(&self, index: usize) -> Option<&BlockItem> {
        self.blocks.get(index)
    }
    fn part_name(part: &BlockItem) -> &'static str {
        part.block.label()
    }
    fn part_options(part: &BlockItem) -> Vec<EditorOption<BlockItem>> {
        block_options(part.block)
    }
    fn options() -> Vec<EditorOption<Self>> {
        now_playing_options()
    }
    fn with(self, index: usize, change: impl FnOnce(&mut BlockItem)) -> Self {
        CustomNowPlaying::with(self, index, change)
    }
    fn hide(self, index: usize) -> Self {
        CustomNowPlaying::hide(self, index)
    }
    fn hidden(&self) -> Vec<usize> {
        CustomNowPlaying::hidden(self)
            .into_iter()
            .map(|(i, _)| i)
            .collect()
    }
}

/// The editor's own state between frames: the picked part and what can be undone.
#[derive(Clone, Default)]
struct State<T> {
    picked: Option<usize>,
    history: History<T>,
}

fn state_id<T: Edited>() -> Id {
    Id::new(("editor-state", T::TITLE))
}

/// A part being dragged: its place in the list.
#[derive(Clone, Copy)]
struct Moving(usize);

/// What this frame changed: the layout as it is to be, and the key it is undone by.
struct Change<T> {
    to: T,
    key: Option<&'static str>,
}

pub fn page(ui: &mut Ui, app: &App, editing: Editing, actions: &mut Vec<Action>) {
    match editing {
        Editing::PlayerBar => edit::<CustomPlayerBar>(ui, app, actions),
        Editing::NowPlaying => edit::<CustomNowPlaying>(ui, app, actions),
    }
}

fn edit<T: Lanes>(ui: &mut Ui, app: &App, actions: &mut Vec<Action>) {
    let palette = app.palette;
    let now = T::of(&app.settings.looks).clone();
    let mut state: State<T> = ui.data(|d| d.get_temp(state_id::<T>())).unwrap_or_default();
    if state.picked.is_some_and(|i| now.part(i).is_none()) {
        state.picked = None;
    }
    let mut change: Option<Change<T>> = None;
    let mut undone: Option<T> = None;

    // The header: back, the title, undo and redo.
    ui.horizontal(|ui| {
        if ui
            .add(
                egui::Button::new(
                    RichText::new("←")
                        .font(theme::bold(20.0))
                        .color(palette.text),
                )
                .frame(false)
                .min_size(vec2(32.0, 32.0)),
            )
            .on_hover_text("Back")
            .clicked()
        {
            actions.push(Action::Open(Page::SettingsAt(T::SETTINGS)));
        }
        ui.vertical(|ui| {
            ui.label(
                RichText::new(format!("Settings  ›  {}", T::SETTINGS.title()))
                    .font(theme::regular(12.0))
                    .color(palette.subtext),
            );
            ui.label(
                RichText::new(T::TITLE)
                    .font(theme::bold(26.0))
                    .color(palette.text),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(state.history.can_redo(), egui::Button::new("Redo"))
                .on_hover_text("Ctrl+Y")
                .clicked()
                || (state.history.can_redo()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)))
            {
                undone = state.history.redo(now.clone());
            }
            if ui
                .add_enabled(state.history.can_undo(), egui::Button::new("Undo"))
                .on_hover_text("Ctrl+Z")
                .clicked()
                || (state.history.can_undo()
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)))
            {
                undone = state.history.undo(now.clone());
            }
        });
    });
    ui.add_space(8.0);

    // The on switch, where to start from, and back to today's.
    ui.horizontal_wrapped(|ui| {
        let mut on = now.on();
        if ui
            .checkbox(&mut on, RichText::new(T::SWITCH).color(palette.text))
            .changed()
        {
            let mut to = now.clone();
            to.set_on(on);
            change = Some(Change { to, key: None });
        }
        ui.add_space(16.0);
        egui::ComboBox::from_id_salt(("start-from", T::TITLE))
            .selected_text("Start from…")
            .width(180.0)
            .show_ui(ui, |ui| {
                for preset in T::presets() {
                    if ui
                        .selectable_label(false, preset.name)
                        .on_hover_text(preset.about)
                        .clicked()
                    {
                        let mut to = preset.value;
                        to.set_on(true);
                        change = Some(Change { to, key: None });
                        state.picked = None;
                    }
                }
            });
        let (words, today) = T::today(&app.settings.looks);
        if ui.button(words).clicked() {
            let mut to = today;
            to.set_on(now.on());
            change = Some(Change { to, key: None });
            state.picked = None;
        }
    });
    if !now.on() {
        ui.label(
            RichText::new("Off: the app draws its own. What you build here shows once it is on.")
                .font(theme::regular(12.0))
                .color(palette.faint),
        );
    }
    ui.add_space(10.0);

    // The preview, which is the real thing: a click picks the part under it instead of pressing it.
    if let Some(picked) = T::preview(ui, app, &now, state.picked) {
        state.picked = if state.picked == Some(picked) {
            None
        } else {
            Some(picked)
        };
    }
    ui.add_space(14.0);

    // The lanes on the left, the inspector on the right; in a narrow window the inspector gives up width first.
    let width = ui.available_width();
    let side = (width * 0.45).min(380.0);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            vec2(width - side - 20.0, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(width - side - 20.0);
                if let Some(to) = T::lanes(ui, app, &now, &mut state.picked) {
                    // The parts' places in the list moved, so the pick would point at another.
                    state.picked = None;
                    change = Some(Change { to, key: None });
                }
            },
        );
        ui.add_space(20.0);
        ui.allocate_ui_with_layout(vec2(side, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(side);
            egui::Frame::new()
                .fill(palette.card)
                .corner_radius(CornerRadius::same(theme::corner(14)))
                .inner_margin(16)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // As on the settings cards: an unticked box and a slider's track are drawn a step off the card.
                    let widgets = &mut ui.visuals_mut().widgets;
                    for state in [&mut widgets.inactive, &mut widgets.hovered] {
                        state.bg_fill = palette.page;
                        state.bg_stroke = Stroke::new(1.0_f32, palette.line);
                    }
                    ui.visuals_mut().extreme_bg_color = palette.page;
                    if let Some(c) = inspector(ui, app, &now, &mut state.picked) {
                        change = Some(c);
                    }
                });
        });
    });

    let changed = change.is_some() || undone.is_some();
    if let Some(to) = undone {
        save(app, actions, to);
    } else if let Some(Change { to, key }) = change {
        if to != now {
            state.history.record(now, key);
            save(app, actions, to);
        }
    }
    if changed {
        // The change is applied after this frame; draw the next one without waiting for the pointer to move.
        ui.ctx().request_repaint();
    }
    ui.data_mut(|d| d.insert_temp(state_id::<T>(), state));
}

fn save<T: Edited>(app: &App, actions: &mut Vec<Action>, to: T) {
    let mut looks = app.settings.looks.clone();
    to.put(&mut looks);
    actions.push(Action::SetLooks(Box::new(looks)));
}

/// The picked part's options, or with none picked, the whole's.
fn inspector<T: Edited>(
    ui: &mut Ui,
    app: &App,
    now: &T,
    picked: &mut Option<usize>,
) -> Option<Change<T>> {
    let palette = app.palette;
    match picked.and_then(|i| now.part(i).map(|p| (i, p.clone()))) {
        Some((index, part)) => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(T::part_name(&part))
                        .font(theme::bold(16.0))
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .small_button("✕")
                        .on_hover_text("Back to the whole")
                        .clicked()
                    {
                        *picked = None;
                    }
                });
            });
            ui.label(
                RichText::new(
                    "Pick another part in the preview or the lanes; drag parts to move them.",
                )
                .font(theme::regular(12.0))
                .color(palette.faint),
            );
            ui.add_space(8.0);
            let mut out = None;
            if let Some((to, key)) = options(ui, app, &part, &T::part_options(&part)) {
                out = Some(Change {
                    to: now.clone().with(index, |p| *p = to),
                    key,
                });
            }
            ui.add_space(8.0);
            let shown = !now.hidden().contains(&index);
            if shown && ui.button("Hide this part").clicked() {
                out = Some(Change {
                    to: now.clone().hide(index),
                    key: None,
                });
                *picked = None;
            }
            out
        }
        None => {
            ui.label(
                RichText::new("The whole")
                    .font(theme::bold(16.0))
                    .color(palette.text),
            );
            ui.label(
                RichText::new("Pick a part in the preview or the lanes for its own options.")
                    .font(theme::regular(12.0))
                    .color(palette.faint),
            );
            ui.add_space(8.0);
            options(ui, app, now, &T::options()).map(|(to, key)| Change { to, key })
        }
    }
}

/// Each option for `value` that means something as it is; the value changed, and the key, if one was changed.
fn options<V: Clone>(
    ui: &mut Ui,
    app: &App,
    value: &V,
    list: &[EditorOption<V>],
) -> Option<(V, Option<&'static str>)> {
    let palette = app.palette;
    let mut out = None;
    for option in list.iter().filter(|o| (o.shown_for)(value)) {
        ui.add_space(4.0);
        ui.label(RichText::new(option.name).color(palette.subtext));
        let mut next = value.clone();
        let changed = match &option.kind {
            OptionKind::Choice { labels, get, set } => {
                let mut at = get(value);
                let changed = ui
                    .horizontal_wrapped(|ui| {
                        labels
                            .iter()
                            .enumerate()
                            .fold(false, |changed, (i, label)| {
                                ui.selectable_value(&mut at, i, label.as_str()).changed() | changed
                            })
                    })
                    .inner;
                set(&mut next, at);
                changed
            }
            OptionKind::Number {
                range,
                get,
                set,
                auto,
                fallback,
                unit,
            } => {
                let mut number = get(value);
                let mut changed = false;
                if let Some(auto) = auto {
                    let mut own = number.is_none();
                    if ui.checkbox(&mut own, *auto).changed() {
                        number = if own { None } else { Some(*fallback) };
                        changed = true;
                    }
                }
                if let Some(n) = number.as_mut() {
                    changed |= ui
                        .add(egui::Slider::new(n, range.0..=range.1).suffix(*unit))
                        .changed();
                }
                set(&mut next, number);
                changed
            }
            OptionKind::Toggle { about, get, set } => {
                let mut on = get(value);
                let changed = ui.checkbox(&mut on, *about).changed();
                set(&mut next, on);
                changed
            }
            OptionKind::Colour { get, set } => {
                let now = get(value);
                let mut picked = None;
                ui.horizontal_wrapped(|ui| {
                    for &swatch in SWATCHES.iter() {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        ui.painter()
                            .circle_filled(rect.center(), 10.0, argb(swatch));
                        if swatch == now {
                            ui.painter().circle_stroke(
                                rect.center(),
                                11.0,
                                Stroke::new(2.0_f32, palette.text),
                            );
                        }
                        if response.clicked() {
                            picked = Some(swatch);
                        }
                    }
                    let mut colour = argb(now);
                    if egui::color_picker::color_edit_button_srgba(
                        ui,
                        &mut colour,
                        egui::color_picker::Alpha::Opaque,
                    )
                    .changed()
                    {
                        picked = Some(
                            0xFF00_0000
                                | (colour.r() as u32) << 16
                                | (colour.g() as u32) << 8
                                | colour.b() as u32,
                        );
                    }
                });
                if let Some(c) = picked {
                    set(&mut next, c);
                }
                picked.is_some()
            }
        };
        if changed {
            // A slider dragged or a colour picked is one change however many frames it takes.
            let key = matches!(
                option.kind,
                OptionKind::Number { .. } | OptionKind::Colour { .. }
            )
            .then_some(option.key);
            out = Some((next, key));
        }
    }
    out
}

fn argb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

// ---------------------------------------------------------------------------------------------------------
// The preview and the lanes, which differ between the two.

trait Lanes: Edited {
    /// Draws the preview; the part clicked in it.
    fn preview(ui: &mut Ui, app: &App, now: &Self, picked: Option<usize>) -> Option<usize>;
    /// Draws the lanes and the tray; the layout as a drag or an add left it.
    fn lanes(ui: &mut Ui, app: &App, now: &Self, picked: &mut Option<usize>) -> Option<Self>;
}

/// Over each drawn part a click that picks it, on top of the part's own buttons; the picked one outlined.
fn pickers(
    ui: &mut Ui,
    app: &App,
    drawn: &custom::Drawn,
    picked: Option<usize>,
    salt: &str,
    width: f32,
) -> Option<usize> {
    let mut clicked = None;
    for (index, rect) in drawn {
        let response = ui
            .interact(*rect, Id::new((salt, "pick", *index)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.hovered() {
            ui.painter().rect_stroke(
                *rect,
                CornerRadius::same(6),
                Stroke::new(width, app.palette.accent.gamma_multiply(0.5)),
                StrokeKind::Outside,
            );
        }
        if picked == Some(*index) {
            ui.painter().rect_stroke(
                *rect,
                CornerRadius::same(6),
                Stroke::new(width * 2.0, app.palette.accent),
                StrokeKind::Outside,
            );
        }
        if response.clicked() {
            clicked = Some(*index);
        }
    }
    clicked
}

impl Lanes for CustomPlayerBar {
    fn preview(ui: &mut Ui, app: &App, now: &Self, picked: Option<usize>) -> Option<usize> {
        let (side, ends) = if now.floating {
            (now.margin as f32, now.margin as f32 / 2.0)
        } else {
            (0.0, 0.0)
        };
        let (frame, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), now.height as f32 + ends * 2.0 + 24.0),
            Sense::hover(),
        );
        ui.painter().rect_filled(
            frame,
            CornerRadius::same(theme::corner(14)),
            app.palette.page.gamma_multiply(0.6),
        );
        ui.painter().rect_stroke(
            frame,
            CornerRadius::same(theme::corner(14)),
            Stroke::new(1.0_f32, app.palette.line),
            StrokeKind::Inside,
        );
        // The window's edge sits 12 points in from the frame, so a floating bar shows its margin.
        let window = frame.shrink2(vec2(12.0, 12.0));
        let card = Rect::from_min_max(
            pos2(window.left() + side, window.top() + ends),
            pos2(window.right() - side, window.bottom() - ends),
        );
        let mut drawn = Vec::new();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(card).id_salt("bar-preview"));
        child.set_clip_rect(window.intersect(ui.clip_rect()));
        // What the preview's own buttons ask for is not done: it is a picture to pick from.
        custom::bar(
            &mut child,
            app,
            card,
            now,
            &mut Inputs::default(),
            &mut Vec::new(),
            &mut drawn,
        );
        pickers(&mut child, app, &drawn, picked, "bar", 1.0)
    }

    fn lanes(ui: &mut Ui, app: &App, now: &Self, picked: &mut Option<usize>) -> Option<Self> {
        let mut out = None;
        // Not shown first, so a part to add is in sight without scrolling past the bar.
        let hidden: Vec<(usize, String)> = CustomPlayerBar::hidden(now)
            .into_iter()
            .map(|(i, p)| (i, p.element.label().to_string()))
            .collect();
        if let Some(index) = tray(ui, app, &hidden, picked, "bar-tray") {
            out = Some(now.clone().hide(index));
        }
        ui.add_space(10.0);
        // Shaped like the bar: Left, Middle and Right across, a row of lanes for each row in use and one more.
        let gap = 10.0;
        let width = (ui.available_width() - gap * 2.0) / 3.0;
        let lines = now.board_lines();
        for line in 0..lines {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (zone, name) in [
                    (BarZone::Start, "Left"),
                    (BarZone::Centre, "Middle"),
                    (BarZone::End, "Right"),
                ] {
                    let parts: Vec<(usize, String)> = now
                        .placed_on(zone, line)
                        .into_iter()
                        .map(|(i, p)| (i, chip_name(p.element.label(), p.size)))
                        .collect();
                    let title = match line {
                        _ if lines == 1 => name.to_string(),
                        0 => format!("{name} · top row"),
                        1 => format!("{name} · second row"),
                        _ => format!("{name} · third row"),
                    };
                    let tall = if lines == 1 { 120.0 } else { 64.0 };
                    if let Some(Drop::Moved { index, at }) =
                        lane(ui, app, &title, width, tall, &parts, picked, ("bar-lane", zone as u8, line))
                    {
                        out = Some(now.clone().move_to_line(index, zone, line, at));
                    }
                }
            });
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            if ui
                .button("+ Space")
                .on_hover_text("A gap at the end of the right-hand lane")
                .clicked()
            {
                out = Some(now.clone().add(BarElement::Spacer, BarZone::End));
            }
            if ui
                .button("+ Divider")
                .on_hover_text("A thin line at the end of the right-hand lane")
                .clicked()
            {
                out = Some(now.clone().add(BarElement::Divider, BarZone::End));
            }
        });
        out
    }
}
impl Lanes for CustomNowPlaying {
    fn preview(ui: &mut Ui, app: &App, now: &Self, picked: Option<usize>) -> Option<usize> {
        // Laid out at the size Now playing really gets here, then drawn smaller: the same layout, only scaled.
        let real = vec2(ui.max_rect().width(), ui.clip_rect().height().max(400.0));
        let tall = 380.0_f32.min(real.y);
        let scale = (tall / real.y).min((ui.available_width() * 0.9) / real.x);
        let shown = real * scale;
        let (outer, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), shown.y + 16.0), Sense::hover());
        let frame = Rect::from_center_size(outer.center(), shown);
        ui.painter().rect_filled(
            frame.expand(2.0),
            CornerRadius::same(theme::corner(10)),
            app.palette.page,
        );
        ui.painter().rect_stroke(
            frame.expand(2.0),
            CornerRadius::same(theme::corner(10)),
            Stroke::new(1.0_f32, app.palette.line),
            StrokeKind::Outside,
        );
        let Some(track) = app
            .loaded
            .as_ref()
            .or(app.resolving.as_ref())
            .or(app.queue.current())
            .cloned()
        else {
            ui.painter().text(
                frame.center(),
                egui::Align2::CENTER_CENTER,
                "Play something to see it here",
                theme::regular(14.0),
                app.palette.faint,
            );
            return None;
        };
        let visible = frame.intersect(ui.clip_rect());
        if visible.width() <= 0.0 || visible.height() <= 0.0 {
            return None;
        }
        let id = Id::new("now-playing-preview");
        let real_rect = Rect::from_min_size(frame.min, real);
        // The layer is drawn at real size from the frame's corner and scaled about that corner.
        let transform = TSTransform::new(frame.min.to_vec2() * (1.0 - scale), scale);
        let clip = Rect::from_min_max(
            frame.min + (visible.min - frame.min) / scale,
            frame.min + (visible.max - frame.min) / scale,
        );
        let mut clicked = None;
        let area = egui::Area::new(id)
            .fixed_pos(real_rect.min)
            .default_size(real)
            .constrain(false)
            .order(egui::Order::Middle)
            .movable(false)
            .show(ui.ctx(), |ui| {
                ui.set_clip_rect(clip);
                ui.set_width(real.x);
                ui.set_min_size(real);
                let mut drawn = Vec::new();
                ui.allocate_ui_with_layout(real, Layout::top_down(Align::Min), |ui| {
                    ui.set_clip_rect(clip);
                    ui.add_space(20.0);
                    custom::now_playing(ui, app, &track, now, &mut Vec::new(), &mut drawn);
                });
                clicked = pickers(ui, app, &drawn, picked, "now-playing", 1.0 / scale);
            });
        ui.ctx()
            .set_transform_layer(area.response.layer_id, transform);
        clicked
    }

    fn lanes(ui: &mut Ui, app: &App, now: &Self, picked: &mut Option<usize>) -> Option<Self> {
        use NowPlayingZone::*;
        let mut out = None;
        let hidden: Vec<(usize, String)> = CustomNowPlaying::hidden(now)
            .into_iter()
            .map(|(i, b)| (i, b.block.label().to_string()))
            .collect();
        if let Some(index) = tray(ui, app, &hidden, picked, "np-tray") {
            out = Some(now.clone().hide(index));
        }
        ui.add_space(10.0);
        // Shaped like the screen: the Top across, three columns, the Bottom across.
        let mut place = |ui: &mut Ui, zone: NowPlayingZone, name: &str, width: f32, tall: f32| {
            let parts: Vec<(usize, String)> = now
                .placed_in(zone)
                .into_iter()
                .map(|(i, b)| (i, chip_name(b.block.label(), b.size)))
                .collect();
            if let Some(Drop::Moved { index, at }) = lane(ui, app, name, width, tall, &parts, picked, ("np-lane", zone as u8)) {
                out = Some(now.clone().move_to(index, zone, at));
            }
        };
        let full = ui.available_width();
        place(ui, Top, "Across the top", full, 56.0);
        ui.add_space(6.0);
        let gap = 10.0;
        let third = (full - gap * 2.0) / 3.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            place(ui, Left, "Left", third, 160.0);
            place(ui, Middle, "Middle", third, 160.0);
            place(ui, Right, "Right", third, 160.0);
        });
        ui.add_space(6.0);
        place(ui, Bottom, "Across the foot", full, 56.0);
        if ui
            .button("+ Space")
            .on_hover_text("A gap at the bottom of the Middle")
            .clicked()
        {
            out = Some(now.clone().add_block(NowPlayingBlock::Spacer, Middle));
        }
        out
    }
}
fn chip_name(name: &str, size: PartSize) -> String {
    if size == PartSize::Medium {
        name.to_string()
    } else {
        format!("{name}  ·  {}", size.label())
    }
}

enum Drop {
    Moved { index: usize, at: usize },
}

/// One part as a chip: click to pick it, drag to move it. While dragged it follows the pointer.
fn chip(
    ui: &mut Ui,
    app: &App,
    index: usize,
    name: &str,
    width: f32,
    picked: &mut Option<usize>,
) -> Rect {
    let palette = app.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click_and_drag());
    let dragged = response.dragged()
        || egui::DragAndDrop::payload::<Moving>(ui.ctx()).is_some_and(|m| m.0 == index);
    let lit = *picked == Some(index);
    let fill = if lit {
        palette.accent.gamma_multiply(0.25)
    } else if response.hovered() {
        palette.raised
    } else {
        palette.page
    };
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(theme::corner(8)),
        if dragged {
            fill.gamma_multiply(0.4)
        } else {
            fill
        },
    );
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::corner(8)),
        Stroke::new(1.0_f32, if lit { palette.accent } else { palette.line }),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.left_center() + vec2(10.0, 0.0),
        egui::Align2::LEFT_CENTER,
        "⠿",
        theme::regular(13.0),
        palette.faint,
    );
    ui.painter().text(
        rect.left_center() + vec2(26.0, 0.0),
        egui::Align2::LEFT_CENTER,
        name,
        theme::regular(13.5),
        palette.text,
    );
    let response = response.on_hover_cursor(egui::CursorIcon::Grab);
    if response.drag_started() {
        egui::DragAndDrop::set_payload(ui.ctx(), Moving(index));
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if let Some(pointer) = ui.ctx().pointer_interact_pos() {
            egui::Area::new(Id::new(("dragged-chip", index)))
                .order(egui::Order::Tooltip)
                .fixed_pos(pointer - vec2(20.0, 16.0))
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(palette.raised)
                        .stroke(Stroke::new(1.0_f32, palette.accent))
                        .corner_radius(theme::corner(8))
                        .inner_margin(egui::Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(name).color(palette.text)).extend(),
                            );
                        });
                });
        }
    }
    if response.clicked() {
        *picked = if lit { None } else { Some(index) };
    }
    rect
}

/// A lane of parts in their order, that parts can be dropped into anywhere.
#[allow(clippy::too_many_arguments)]
fn lane(
    ui: &mut Ui,
    app: &App,
    name: &str,
    width: f32,
    tall: f32,
    parts: &[(usize, String)],
    picked: &mut Option<usize>,
    salt: impl std::hash::Hash,
) -> Option<Drop> {
    let palette = app.palette;
    let moving = egui::DragAndDrop::payload::<Moving>(ui.ctx());
    let mut rects = Vec::new();
    let frame = egui::Frame::new()
        .fill(palette.card)
        .corner_radius(CornerRadius::same(theme::corner(12)))
        .inner_margin(10)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width - 20.0);
                ui.set_min_height(tall);
                ui.label(
                    RichText::new(name)
                        .font(theme::bold(13.0))
                        .color(palette.subtext),
                );
                ui.add_space(4.0);
                ui.push_id(&salt, |ui| {
                    for (index, label) in parts {
                        rects.push((*index, chip(ui, app, *index, label, width - 20.0, picked)));
                    }
                });
                if parts.is_empty() {
                    ui.label(
                        RichText::new("Drop parts here")
                            .font(theme::regular(12.0))
                            .color(palette.faint),
                    );
                }
            })
        });
    let zone = frame.response.rect;
    let pointer = ui.ctx().pointer_hover_pos()?;
    let moving = moving?;
    if !zone.contains(pointer) {
        return None;
    }
    // Where it would go: before the first part (other than itself) whose middle is below the pointer.
    let others: Vec<Rect> = rects
        .iter()
        .filter(|(i, _)| *i != moving.0)
        .map(|(_, r)| *r)
        .collect();
    let at = others.iter().filter(|r| r.center().y < pointer.y).count();
    let line_y = match others.get(at) {
        Some(r) => r.top() - 2.0,
        None => others
            .last()
            .map_or(zone.top() + 30.0, |r| r.bottom() + 2.0),
    };
    ui.painter().rect_stroke(
        zone,
        CornerRadius::same(theme::corner(12)),
        Stroke::new(1.5_f32, palette.accent),
        StrokeKind::Inside,
    );
    ui.painter().hline(
        zone.x_range().shrink(10.0),
        line_y,
        Stroke::new(2.0_f32, palette.accent),
    );
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ui.ctx());
        return Some(Drop::Moved {
            index: moving.0,
            at,
        });
    }
    None
}

/// The parts not shown: dropping a part here puts it away. Hidden parts drag out of it into a lane.
fn tray(
    ui: &mut Ui,
    app: &App,
    parts: &[(usize, String)],
    picked: &mut Option<usize>,
    salt: &str,
) -> Option<usize> {
    let palette = app.palette;
    let moving = egui::DragAndDrop::payload::<Moving>(ui.ctx());
    let frame = egui::Frame::new()
        .stroke(Stroke::new(1.0_f32, palette.line))
        .corner_radius(CornerRadius::same(theme::corner(12)))
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Not shown")
                    .font(theme::bold(13.0))
                    .color(palette.subtext),
            );
            ui.label(
                RichText::new(
                    "Drag a part here to hide it, or out of here into a lane to show it.",
                )
                .font(theme::regular(12.0))
                .color(palette.faint),
            );
            ui.add_space(4.0);
            ui.push_id(salt, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (index, label) in parts {
                        let width = ui.fonts(|f| {
                            f.layout_no_wrap(label.clone(), theme::regular(13.5), Color32::WHITE)
                                .size()
                                .x
                        }) + 40.0;
                        chip(ui, app, *index, label, width, picked);
                    }
                });
            });
        });
    let zone = frame.response.rect;
    let moving = moving?;
    let pointer = ui.ctx().pointer_hover_pos()?;
    if !zone.contains(pointer) || parts.iter().any(|(i, _)| *i == moving.0) {
        return None;
    }
    ui.painter().rect_stroke(
        zone,
        CornerRadius::same(theme::corner(12)),
        Stroke::new(1.5_f32, palette.accent),
        StrokeKind::Inside,
    );
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ui.ctx());
        if *picked == Some(moving.0) {
            *picked = None;
        }
        return Some(moving.0);
    }
    None
}
