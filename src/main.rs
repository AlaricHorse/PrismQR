#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod constants;
mod errors;
mod qr_engine;
mod sentry;
mod storage;
mod theme;
mod ui;
mod updater;
mod url_utils;

use std::panic;
use std::sync::Arc;

/// Intercepta erros fatais (código Z01), envia automaticamente ao Sentry e grava o log para a próxima abertura
fn install_panic_hook() {
    let prev = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "desconhecido".to_owned());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "erro inesperado".to_owned()
        };

        sentry::handle_panic(&location, &payload);

        prev(info);
    }));
}

/// Gera o ícone nativo 64×64 do PrismQR para a barra de tarefas e Alt+Tab
fn build_app_icon() -> egui::IconData {
    let size = 64u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];

    let sdf_round_box = |px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32| -> f32 {
        let qx = (px - cx).abs() - hw + r;
        let qy = (py - cy).abs() - hh + r;
        let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        out + qx.max(qy).min(0.0) - r
    };

    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            let bg_d = sdf_round_box(px, py, 32.0, 32.0, 29.0, 29.0, 15.0);
            let bg_a = (0.5 - bg_d).clamp(0.0, 1.0);
            if bg_a <= 0.001 {
                continue;
            }

            // Degradê de 3 paradas igual ao emblema da sidebar
            let t = ((px - 3.0) / 58.0).clamp(0.0, 1.0);
            let (mut r, mut g, mut b) = if t < 0.5 {
                let u = t * 2.0;
                (
                    lerp(0.0, 134.0, u),
                    lerp(140.0, 42.0, u),
                    lerp(255.0, 255.0, u),
                )
            } else {
                let u = (t - 0.5) * 2.0;
                (
                    lerp(134.0, 245.0, u),
                    lerp(42.0, 36.0, u),
                    lerp(255.0, 214.0, u),
                )
            };

            // 3 quadrados brancos arredondados + 1 ponto suave no canto inferior direito
            let mut fg_alpha = 0.0_f32;
            for (cx, cy) in [(25.0, 25.0), (39.0, 25.0), (25.0, 39.0)] {
                let d = sdf_round_box(px, py, cx, cy, 5.2, 5.2, 2.2);
                fg_alpha = fg_alpha.max((0.5 - d).clamp(0.0, 1.0));
            }
            let dot_d = ((px - 39.0).powi(2) + (py - 39.0).powi(2)).sqrt() - 5.0;
            let dot_a = (0.5 - dot_d).clamp(0.0, 1.0) * 0.78;
            fg_alpha = fg_alpha.max(dot_a);

            if fg_alpha > 0.0 {
                r = lerp(r, 255.0, fg_alpha);
                g = lerp(g, 255.0, fg_alpha);
                b = lerp(b, 255.0, fg_alpha);
            }

            let idx = ((y * size + x) * 4) as usize;
            rgba[idx] = r.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = (bg_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}

fn main() -> eframe::Result<()> {
    install_panic_hook();
    updater::cleanup_old_binary();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_inner_size([980.0, 630.0])
            .with_min_inner_size([820.0, 560.0])
            .with_title(constants::APP_NAME)
            .with_icon(Arc::new(build_app_icon())),
        centered: true,
        persist_window: false,
        ..Default::default()
    };

    eframe::run_native(
        constants::APP_NAME,
        options,
        Box::new(|cc| {
            cc.egui_ctx.options_mut(|o| {
                o.zoom_with_keyboard = false;
            });
            cc.egui_ctx.set_zoom_factor(1.0);
            Ok(Box::new(ui::PrismQrApp::new(cc)))
        }),
    )
}