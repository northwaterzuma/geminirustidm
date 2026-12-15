//! Design tokens for the IDM-classic light UI (and an optional dark variant).
//! All colours, spacing and type sizes live here so individual widgets never
//! hard-code theme-dependent values.

use crate::fonts::heading_font;
use eframe::egui::{
    Color32, Context, FontId, Margin, Rounding, Stroke, Style, TextStyle, Vec2, Visuals,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub elevated: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub grid: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub success: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub row_height: f32,
    pub header_height: f32,
    pub spacing: f32,
    pub radius: f32,
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

impl Theme {
    pub fn light() -> Self {
        Self {
            dark: false,
            bg: rgb(245, 246, 249),
            panel: rgb(255, 255, 255),
            elevated: rgb(255, 255, 255),
            text: rgb(31, 41, 55),
            muted: rgb(107, 114, 128),
            border: rgb(209, 213, 219),
            grid: rgb(229, 231, 235),
            accent: rgb(37, 99, 235),
            accent_hover: rgb(29, 78, 216),
            success: rgb(22, 163, 74),
            warn: rgb(217, 119, 6),
            danger: rgb(220, 38, 38),
            row_height: 26.0,
            header_height: 26.0,
            spacing: 8.0,
            radius: 6.0,
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: rgb(15, 23, 42),
            panel: rgb(30, 41, 59),
            elevated: rgb(51, 65, 85),
            text: rgb(226, 232, 240),
            muted: rgb(148, 163, 184),
            border: rgb(71, 85, 105),
            grid: rgb(51, 65, 85),
            accent: rgb(96, 165, 250),
            accent_hover: rgb(59, 130, 246),
            success: rgb(74, 222, 128),
            warn: rgb(251, 191, 36),
            danger: rgb(248, 113, 113),
            row_height: 26.0,
            header_height: 26.0,
            spacing: 8.0,
            radius: 6.0,
        }
    }

    pub fn for_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    pub fn state_color(&self, state: mdm_ipc::TaskState) -> Color32 {
        use mdm_ipc::TaskState::*;
        match state {
            Completed => self.success,
            Failed => self.danger,
            Cancelled => self.muted,
            AwaitingUser | HandoffPending => self.warn,
            Running | Resolving | Finishing => self.accent,
            Paused | Pausing => self.warn,
            Queued | Cancelling => self.muted,
        }
    }
}

/// Applies tokens to egui once. Idle repaint stays event-driven; this is style only.
pub fn apply(ctx: &Context, theme: Theme) {
    ctx.all_styles_mut(move |style: &mut Style| {
        style.spacing.item_spacing = Vec2::new(theme.spacing, theme.spacing * 0.75);
        style.spacing.window_margin = Margin::same(theme.spacing + 4.0);
        style.spacing.menu_margin = Margin::same(6.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.spacing.interact_size = Vec2::new(44.0, theme.row_height);
        style.spacing.indent = 12.0;

        style.text_styles.insert(TextStyle::Body, FontId::new(14.0, eframe::egui::FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Button, FontId::new(13.0, eframe::egui::FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Small, FontId::new(11.0, eframe::egui::FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Monospace, FontId::new(12.0, eframe::egui::FontFamily::Monospace));
        style.text_styles.insert(TextStyle::Heading, heading_font(18.0));

        let visuals: &mut Visuals = &mut style.visuals;
        visuals.dark_mode = theme.dark;
        visuals.override_text_color = Some(theme.text);
        visuals.panel_fill = theme.bg;
        visuals.window_fill = theme.panel;
        visuals.window_stroke = Stroke::new(1.0, theme.border);
        visuals.window_rounding = Rounding::same(theme.radius + 2.0);
        visuals.menu_rounding = Rounding::same(theme.radius);
        visuals.faint_bg_color = theme.grid;
        visuals.extreme_bg_color = if theme.dark { theme.bg } else { theme.elevated };
        visuals.code_bg_color = theme.grid;
        visuals.warn_fg_color = theme.warn;
        visuals.error_fg_color = theme.danger;
        visuals.striped = true;
        visuals.selection.bg_fill = theme.accent.gamma_multiply(0.22);
        visuals.selection.stroke = Stroke::new(1.0, theme.accent);
        visuals.widgets.noninteractive.bg_fill = theme.panel;
        visuals.widgets.noninteractive.weak_bg_fill = theme.panel;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, theme.border);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, theme.muted);
        visuals.widgets.inactive.bg_fill = theme.elevated;
        visuals.widgets.inactive.weak_bg_fill = theme.elevated;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, theme.border);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, theme.text);
        visuals.widgets.hovered.bg_fill = theme.accent.gamma_multiply(0.12);
        visuals.widgets.hovered.weak_bg_fill = theme.accent.gamma_multiply(0.12);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, theme.accent);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, theme.accent);
        visuals.widgets.active.bg_fill = theme.accent.gamma_multiply(0.2);
        visuals.widgets.active.weak_bg_fill = theme.accent.gamma_multiply(0.2);
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, theme.accent_hover);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, theme.accent_hover);
        visuals.widgets.open.bg_fill = theme.elevated;
        visuals.widgets.open.weak_bg_fill = theme.elevated;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0, theme.accent);
        visuals.widgets.open.fg_stroke = Stroke::new(1.0, theme.text);
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.rounding = Rounding::same(theme.radius);
            widget.expansion = 0.0;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themes_are_distinct_and_state_colours_are_defined() {
        let light = Theme::light();
        let dark = Theme::dark();
        assert_ne!(light.bg, dark.bg);
        assert_eq!(Theme::for_mode(false), light);
        assert_eq!(Theme::for_mode(true), dark);
        assert_ne!(
            light.state_color(mdm_ipc::TaskState::Completed),
            light.state_color(mdm_ipc::TaskState::Failed)
        );
    }

    #[test]
    fn apply_does_not_panic_on_a_fresh_context() {
        let ctx = Context::default();
        apply(&ctx, Theme::light());
        apply(&ctx, Theme::dark());
    }
}
