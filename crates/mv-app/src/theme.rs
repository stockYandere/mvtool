//! Fonts (Korean-capable) and colours.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily};

pub const ACCENT: Color32 = Color32::from_rgb(214, 255, 102);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(120, 150, 50);
pub const PANEL: Color32 = Color32::from_rgb(24, 26, 30);
pub const TRACK: Color32 = Color32::from_rgb(34, 37, 43);
pub const SCENE: Color32 = Color32::from_rgb(52, 70, 96);
pub const LYRIC: Color32 = Color32::from_rgb(88, 70, 120);
pub const OVERLAY: Color32 = Color32::from_rgb(120, 84, 60);
pub const MUSIC: Color32 = Color32::from_rgb(46, 100, 80);
pub const MUTED: Color32 = Color32::from_rgb(140, 145, 155);
pub const DANGER: Color32 = Color32::from_rgb(255, 110, 110);

static FONT: &[u8] = include_bytes!("../../../assets/fonts/NanumGothic-Regular.ttf");

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("nanum".into(), FontData::from_static(FONT).into());
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(family).or_default().insert(0, "nanum".into());
    }
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.visuals.panel_fill = PANEL;
        style.visuals.selection.bg_fill = ACCENT_DIM;
        style.visuals.selection.stroke.color = ACCENT;
        style.visuals.widgets.hovered.corner_radius = 6.into();
        style.visuals.widgets.inactive.corner_radius = 6.into();
        style.visuals.widgets.active.corner_radius = 6.into();
    });
}

/// A filled call-to-action button.
pub fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(text).color(Color32::BLACK).strong()).fill(ACCENT)
}
