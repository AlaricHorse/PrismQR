use egui::{
    epaint::{Mesh, Vertex, WHITE_UV},
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Frame, Galley, Id, Margin, Painter, Pos2,
    Rect, Response, Rounding, Sense, Stroke, Ui,
};
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use crate::theme::{lerp_color, Palette};

#[derive(Clone)]
struct MorphBadgeState {
    state_key: u8,
    last_label: String,
    from_dot: Color32,
    from_bg: Color32,
    last_cur_dot: Color32,
    last_cur_bg: Color32,
    color_started: Option<f64>,
    pulse_started: Option<f64>,
    text_slide_started: Option<f64>,
}

#[derive(Clone)]
struct SecondaryBadgeState {
    last_label: String,
    last_dot: Color32,
    last_bg: Color32,
    pulse_started: Option<f64>,
    was_visible: bool,
}

pub fn eval_gradient(palette: &Palette, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        lerp_color(palette.grad_start, palette.grad_mid, t * 2.0)
    } else {
        lerp_color(palette.grad_mid, palette.grad_end, (t - 0.5) * 2.0)
    }
}

/// Retângulo arredondado com degradê de 3 paradas na GPU e resolução de cantos configurável
fn paint_rounded_gradient_rect_steps(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    palette: &Palette,
    brighten: f32,
    shift: f32,
    alpha: f32,
    steps: usize,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.001 {
        return;
    }

    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    let r = radius.min(w * 0.5).min(h * 0.5);
    let steps = steps.max(2);

    let color_at_x = |x: f32| -> Color32 {
        let base_t = ((x - rect.left()) / w).clamp(0.0, 1.0);
        let shifted = (base_t + shift * 0.14).clamp(0.0, 1.0);
        let base = eval_gradient(palette, shifted);
        let adjusted = if brighten > 0.0 {
            lerp_color(base, Color32::WHITE, brighten)
        } else {
            base
        };
        if alpha < 0.999 {
            adjusted.gamma_multiply(alpha)
        } else {
            adjusted
        }
    };

    let perim_cap = (steps + 1) * 4 + 2;
    let mut mesh = Mesh::default();
    mesh.vertices.reserve(perim_cap + 1);
    mesh.indices.reserve(perim_cap * 3);

    let center = rect.center();
    mesh.vertices.push(Vertex {
        pos: center,
        uv: WHITE_UV,
        color: color_at_x(center.x),
    });

    let mut push_pt = |p: Pos2| {
        mesh.vertices.push(Vertex {
            pos: p,
            uv: WHITE_UV,
            color: color_at_x(p.x),
        });
    };

    push_pt(pos2(rect.center().x, rect.top()));

    let tr = pos2(rect.right() - r, rect.top() + r);
    for i in 0..=steps {
        let a = -FRAC_PI_2 + (i as f32 / steps as f32) * FRAC_PI_2;
        push_pt(pos2(tr.x + r * a.cos(), tr.y + r * a.sin()));
    }

    let br = pos2(rect.right() - r, rect.bottom() - r);
    for i in 0..=steps {
        let a = (i as f32 / steps as f32) * FRAC_PI_2;
        push_pt(pos2(br.x + r * a.cos(), br.y + r * a.sin()));
    }

    push_pt(pos2(rect.center().x, rect.bottom()));

    let bl = pos2(rect.left() + r, rect.bottom() - r);
    for i in 0..=steps {
        let a = FRAC_PI_2 + (i as f32 / steps as f32) * FRAC_PI_2;
        push_pt(pos2(bl.x + r * a.cos(), bl.y + r * a.sin()));
    }

    let tl = pos2(rect.left() + r, rect.top() + r);
    for i in 0..=steps {
        let a = PI + (i as f32 / steps as f32) * FRAC_PI_2;
        push_pt(pos2(tl.x + r * a.cos(), tl.y + r * a.sin()));
    }

    let n = (mesh.vertices.len() - 1) as u32;
    for i in 0..n {
        mesh.indices.push(0);
        mesh.indices.push(1 + i);
        mesh.indices.push(1 + ((i + 1) % n));
    }

    painter.add(mesh);
}

pub fn paint_rounded_gradient_rect(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    palette: &Palette,
    brighten: f32,
    shift: f32,
) {
    paint_rounded_gradient_rect_steps(painter, rect, radius, palette, brighten, shift, 1.0, 8);
}

/// Recuo horizontal dos cantos arredondados na altura `y` (evita vazamento de brilhos na barra)
fn rounded_rect_x_inset(y: f32, rect: Rect, r: f32) -> f32 {
    if r <= 0.0 {
        return 0.0;
    }
    let top_arc = rect.top() + r;
    let bot_arc = rect.bottom() - r;
    let dy = if y < top_arc {
        top_arc - y
    } else if y > bot_arc {
        y - bot_arc
    } else {
        return 0.0;
    };
    r - (r * r - dy * dy).max(0.0).sqrt()
}

/// Desenha uma faixa (reta ou inclinada) perfeitamente recortada dentro dos cantos arredondados e de `fill_right`
fn paint_rounded_clipped_band(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    fill_right: f32,
    color: Color32,
    x_bounds_at_t: impl Fn(f32) -> (f32, f32),
) {
    let h = rect.height();
    if h <= 0.5 || fill_right <= rect.left() + 0.5 {
        return;
    }

    let r = radius.min(rect.width() * 0.5).min(h * 0.5);
    let slices = 16usize;
    let mut mesh = Mesh::default();

    for i in 0..slices {
        let t0 = i as f32 / slices as f32;
        let t1 = (i + 1) as f32 / slices as f32;
        let y0 = rect.top() + t0 * h;
        let y1 = rect.top() + t1 * h;

        let inset0 = rounded_rect_x_inset(y0, rect, r);
        let inset1 = rounded_rect_x_inset(y1, rect, r);
        let min_x0 = rect.left() + inset0;
        let max_x0 = (rect.right() - inset0).min(fill_right);
        let min_x1 = rect.left() + inset1;
        let max_x1 = (rect.right() - inset1).min(fill_right);

        let (bx0_l, bx0_r) = x_bounds_at_t(t0);
        let (bx1_l, bx1_r) = x_bounds_at_t(t1);

        let a0 = bx0_l.max(min_x0);
        let b0 = bx0_r.min(max_x0);
        let a1 = bx1_l.max(min_x1);
        let b1 = bx1_r.min(max_x1);

        let has0 = b0 > a0 + 0.05;
        let has1 = b1 > a1 + 0.05;
        if !has0 && !has1 {
            continue;
        }

        let (xa0, xb0, xa1, xb1) = if has0 && has1 {
            (a0, b0, a1, b1)
        } else if has0 {
            let mid = ((a0 + b0) * 0.5).clamp(min_x1, max_x1.max(min_x1));
            (a0, b0, mid, mid)
        } else {
            let mid = ((a1 + b1) * 0.5).clamp(min_x0, max_x0.max(min_x0));
            (mid, mid, a1, b1)
        };

        let base = mesh.vertices.len() as u32;
        mesh.vertices.push(Vertex {
            pos: pos2(xa0, y0),
            uv: WHITE_UV,
            color,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(xb0, y0),
            uv: WHITE_UV,
            color,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(xb1, y1),
            uv: WHITE_UV,
            color,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(xa1, y1),
            uv: WHITE_UV,
            color,
        });
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    if !mesh.indices.is_empty() {
        painter.add(mesh);
    }
}

/// Container de painel principal (bordas finas com leve sombra)
pub fn surface_card(palette: &Palette) -> Frame {
    Frame::none()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .rounding(Rounding::same(16.0))
        .shadow(palette.card_shadow)
        .inner_margin(Margin::same(18.0))
}

/// Card compacto da sidebar com barra vertical de destaque e folga lateral limpa
pub fn sidebar_accent_card(
    ui: &mut Ui,
    palette: &Palette,
    accent: Color32,
    width: f32,
    add_contents: impl FnOnce(&mut Ui),
) {
    let resp = Frame::none()
        .fill(palette.bg_card)
        .stroke(Stroke::new(1.0_f32, palette.border_subtle))
        .rounding(Rounding::same(14.0))
        .inner_margin(Margin {
            left: 18.0,
            right: 14.0,
            top: 14.0,
            bottom: 14.0,
        })
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(160.0));
            add_contents(ui);
        });

    let r = resp.response.rect;
    let bar = Rect::from_min_max(
        pos2(r.left() + 4.0, r.top() + 14.0),
        pos2(r.left() + 7.0, r.bottom() - 14.0),
    );
    ui.painter().rect_filled(bar, Rounding::same(1.5), accent);
}

/// Botão primário em degradê: limpo em repouso, sombra colorida suave no hover e contorno apenas ao clicar
pub fn gradient_pill_button(
    ui: &mut Ui,
    label: &str,
    size: egui::Vec2,
    radius: f32,
    palette: &Palette,
    enabled: bool,
) -> Response {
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
        0.20,
    );
    let press_t = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        enabled && response.is_pointer_button_down_on(),
        0.09,
    );

    // Mantém o contorno visível brevemente após o clique (inclusive quando um modal abre no frame seguinte)
    let click_id = response.id.with("click_outline");
    let now = ui.input(|i| i.time);
    if enabled && response.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(click_id, now));
    }
    let click_flash = ui
        .ctx()
        .data(|d| d.get_temp::<f64>(click_id))
        .map(|start| {
            let dt = (now - start).max(0.0);
            if dt < 0.24 {
                ui.ctx().request_repaint();
                let t = (dt / 0.24) as f32;
                (1.0 - t).powi(2)
            } else {
                0.0
            }
        })
        .unwrap_or(0.0);
    let outline_t = press_t.max(click_flash);

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if enabled {
            let draw_rect = rect.shrink(press_t * 1.0);

            // Sombra difusa colorida (seguindo o degradê do botão) somente ao passar o mouse
            if hover_t > 0.01 {
                let shadow_layers = [
                    (7.0_f32, 4.2_f32, 0.070_f32),
                    (4.0_f32, 2.6_f32, 0.115_f32),
                    (1.6_f32, 1.2_f32, 0.175_f32),
                ];
                for (expand, y_off, alpha) in shadow_layers {
                    let s_rect = draw_rect
                        .expand(expand * hover_t)
                        .translate(vec2(0.0, y_off * hover_t));
                    paint_rounded_gradient_rect_steps(
                        painter,
                        s_rect,
                        radius + expand * 0.7 * hover_t,
                        palette,
                        0.0,
                        hover_t,
                        alpha * hover_t,
                        4,
                    );
                }
            }

            let brighten = (hover_t * 0.08 - press_t * 0.05).max(0.0);
            paint_rounded_gradient_rect(painter, draw_rect, radius, palette, brighten, hover_t);

            // Contorno nítido aparece SOMENTE ao clicar/pressionar o botão
            if outline_t > 0.01 {
                painter.rect_stroke(
                    draw_rect.expand(1.4),
                    Rounding::same(radius + 1.4),
                    Stroke::new(1.8_f32, palette.grad_mid.gamma_multiply(0.85 * outline_t)),
                );
                painter.rect_stroke(
                    draw_rect,
                    Rounding::same(radius),
                    Stroke::new(1.2_f32, Color32::WHITE.gamma_multiply(0.75 * outline_t)),
                );
            }

            painter.text(
                draw_rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(14.5),
                Color32::WHITE,
            );
        } else {
            painter.rect_filled(rect, Rounding::same(radius), palette.bg_pill);
            painter.rect_stroke(
                rect,
                Rounding::same(radius),
                Stroke::new(1.0_f32, palette.border_subtle),
            );
            if click_flash > 0.01 {
                painter.rect_stroke(
                    rect.expand(1.2),
                    Rounding::same(radius + 1.2),
                    Stroke::new(1.5_f32, palette.grad_mid.gamma_multiply(0.65 * click_flash)),
                );
            }
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(14.5),
                palette.text_muted,
            );
        }
    }

    response
}

/// Barra de progresso animada com revelação fluida, brilho recortado nos cantos e texto com contraste duplo
pub fn gradient_progress_bar(
    ui: &mut Ui,
    progress: f32,
    process: &str,
    size: egui::Vec2,
    radius: f32,
    palette: &Palette,
) {
    let frac = progress.clamp(0.0, 1.0);
    let pct = (frac * 100.0).round() as u32;
    let label = format!("Gerando arquivos ({pct}%) — {process}");

    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let rounding = Rounding::same(radius);
        let t = ui.input(|i| i.time) as f32;

        // Trilha de fundo
        painter.rect_filled(rect, rounding, palette.bg_input);

        let fill_w = rect.width() * frac;
        let fill_right = rect.left() + fill_w;

        // Preenchimento em degradê + onda de brilho e ponta recortados exatamente nos cantos arredondados
        if fill_w > 0.5 {
            let clip_fill =
                Rect::from_min_size(rect.min, vec2(fill_w, rect.height())).intersect(ui.clip_rect());
            if clip_fill.width() > 0.5 && clip_fill.height() > 0.5 {
                let fill_painter = painter.with_clip_rect(clip_fill);
                let shift = (t * 2.0).sin() * 0.35;
                paint_rounded_gradient_rect(&fill_painter, rect, radius, palette, 0.04, shift);
            }

            let cycle = (t * 0.95) % 1.0;
            let wave_w = 110.0_f32;
            let wave_x = rect.left() - wave_w + cycle * (rect.width() + wave_w * 2.0);
            let slant = 28.0_f32;
            paint_rounded_clipped_band(
                painter,
                rect,
                radius,
                fill_right,
                Color32::WHITE.gamma_multiply(0.16),
                |ty| {
                    let x = wave_x + slant * (1.0 - ty);
                    (x, x + wave_w)
                },
            );

            if frac < 0.995 {
                let tip_left = (fill_right - 8.0).max(rect.left());
                paint_rounded_clipped_band(
                    painter,
                    rect,
                    radius,
                    fill_right,
                    Color32::WHITE.gamma_multiply(0.22),
                    |_| (tip_left, fill_right),
                );
            }

            ui.ctx().request_repaint();
        }

        // Borda discreta acompanhando a trilha
        painter.rect_stroke(rect, rounding, Stroke::new(1.0_f32, palette.border_subtle));

        // Texto com contraste duplo: cor do tema sobre a trilha vazia e branco sobre o degradê preenchido
        let font_id = FontId::proportional(13.5);
        if fill_w < rect.width() - 0.5 {
            let unfilled_clip = Rect::from_min_max(pos2(fill_right, rect.top()), rect.max)
                .intersect(ui.clip_rect());
            if unfilled_clip.width() > 0.5 && unfilled_clip.height() > 0.5 {
                painter.with_clip_rect(unfilled_clip).text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    &label,
                    font_id.clone(),
                    palette.text_primary,
                );
            }
        }

        if fill_w > 0.5 {
            let filled_clip =
                Rect::from_min_size(rect.min, vec2(fill_w, rect.height())).intersect(ui.clip_rect());
            if filled_clip.width() > 0.5 && filled_clip.height() > 0.5 {
                let fp = painter.with_clip_rect(filled_clip);
                fp.text(
                    rect.center() + vec2(0.0, 1.0),
                    Align2::CENTER_CENTER,
                    &label,
                    font_id.clone(),
                    Color32::from_black_alpha(125),
                );
                fp.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    &label,
                    font_id,
                    Color32::WHITE,
                );
            }
        }
    }
}

/// Botão secundário com contorno em degradê intenso e transição suave
pub fn gradient_outline_button(
    ui: &mut Ui,
    label: &str,
    size: egui::Vec2,
    radius: f32,
    palette: &Palette,
    enabled: bool,
) -> Response {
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
    let press_t = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        enabled && response.is_pointer_button_down_on(),
        0.08,
    );

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let draw_rect = rect.shrink(press_t * 0.9);

        if enabled {
            let border_w = 1.4 + hover_t * 0.8;
            paint_rounded_gradient_rect(
                painter,
                draw_rect,
                radius,
                palette,
                hover_t * 0.08,
                hover_t,
            );

            let inner = draw_rect.shrink(border_w);
            let fill = lerp_color(palette.bg_card, palette.bg_card_elevated, hover_t);
            painter.rect_filled(inner, Rounding::same((radius - border_w).max(2.0)), fill);
            painter.text(
                draw_rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(12.5),
                palette.text_primary,
            );
        } else {
            painter.rect_filled(draw_rect, Rounding::same(radius), palette.bg_pill);
            painter.text(
                draw_rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(12.5),
                palette.text_muted,
            );
        }
    }

    response
}

/// Botão discreto neutro com microanimação suave (usado em Cancelar / Descartar nos modais)
pub fn subtle_pill_button(
    ui: &mut Ui,
    label: &str,
    size: egui::Vec2,
    radius: f32,
    palette: &Palette,
    enabled: bool,
) -> Response {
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
        0.16,
    );
    let press_t = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        enabled && response.is_pointer_button_down_on(),
        0.08,
    );

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let draw_rect = rect.shrink(press_t * 0.8);
        let fill = lerp_color(palette.bg_pill, palette.bg_pill_hover, hover_t);
        let border = lerp_color(palette.border_subtle, palette.text_muted, hover_t * 0.5);
        let fg = if enabled {
            lerp_color(palette.text_secondary, palette.text_primary, hover_t)
        } else {
            palette.text_muted
        };

        painter.rect_filled(draw_rect, Rounding::same(radius), fill);
        painter.rect_stroke(
            draw_rect,
            Rounding::same(radius),
            Stroke::new(1.0_f32, border),
        );
        painter.text(
            draw_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.5),
            fg,
        );
    }

    response
}

/// Badge pílula compacta com ponto indicador colorido
pub fn status_badge(ui: &mut Ui, label: &str, dot_color: Color32, bg_color: Color32) -> Response {
    Frame::none()
        .fill(bg_color)
        .rounding(Rounding::same(11.0))
        .inner_margin(Margin::symmetric(9.0, 3.5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot_rect, _) = ui.allocate_exact_size(vec2(6.5, 6.5), Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.0, dot_color);
                ui.label(
                    egui::RichText::new(label)
                        .font(FontId::proportional(11.0))
                        .strong()
                        .color(dot_color),
                );
            });
        })
        .response
}

/// Helper compartilhado de renderização visual para as pílulas animadas do cabeçalho
#[allow(clippy::too_many_arguments)]
fn paint_animated_badge_visuals(
    ui: &Ui,
    draw_rect: Rect,
    dot_color: Color32,
    bg_color: Color32,
    opacity: f32,
    hover_t: f32,
    pulse_t: Option<f32>,
    flash_strength: f32,
    dot_scale: f32,
    slide_x: f32,
    galley: Arc<Galley>,
    text_color: Color32,
) {
    let painter = ui.painter();
    let rounding = Rounding::same(11.0);
    let pad_x = 9.0_f32;
    let gap = 6.0_f32;
    let dot_box = 6.5_f32;

    painter.rect_filled(draw_rect, rounding, bg_color.gamma_multiply(opacity));
    if hover_t > 0.01 {
        painter.rect_filled(
            draw_rect,
            rounding,
            dot_color.gamma_multiply(0.08 * hover_t * opacity),
        );
    }

    let flash_alpha = pulse_t
        .map(|pt| (1.0 - pt).powi(2) * flash_strength)
        .unwrap_or(0.0);
    let border_alpha = flash_alpha.max(hover_t * 0.38) * opacity;
    if border_alpha > 0.01 {
        painter.rect_stroke(
            draw_rect,
            rounding,
            Stroke::new(1.1_f32, dot_color.gamma_multiply(border_alpha)),
        );
    }

    let clipped = painter.with_clip_rect(draw_rect.intersect(ui.clip_rect()));
    let dot_center = pos2(
        draw_rect.right() - pad_x - dot_box * 0.5,
        draw_rect.center().y,
    );

    if let Some(pt) = pulse_t {
        let ring_r = 3.0 + pt * 5.2;
        let ring_alpha = (1.0 - pt).powi(2) * 0.68 * opacity;
        if ring_alpha > 0.01 {
            clipped.circle_stroke(
                dot_center,
                ring_r,
                Stroke::new(1.3_f32, dot_color.gamma_multiply(ring_alpha)),
            );
        }
    }

    let dot_pop = pulse_t
        .map(|pt| (1.0 - pt).powi(2) * 0.9)
        .unwrap_or(0.0);
    let dot_r = (3.0 + dot_pop + hover_t * 0.35) * dot_scale;
    clipped.circle_filled(dot_center, dot_r, dot_color.gamma_multiply(opacity));

    let text_x = dot_center.x - dot_box * 0.5 - gap - galley.size().x + slide_x;
    let text_y = draw_rect.center().y - galley.size().y * 0.5;
    clipped.galley(pos2(text_x, text_y), galley, text_color);
}

/// Pílula principal com morph fluido de largura e cor no próprio lugar + deslize suave do texto, pulso radar e flash na borda
#[allow(clippy::too_many_arguments)]
pub fn morphing_status_badge(
    ui: &mut Ui,
    id_salt: &str,
    state_key: u8,
    label: &str,
    dot_color: Color32,
    bg_color: Color32,
    alert_pulse: bool,
    tooltip: Option<&str>,
) {
    let ctx = ui.ctx().clone();
    let id = Id::new(id_salt);
    let now = ui.input(|i| i.time);

    let mut is_first_frame = false;
    let mut state = ctx.data_mut(|d| {
        d.get_temp::<MorphBadgeState>(id).unwrap_or_else(|| {
            is_first_frame = true;
            MorphBadgeState {
                state_key,
                last_label: label.to_owned(),
                from_dot: dot_color,
                from_bg: bg_color,
                last_cur_dot: dot_color,
                last_cur_bg: bg_color,
                color_started: None,
                pulse_started: None,
                text_slide_started: None,
            }
        })
    });

    if !is_first_frame {
        if state.state_key != state_key {
            state.from_dot = state.last_cur_dot;
            state.from_bg = state.last_cur_bg;
            state.color_started = Some(now);
            state.pulse_started = Some(now);
            state.text_slide_started = Some(now);
            state.state_key = state_key;
        } else if state.last_label != label {
            state.pulse_started = Some(now);
            state.text_slide_started = Some(now);
        }
    }
    state.last_label = label.to_owned();

    let color_dur = 0.22_f64;
    let (cur_dot, cur_bg) = if let Some(start) = state.color_started {
        let dt = (now - start).max(0.0);
        if dt < color_dur {
            ctx.request_repaint();
            let t = (dt / color_dur) as f32;
            let ease = 1.0 - (1.0 - t).powi(3);
            (
                lerp_color(state.from_dot, dot_color, ease),
                lerp_color(state.from_bg, bg_color, ease),
            )
        } else {
            state.color_started = None;
            (dot_color, bg_color)
        }
    } else {
        (dot_color, bg_color)
    };

    state.last_cur_dot = cur_dot;
    state.last_cur_bg = cur_bg;

    let text_dur = 0.18_f64;
    let text_ease = if let Some(start) = state.text_slide_started {
        let dt = (now - start).max(0.0);
        if dt < text_dur {
            ctx.request_repaint();
            let t = (dt / text_dur) as f32;
            1.0 - (1.0 - t).powi(3)
        } else {
            state.text_slide_started = None;
            1.0
        }
    } else {
        1.0
    };

    let pulse_dur = 0.50_f64;
    let pulse_t = if let Some(start) = state.pulse_started {
        let dt = (now - start).max(0.0);
        if dt < pulse_dur {
            ctx.request_repaint();
            Some((dt / pulse_dur) as f32)
        } else {
            state.pulse_started = None;
            None
        }
    } else {
        None
    };

    ctx.data_mut(|d| d.insert_temp(id, state));

    let font_id = FontId::proportional(11.0);
    let text_alpha = 0.40 + 0.60 * text_ease;
    let text_color = cur_dot.gamma_multiply(text_alpha);
    let galley = ui.fonts(|f| f.layout_no_wrap(label.to_owned(), font_id, text_color));

    let target_w = 9.0 + galley.size().x + 6.0 + 6.5 + 9.0;
    let h = (galley.size().y + 7.0).max(22.0);

    let anim_w = ctx
        .animate_value_with_time(id.with("width"), target_w, 0.20)
        .max(24.0);

    let (rect, response) = ui.allocate_exact_size(vec2(anim_w, h), Sense::hover());
    let hover_t = ctx.animate_bool_with_time(id.with("hover"), response.hovered(), 0.15);

    if ui.is_rect_visible(rect) {
        let flash_strength = if alert_pulse { 0.68 } else { 0.48 };
        paint_animated_badge_visuals(
            ui,
            rect,
            cur_dot,
            cur_bg,
            1.0,
            hover_t,
            pulse_t,
            flash_strength,
            1.0,
            (1.0 - text_ease) * 6.0,
            galley,
            text_color,
        );
    }

    if let Some(tip) = tooltip {
        response.on_hover_text(tip);
    }
}

/// Segunda pílula (exibida ao lado quando há linhas certas e erradas juntas)
#[allow(clippy::too_many_arguments)]
pub fn sliding_secondary_badge(
    ui: &mut Ui,
    id_salt: &str,
    visible: bool,
    label: &str,
    dot_color: Color32,
    bg_color: Color32,
    tooltip: Option<&str>,
) {
    let ctx = ui.ctx().clone();
    let id = Id::new(id_salt);
    let now = ui.input(|i| i.time);

    let vis_t = ctx.animate_bool_with_time(id.with("vis"), visible, 0.22);
    let ease = 1.0 - (1.0 - vis_t).powi(3);

    let mut is_first_frame = false;
    let mut state = ctx.data_mut(|d| {
        d.get_temp::<SecondaryBadgeState>(id).unwrap_or_else(|| {
            is_first_frame = true;
            SecondaryBadgeState {
                last_label: if visible {
                    label.to_owned()
                } else {
                    String::new()
                },
                last_dot: dot_color,
                last_bg: bg_color,
                pulse_started: None,
                was_visible: visible,
            }
        })
    });

    if visible {
        if !is_first_frame && (!state.was_visible || state.last_label != label) {
            state.pulse_started = Some(now);
        }
        state.last_label = label.to_owned();
        state.last_dot = dot_color;
        state.last_bg = bg_color;
        state.was_visible = true;
    } else {
        state.was_visible = false;
    }

    if (!visible && vis_t <= 0.005) || state.last_label.is_empty() {
        state.pulse_started = None;
        ctx.data_mut(|d| d.insert_temp(id, state));
        return;
    }

    let active_label = state.last_label.clone();
    let active_dot = state.last_dot;
    let active_bg = state.last_bg;

    let pulse_dur = 0.50_f64;
    let pulse_t = if let Some(start) = state.pulse_started {
        let dt = (now - start).max(0.0);
        if dt < pulse_dur {
            ctx.request_repaint();
            Some((dt / pulse_dur) as f32)
        } else {
            state.pulse_started = None;
            None
        }
    } else {
        None
    };

    ctx.data_mut(|d| d.insert_temp(id, state));

    let font_id = FontId::proportional(11.0);
    let text_color = active_dot.gamma_multiply(ease);
    let galley = ui.fonts(|f| f.layout_no_wrap(active_label, font_id, text_color));

    let target_w = 9.0 + galley.size().x + 6.0 + 6.5 + 9.0;
    let h = (galley.size().y + 7.0).max(22.0);

    let morphed_w = ctx.animate_value_with_time(id.with("width"), target_w, 0.18);
    let alloc_w = (morphed_w * ease).max(1.0);

    let (rect, response) = ui.allocate_exact_size(vec2(alloc_w, h), Sense::hover());
    let hover_t = ctx.animate_bool_with_time(id.with("hover"), visible && response.hovered(), 0.15);

    if ui.is_rect_visible(rect) && ease > 0.01 {
        let shrink_y = (1.0 - ease) * 1.8;
        let draw_rect = rect.shrink2(vec2(0.0, shrink_y));
        paint_animated_badge_visuals(
            ui,
            draw_rect,
            active_dot,
            active_bg,
            ease,
            hover_t,
            pulse_t,
            0.48,
            0.78 + 0.22 * ease,
            0.0,
            galley,
            text_color,
        );
    }

    if visible {
        if let Some(tip) = tooltip {
            response.on_hover_text(tip);
        }
    }
}

/// Emblema hero do PrismQR na sidebar (com brilho violeta suave em volta)
pub fn brand_prism_badge(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();

        painter.rect_stroke(
            rect.expand(3.0),
            Rounding::same(14.0),
            Stroke::new(3.0_f32, palette.grad_mid.gamma_multiply(0.11)),
        );
        painter.rect_stroke(
            rect.expand(1.0),
            Rounding::same(12.5),
            Stroke::new(1.6_f32, palette.grad_mid.gamma_multiply(0.20)),
        );

        paint_rounded_gradient_rect(painter, rect, 11.5, palette, 0.0, 0.0);

        let c = rect.center();
        let sq = 6.6;
        let gap = 4.6;
        let white = Color32::WHITE;
        let soft = Color32::from_white_alpha(200);

        painter.rect_filled(
            Rect::from_center_size(c + vec2(-gap, -gap), vec2(sq, sq)),
            Rounding::same(2.0),
            white,
        );
        painter.rect_filled(
            Rect::from_center_size(c + vec2(gap, -gap), vec2(sq, sq)),
            Rounding::same(2.0),
            white,
        );
        painter.rect_filled(
            Rect::from_center_size(c + vec2(-gap, gap), vec2(sq, sq)),
            Rounding::same(2.0),
            white,
        );
        painter.circle_filled(c + vec2(gap, gap), 3.3, soft);
    }
}