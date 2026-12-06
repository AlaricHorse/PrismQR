use egui::{vec2, Color32, Context, Rounding, Shadow, Stroke, Visuals};

/// Interpolação linear segura entre duas cores pré-multiplicadas do egui (sem dupla pré-multiplicação)
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let r = (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8;
    let bl = (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8;
    let al = (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(r, g, bl, al)
}

/// Temas alternáveis pelo usuário (botão Sol / Lua)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserTheme {
    Dark,
    Light,
}

impl UserTheme {
    pub fn toggle(&mut self) {
        *self = match self {
            UserTheme::Dark => UserTheme::Light,
            UserTheme::Light => UserTheme::Dark,
        };
    }
}

/// Temas sazonais exclusivos do desenvolvedor (não aparecem no botão do usuário)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SeasonalTheme {
    None,
    Natal,
}

/// Controle exclusivo do dev para futuros builds comemorativos
pub const ACTIVE_SEASONAL_THEME: SeasonalTheme = SeasonalTheme::None;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_window: Color32,
    pub bg_titlebar: Color32,
    pub bg_sidebar: Color32,
    pub bg_card: Color32,
    pub bg_card_elevated: Color32,
    pub bg_input: Color32,
    pub bg_pill: Color32,
    pub bg_pill_hover: Color32,
    pub border_subtle: Color32,
    pub border_divider: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub text_placeholder: Color32,
    // Gradiente intenso de 3 paradas
    pub grad_start: Color32,
    pub grad_mid: Color32,
    pub grad_end: Color32,
    // Estados
    pub status_green: Color32,
    pub status_green_bg: Color32,
    pub status_amber: Color32,
    pub status_amber_bg: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub card_shadow: Shadow,
}

impl Palette {
    pub fn from_themes(user: UserTheme, seasonal: SeasonalTheme) -> Self {
        let mut p = match user {
            // Paleta Obsidian-Indigo profunda com superfícies arroxeadas sutis
            UserTheme::Dark => Self {
                bg_window: Color32::from_rgb(10, 9, 18),
                bg_titlebar: Color32::from_rgb(8, 7, 15),
                bg_sidebar: Color32::from_rgb(14, 12, 24),
                bg_card: Color32::from_rgb(18, 16, 32),
                bg_card_elevated: Color32::from_rgb(26, 23, 45),
                bg_input: Color32::from_rgb(11, 10, 20),
                bg_pill: Color32::from_rgb(24, 21, 42),
                bg_pill_hover: Color32::from_rgb(35, 30, 60),
                border_subtle: Color32::from_rgb(40, 35, 68),
                border_divider: Color32::from_rgb(30, 26, 52),
                text_primary: Color32::from_rgb(244, 243, 252),
                text_secondary: Color32::from_rgb(174, 169, 206),
                text_muted: Color32::from_rgb(114, 108, 150),
                text_placeholder: Color32::from_rgb(88, 83, 118),
                grad_start: Color32::from_rgb(0, 140, 255),
                grad_mid: Color32::from_rgb(134, 42, 255),
                grad_end: Color32::from_rgb(245, 36, 214),
                status_green: Color32::from_rgb(52, 211, 153),
                status_green_bg: Color32::from_rgba_unmultiplied(52, 211, 153, 26),
                status_amber: Color32::from_rgb(251, 191, 36),
                status_amber_bg: Color32::from_rgba_unmultiplied(251, 191, 36, 24),
                danger: Color32::from_rgb(248, 113, 113),
                danger_bg: Color32::from_rgba_unmultiplied(239, 68, 68, 42),
                card_shadow: Shadow {
                    offset: vec2(0.0, 6.0),
                    blur: 18.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha(70),
                },
            },
            // Paleta Claro Lavanda limpa com contraste nítido
            UserTheme::Light => Self {
                bg_window: Color32::from_rgb(244, 243, 250),
                bg_titlebar: Color32::from_rgb(237, 235, 247),
                bg_sidebar: Color32::from_rgb(239, 237, 249),
                bg_card: Color32::from_rgb(255, 255, 255),
                bg_card_elevated: Color32::from_rgb(248, 246, 254),
                bg_input: Color32::from_rgb(248, 247, 253),
                bg_pill: Color32::from_rgb(235, 232, 248),
                bg_pill_hover: Color32::from_rgb(223, 218, 244),
                border_subtle: Color32::from_rgb(222, 217, 242),
                border_divider: Color32::from_rgb(226, 222, 244),
                text_primary: Color32::from_rgb(26, 20, 52),
                text_secondary: Color32::from_rgb(82, 72, 122),
                text_muted: Color32::from_rgb(134, 125, 168),
                text_placeholder: Color32::from_rgb(154, 148, 180),
                grad_start: Color32::from_rgb(64, 46, 255),
                grad_mid: Color32::from_rgb(142, 34, 255),
                grad_end: Color32::from_rgb(232, 38, 218),
                status_green: Color32::from_rgb(16, 185, 129),
                status_green_bg: Color32::from_rgba_unmultiplied(16, 185, 129, 24),
                status_amber: Color32::from_rgb(217, 119, 6),
                status_amber_bg: Color32::from_rgba_unmultiplied(217, 119, 6, 22),
                danger: Color32::from_rgb(220, 38, 38),
                danger_bg: Color32::from_rgba_unmultiplied(220, 38, 38, 28),
                card_shadow: Shadow {
                    offset: vec2(0.0, 6.0),
                    blur: 18.0,
                    spread: 0.0,
                    color: Color32::from_rgba_unmultiplied(98, 72, 180, 20),
                },
            },
        };

        if let SeasonalTheme::Natal = seasonal {
            p.grad_start = Color32::from_rgb(225, 29, 72);
            p.grad_mid = Color32::from_rgb(239, 68, 68);
            p.grad_end = Color32::from_rgb(16, 185, 129);
        }

        p
    }

    /// Interpola suavemente entre Dark (t = 0.0) e Light (t = 1.0)
    pub fn interpolated(light_t: f32, seasonal: SeasonalTheme) -> Self {
        let dark = Self::from_themes(UserTheme::Dark, seasonal);
        let light = Self::from_themes(UserTheme::Light, seasonal);

        if light_t <= 0.001 {
            return dark;
        }
        if light_t >= 0.999 {
            return light;
        }

        Self {
            bg_window: lerp_color(dark.bg_window, light.bg_window, light_t),
            bg_titlebar: lerp_color(dark.bg_titlebar, light.bg_titlebar, light_t),
            bg_sidebar: lerp_color(dark.bg_sidebar, light.bg_sidebar, light_t),
            bg_card: lerp_color(dark.bg_card, light.bg_card, light_t),
            bg_card_elevated: lerp_color(dark.bg_card_elevated, light.bg_card_elevated, light_t),
            bg_input: lerp_color(dark.bg_input, light.bg_input, light_t),
            bg_pill: lerp_color(dark.bg_pill, light.bg_pill, light_t),
            bg_pill_hover: lerp_color(dark.bg_pill_hover, light.bg_pill_hover, light_t),
            border_subtle: lerp_color(dark.border_subtle, light.border_subtle, light_t),
            border_divider: lerp_color(dark.border_divider, light.border_divider, light_t),
            text_primary: lerp_color(dark.text_primary, light.text_primary, light_t),
            text_secondary: lerp_color(dark.text_secondary, light.text_secondary, light_t),
            text_muted: lerp_color(dark.text_muted, light.text_muted, light_t),
            text_placeholder: lerp_color(dark.text_placeholder, light.text_placeholder, light_t),
            grad_start: lerp_color(dark.grad_start, light.grad_start, light_t),
            grad_mid: lerp_color(dark.grad_mid, light.grad_mid, light_t),
            grad_end: lerp_color(dark.grad_end, light.grad_end, light_t),
            status_green: lerp_color(dark.status_green, light.status_green, light_t),
            status_green_bg: lerp_color(dark.status_green_bg, light.status_green_bg, light_t),
            status_amber: lerp_color(dark.status_amber, light.status_amber, light_t),
            status_amber_bg: lerp_color(dark.status_amber_bg, light.status_amber_bg, light_t),
            danger: lerp_color(dark.danger, light.danger, light_t),
            danger_bg: lerp_color(dark.danger_bg, light.danger_bg, light_t),
            card_shadow: Shadow {
                offset: dark.card_shadow.offset,
                blur: dark.card_shadow.blur,
                spread: 0.0,
                color: lerp_color(dark.card_shadow.color, light.card_shadow.color, light_t),
            },
        }
    }

    pub fn apply_to_ctx(&self, ctx: &Context, user_theme: UserTheme) {
        let mut visuals = match user_theme {
            UserTheme::Dark => Visuals::dark(),
            UserTheme::Light => Visuals::light(),
        };

        visuals.panel_fill = self.bg_window;
        visuals.window_fill = self.bg_card;
        visuals.extreme_bg_color = self.bg_input;
        visuals.override_text_color = None;
        visuals.selection.bg_fill = self.grad_mid;
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

        visuals.widgets.noninteractive.bg_fill = self.bg_card;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.border_subtle);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.noninteractive.rounding = Rounding::same(14.0);

        visuals.widgets.inactive.bg_fill = self.bg_pill;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.border_subtle);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.inactive.rounding = Rounding::same(12.0);

        visuals.widgets.hovered.bg_fill = self.bg_pill_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.grad_mid);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.hovered.rounding = Rounding::same(12.0);

        // Mantém a barra de scroll sempre contrastando bem com o tema ao pressionar
        visuals.widgets.active.bg_fill = self.grad_mid;
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.text_primary);
        visuals.widgets.active.rounding = Rounding::same(12.0);

        ctx.set_visuals(visuals);
    }
}