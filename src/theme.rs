//! Темы оформления (тёмная и светлая, строгая голубая), шрифты и общий стиль egui.

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub surface_hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub on_accent: Color32,
    pub success: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub track: Color32,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Цвет знака Xenon Helper: один синий, одинаковый в обеих темах (совпадает со значком .exe).
pub const LOGO: Color32 = rgb(0x2F80ED);

/// Строгие палитры: серые нейтральные поверхности и один голубой акцент.
/// Акцент только у главного действия, выбора и включённых переключателей.
pub fn palette(theme: Theme) -> Palette {
    match theme {
        Theme::Dark => Palette {
            bg: rgb(0x141415),
            sidebar: rgb(0x0F0F10),
            surface: rgb(0x19191B),
            surface_hover: rgb(0x1F1F21),
            border: rgb(0x29292C),
            border_strong: rgb(0x3A3A3E),
            text: rgb(0xEDEDED),
            muted: rgb(0xA1A1A6),
            faint: rgb(0x85858B),
            accent: rgb(0x6CB6FF),
            accent_hover: rgb(0x8AC5FF),
            accent_soft: rgb(0x232325),
            on_accent: rgb(0x07121F),
            success: rgb(0x9CD0FF),
            danger: rgb(0xE5484D),
            warning: rgb(0x7F9BB8),
            track: rgb(0x2E2E32),
        },
        Theme::Light => Palette {
            bg: rgb(0xFAFAFA),
            sidebar: rgb(0xF3F3F4),
            surface: rgb(0xFFFFFF),
            surface_hover: rgb(0xF7F7F8),
            border: rgb(0xE5E5E7),
            border_strong: rgb(0xD2D2D6),
            text: rgb(0x171717),
            muted: rgb(0x525252),
            faint: rgb(0x737373),
            accent: rgb(0x1F6FD6),
            accent_hover: rgb(0x1A5EB6),
            accent_soft: rgb(0xEFF0F2),
            on_accent: Color32::WHITE,
            success: rgb(0x1F6FD6),
            danger: rgb(0xDC2626),
            warning: rgb(0x4A6A8C),
            track: rgb(0xDEDEE2),
        },
    }
}

pub fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

pub fn icons() -> FontFamily {
    FontFamily::Name("icons".into())
}

/// Подключает системные шрифты Windows: Segoe UI для текста и Segoe Fluent Icons / MDL2 для значков.
/// Если какого-то шрифта нет, остаются встроенные шрифты egui.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()))
        .join("Fonts");
    let mut load = |key: &str, files: &[&str]| -> Vec<String> {
        for f in files {
            if let Ok(bytes) = std::fs::read(dir.join(f)) {
                fonts
                    .font_data
                    .insert(key.to_string(), FontData::from_owned(bytes).into());
                return vec![key.to_string()];
            }
        }
        Vec::new()
    };

    let regular = load("segoe", &["segoeui.ttf"]);
    let semi = load("segoe-semibold", &["seguisb.ttf", "segoeuib.ttf"]);
    let icon = load("segoe-icons", &["SegoeIcons.ttf", "segmdl2.ttf"]);

    let base = fonts.families[&FontFamily::Proportional].clone();
    let chain = |a: &[String], b: &[String]| -> Vec<String> {
        a.iter().chain(b).chain(base.iter()).cloned().collect()
    };
    let prop = chain(&regular, &[]);
    let semibold = chain(&semi, &regular);
    let icons = chain(&icon, &[]);

    fonts.families.insert(FontFamily::Proportional, prop);
    fonts.families.insert(self::semibold(), semibold);
    fonts.families.insert(self::icons(), icons);
    ctx.set_fonts(fonts);
}

/// Применяет тему к egui.
pub fn apply_style(ctx: &egui::Context, theme: Theme) {
    let p = palette(theme);
    let mut v = match theme {
        Theme::Dark => egui::Visuals::dark(),
        Theme::Light => egui::Visuals::light(),
    };
    v.panel_fill = p.bg;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.surface;
    v.faint_bg_color = p.surface_hover;
    v.window_stroke = Stroke::new(1.0_f32, p.border);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent.gamma_multiply(0.3);
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.inactive.bg_fill = p.track;
    v.widgets.inactive.weak_bg_fill = p.surface_hover;
    v.widgets.hovered.bg_fill = p.border_strong;
    v.widgets.active.bg_fill = p.accent;
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        s.interaction.selectable_labels = false;
        s.text_styles = [
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Heading, FontId::new(22.0, semibold())),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
    });
}
