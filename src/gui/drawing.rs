//! The seek bars and visualisers that came in 0.50, drawn as Base's other players draw them, and the listener's own picture
//! behind the pages.

use crate::looks::VisualiserStyle;
use crate::theme;
use eframe::egui::{self, pos2, vec2, Color32, Mesh, Pos2, Rect, Shape, Stroke, TextureHandle, Vec2};
use std::path::{Path, PathBuf};

/// How far a cassette's reel is wound, as a radius between hub and full: in layers, so by its root.
fn reel(share: f32) -> f32 {
    (16.0 + (121.0 - 16.0) * share.clamp(0.0, 1.0)).sqrt()
}

/// Fading in from the page to the accent, brightest at the head.
pub fn gradient_seek(painter: &egui::Painter, rail: Rect, x: f32, unlit: Color32, accent: Color32, hot: bool) {
    painter.rect_filled(rail, 3, unlit.gamma_multiply(0.6));
    let played = Rect::from_min_max(rail.min, pos2(x.max(rail.left()), rail.bottom()));
    theme::gradient(painter, played, accent.gamma_multiply(0.12), accent, true);
    if hot {
        painter.circle_filled(pos2(x, rail.center().y), 6.0, accent);
    }
}

/// Small dots for what is to come, and a line for what has played.
pub fn dotted_seek(painter: &egui::Painter, rail: Rect, x: f32, unlit: Color32, accent: Color32, hot: bool) {
    let y = rail.center().y;
    let mut at = rail.left() + 3.5;
    while at < rail.right() {
        if at > x {
            painter.circle_filled(pos2(at, y), 1.5, unlit);
        }
        at += 7.0;
    }
    painter.line_segment([pos2(rail.left(), y), pos2(x, y)], Stroke::new(3.0_f32, accent));
    if hot {
        painter.circle_filled(pos2(x, y), 5.0, accent);
    }
}

/// A tall pill, with a notch to hold it by.
pub fn thick_seek(painter: &egui::Painter, rail: Rect, x: f32, unlit: Color32, accent: Color32, notch: Color32) {
    painter.rect_filled(rail, 9, unlit);
    let x = x.clamp(rail.left() + 18.0, rail.right().max(rail.left() + 18.0));
    painter.rect_filled(Rect::from_min_max(rail.min, pos2(x, rail.bottom())), 9, accent);
    painter.rect_filled(Rect::from_center_size(pos2(x - 9.0, rail.center().y), vec2(3.0, 10.0)), 1, notch);
}

/// Two reels with the tape between them: the left winds down as the song plays and the right fills.
#[allow(clippy::too_many_arguments)]
pub fn cassette_seek(painter: &egui::Painter, track: Rect, fraction: f32, unlit: Color32, accent: Color32, hub: Color32) {
    let y = track.center().y;
    let (left, right) = (pos2(track.left() + 11.0, y), pos2(track.right() - 11.0, y));
    let tape = y + 9.0;
    let head = left.x + (right.x - left.x) * fraction;
    painter.line_segment([pos2(left.x, tape), pos2(right.x, tape)], Stroke::new(2.0_f32, unlit));
    painter.line_segment([pos2(left.x, tape), pos2(head, tape)], Stroke::new(2.0_f32, accent));
    painter.circle_filled(pos2(head, tape), 3.5, accent);
    for (middle, share, colour) in [(left, 1.0 - fraction, unlit), (right, fraction, accent.gamma_multiply(0.75))] {
        painter.circle_filled(middle, reel(share), colour);
        painter.circle_filled(middle, 4.0, hub);
        // The spokes turn with the song's place rather than with time, so a paused reel is a still one.
        for spoke in 0..3 {
            let turn = fraction * 40.0 + spoke as f32 * std::f32::consts::TAU / 3.0;
            painter.line_segment([middle, middle + Vec2::angled(turn) * 3.4], Stroke::new(1.5_f32, accent));
        }
    }
}

/// The bands, from the bass up and each from 0 to 1, in one of the new shapes.
pub fn visualiser(painter: &egui::Painter, rect: Rect, style: VisualiserStyle, bands: &[f32], accent: Color32, quiet: Color32) {
    if bands.len() < 2 {
        return;
    }
    match style {
        VisualiserStyle::Wave => {
            let usable = rect.height() - 4.0;
            let at = |i: usize| pos2(rect.left() + rect.width() * i as f32 / (bands.len() - 1) as f32, rect.bottom() - 2.0 - usable * bands[i].clamp(0.0, 1.0));
            let mut points: Vec<Pos2> = Vec::new();
            for i in 1..bands.len() {
                let (a, b) = (at(i - 1), at(i));
                for step in 0..12 {
                    let t = step as f32 / 12.0;
                    // A smooth step between the two, flat where it leaves each.
                    let s = t * t * (3.0 - 2.0 * t);
                    points.push(pos2(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * s));
                }
            }
            points.push(at(bands.len() - 1));
            let mut under = Mesh::default();
            for p in &points {
                let n = under.vertices.len() as u32;
                under.colored_vertex(*p, accent.gamma_multiply(0.38));
                under.colored_vertex(pos2(p.x, rect.bottom()), accent.gamma_multiply(0.03));
                if n >= 2 {
                    under.add_triangle(n - 2, n - 1, n);
                    under.add_triangle(n - 1, n, n + 1);
                }
            }
            painter.add(Shape::mesh(under));
            painter.add(Shape::line(points, Stroke::new(2.0_f32, accent)));
        }
        VisualiserStyle::Mirror => {
            // Every other bar, each way from the middle: room between them however many come.
            let half: Vec<f32> = bands.iter().step_by(2).copied().collect();
            let all: Vec<f32> = half.iter().rev().chain(half.iter()).copied().collect();
            let gap = rect.width() / all.len() as f32 * 0.4;
            let wide = ((rect.width() - gap * (all.len() - 1) as f32) / all.len() as f32).max(1.0);
            painter.line_segment([rect.left_center(), rect.right_center()], Stroke::new(1.0_f32, quiet));
            for (i, band) in all.iter().enumerate() {
                let tall = (rect.height() * band.clamp(0.0, 1.0)).max(2.0);
                let x = rect.left() + i as f32 * (wide + gap);
                let bar = Rect::from_min_size(pos2(x, rect.center().y - tall / 2.0), vec2(wide, tall));
                painter.rect_filled(bar, (wide / 2.0).min(8.0) as u8, accent.gamma_multiply(0.55 + 0.45 * band.clamp(0.0, 1.0)));
            }
        }
        VisualiserStyle::Dots => {
            let bands: Vec<f32> = bands.iter().step_by(2).copied().collect();
            let across = rect.width() / bands.len() as f32;
            let rows = (rect.height() / across.min(10.0)).floor().max(3.0) as usize;
            let step = rect.height() / rows as f32;
            let radius = across.min(step) * 0.34;
            for (i, band) in bands.iter().enumerate() {
                let lit = (band.clamp(0.0, 1.0) * rows as f32).round() as usize;
                for row in 0..rows {
                    let at = pos2(rect.left() + across * (i as f32 + 0.5), rect.bottom() - step * (row as f32 + 0.5));
                    let colour = if row < lit { accent.gamma_multiply(0.5 + 0.5 * row as f32 / rows as f32) } else { quiet };
                    painter.circle_filled(at, radius, colour);
                }
            }
        }
        VisualiserStyle::Ring => {
            let round: Vec<f32> = bands.iter().chain(bands.iter().rev()).copied().collect();
            let most = rect.width().min(rect.height()) / 2.0;
            let inner = most * 0.52;
            let middle = rect.center();
            painter.circle_stroke(middle, inner, Stroke::new(1.0_f32, quiet));
            // Two rays to a band where there are few, each between its neighbours, so it reads as a ring rather than as spikes.
            let rays = if round.len() < 40 { round.len() * 2 } else { round.len() };
            let thick = (std::f32::consts::TAU * inner / rays as f32 * 0.5).clamp(1.0, 5.0);
            for ray in 0..rays {
                let per = rays / round.len();
                let here = round[ray / per];
                let band = (if ray % per == 0 { here } else { (here + round[(ray / per + 1) % round.len()]) / 2.0 }).clamp(0.0, 1.0);
                let way = Vec2::angled(std::f32::consts::TAU * ray as f32 / rays as f32 - std::f32::consts::FRAC_PI_2);
                let reach = inner + (most - inner - thick) * band + thick;
                painter.line_segment([middle + way * inner, middle + way * reach], Stroke::new(thick, accent.gamma_multiply(0.5 + 0.5 * band)));
            }
        }
        _ => {}
    }
}

// --- The listener's own picture behind the pages ---

const PICTURE: &str = "page-picture";

/// Keeps the picture at `source` in `folder`, in place of any kept before, and answers where; an error saying why not.
pub fn keep_picture(source: &Path, folder: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(source).map_err(|_| "Noctorium could not read that file.".to_string())?;
    if bytes.len() > super::shadow::LARGEST {
        return Err("That picture is bigger than 25 MB.".into());
    }
    let kind = super::shadow::kind(&bytes).filter(|k| *k != "gif").ok_or("That is not a PNG, JPEG or WebP picture.")?;
    image::load_from_memory(&bytes).map_err(|_| "That picture could not be read.".to_string())?;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    forget_picture(folder);
    let kept = folder.join(format!("{PICTURE}.{kind}"));
    std::fs::write(&kept, &bytes).map_err(|e| e.to_string())?;
    Ok(kept)
}

pub fn forget_picture(folder: &Path) {
    for kind in ["png", "jpg", "webp"] {
        let _ = std::fs::remove_file(folder.join(format!("{PICTURE}.{kind}")));
    }
}

/// The picture at `path`, blurred by `blur` points, as a texture; None for no picture or one unreadable.
pub fn load_picture(ctx: &egui::Context, path: &str, blur: u32) -> Option<TextureHandle> {
    if path.is_empty() {
        return None;
    }
    let decoded = image::open(path).ok()?;
    // Blurred, it is done small, which is quick and looks the same; clear, it is kept large enough to fill a window.
    let side = if blur == 0 { 2400 } else { 640 };
    let decoded = if decoded.width().max(decoded.height()) > side { decoded.thumbnail(side, side) } else { decoded };
    let decoded = if blur == 0 { decoded } else { decoded.fast_blur(blur as f32 * decoded.width() as f32 / 1400.0) };
    let rgba = decoded.to_rgba8();
    let image = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
    Some(ctx.load_texture(PICTURE, image, egui::TextureOptions::LINEAR))
}

/// The picture filling the window, and the page's own colour over it, `dim` percent.
pub fn paint_picture(ctx: &egui::Context, picture: &TextureHandle, page: Color32, dim: u32) {
    let painter = ctx.layer_painter(egui::LayerId::background());
    let screen = ctx.screen_rect();
    let [w, h] = picture.size();
    let scale = (screen.width() / w as f32).max(screen.height() / h as f32);
    let shown = Rect::from_center_size(screen.center(), vec2(w as f32 * scale, h as f32 * scale));
    painter.image(picture.id(), shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    painter.rect_filled(screen, 0, page.gamma_multiply(dim.clamp(40, 95) as f32 / 100.0));
}

// --- The moving background ---

fn rgb_of(colour: Color32) -> u32 {
    u32::from_be_bytes([0, colour.r(), colour.g(), colour.b()])
}

/// Base's motes over [rect]: glows, dots and streaks.
pub fn paint_motes(painter: &egui::Painter, rect: Rect, motes: &[crate::customise::Mote]) {
    use crate::customise::MoteKind;
    let side = rect.width().min(rect.height());
    for m in motes {
        let colour = Color32::from_rgb((m.colour >> 16) as u8, (m.colour >> 8) as u8, m.colour as u8);
        let centre = rect.min + vec2(m.x * rect.width(), m.y * rect.height());
        let radius = m.radius * side;
        match m.kind {
            MoteKind::Glow => super::widgets::radial(painter, centre, vec2(radius, radius), colour, m.alpha),
            MoteKind::Dot => {
                painter.circle_filled(centre, radius.max(0.6), colour.gamma_multiply(m.alpha));
            }
            MoteKind::Streak => {
                painter.line_segment([centre, centre + vec2(-m.length * side * 0.15, m.length * side)], Stroke::new((radius * 2.0).max(1.0), colour.gamma_multiply(m.alpha)));
            }
        }
    }
}

/// [motion] over [rect] at this moment, in [accent] and [base]; while [moving] it asks to be drawn again in about a
/// thirtieth of a second, and otherwise stands still at its first moment.
#[allow(clippy::too_many_arguments)]
pub fn paint_motion(ctx: &egui::Context, painter: &egui::Painter, rect: Rect, motion: crate::customise::PageMotion, beat: f32, accent: Color32, base: Color32, moving: bool) {
    if motion == crate::customise::PageMotion::None {
        return;
    }
    let time = if moving { (ctx.input(|i| i.time) * 1000.0) as u64 } else { 0 };
    paint_motes(painter, rect, &crate::customise::motes(motion, time, 0, beat, rgb_of(accent), rgb_of(base)));
    if moving {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// How loud the music is just now, 0 to 1, from the player's own measure of it; 0 where there is none.
pub fn beat_of(analysis: Option<&crate::audio::Analysis>) -> f32 {
    analysis.and_then(|a| a.rms.iter().copied().reduce(f32::max)).unwrap_or(0.0).clamp(0.0, 1.0)
}
