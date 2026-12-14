//! Small shared widgets, the same as Notefy's: icon buttons and truncated labels.

use crate::theme::DARK;
use eframe::egui::{
    self, Color32, FontId, Galley,
    text::{LayoutJob, TextWrapping},
};
use std::sync::Arc;

/// Size of a toolbar icon button.
pub(crate) const ICON_BTN: f32 = 28.0;

/// Square icon button placed in the layout. `on` = highlighted (toggled on).
pub(crate) fn icon_button(ui: &mut egui::Ui, icon: &str, tip: &str, on: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(ICON_BTN), egui::Sense::click());
    paint_icon(ui, rect, &resp, icon, on);
    resp.on_hover_text(tip)
}

/// Icon button over a rect that is already laid out (it does not move the
/// layout cursor, unlike `allocate_rect`). `id` must be stable between frames.
pub(crate) fn icon_button_at(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    icon: &str,
    tip: &str,
    on: bool,
) -> egui::Response {
    let resp = ui.interact(rect, id, egui::Sense::click());
    paint_icon(ui, rect, &resp, icon, on);
    resp.on_hover_text(tip)
}

/// Notefy's icon button look: muted, lit on hover. Dimmed when disabled.
fn paint_icon(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response, icon: &str, on: bool) {
    let p = &DARK;
    let enabled = ui.is_enabled();
    let hot = enabled && (on || resp.hovered());
    if hot {
        ui.painter().rect_filled(rect, 4.0, p.surface);
    }
    let color = if !enabled {
        p.muted.gamma_multiply(0.35)
    } else if hot {
        p.text
    } else {
        p.muted
    };
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        FontId::proportional(16.0),
        color,
    );
}

/// Single-line text cut off with "…" when wider than `max_w`.
pub(crate) fn truncated(
    ui: &egui::Ui,
    text: &str,
    size: f32,
    color: Color32,
    max_w: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.into(), FontId::proportional(size), color);
    job.wrap = TextWrapping::truncate_at_width(max_w.max(1.0));
    ui.fonts_mut(|f| f.layout_job(job))
}
