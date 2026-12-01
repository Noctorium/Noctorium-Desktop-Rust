//! The volume, in each of the shapes and styles Base's `VolumeLook` has: beside the speaker, as this player has always had
//! it, or in a pop-out over it.

use super::icons::Icon;
use super::{Action, App};
use crate::audio::boost;
use crate::looks::Choice;
use crate::morelooks::{studio_colour, VolumeColours, VolumeLook, VolumeOpens, VolumeShape, VolumeStyle};
use crate::theme;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};

/// Whether the pop-out is open, for the one speaker a window has at a time.
pub fn open_id() -> egui::Id {
    egui::Id::new("volume-pop-out")
}

/// How long the pointer may be off the speaker and its pop-out before one that opened by pointing closes.
const PATIENCE: f64 = 0.35;

/// The speaker and what the listener's look puts with it. Laid out from right to left, the slider at the right.
/// `button` draws the speaker in the bar's own kind of button.
pub fn control(ui: &mut Ui, app: &App, width: f32, actions: &mut Vec<Action>, button: impl FnOnce(&mut Ui, Icon, bool, &str) -> egui::Response) {
    let look = &app.settings.looks.volume;
    let volume = app.settings.volume;
    if look.opens == VolumeOpens::Inline {
        if look.shape == VolumeShape::Card && look.style == VolumeStyle::Theme {
            let mut value = volume;
            if ui.add_sized(vec2(width, 20.0), egui::Slider::new(&mut value, 0.0..=1.0).show_value(false).trailing_fill(true)).changed() {
                actions.push(Action::SetVolume(value));
            }
        } else {
            // A dial and a tall slider have no room in a bar: beside the speaker, every shape lies down.
            let shape = if matches!(look.shape, VolumeShape::Pill | VolumeShape::Steps) { look.shape } else { VolumeShape::Card };
            if let Some(value) = face(ui, app, &VolumeLook { shape, ..look.clone() }, volume, app.settings.muted, Some(vec2(width, 20.0))) {
                actions.push(Action::SetVolume(value));
            }
        }
    }
    let icon = if app.settings.muted || volume == 0.0 {
        Icon::Mute
    } else if volume < 0.5 {
        Icon::VolumeLow
    } else {
        Icon::Volume
    };
    let response = button(ui, icon, app.settings.muted, &format!("Volume {:.0}% (M mutes)", volume * 100.0));
    if look.scroll && response.hovered() {
        let turned = ui.input(|i| i.raw_scroll_delta.y);
        if turned != 0.0 {
            actions.push(Action::SetVolume(look.stepped(volume, if turned > 0.0 { 1 } else { -1 })));
        }
    }
    let now = ui.input(|i| i.time);
    let mut open: bool = ui.data(|d| d.get_temp(open_id())).unwrap_or(false);
    let boosted = boost::is_on(app.settings.boost_percent);
    if response.clicked() {
        if look.opens == VolumeOpens::Click || (boosted && look.opens == VolumeOpens::Hover) {
            open = !open;
        } else {
            actions.push(Action::ToggleMute);
        }
    }
    let on_id = open_id().with("pointed-at");
    if response.secondary_clicked() {
        open = true;
        ui.data_mut(|d| d.insert_temp(on_id, f64::INFINITY));
    } else if look.opens == VolumeOpens::Hover && response.hovered() {
        open = true;
        ui.data_mut(|d| d.insert_temp(on_id, now));
    }
    let style = look.style;
    let colours = colours(app, look);
    let frame = match style {
        VolumeStyle::Theme => egui::Frame::popup(ui.style()).inner_margin(12),
        _ => egui::Frame::new()
            .fill(if style == VolumeStyle::Glass { theme::rgb(colours.face).gamma_multiply(0.72) } else { theme::rgb(colours.face) })
            .stroke(Stroke::new(1.0_f32, if style == VolumeStyle::Glass { Color32::from_white_alpha(72) } else { theme::rgb(colours.edge) }))
            .corner_radius(corner(style))
            .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 18, spread: 0, color: if style == VolumeStyle::Neon { theme::rgb(colours.lit).gamma_multiply(0.5) } else { Color32::from_black_alpha(96) } })
            .inner_margin(14),
    };
    let was = open;
    let shown = egui::Popup::from_response(&response)
        .id(open_id().with("popup"))
        .open_bool(&mut open)
        .align(egui::RectAlign::TOP_END)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .frame(frame)
        .show(|ui| pop_out(ui, app, look, &colours, actions));
    if let Some(shown) = shown {
        if style == VolumeStyle::Glass {
            let rect = shown.response.rect;
            let top = Rect::from_min_max(rect.min + vec2(14.0, 1.0), pos2(rect.right() - 14.0, rect.center().y));
            let painter = ui.ctx().layer_painter(shown.response.layer_id);
            theme::gradient(&painter, top, Color32::from_white_alpha(14), Color32::from_white_alpha(0), false);
        }
        let last: f64 = ui.data(|d| d.get_temp(on_id)).unwrap_or(f64::INFINITY);
        if look.opens == VolumeOpens::Hover && last.is_finite() {
            let pointed = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| shown.response.rect.union(response.rect).contains(p));
            if pointed || ui.input(|i| i.pointer.any_down()) {
                ui.data_mut(|d| d.insert_temp(on_id, now));
            } else if now - last > PATIENCE {
                open = false;
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    if was || open {
        ui.data_mut(|d| d.insert_temp(open_id(), open));
    }
}

fn colours(app: &App, look: &VolumeLook) -> VolumeColours {
    let looks = &app.settings.looks;
    let theme = theme::colours_of(&app.settings.theme, looks);
    let cover = app.artwork_colour().map(|c| u32::from_be_bytes([0, c.r(), c.g(), c.b()]));
    look.style.colours(theme, looks.accent_rgb(theme.accent, cover), cover)
}

fn corner(style: VolumeStyle) -> u8 {
    match style {
        VolumeStyle::Retro => 0,
        VolumeStyle::Terminal => 2,
        VolumeStyle::Paper => 6,
        VolumeStyle::Studio => 8,
        _ => 18,
    }
}

/// What the speaker opens: the volume in its shape, then whatever else the listener keeps with it.
fn pop_out(ui: &mut Ui, app: &App, look: &VolumeLook, colours: &VolumeColours, actions: &mut Vec<Action>) {
    let narrow = matches!(look.shape, VolumeShape::Vertical | VolumeShape::Dial);
    let (text, quiet, lit) = (theme::rgb(colours.text), theme::rgb(colours.quiet), theme::rgb(colours.lit));
    ui.set_width(if narrow { 210.0 } else { 250.0 });
    let visuals = ui.visuals_mut();
    visuals.widgets.noninteractive.fg_stroke.color = text;
    visuals.selection.bg_fill = lit;
    visuals.selection.stroke.color = theme::on(lit);
    for state in [&mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active] {
        state.bg_fill = theme::rgb(colours.track);
        state.weak_bg_fill = theme::rgb(colours.track);
        state.fg_stroke.color = text;
    }
    if look.style == VolumeStyle::Terminal {
        ui.style_mut().override_font_id = Some(FontId::monospace(12.5));
    }
    let (volume, muted) = (app.settings.volume, app.settings.muted);
    if look.shape != VolumeShape::Number {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Volume").color(text).strong());
            if look.percentage && look.shape != VolumeShape::Dial {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(if muted { "Muted".into() } else { format!("{:.0}%", volume * 100.0) }).color(quiet));
                });
            }
        });
    }
    ui.add_space(4.0);
    ui.vertical_centered(|ui| {
        if let Some(value) = face(ui, app, look, volume, muted, None) {
            actions.push(Action::SetVolume(value));
        }
    });
    ui.add_space(6.0);
    if look.quick_levels {
        ui.horizontal(|ui| {
            for level in VolumeLook::QUICK_LEVELS {
                if ui.selectable_label(!muted && (volume * 100.0).round() as u32 == level, format!("{level}%")).clicked() {
                    actions.push(Action::SetVolume(level as f32 / 100.0));
                }
            }
        });
    }
    let boosted = boost::is_on(app.settings.boost_percent);
    ui.horizontal(|ui| {
        // Muted, the way back is always there, and boosted, the way to turn it down, whatever was put away.
        if (look.mute || muted) && ui.selectable_label(muted, if muted { "Muted" } else { "Mute" }).clicked() {
            actions.push(Action::ToggleMute);
        }
        if look.boost || boosted {
            let label = if boosted { format!("Boost {}", boost::times_label(app.settings.boost_percent)) } else { "Boost".into() };
            if ui.selectable_label(boosted, label).clicked() {
                actions.push(Action::SetBoost(if boosted { boost::OFF } else { boost::LOUD }));
            }
        }
    });
    if boosted {
        let mut percent = app.settings.boost_percent;
        let slider = egui::Slider::new(&mut percent, boost::OFF..=boost::MAX).step_by(boost::STEP as f64).suffix("%");
        if ui.add(slider).changed() {
            actions.push(Action::SetBoost(percent));
        }
        if boost::is_loud(percent) {
            ui.label(RichText::new(boost::LOUD_WARNING).color(quiet).size(11.0));
        }
    }
    if look.speed {
        ui.horizontal_wrapped(|ui| {
            for speed in [0.5_f32, 0.75, 1.0, 1.25, 1.5, 2.0] {
                if ui.selectable_label((app.settings.speed - speed).abs() < 0.01, format!("{speed}×")).clicked() {
                    actions.push(Action::SetSpeed(speed));
                }
            }
        });
    }
}

/// A picture of the look, for Settings, which can be turned.
pub fn sample(ui: &mut Ui, app: &App, look: &VolumeLook) {
    let colours = colours(app, look);
    let id = ui.id().with("volume-sample");
    let mut level: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.6);
    egui::Frame::new()
        .fill(theme::rgb(colours.face))
        .stroke(Stroke::new(1.0_f32, theme::rgb(colours.edge)))
        .corner_radius(corner(look.style))
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(236.0);
            ui.vertical_centered(|ui| {
                if let Some(value) = face(ui, app, look, level, false, None) {
                    level = value;
                }
            });
        });
    ui.data_mut(|d| d.insert_temp(id, level));
}

const BARS: usize = 10;
/// Where on its circle the dial begins and how far round it goes, in degrees, clockwise from the right.
const DIAL_FROM: f32 = 135.0;
const DIAL_ROUND: f32 = 270.0;

/// Where on the dial `at` is: its angle round the middle, the gap at the foot belonging to whichever end is nearer.
fn turned(at: Pos2, rect: Rect) -> f32 {
    let v = at - rect.center();
    let round = (v.y.atan2(v.x).to_degrees() - DIAL_FROM).rem_euclid(360.0);
    if round <= DIAL_ROUND {
        round / DIAL_ROUND
    } else if round < DIAL_ROUND + (360.0 - DIAL_ROUND) / 2.0 {
        1.0
    } else {
        0.0
    }
}

/// The volume as `look` says: dragged, tapped, or moved by its own arrow keys, and read out as a slider is. Answers with
/// what it was moved to.
fn face(ui: &mut Ui, app: &App, look: &VolumeLook, volume: f32, muted: bool, inline: Option<Vec2>) -> Option<f32> {
    let colours = colours(app, look);
    let level = if muted { 0.0 } else { volume.clamp(0.0, 1.0) };
    let wide = ui.available_width();
    let size = inline.unwrap_or(match look.shape {
        VolumeShape::Card => vec2(wide, 30.0),
        VolumeShape::Pill => vec2(wide, 40.0),
        VolumeShape::Vertical => vec2(64.0, 156.0),
        VolumeShape::Steps => vec2(wide, 62.0),
        VolumeShape::Dial => vec2(148.0, 148.0),
        VolumeShape::Number => vec2(wide, 64.0),
    });
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let mut answer = None;
    if response.clicked() || response.dragged() {
        response.request_focus();
        if let Some(at) = response.interact_pointer_pos() {
            let along = |from: f32, length: f32, at: f32| ((at - from) / length.max(1.0)).clamp(0.0, 1.0);
            answer = match look.shape {
                VolumeShape::Vertical => Some(1.0 - along(rect.top() + 12.0, rect.height() - 24.0, at.y)),
                VolumeShape::Dial => {
                    let next = turned(at, rect);
                    // Straight from one end of the dial to the other is a slip across the gap.
                    (response.clicked() || response.drag_started() || (next - level).abs() <= 0.5).then_some(next)
                }
                VolumeShape::Steps => Some((along(rect.left(), rect.width(), at.x) * BARS as f32).ceil() / BARS as f32),
                VolumeShape::Pill => Some(along(rect.left(), rect.width(), at.x)),
                VolumeShape::Card => Some(along(rect.left() + 9.0, rect.width() - 18.0, at.x)),
                VolumeShape::Number if !response.clicked() => None,
                VolumeShape::Number => {
                    let third = rect.width() / 3.0;
                    if at.x < rect.left() + third {
                        Some(look.stepped(level, -1))
                    } else if at.x > rect.right() - third {
                        Some(look.stepped(level, 1))
                    } else {
                        None
                    }
                }
            };
        }
    }
    if response.has_focus() {
        let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        let by = ui.input(|i| {
            (i.key_pressed(egui::Key::ArrowUp) || i.key_pressed(egui::Key::ArrowRight)) as i32
                - (i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::ArrowLeft)) as i32
        });
        if by != 0 {
            answer = Some(look.stepped(level, by));
        }
        ui.painter().rect_stroke(rect.expand(2.0), 6, Stroke::new(1.0_f32, theme::rgb(colours.lit)), StrokeKind::Outside);
    }
    response.widget_info(|| egui::WidgetInfo::slider(true, level as f64, "Volume"));
    let pen = Pen { painter: ui.painter_at(rect.expand(14.0)), c: colours, style: look.style, level, rect };
    match look.shape {
        VolumeShape::Card => pen.lying(),
        VolumeShape::Pill => pen.pill(),
        VolumeShape::Vertical => pen.standing(),
        VolumeShape::Steps => pen.steps(),
        VolumeShape::Dial => pen.dial(look.percentage.then(|| if muted { "Muted".to_string() } else { format!("{:.0}", level * 100.0) })),
        VolumeShape::Number => pen.number(if muted { "Muted".into() } else { format!("{:.0}%", level * 100.0) }),
    }
    answer.map(|v| (v * 100.0).round() / 100.0).filter(|v| muted || (v - level).abs() > 0.004)
}

struct Pen {
    painter: egui::Painter,
    c: VolumeColours,
    style: VolumeStyle,
    level: f32,
    rect: Rect,
}

impl Pen {
    fn lit(&self) -> Color32 {
        theme::rgb(if self.style == VolumeStyle::Studio { studio_colour(self.level) } else { self.c.lit })
    }

    fn square(&self) -> bool {
        matches!(self.style, VolumeStyle::Retro | VolumeStyle::Terminal)
    }

    fn track(&self) -> Color32 {
        if self.style == VolumeStyle::Glass { Color32::from_white_alpha(36) } else { theme::rgb(self.c.track) }
    }

    fn bar(&self, whole: Rect, part: Rect, round: u8) {
        let round = if self.square() { 0 } else { round };
        self.painter.rect_filled(whole, round, self.track());
        match self.style {
            VolumeStyle::Retro => self.bevel(whole, true),
            VolumeStyle::Glass => {
                self.painter.rect_stroke(whole, round, Stroke::new(1.0_f32, Color32::from_white_alpha(72)), StrokeKind::Inside);
            }
            VolumeStyle::Neon if part.is_positive() => {
                for (grow, alpha) in [(6.0, 0.10), (3.5, 0.16), (1.5, 0.26)] {
                    self.painter.rect_filled(part.expand(grow), round + grow as u8, self.lit().gamma_multiply(alpha));
                }
            }
            _ => {}
        }
        if part.is_positive() {
            self.painter.rect_filled(part, round, self.lit());
        }
    }

    fn lying(&self) {
        let middle = self.rect.center().y;
        let whole = Rect::from_min_max(pos2(self.rect.left() + 9.0, middle - 3.0), pos2(self.rect.right() - 9.0, middle + 3.0));
        let x = whole.left() + whole.width() * self.level;
        self.bar(whole, Rect::from_min_max(whole.min, pos2(x, whole.bottom())), 3);
        self.handle(pos2(x, middle), false);
    }

    fn standing(&self) {
        let middle = self.rect.center().x;
        let half = if self.style == VolumeStyle::Glass { 11.0 } else { 4.0 };
        let whole = Rect::from_min_max(pos2(middle - half, self.rect.top() + 12.0), pos2(middle + half, self.rect.bottom() - 12.0));
        let y = whole.bottom() - whole.height() * self.level;
        self.bar(whole, Rect::from_min_max(pos2(whole.left(), y), whole.max), half as u8);
        if matches!(self.style, VolumeStyle::Studio | VolumeStyle::Retro) {
            // A desk's scale beside the fader: eleven lines, longer at the ends and the middle.
            for i in 0..=10 {
                let at = whole.top() + whole.height() * i as f32 / 10.0;
                let reach = if i % 5 == 0 { 11.0 } else { 7.0 };
                self.painter.line_segment([pos2(middle + 18.0, at), pos2(middle + 18.0 + reach, at)], Stroke::new(1.0_f32, theme::rgb(self.c.quiet)));
            }
        }
        self.handle(pos2(middle, y), true);
    }

    fn pill(&self) {
        let round = if self.square() { 0 } else { (self.rect.height() / 2.0) as u8 };
        self.painter.rect_filled(self.rect, round, self.track());
        let x = self.rect.left() + self.rect.width() * self.level;
        let part = Rect::from_min_max(self.rect.min, pos2(x, self.rect.bottom()));
        if self.level > 0.0 {
            if self.style == VolumeStyle::Terminal {
                let cell = self.rect.width() / 24.0;
                let mut at = self.rect.left();
                while at + cell * 0.5 <= x {
                    self.painter.rect_filled(Rect::from_min_size(pos2(at + 1.0, self.rect.top() + 4.0), vec2(cell - 2.0, self.rect.height() - 8.0)), 0, self.lit());
                    at += cell;
                }
            } else {
                // The whole pill, cut where the level is, so its start is the pill's own and its end is straight.
                self.painter.with_clip_rect(part).rect_filled(self.rect, round, self.lit());
            }
        }
        match self.style {
            VolumeStyle::Retro => self.bevel(self.rect, true),
            VolumeStyle::Glass => {
                self.painter.rect_stroke(self.rect, round, Stroke::new(1.0_f32, Color32::from_white_alpha(90)), StrokeKind::Inside);
            }
            VolumeStyle::Neon => {
                self.painter.rect_stroke(self.rect, round, Stroke::new(1.5_f32, self.lit()), StrokeKind::Inside);
            }
            _ => {}
        }
    }

    fn steps(&self) {
        let gap = if self.rect.height() < 30.0 { 2.0 } else { 4.0 };
        let wide = (self.rect.width() - gap * (BARS as f32 - 1.0)) / BARS as f32;
        let on = (self.level * BARS as f32).round() as usize;
        for i in 0..BARS {
            let share = (i + 1) as f32 / BARS as f32;
            let tall = self.rect.height() * (0.22 + 0.78 * share);
            let x = self.rect.left() + i as f32 * (wide + gap);
            let bar = Rect::from_min_max(pos2(x, self.rect.bottom() - tall), pos2(x + wide, self.rect.bottom()));
            let lit = if self.style == VolumeStyle::Studio { theme::rgb(studio_colour(share)) } else { theme::rgb(self.c.lit) };
            let round = if self.square() { 0 } else { (wide / 3.0) as u8 };
            if i < on && self.style == VolumeStyle::Neon {
                self.painter.rect_filled(bar.expand(3.0), round + 3, lit.gamma_multiply(0.25));
            }
            self.painter.rect_filled(bar, round, if i < on { lit } else { self.track() });
            if self.style == VolumeStyle::Retro {
                self.bevel(bar, i >= on);
            }
        }
    }

    fn dial(&self, figure: Option<String>) {
        let centre = self.rect.center();
        let radius = self.rect.width() / 2.0 - 11.0;
        let arc = |share: f32| -> Vec<Pos2> {
            let steps = ((share * 64.0).ceil() as usize).max(1);
            (0..=steps).map(|i| centre + Vec2::angled((DIAL_FROM + DIAL_ROUND * share * i as f32 / steps as f32).to_radians()) * radius).collect()
        };
        let draw = |points: Vec<Pos2>, width: f32, colour: Color32| {
            if !self.square() {
                for end in [points[0], points[points.len() - 1]] {
                    self.painter.circle_filled(end, width / 2.0, colour);
                }
            }
            self.painter.add(Shape::line(points, Stroke::new(width, colour)));
        };
        draw(arc(1.0), 10.0, self.track());
        if self.level > 0.0 {
            if self.style == VolumeStyle::Neon {
                for (wider, alpha) in [(22.0_f32, 0.10), (16.0, 0.18)] {
                    self.painter.add(Shape::line(arc(self.level), Stroke::new(wider, self.lit().gamma_multiply(alpha))));
                }
            }
            draw(arc(self.level), 10.0, self.lit());
        }
        let knob = radius - 15.0;
        match self.style {
            VolumeStyle::Studio => {
                self.painter.circle(centre, knob, theme::rgb(0x42474D), Stroke::new(1.0_f32, theme::rgb(0x5B6167)));
            }
            VolumeStyle::Retro => {
                self.painter.circle_filled(centre - vec2(1.5, 1.5), knob, theme::rgb(0xFFFFFF));
                self.painter.circle_filled(centre + vec2(1.5, 1.5), knob, theme::rgb(0x808080));
                self.painter.circle_filled(centre, knob - 1.5, theme::rgb(self.c.face));
            }
            VolumeStyle::Glass => {
                self.painter.circle(centre, knob, Color32::from_white_alpha(24), Stroke::new(1.0_f32, Color32::from_white_alpha(90)));
            }
            _ => {
                self.painter.circle_filled(centre, knob, theme::rgb(self.c.track));
            }
        }
        let mark = centre + Vec2::angled((DIAL_FROM + DIAL_ROUND * self.level).to_radians()) * (knob - 6.0);
        self.painter.circle_filled(mark, 3.5, self.lit());
        if let Some(figure) = figure {
            self.painter.text(centre, Align2::CENTER_CENTER, figure, self.font(24.0), theme::rgb(self.c.text));
        }
    }

    fn number(&self, figure: String) {
        self.painter.text(self.rect.center(), Align2::CENTER_CENTER, &figure, self.font(if figure == "Muted" { 26.0 } else { 40.0 }), theme::rgb(self.c.text));
        for (x, mark, off) in [(self.rect.left() + 22.0, "−", self.level <= 0.0), (self.rect.right() - 22.0, "+", self.level >= 1.0)] {
            let button = Rect::from_center_size(pos2(x, self.rect.center().y), Vec2::splat(44.0));
            self.painter.rect_filled(button, if self.square() { 0 } else { 14 }, self.track());
            if self.style == VolumeStyle::Retro {
                self.bevel(button, false);
            }
            self.painter.text(button.center(), Align2::CENTER_CENTER, mark, self.font(22.0), theme::rgb(self.c.text).gamma_multiply(if off { 0.4 } else { 1.0 }));
        }
    }

    fn font(&self, size: f32) -> FontId {
        if self.style == VolumeStyle::Terminal { FontId::monospace(size) } else { theme::bold(size) }
    }

    /// What the slider is held by, at `at`.
    fn handle(&self, at: Pos2, standing: bool) {
        let small = self.rect.height() < 26.0 && !standing;
        match self.style {
            VolumeStyle::Studio | VolumeStyle::Retro => {
                let size = if standing { vec2(30.0, 14.0) } else { vec2(if small { 9.0 } else { 14.0 }, self.rect.height().min(28.0)) };
                let slab = Rect::from_center_size(at, size);
                if self.style == VolumeStyle::Studio {
                    self.painter.rect_filled(slab, 3, theme::rgb(0x8B9198));
                    theme::gradient(&self.painter, slab.shrink(1.0), theme::rgb(0xE6E9EC), theme::rgb(0x8B9198), false);
                    let line = if standing { [slab.left_center() + vec2(3.0, 0.0), slab.right_center() - vec2(3.0, 0.0)] } else { [slab.center_top() + vec2(0.0, 3.0), slab.center_bottom() - vec2(0.0, 3.0)] };
                    self.painter.line_segment(line, Stroke::new(2.0_f32, theme::rgb(0x23262A)));
                } else {
                    self.painter.rect_filled(slab, 0, theme::rgb(self.c.face));
                    self.bevel(slab, false);
                }
            }
            VolumeStyle::Glass => {
                let radius = if small { 8.0 } else { 10.0 };
                self.painter.circle(at, radius, Color32::from_white_alpha(235), Stroke::new(1.0_f32, Color32::from_black_alpha(46)));
            }
            VolumeStyle::Neon => {
                self.painter.circle_filled(at, if small { 9.0 } else { 13.0 }, self.lit().gamma_multiply(0.25));
                self.painter.circle_filled(at, if small { 5.0 } else { 6.0 }, Color32::WHITE);
            }
            VolumeStyle::Terminal => {
                self.painter.rect_filled(Rect::from_center_size(at, if standing { vec2(18.0, 8.0) } else { vec2(8.0, 18.0) }), 0, theme::rgb(self.c.text));
            }
            VolumeStyle::Paper => {
                self.painter.circle(at, 7.5, theme::rgb(self.c.face), Stroke::new(2.0_f32, self.lit()));
            }
            _ => {
                self.painter.circle_filled(at, if small { 7.0 } else { 8.0 }, self.lit());
            }
        }
    }

    /// A nineties edge, raised or sunken.
    fn bevel(&self, rect: Rect, sunken: bool) {
        let (light, dark) = if sunken { (theme::rgb(0x808080), Color32::WHITE) } else { (Color32::WHITE, theme::rgb(0x404040)) };
        for (a, b, colour) in [
            (rect.left_top(), rect.right_top(), light),
            (rect.left_top(), rect.left_bottom(), light),
            (rect.left_bottom(), rect.right_bottom(), dark),
            (rect.right_top(), rect.right_bottom(), dark),
        ] {
            self.painter.line_segment([a, b], Stroke::new(1.5_f32, colour));
        }
    }
}

/// The settings of it, under Settings › Player bar. True when changed.
pub fn settings(ui: &mut Ui, app: &App, look: &mut VolumeLook, choices: impl Fn(&mut Ui, &str, &mut dyn FnMut(&mut Ui) -> bool) -> bool) -> bool {
    fn pick<T: Choice>(ui: &mut Ui, value: &mut T) -> bool {
        let mut changed = false;
        for &choice in T::ALL {
            changed |= ui.selectable_value(value, choice, choice.label()).on_hover_text(choice.description()).changed();
        }
        changed
    }
    sample(ui, app, look);
    ui.add_space(8.0);
    let mut changed = choices(ui, "Shape", &mut |ui| pick(ui, &mut look.shape));
    changed |= choices(ui, "Its own theme", &mut |ui| pick(ui, &mut look.style));
    changed |= choices(ui, "Opens", &mut |ui| pick(ui, &mut look.opens));
    changed |= choices(ui, "In the pop-out", &mut |ui| {
        let mut changed = ui.checkbox(&mut look.percentage, "Percentage").changed();
        changed |= ui.checkbox(&mut look.mute, "Mute").changed();
        changed |= ui.checkbox(&mut look.boost, "Boost").changed();
        changed |= ui.checkbox(&mut look.speed, "Speed").changed();
        changed |= ui.checkbox(&mut look.quick_levels, "25, 50, 75 and 100%").changed();
        changed
    });
    changed |= choices(ui, "Mouse wheel", &mut |ui| ui.checkbox(&mut look.scroll, "Over the speaker, it turns the volume").changed());
    changed |= choices(ui, "One notch", &mut |ui| {
        let mut changed = false;
        for step in VolumeLook::STEPS {
            changed |= ui.selectable_value(&mut look.step, step, format!("{step}%")).changed();
        }
        changed
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dial_turns_from_its_start_round_to_its_end() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::splat(148.0));
        let at = |degrees: f32| turned(rect.center() + Vec2::angled(degrees.to_radians()) * 60.0, rect);
        assert!(at(136.0) < 0.01);
        assert!((at(270.0) - 0.5).abs() < 0.01);
        assert!(at(44.0) > 0.99);
        // The gap at the foot belongs to whichever end is nearer.
        assert_eq!(at(60.0), 1.0);
        assert_eq!(at(120.0), 0.0);
    }
}
