use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use semver::Version;
use serde::Deserialize;

use crate::constants::{
    APP_NAME, APP_VERSION, GITHUB_REPO, TEST_SHOW_UPDATE_ARROW, UPDATE_ASSET_NAME,
};
use crate::errors::ErrorCode;
use crate::sentry;

const MIN_VALID_EXE_BYTES: u64 = 32 * 1024;

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub download_url: String,
    pub changelog: String,
    pub asset_size: Option<u64>,
    pub is_simulated: bool,
}

#[derive(Debug, Clone)]
pub enum CheckOutcome {
    UpToDate,
    Available(UpdateInfo),
    Failed {
        code: ErrorCode,
        message: String,
        is_offline: bool,
    },
}

#[derive(Debug, Clone)]
pub enum UpdateInstallMessage {
    Progress {
        progress: f32,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        stage: String,
    },
    ReadyToRestart,
    SimulatedDone,
    Failed {
        code: ErrorCode,
        user_msg: String,
    },
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
}

/// Anexa um sufixo ao caminho completo sem perder a extensão original (ex: `PrismQR.exe` -> `PrismQR.exe.old`)
fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn parse_version_lenient(raw: &str) -> Option<Version> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    Version::parse(cleaned).ok()
}

/// Formata tamanhos em bytes de forma legível para a barra de download (ex: `4,2 MB`)
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Remove silenciosamente o executável `.old` deixado por uma atualização anterior.
/// Como o processo anterior pode levar alguns milissegundos para liberar o arquivo no Windows,
/// faz retentativas rápidas em segundo plano sem atrasar a abertura do app.
pub fn cleanup_old_binary() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    let old_exe = append_suffix(&current_exe, ".old");
    if !old_exe.exists() {
        return;
    }

    if fs::remove_file(&old_exe).is_ok() {
        return;
    }

    thread::spawn(move || {
        for _ in 0..6 {
            thread::sleep(Duration::from_millis(450));
            if !old_exe.exists() || fs::remove_file(&old_exe).is_ok() {
                break;
            }
        }
    });
}

/// Consulta a última Release pública no GitHub em segundo plano sem travar a interface
pub fn check_for_updates_async(ctx: egui::Context) -> Receiver<CheckOutcome> {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        let outcome = if TEST_SHOW_UPDATE_ARROW {
            thread::sleep(Duration::from_millis(1200));
            CheckOutcome::Available(UpdateInfo {
                version: "2.1.0".to_owned(),
                tag: "v2.1.0".to_owned(),
                release_url: "https://github.com".to_owned(),
                download_url: String::new(),
                changelog: "• Atualização simulada para validação visual do modal.\n• Motor de QR Codes HD otimizado com menor uso de memória.\n• Catálogo oficial de códigos de erro (A, L, Q, U, Z) integrado ao Sentry.".to_owned(),
                asset_size: Some(6_450_000),
                is_simulated: true,
            })
        } else if let Some(repo) = GITHUB_REPO {
            fetch_latest_release(repo)
        } else {
            thread::sleep(Duration::from_millis(1100));
            CheckOutcome::UpToDate
        };

        let _ = tx.send(outcome);
        ctx.request_repaint();
    });

    rx
}

fn fetch_latest_release(repo: &str) -> CheckOutcome {
    let repo_clean = repo.trim().trim_matches('/');
    let url = format!("https://api.github.com/repos/{repo_clean}/releases/latest");
    let user_agent = format!("{APP_NAME}/{APP_VERSION}");

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .build();

    let response = match agent
        .get(&url)
        .set("User-Agent", &user_agent)
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(resp) => resp,
        Err(ureq::Error::Status(404, _)) => {
            // Repositório ainda sem Releases publicadas
            return CheckOutcome::UpToDate;
        }
        Err(ureq::Error::Status(status, _)) => {
            let msg = format!("GitHub respondeu HTTP {status} ao verificar atualizações.");
            sentry::capture_runtime_error_async(
                ErrorCode::U01,
                "updater",
                msg.clone(),
                "src/updater.rs:fetch_latest_release:http_status",
            );
            return CheckOutcome::Failed {
                code: ErrorCode::U01,
                message: msg,
                is_offline: false,
            };
        }
        Err(ureq::Error::Transport(e)) => {
            // Sem internet ou DNS indisponível — falha silenciosa sem poluir o Sentry
            return CheckOutcome::Failed {
                code: ErrorCode::U01,
                message: format!("Sem conexão com o GitHub: {e}"),
                is_offline: true,
            };
        }
    };

    let release: GithubRelease = match response.into_json() {
        Ok(r) => r,
        Err(e) => {
            let msg = format!("Resposta inválida da API de Releases do GitHub: {e}");
            sentry::capture_runtime_error_async(
                ErrorCode::U01,
                "updater",
                msg.clone(),
                "src/updater.rs:fetch_latest_release:parse_json",
            );
            return CheckOutcome::Failed {
                code: ErrorCode::U01,
                message: msg,
                is_offline: false,
            };
        }
    };

    let Some(local_ver) = parse_version_lenient(APP_VERSION) else {
        return CheckOutcome::UpToDate;
    };
    let Some(remote_ver) = parse_version_lenient(&release.tag_name) else {
        let msg = format!(
            "Tag de release fora do padrão semver: {}",
            release.tag_name
        );
        sentry::capture_runtime_error_async(
            ErrorCode::U01,
            "updater",
            msg.clone(),
            "src/updater.rs:fetch_latest_release:semver",
        );
        return CheckOutcome::Failed {
            code: ErrorCode::U01,
            message: msg,
            is_offline: false,
        };
    };

    if remote_ver <= local_ver {
        return CheckOutcome::UpToDate;
    }

    let asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(UPDATE_ASSET_NAME))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".exe"))
        });

    let Some(asset) = asset else {
        let msg = format!(
            "A Release {} foi encontrada, mas não contém o anexo {UPDATE_ASSET_NAME}.",
            release.tag_name
        );
        sentry::capture_runtime_error_async(
            ErrorCode::U01,
            "updater",
            msg.clone(),
            "src/updater.rs:fetch_latest_release:missing_asset",
        );
        return CheckOutcome::Failed {
            code: ErrorCode::U01,
            message: msg,
            is_offline: false,
        };
    };

    let changelog = release
        .body
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Melhorias de desempenho, estabilidade e correções gerais.")
        .to_owned();

    CheckOutcome::Available(UpdateInfo {
        version: remote_ver.to_string(),
        tag: release.tag_name,
        release_url: release.html_url,
        download_url: asset.browser_download_url.clone(),
        changelog,
        asset_size: asset.size,
        is_simulated: false,
    })
}

/// Baixa a nova versão com progresso, valida o executável, realiza a troca segura e reinicia o app
pub fn start_download_and_apply_async(
    info: UpdateInfo,
    ctx: egui::Context,
) -> Receiver<UpdateInstallMessage> {
    let (tx, rx) = mpsc::channel();

    thread::spawn(move || {
        if info.is_simulated {
            let total = info.asset_size.unwrap_or(6_450_000);
            for step in 1..=25 {
                let frac = step as f32 / 25.0;
                let done = (total as f32 * frac) as u64;
                let stage = if step < 22 {
                    format!(
                        "Baixando simulação ({} / {})",
                        format_bytes(done),
                        format_bytes(total)
                    )
                } else {
                    "Validando executável (modo teste)...".to_owned()
                };
                let _ = tx.send(UpdateInstallMessage::Progress {
                    progress: frac,
                    downloaded_bytes: done,
                    total_bytes: Some(total),
                    stage,
                });
                ctx.request_repaint();
                thread::sleep(Duration::from_millis(55));
            }
            let _ = tx.send(UpdateInstallMessage::SimulatedDone);
            ctx.request_repaint();
            return;
        }

        if let Err((code, user_msg)) = download_and_swap_binary(&info, &tx, &ctx) {
            let _ = tx.send(UpdateInstallMessage::Failed { code, user_msg });
            ctx.request_repaint();
        }
    });

    rx
}

fn download_and_swap_binary(
    info: &UpdateInfo,
    tx: &mpsc::Sender<UpdateInstallMessage>,
    ctx: &egui::Context,
) -> Result<(), (ErrorCode, String)> {
    let current_exe = std::env::current_exe().map_err(|e| {
        let msg = format!("Não foi possível localizar o executável atual: {e}");
        sentry::capture_runtime_error_async(
            ErrorCode::U03,
            "updater",
            msg.clone(),
            "src/updater.rs:download_and_swap:current_exe",
        );
        (ErrorCode::U03, msg)
    })?;

    let new_exe = append_suffix(&current_exe, ".new");
    let old_exe = append_suffix(&current_exe, ".old");

    let _ = tx.send(UpdateInstallMessage::Progress {
        progress: 0.03,
        downloaded_bytes: 0,
        total_bytes: info.asset_size,
        stage: "Conectando ao GitHub...".to_owned(),
    });
    ctx.request_repaint();

    // Testa previamente permissão de escrita na pasta do executável (ex: evita erro tardio em Program Files)
    let mut dest_file = File::create(&new_exe).map_err(|e| {
        let msg = format!(
            "Sem permissão para gravar a atualização na pasta do PrismQR: {e}"
        );
        sentry::capture_runtime_error_async(
            ErrorCode::U03,
            "updater",
            msg.clone(),
            "src/updater.rs:download_and_swap:create_new_file",
        );
        (ErrorCode::U03, msg)
    })?;

    let user_agent = format!("{APP_NAME}/{APP_VERSION}");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .build();

    let response = agent
        .get(&info.download_url)
        .set("User-Agent", &user_agent)
        .call()
        .map_err(|e| {
            let _ = fs::remove_file(&new_exe);
            let msg = format!("Falha ao baixar {UPDATE_ASSET_NAME}: {e}");
            sentry::capture_runtime_error_async(
                ErrorCode::U02,
                "updater",
                msg.clone(),
                "src/updater.rs:download_and_swap:http_get",
            );
            (ErrorCode::U02, msg)
        })?;

    let total_bytes = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok())
        .or(info.asset_size);

    let mut reader = response.into_reader();
    let mut buffer = [0u8; 32 * 1024];
    let mut downloaded: u64 = 0;
    let mut header_magic = [0u8; 2];
    let mut header_filled = 0usize;
    let mut last_ui_emit = Instant::now();

    loop {
        let read_n = reader.read(&mut buffer).map_err(|e| {
            let _ = fs::remove_file(&new_exe);
            let msg = format!("Conexão interrompida durante o download: {e}");
            sentry::capture_runtime_error_async(
                ErrorCode::U02,
                "updater",
                msg.clone(),
                "src/updater.rs:download_and_swap:read_chunk",
            );
            (ErrorCode::U02, msg)
        })?;

        if read_n == 0 {
            break;
        }

        if header_filled < 2 {
            let take = (2 - header_filled).min(read_n);
            header_magic[header_filled..header_filled + take].copy_from_slice(&buffer[..take]);
            header_filled += take;
        }

        dest_file.write_all(&buffer[..read_n]).map_err(|e| {
            let _ = fs::remove_file(&new_exe);
            let msg = format!("Erro ao gravar arquivo da atualização no disco: {e}");
            sentry::capture_runtime_error_async(
                ErrorCode::U02,
                "updater",
                msg.clone(),
                "src/updater.rs:download_and_swap:write_chunk",
            );
            (ErrorCode::U02, msg)
        })?;

        downloaded += read_n as u64;

        if last_ui_emit.elapsed() >= Duration::from_millis(55) {
            let progress = match total_bytes {
                Some(total) if total > 0 => 0.05 + (downloaded as f32 / total as f32).min(1.0) * 0.85,
                _ => 0.45,
            };
            let stage = match total_bytes {
                Some(total) => format!(
                    "Baixando ({} / {})",
                    format_bytes(downloaded),
                    format_bytes(total)
                ),
                None => format!("Baixando ({})", format_bytes(downloaded)),
            };
            let _ = tx.send(UpdateInstallMessage::Progress {
                progress,
                downloaded_bytes: downloaded,
                total_bytes,
                stage,
            });
            ctx.request_repaint();
            last_ui_emit = Instant::now();
        }
    }

    dest_file.flush().map_err(|e| {
        let _ = fs::remove_file(&new_exe);
        let msg = format!("Erro ao finalizar gravação do executável: {e}");
        sentry::capture_runtime_error_async(
            ErrorCode::U02,
            "updater",
            msg.clone(),
            "src/updater.rs:download_and_swap:flush",
        );
        (ErrorCode::U02, msg)
    })?;
    drop(dest_file);

    let _ = tx.send(UpdateInstallMessage::Progress {
        progress: 0.93,
        downloaded_bytes: downloaded,
        total_bytes,
        stage: "Validando integridade do executável...".to_owned(),
    });
    ctx.request_repaint();

    // Validação básica: tamanho mínimo + assinatura MZ de executável Windows
    let invalid_size = downloaded < MIN_VALID_EXE_BYTES;
    #[cfg(target_os = "windows")]
    let invalid_magic = header_filled < 2 || header_magic != [b'M', b'Z'];
    #[cfg(not(target_os = "windows"))]
    let invalid_magic = header_filled < 2;

    if invalid_size || invalid_magic {
        let _ = fs::remove_file(&new_exe);
        let msg = "O arquivo baixado parece incompleto ou corrompido. Atualização cancelada com segurança.".to_owned();
        sentry::capture_runtime_error_async(
            ErrorCode::U02,
            "updater",
            format!("{msg} (bytes={downloaded})"),
            "src/updater.rs:download_and_swap:integrity_check",
        );
        return Err((ErrorCode::U02, msg));
    }

    let _ = tx.send(UpdateInstallMessage::Progress {
        progress: 0.97,
        downloaded_bytes: downloaded,
        total_bytes,
        stage: "Aplicando atualização...".to_owned(),
    });
    ctx.request_repaint();

    // Troca segura no Windows: renomeia o atual para .old e move o .new para o caminho oficial
    if old_exe.exists() {
        let _ = fs::remove_file(&old_exe);
    }

    fs::rename(&current_exe, &old_exe).map_err(|e| {
        let _ = fs::remove_file(&new_exe);
        let msg = format!("Não foi possível preparar o executável atual para substituição: {e}");
        sentry::capture_runtime_error_async(
            ErrorCode::U03,
            "updater",
            msg.clone(),
            "src/updater.rs:download_and_swap:rename_to_old",
        );
        (ErrorCode::U03, msg)
    })?;

    if let Err(e) = fs::rename(&new_exe, &current_exe) {
        // Rollback imediato para não deixar o usuário sem o PrismQR.exe
        let _ = fs::rename(&old_exe, &current_exe);
        let _ = fs::remove_file(&new_exe);
        let msg = format!("Falha ao ativar a nova versão (versão anterior restaurada): {e}");
        sentry::capture_runtime_error_async(
            ErrorCode::U03,
            "updater",
            msg.clone(),
            "src/updater.rs:download_and_swap:rename_new_to_current",
        );
        return Err((ErrorCode::U03, msg));
    }

    let _ = tx.send(UpdateInstallMessage::Progress {
        progress: 1.0,
        downloaded_bytes: downloaded,
        total_bytes,
        stage: "Reiniciando PrismQR...".to_owned(),
    });
    ctx.request_repaint();

    if let Err(e) = Command::new(&current_exe).spawn() {
        let msg = format!(
            "Atualização aplicada, mas não foi possível reiniciar automaticamente — abra o PrismQR novamente ({e})."
        );
        sentry::capture_runtime_error_async(
            ErrorCode::U03,
            "updater",
            msg.clone(),
            "src/updater.rs:download_and_swap:spawn_relaunch",
        );
        return Err((ErrorCode::U03, msg));
    }

    let _ = tx.send(UpdateInstallMessage::ReadyToRestart);
    ctx.request_repaint();
    Ok(())
}