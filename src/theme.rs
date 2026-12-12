use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};
use std::sync::Arc;

pub const APP_BACKGROUND: Color32 = Color32::from_rgb(22, 27, 30);
pub const PANEL: Color32 = Color32::from_rgb(31, 38, 42);
pub const INK: Color32 = Color32::from_rgb(242, 240, 233);
pub const MUTED: Color32 = Color32::from_rgb(174, 182, 180);
pub const HAIRLINE: Color32 = Color32::from_rgb(65, 75, 77);
pub const ACCENT: Color32 = Color32::from_rgb(224, 185, 125);
pub const PAPER: Color32 = Color32::from_rgb(247, 244, 235);
pub const PAPER_INK: Color32 = Color32::from_rgb(41, 46, 45);
pub const PAPER_MUTED: Color32 = Color32::from_rgb(95, 102, 98);
pub const MEASURE_WARNING: Color32 = Color32::from_rgb(255, 232, 232);

pub fn music_font() -> FontFamily {
    FontFamily::Name("leland".into())
}

pub fn apply(context: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "leland".to_owned(),
        Arc::new(egui::FontData::from_static(include_bytes!(env!(
            "LELAND_FONT_PATH"
        )))),
    );
    fonts
        .families
        .insert(music_font(), vec!["leland".to_owned()]);
    context.set_fonts(fonts);

    let mut visuals = Visuals::dark();
    visuals.panel_fill = APP_BACKGROUND;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(22, 28, 31);
    visuals.faint_bg_color = PANEL;
    visuals.override_text_color = None;
    visuals.hyperlink_color = ACCENT;
    visuals.window_stroke = Stroke::new(1.0, HAIRLINE);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.selection.bg_fill = Color32::from_rgb(87, 107, 99);
    visuals.selection.stroke = Stroke::new(1.0, INK);

    for (widget, fill, border) in [
        (&mut visuals.widgets.noninteractive, PANEL, HAIRLINE),
        (
            &mut visuals.widgets.inactive,
            Color32::from_rgb(48, 57, 59),
            HAIRLINE,
        ),
        (
            &mut visuals.widgets.hovered,
            Color32::from_rgb(64, 77, 77),
            ACCENT,
        ),
        (
            &mut visuals.widgets.active,
            Color32::from_rgb(76, 91, 87),
            ACCENT,
        ),
        (
            &mut visuals.widgets.open,
            Color32::from_rgb(64, 77, 77),
            ACCENT,
        ),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, border);
        widget.fg_stroke = Stroke::new(1.0, INK);
        widget.corner_radius = CornerRadius::same(6);
    }

    context.set_visuals_of(egui::Theme::Dark, visuals);
    context.set_theme(egui::ThemePreference::Dark);
    context.style_mut_of(egui::Theme::Dark, |style| {
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.interact_size.y = 32.0;
        style.spacing.window_margin = egui::Margin::same(16);
        style.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(23.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(15.0, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(14.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(12.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(14.0, FontFamily::Monospace),
            ),
        ]
        .into();
    });
}

pub fn paper_visuals() -> Visuals {
    let mut visuals = Visuals::light();
    visuals.override_text_color = None;
    visuals.extreme_bg_color = Color32::WHITE;
    visuals.selection.bg_fill = Color32::from_rgb(210, 223, 212);
    visuals.selection.stroke = Stroke::new(1.0, Color32::from_rgb(71, 106, 88));
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.fg_stroke = Stroke::new(1.0, PAPER_INK);
        widget.corner_radius = CornerRadius::same(5);
    }
    visuals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_theme_remains_active_when_system_prefers_light() {
        let context = egui::Context::default();
        apply(&context);
        let mut output = context.run_ui(
            egui::RawInput {
                system_theme: Some(egui::Theme::Light),
                ..Default::default()
            },
            |_| {},
        );
        output.textures_delta.clear();

        assert_eq!(context.theme(), egui::Theme::Dark);
        assert!(context.global_style().visuals.dark_mode);
        assert_eq!(context.global_style().visuals.panel_fill, APP_BACKGROUND);
    }

    #[test]
    fn leland_font_contains_duration_glyphs() {
        let context = egui::Context::default();
        apply(&context);
        let mut output = context.run_ui(Default::default(), |ui| {
            ui.fonts_mut(|fonts| {
                let font = FontId::new(24.0, music_font());
                for glyph in [
                    '\u{e1d2}', '\u{e1d3}', '\u{e1d5}', '\u{e1d7}', '\u{e1d9}', '\u{e1db}',
                    '\u{e1e7}', '\u{e260}', '\u{e262}', '\u{e4c4}', '\u{e53e}', '\u{e870}',
                    '\u{e871}',
                ] {
                    assert!(fonts.has_glyph(&font, glyph), "Leland missing {glyph:?}");
                }
            });
        });
        output.textures_delta.clear();
    }
}
