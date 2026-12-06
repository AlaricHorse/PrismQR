use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use image::imageops::FilterType;
use qrcode::{Color as QrColor, EcLevel, QrCode};
use tiny_skia::{
    Color, FillRule, FilterQuality, IntSize, Paint, Path as SkiaPath, PathBuilder, Pixmap,
    PixmapPaint, Transform,
};

use crate::errors::ErrorCode;
use crate::sentry;
use crate::url_utils::{sanitize_filename, ValidLineEntry};

const CANVAS_SIZE: u32 = 1200;
const QUIET_ZONE_MODULES: f32 = 4.0;
const LOGO_MAX_DIM: u32 = 228;

#[derive(Debug, Clone)]
pub struct BatchSummary {
    pub total: usize,
    pub succeeded: usize,
    pub auto_fixed: usize,
    pub cancelled: bool,
    pub internal_error_reported: bool,
    pub primary_error_code: Option<ErrorCode>,
    pub failed: Vec<String>,
    pub output_dir: String,
    pub elapsed_secs: f32,
}

pub enum GenMessage {
    Stage { progress: f32, process: String },
    Finished(BatchSummary),
}

struct WorkItem {
    line: usize,
    url: String,
    name: String,
    unique_stem: String,
    file_path: PathBuf,
}

struct RenderError {
    code: ErrorCode,
    user_msg: String,
    tech_msg: String,
    location: &'static str,
}

/// Garante nomes únicos dentro do lote e evita sobrescrever PNGs já existentes na pasta
fn make_unique_stem(base: &str, base_dir: &Path, used_lower: &mut HashSet<String>) -> String {
    let key = base.to_lowercase();
    if !used_lower.contains(&key) && !base_dir.join(format!("{base}.png")).exists() {
        used_lower.insert(key);
        return base.to_owned();
    }

    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base} ({suffix})");
        let cand_key = candidate.to_lowercase();
        if !used_lower.contains(&cand_key) && !base_dir.join(format!("{candidate}.png")).exists() {
            used_lower.insert(cand_key);
            return candidate;
        }
        suffix += 1;
    }
}

/// Constrói um retângulo com cantos perfeitamente arredondados via curvas Bézier cúbicas
fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<SkiaPath> {
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = 0.552_284_8_f32 * r;

    let x0 = x;
    let y0 = y;
    let x1 = x + w;
    let y1 = y + h;

    let mut pb = PathBuilder::new();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

/// Carrega e redimensiona a logo central uma única vez, já convertida para RGBA pré-multiplicado.
/// Retorna `Err((codigo, mensagem, is_internal_error))` diferenciando arquivo inválido (L01) de erro interno (L02).
fn load_and_prepare_logo(logo_path: &str) -> Result<Pixmap, (ErrorCode, String, bool)> {
    let img = image::open(logo_path).map_err(|e| {
        (
            ErrorCode::L01,
            format!("Não foi possível abrir a logo: {e}"),
            false,
        )
    })?;
    let resized = img.resize(LOGO_MAX_DIM, LOGO_MAX_DIM, FilterType::Lanczos3);
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();

    let mut premul = Vec::with_capacity((w * h * 4) as usize);
    for p in rgba.pixels() {
        let a = p[3] as u16;
        let r = ((p[0] as u16 * a + 127) / 255) as u8;
        let g = ((p[1] as u16 * a + 127) / 255) as u8;
        let b = ((p[2] as u16 * a + 127) / 255) as u8;
        premul.push(r);
        premul.push(g);
        premul.push(b);
        premul.push(p[3]);
    }

    let size = IntSize::from_wh(w, h).ok_or_else(|| {
        (
            ErrorCode::L02,
            "A imagem da logo possui dimensões inválidas.".to_owned(),
            true,
        )
    })?;
    Pixmap::from_vec(premul, size).ok_or_else(|| {
        (
            ErrorCode::L02,
            "Falha ao preparar a logo para renderização.".to_owned(),
            true,
        )
    })
}

/// Desenha uma das 3 âncoras (finder patterns) com anéis e núcleo arredondados em HD
fn draw_rounded_finder(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    m: f32,
    dark_paint: &Paint<'_>,
    white_paint: &Paint<'_>,
) {
    if let Some(outer) = rounded_rect_path(x, y, 7.0 * m, 7.0 * m, 1.95 * m) {
        pixmap.fill_path(
            &outer,
            dark_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(middle) = rounded_rect_path(x + m, y + m, 5.0 * m, 5.0 * m, 1.30 * m) {
        pixmap.fill_path(
            &middle,
            white_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(inner) = rounded_rect_path(x + 2.0 * m, y + 2.0 * m, 3.0 * m, 3.0 * m, 0.85 * m) {
        pixmap.fill_path(
            &inner,
            dark_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn is_in_finder(x: usize, y: usize, n: usize) -> bool {
    let top_left = x < 7 && y < 7;
    let top_right = x >= n - 7 && y < 7;
    let bottom_left = x < 7 && y >= n - 7;
    top_left || top_right || bottom_left
}

/// Gera e salva um QR Code HD (1200×1200 PNG) reutilizando o buffer Pixmap da thread
fn render_qr_png(
    url: &str,
    logo: &Pixmap,
    pixmap: &mut Pixmap,
    output_path: &Path,
) -> Result<(), RenderError> {
    let code = QrCode::with_error_correction_level(url.as_bytes(), EcLevel::H).map_err(|e| {
        let msg = format!("Falha ao codificar QR Code: {e}");
        RenderError {
            code: ErrorCode::Q01,
            user_msg: msg.clone(),
            tech_msg: msg,
            location: "src/qr_engine.rs:render_qr_png:encode",
        }
    })?;

    let n = code.width();
    let colors = code.to_colors();

    // Limpa o buffer reutilizado para branco sólido
    pixmap.fill(Color::WHITE);

    let total_modules = n as f32 + QUIET_ZONE_MODULES * 2.0;
    let m = CANVAS_SIZE as f32 / total_modules;
    let offset = QUIET_ZONE_MODULES * m;
    let qr_px = n as f32 * m;

    let mut dark_paint = Paint::default();
    dark_paint.set_color(Color::from_rgba8(12, 12, 18, 255));
    dark_paint.anti_alias = true;

    let mut white_paint = Paint::default();
    white_paint.set_color(Color::WHITE);
    white_paint.anti_alias = true;

    // Escala adaptativa da logo: evita apagar módulos demais em URLs muito curtas (QR v1/v2)
    let max_logo_ratio = if n <= 21 {
        0.19
    } else if n <= 25 {
        0.21
    } else {
        0.235
    };
    let max_logo_dim = (qr_px * max_logo_ratio).min(LOGO_MAX_DIM as f32);
    let raw_max = (logo.width().max(logo.height()) as f32).max(1.0);
    let logo_scale = (max_logo_dim / raw_max).min(1.0);

    let center = CANVAS_SIZE as f32 * 0.5;
    let draw_logo_w = logo.width() as f32 * logo_scale;
    let draw_logo_h = logo.height() as f32 * logo_scale;
    let logo_pad = (m * 0.65).clamp(12.0, 22.0);
    let plate_w = draw_logo_w + logo_pad * 2.0;
    let plate_h = draw_logo_h + logo_pad * 2.0;
    let plate_left = center - plate_w * 0.5;
    let plate_top = center - plate_h * 0.5;
    let plate_right = center + plate_w * 0.5;
    let plate_bottom = center + plate_h * 0.5;
    let safe_margin = m * 0.14;

    // 1. Módulos de dados em estilo Pérolas HD
    let dot_radius = m * 0.43;
    let mut dots_pb = PathBuilder::new();
    for y in 0..n {
        for x in 0..n {
            if is_in_finder(x, y, n) {
                continue;
            }
            if colors[y * n + x] != QrColor::Dark {
                continue;
            }

            let cx = offset + (x as f32 + 0.5) * m;
            let cy = offset + (y as f32 + 0.5) * m;

            let overlaps_logo = cx + dot_radius > plate_left - safe_margin
                && cx - dot_radius < plate_right + safe_margin
                && cy + dot_radius > plate_top - safe_margin
                && cy - dot_radius < plate_bottom + safe_margin;
            if overlaps_logo {
                continue;
            }

            dots_pb.push_circle(cx, cy, dot_radius);
        }
    }

    if let Some(dots_path) = dots_pb.finish() {
        pixmap.fill_path(
            &dots_path,
            &dark_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 2. As 3 âncoras arredondadas nos cantos
    draw_rounded_finder(pixmap, offset, offset, m, &dark_paint, &white_paint);
    draw_rounded_finder(
        pixmap,
        offset + (n - 7) as f32 * m,
        offset,
        m,
        &dark_paint,
        &white_paint,
    );
    draw_rounded_finder(
        pixmap,
        offset,
        offset + (n - 7) as f32 * m,
        m,
        &dark_paint,
        &white_paint,
    );

    // 3. Moldura branca arredondada + Logo centralizada em alta definição
    let plate_radius = (plate_w.min(plate_h) * 0.16).clamp(14.0, 32.0);
    if let Some(plate_path) =
        rounded_rect_path(plate_left, plate_top, plate_w, plate_h, plate_radius)
    {
        pixmap.fill_path(
            &plate_path,
            &white_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    let dst_x = ((CANVAS_SIZE as f32 - draw_logo_w) * 0.5).round();
    let dst_y = ((CANVAS_SIZE as f32 - draw_logo_h) * 0.5).round();
    let logo_transform = Transform::from_row(logo_scale, 0.0, 0.0, logo_scale, dst_x, dst_y);
    let logo_paint = PixmapPaint {
        quality: if logo_scale < 0.999 {
            FilterQuality::Bicubic
        } else {
            FilterQuality::Nearest
        },
        ..PixmapPaint::default()
    };
    pixmap.draw_pixmap(0, 0, logo.as_ref(), &logo_paint, logo_transform, None);

    pixmap.save_png(output_path).map_err(|e| {
        let msg = format!("Erro ao salvar PNG: {e}");
        RenderError {
            code: ErrorCode::Q03,
            user_msg: msg.clone(),
            tech_msg: msg,
            location: "src/qr_engine.rs:render_qr_png:save_png",
        }
    })
}

/// Inicia a geração paralela do lote em threads dedicadas e retorna o canal + flag de cancelamento
pub fn start_batch_generation(
    entries: Vec<ValidLineEntry>,
    logo_path: String,
    output_dir: String,
    ctx: egui::Context,
) -> (Receiver<GenMessage>, Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_for_thread = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        let started = Instant::now();
        let total = entries.len();
        let auto_fixed = entries.iter().filter(|e| e.was_fixed).count();

        if total == 0 {
            let _ = tx.send(GenMessage::Finished(BatchSummary {
                total: 0,
                succeeded: 0,
                auto_fixed: 0,
                cancelled: false,
                internal_error_reported: false,
                primary_error_code: None,
                failed: Vec::new(),
                output_dir,
                elapsed_secs: started.elapsed().as_secs_f32(),
            }));
            ctx.request_repaint();
            return;
        }

        let _ = tx.send(GenMessage::Stage {
            progress: 0.10,
            process: "Verificando pasta".to_owned(),
        });
        ctx.request_repaint();

        if let Err(e) = fs::create_dir_all(&output_dir) {
            let _ = tx.send(GenMessage::Finished(BatchSummary {
                total,
                succeeded: 0,
                auto_fixed,
                cancelled: false,
                internal_error_reported: false,
                primary_error_code: Some(ErrorCode::A03),
                failed: vec![format!(
                    "[{}] Não foi possível acessar a pasta de destino: {e}",
                    ErrorCode::A03
                )],
                output_dir,
                elapsed_secs: started.elapsed().as_secs_f32(),
            }));
            ctx.request_repaint();
            return;
        }

        if cancel_for_thread.load(Ordering::Relaxed) {
            let _ = tx.send(GenMessage::Finished(BatchSummary {
                total,
                succeeded: 0,
                auto_fixed,
                cancelled: true,
                internal_error_reported: false,
                primary_error_code: None,
                failed: Vec::new(),
                output_dir,
                elapsed_secs: started.elapsed().as_secs_f32(),
            }));
            ctx.request_repaint();
            return;
        }

        let _ = tx.send(GenMessage::Stage {
            progress: 0.22,
            process: "Conferindo logo".to_owned(),
        });
        ctx.request_repaint();

        let logo = match load_and_prepare_logo(&logo_path) {
            Ok(p) => p,
            Err((code, err, is_internal)) => {
                if is_internal {
                    sentry::capture_runtime_error_async(
                        code,
                        "logo",
                        err.clone(),
                        "src/qr_engine.rs:load_and_prepare_logo",
                    );
                }
                let _ = tx.send(GenMessage::Finished(BatchSummary {
                    total,
                    succeeded: 0,
                    auto_fixed,
                    cancelled: false,
                    internal_error_reported: is_internal,
                    primary_error_code: Some(code),
                    failed: vec![format!("[{code}] {err}")],
                    output_dir,
                    elapsed_secs: started.elapsed().as_secs_f32(),
                }));
                ctx.request_repaint();
                return;
            }
        };

        // Prepara nomes únicos antes do processamento paralelo para evitar colisão entre threads
        let base_dir = PathBuf::from(&output_dir);
        let mut used_names: HashSet<String> = HashSet::with_capacity(total);
        let work_items: Vec<WorkItem> = entries
            .into_iter()
            .map(|entry| {
                let clean_base = sanitize_filename(&entry.name);
                let unique_stem = make_unique_stem(&clean_base, &base_dir, &mut used_names);
                let file_path = base_dir.join(format!("{unique_stem}.png"));
                WorkItem {
                    line: entry.line,
                    url: entry.url,
                    name: entry.name,
                    unique_stem,
                    file_path,
                }
            })
            .collect();

        let worker_count = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .min(total)
            .clamp(1, 8);

        let next_idx = AtomicUsize::new(0);
        let completed = AtomicUsize::new(0);
        let succeeded = AtomicUsize::new(0);
        let reported_error = AtomicBool::new(false);
        let failed_list: Mutex<Vec<(usize, ErrorCode, String)>> = Mutex::new(Vec::new());

        thread::scope(|scope| {
            for _ in 0..worker_count {
                let worker_tx = tx.clone();
                let worker_ctx = ctx.clone();
                let cancel_ref = &cancel_for_thread;
                let items_ref = &work_items;
                let logo_ref = &logo;
                let next_idx_ref = &next_idx;
                let completed_ref = &completed;
                let succeeded_ref = &succeeded;
                let reported_ref = &reported_error;
                let failed_ref = &failed_list;

                scope.spawn(move || {
                    // Reutiliza um único Pixmap HD por thread durante todo o lote
                    let Some(mut pixmap) = Pixmap::new(CANVAS_SIZE, CANVAS_SIZE) else {
                        if !reported_ref.swap(true, Ordering::Relaxed) {
                            sentry::capture_runtime_error_async(
                                ErrorCode::Q02,
                                "qr_engine",
                                "Falha ao alocar buffer Pixmap HD (1200x1200) na memória.",
                                "src/qr_engine.rs:start_batch_generation:alloc",
                            );
                        }
                        if let Ok(mut guard) = failed_ref.lock() {
                            guard.push((
                                0,
                                ErrorCode::Q02,
                                format!(
                                    "[{}] Falha ao alocar buffer HD na memória.",
                                    ErrorCode::Q02
                                ),
                            ));
                        }
                        return;
                    };

                    loop {
                        if cancel_ref.load(Ordering::Relaxed) {
                            break;
                        }

                        let idx = next_idx_ref.fetch_add(1, Ordering::Relaxed);
                        if idx >= items_ref.len() {
                            break;
                        }

                        let item = &items_ref[idx];
                        match render_qr_png(&item.url, logo_ref, &mut pixmap, &item.file_path) {
                            Ok(()) => {
                                succeeded_ref.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(err) => {
                                // Envia no máximo 1 relatório técnico por lote (sem URL ou nome do aluno)
                                if !reported_ref.swap(true, Ordering::Relaxed) {
                                    sentry::capture_runtime_error_async(
                                        err.code,
                                        "qr_engine",
                                        err.tech_msg,
                                        err.location,
                                    );
                                }
                                if let Ok(mut guard) = failed_ref.lock() {
                                    guard.push((
                                        item.line,
                                        err.code,
                                        format!(
                                            "[{}] Linha {} ({}) — {}",
                                            err.code, item.line, item.name, err.user_msg
                                        ),
                                    ));
                                }
                            }
                        }

                        let done = completed_ref.fetch_add(1, Ordering::Relaxed) + 1;
                        let step_prog = 0.22 + (done as f32 / total as f32) * 0.72;
                        let _ = worker_tx.send(GenMessage::Stage {
                            progress: step_prog,
                            process: format!("Salvando {}.png", item.unique_stem),
                        });
                        worker_ctx.request_repaint();
                    }
                });
            }
        });

        let was_cancelled = cancel_for_thread.load(Ordering::Relaxed);
        let mut failed_entries = failed_list.into_inner().unwrap_or_default();
        failed_entries.sort_by_key(|(line, _, _)| *line);
        let primary_error_code = failed_entries.first().map(|(_, code, _)| *code);
        let failed: Vec<String> = failed_entries
            .into_iter()
            .map(|(_, _, msg)| msg)
            .collect();

        if !was_cancelled {
            let _ = tx.send(GenMessage::Stage {
                progress: 1.0,
                process: "Finalizando arquivos".to_owned(),
            });
        }

        let _ = tx.send(GenMessage::Finished(BatchSummary {
            total,
            succeeded: succeeded.load(Ordering::Relaxed),
            auto_fixed,
            cancelled: was_cancelled,
            internal_error_reported: reported_error.load(Ordering::Relaxed),
            primary_error_code,
            failed,
            output_dir,
            elapsed_secs: started.elapsed().as_secs_f32(),
        }));
        ctx.request_repaint();
    });

    (rx, cancel_flag)
}