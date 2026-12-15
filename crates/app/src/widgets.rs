//! Small self-drawn egui widgets. No HTML/CSS, no embedded browser engine:
//! everything here is `Painter` + `LayoutJob` on egui's retained text cache.

use crate::ui_theme::Theme;
use eframe::egui::{
    Align2, Button, Color32, Context, FontId, Frame, Margin, Rect, RichText, Rounding, Sense,
    Shape, Stroke, Ui, Vec2,
};
use mdm_ipc::{TaskSnapshot, TaskState};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub kind: ToastKind,
    created: Instant,
}

#[derive(Debug, Default, Clone)]
pub struct ToastQueue {
    items: Vec<Toast>,
}

impl ToastQueue {
    pub fn push(&mut self, message: impl Into<String>, kind: ToastKind) {
        self.items.push(Toast {
            message: message.into(),
            kind,
            created: Instant::now(),
        });
        if self.items.len() > 4 {
            self.remove(0);
        }
    }

    fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
        }
    }

    /// Paints a stack in the top-right corner without stealing input focus.
    pub fn show(&mut self, ctx: &Context, theme: &Theme) {
        let now = Instant::now();
        self.items
            .retain(|item| now.duration_since(item.created) < Duration::from_secs(4));
        if self.items.is_empty() {
            return;
        }
        eframe::egui::Area::new("rustcatch-toasts".into())
            .anchor(Align2::RIGHT_TOP, Vec2::new(-12.0, 12.0))
            .order(eframe::egui::Order::Foreground)
            .show(ctx, |ui| {
                for item in &self.items {
                    let color = match item.kind {
                        ToastKind::Info => theme.accent,
                        ToastKind::Success => theme.success,
                        ToastKind::Error => theme.danger,
                    };
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(320.0, 40.0),
                        Sense::hover(),
                    );
                    let painter = ui.painter();
                    painter.add(Shape::rect_filled(
                        rect,
                        Rounding::same(theme.radius),
                        theme.elevated,
                    ));
                    painter.add(Shape::rect_filled(
                        Rect::from_min_size(rect.min, Vec2::new(4.0, rect.height())),
                        Rounding::same(2.0),
                        color,
                    ));
                    painter.text(
                        rect.center() + Vec2::new(6.0, 0.0),
                        Align2::CENTER_CENTER,
                        &item.message,
                        FontId::new(13.0, eframe::egui::FontFamily::Proportional),
                        theme.text,
                    );
                    ui.add_space(8.0);
                }
            });
    }
}

pub fn card(theme: &Theme) -> Frame {
    Frame::none()
        .fill(theme.panel)
        .stroke(Stroke::new(1.0, theme.border))
        .rounding(Rounding::same(theme.radius))
        .inner_margin(Margin::same(10.0))
}

pub fn section(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(title)
            .font(crate::fonts::heading_font(15.0))
            .color(theme.text),
    );
    ui.add_space(4.0);
}

/// Compact state pill: colour comes from theme tokens, not hard-coded per call site.
pub fn status_badge(ui: &mut Ui, theme: &Theme, state: TaskState) {
    let label = format!("{:?}", state);
    let font = FontId::new(11.0, eframe::egui::FontFamily::Proportional);
    let width = ui.fonts(|fonts| fonts.glyph_width(&font, 'M')) * (label.chars().count() as f32);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(width + 14.0, 20.0),
        eframe::egui::Sense::hover(),
    );
    let color = theme.state_color(state);
    let painter = ui.painter();
    painter.add(Shape::rect_filled(
        rect,
        Rounding::same(10.0),
        color.gamma_multiply(if theme.dark { 0.25 } else { 0.12 }),
    ));
    painter.text(rect.center(), Align2::CENTER_CENTER, &label, font, color);
}

/// Progress bar with the percentage drawn inside; works when total size is unknown.
pub fn progress(ui: &mut Ui, theme: &Theme, ratio: Option<f64>, width: f32) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(width.max(60.0), 16.0),
        eframe::egui::Sense::hover(),
    );
    let painter = ui.painter();
    painter.add(Shape::rect_filled(
        rect,
        Rounding::same(8.0),
        theme.grid,
    ));
    let fraction = ratio.unwrap_or(0.0).clamp(0.0, 1.0) as f32;
    if fraction > 0.0 {
        let mut filled = rect;
        filled.max.x = rect.min.x + rect.width() * fraction;
        painter.add(Shape::rect_filled(
            filled,
            Rounding::same(8.0),
            theme.accent,
        ));
    }
    let text = match ratio {
        Some(value) if value.is_finite() => format!("{:.0}%", (value * 100.0).clamp(0.0, 100.0)),
        _ => "—".to_string(),
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::new(10.0, eframe::egui::FontFamily::Proportional),
        if theme.dark { theme.text } else { theme.panel },
    );
}

pub fn toolbar_button(ui: &mut Ui, theme: &Theme, label: &str, enabled: bool) -> bool {
    let button = Button::new(RichText::new(label).color(theme.text))
        .rounding(Rounding::same(theme.radius))
        .fill(theme.elevated)
        .stroke(Stroke::new(1.0, theme.border));
    ui.add_enabled(enabled, button).clicked()
}

pub fn primary_button(ui: &mut Ui, theme: &Theme, label: &str, enabled: bool) -> bool {
    let button = Button::new(RichText::new(label).color(Color32::WHITE))
        .rounding(Rounding::same(theme.radius))
        .fill(theme.accent)
        .stroke(Stroke::new(1.0, theme.accent_hover));
    ui.add_enabled(enabled, button).clicked()
}

pub fn detail_row(ui: &mut Ui, theme: &Theme, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(Vec2::new(76.0, 0.0), egui::Label::new(RichText::new(label).color(theme.muted)));
        ui.label(RichText::new(value).color(theme.text).monospace());
    });
}

pub fn empty_state(ui: &mut Ui, theme: &Theme, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(36.0);
        ui.label(
            RichText::new(title)
                .font(crate::fonts::heading_font(20.0))
                .color(theme.muted),
        );
        ui.add_space(6.0);
        ui.label(RichText::new(hint).color(theme.muted).small());
        ui.add_space(36.0);
    });
}

pub fn task_summary(snapshot: &TaskSnapshot) -> String {
    format!(
        "{} · {}",
        snapshot.display_name,
        snapshot.source_display
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_queue_keeps_only_recent_four() {
        let mut queue = ToastQueue::default();
        for i in 0..6 {
            queue.push(format!("msg-{}", i), ToastKind::Info);
        }
        assert_eq!(queue.items.len(), 4);
        assert_eq!(queue.items[0].message, "msg-2");
    }
}
