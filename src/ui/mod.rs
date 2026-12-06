pub mod editor;
pub mod icons;
pub mod widgets;

use egui::{
    pos2,
    text::{LayoutJob, TextFormat},
    vec2, Align, Align2, Area, Button, CentralPanel, Color32, Context, CursorIcon, FontData,
    FontDefinitions, FontFamily, FontId, Frame, Id, Label, Layout, Margin, OpenUrl, Order,
    PointerButton, Rect, ResizeDirection, RichText, Rounding, ScrollArea, Sense, Stroke, Ui,
    ViewportCommand,
};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::constants::{APP_NAME, APP_VERSION, AUTHOR_NAME, SENTRY_DSN};
use crate::errors::ErrorCode;
use crate::qr_engine::{self, BatchSummary, GenMessage};
use crate::sentry::{self, CrashNotice};
use crate::storage;
use crate::theme::{lerp_color, Palette, UserTheme, ACTIVE_SEASONAL_THEME};
use crate::ui::icons::WindowControl;
use crate::updater::{self, CheckOutcome, UpdateInfo, UpdateInstallMessage};
use crate::url_utils::{self, InvalidLine, LinksValidation};

const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStatus {
    Checking,
    Available,
    UpToDateAnimating(Instant),
    UpToDateDone,
}

#[derive(Debug, Clone)]
struct ErrorNoticeModal {
    code: ErrorCode,
    title: String,
    description: String,
    location: String,
    sent_to_server: bool,
}

pub struct PrismQrApp {
    pub theme: UserTheme,
    pub links_input: String,
    pub logo_path: Option<String>,
    pub output_dir: Option<String>,
    pub status_msg: String,
    pub update_status: UpdateStatus,
    pub is_generating: bool,
    // Cache de validação e estado visual para evitar recalcular a 60 fps
    cached_validation: LinksValidation,
    last_applied_theme: UserTheme,
    last_applied_light_t: f32,
    // Etapa 2: persistência, autosave silencioso e modais de confirmação
    folder_confirmed_this_session: bool,
    show_folder_confirm_modal: bool,
    show_exit_confirm_modal: bool,
    allow_force_close: bool,
    pending_recovery_draft: Option<String>,
    last_saved_links: String,
    dirty_since: Option<Instant>,
    // Etapa 3: motor paralelo em thread dedicada + linha do tempo suave + cancelamento
    gen_rx: Option<Receiver<GenMessage>>,
    gen_cancel: Option<Arc<AtomicBool>>,
    gen_cancelling: bool,
    gen_stages: Vec<(f32, String)>,
    gen_real_progress: f32,
    gen_display_progress: f32,
    gen_last_tick: Option<Instant>,
    gen_process_label: String,
    pending_gen_summary: Option<BatchSummary>,
    gen_complete_hold: Option<Instant>,
    gen_summary: Option<BatchSummary>,
    // Etapa 4A: telemetria automática de erros (Sentry)
    crash_notice_rx: Option<Receiver<CrashNotice>>,
    active_error_notice: Option<ErrorNoticeModal>,
    // Etapa 4B: atualizador automático via GitHub (checagem + modal de changelog + download)
    update_check_rx: Option<Receiver<CheckOutcome>>,
    available_update: Option<UpdateInfo>,
    show_update_modal: bool,
    update_install_rx: Option<Receiver<UpdateInstallMessage>>,
    is_installing_update: bool,
    update_progress: f32,
    update_stage: String,
    update_bytes_label: String,
    update_error: Option<(ErrorCode, String)>,
    update_simulated_done: bool,
}

impl PrismQrApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::configure_fonts(&cc.egui_ctx);

        let loaded = storage::load_config();
        let recovery_draft = storage::load_draft();
        let crash_notice_rx = sentry::check_pending_crash_async(cc.egui_ctx.clone());
        let update_check_rx = Some(updater::check_for_updates_async(cc.egui_ctx.clone()));

        let palette = Palette::from_themes(loaded.theme, ACTIVE_SEASONAL_THEME);
        palette.apply_to_ctx(&cc.egui_ctx, loaded.theme);

        // Impede seleção/cópia de textos da interface (mantendo o editor livre)
        cc.egui_ctx.style_mut(|style| {
            style.interaction.selectable_labels = false;
        });

        let mut initial_status = if loaded.had_missing_paths {
            "Algum caminho salvo não foi encontrado — selecione novamente na barra lateral."
                .to_owned()
        } else if loaded.logo_path.is_some() && loaded.output_dir.is_some() {
            "Configurações restauradas. Cole os links para iniciar.".to_owned()
        } else {
            "Selecione a logo, a pasta e cole os links para iniciar.".to_owned()
        };

        if loaded.had_missing_paths {
            if let Err(err) =
                storage::save_config(loaded.theme, &loaded.logo_path, &loaded.output_dir)
            {
                initial_status = format!(
                    "[{}] Aviso ao atualizar configuração: {err}",
                    ErrorCode::A01
                );
            }
        }

        let initial_light_t = if loaded.theme == UserTheme::Light {
            1.0
        } else {
            0.0
        };

        Self {
            theme: loaded.theme,
            links_input: String::new(),
            logo_path: loaded.logo_path,
            output_dir: loaded.output_dir,
            status_msg: initial_status,
            update_status: UpdateStatus::Checking,
            is_generating: false,
            cached_validation: LinksValidation::default(),
            last_applied_theme: loaded.theme,
            last_applied_light_t: initial_light_t,
            folder_confirmed_this_session: false,
            show_folder_confirm_modal: false,
            show_exit_confirm_modal: false,
            allow_force_close: false,
            pending_recovery_draft: recovery_draft,
            last_saved_links: String::new(),
            dirty_since: None,
            gen_rx: None,
            gen_cancel: None,
            gen_cancelling: false,
            gen_stages: Vec::new(),
            gen_real_progress: 0.0,
            gen_display_progress: 0.0,
            gen_last_tick: None,
            gen_process_label: String::new(),
            pending_gen_summary: None,
            gen_complete_hold: None,
            gen_summary: None,
            crash_notice_rx,
            active_error_notice: None,
            update_check_rx,
            available_update: None,
            show_update_modal: false,
            update_install_rx: None,
            is_installing_update: false,
            update_progress: 0.0,
            update_stage: String::new(),
            update_bytes_label: String::new(),
            update_error: None,
            update_simulated_done: false,
        }
    }

    fn revalidate_links(&mut self) {
        self.cached_validation = url_utils::validate_links_text(&self.links_input);
    }

    fn persist_config(&mut self) {
        if let Err(err) = storage::save_config(self.theme, &self.logo_path, &self.output_dir) {
            self.status_msg = format!("[{}] Aviso ao salvar configuração: {err}", ErrorCode::A01);
        }
    }

    fn has_active_modal(&self) -> bool {
        self.show_exit_confirm_modal
            || self.active_error_notice.is_some()
            || self.show_update_modal
            || self.pending_recovery_draft.is_some()
            || self.show_folder_confirm_modal
            || self.gen_summary.is_some()
    }

    fn request_cancel_generation(&mut self) {
        if let Some(flag) = &self.gen_cancel {
            flag.store(true, Ordering::Relaxed);
        }
        self.gen_cancelling = true;
        self.gen_process_label = "Cancelando lote...".to_owned();
        self.status_msg =
            "Cancelando geração — aguardando arquivo atual concluir com segurança.".to_owned();
    }

    /// Recebe o resultado da consulta às Releases do GitHub em segundo plano
    fn poll_update_check(&mut self) {
        let mut clear_rx = false;
        if let Some(rx) = &self.update_check_rx {
            match rx.try_recv() {
                Ok(CheckOutcome::UpToDate) => {
                    self.update_status = UpdateStatus::UpToDateAnimating(Instant::now());
                    clear_rx = true;
                }
                Ok(CheckOutcome::Available(info)) => {
                    self.status_msg = if info.is_simulated {
                        format!(
                            "Modo teste: atualização v{} pronta para visualização no topo.",
                            info.version
                        )
                    } else {
                        format!(
                            "Nova versão v{} disponível — clique na seta verde para atualizar.",
                            info.version
                        )
                    };
                    self.available_update = Some(info);
                    self.update_status = UpdateStatus::Available;
                    clear_rx = true;
                }
                Ok(CheckOutcome::Failed {
                    code,
                    message,
                    is_offline,
                }) => {
                    self.update_status = UpdateStatus::UpToDateDone;
                    if !is_offline {
                        self.status_msg = format!("[{code}] {message}");
                    }
                    clear_rx = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    if self.update_status == UpdateStatus::Checking {
                        self.update_status = UpdateStatus::UpToDateDone;
                    }
                    clear_rx = true;
                }
            }
        }

        if clear_rx {
            self.update_check_rx = None;
        }
    }

    /// Dispara o download e a auto-substituição segura da atualização selecionada
    fn start_update_install(&mut self, ctx: &Context) {
        let Some(info) = self.available_update.clone() else {
            return;
        };
        if self.is_installing_update {
            return;
        }

        self.is_installing_update = true;
        self.update_error = None;
        self.update_simulated_done = false;
        self.update_progress = 0.02;
        self.update_stage = "Iniciando download...".to_owned();
        self.update_bytes_label =
            "Não feche o aplicativo — o PrismQR será reiniciado automaticamente.".to_owned();
        self.status_msg = format!("Baixando atualização v{}...", info.version);

        let rx = updater::start_download_and_apply_async(info, ctx.clone());
        self.update_install_rx = Some(rx);
        ctx.request_repaint();
    }

    /// Consome o progresso do download da atualização e fecha o app para concluir a troca
    fn poll_update_install(&mut self, ctx: &Context) {
        let mut disconnected = false;
        let mut finished = false;

        if let Some(rx) = &self.update_install_rx {
            loop {
                match rx.try_recv() {
                    Ok(UpdateInstallMessage::Progress {
                        progress,
                        downloaded_bytes,
                        total_bytes,
                        stage,
                    }) => {
                        self.update_progress = progress.clamp(0.0, 1.0);
                        self.update_stage = stage;
                        self.update_bytes_label = match total_bytes {
                            Some(total) if downloaded_bytes > 0 => format!(
                                "Transferido: {} de {}  ·  Não feche o aplicativo.",
                                updater::format_bytes(downloaded_bytes),
                                updater::format_bytes(total)
                            ),
                            _ if downloaded_bytes > 0 => format!(
                                "Transferido: {}  ·  Não feche o aplicativo.",
                                updater::format_bytes(downloaded_bytes)
                            ),
                            _ => "Não feche o aplicativo — o PrismQR será reiniciado automaticamente."
                                .to_owned(),
                        };
                    }
                    Ok(UpdateInstallMessage::ReadyToRestart) => {
                        self.is_installing_update = false;
                        self.update_progress = 1.0;
                        self.update_stage = "Reiniciando...".to_owned();
                        self.allow_force_close = true;
                        finished = true;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                        break;
                    }
                    Ok(UpdateInstallMessage::SimulatedDone) => {
                        self.is_installing_update = false;
                        self.update_progress = 1.0;
                        self.update_stage = "Simulação concluída".to_owned();
                        self.update_simulated_done = true;
                        self.status_msg =
                            "Simulação de atualização concluída com sucesso (modo teste)."
                                .to_owned();
                        finished = true;
                        break;
                    }
                    Ok(UpdateInstallMessage::Failed { code, user_msg }) => {
                        self.is_installing_update = false;
                        self.update_error = Some((code, user_msg.clone()));
                        self.status_msg = format!("[{code}] Falha na atualização: {user_msg}");
                        finished = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }

        if finished {
            self.update_install_rx = None;
            return;
        }

        if disconnected && self.is_installing_update {
            self.is_installing_update = false;
            self.update_install_rx = None;
            let msg = "O processo de atualização encerrou inesperadamente.".to_owned();
            sentry::capture_runtime_error_async(
                ErrorCode::U02,
                "updater",
                msg.clone(),
                "src/ui/mod.rs:poll_update_install:disconnected",
            );
            self.update_error = Some((ErrorCode::U02, msg.clone()));
            self.status_msg = format!("[{}] {msg}", ErrorCode::U02);
        }
    }

    /// Recebe a confirmação da thread de verificação de crash da sessão anterior
    fn poll_crash_notice(&mut self) {
        let mut clear_rx = false;
        if let Some(rx) = &self.crash_notice_rx {
            match rx.try_recv() {
                Ok(notice) => {
                    let description = if notice.sent_to_server {
                        "O PrismQR detectou um erro inesperado na última sessão. O relatório técnico já foi enviado automaticamente aos desenvolvedores para correção — nenhum link ou dado pessoal foi compartilhado.".to_owned()
                    } else {
                        "O PrismQR detectou um erro inesperado na última sessão e gravou o diagnóstico completo em sentry_last_payload.json (modo teste local — configure SENTRY_DSN para envio online).".to_owned()
                    };

                    self.status_msg = if notice.sent_to_server {
                        format!(
                            "[{}] Erro da sessão anterior enviado automaticamente aos desenvolvedores.",
                            notice.code
                        )
                    } else {
                        format!(
                            "[{}] Erro da sessão anterior detectado (Sentry em modo teste local).",
                            notice.code
                        )
                    };

                    self.active_error_notice = Some(ErrorNoticeModal {
                        code: notice.code,
                        title: "Erro detectado na sessão anterior".to_owned(),
                        description,
                        location: notice.location,
                        sent_to_server: notice.sent_to_server,
                    });
                    clear_rx = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    clear_rx = true;
                }
            }
        }

        if clear_rx {
            self.crash_notice_rx = None;
        }
    }

    /// Consome etapas da thread de geração e anima a barra gradualmente (0, 1, 2, 3, 4%... até 100%)
    fn poll_generation(&mut self, ctx: &Context, is_hidden: bool) {
        let mut disconnected = false;

        if let Some(rx) = &self.gen_rx {
            loop {
                match rx.try_recv() {
                    Ok(GenMessage::Stage { progress, process }) => {
                        let p = progress.clamp(0.0, 1.0);
                        if p > self.gen_real_progress {
                            self.gen_real_progress = p;
                        }
                        // Mantém a linha do tempo em ordem crescente de progresso
                        if let Some(last) = self.gen_stages.last_mut() {
                            if (last.0 - p).abs() < 0.001 {
                                last.1 = process;
                            } else if p > last.0 {
                                self.gen_stages.push((p, process));
                            }
                        } else {
                            self.gen_stages.push((p, process));
                        }
                    }
                    Ok(GenMessage::Finished(summary)) => {
                        self.pending_gen_summary = Some(summary);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }

        if !self.is_generating {
            return;
        }

        // Proteção contra pane inesperada na thread do motor (código Q04) + envio automático ao Sentry
        if disconnected && self.pending_gen_summary.is_none() {
            self.is_generating = false;
            self.gen_rx = None;
            self.gen_cancel = None;
            self.gen_cancelling = false;
            self.gen_stages.clear();
            self.gen_real_progress = 0.0;
            self.gen_last_tick = None;
            self.gen_complete_hold = None;
            self.show_exit_confirm_modal = false;

            sentry::capture_runtime_error_async(
                ErrorCode::Q04,
                "qr_engine",
                "A thread do motor de geração encerrou inesperadamente antes de finalizar o lote.",
                "src/ui/mod.rs:poll_generation",
            );

            let sent_online = SENTRY_DSN.is_some();
            self.status_msg = if sent_online {
                format!(
                    "[{}] Erro interno detectado — relatório enviado automaticamente aos desenvolvedores.",
                    ErrorCode::Q04
                )
            } else {
                format!(
                    "[{}] Erro interno detectado no motor (Sentry em modo teste local).",
                    ErrorCode::Q04
                )
            };

            self.active_error_notice = Some(ErrorNoticeModal {
                code: ErrorCode::Q04,
                title: "Ocorreu um erro interno".to_owned(),
                description: if sent_online {
                    "O motor de geração encontrou uma falha inesperada e precisou ser interrompido. O relatório técnico já foi enviado automaticamente aos desenvolvedores para correção.".to_owned()
                } else {
                    "O motor de geração encontrou uma falha inesperada e precisou ser interrompido. O diagnóstico foi gravado em sentry_last_payload.json (modo teste local).".to_owned()
                },
                location: "src/ui/mod.rs:poll_generation".to_owned(),
                sent_to_server: sent_online,
            });
            return;
        }

        // Em caso de cancelamento ou falha imediata sem arquivos gerados, encerra na hora
        if let Some(summary) = &self.pending_gen_summary {
            if summary.cancelled || (summary.succeeded == 0 && !summary.failed.is_empty()) {
                let summary = self.pending_gen_summary.take().unwrap();
                self.finish_generation(summary);
                return;
            }
        }

        // Em janela minimizada, reduz repaints para ~4 Hz e conclui logo quando o lote terminar
        if is_hidden {
            if let Some(summary) = self.pending_gen_summary.take() {
                self.finish_generation(summary);
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
            return;
        }

        ctx.request_repaint();

        let now = Instant::now();
        let dt = match self.gen_last_tick {
            Some(prev) => now.saturating_duration_since(prev).as_secs_f32().min(0.020),
            // Primeiro frame sempre exibe 0% antes de começar a subir gradualmente
            None => 0.0,
        };
        self.gen_last_tick = Some(now);

        let target = if self.pending_gen_summary.is_some() {
            1.0
        } else {
            self.gen_real_progress
        };

        if dt > 0.0 && self.gen_display_progress < target {
            // Sobe passo a passo (0, 1, 2, 3, 4%...) com aceleração suave e teto de ~1,1% por frame
            let ramp = (self.gen_display_progress / 0.18).clamp(0.0, 1.0);
            let speed = 0.42 + ramp * 0.30;
            let step = (speed * dt).min(0.011);
            self.gen_display_progress = (self.gen_display_progress + step).min(target);
        }

        // Sincroniza o texto do processo atual com o % exibido na barra
        if !self.gen_cancelling {
            if self.gen_display_progress >= 0.999 && self.pending_gen_summary.is_some() {
                self.gen_process_label = "Concluído".to_owned();
            } else if let Some((_, label)) = self
                .gen_stages
                .iter()
                .find(|(p, _)| *p >= self.gen_display_progress)
            {
                self.gen_process_label = label.clone();
            } else if let Some((_, last_label)) = self.gen_stages.last() {
                self.gen_process_label = last_label.clone();
            }
        }

        if self.pending_gen_summary.is_some() && self.gen_display_progress >= 0.999 {
            self.gen_display_progress = 1.0;
            self.gen_process_label = "Concluído".to_owned();
            let hold = *self.gen_complete_hold.get_or_insert_with(Instant::now);
            if hold.elapsed().as_secs_f32() >= 0.22 {
                if let Some(summary) = self.pending_gen_summary.take() {
                    self.finish_generation(summary);
                }
            }
        }
    }

    fn finish_generation(&mut self, summary: BatchSummary) {
        self.is_generating = false;
        self.gen_rx = None;
        self.gen_cancel = None;
        self.gen_cancelling = false;
        self.gen_stages.clear();
        self.gen_real_progress = 0.0;
        self.gen_last_tick = None;
        self.gen_complete_hold = None;
        self.show_exit_confirm_modal = false;

        let code_prefix = summary
            .primary_error_code
            .map(|c| format!("[{c}] "))
            .unwrap_or_default();

        if summary.cancelled {
            self.status_msg = format!(
                "Geração cancelada — {} de {} arquivo(s) salvos antes de parar.",
                summary.succeeded, summary.total
            );
        } else if summary.failed.is_empty() {
            let plural = if summary.succeeded == 1 {
                "QR Code gerado"
            } else {
                "QR Codes gerados"
            };
            self.status_msg = format!(
                "Concluído! {} {plural} em {:.1}s.",
                summary.succeeded, summary.elapsed_secs
            );
        } else if summary.internal_error_reported {
            self.status_msg = format!(
                "{code_prefix}Erro interno ({} gerado(s), {} falha(s)) — relatório registrado no Sentry.",
                summary.succeeded,
                summary.failed.len()
            );
        } else {
            self.status_msg = format!(
                "{code_prefix}Finalizado com {} gerado(s) e {} erro(s).",
                summary.succeeded,
                summary.failed.len()
            );
        }

        self.gen_summary = Some(summary);
    }

    /// Autosave silencioso de 10s (usa request_repaint_after para manter 0% CPU em repouso)
    fn tick_autosave(&mut self, ctx: &Context) {
        if self.pending_recovery_draft.is_some() {
            return;
        }

        if self.links_input != self.last_saved_links {
            if self.links_input.trim().is_empty() {
                storage::clear_draft();
                self.last_saved_links = self.links_input.clone();
                self.dirty_since = None;
            } else {
                let since = *self.dirty_since.get_or_insert_with(Instant::now);
                let elapsed = since.elapsed();
                if elapsed >= AUTOSAVE_INTERVAL {
                    match storage::save_draft(&self.links_input) {
                        Ok(()) => {
                            self.last_saved_links = self.links_input.clone();
                            self.dirty_since = None;
                        }
                        Err(err) => {
                            self.status_msg =
                                format!("[{}] Aviso no autosave: {err}", ErrorCode::A02);
                            self.dirty_since = Some(Instant::now());
                            ctx.request_repaint_after(AUTOSAVE_INTERVAL);
                        }
                    }
                } else {
                    ctx.request_repaint_after(AUTOSAVE_INTERVAL.saturating_sub(elapsed));
                }
            }
        } else {
            self.dirty_since = None;
        }
    }

    /// Carrega fontes estilizadas do sistema (com fallback seguro caso não existam)
    fn configure_fonts(ctx: &Context) {
        let mut fonts = FontDefinitions::default();
        let default_prop = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();

        let version_family = FontFamily::Name("version".into());
        let line_num_family = FontFamily::Name("line_num".into());
        let mut styled_list = Vec::new();
        for path in [
            r"C:\Windows\Fonts\seguisb.ttf",
            r"C:\Windows\Fonts\bahnschrift.ttf",
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("prismqr_styled".to_owned(), FontData::from_owned(bytes));
                styled_list.push("prismqr_styled".to_owned());
                break;
            }
        }
        styled_list.extend(default_prop.iter().cloned());
        fonts
            .families
            .insert(line_num_family, styled_list.clone());
        fonts.families.insert(version_family, styled_list);

        let bold_family = FontFamily::Name("bold".into());
        let mut bold_list = Vec::new();
        for path in [
            r"C:\Windows\Fonts\segoeuib.ttf",
            r"C:\Windows\Fonts\arialbd.ttf",
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("prismqr_bold".to_owned(), FontData::from_owned(bytes));
                bold_list.push("prismqr_bold".to_owned());
                break;
            }
        }
        bold_list.extend(default_prop);
        fonts.families.insert(bold_family, bold_list);

        ctx.set_fonts(fonts);
    }

    fn format_invalid_badge(invalid_lines: &[InvalidLine]) -> (String, String) {
        let label = match invalid_lines.len() {
            1 => format!("1 linha errada — Linha {}", invalid_lines[0].line),
            2 => format!(
                "2 linhas erradas — Linhas {}, {}",
                invalid_lines[0].line, invalid_lines[1].line
            ),
            n => format!(
                "{n} linhas erradas — Linhas {}, {} +{}",
                invalid_lines[0].line,
                invalid_lines[1].line,
                n - 2
            ),
        };

        let max_preview = 10usize;
        let mut details: Vec<String> = invalid_lines
            .iter()
            .take(max_preview)
            .map(|item| format!("Linha {} — {}", item.line, item.reason.description()))
            .collect();

        if invalid_lines.len() > max_preview {
            details.push(format!(
                "… e mais {} linha(s) com erro.",
                invalid_lines.len() - max_preview
            ));
        }

        (label, details.join("\n"))
    }

    fn pick_logo(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Imagens", &["png", "jpg", "jpeg", "webp"])
            .pick_file()
        {
            let file_name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            self.logo_path = Some(path.to_string_lossy().to_string());
            self.status_msg = format!("Logo salva: {file_name}");
            self.persist_config();
        }
    }

    fn pick_folder(&mut self) -> bool {
        if let Some(path) = rfd::FileDialog::new().pick_folder() {
            let dir_name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path.to_string_lossy().to_string());
            self.output_dir = Some(path.to_string_lossy().to_string());
            self.folder_confirmed_this_session = true;
            self.status_msg = format!("Destino salvo: {dir_name}");
            self.persist_config();
            true
        } else {
            false
        }
    }

    fn open_folder_in_explorer(folder_path: &str) {
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("explorer").arg(folder_path).spawn();
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = Command::new("xdg-open").arg(folder_path).spawn();
        }
    }

    /// Validação completa antes de iniciar a geração (ou abrir o popup de confirmação)
    fn handle_generate_clicked(&mut self, ctx: &Context) {
        if self.is_generating {
            return;
        }

        match &self.logo_path {
            None => {
                self.status_msg = "Selecione uma logo central antes de gerar.".to_owned();
                return;
            }
            Some(p) if !Path::new(p).is_file() => {
                self.logo_path = None;
                self.status_msg =
                    "A logo salva não foi encontrada no disco. Selecione outra imagem.".to_owned();
                self.persist_config();
                return;
            }
            Some(_) => {}
        }

        match &self.output_dir {
            None => {
                self.status_msg = "Escolha uma pasta de destino antes de gerar.".to_owned();
                return;
            }
            Some(p) if !Path::new(p).is_dir() => {
                self.output_dir = None;
                self.folder_confirmed_this_session = false;
                self.status_msg =
                    "A pasta salva não existe mais. Escolha uma nova pasta de destino.".to_owned();
                self.persist_config();
                return;
            }
            Some(_) => {}
        }

        if self.cached_validation.valid_lines.is_empty()
            && self.cached_validation.invalid_lines.is_empty()
        {
            self.status_msg = "Cole ao menos uma linha (LINK NOME) para gerar.".to_owned();
            return;
        }

        if !self.cached_validation.invalid_lines.is_empty() {
            let n = self.cached_validation.invalid_lines.len();
            self.status_msg = if n == 1 {
                format!(
                    "Corrija a linha {} antes de gerar os QR Codes.",
                    self.cached_validation.invalid_lines[0].line
                )
            } else {
                format!("Corrija as {n} linhas em vermelho antes de gerar os QR Codes.")
            };
            return;
        }

        if !self.folder_confirmed_this_session {
            self.show_folder_confirm_modal = true;
        } else {
            self.start_generation(ctx);
        }
    }

    /// Dispara o motor paralelo HD de QR Codes em threads dedicadas
    fn start_generation(&mut self, ctx: &Context) {
        let (Some(logo_path), Some(output_dir)) = (self.logo_path.clone(), self.output_dir.clone())
        else {
            return;
        };

        let entries = url_utils::extract_valid_entries(&self.links_input);
        if entries.is_empty() {
            self.status_msg = "Nenhuma linha válida encontrada para gerar.".to_owned();
            return;
        }

        let total = entries.len();
        self.is_generating = true;
        self.gen_cancelling = false;
        self.gen_summary = None;
        self.pending_gen_summary = None;
        self.gen_complete_hold = None;
        self.gen_stages.clear();
        self.gen_real_progress = 0.0;
        self.gen_display_progress = 0.0;
        self.gen_last_tick = None;
        self.gen_process_label = "Verificando pasta".to_owned();

        let item_word = if total == 1 { "arquivo" } else { "arquivos" };
        self.status_msg = format!("Lote em HD (1200×1200) — {total} {item_word} na fila.");

        let (rx, cancel_flag) =
            qr_engine::start_batch_generation(entries, logo_path, output_dir, ctx.clone());
        self.gen_rx = Some(rx);
        self.gen_cancel = Some(cancel_flag);
        ctx.request_repaint();
    }

    fn truncate_end(text: &str, max_chars: usize) -> String {
        let total = text.chars().count();
        if total <= max_chars {
            text.to_owned()
        } else {
            let tail: String = text.chars().skip(total - max_chars + 1).collect();
            format!("…{tail}")
        }
    }

    /// Mantém o início do processo e do nome do arquivo sempre visíveis, ocultando só o final antes de `.png`
    fn truncate_process_label(text: &str, max_chars: usize) -> String {
        let total = text.chars().count();
        if total <= max_chars {
            return text.to_owned();
        }

        if let Some(stem) = text.strip_suffix(".png") {
            let suffix = "... .png";
            let keep = max_chars.saturating_sub(suffix.chars().count()).max(4);
            let head: String = stem.chars().take(keep).collect();
            format!("{}{suffix}", head.trim_end())
        } else {
            let keep = max_chars.saturating_sub(3).max(4);
            let head: String = text.chars().take(keep).collect();
            format!("{}...", head.trim_end())
        }
    }

    fn file_display_name(path: &str) -> String {
        Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_owned())
    }

    /// Permite redimensionar a janela customizada pelas bordas sem sobrepor os botões da barra de título
    fn handle_window_resize(ctx: &Context, is_maximized: bool) {
        if is_maximized {
            return;
        }
        let rect = ctx.screen_rect();
        if rect.width() < 200.0 || rect.height() < 100.0 {
            return;
        }
        let edge = 6.0;

        let (hover_pos, primary_pressed) = ctx.input(|i| {
            (
                i.pointer.hover_pos(),
                i.pointer.button_pressed(PointerButton::Primary),
            )
        });

        let Some(pos) = hover_pos else {
            return;
        };

        // Evita que a zona de resize superior atrapalhe o clique nos botões —, □ e ✕
        let over_titlebar_controls =
            pos.x >= rect.right() - 138.0 && pos.y > rect.top() + 2.0 && pos.y <= rect.top() + 34.0;
        if over_titlebar_controls && pos.x < rect.right() - 3.0 {
            return;
        }

        let left = pos.x <= rect.left() + edge;
        let right = pos.x >= rect.right() - edge;
        let top = pos.y <= rect.top() + edge;
        let bottom = pos.y >= rect.bottom() - edge;

        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
            (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
            (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
            (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
            (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
            (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
            (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
            (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
            _ => None,
        };

        if let Some((resize_dir, cursor)) = dir {
            ctx.set_cursor_icon(cursor);
            if primary_pressed {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
            }
        }
    }

    /// Barra de título fina, arrastável e com controles alinhados
    fn render_title_bar(
        &mut self,
        ui: &mut Ui,
        ctx: &Context,
        palette: &Palette,
        is_maximized: bool,
    ) {
        let bar_h = 34.0;
        let resp = Frame::none()
            .fill(palette.bg_titlebar)
            .inner_margin(Margin::symmetric(14.0, 0.0))
            .show(ui, |ui| {
                ui.set_height(bar_h);
                ui.spacing_mut().item_spacing = vec2(4.0, 0.0);

                ui.horizontal_centered(|ui| {
                    let controls_w = 124.0;
                    let drag_w = (ui.available_width() - controls_w).max(80.0);

                    let (drag_rect, drag_resp) =
                        ui.allocate_exact_size(vec2(drag_w, bar_h), Sense::click_and_drag());

                    if drag_resp.drag_started_by(PointerButton::Primary) {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                    }

                    let dot_center = pos2(drag_rect.left() + 4.0, drag_rect.center().y);
                    ui.painter().circle_filled(dot_center, 3.2, palette.grad_mid);
                    ui.painter().text(
                        pos2(drag_rect.left() + 16.0, drag_rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("{APP_NAME}  ·  Gerador de QR Codes"),
                        FontId::proportional(11.5),
                        palette.text_muted,
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;

                        if icons::window_control_button(ui, WindowControl::Close, palette).clicked()
                        {
                            if self.is_installing_update {
                                self.status_msg =
                                    "Aguarde o fim da atualização antes de fechar o PrismQR."
                                        .to_owned();
                            } else if self.is_generating {
                                self.show_exit_confirm_modal = true;
                            } else {
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                        }
                        if icons::window_control_button(
                            ui,
                            WindowControl::Maximize(is_maximized),
                            palette,
                        )
                        .clicked()
                        {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                        }
                        if icons::window_control_button(ui, WindowControl::Minimize, palette)
                            .clicked()
                        {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                    });
                });
            });

        let r = resp.response.rect;
        ui.painter().line_segment(
            [pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())],
            Stroke::new(1.0_f32, palette.border_divider),
        );
    }

    /// Sidebar fixa à esquerda: marca limpa + cards de Logo/Pasta + rodapé centralizado
    fn render_sidebar(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        light_t: f32,
        width: f32,
        height: f32,
    ) {
        let controls_enabled = !self.is_generating && !self.has_active_modal();

        let sidebar_resp = Frame::none()
            .fill(palette.bg_sidebar)
            .inner_margin(Margin {
                left: 18.0,
                right: 18.0,
                top: 20.0,
                bottom: 14.0,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                let inner_w = (width - 36.0).max(180.0);
                ui.set_width(inner_w);
                ui.set_min_height((height - 34.0).max(200.0));

                // --- BLOCO DE MARCA ---
                ui.allocate_ui_with_layout(
                    vec2(inner_w, 42.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        widgets::brand_prism_badge(ui, palette);
                        ui.label(
                            RichText::new(APP_NAME)
                                .font(FontId::new(20.5, FontFamily::Name("bold".into())))
                                .color(palette.text_primary),
                        );
                    },
                );

                ui.add_space(14.0);

                let (sep_rect, _) = ui.allocate_exact_size(vec2(inner_w, 1.0), Sense::hover());
                ui.painter().line_segment(
                    [sep_rect.left_center(), sep_rect.right_center()],
                    Stroke::new(1.0_f32, palette.border_divider),
                );

                ui.add_space(12.0);

                ui.label(
                    RichText::new("CONFIGURAÇÃO")
                        .font(FontId::proportional(10.5))
                        .strong()
                        .color(palette.text_muted),
                );

                ui.add_space(8.0);

                // --- CARD 1: Logo Central ---
                let logo_accent = if self.logo_path.is_some() {
                    palette.status_green
                } else {
                    palette.status_amber
                };

                widgets::sidebar_accent_card(ui, palette, logo_accent, inner_w, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        icons::mini_image_icon(ui, palette);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new("Logo Central")
                                    .font(FontId::proportional(13.5))
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new("Marca no centro do QR")
                                    .font(FontId::proportional(11.0))
                                    .color(palette.text_muted),
                            );
                        });
                    });

                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        if let Some(path) = self.logo_path.clone() {
                            let name = Self::truncate_end(&Self::file_display_name(&path), 14);
                            ui.label(
                                RichText::new(name)
                                    .font(FontId::proportional(12.0))
                                    .color(palette.text_secondary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                widgets::status_badge(
                                    ui,
                                    "Salva",
                                    palette.status_green,
                                    palette.status_green_bg,
                                );
                            });
                        } else {
                            ui.label(
                                RichText::new("Nenhuma")
                                    .font(FontId::proportional(12.0))
                                    .color(palette.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                widgets::status_badge(
                                    ui,
                                    "Pendente",
                                    palette.status_amber,
                                    palette.status_amber_bg,
                                );
                            });
                        }
                    });

                    ui.add_space(10.0);

                    let btn_w = ui.available_width().max(120.0);
                    let label = if self.logo_path.is_some() {
                        "Alterar Logo"
                    } else {
                        "Selecionar Logo"
                    };
                    if widgets::gradient_outline_button(
                        ui,
                        label,
                        vec2(btn_w, 32.0),
                        10.0,
                        palette,
                        controls_enabled,
                    )
                    .clicked()
                    {
                        self.pick_logo();
                    }
                });

                ui.add_space(10.0);

                // --- CARD 2: Pasta Destino ---
                let folder_accent = if self.output_dir.is_some() {
                    palette.status_green
                } else {
                    palette.status_amber
                };

                widgets::sidebar_accent_card(ui, palette, folder_accent, inner_w, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        icons::mini_folder_icon(ui, palette);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new("Pasta Destino")
                                    .font(FontId::proportional(13.5))
                                    .strong()
                                    .color(palette.text_primary),
                            );
                            ui.label(
                                RichText::new("Onde os PNGs são salvos")
                                    .font(FontId::proportional(11.0))
                                    .color(palette.text_muted),
                            );
                        });
                    });

                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        if let Some(path) = self.output_dir.clone() {
                            let short = Self::truncate_end(&path, 15);
                            ui.label(
                                RichText::new(short)
                                    .font(FontId::monospace(11.0))
                                    .color(palette.text_secondary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                widgets::status_badge(
                                    ui,
                                    "Definida",
                                    palette.status_green,
                                    palette.status_green_bg,
                                );
                            });
                        } else {
                            ui.label(
                                RichText::new("Nenhuma")
                                    .font(FontId::proportional(12.0))
                                    .color(palette.text_muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                widgets::status_badge(
                                    ui,
                                    "Pendente",
                                    palette.status_amber,
                                    palette.status_amber_bg,
                                );
                            });
                        }
                    });

                    ui.add_space(10.0);

                    let btn_w = ui.available_width().max(120.0);
                    let label = if self.output_dir.is_some() {
                        "Alterar Pasta"
                    } else {
                        "Escolher Pasta"
                    };
                    if widgets::gradient_outline_button(
                        ui,
                        label,
                        vec2(btn_w, 32.0),
                        10.0,
                        palette,
                        controls_enabled,
                    )
                    .clicked()
                    {
                        self.pick_folder();
                    }
                });

                // --- RODAPÉ CENTRALIZADO: PrismQR v2.0.0 + Feito em Rust por AlaricH 🐴 ---
                let version_color = lerp_color(palette.text_secondary, palette.grad_mid, 0.38);
                let horse_color = lerp_color(
                    Color32::from_rgb(248, 184, 88),
                    Color32::from_rgb(206, 112, 30),
                    light_t,
                );

                let mut brand_line = LayoutJob::default();
                brand_line.append(
                    APP_NAME,
                    0.0,
                    TextFormat {
                        font_id: FontId::new(13.5, FontFamily::Name("bold".into())),
                        color: palette.text_primary,
                        ..Default::default()
                    },
                );
                brand_line.append(
                    &format!("v{APP_VERSION}"),
                    6.0,
                    TextFormat {
                        font_id: FontId::new(12.5, FontFamily::Name("version".into())),
                        color: version_color,
                        ..Default::default()
                    },
                );

                let mut credit_line = LayoutJob::default();
                credit_line.append(
                    "Feito em Rust por",
                    0.0,
                    TextFormat {
                        font_id: FontId::proportional(11.5),
                        color: palette.text_muted,
                        ..Default::default()
                    },
                );
                credit_line.append(
                    AUTHOR_NAME,
                    4.0,
                    TextFormat {
                        font_id: FontId::new(11.5, FontFamily::Name("bold".into())),
                        color: palette.text_primary,
                        ..Default::default()
                    },
                );
                credit_line.append(
                    "🐴",
                    3.0,
                    TextFormat {
                        font_id: FontId::proportional(12.5),
                        color: horse_color,
                        ..Default::default()
                    },
                );

                if ui.available_height() >= 42.0 {
                    ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(credit_line);
                        ui.label(brand_line);
                    });
                } else {
                    ui.add_space(12.0);
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(brand_line);
                        ui.label(credit_line);
                    });
                }
            });

        let r = sidebar_resp.response.rect;
        ui.painter().line_segment(
            [pos2(r.right(), r.top()), pos2(r.right(), r.bottom())],
            Stroke::new(1.0_f32, palette.border_divider),
        );
    }

    /// Área principal à direita: cabeçalho com validação em cache + editor numerado + CTA/progresso
    fn render_main_workspace(
        &mut self,
        ui: &mut Ui,
        ctx: &Context,
        palette: &Palette,
        height: f32,
    ) {
        let valid_count = self.cached_validation.valid_lines.len();
        let auto_fixed_count = self.cached_validation.auto_fixed_count;
        let has_errors = !self.cached_validation.invalid_lines.is_empty();
        let has_valid = valid_count > 0;
        let invalid_badge = if has_errors {
            Some(Self::format_invalid_badge(
                &self.cached_validation.invalid_lines,
            ))
        } else {
            None
        };

        let modal_open = self.has_active_modal();

        // --- CABEÇALHO DO WORKSPACE ---
        let header_h = 60.0;
        let header_resp = Frame::none()
            .fill(palette.bg_window)
            .inner_margin(Margin::symmetric(24.0, 10.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                ui.set_height(header_h - 20.0);

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(
                            RichText::new("Painel de Geração")
                                .font(FontId::new(19.0, FontFamily::Name("bold".into())))
                                .color(palette.text_primary),
                        );
                        ui.label(
                            RichText::new("Gere QR Codes em lote com rapidez")
                                .font(FontId::proportional(11.5))
                                .color(palette.text_muted),
                        );
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;

                        if icons::theme_toggle_button(ui, self.theme, palette, !modal_open)
                            .clicked()
                        {
                            self.theme.toggle();
                            self.persist_config();
                        }

                        match self.update_status {
                            UpdateStatus::Checking => {
                                icons::update_checking_indicator(ui, palette);
                            }
                            UpdateStatus::Available => {
                                if icons::update_arrow_button(
                                    ui,
                                    palette,
                                    !self.is_generating && !modal_open,
                                )
                                .clicked()
                                {
                                    self.show_update_modal = true;
                                    self.update_error = None;
                                    self.update_simulated_done = false;
                                }
                            }
                            UpdateStatus::UpToDateAnimating(started) => {
                                icons::update_ok_indicator(
                                    ui,
                                    palette,
                                    started.elapsed().as_secs_f32(),
                                );
                            }
                            UpdateStatus::UpToDateDone => {}
                        }

                        let valid_label = if valid_count == 1 {
                            "1 linha verificada".to_owned()
                        } else {
                            format!("{valid_count} linhas verificadas")
                        };
                        let valid_tip = if has_valid && auto_fixed_count > 0 {
                            Some(if auto_fixed_count == 1 {
                                "1 link receberá https:// ou correção automática ao gerar."
                                    .to_owned()
                            } else {
                                format!(
                                    "{auto_fixed_count} links receberão https:// ou correção automática ao gerar."
                                )
                            })
                        } else {
                            None
                        };

                        if let Some((invalid_label, invalid_tip)) = &invalid_badge {
                            widgets::morphing_status_badge(
                                ui,
                                "prismqr_badge_primary",
                                2,
                                invalid_label,
                                palette.danger,
                                palette.danger_bg,
                                true,
                                Some(invalid_tip.as_str()),
                            );
                        } else if has_valid {
                            widgets::morphing_status_badge(
                                ui,
                                "prismqr_badge_primary",
                                1,
                                &valid_label,
                                palette.status_green,
                                palette.status_green_bg,
                                false,
                                valid_tip.as_deref(),
                            );
                        } else {
                            widgets::morphing_status_badge(
                                ui,
                                "prismqr_badge_primary",
                                0,
                                "0 linhas",
                                palette.text_secondary,
                                palette.bg_pill,
                                false,
                                None,
                            );
                        }

                        widgets::sliding_secondary_badge(
                            ui,
                            "prismqr_badge_secondary",
                            has_errors && has_valid,
                            &valid_label,
                            palette.status_green,
                            palette.status_green_bg,
                            valid_tip.as_deref(),
                        );
                    });
                });
            });

        let hr = header_resp.response.rect;
        ui.painter().line_segment(
            [pos2(hr.left(), hr.bottom()), pos2(hr.right(), hr.bottom())],
            Stroke::new(1.0_f32, palette.border_divider),
        );

        // --- CORPO PRINCIPAL ---
        let body_h = (height - header_h - 1.0).max(320.0);
        Frame::none()
            .fill(palette.bg_window)
            .inner_margin(Margin::same(22.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                let inner_w = ui.available_width();
                let card_inner_h = (body_h - 44.0).max(280.0);

                widgets::surface_card(palette).show(ui, |ui| {
                    ui.set_width((inner_w - 36.0).max(240.0));

                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.label(
                                RichText::new("FILA DE LINKS")
                                    .font(FontId::proportional(11.5))
                                    .strong()
                                    .color(palette.text_secondary),
                            );
                            ui.label(
                                RichText::new("Formato: LINK [espaço] NOME (1 por linha)")
                                    .font(FontId::proportional(11.5))
                                    .color(palette.text_muted),
                            );
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let clear_btn = Button::new(
                                RichText::new("Limpar")
                                    .font(FontId::proportional(12.0))
                                    .color(palette.text_secondary),
                            )
                            .fill(palette.bg_pill)
                            .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                            .rounding(Rounding::same(10.0))
                            .min_size(vec2(68.0, 28.0));

                            if ui
                                .add_enabled(
                                    !self.is_generating
                                        && !modal_open
                                        && !self.links_input.is_empty(),
                                    clear_btn,
                                )
                                .clicked()
                            {
                                self.links_input.clear();
                                self.last_saved_links.clear();
                                self.dirty_since = None;
                                storage::clear_draft();
                                self.revalidate_links();
                                self.status_msg = "Lista limpa.".to_owned();
                            }
                        });
                    });

                    ui.add_space(10.0);

                    let editor_h = (card_inner_h - 196.0).max(165.0);
                    let editor_enabled = !self.is_generating && !modal_open;
                    let text_changed = editor::numbered_links_editor(
                        ui,
                        &mut self.links_input,
                        palette,
                        editor_enabled,
                        editor_h,
                        &self.cached_validation,
                    );
                    if text_changed {
                        self.revalidate_links();
                    }

                    ui.add_space(10.0);

                    // Linha de status com truncamento seguro para não alargar o card
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        if self.is_generating {
                            let pulse = (ui.input(|i| i.time) as f32 * 5.0).sin() * 0.5 + 0.5;
                            let dot_color = if self.gen_cancelling {
                                palette.status_amber
                            } else {
                                palette.status_green
                            };
                            ui.painter()
                                .circle_filled(dot.center(), 3.2 + pulse * 0.8, dot_color);
                        } else {
                            ui.painter()
                                .circle_filled(dot.center(), 3.5, palette.grad_mid);
                        }
                        let status_resp = ui.add(
                            Label::new(
                                RichText::new(&self.status_msg)
                                    .font(FontId::proportional(12.0))
                                    .color(palette.text_secondary),
                            )
                            .truncate(),
                        );
                        if self.status_msg.chars().count() > 58 {
                            status_resp.on_hover_text(&self.status_msg);
                        }
                    });

                    ui.add_space(12.0);

                    let cta_w = ui.available_width().max(160.0);
                    if self.is_generating {
                        let cancel_w = 104.0;
                        let bar_w = (cta_w - cancel_w - 10.0).max(160.0);
                        let max_process_chars =
                            ((bar_w - 220.0) / 8.4).floor().clamp(16.0, 90.0) as usize;
                        let short_process = Self::truncate_process_label(
                            &self.gen_process_label,
                            max_process_chars,
                        );

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            widgets::gradient_progress_bar(
                                ui,
                                self.gen_display_progress,
                                &short_process,
                                vec2(bar_w, 46.0),
                                12.0,
                                palette,
                            );

                            let cancel_label = if self.gen_cancelling {
                                "Parando..."
                            } else {
                                "Cancelar"
                            };
                            if widgets::subtle_pill_button(
                                ui,
                                cancel_label,
                                vec2(cancel_w, 46.0),
                                12.0,
                                palette,
                                !self.gen_cancelling && !modal_open,
                            )
                            .clicked()
                            {
                                self.request_cancel_generation();
                            }
                        });
                    } else if widgets::gradient_pill_button(
                        ui,
                        "GERAR QR CODES",
                        vec2(cta_w, 46.0),
                        12.0,
                        palette,
                        !modal_open,
                    )
                    .clicked()
                    {
                        self.handle_generate_clicked(ctx);
                    }
                });
            });
    }

    /// Camada escurecida abaixo da barra de título para focar o modal e bloquear cliques atrás
    fn render_modal_backdrop(&self, ctx: &Context, light_t: f32) {
        let screen = ctx.screen_rect();
        if screen.width() <= 1.0 || screen.height() <= 36.0 {
            return;
        }
        let backdrop_rect = Rect::from_min_max(
            pos2(screen.left(), 35.0),
            pos2(
                screen.right().max(screen.left() + 1.0),
                screen.bottom().max(36.0),
            ),
        );
        let size = backdrop_rect.size();
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let alpha = (155.0 - light_t * 65.0) as u8;

        Area::new(Id::new("prismqr_modal_backdrop"))
            .order(Order::Foreground)
            .fixed_pos(backdrop_rect.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::click());
                ui.painter()
                    .rect_filled(rect, Rounding::ZERO, Color32::from_black_alpha(alpha));
            });
    }

    /// Modal de atualização via GitHub com changelog, barra de download e tratamento dos códigos U01–U03
    fn render_update_modal(&mut self, ctx: &Context, palette: &Palette, light_t: f32) {
        if !self.show_update_modal {
            return;
        }

        let Some(info) = self.available_update.clone() else {
            self.show_update_modal = false;
            return;
        };

        self.render_modal_backdrop(ctx, light_t);

        Area::new(Id::new("prismqr_update_modal"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 17.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                    .rounding(Rounding::same(18.0))
                    .shadow(palette.card_shadow)
                    .inner_margin(Margin::same(22.0))
                    .show(ui, |ui| {
                        ui.set_width(450.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Nova atualização disponível")
                                    .font(FontId::new(17.0, FontFamily::Name("bold".into())))
                                    .color(palette.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let ver_badge = format!("v{APP_VERSION} ➔ v{}", info.version);
                                widgets::status_badge(
                                    ui,
                                    &ver_badge,
                                    palette.status_green,
                                    palette.status_green_bg,
                                );
                                if info.is_simulated {
                                    widgets::status_badge(
                                        ui,
                                        "Modo teste",
                                        palette.status_amber,
                                        palette.status_amber_bg,
                                    );
                                }
                            });
                        });

                        let meta_line = match info.asset_size {
                            Some(bytes) => format!(
                                "Release {}  ·  Tamanho: {}",
                                info.tag,
                                updater::format_bytes(bytes)
                            ),
                            None => format!("Release {}", info.tag),
                        };
                        ui.label(
                            RichText::new(meta_line)
                                .font(FontId::proportional(11.5))
                                .color(palette.text_muted),
                        );

                        ui.add_space(4.0);

                        Frame::none()
                            .fill(palette.bg_input)
                            .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(Margin::symmetric(12.0, 10.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width().max(120.0));
                                ui.label(
                                    RichText::new("NOVIDADES")
                                        .font(FontId::proportional(10.5))
                                        .strong()
                                        .color(palette.text_muted),
                                );
                                ui.add_space(4.0);
                                ScrollArea::vertical().max_height(135.0).show(ui, |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&info.changelog)
                                                .font(FontId::proportional(12.0))
                                                .color(palette.text_secondary),
                                        )
                                        .wrap(),
                                    );
                                });
                            });

                        if let Some((code, err_msg)) = &self.update_error {
                            Frame::none()
                                .fill(palette.danger_bg)
                                .stroke(Stroke::new(1.0_f32, palette.danger))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width().max(120.0));
                                    ui.horizontal(|ui| {
                                        widgets::status_badge(
                                            ui,
                                            &code.badge_text(),
                                            palette.danger,
                                            palette.bg_card,
                                        );
                                        ui.label(
                                            RichText::new(code.short_label())
                                                .font(FontId::proportional(11.5))
                                                .strong()
                                                .color(palette.danger),
                                        );
                                    });
                                    ui.add(
                                        Label::new(
                                            RichText::new(err_msg)
                                                .font(FontId::proportional(11.5))
                                                .color(palette.danger),
                                        )
                                        .wrap(),
                                    );
                                });
                        }

                        if self.update_simulated_done {
                            Frame::none()
                                .fill(palette.status_green_bg)
                                .stroke(Stroke::new(1.0_f32, palette.status_green))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width().max(120.0));
                                    ui.add(
                                        Label::new(
                                            RichText::new(
                                                "Simulação concluída! Em produção, o novo PrismQR.exe substituiria o atual e reiniciaria automaticamente.",
                                            )
                                            .font(FontId::proportional(11.5))
                                            .color(palette.status_green),
                                        )
                                        .wrap(),
                                    );
                                });
                        }

                        ui.add_space(6.0);

                        let full_w = ui.available_width().max(120.0);
                        if self.is_installing_update {
                            widgets::gradient_progress_bar(
                                ui,
                                self.update_progress,
                                &self.update_stage,
                                vec2(full_w, 42.0),
                                11.0,
                                palette,
                            );
                            ui.label(
                                RichText::new(&self.update_bytes_label)
                                    .font(FontId::proportional(11.0))
                                    .color(palette.text_muted),
                            );
                        } else {
                            let cta_label = if self.update_error.is_some() {
                                "Tentar Novamente"
                            } else if info.is_simulated {
                                "Simular Atualização"
                            } else {
                                "Atualizar Agora"
                            };

                            if widgets::gradient_pill_button(
                                ui,
                                cta_label,
                                vec2(full_w, 40.0),
                                11.0,
                                palette,
                                true,
                            )
                            .clicked()
                            {
                                self.start_update_install(ctx);
                            }

                            ui.add_space(2.0);

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                let half = ((ui.available_width() - 10.0) * 0.5).max(80.0);

                                if widgets::subtle_pill_button(
                                    ui,
                                    "Depois",
                                    vec2(half, 34.0),
                                    10.0,
                                    palette,
                                    true,
                                )
                                .clicked()
                                {
                                    self.show_update_modal = false;
                                }

                                if widgets::gradient_outline_button(
                                    ui,
                                    "Ver no GitHub",
                                    vec2(half, 34.0),
                                    10.0,
                                    palette,
                                    !info.release_url.is_empty(),
                                )
                                .clicked()
                                {
                                    ctx.open_url(OpenUrl::new_tab(&info.release_url));
                                }
                            });
                        }
                    });
            });
    }

    /// Modal apenas informativo exibido após erro automático enviado ao Sentry (com código oficial + botão "Entendi")
    fn render_error_notice_modal(&mut self, ctx: &Context, palette: &Palette, light_t: f32) {
        let Some(notice) = self.active_error_notice.clone() else {
            return;
        };

        self.render_modal_backdrop(ctx, light_t);

        Area::new(Id::new("prismqr_error_notice_modal"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 17.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                    .rounding(Rounding::same(18.0))
                    .shadow(palette.card_shadow)
                    .inner_margin(Margin::same(22.0))
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&notice.title)
                                    .font(FontId::new(16.5, FontFamily::Name("bold".into())))
                                    .color(palette.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                widgets::status_badge(
                                    ui,
                                    &notice.code.badge_text(),
                                    palette.danger,
                                    palette.danger_bg,
                                );
                            });
                        });

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if notice.sent_to_server {
                                widgets::status_badge(
                                    ui,
                                    "Enviado aos devs",
                                    palette.status_green,
                                    palette.status_green_bg,
                                );
                            } else {
                                widgets::status_badge(
                                    ui,
                                    "Modo teste",
                                    palette.status_amber,
                                    palette.status_amber_bg,
                                );
                            }
                            ui.label(
                                RichText::new(notice.code.short_label())
                                    .font(FontId::proportional(11.5))
                                    .color(palette.text_muted),
                            );
                        });

                        ui.add_space(2.0);

                        ui.add(
                            Label::new(
                                RichText::new(&notice.description)
                                    .font(FontId::proportional(12.5))
                                    .color(palette.text_secondary),
                            )
                            .wrap(),
                        );

                        ui.add_space(4.0);

                        Frame::none()
                            .fill(palette.bg_input)
                            .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(Margin::symmetric(12.0, 8.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width().max(120.0));
                                ui.add(
                                    Label::new(
                                        RichText::new(format!(
                                            "Código: {}  ·  Referência: {}",
                                            notice.code, notice.location
                                        ))
                                        .font(FontId::monospace(11.5))
                                        .color(palette.text_muted),
                                    )
                                    .wrap(),
                                );
                            });

                        ui.add_space(8.0);

                        let full_w = ui.available_width().max(120.0);
                        if widgets::gradient_pill_button(
                            ui,
                            "Entendi",
                            vec2(full_w, 38.0),
                            11.0,
                            palette,
                            true,
                        )
                        .clicked()
                        {
                            self.active_error_notice = None;
                        }
                    });
            });
    }

    /// Modal de confirmação ao tentar fechar o app durante uma geração ativa
    fn render_exit_confirm_modal(&mut self, ctx: &Context, palette: &Palette, light_t: f32) {
        if !self.show_exit_confirm_modal {
            return;
        }

        self.render_modal_backdrop(ctx, light_t);

        Area::new(Id::new("prismqr_exit_confirm_modal"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 17.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                    .rounding(Rounding::same(18.0))
                    .shadow(palette.card_shadow)
                    .inner_margin(Margin::same(22.0))
                    .show(ui, |ui| {
                        ui.set_width(410.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Geração em andamento")
                                    .font(FontId::new(17.0, FontFamily::Name("bold".into())))
                                    .color(palette.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                widgets::status_badge(
                                    ui,
                                    "Ativa",
                                    palette.status_amber,
                                    palette.status_amber_bg,
                                );
                            });
                        });

                        ui.add(
                            Label::new(
                                RichText::new(
                                    "Os QR Codes ainda estão sendo salvos na pasta. Deseja interromper o lote e fechar o PrismQR agora?",
                                )
                                .font(FontId::proportional(12.5))
                                .color(palette.text_secondary),
                            )
                            .wrap(),
                        );

                        ui.add_space(10.0);

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let half = ((ui.available_width() - 10.0) * 0.5).max(80.0);

                            if widgets::subtle_pill_button(
                                ui,
                                "Interromper e Sair",
                                vec2(half, 38.0),
                                10.0,
                                palette,
                                true,
                            )
                            .clicked()
                            {
                                if let Some(flag) = &self.gen_cancel {
                                    flag.store(true, Ordering::Relaxed);
                                }
                                self.allow_force_close = true;
                                self.show_exit_confirm_modal = false;
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }

                            if widgets::gradient_pill_button(
                                ui,
                                "Continuar Gerando",
                                vec2(half, 38.0),
                                10.0,
                                palette,
                                true,
                            )
                            .clicked()
                            {
                                self.show_exit_confirm_modal = false;
                            }
                        });
                    });
            });
    }

    /// Modal de restauração de linhas salvas da última sessão
    fn render_recovery_modal(&mut self, ctx: &Context, palette: &Palette, light_t: f32) {
        let Some(draft_text) = self.pending_recovery_draft.clone() else {
            return;
        };

        self.render_modal_backdrop(ctx, light_t);

        let non_empty_lines = draft_text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .count();
        let preview_lines: Vec<String> = draft_text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .take(3)
            .map(|l| Self::truncate_end(l.trim(), 48))
            .collect();

        Area::new(Id::new("prismqr_recovery_modal"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 17.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                    .rounding(Rounding::same(18.0))
                    .shadow(palette.card_shadow)
                    .inner_margin(Margin::same(22.0))
                    .show(ui, |ui| {
                        ui.set_width(420.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Restaurar lista anterior?")
                                    .font(FontId::new(17.0, FontFamily::Name("bold".into())))
                                    .color(palette.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let badge = if non_empty_lines == 1 {
                                    "1 linha".to_owned()
                                } else {
                                    format!("{non_empty_lines} linhas")
                                };
                                widgets::status_badge(
                                    ui,
                                    &badge,
                                    palette.status_green,
                                    palette.status_green_bg,
                                );
                            });
                        });

                        ui.add(
                            Label::new(
                                RichText::new(
                                    "Encontramos linhas salvas da sua última sessão. Deseja restaurá-las na fila agora?",
                                )
                                .font(FontId::proportional(12.5))
                                .color(palette.text_secondary),
                            )
                            .wrap(),
                        );

                        ui.add_space(4.0);

                        Frame::none()
                            .fill(palette.bg_input)
                            .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(Margin::symmetric(12.0, 9.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width().max(120.0));
                                ui.spacing_mut().item_spacing.y = 3.0;
                                for line in &preview_lines {
                                    ui.add(
                                        Label::new(
                                            RichText::new(line)
                                                .font(FontId::monospace(11.5))
                                                .color(palette.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                }
                                if non_empty_lines > preview_lines.len() {
                                    let extra = non_empty_lines - preview_lines.len();
                                    ui.label(
                                        RichText::new(format!("… e mais {extra} linha(s)"))
                                            .font(FontId::proportional(11.0))
                                            .color(palette.text_muted),
                                    );
                                }
                            });

                        ui.add_space(8.0);

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let half = ((ui.available_width() - 10.0) * 0.5).max(80.0);

                            if widgets::subtle_pill_button(
                                ui,
                                "Descartar",
                                vec2(half, 38.0),
                                10.0,
                                palette,
                                true,
                            )
                            .clicked()
                            {
                                storage::clear_draft();
                                self.pending_recovery_draft = None;
                                self.status_msg = "Lista anterior descartada.".to_owned();
                            }

                            if widgets::gradient_pill_button(
                                ui,
                                "Restaurar Lista",
                                vec2(half, 38.0),
                                10.0,
                                palette,
                                true,
                            )
                            .clicked()
                            {
                                self.links_input = draft_text.clone();
                                self.last_saved_links = draft_text;
                                self.dirty_since = None;
                                self.pending_recovery_draft = None;
                                self.revalidate_links();
                                self.status_msg = format!(
                                    "Lista restaurada ({non_empty_lines} linha(s) carregadas)."
                                );
                            }
                        });
                    });
            });
    }

    /// Modal de confirmação de pasta (exibido na primeira geração da sessão com pasta salva)
    fn render_folder_confirm_modal(&mut self, ctx: &Context, palette: &Palette, light_t: f32) {
        if !self.show_folder_confirm_modal {
            return;
        }

        let Some(folder_path) = self.output_dir.clone() else {
            self.show_folder_confirm_modal = false;
            return;
        };

        self.render_modal_backdrop(ctx, light_t);

        let valid_count = self.cached_validation.valid_lines.len();

        Area::new(Id::new("prismqr_folder_confirm_modal"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 17.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                    .rounding(Rounding::same(18.0))
                    .shadow(palette.card_shadow)
                    .inner_margin(Margin::same(22.0))
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                        ui.horizontal(|ui| {
                            icons::mini_folder_icon(ui, palette);
                            ui.add_space(2.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(
                                    RichText::new("Confirmar Pasta de Destino")
                                        .font(FontId::new(16.5, FontFamily::Name("bold".into())))
                                        .color(palette.text_primary),
                                );
                                let sub = if valid_count == 1 {
                                    "1 QR Code será salvo neste local".to_owned()
                                } else {
                                    format!("{valid_count} QR Codes serão salvos neste local")
                                };
                                ui.label(
                                    RichText::new(sub)
                                        .font(FontId::proportional(11.5))
                                        .color(palette.text_muted),
                                );
                            });
                        });

                        ui.add_space(4.0);

                        Frame::none()
                            .fill(palette.bg_input)
                            .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(Margin::symmetric(12.0, 10.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width().max(120.0));
                                ui.add(
                                    Label::new(
                                        RichText::new(&folder_path)
                                            .font(FontId::monospace(12.0))
                                            .color(palette.text_primary),
                                    )
                                    .wrap(),
                                );
                            });

                        ui.add(
                            Label::new(
                                RichText::new(
                                    "Esta confirmação aparece apenas uma vez por sessão para evitar salvar na pasta errada.",
                                )
                                .font(FontId::proportional(11.5))
                                .color(palette.text_muted),
                            )
                            .wrap(),
                        );

                        ui.add_space(8.0);

                        let full_w = ui.available_width().max(120.0);
                        if widgets::gradient_pill_button(
                            ui,
                            "Confirmar e Gerar",
                            vec2(full_w, 40.0),
                            11.0,
                            palette,
                            true,
                        )
                        .clicked()
                        {
                            self.folder_confirmed_this_session = true;
                            self.show_folder_confirm_modal = false;
                            self.start_generation(ctx);
                        }

                        ui.add_space(2.0);

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            let half = ((ui.available_width() - 10.0) * 0.5).max(80.0);

                            if widgets::subtle_pill_button(
                                ui,
                                "Cancelar",
                                vec2(half, 34.0),
                                10.0,
                                palette,
                                true,
                            )
                            .clicked()
                            {
                                self.show_folder_confirm_modal = false;
                            }

                            if widgets::gradient_outline_button(
                                ui,
                                "Alterar Pasta",
                                vec2(half, 34.0),
                                10.0,
                                palette,
                                true,
                            )
                            .clicked()
                            {
                                if self.pick_folder() {
                                    self.show_folder_confirm_modal = false;
                                    self.start_generation(ctx);
                                }
                            }
                        });
                    });
            });
    }

    /// Modal de resumo ao concluir ou cancelar a geração em lote
    fn render_summary_modal(&mut self, ctx: &Context, palette: &Palette, light_t: f32) {
        let Some(summary) = self.gen_summary.clone() else {
            return;
        };

        self.render_modal_backdrop(ctx, light_t);

        let all_ok = !summary.cancelled && summary.failed.is_empty();

        Area::new(Id::new("prismqr_summary_modal"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 17.0))
            .show(ctx, |ui| {
                Frame::none()
                    .fill(palette.bg_card)
                    .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                    .rounding(Rounding::same(18.0))
                    .shadow(palette.card_shadow)
                    .inner_margin(Margin::same(22.0))
                    .show(ui, |ui| {
                        ui.set_width(440.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                        ui.horizontal(|ui| {
                            let title = if summary.cancelled {
                                "Geração cancelada"
                            } else if all_ok {
                                "QR Codes gerados!"
                            } else if summary.succeeded > 0 {
                                "Geração concluída com avisos"
                            } else {
                                "Não foi possível gerar"
                            };
                            ui.label(
                                RichText::new(title)
                                    .font(FontId::new(17.0, FontFamily::Name("bold".into())))
                                    .color(palette.text_primary),
                            );

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let badge_label = format!("{}/{}", summary.succeeded, summary.total);
                                if summary.cancelled {
                                    widgets::status_badge(
                                        ui,
                                        &badge_label,
                                        palette.status_amber,
                                        palette.status_amber_bg,
                                    );
                                } else if all_ok {
                                    widgets::status_badge(
                                        ui,
                                        &badge_label,
                                        palette.status_green,
                                        palette.status_green_bg,
                                    );
                                } else {
                                    widgets::status_badge(
                                        ui,
                                        &badge_label,
                                        palette.danger,
                                        palette.danger_bg,
                                    );
                                    if let Some(code) = summary.primary_error_code {
                                        widgets::status_badge(
                                            ui,
                                            &code.badge_text(),
                                            palette.danger,
                                            palette.danger_bg,
                                        );
                                    }
                                }
                            });
                        });

                        let time_str = format!("{:.1}s", summary.elapsed_secs);
                        let desc = if summary.cancelled {
                            format!(
                                "Geração interrompida em {time_str}. {} de {} arquivo(s) foram salvos com segurança.",
                                summary.succeeded, summary.total
                            )
                        } else if all_ok {
                            if summary.auto_fixed > 0 {
                                format!(
                                    "Todos os PNGs em HD (1200×1200) foram salvos em {time_str} ({} link(s) corrigidos automaticamente).",
                                    summary.auto_fixed
                                )
                            } else {
                                format!(
                                    "Todos os PNGs em HD (1200×1200) foram salvos com sucesso em {time_str}."
                                )
                            }
                        } else {
                            format!(
                                "{} arquivo(s) salvo(s) em {time_str}, mas {} item(ns) falharam:",
                                summary.succeeded,
                                summary.failed.len()
                            )
                        };
                        ui.add(
                            Label::new(
                                RichText::new(desc)
                                    .font(FontId::proportional(12.5))
                                    .color(palette.text_secondary),
                            )
                            .wrap(),
                        );

                        ui.add_space(4.0);

                        Frame::none()
                            .fill(palette.bg_input)
                            .stroke(Stroke::new(1.0_f32, palette.border_subtle))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(Margin::symmetric(12.0, 9.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width().max(120.0));
                                ui.add(
                                    Label::new(
                                        RichText::new(&summary.output_dir)
                                            .font(FontId::monospace(11.5))
                                            .color(palette.text_secondary),
                                    )
                                    .wrap(),
                                );
                            });

                        if !summary.failed.is_empty() {
                            Frame::none()
                                .fill(palette.danger_bg)
                                .stroke(Stroke::new(1.0_f32, palette.danger))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width().max(120.0));
                                    ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        for err in &summary.failed {
                                            ui.add(
                                                Label::new(
                                                    RichText::new(err)
                                                        .font(FontId::proportional(11.5))
                                                        .color(palette.danger),
                                                )
                                                .wrap(),
                                            );
                                        }
                                    });
                                });
                        }

                        if summary.internal_error_reported {
                            let sent_online = SENTRY_DSN.is_some();
                            let code_label = summary
                                .primary_error_code
                                .map(|c| c.badge_text())
                                .unwrap_or_else(|| "Erro interno".to_owned());
                            let (bg, border, fg, text) = if sent_online {
                                (
                                    palette.status_green_bg,
                                    palette.status_green,
                                    palette.status_green,
                                    format!(
                                        "O relatório técnico ({code_label}) foi enviado automaticamente aos desenvolvedores para correção."
                                    ),
                                )
                            } else {
                                (
                                    palette.status_amber_bg,
                                    palette.status_amber,
                                    palette.status_amber,
                                    format!(
                                        "{code_label} gravado em sentry_last_payload.json (modo teste local — configure SENTRY_DSN para envio online)."
                                    ),
                                )
                            };

                            Frame::none()
                                .fill(bg)
                                .stroke(Stroke::new(1.0_f32, border))
                                .rounding(Rounding::same(10.0))
                                .inner_margin(Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width().max(120.0));
                                    ui.add(
                                        Label::new(
                                            RichText::new(text)
                                                .font(FontId::proportional(11.5))
                                                .color(fg),
                                        )
                                        .wrap(),
                                    );
                                });
                        }

                        ui.add_space(8.0);

                        if summary.succeeded > 0 {
                            let full_w = ui.available_width().max(120.0);
                            if widgets::gradient_pill_button(
                                ui,
                                "Abrir Pasta",
                                vec2(full_w, 40.0),
                                11.0,
                                palette,
                                true,
                            )
                            .clicked()
                            {
                                Self::open_folder_in_explorer(&summary.output_dir);
                            }

                            ui.add_space(2.0);
                        }

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            if all_ok && summary.succeeded > 0 {
                                let half = ((ui.available_width() - 10.0) * 0.5).max(80.0);
                                if widgets::subtle_pill_button(
                                    ui,
                                    "Fechar",
                                    vec2(half, 34.0),
                                    10.0,
                                    palette,
                                    true,
                                )
                                .clicked()
                                {
                                    self.gen_summary = None;
                                }

                                if widgets::gradient_outline_button(
                                    ui,
                                    "Limpar Fila",
                                    vec2(half, 34.0),
                                    10.0,
                                    palette,
                                    true,
                                )
                                .clicked()
                                {
                                    self.links_input.clear();
                                    self.last_saved_links.clear();
                                    self.dirty_since = None;
                                    storage::clear_draft();
                                    self.revalidate_links();
                                    self.gen_summary = None;
                                    self.status_msg =
                                        "Fila limpa e pronta para um novo lote.".to_owned();
                                }
                            } else {
                                let full_w = ui.available_width().max(120.0);
                                if widgets::subtle_pill_button(
                                    ui,
                                    "Fechar",
                                    vec2(full_w, 36.0),
                                    10.0,
                                    palette,
                                    true,
                                )
                                .clicked()
                                {
                                    self.gen_summary = None;
                                }
                            }
                        });
                    });
            });
    }
}

impl eframe::App for PrismQrApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Intercepta Alt+F4 / fechar pela barra de tarefas durante atualização ou geração ativa
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_force_close {
            if self.is_installing_update {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.status_msg =
                    "Aguarde o fim da atualização antes de fechar o PrismQR.".to_owned();
            } else if self.is_generating {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.show_exit_confirm_modal = true;
            }
        }

        // Consome notificações assíncronas (Sentry e GitHub Updater)
        self.poll_crash_notice();
        self.poll_update_check();
        self.poll_update_install(ctx);

        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let screen = ctx.screen_rect();
        let is_hidden = is_minimized || screen.width() < 200.0 || screen.height() < 100.0;

        // Consome progresso e conclusão do motor paralelo (com repaint reduzido se minimizado)
        self.poll_generation(ctx, is_hidden);

        // Autosave silencioso de 10s
        self.tick_autosave(ctx);

        // Animação dos indicadores de atualização e download
        match self.update_status {
            UpdateStatus::Checking => {
                if is_hidden {
                    ctx.request_repaint_after(Duration::from_millis(250));
                } else {
                    ctx.request_repaint();
                }
            }
            UpdateStatus::UpToDateAnimating(started) => {
                if started.elapsed().as_secs_f32() >= 2.2 {
                    self.update_status = UpdateStatus::UpToDateDone;
                }
                if is_hidden {
                    ctx.request_repaint_after(Duration::from_millis(250));
                } else {
                    ctx.request_repaint();
                }
            }
            UpdateStatus::Available | UpdateStatus::UpToDateDone => {}
        }

        if self.is_installing_update {
            if is_hidden {
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                ctx.request_repaint();
            }
        }

        // Proteção contra janela minimizada / bloqueio de tela no Windows (ex: 160x28)
        if is_hidden {
            return;
        }

        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        Self::handle_window_resize(ctx, is_maximized);

        let light_t = ctx.animate_bool_with_time(
            Id::new("prismqr_theme_transition"),
            self.theme == UserTheme::Light,
            0.24,
        );
        let palette = Palette::interpolated(light_t, ACTIVE_SEASONAL_THEME);

        // Só reaplica Visuals no contexto quando o tema muda ou está em transição
        if self.theme != self.last_applied_theme
            || (light_t - self.last_applied_light_t).abs() > 0.001
        {
            palette.apply_to_ctx(ctx, self.theme);
            self.last_applied_theme = self.theme;
            self.last_applied_light_t = light_t;
        }

        let outer_frame = Frame::none()
            .fill(palette.bg_window)
            .stroke(if is_maximized {
                Stroke::NONE
            } else {
                Stroke::new(1.0_f32, palette.border_subtle)
            })
            .inner_margin(Margin::same(if is_maximized { 0.0 } else { 1.0 }));

        CentralPanel::default().frame(outer_frame).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

            self.render_title_bar(ui, ctx, &palette, is_maximized);

            let content_h = ui.available_height().max(380.0);
            let total_w = ui.available_width();
            let sidebar_w = 276.0_f32.min(total_w * 0.34).max(240.0);
            let main_w = (total_w - sidebar_w).max(360.0);

            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

                ui.allocate_ui_with_layout(
                    vec2(sidebar_w, content_h),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        self.render_sidebar(ui, &palette, light_t, sidebar_w, content_h);
                    },
                );

                ui.allocate_ui_with_layout(
                    vec2(main_w, content_h),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        self.render_main_workspace(ui, ctx, &palette, content_h);
                    },
                );
            });
        });

        // Modais ativos (prioridade: saída -> erro Sentry -> atualização -> restauração -> pasta -> resumo)
        if self.show_exit_confirm_modal {
            self.render_exit_confirm_modal(ctx, &palette, light_t);
        } else if self.active_error_notice.is_some() {
            self.render_error_notice_modal(ctx, &palette, light_t);
        } else if self.show_update_modal {
            self.render_update_modal(ctx, &palette, light_t);
        } else if self.pending_recovery_draft.is_some() {
            self.render_recovery_modal(ctx, &palette, light_t);
        } else if self.show_folder_confirm_modal {
            self.render_folder_confirm_modal(ctx, &palette, light_t);
        } else if self.gen_summary.is_some() {
            self.render_summary_modal(ctx, &palette, light_t);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(flag) = &self.gen_cancel {
            flag.store(true, Ordering::Relaxed);
        }
        let _ = storage::save_config(self.theme, &self.logo_path, &self.output_dir);
        if self.pending_recovery_draft.is_none() {
            if self.links_input.trim().is_empty() {
                storage::clear_draft();
            } else {
                let _ = storage::save_draft(&self.links_input);
            }
        }
    }
}