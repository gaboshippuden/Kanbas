//! One look for Kanbas and the FigCraft editor inside it: Kanbas's palette (cool neutral greys,
//! indigo accent; dark or light by FigCraft's theme preference) is handed to FigCraft as its tokens
//! ([`fig_tokens`]), and egui's visuals are the ones FigCraft installs over them. The type is
//! Kanbas's: Inter as a variable font at its four weights (400/500/600/700), put in front of
//! FigCraft's own faces so its panels draw with it too, plus Kanbas's icon font (Lucide).

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Shadow, TextStyle,
    epaint::text::{FontTweak, VariationCoords},
};
use figcraft_ui_egui::theme::Tokens;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    // surfaces (deepest -> raised)
    /// Main content background (FigCraft's canvas colour).
    pub app: Color32,
    /// Top bars.
    pub header: Color32,
    /// Sidebar.
    pub inset: Color32,
    /// Cards, popovers, dialogs.
    pub raised: Color32,
    /// Hover fill for rows and icon buttons.
    pub hover: Color32,
    /// Selected row fill (sidebar, menus).
    pub selected: Color32,
    pub secondary: Color32,
    pub secondary_hover: Color32,
    // lines
    pub line: Color32,
    /// Slightly stronger border (buttons, pills, hovered cards).
    pub line_strong: Color32,
    /// Focused input border.
    pub line_focus: Color32,
    // text (bright -> faint)
    pub fg: Color32,
    pub fg_secondary: Color32,
    pub fg_muted: Color32,
    /// Meta text: counts, dates, small labels.
    pub fg_mono: Color32,
    pub fg_faint: Color32,
    // accents
    pub accent: Color32,
    pub accent_hover: Color32,
    /// Text/icon on an accent fill.
    pub accent_fg: Color32,
    /// Translucent accent fill (active filter).
    pub accent_soft: Color32,
    pub blue: Color32,
    pub yellow: Color32,
    /// Destructive actions, overdue dates, errors.
    pub danger: Color32,
    pub warning: Color32,
    pub success: Color32,
    /// Popover / dialog drop shadow.
    pub shadow: Color32,
    /// Modal backdrop.
    pub scrim: Color32,
}

impl Palette {
    /// The redesign's dark theme: cool neutral greys, indigo accent.
    pub fn dark() -> Self {
        Self {
            app: hex("#191A1D"),
            header: hex("#191A1D"),
            inset: hex("#1D1E21"),
            raised: hex("#232428"),
            hover: hex("#2A2B30"),
            selected: hex("#2C2D32"),
            secondary: hex("#26272B"),
            secondary_hover: hex("#2F3035"),
            line: hex("#2B2C30"),
            line_strong: hex("#37383E"),
            line_focus: hex("#5E6AD2"),
            fg: hex("#E6E6E9"),
            fg_secondary: hex("#C4C5CA"),
            fg_muted: hex("#8D8F97"),
            fg_mono: hex("#80828A"),
            fg_faint: hex("#5E6068"),
            accent: hex("#5E6AD2"),
            accent_hover: hex("#6E7AE0"),
            accent_fg: hex("#FFFFFF"),
            accent_soft: Color32::from_rgba_unmultiplied(94, 106, 210, 56),
            blue: hex("#4EA7FC"),
            yellow: hex("#F2C94C"),
            danger: hex("#EB5757"),
            warning: hex("#F2994A"),
            success: hex("#4CB782"),
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
            scrim: Color32::from_rgba_unmultiplied(0, 0, 0, 150),
        }
    }

    /// The same system in light: near-white neutrals, the same indigo.
    pub fn light() -> Self {
        Self {
            app: hex("#F7F7F8"),
            header: hex("#FFFFFF"),
            inset: hex("#FBFBFC"),
            raised: hex("#FFFFFF"),
            hover: hex("#EFEFF2"),
            selected: hex("#E9EAF7"),
            secondary: hex("#F2F2F5"),
            secondary_hover: hex("#E8E8EC"),
            line: hex("#E4E4E8"),
            line_strong: hex("#D6D6DC"),
            line_focus: hex("#5E6AD2"),
            fg: hex("#1B1C1F"),
            fg_secondary: hex("#3C3D42"),
            fg_muted: hex("#6B6D75"),
            fg_mono: hex("#7C7E86"),
            fg_faint: hex("#A2A4AB"),
            accent: hex("#5E6AD2"),
            accent_hover: hex("#4F5BC4"),
            accent_fg: hex("#FFFFFF"),
            accent_soft: Color32::from_rgba_unmultiplied(94, 106, 210, 40),
            blue: hex("#2F80ED"),
            yellow: hex("#D9A400"),
            danger: hex("#E5484D"),
            warning: hex("#E8833A"),
            success: hex("#2E9E6A"),
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 40),
            scrim: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
        }
    }

    pub fn for_dark(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    pub fn popover_shadow(&self) -> Shadow {
        Shadow { offset: [0, 8], blur: 24, spread: 0, color: self.shadow }
    }
}

/// FigCraft's tokens built from Kanbas's palette (`theme::set_host_tokens`): FigCraft's editor
/// takes Kanbas's colours. Roles Kanbas has no colour for (components, guides, padding grips) keep
/// FigCraft's.
pub fn fig_tokens(dark: bool) -> Tokens {
    let p = Palette::for_dark(dark);
    let base = if dark { Tokens::figcraft_dark() } else { Tokens::figcraft_light() };
    let (accent_text, selected_row, selected_row_child, text_secondary, text_tertiary, canvas) = if dark {
        (hex("#8C95EC"), hex("#2A2D4A"), hex("#24263A"), hex("#A1A3AA"), hex("#74767E"), hex("#161719"))
    } else {
        (hex("#4A55C0"), hex("#E6E8FA"), hex("#F1F2FC"), hex("#5F6169"), hex("#80828A"), hex("#F2F2F4"))
    };
    Tokens {
        dark,
        bg: p.inset,
        panel: p.inset,
        canvas,
        border: p.line,
        border_strong: p.line_strong,
        text: p.fg,
        text_secondary,
        text_tertiary,
        icon: p.fg,
        icon_secondary: text_secondary,
        hover: p.hover,
        pressed: p.secondary_hover,
        field: p.secondary,
        field_hover_border: p.line_strong,
        accent: p.accent,
        accent_hover: p.accent_hover,
        accent_on: p.accent_fg,
        accent_text,
        selected_row,
        selected_row_child,
        danger: p.danger,
        success: p.success,
        warning: p.yellow,
        tab_bar: p.app,
        tab_active: p.inset,
        shadow: p.shadow,
        menu: if dark { p.raised } else { hex("#1B1C1F") },
        menu_text: if dark { p.fg } else { hex("#FFFFFF") },
        menu_dim: p.fg_muted,
        focus: p.accent,
        ..base
    }
}

/// FigCraft's visuals and style over Kanbas's tokens (fonts are installed once by
/// [`crate::fig::FigHost::new`]). Returns Kanbas's palette.
pub fn apply(ctx: &egui::Context, dark: bool) -> Palette {
    let tokens = if dark { Tokens::dark() } else { Tokens::light() };
    figcraft_ui_egui::theme::apply(ctx, tokens);
    // Kanbas's own screens keep Kanbas's text sizes (FigCraft's panels are laid out for 11 pt).
    ctx.global_style_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, sans(18.0, Weight::Semibold)),
            (TextStyle::Body, sans(13.0, Weight::Regular)),
            (TextStyle::Button, sans(13.0, Weight::Medium)),
            (TextStyle::Small, sans(12.0, Weight::Regular)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
    });
    Palette::for_dark(dark)
}

// ── Shape ────────────────────────────────────────────────────────────────

/// Small controls: buttons, inputs, rows, pills, swatches (FigCraft's widget radius).
pub const R_SM: CornerRadius = CornerRadius::same(5);
/// Cards, popovers, toolbars.
pub const R_MD: CornerRadius = CornerRadius::same(8);
/// Dialogs and large tiles (FigCraft's window radius).
pub const R_LG: CornerRadius = CornerRadius::same(13);

/// Parse `#RRGGBB`. Falls back to magenta so bad data is visible, not fatal.
pub fn hex(s: &str) -> Color32 {
    parse_hex(s).unwrap_or(Color32::from_rgb(255, 0, 255))
}

pub fn parse_hex(s: &str) -> Option<Color32> {
    let s = s.trim_start_matches('#');
    if s.len() == 6
        && let Ok(v) = u32::from_str_radix(s, 16)
    {
        return Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8));
    }
    None
}

// ── Type ─────────────────────────────────────────────────────────────────

/// Inter's weights, each an instance of the variable font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

const INTER: &[u8] = include_bytes!("../assets/fonts/Inter.ttf");
const LUCIDE: &[u8] = include_bytes!("../assets/fonts/lucide.ttf");

/// Families used by rich text (descriptions).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextFace {
    /// The UI font; italic is synthetic.
    Sans,
}

impl TextFace {
    pub fn font(self, size: f32, bold: bool, _italic: bool) -> FontId {
        match self {
            TextFace::Sans => sans(size, if bold { Weight::Semibold } else { Weight::Regular }),
        }
    }

    /// Whether italics must be faked (slanted) by the layout.
    pub fn synthetic_italic(self) -> bool {
        true
    }
}

/// Inter at `size` and weight `w`. Regular is the proportional family and semibold FigCraft's
/// `semibold` family (both start with Kanbas's Inter instances, [`add_host_fonts`]).
pub fn sans(size: f32, w: Weight) -> FontId {
    match w {
        Weight::Regular => FontId::proportional(size),
        Weight::Medium => FontId::new(size, FontFamily::Name("inter-500".into())),
        Weight::Semibold => figcraft_ui_egui::theme::semibold(size),
        Weight::Bold => FontId::new(size, FontFamily::Name("inter-700".into())),
    }
}

/// Small meta text (counts, dates, labels).
pub fn meta(size: f32) -> FontId {
    sans(size + 1.5, Weight::Regular)
}

/// Lucide icon font. Use with the codepoints in [`crate::widgets::icon`].
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// The variable Inter instanced at `wght`.
fn inter(wght: f32) -> Arc<FontData> {
    let tweak = FontTweak { coords: VariationCoords::new([(b"wght", wght)]), ..Default::default() };
    Arc::new(FontData::from_static(INTER).tweak(tweak))
}

/// Kanbas's faces in FigCraft's font definitions (`theme::set_host_fonts`, run on every install):
/// Inter at 400/500/600/700 in front of each family (so FigCraft's panels use them too, with its
/// script fallbacks behind), and the Lucide icons.
pub fn add_host_fonts(fonts: &mut FontDefinitions) {
    for (name, wght) in [("kanbas-inter-400", 400.0), ("kanbas-inter-500", 500.0), ("kanbas-inter-600", 600.0), ("kanbas-inter-700", 700.0)] {
        fonts.font_data.insert(name.to_owned(), inter(wght));
    }
    let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let front = |first: &str, rest: &[String]| {
        let mut v = vec![first.to_owned()];
        v.extend(rest.iter().cloned());
        v
    };
    let semibold = fonts.families.get(&FontFamily::Name("semibold".into())).cloned().unwrap_or_else(|| base.clone());
    fonts.families.insert(FontFamily::Proportional, front("kanbas-inter-400", &base));
    fonts.families.insert(FontFamily::Name("semibold".into()), front("kanbas-inter-600", &semibold));
    fonts.families.insert(FontFamily::Name("inter-500".into()), front("kanbas-inter-500", &base));
    fonts.families.insert(FontFamily::Name("inter-700".into()), front("kanbas-inter-700", &semibold));
    fonts.font_data.insert("lucide".to_owned(), Arc::new(FontData::from_static(LUCIDE)));
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["lucide".to_owned()]);
}
