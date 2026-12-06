use egui::{
    pos2, scroll_area::ScrollBarVisibility, vec2, Align2, CursorIcon, FontFamily, FontId, Frame,
    Id, Margin, Rect, RichText, Rounding, ScrollArea, Sense, Stroke, TextEdit, Ui,
};

use crate::theme::{lerp_color, Palette};
use crate::url_utils::LinksValidation;

/// Editor de links numerado. Retorna `true` quando o conteúdo foi alterado neste frame.
pub fn numbered_links_editor(
    ui: &mut Ui,
    text: &mut String,
    palette: &Palette,
    enabled: bool,
    height: f32,
    validation: &LinksValidation,
) -> bool {
    let editor_font_id = FontId::monospace(13.5);
    let num_font_id = FontId::new(13.0, FontFamily::Name("line_num".into()));

    let line_count = text.bytes().filter(|&b| b == b'\n').count() + 1;
    let digits = line_count.to_string().len();
    let gutter_w = (digits as f32 * 8.5 + 18.0).max(32.0);
    let box_height = height.max(170.0);

    let editor_id = Id::new("prismqr_links_textedit");
    let is_focused = ui.ctx().memory(|m| m.has_focus(editor_id));
    let focus_t = ui.ctx().animate_bool_with_time(
        Id::new("prismqr_editor_focus"),
        is_focused && enabled,
        0.18,
    );

    let border_color = lerp_color(palette.border_subtle, palette.grad_mid, focus_t * 0.85);
    let border_width = 1.0_f32 + focus_t * 0.55_f32;

    Frame::none()
        .fill(palette.bg_input)
        .stroke(Stroke::new(border_width, border_color))
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::symmetric(12.0, 10.0))
        .show(ui, |ui| {
            let inner_h = (box_height - 20.0).max(150.0);

            ScrollArea::vertical()
                .id_salt("prismqr_links_scroll")
                .max_height(inner_h)
                .min_scrolled_height(inner_h)
                .auto_shrink([false, false])
                .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    let total_w = ui.available_width();
                    let gap = 10.0;
                    let editor_w = (total_w - gutter_w - gap - 8.0).max(120.0);
                    let min_editor_h = (inner_h - 8.0).max(120.0);
                    let top_left = ui.cursor().min;

                    let output = ui
                        .horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;

                            // Espaço limpo à esquerda para a numeração (sem caixa cinza)
                            ui.allocate_exact_size(vec2(gutter_w + gap, 1.0), Sense::hover());

                            let hint = RichText::new("https://exemplo.com Nome do Aluno")
                                .font(editor_font_id.clone())
                                .color(palette.text_placeholder);

                            ui.add_enabled_ui(enabled, |ui| {
                                TextEdit::multiline(text)
                                    .id(editor_id)
                                    .font(editor_font_id.clone())
                                    .text_color(palette.text_primary)
                                    .frame(false)
                                    .desired_width(editor_w)
                                    .min_size(vec2(editor_w, min_editor_h))
                                    .hint_text(hint)
                                    .show(ui)
                            })
                            .inner
                        })
                        .inner;

                    // Clicar na margem da numeração também dá foco ao editor
                    let gutter_rect = Rect::from_min_max(
                        top_left,
                        pos2(
                            top_left.x + gutter_w + gap,
                            output.response.rect.bottom().max(top_left.y + min_editor_h),
                        ),
                    );
                    let gutter_resp = ui.interact(
                        gutter_rect,
                        editor_id.with("gutter"),
                        if enabled { Sense::click() } else { Sense::hover() },
                    );
                    if enabled && gutter_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::Text);
                    }
                    if enabled && gutter_resp.clicked() {
                        ui.memory_mut(|m| m.request_focus(editor_id));
                    }

                    // Numeração linear com recorte vertical (desenha apenas linhas visíveis)
                    let num_opacity = if enabled { 1.0 } else { 0.45 };
                    let neutral_num_color =
                        lerp_color(palette.text_placeholder, palette.text_muted, focus_t * 0.7);
                    let num_right_x = top_left.x + gutter_w - 2.0;

                    let clip_rect = ui.clip_rect();
                    let clip_min_y = clip_rect.top() - 24.0;
                    let clip_max_y = clip_rect.bottom() + 24.0;
                    let painter = ui.painter();

                    if output.galley.rows.is_empty() {
                        let y = output.galley_pos.y + 9.0;
                        let color = if validation.is_line_invalid(1) {
                            palette.danger
                        } else if validation.is_line_valid(1) {
                            palette.status_green
                        } else {
                            neutral_num_color
                        }
                        .gamma_multiply(num_opacity);

                        painter.text(
                            pos2(num_right_x, y),
                            Align2::RIGHT_CENTER,
                            "1.",
                            num_font_id,
                            color,
                        );
                    } else {
                        let mut line_num = 1usize;
                        let mut is_line_start = true;

                        for row in &output.galley.rows {
                            let y = output.galley_pos.y + row.rect.center().y;
                            if y > clip_max_y {
                                break;
                            }

                            if is_line_start && y >= clip_min_y {
                                let color = if validation.is_line_invalid(line_num) {
                                    palette.danger
                                } else if validation.is_line_valid(line_num) {
                                    palette.status_green
                                } else {
                                    neutral_num_color
                                }
                                .gamma_multiply(num_opacity);

                                painter.text(
                                    pos2(num_right_x, y),
                                    Align2::RIGHT_CENTER,
                                    format!("{line_num}."),
                                    num_font_id.clone(),
                                    color,
                                );
                            }

                            if row.ends_with_newline {
                                line_num += 1;
                                is_line_start = true;
                            } else {
                                is_line_start = false;
                            }
                        }
                    }

                    let changed = output.response.changed();
                    if changed && text.contains('\r') {
                        *text = text.replace("\r\n", "\n").replace('\r', "\n");
                    }
                    changed
                })
                .inner
        })
        .inner
}