use egui::{
    pos2, vec2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Rounding, Sense, Shape, Stroke,
    Ui,
};
use std::f32::consts::TAU;

use crate::theme::{lerp_color, Palette, UserTheme};

#[derive(Debug, Clone, Copy)]
pub enum WindowControl {
    Minimize,
    Maximize(bool),
    Close,
}

/// Controles minimalistas da barra de título customizada (—, □/❐, ✕)
pub fn window_control_button(
    ui: &mut Ui,
    kind: WindowControl,
    palette: &Palette,
) -> Response {
    let size = vec2(36.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hover_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("hover"), response.hovered(), 0.14);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let c = rect.center();

        let (target_bg, hover_fg) = match kind {
            WindowControl::Close => (
                lerp_color(palette.bg_titlebar, palette.danger, 0.22),
                palette.danger,
            ),
            _ => (palette.bg_pill_hover, palette.text_primary),
        };

        let eff_bg = lerp_color(palette.bg_titlebar, target_bg, hover_t);
        if hover_t > 0.01 {
            p.rect_filled(rect, Rounding::same(6.0), eff_bg);
        }

        let fg = lerp_color(palette.text_muted, hover_fg, hover_t);
        let stroke = Stroke::new(1.3_f32, fg);

        match kind {
            WindowControl::Minimize => {
                p.line_segment([pos2(c.x - 4.8, c.y), pos2(c.x + 4.8, c.y)], stroke);
            }
            WindowControl::Maximize(is_max) => {
                if is_max {
                    let back = Rect::from_center_size(c + vec2(1.4, -1.4), vec2(7.2, 7.2));
                    let front = Rect::from_center_size(c + vec2(-1.4, 1.4), vec2(7.2, 7.2));
                    p.rect_stroke(back, Rounding::same(1.6), stroke);
                    p.rect_filled(front, Rounding::same(1.6), eff_bg);
                    p.rect_stroke(front, Rounding::same(1.6), stroke);
                } else {
                    let sq = Rect::from_center_size(c, vec2(8.8, 8.8));
                    p.rect_stroke(sq, Rounding::same(1.8), stroke);
                }
            }
            WindowControl::Close => {
                let d = 4.2;
                p.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], stroke);
                p.line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], stroke);
            }
        }
    }

    response
}

/// Botão circular Sol / Lua com rotação suave e borda animada no hover
pub fn theme_toggle_button(
    ui: &mut Ui,
    theme: UserTheme,
    palette: &Palette,
    enabled: bool,
) -> Response {
    let size = vec2(34.0, 34.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && response.hovered(),
        0.22,
    );

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = rect.center();
        let opacity = if enabled { 1.0 } else { 0.5 };
        let bg = lerp_color(palette.bg_pill, palette.bg_pill_hover, hover_t);
        let border = lerp_color(palette.border_subtle, palette.grad_mid, hover_t);

        painter.circle_filled(center, 16.0, bg);
        painter.circle_stroke(
            center,
            16.0,
            Stroke::new(1.0_f32 + hover_t * 0.5_f32, border),
        );

        match theme {
            UserTheme::Dark => {
                let sun = Color32::from_rgb(250, 204, 21).gamma_multiply(opacity);
                painter.circle_filled(center, 4.1 + hover_t * 0.3, sun);
                let spin = hover_t * 0.45;
                for i in 0..8 {
                    let angle = (i as f32 / 8.0) * TAU + spin;
                    let dir = vec2(angle.cos(), angle.sin());
                    let inner_r = 6.6 + hover_t * 0.3;
                    let outer_r = 9.0 + hover_t * 0.6;
                    painter.line_segment(
                        [center + dir * inner_r, center + dir * outer_r],
                        Stroke::new(1.6_f32, sun),
                    );
                }
            }
            UserTheme::Light => {
                let moon =
                    lerp_color(palette.grad_start, palette.grad_mid, hover_t).gamma_multiply(opacity);
                painter.circle_filled(center, 6.8, moon);
                let cut_offset = vec2(3.2 - hover_t * 0.5, -2.2 - hover_t * 0.3);
                painter.circle_filled(center + cut_offset, 5.8, bg);
            }
        }
    }

    if enabled {
        let tip = match theme {
            UserTheme::Dark => "Alternar para tema claro",
            UserTheme::Light => "Alternar para tema escuro",
        };
        response.on_hover_text(tip)
    } else {
        response
    }
}

/// Arco verde giratório + "Verificando atualizações" exibido ao iniciar o app
pub fn update_checking_indicator(ui: &mut Ui, palette: &Palette) {
    let text = "Verificando atualizações";
    let font_id = FontId::proportional(11.8);
    let color = palette.status_green;

    let galley = ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font_id, color));
    let spinner_box = 14.0_f32;
    let gap = 7.0_f32;
    let total_w = spinner_box + gap + galley.size().x + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, 26.0), Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = pos2(rect.left() + spinner_box * 0.5, rect.center().y);
        let radius = 5.2_f32;

        let t = ui.input(|i| i.time) as f32;
        let start_angle = t * 4.6;
        let arc_span = TAU * 0.72;
        let segments = 20usize;

        let points: Vec<Pos2> = (0..=segments)
            .map(|i| {
                let frac = i as f32 / segments as f32;
                let a = start_angle + frac * arc_span;
                pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();

        // Halo verde suave ao redor do arco (sem dupla pré-multiplicação)
        let glow_color = color.gamma_multiply(0.18);
        painter.add(Shape::line(points.clone(), Stroke::new(4.2_f32, glow_color)));

        // Arco principal com pontas arredondadas
        if let (Some(&first), Some(&last)) = (points.first(), points.last()) {
            painter.circle_filled(first, 1.05, color);
            painter.circle_filled(last, 1.05, color);
        }
        painter.add(Shape::line(points, Stroke::new(2.1_f32, color)));

        // Texto alinhado à direita do spinner
        let text_pos = pos2(
            rect.left() + spinner_box + gap,
            rect.center().y - galley.size().y * 0.5,
        );
        painter.galley(text_pos, galley, color);
    }
}

/// Círculo verde com check vetorial estilizado que se desenha, pulsa suavemente e desaparece
pub fn update_ok_indicator(ui: &mut Ui, palette: &Palette, elapsed: f32) {
    let ease_out = |t: f32| -> f32 {
        let t = t.clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    };

    let fade_in = ease_out(elapsed / 0.24_f32);
    let fade_out = ease_out((elapsed - 1.65_f32) / 0.45_f32);
    let alpha = (fade_in * (1.0 - fade_out)).clamp(0.0, 1.0);

    // Recolhe a largura suavemente no final da saída para não dar tranco nos badges
    let collapse = ease_out((elapsed - 1.75_f32) / 0.45_f32);
    let alloc_w = 34.0_f32 * (1.0 - collapse);
    if alloc_w <= 0.5 {
        return;
    }

    let (rect, response) = ui.allocate_exact_size(vec2(alloc_w, 34.0), Sense::hover());

    if ui.is_rect_visible(rect) && alpha > 0.01 {
        let painter = ui.painter();
        let center = rect.center();
        let scale = if fade_out > 0.0 {
            1.0 - 0.26 * fade_out
        } else {
            0.72 + 0.28 * fade_in
        };

        let g = palette.status_green;
        let green = g.gamma_multiply(alpha);
        let bg = palette.status_green_bg.gamma_multiply(alpha);

        // Pulso sutil de anel externo na entrada
        if elapsed < 0.55 {
            let pulse_t = (elapsed / 0.55_f32).clamp(0.0, 1.0);
            let pulse_r = 16.0 + pulse_t * 5.0;
            let pulse_a = (1.0 - pulse_t).powi(2) * 0.45 * alpha;
            if pulse_a > 0.005 {
                painter.circle_stroke(
                    center,
                    pulse_r,
                    Stroke::new(1.4_f32, g.gamma_multiply(pulse_a)),
                );
            }
        }

        // Mesmo círculo estilizado do botão de download
        let radius = 16.0 * scale;
        painter.circle_filled(center, radius, bg);
        painter.circle_stroke(center, radius, Stroke::new(1.2_f32, green));

        // Desenho sequencial do check vetorial (mesma espessura 2.1px da seta de download)
        let check_t = ease_out((elapsed - 0.08_f32) / 0.34_f32);
        if check_t > 0.005 {
            let p0 = center + vec2(-4.8, 0.3) * scale;
            let p1 = center + vec2(-1.4, 3.8) * scale;
            let p2 = center + vec2(5.2, -3.5) * scale;

            let stroke = Stroke::new(2.1_f32 * scale, green);
            let cap_r = 1.05 * scale;
            let split = 0.34_f32;

            if check_t <= split {
                let t1 = (check_t / split).clamp(0.0, 1.0);
                let cur = pos2(p0.x + (p1.x - p0.x) * t1, p0.y + (p1.y - p0.y) * t1);
                painter.line_segment([p0, cur], stroke);
                painter.circle_filled(p0, cap_r, green);
                painter.circle_filled(cur, cap_r, green);
            } else {
                let t2 = ((check_t - split) / (1.0 - split)).clamp(0.0, 1.0);
                let cur = pos2(p1.x + (p2.x - p1.x) * t2, p1.y + (p2.y - p1.y) * t2);
                painter.line_segment([p0, p1], stroke);
                painter.line_segment([p1, cur], stroke);
                painter.circle_filled(p0, cap_r, green);
                painter.circle_filled(p1, cap_r, green);
                painter.circle_filled(cur, cap_r, green);
            }
        }
    }

    if alpha > 0.15 {
        response.on_hover_text("PrismQR já está na versão mais recente.");
    }
}

/// Botão circular com seta verde para baixo e deslocamento suave no hover
pub fn update_arrow_button(ui: &mut Ui, palette: &Palette, enabled: bool) -> Response {
    let size = vec2(34.0, 34.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);

    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && response.hovered(),
        0.18,
    );

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let center = rect.center();
        let opacity = if enabled { 1.0 } else { 0.45 };

        let hover_bg = palette.status_green.gamma_multiply(0.24);
        let bg = lerp_color(palette.status_green_bg, hover_bg, hover_t).gamma_multiply(opacity);
        let fg = palette.status_green.gamma_multiply(opacity);

        painter.circle_filled(center, 16.0, bg);
        painter.circle_stroke(
            center,
            16.0,
            Stroke::new(1.2_f32 + hover_t * 0.6_f32, fg),
        );

        let y_shift = hover_t * 2.0;
        let stroke = Stroke::new(2.1_f32, fg);
        let top = pos2(center.x, center.y - 5.8 + y_shift * 0.5);
        let bottom = pos2(center.x, center.y + 5.0 + y_shift);
        painter.line_segment([top, bottom], stroke);
        painter.line_segment([pos2(center.x - 4.6, bottom.y - 4.2), bottom], stroke);
        painter.line_segment([pos2(center.x + 4.6, bottom.y - 4.2), bottom], stroke);
    }

    if enabled {
        response.on_hover_text("Atualização disponível! Clique para ver novidades.")
    } else {
        response
    }
}

/// Ícone vetorial minimalista de imagem (card Logo Central)
pub fn mini_image_icon(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, Rounding::same(10.0), palette.bg_pill);
        p.rect_stroke(
            rect,
            Rounding::same(10.0),
            Stroke::new(1.0_f32, palette.border_subtle),
        );

        let inner = Rect::from_center_size(rect.center(), vec2(14.5, 12.0));
        let st = Stroke::new(1.4_f32, palette.grad_mid);
        p.rect_stroke(inner, Rounding::same(2.4), st);
        p.circle_filled(inner.left_top() + vec2(4.2, 4.0), 1.4, palette.grad_end);
        p.line_segment(
            [
                inner.left_bottom() + vec2(2.0, -2.4),
                inner.center() + vec2(-1.0, 0.4),
            ],
            st,
        );
        p.line_segment(
            [
                inner.center() + vec2(-1.0, 0.4),
                inner.right_bottom() + vec2(-2.0, -3.0),
            ],
            st,
        );
    }
}

/// Ícone vetorial minimalista de pasta (card Pasta Destino)
pub fn mini_folder_icon(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, Rounding::same(10.0), palette.bg_pill);
        p.rect_stroke(
            rect,
            Rounding::same(10.0),
            Stroke::new(1.0_f32, palette.border_subtle),
        );

        let c = rect.center();
        let body = Rect::from_center_size(c + vec2(0.0, 1.3), vec2(14.5, 10.2));
        let tab = Rect::from_min_size(body.left_top() - vec2(0.0, 2.5), vec2(6.0, 2.5));
        let st = Stroke::new(1.4_f32, palette.grad_start);
        p.rect_stroke(body, Rounding::same(2.2), st);
        p.rect_filled(tab, Rounding::same(1.0), palette.grad_start);
    }
}