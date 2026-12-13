//! The player bar and Now playing the listener built in the editor (see [`crate::editor`]), drawn in place of the
//! ones chosen under Player bar and Now playing while they are on. The editor's preview draws these same functions,
//! so what is seen there is the real thing; each part says where it was drawn, for the preview to pick it by.

use super::icons::{self, Icon};
use super::widgets::{self, RowPlace};
use super::{pages, player, volume, Action, App, Inputs, Page};
use crate::domain::{format_duration, Track};
use crate::editor::*;
use crate::mpv::Status;
use crate::queue::RepeatMode;
use crate::theme::{self, Palette};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke,
    UiBuilder, Vec2,
};

/// Where each part was drawn, by its place in the list.
pub type Drawn = Vec<(usize, Rect)>;

fn argb(c: u32) -> Color32 {
    Color32::from_rgba_unmultiplied((c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8)
}

/// A part's own colour; None for the theme's.
fn colour_of(app: &App, colour: PartColour, own: u32) -> Option<Color32> {
    let palette = app.palette;
    match colour {
        PartColour::Theme => None,
        PartColour::Accent => Some(palette.accent),
        PartColour::Muted => Some(palette.faint),
        PartColour::Cover => Some(app.artwork_colour().unwrap_or(palette.accent)),
        PartColour::Custom => Some(argb(own)),
    }
}

/// The palette with `colour` for its writing and its accent: what a coloured part draws with.
fn tinted(mut palette: Palette, colour: Option<Color32>) -> Palette {
    if let Some(c) = colour {
        palette.text = c;
        palette.subtext = c;
        palette.accent = c;
    }
    palette
}

fn shown_track(app: &App) -> Option<&Track> {
    app.loaded
        .as_ref()
        .or(app.resolving.as_ref())
        .or(app.queue.current())
}

/// Where in the song, and how long it is; nothing to count towards on a station.
fn position(app: &App) -> (i64, i64) {
    let state = app.engine.state();
    let track = shown_track(app);
    let duration = if track.is_some_and(|t| t.provider.is_radio()) {
        0
    } else if state.duration_ms > 0 {
        state.duration_ms
    } else {
        track.and_then(|t| t.duration_ms).unwrap_or(0)
    };
    (
        if app.loaded.is_some() {
            state.position_ms
        } else {
            0
        },
        duration,
    )
}

fn playing(app: &App) -> bool {
    app.engine.state().status == Status::Playing
}

/// The cover in `rect`, cut to `shape`, turning while the song plays when `spin`.
fn cover(ui: &egui::Ui, app: &App, rect: Rect, shape: CoverShape, spin: bool, rounded: f32) {
    let url = shown_track(app).and_then(|t| t.artwork_url.as_deref());
    let radius = match shape {
        CoverShape::Rounded => rounded,
        CoverShape::Square => 0.0,
        CoverShape::Circle => rect.width() / 2.0,
    }
    .min(255.0) as u8;
    let turning = spin && playing(app) && app.settings.looks.animations;
    match (spin, url) {
        (true, Some(url)) => {
            // Twenty seconds a turn, held where it was when the music stops.
            let id = ui.id().with(("spin", rect.min.x as i32, rect.min.y as i32));
            let mut angle: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
            if turning {
                angle = (angle + ui.input(|i| i.stable_dt).min(0.1) * std::f32::consts::TAU / 20.0)
                    % std::f32::consts::TAU;
                ui.ctx().request_repaint();
            }
            ui.data_mut(|d| d.insert_temp(id, angle));
            egui::Image::new(url.to_string())
                .show_loading_spinner(false)
                .corner_radius(radius)
                .rotate(angle, Vec2::splat(0.5))
                .paint_at(ui, rect);
        }
        _ => widgets::paint_artwork_exact(ui, &app.palette, url, rect, radius),
    }
}

// ---------------------------------------------------------------------------------------------------------
// The player bar

/// The bar of one's own, as a panel along the window's foot or top.
pub fn player_bar(app: &App, ctx: &egui::Context, inputs: &mut Inputs, actions: &mut Vec<Action>) {
    let layout = &app.settings.looks.custom_player_bar;
    let top = app.settings.looks.player_bar_position == crate::looks::PlayerBarPosition::Top;
    let (side, ends) = if layout.floating {
        (layout.margin as i8, (layout.margin / 2) as i8)
    } else {
        (0, 0)
    };
    let frame = egui::Frame::new().outer_margin(egui::Margin {
        left: side,
        right: side,
        top: ends,
        bottom: ends,
    });
    let panel = if top {
        egui::TopBottomPanel::top("player")
    } else {
        egui::TopBottomPanel::bottom("player")
    };
    panel
        .exact_height(layout.height as f32 + ends as f32 * 2.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(frame)
        .show(ctx, |ui| {
            let card = ui.max_rect();
            bar(ui, app, card, layout, inputs, actions, &mut Vec::new());
        });
}

/// What a part takes across, or None for one that takes what is left.
fn part_width(ui: &egui::Ui, app: &App, item: &BarItem, height: f32) -> Option<f32> {
    let s = item.size.scale();
    Some(match item.element {
        BarElement::Cover => (height * 0.7 * s).min(height - 8.0),
        BarElement::Title => return None,
        BarElement::Play if item.play == PlayStyle::Apart => (32.0 * s).min(height - 4.0) * 2.0,
        BarElement::Play => (height * 0.62 * s).min(height - 6.0),
        BarElement::Time => {
            let (at, length) = position(app);
            let text = time_text(item.time, at, length);
            ui.fonts(|f| {
                f.layout_no_wrap(text, theme::regular(12.0 * s), Color32::WHITE)
                    .size()
                    .x
            }) + 4.0
        }
        BarElement::Volume => {
            if app.settings.looks.volume.opens == crate::morelooks::VolumeOpens::Inline {
                34.0 * s + 96.0
            } else {
                34.0 * s
            }
        }
        BarElement::Visualiser => 64.0 * s,
        BarElement::Speed => 44.0,
        BarElement::Sleep => 34.0 * s + if app.sleep.is_some() { 40.0 } else { 0.0 },
        BarElement::Spacer => return spacer_width(item.size),
        BarElement::Seek => return seek_width(item.size),
        BarElement::Clock => 52.0 * s,
        BarElement::Back10 | BarElement::Forward10 => 40.0 * s,
        BarElement::Divider => 13.0,
        BarElement::Home => 104.0,
        _ => 34.0 * s,
    })
}

fn time_text(shown: TimeShown, at: i64, length: i64) -> String {
    match shown {
        TimeShown::Both => player::elapsed_over_total(at, length, false, "–:––"),
        TimeShown::Elapsed => format_duration(at),
        TimeShown::Remaining if length > 0 => format!("-{}", format_duration((length - at).max(0))),
        TimeShown::Remaining => "–:––".into(),
    }
}

/// The bar in `card`: its background, how far into the song, and each part shown, in its place.
pub fn bar(
    ui: &mut egui::Ui,
    app: &App,
    card: Rect,
    layout: &CustomPlayerBar,
    inputs: &mut Inputs,
    actions: &mut Vec<Action>,
    drawn: &mut Drawn,
) {
    let palette = app.palette;
    // Narrower than the window, as the Island is: in its middle.
    let card = match layout.width {
        Some(w) if (w as f32) < card.width() => Rect::from_center_size(card.center(), vec2(w as f32, card.height())),
        _ => card,
    };
    let radius = layout.corner.clamp(0, 32) as u8;
    let corners = CornerRadius::same(radius);
    let painter = ui.painter().clone();
    let glass = app.settings.looks.surface == crate::looks::SurfaceStyle::Glass;
    match layout.background {
        BarBackground::Theme => {
            let fill = if glass {
                palette.panel.gamma_multiply(0.42)
            } else {
                palette.panel.gamma_multiply(app.panel_opacity())
            };
            painter.rect_filled(card, corners, fill);
            if layout.floating || radius > 0 {
                painter.rect_stroke(
                    card,
                    corners,
                    Stroke::new(1.0_f32, palette.line.gamma_multiply(0.6)),
                    egui::StrokeKind::Inside,
                );
            } else {
                painter.hline(
                    card.x_range(),
                    card.top(),
                    Stroke::new(1.0_f32, palette.line.gamma_multiply(0.6)),
                );
            }
            if glass {
                player::glass_sheen(&painter, card, radius);
            }
        }
        BarBackground::CoverColour => {
            let colour = app.artwork_colour().unwrap_or(palette.accent);
            painter.rect_filled(card, corners, theme::mix(palette.page, colour, 0.55));
        }
        BarBackground::BlurredCover => match shown_track(app).and_then(|t| t.artwork_url.clone()) {
            // The middle of the cover, stretched across and dimmed well under the writing.
            Some(url) => {
                let tall = (card.height() / card.width()).clamp(0.05, 1.0);
                soft_cover(
                    ui,
                    egui::Image::new(url).corner_radius(radius),
                    card,
                    Rect::from_center_size(pos2(0.5, 0.5), vec2(1.0, tall)),
                    0.04,
                );

                painter.rect_filled(card, corners, palette.page.gamma_multiply(0.62));
            }
            None => {
                painter.rect_filled(card, corners, palette.panel);
            }
        },
        BarBackground::Clear => {}
        BarBackground::Custom => {
            painter.rect_filled(card, corners, argb(layout.background_argb));
        }
        BarBackground::CoverFade => {
            // The panel, with the cover's colour strong at the left and fading out across it, as Spotlight has it.
            painter.rect_filled(card, corners, palette.panel);
            let colour = app.artwork_colour().unwrap_or(palette.accent);
            theme::gradient(&painter.with_clip_rect(card.shrink(radius as f32 * 0.3)), card, colour.gamma_multiply(0.4), colour.gamma_multiply(0.06), true);
        }
    }
    let (at, length) = position(app);
    let fraction = if length > 0 {
        (at as f32 / length as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    match layout.progress {
        BarProgress::Fill if fraction > 0.0 => {
            let played = Rect::from_min_max(
                card.min,
                pos2(card.left() + card.width() * fraction, card.bottom()),
            );
            // Round on the left with the bar; round on the right too only once it reaches the bar's own corner.
            let end = if card.right() - played.right() < radius as f32 {
                radius
            } else {
                0
            };
            painter.rect_filled(
                played,
                CornerRadius {
                    nw: radius,
                    sw: radius,
                    ne: end,
                    se: end,
                },
                palette.accent.gamma_multiply(0.24),
            );
        }
        BarProgress::Top | BarProgress::Bottom => {
            let thick = layout.thickness.unwrap_or(3) as f32;
            let inset = radius as f32 * 0.6;
            let y = if layout.progress == BarProgress::Top {
                card.top()
            } else {
                card.bottom() - thick
            };
            let line = Rect::from_min_max(
                pos2(card.left() + inset, y),
                pos2(card.right() - inset, y + thick),
            );
            let hit = ui.interact(
                line.expand2(vec2(0.0, 4.0)),
                ui.id().with("custom-seek"),
                Sense::click(),
            );
            let line = if hit.hovered() {
                line.expand2(vec2(0.0, 1.0))
            } else {
                line
            };
            painter.rect_filled(line, CornerRadius::same((thick / 2.0) as u8), palette.line);
            painter.rect_filled(
                Rect::from_min_max(
                    line.min,
                    pos2(line.left() + line.width() * fraction, line.bottom()),
                ),
                CornerRadius::same((thick / 2.0) as u8),
                palette.accent,
            );
            if let (true, true, Some(pointer)) =
                (hit.clicked(), length > 0, hit.interact_pointer_pos())
            {
                let to = ((pointer.x - line.left()) / line.width()).clamp(0.0, 1.0);
                actions.push(Action::Seek((to as f64 * length as f64) as i64));
            }
        }
        _ => {}
    }
    parts(ui, app, card, layout, inputs, actions, drawn);
}

/// One place's parts, row by row: each part with its row and the width it wants (None: what is left).
type Rows = Vec<(usize, Vec<(usize, BarItem, Option<f32>)>)>;

/// Each zone's parts: the left from the left edge, the right from the right edge, the middle in the middle; a title or
/// a space that fills takes what its zone has left, and a cover too big for what is left grows smaller, never squashed.
/// A place with parts on more than one row stacks its rows, each a share of the bar's height; parts on a panel get one
/// behind them, shared with their neighbours on one.
fn parts(
    ui: &mut egui::Ui,
    app: &App,
    card: Rect,
    layout: &CustomPlayerBar,
    inputs: &mut Inputs,
    actions: &mut Vec<Action>,
    drawn: &mut Drawn,
) {
    let height = card.height();
    let inner = card.shrink2(vec2(layout.padding.map_or(16.0, |p| p as f32), 0.0));
    let gap = 6.0 + layout.spacing as f32;
    let row_height = |zone: BarZone| height / layout.lines(zone).len().max(1) as f32;
    let measure = |zone: BarZone| -> Rows {
        let tall = row_height(zone);
        layout
            .lines(zone)
            .into_iter()
            .map(|line| {
                let parts = layout
                    .placed_on(zone, line)
                    .into_iter()
                    .map(|(i, item)| (i, item.clone(), part_width(ui, app, item, tall)))
                    .collect();
                (line, parts)
            })
            .collect()
    };
    let (start, centre, end) = (
        measure(BarZone::Start),
        measure(BarZone::Centre),
        measure(BarZone::End),
    );
    let fixed_row = |row: &[(usize, BarItem, Option<f32>)]| {
        row.iter().map(|p| p.2.unwrap_or(0.0)).sum::<f32>() + gap * row.len().saturating_sub(1) as f32
    };
    // A place is as wide as its widest row, and fills if any row of it does.
    let fixed = |zone: &Rows| zone.iter().map(|(_, r)| fixed_row(r)).fold(0.0, f32::max);
    let flexible = |zone: &Rows| {
        zone.iter()
            .map(|(_, r)| r.iter().filter(|p| p.2.is_none()).count())
            .max()
            .unwrap_or(0)
    };
    let centre_width = if centre.is_empty() {
        0.0
    } else {
        (fixed(&centre) + flexible(&centre) as f32 * 220.0).min(inner.width() * 0.6)
    };
    let centre_rect = Rect::from_center_size(
        pos2(inner.center().x, inner.center().y),
        vec2(centre_width, height),
    );
    let end_width = if end.is_empty() { 0.0 } else { fixed(&end) };
    let (left_limit, right_limit) = match (
        centre.is_empty(),
        flexible(&start) > 0 && flexible(&end) > 0,
    ) {
        // Something filling on both sides and nothing between: half the bar each.
        (true, true) => (inner.center().x - gap / 2.0, inner.center().x + gap / 2.0),
        (true, false) if flexible(&end) > 0 => (
            inner.left() + fixed(&start),
            inner.left() + fixed(&start) + gap,
        ),
        (true, false) => (inner.right() - end_width - gap, inner.right() - end_width),
        (false, _) => (centre_rect.left() - gap, centre_rect.right() + gap),
    };
    let lay = |row: &[(usize, BarItem, Option<f32>)], room: f32| -> Vec<(usize, BarItem, f32)> {
        let spare = room - fixed_row(row);
        let flex = row.iter().filter(|p| p.2.is_none()).count();
        let share = if flex > 0 {
            (spare / flex as f32).max(0.0)
        } else {
            0.0
        };
        // Short of room with nothing to give it up: the cover gives up what is wanted, down to a sliver.
        let short = (-spare).max(0.0);
        row.iter()
            .map(|(i, item, w)| {
                let w = match (w, item.element) {
                    (None, _) => share,
                    (Some(w), BarElement::Cover) => (w - short).max(16.0),
                    (Some(w), _) => *w,
                };
                (*i, item.clone(), w)
            })
            .collect()
    };
    let ink = app.palette.text;
    let mut place = |zone: BarZone, rows: &Rows, room: f32, from: &dyn Fn(f32) -> f32| {
        let tall = row_height(zone);
        let mut laid: Vec<(usize, BarItem, Rect)> = Vec::new();
        for (k, (_, row)) in rows.iter().enumerate() {
            let row = lay(row, room);
            let used = row.iter().map(|p| p.2).sum::<f32>() + gap * row.len().saturating_sub(1) as f32;
            let mut x = from(used);
            let y = card.top() + tall * k as f32;
            for (index, item, w) in row {
                laid.push((index, item, Rect::from_min_size(pos2(x, y), vec2(w, tall))));
                x += w + gap;
            }
        }
        // The panels first, under the parts: the whole place when every part of it is on one, else each run.
        let panel = |rect: Rect| {
            let rect = rect.expand2(vec2(4.0, 0.0)).shrink2(vec2(0.0, 4.0));
            ui.painter().rect_filled(rect, CornerRadius::same(10), ink.gamma_multiply(0.08));
            ui.painter().rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0_f32, ink.gamma_multiply(0.14)), egui::StrokeKind::Inside);
        };
        if !laid.is_empty() && laid.iter().all(|p| p.1.panel) {
            panel(laid.iter().fold(laid[0].2, |a, p| a.union(p.2)));
        } else {
            let mut run: Option<Rect> = None;
            for (n, (_, item, rect)) in laid.iter().enumerate() {
                let joined = n > 0 && laid[n - 1].1.panel && laid[n - 1].1.line == item.line;
                match (item.panel, joined, run) {
                    (true, true, Some(r)) => run = Some(r.union(*rect)),
                    (true, _, r) => {
                        if let Some(r) = r {
                            panel(r);
                        }
                        run = Some(*rect);
                    }
                    (false, _, Some(r)) => {
                        panel(r);
                        run = None;
                    }
                    _ => {}
                }
            }
            if let Some(r) = run {
                panel(r);
            }
        }
        for (index, item, rect) in laid {
            part(ui, app, rect, &item, layout, inputs, actions);
            drawn.push((index, rect));
        }
    };
    place(BarZone::Start, &start, (left_limit - inner.left()).max(0.0), &|_| inner.left());
    place(BarZone::Centre, &centre, centre_width, &|used| inner.center().x - used / 2.0);
    place(BarZone::End, &end, (inner.right() - right_limit).max(0.0), &|used| inner.right() - used);
}
/// One part in `rect`, the bar's whole height.
fn part(
    ui: &mut egui::Ui,
    app: &App,
    rect: Rect,
    item: &BarItem,
    layout: &CustomPlayerBar,
    inputs: &mut Inputs,
    actions: &mut Vec<Action>,
) {
    let s = item.size.scale();
    let colour = colour_of(app, item.colour, item.argb);
    let palette = tinted(app.palette, colour);
    let button = (32.0 * s).min(rect.height() - 4.0);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 0.0;
    let row = &mut row;
    let track = shown_track(app).cloned();
    match item.element {
        BarElement::Cover => {
            let side = rect.width().min(rect.height() - 8.0);
            let at = Rect::from_center_size(rect.center(), Vec2::splat(side));
            cover(row, app, at, item.cover, item.spin, 8.0);
            if row
                .interact(at, row.id().with("cover"), Sense::click())
                .on_hover_text("Now playing")
                .clicked()
            {
                actions.push(Action::Open(Page::NowPlaying));
            }
        }
        BarElement::Title => {
            let Some(track) = track else {
                row.label(RichText::new("Nothing playing").color(palette.faint));
                return;
            };
            let title_colour = colour.unwrap_or(palette.text);
            let size = 14.0 * s;
            match item.title {
                TitleLines::Scrolling => {
                    // The title and artist on one line, going by when wider than the room for it.
                    let text = format!("{}  ·  {}", track.title, track.artist_line());
                    let galley =
                        row.fonts(|f| f.layout_no_wrap(text, theme::bold(size), title_colour));
                    let painter = row.painter_at(rect);
                    let y = rect.center().y - galley.size().y / 2.0;
                    if galley.size().x <= rect.width() {
                        painter.galley(pos2(rect.left(), y), galley, title_colour);
                    } else {
                        let loop_width = galley.size().x + 48.0;
                        let moved = if app.settings.looks.animations {
                            (row.input(|i| i.time) as f32 * 30.0) % loop_width
                        } else {
                            0.0
                        };
                        painter.galley(pos2(rect.left() - moved, y), galley.clone(), title_colour);
                        painter.galley(
                            pos2(rect.left() - moved + loop_width, y),
                            galley,
                            title_colour,
                        );
                        row.ctx().request_repaint();
                    }
                }
                TitleLines::Both if !layout.two_line_title(item) => {
                    // Too low a bar for two lines: the artist after the title on one, so neither is cut in half.
                    let mut job = egui::text::LayoutJob::default();
                    job.append(&track.title, 0.0, egui::TextFormat::simple(theme::bold(size - 1.0), title_colour));
                    job.append(
                        &format!("  ·  {}", track.artist_line()),
                        0.0,
                        egui::TextFormat::simple(theme::regular(size - 1.0), colour.map_or(app.palette.subtext, |c| c.gamma_multiply(0.8))),
                    );
                    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
                    let galley = row.fonts(|f| f.layout_job(job));
                    row.painter_at(rect).galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, title_colour);
                }
                lines => {
                    row.allocate_ui_with_layout(
                        rect.size(),
                        Layout::top_down(Align::Min).with_main_align(Align::Center),
                        |ui| {
                            ui.set_width(rect.width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&track.title)
                                        .font(theme::bold(size))
                                        .color(title_colour),
                                )
                                .truncate(),
                            );
                            if lines == TitleLines::Both {
                                let artist =
                                    colour.map_or(app.palette.subtext, |c| c.gamma_multiply(0.8));
                                widgets::artist_label(
                                    ui,
                                    egui::Label::new(
                                        RichText::new(track.artist_line())
                                            .font(theme::regular(size - 2.0))
                                            .color(artist),
                                    )
                                    .truncate(),
                                    &track,
                                    actions,
                                );
                            }
                        },
                    );
                }
            }
        }
        BarElement::Like => {
            if let Some(track) = track.filter(|t| !t.provider.is_radio()) {
                let liked = app.library.is_liked(&track);
                if icons::icon_button(
                    row,
                    &palette,
                    if liked {
                        Icon::HeartFilled
                    } else {
                        Icon::Heart
                    },
                    button,
                    liked,
                    if liked {
                        "Remove from Liked songs"
                    } else {
                        "Add to Liked songs"
                    },
                )
                .clicked()
                {
                    actions.push(Action::ToggleLike(track));
                }
            }
        }
        BarElement::Shuffle => {
            if icons::icon_button(
                row,
                &palette,
                Icon::Shuffle,
                button,
                app.queue.shuffle,
                "Shuffle (Ctrl+S)",
            )
            .clicked()
            {
                actions.push(Action::ToggleShuffle);
            }
        }
        BarElement::Previous => {
            if icons::icon_button(
                row,
                &palette,
                Icon::Previous,
                button,
                false,
                "Previous (Ctrl+←)",
            )
            .clicked()
            {
                actions.push(Action::Previous);
            }
        }
        BarElement::Next => {
            if icons::icon_button(row, &palette, Icon::Next, button, false, "Next (Ctrl+→)")
                .clicked()
            {
                actions.push(Action::Next);
            }
        }
        BarElement::Repeat => {
            let (icon, hint) = player::repeat_icon(app);
            if icons::icon_button(
                row,
                &palette,
                icon,
                button,
                app.queue.repeat != RepeatMode::Off,
                hint,
            )
            .clicked()
            {
                actions.push(Action::CycleRepeat);
            }
        }
        BarElement::Play if item.play == PlayStyle::Apart => {
            // Two buttons, as the Toolbar has them: play lit while playing, pause lit while paused.
            let status = app.engine.state().status;
            if icons::icon_button(row, &palette, Icon::Play, button, status == Status::Playing, "Play (Space)").clicked() && status != Status::Playing {
                actions.push(Action::TogglePlay);
            }
            if icons::icon_button(row, &palette, Icon::Pause, button, status == Status::Paused, "Pause (Space)").clicked() && status == Status::Playing {
                actions.push(Action::TogglePlay);
            }
        }
        BarElement::Play => play(row, app, rect.width(), item.play, colour, actions),
        BarElement::Home => {
            // The Taskbar's start button: opens Now playing.
            let start = Rect::from_center_size(rect.center(), vec2(rect.width(), (rect.height() - 10.0).clamp(24.0, 40.0)));
            let response = row.interact(start, row.id().with("start"), Sense::click());
            let fill = if response.hovered() { theme::mix(app.palette.accent, Color32::WHITE, 0.15) } else { app.palette.accent };
            row.painter().rect_filled(start, theme::corner(8), fill);
            row.painter().text(start.center() + vec2(10.0, 0.0), Align2::CENTER_CENTER, "start", theme::bold(15.0), app.palette.on_accent);
            player::start_mark(row, start);
            if response.on_hover_text("Now playing").clicked() {
                actions.push(Action::Open(Page::NowPlaying));
            }
        }
        BarElement::Time => {
            let (at, length) = position(app);
            row.painter().text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                time_text(item.time, at, length),
                theme::regular(12.0 * s),
                colour.unwrap_or(app.palette.faint),
            );
        }
        BarElement::Volume => volume::control(row, app, 90.0, actions, |ui, icon, _, hint| {
            icons::icon_button(ui, &palette, icon, button, false, hint)
        }),
        BarElement::Lyrics => {
            if icons::icon_button(
                row,
                &palette,
                Icon::Lyrics,
                button,
                app.settings.lyrics_open,
                "Lyrics (Ctrl+L)",
            )
            .clicked()
            {
                actions.push(Action::ToggleLyrics);
            }
        }
        BarElement::Queue => {
            if icons::icon_button(
                row,
                &palette,
                Icon::Queue,
                button,
                app.page == Page::Queue,
                "Queue",
            )
            .clicked()
            {
                actions.push(if app.page == Page::Queue {
                    Action::Back
                } else {
                    Action::Open(Page::Queue)
                });
            }
        }
        BarElement::Devices => {
            if icons::icon_button(
                row,
                &palette,
                Icon::Connect,
                button,
                app.page == Page::Connect,
                "Devices and Connect",
            )
            .clicked()
            {
                actions.push(Action::Open(Page::Connect));
            }
        }
        BarElement::Visualiser => {
            let area = Rect::from_center_size(
                rect.center(),
                vec2(rect.width(), (rect.height() * 0.5).min(28.0 * s)),
            );
            mini_visualiser(row, app, area, colour.unwrap_or(app.palette.accent));
        }
        BarElement::Speed => player::speed_button(row, app, actions),
        BarElement::Sleep => player::sleep_button(row, app, actions),
        BarElement::Spacer => {}
        BarElement::Seek => {
            let (at, length) = position(app);
            let times = player::elapsed_over_total(at, length, shown_track(app).is_some_and(|t| t.provider.is_radio()), "–:––");
            if item.times_after {
                // The seek bar's size is how much room it takes, not how big its writing is.
                let font = theme::regular(12.0);
                let ink = colour.unwrap_or(app.palette.subtext);
                let wide = row.fonts(|f| f.layout_no_wrap(times.clone(), font.clone(), ink).size().x) + 10.0;
                row.painter_at(rect).text(rect.right_center(), Align2::RIGHT_CENTER, times, font, ink);
                let bar = Rect::from_min_max(pos2(rect.left(), rect.center().y - 8.0), pos2(rect.right() - wide, rect.center().y + 8.0));
                if bar.width() > 20.0 {
                    // The seek bar writes a time at each end; clipped to the bar, only the joined ones after it show.
                    let mut inside = row.new_child(UiBuilder::new().max_rect(bar));
                    inside.set_clip_rect(bar.expand2(vec2(2.0, 8.0)).intersect(row.clip_rect()));
                    player::seek_bar_in(&mut inside, app, palette, bar, at, length, inputs, actions);
                }
            } else {
                // One time at each end, written by the seek bar itself.
                let bar = Rect::from_min_max(pos2(rect.left() + 42.0, rect.center().y - 8.0), pos2(rect.right() - 42.0, rect.center().y + 8.0));
                if bar.width() > 20.0 {
                    player::seek_bar_in(row, app, palette, bar, at, length, inputs, actions);
                }
            }
        }
        BarElement::Stop => {
            if icons::icon_button(row, &palette, Icon::Stop, button, false, "Stop").clicked() {
                actions.push(Action::Stop);
            }
        }
        BarElement::Add => {
            let add = icons::icon_button(row, &palette, Icon::Plus, button, false, "Add to a playlist");
            egui::Popup::menu(&add).show(|ui| {
                ui.set_min_width(180.0);
                let Some(track) = track.clone() else {
                    ui.label("Nothing playing");
                    return;
                };
                if ui.button("New playlist").clicked() {
                    actions.push(Action::AddToNewPlaylist(track.clone()));
                    ui.close();
                }
                for playlist in app.library.playlists.iter().filter(|p| p.smart.is_none()) {
                    if ui.button(&playlist.title).clicked() {
                        actions.push(Action::AddToPlaylist { id: playlist.id.clone(), track: track.clone() });
                        ui.close();
                    }
                }
            });
        }
        BarElement::Menu => {
            if let Some(track) = &track {
                song_menu(row, app, track, &palette, button, actions);
            }
        }
        BarElement::Clock => {
            use chrono::Timelike;
            let now = chrono::Local::now();
            row.painter().text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                now.format("%H:%M").to_string(),
                theme::regular(12.0 * s),
                colour.unwrap_or(app.palette.faint),
            );
            row.ctx().request_repaint_after(std::time::Duration::from_secs(60 - now.second() as u64));
        }
        BarElement::Back10 | BarElement::Forward10 => {
            let back = item.element == BarElement::Back10;
            let (at, length) = position(app);
            let label = if back { "−10" } else { "+10" };
            let hint = if back { "Back 10 seconds" } else { "Forward 10 seconds" };
            let clicked = row
                .add_sized(
                    vec2(rect.width(), button),
                    egui::Button::new(RichText::new(label).font(theme::bold(12.5 * s)).color(colour.unwrap_or(app.palette.text))).frame(false),
                )
                .on_hover_text(hint)
                .clicked();
            if clicked && length > 0 {
                let jump = JUMP_MS as i64;
                actions.push(Action::Seek(if back { (at - jump).max(0) } else { (at + jump).min(length) }));
            }
        }
        BarElement::Divider => {
            let x = rect.center().x;
            row.painter().vline(
                x,
                (rect.center().y - rect.height() * 0.28)..=(rect.center().y + rect.height() * 0.28),
                Stroke::new(1.0_f32, colour.unwrap_or(app.palette.line)),
            );
        }
    }
    let _ = (layout, inputs);
}

/// The play button as chosen: the app's own, just its icon, or a filled circle in the part's colour.
fn play(
    ui: &mut egui::Ui,
    app: &App,
    size: f32,
    style: PlayStyle,
    colour: Option<Color32>,
    actions: &mut Vec<Action>,
) {
    let playing = playing(app);
    match style {
        PlayStyle::Standard if colour.is_none() => player::play_button(ui, app, size, actions),
        PlayStyle::Icon => {
            let palette = tinted(app.palette, colour.or(Some(app.palette.text)));
            if icons::icon_button(
                ui,
                &palette,
                if playing { Icon::Pause } else { Icon::Play },
                size,
                false,
                "Play or pause (Space)",
            )
            .clicked()
            {
                actions.push(Action::TogglePlay);
            }
        }
        _ => {
            let fill = colour.unwrap_or(app.palette.accent);
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
            let fill = if response.hovered() {
                theme::mix(fill, Color32::WHITE, 0.15)
            } else {
                fill
            };
            ui.painter().circle_filled(rect.center(), size / 2.0, fill);
            let ink = if fill.r() as u32 * 299 + fill.g() as u32 * 587 + fill.b() as u32 * 114
                > 140_000
            {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            icons::paint(
                ui.painter(),
                Rect::from_center_size(rect.center(), Vec2::splat(size * 0.42)),
                if playing { Icon::Pause } else { Icon::Play },
                ink,
            );
            if response.on_hover_text("Play or pause (Space)").clicked() {
                actions.push(Action::TogglePlay);
            }
        }
    }
}

/// A few bars rising and falling with the sound, small enough for the bar.
fn mini_visualiser(ui: &egui::Ui, app: &App, area: Rect, colour: Color32) {
    let bands = app
        .engine
        .state()
        .analysis
        .map(|a| a.bands)
        .unwrap_or_default();
    let count = 8;
    let pitch = area.width() / count as f32;
    for i in 0..count {
        let level = if bands.is_empty() {
            0.08
        } else {
            bands[i * bands.len() / count].clamp(0.05, 1.0)
        };
        let tall = area.height() * level;
        let x = area.left() + i as f32 * pitch + pitch * 0.2;
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(x, area.bottom() - tall),
                pos2(x + pitch * 0.6, area.bottom()),
            ),
            CornerRadius::same(2),
            colour,
        );
    }
    if playing(app) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }
}

// ---------------------------------------------------------------------------------------------------------
// Now playing

/// Now playing as the listener built it: a column of blocks, top to bottom, on the background chosen.
pub fn now_playing(
    ui: &mut egui::Ui,
    app: &App,
    track: &Track,
    layout: &CustomNowPlaying,
    actions: &mut Vec<Action>,
    drawn: &mut Drawn,
) {
    let palette = app.palette;
    let area = ui.clip_rect();
    match layout.background {
        NowPlayingBackground::AsSet => pages::now_playing_backdrop(ui, app, track),
        NowPlayingBackground::BlurredCover => {
            if let Some(url) = &track.artwork_url {
                let wide = area.expand2(vec2(28.0, 20.0));
                let side = wide.width().max(wide.height());
                soft_cover(
                    ui,
                    egui::Image::new(url.to_string()),
                    Rect::from_center_size(wide.center(), Vec2::splat(side)),
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    0.04,
                );
                ui.painter_at(wide).rect_filled(
                    wide,
                    0,
                    palette
                        .page
                        .gamma_multiply(if palette.light { 0.8 } else { 0.74 }),
                );
            }
        }
        NowPlayingBackground::CoverGradient => {
            let colour = app.artwork_colour().unwrap_or(palette.accent);
            let wide = area.expand2(vec2(28.0, 20.0));
            let painter = ui.painter_at(wide);
            widgets::radial(
                &painter,
                wide.left_top() + vec2(wide.width() * 0.5, wide.height() * 0.15),
                vec2(wide.width() * 0.9, wide.height() * 0.8),
                colour,
                0.45,
            );
        }
        NowPlayingBackground::Plain => {}
        NowPlayingBackground::Cover => {
            // The cover filling the screen, darkened towards the foot where the writing sits.
            if let Some(url) = &track.artwork_url {
                let wide = area.expand2(vec2(28.0, 20.0));
                let side = wide.width().max(wide.height());
                let painter = ui.painter_at(wide);
                egui::Image::new(url.to_string())
                    .show_loading_spinner(false)
                    .paint_at(ui, Rect::from_center_size(wide.center(), Vec2::splat(side)));
                theme::gradient(&painter, wide, Color32::from_black_alpha(40), Color32::from_black_alpha(215), false);
            }
        }
        NowPlayingBackground::Custom => {
            let wide = area.expand2(vec2(28.0, 20.0));
            ui.painter_at(wide)
                .rect_filled(wide, 0, argb(layout.background_argb));
        }
    }
    let width = ui.available_width();
    let pad = layout.padding.map_or(24.0, |p| p as f32);
    let column = (width - pad * 2.0).min(layout.max_width as f32).max(160.0);
    let left = ui.cursor().left() + (width - column) / 2.0;
    let top = ui.cursor().top();
    let room = (area.bottom() - top - 12.0).max(240.0);
    // A space that fills takes what the others left last time they were drawn.
    let fixed_id = ui.id().with("custom-now-playing-fixed");
    let last_fixed: f32 = ui.data(|d| d.get_temp(fixed_id)).unwrap_or(room);
    let middle_only = layout.all_in_middle();
    let fillers = layout
        .placed()
        .iter()
        .filter(|(_, b)| b.block == NowPlayingBlock::Spacer && spacer_height(b.size).is_none())
        .count();
    // shortcut: a space that fills only fills when everything is in the Middle; in places it is its smallest.
    let fill = if fillers > 0 && middle_only {
        ((room - last_fixed) / fillers as f32).max(0.0)
    } else {
        0.0
    };
    // Up and down, when nothing fills: the room the blocks left last time, above them or split either side.
    let lowered = match (fill > 0.0, layout.vertical) {
        (false, Some(VerticalPlace::Middle)) => ((room - last_fixed) / 2.0).max(0.0),
        (false, Some(VerticalPlace::Bottom)) => (room - last_fixed).max(0.0),
        _ => 0.0,
    };
    let start = top + lowered;
    let mut stacked = Stacked { ui, app, track, layout, fill, actions, drawn };
    let (y, fixed) = if middle_only {
        stacked.stack(NowPlayingZone::Middle, left, column, start)
    } else {
        // The Top across, the columns in use side by side, the Bottom across: each place its own stack of blocks.
        let (mut y, mut fixed) = stacked.stack(NowPlayingZone::Top, left, column, start);
        let columns = layout.columns();
        let gaps = 28.0 * columns.len().saturating_sub(1) as f32;
        let (mut x, mut lowest, mut tallest) = (left, y, 0.0_f32);
        for (zone, share) in columns {
            let w = ((column - gaps) * share).max(120.0);
            let (bottom, used) = stacked.stack(zone, x, w, y);
            lowest = lowest.max(bottom);
            tallest = tallest.max(used);
            x += w + 28.0;
        }
        y = lowest;
        fixed += tallest;
        let (bottom, used) = stacked.stack(NowPlayingZone::Bottom, left, column, y);
        (bottom, fixed + used)
    };
    let ui = stacked.ui;
    ui.data_mut(|d| d.insert_temp(fixed_id, fixed));
    ui.allocate_rect(
        Rect::from_min_max(
            pos2(ui.cursor().left(), top),
            pos2(ui.cursor().left() + width, y.max(top + 1.0)),
        ),
        Sense::hover(),
    );
}

/// What drawing a place's blocks needs, kept together so each place is drawn the same way.
struct Stacked<'a, 'b> {
    ui: &'a mut egui::Ui,
    app: &'a App,
    track: &'a Track,
    layout: &'a CustomNowPlaying,
    fill: f32,
    actions: &'a mut Vec<Action>,
    drawn: &'b mut Drawn,
}

impl Stacked<'_, '_> {
    /// `zone`'s blocks, top to bottom from `y` in a column `column` wide at `left`; where they ended, and how much of
    /// that was not a space that fills.
    fn stack(&mut self, zone: NowPlayingZone, left: f32, column: f32, mut y: f32) -> (f32, f32) {
        let (app, track, layout) = (self.app, self.track, self.layout);
        let area = self.ui.clip_rect();
        let mut fixed = 0.0;
        for row in layout.rows(zone) {
            let gap = row[0].1.gap_above as f32;
            y += gap;
            fixed += gap;
            // A row of blocks side by side: a cover keeps a side of its own, the rest share what is left.
            let covers = row.iter().filter(|(_, b)| b.block == NowPlayingBlock::Cover).count();
            let cover_side = |b: &BlockItem| (120.0 * b.size.scale()).round();
            let gaps = 16.0 * row.len().saturating_sub(1) as f32;
            let covers_width: f32 = row.iter().filter(|(_, b)| b.block == NowPlayingBlock::Cover).map(|(_, b)| cover_side(b)).sum();
            let share = if row.len() > covers {
                ((column - covers_width - gaps) / (row.len() - covers) as f32).max(40.0)
            } else {
                0.0
            };
            let in_row = row.len() > 1;
            let mut x = left;
            let mut tallest: f32 = 0.0;
            for &(index, item) in &row {
                let width = if !in_row {
                    column
                } else if item.block == NowPlayingBlock::Cover {
                    cover_side(item)
                } else {
                    share
                };
                let full = Rect::from_min_max(
                    pos2(x, y),
                    pos2(x + width, area.bottom().max(y + 1.0) + 2000.0),
                );
                let mut child = self.ui.new_child(
                    UiBuilder::new()
                        .max_rect(full)
                        .layout(Layout::top_down(Align::Min)),
                );
                child.set_width(width);
                let filler = item.block == NowPlayingBlock::Spacer && spacer_height(item.size).is_none();
                // In a row, writing reads best from the left unless asked otherwise.
                let align = item.align.or(layout.align).or(in_row.then_some(BlockAlign::Start));
                let used = block(
                    &mut child,
                    app,
                    track,
                    item,
                    Shape { column: width, align, in_row },
                    if filler && !in_row { self.fill } else { 0.0 },
                    self.actions,
                );
                let rect = Rect::from_min_size(
                    pos2(used.left(), y),
                    vec2(used.width(), used.height().max(4.0)),
                );
                self.drawn.push((
                    index,
                    rect.intersect(Rect::from_min_max(
                        pos2(x, y),
                        pos2(x + width, y + rect.height()),
                    )),
                ));
                tallest = tallest.max(used.height());
                if filler && !in_row {
                    fixed -= used.height();
                }
                x += width + 16.0;
            }
            y += tallest;
            fixed += tallest;
        }
        (y, fixed)
    }
}
/// Writing lined up as asked; the middle when not.
fn across(align: Option<BlockAlign>) -> Align {
    match align.unwrap_or(BlockAlign::Centre) {
        BlockAlign::Start => Align::Min,
        BlockAlign::Centre => Align::Center,
        BlockAlign::End => Align::Max,
    }
}

/// The song's menu behind a "⋮" button: the same one a song's row opens.
fn song_menu(ui: &mut egui::Ui, app: &App, track: &Track, palette: &Palette, size: f32, actions: &mut Vec<Action>) {
    let button = ui
        .add_sized(
            Vec2::splat(size),
            egui::Button::new(RichText::new("⋮").font(theme::bold(size * 0.55)).color(palette.subtext)).frame(false),
        )
        .on_hover_text("Song menu");
    let liked = app.library.is_liked(track);
    egui::Popup::menu(&button).show(|ui| widgets::track_menu(ui, app, track, 0, 1, &RowPlace::List, liked, actions));
}

/// Where a block of `width` starts across `ui`'s column, lined up as asked.
fn lined_up(ui: &egui::Ui, align: Option<BlockAlign>, width: f32) -> f32 {
    let column = ui.max_rect();
    match align.unwrap_or(BlockAlign::Centre) {
        BlockAlign::Start => column.left(),
        BlockAlign::Centre => column.center().x - width / 2.0,
        BlockAlign::End => column.right() - width,
    }
}

/// The room a block is given: how wide, which way it lines up, and whether it shares a row with others.
struct Shape {
    column: f32,
    align: Option<BlockAlign>,
    in_row: bool,
}

/// One block, drawn from the top of `ui`; what it took.
fn block(
    ui: &mut egui::Ui,
    app: &App,
    track: &Track,
    item: &BlockItem,
    shape: Shape,
    fill: f32,
    actions: &mut Vec<Action>,
) -> Rect {
    let Shape { column, align, in_row } = shape;
    // How wide a block that can be narrower is, as asked.
    let wide = |most: f32| item.width.map_or(most, |p| column * p as f32 / 100.0).min(most);
    let s = item.size.scale();
    let colour = colour_of(app, item.colour, item.argb);
    let palette = tinted(app.palette, colour);
    let top = ui.cursor().top();
    let taken = |ui: &mut egui::Ui, size: Vec2, align: Option<BlockAlign>| {
        let x = lined_up(ui, align, size.x);
        let rect = Rect::from_min_size(pos2(x, ui.cursor().top()), size);
        ui.allocate_rect(
            Rect::from_min_size(pos2(ui.max_rect().left(), rect.top()), vec2(column, size.y)),
            Sense::hover(),
        );
        rect
    };
    match item.block {
        NowPlayingBlock::Cover => {
            let side = if in_row {
                column
            } else {
                (column.min(520.0) * 0.72 * s).min(column).round()
            };
            let rect = taken(ui, Vec2::splat(side), align);
            if app.visualiser_open {
                let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
                pages::visualiser(
                    &mut child,
                    app,
                    side,
                    side,
                    app.engine.state().analysis.as_ref(),
                );
                return rect;
            }
            let radius = match item.cover {
                CoverShape::Circle => side / 2.0,
                CoverShape::Square => 0.0,
                CoverShape::Rounded => 18.0,
            };
            if item.shadow {
                let shadow = egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_black_alpha(140),
                };
                ui.painter()
                    .add(shadow.as_shape(rect, CornerRadius::same(radius.min(255.0) as u8)));
            }
            cover(ui, app, rect, item.cover, item.spin, 18.0);
            rect
        }
        NowPlayingBlock::Title => {
            let align = align.unwrap_or(BlockAlign::Centre);
            let halign = across(Some(align));
            let ink = colour.unwrap_or(app.palette.text);
            let mut job = egui::text::LayoutJob::simple(
                track.title.clone(),
                theme::bold(26.0 * s),
                ink,
                column,
            );
            job.wrap.max_rows = item.max_lines.clamp(1, 4) as usize;
            job.halign = halign;
            let galley = ui.fonts(|f| f.layout_job(job));
            let height = galley.size().y;
            let at = Rect::from_min_size(
                pos2(ui.max_rect().left(), ui.cursor().top()),
                vec2(column, height),
            );
            let anchor = match align {
                BlockAlign::Start => at.left(),
                BlockAlign::Centre => at.center().x,
                BlockAlign::End => at.right(),
            };
            ui.painter().galley(pos2(anchor, at.top()), galley, ink);
            ui.allocate_rect(at, Sense::hover());
            ui.with_layout(Layout::top_down(halign), |ui| {
                ui.set_width(column);
                let artist = colour.map_or(app.palette.subtext, |c| c.gamma_multiply(0.8));
                widgets::artist_label(
                    ui,
                    egui::Label::new(
                        RichText::new(track.artist_line())
                            .font(theme::regular(17.0 * s))
                            .color(artist),
                    )
                    .halign(halign),
                    track,
                    actions,
                );
            });
            Rect::from_min_max(
                pos2(ui.max_rect().left(), top),
                pos2(ui.max_rect().left() + column, ui.cursor().top()),
            )
        }
        NowPlayingBlock::Seekbar => {
            let rect = taken(ui, vec2(wide(column), 30.0), align);
            let (at, length) = position(app);
            let bar = Rect::from_min_max(
                pos2(rect.left() + 44.0, rect.top() + 6.0),
                pos2(rect.right() - 44.0, rect.top() + 22.0),
            );
            let mut scrub = Inputs::default();
            player::seek_bar_in(ui, app, palette, bar, at, length, &mut scrub, actions);
            rect
        }
        NowPlayingBlock::Controls => {
            let side = item.side_buttons.unwrap_or(false);
            let play_size = 52.0 * s;
            let small = (play_size * 0.74).max(28.0);
            let count = if side { 4.0 } else { 2.0 };
            let width = small * count + play_size + 10.0 * (count + 1.0);
            let rect = taken(ui, vec2(width, play_size + 4.0), align);
            let mut row = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            row.spacing_mut().item_spacing.x = 10.0;
            if side
                && icons::icon_button(
                    &mut row,
                    &palette,
                    Icon::Shuffle,
                    small,
                    app.queue.shuffle,
                    "Shuffle (Ctrl+S)",
                )
                .clicked()
            {
                actions.push(Action::ToggleShuffle);
            }
            if icons::icon_button(
                &mut row,
                &palette,
                Icon::Previous,
                small,
                false,
                "Previous (Ctrl+←)",
            )
            .clicked()
            {
                actions.push(Action::Previous);
            }
            play(
                &mut row,
                app,
                play_size,
                PlayStyle::Standard,
                colour,
                actions,
            );
            if icons::icon_button(
                &mut row,
                &palette,
                Icon::Next,
                small,
                false,
                "Next (Ctrl+→)",
            )
            .clicked()
            {
                actions.push(Action::Next);
            }
            if side {
                let (icon, hint) = player::repeat_icon(app);
                if icons::icon_button(
                    &mut row,
                    &palette,
                    icon,
                    small,
                    app.queue.repeat != RepeatMode::Off,
                    hint,
                )
                .clicked()
                {
                    actions.push(Action::CycleRepeat);
                }
            }
            rect
        }
        NowPlayingBlock::Tools => {
            let size = 36.0;
            let liked = app.library.is_liked(track);
            let radio = track.provider.is_radio();
            let count = if radio { 3.0 } else { 4.0 };
            let rect = taken(ui, vec2(count * size + (count - 1.0) * 8.0, size), align);
            let mut row = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            row.spacing_mut().item_spacing.x = 8.0;
            if !radio
                && icons::icon_button(
                    &mut row,
                    &palette,
                    if liked {
                        Icon::HeartFilled
                    } else {
                        Icon::Heart
                    },
                    size,
                    liked,
                    if liked {
                        "Remove from Liked songs"
                    } else {
                        "Add to Liked songs"
                    },
                )
                .clicked()
            {
                actions.push(Action::ToggleLike(track.clone()));
            }
            if icons::icon_button(
                &mut row,
                &palette,
                Icon::Lyrics,
                size,
                app.settings.lyrics_open,
                "Lyrics (Ctrl+L)",
            )
            .clicked()
            {
                actions.push(Action::ToggleLyrics);
            }
            if icons::icon_button(&mut row, &palette, Icon::Queue, size, false, "Queue").clicked() {
                actions.push(Action::Open(Page::Queue));
            }
            if icons::icon_button(
                &mut row,
                &palette,
                Icon::Connect,
                size,
                false,
                "Devices and Connect",
            )
            .clicked()
            {
                actions.push(Action::Open(Page::Connect));
            }
            rect
        }
        NowPlayingBlock::Lyrics => {
            let rect = taken(ui, vec2(wide(column), 260.0 * s), align);
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            match app.lyrics.get(&track.queue_key()) {
                Some(super::Loadable::Ready(Some(lyrics))) => {
                    child.push_id("custom-lyrics", |ui| {
                        player::lyric_lines(ui, app, lyrics, true, actions)
                    });
                }
                Some(super::Loadable::Ready(None)) => {
                    child.label(
                        RichText::new("No lyrics source has this song.").color(app.palette.faint),
                    );
                }
                Some(super::Loadable::Failed(why)) => {
                    widgets::notice(&mut child, &app.palette, why, true)
                }
                // Not asked for yet: the lyrics are looked for only once someone wants them.
                None if !app.settings.lyrics_open => {
                    if widgets::secondary(&mut child, &app.palette, "🎤  Find the lyrics").clicked()
                    {
                        actions.push(Action::ToggleLyrics);
                    }
                }
                _ => widgets::loading(&mut child, &app.palette, "Looking for the lyrics…"),
            }
            rect
        }
        NowPlayingBlock::UpNext => {
            let rect = taken(ui, vec2(wide(column), 240.0 * s), align);
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            child.label(
                RichText::new("Up next")
                    .font(theme::bold(15.0))
                    .color(colour.unwrap_or(app.palette.text)),
            );
            egui::ScrollArea::vertical()
                .id_salt("custom-up-next")
                .max_height(rect.height() - 24.0)
                .show(&mut child, |ui| pages::up_next(ui, app, actions));
            rect
        }
        NowPlayingBlock::Visualiser => {
            let width = item.width.map_or(column.min(460.0), |_| wide(column));
            let rect = taken(ui, vec2(width, 90.0 * s), align);
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
            pages::visualiser(
                &mut child,
                app,
                width,
                90.0 * s,
                app.engine.state().analysis.as_ref(),
            );
            rect
        }
        NowPlayingBlock::Artist => {
            ui.with_layout(Layout::top_down(across(align)), |ui| {
                ui.set_width(column);
                pages::follow_button(ui, app, track, actions);
            });
            Rect::from_min_max(
                pos2(ui.max_rect().left(), top),
                pos2(ui.max_rect().left() + column, ui.cursor().top()),
            )
        }
        NowPlayingBlock::Info => {
            let halign = across(align);
            ui.with_layout(Layout::top_down(halign), |ui| {
                ui.set_width(column);
                ui.horizontal(|ui| {
                    widgets::badge(ui, track.provider);
                    if let Some(album) = &track.album {
                        ui.label(
                            RichText::new(&album.title)
                                .font(theme::regular(13.0 * s))
                                .color(colour.unwrap_or(app.palette.faint)),
                        );
                    }
                    if let Some(format) = app.engine.state().format.filter(|_| app.loaded.is_some())
                    {
                        ui.label(
                            RichText::new(format)
                                .font(theme::regular(11.5 * s))
                                .color(app.palette.faint),
                        );
                    }
                });
            });
            Rect::from_min_max(
                pos2(ui.max_rect().left(), top),
                pos2(ui.max_rect().left() + column, ui.cursor().top()),
            )
        }
        NowPlayingBlock::Queue if item.width.is_some() => {
            // Narrower than the column: the same list, in a column of its own lined up as asked.
            let w = wide(column);
            let full = Rect::from_min_max(
                pos2(lined_up(ui, align, w), top),
                pos2(lined_up(ui, align, w) + w, ui.max_rect().bottom()),
            );
            let mut child = ui.new_child(UiBuilder::new().max_rect(full).layout(Layout::top_down(Align::Min)));
            child.set_width(w);
            let used = block(
                &mut child,
                app,
                track,
                &BlockItem { width: None, ..item.clone() },
                Shape { column: w, align, in_row },
                fill,
                actions,
            );
            ui.allocate_rect(Rect::from_min_size(pos2(ui.max_rect().left(), top), vec2(column, used.height())), Sense::hover());
            used
        }
        NowPlayingBlock::Like => {
            let size = 36.0 * s;
            let rect = taken(ui, vec2(size * 2.0 + 8.0, size), align);
            let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
            row.spacing_mut().item_spacing.x = 8.0;
            let liked = app.library.is_liked(track);
            if !track.provider.is_radio()
                && icons::icon_button(
                    &mut row,
                    &palette,
                    if liked { Icon::HeartFilled } else { Icon::Heart },
                    size,
                    liked,
                    if liked { "Remove from Liked songs" } else { "Add to Liked songs" },
                )
                .clicked()
            {
                actions.push(Action::ToggleLike(track.clone()));
            }
            song_menu(&mut row, app, track, &palette, size, actions);
            rect
        }
        NowPlayingBlock::Queue => {
            ui.label(
                RichText::new("Next songs")
                    .font(theme::bold(15.0))
                    .color(colour.unwrap_or(app.palette.text)),
            );
            let upcoming: Vec<Track> = app
                .queue
                .up_next()
                .iter()
                .chain(app.queue.suggestions.iter())
                .take(queue_length(item.size))
                .cloned()
                .collect();
            if upcoming.is_empty() {
                ui.label(RichText::new("Nothing after this song.").color(app.palette.faint));
            }
            ui.push_id("custom-queue", |ui| {
                widgets::track_list(ui, app, &upcoming, RowPlace::List, actions)
            });
            Rect::from_min_max(
                pos2(ui.max_rect().left(), top),
                pos2(ui.max_rect().left() + column, ui.cursor().top()),
            )
        }
        NowPlayingBlock::Volume => {
            let rect = taken(ui, vec2(item.width.map_or(column.min(260.0), |_| wide(column)), 36.0), align);
            let mut row = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            volume::control(&mut row, app, 180.0, actions, |ui, icon, _, hint| {
                icons::icon_button(ui, &palette, icon, 32.0, false, hint)
            });
            rect
        }
        NowPlayingBlock::Spacer => taken(
            ui,
            vec2(column, spacer_height(item.size).unwrap_or(fill)),
            None,
        ),
    }
}

/// The cover softened: egui cannot blur, so copies shifted inside the frame (by reach, a share of the picture) are averaged;
/// copy n drawn at 1/(n+1) keeps the mean even. Shifting the picture, not the frame, keeps the edges and corners crisp.
fn soft_cover(ui: &egui::Ui, image: egui::Image<'_>, rect: Rect, uv: Rect, reach: f32) {
    let shifts = [
        (0.0, 0.0),
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (0.7, 0.7),
        (-0.7, -0.7),
        (0.7, -0.7),
        (-0.7, 0.7),
    ];
    let image = image.show_loading_spinner(false);
    for (n, (x, y)) in shifts.iter().enumerate() {
        for (k, r) in [reach * 0.5, reach].into_iter().enumerate() {
            let copy = n * 2 + k;
            image
                .clone()
                .uv(uv.translate(vec2(x * r, y * r)))
                .tint(egui::Color32::WHITE.gamma_multiply(1.0 / (copy + 1) as f32))
                .paint_at(ui, rect);
        }
    }
}
