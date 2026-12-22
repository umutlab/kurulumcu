//! Renkler ve yazı tipleri. Palet İznik çinisinden gelir: kobalt, turkuaz, mercan kırmızısı.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
    Theme, Visuals,
};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub ground: Color32,
    pub surface: Color32,
    /// Üzerine gelinen satır.
    pub hover: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub muted: Color32,
    /// Ana düğme ve seçim dolgusu; üstündeki yazı beyazdır.
    pub cobalt: Color32,
    pub link: Color32,
    pub turquoise: Color32,
    pub coral: Color32,
}

const LIGHT: Palette = Palette {
    ground: Color32::from_rgb(0xEE, 0xF3, 0xF9),
    surface: Color32::WHITE,
    hover: Color32::from_rgb(0xE1, 0xEA, 0xF8),
    line: Color32::from_rgb(0xCF, 0xDA, 0xE8),
    ink: Color32::from_rgb(0x14, 0x23, 0x3B),
    muted: Color32::from_rgb(0x52, 0x63, 0x7C),
    cobalt: Color32::from_rgb(0x1F, 0x47, 0xB5),
    link: Color32::from_rgb(0x1F, 0x47, 0xB5),
    turquoise: Color32::from_rgb(0x0B, 0x72, 0x7B),
    coral: Color32::from_rgb(0xB8, 0x30, 0x1B),
};

const DARK: Palette = Palette {
    ground: Color32::from_rgb(0x12, 0x1C, 0x30),
    surface: Color32::from_rgb(0x1A, 0x27, 0x40),
    hover: Color32::from_rgb(0x24, 0x34, 0x54),
    line: Color32::from_rgb(0x32, 0x43, 0x62),
    ink: Color32::from_rgb(0xE8, 0xEE, 0xF7),
    muted: Color32::from_rgb(0xA3, 0xB2, 0xCA),
    cobalt: Color32::from_rgb(0x41, 0x69, 0xE0),
    link: Color32::from_rgb(0x93, 0xB1, 0xFF),
    turquoise: Color32::from_rgb(0x5E, 0xD6, 0xD8),
    coral: Color32::from_rgb(0xFF, 0x93, 0x7E),
};

pub fn palette(ui: &egui::Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals_of(Theme::Light, visuals(Visuals::light(), LIGHT));
    ctx.set_visuals_of(Theme::Dark, visuals(Visuals::dark(), DARK));
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, semibold(20.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(13.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.icon_width = 18.0;
        // Seçilebilir yazı, satıra yapılan tıklamayı yutar. Hata metinleri ayrıca seçilebilir.
        style.interaction.selectable_labels = false;
    });
}

/// Windows'un kendi yazı tipi exe'ye eklenmez, diskten okunur. Bulunamazsa egui'ninki kullanılır.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut semibold = fonts.families[&FontFamily::Proportional].clone();
    let directory = std::env::var_os("SystemRoot").map(|root| PathBuf::from(root).join("Fonts"));
    let mut load = |file: &str| {
        let bytes = std::fs::read(directory.as_ref()?.join(file)).ok()?;
        fonts
            .font_data
            .insert(file.to_owned(), Arc::new(FontData::from_owned(bytes)));
        Some(file.to_owned())
    };
    let regular = load("segoeui.ttf");
    let strong = load("seguisb.ttf").or_else(|| regular.clone());
    if let Some(name) = regular {
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, name);
    }
    if let Some(name) = strong {
        semibold.insert(0, name);
    }
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), semibold);
    fonts
}

fn visuals(mut v: Visuals, p: Palette) -> Visuals {
    v.panel_fill = p.ground;
    v.window_fill = p.surface;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.extreme_bg_color = p.surface;
    v.hyperlink_color = p.link;
    v.error_fg_color = p.coral;
    v.weak_text_color = Some(p.muted);
    v.selection.bg_fill = p.cobalt;
    v.selection.stroke = Stroke::new(1.5, Color32::WHITE);

    let w = &mut v.widgets;
    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.corner_radius = CornerRadius::same(5);
        state.fg_stroke = Stroke::new(1.5, p.ink);
        state.expansion = 0.0;
    }
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    w.inactive.bg_fill = p.surface;
    w.inactive.weak_bg_fill = p.surface;
    w.inactive.bg_stroke = Stroke::new(1.0, p.line);
    for state in [&mut w.hovered, &mut w.active, &mut w.open] {
        state.bg_fill = p.surface;
        state.weak_bg_fill = p.surface;
        state.bg_stroke = Stroke::new(1.5, p.link);
    }
    v
}
