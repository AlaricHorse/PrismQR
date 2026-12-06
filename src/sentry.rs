use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::constants::{APP_NAME, APP_VERSION, SENTRY_DSN};
use crate::errors::ErrorCode;
use crate::storage;

static EVENT_COUNTER: AtomicU64 = AtomicU64::new(1);

fn default_crash_code() -> ErrorCode {
    ErrorCode::Z01
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CrashReport {
    #[serde(default = "default_crash_code")]
    code: ErrorCode,
    timestamp: u64,
    version: String,
    location: String,
    message: String,
    sent: bool,
    #[serde(default)]
    attempts: u8,
}

#[derive(Debug, Clone)]
pub struct CrashNotice {
    pub code: ErrorCode,
    pub location: String,
    pub sent_to_server: bool,
}

struct ParsedDsn {
    endpoint: String,
    auth_header: String,
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Gera um event_id de 32 caracteres hexadecimais no padrão exigido pela API do Sentry
fn generate_event_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = EVENT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() as u64;

    let hi = splitmix64(nanos ^ (pid << 16) ^ seq);
    let lo = splitmix64(hi ^ seq.wrapping_mul(0x517C_C1B7_2722_0A95));
    format!("{hi:016x}{lo:016x}")
}

/// Caminho do arquivo local onde o último JSON enviado ao Sentry fica salvo para leitura
fn sentry_payload_log_path() -> PathBuf {
    storage::crash_log_path().with_file_name("sentry_last_payload.json")
}

/// Grava em disco uma cópia formatada da mesma mensagem JSON enviada ao Sentry
fn save_payload_locally(payload: &Value) {
    let path = sentry_payload_log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(pretty) = serde_json::to_string_pretty(payload) {
        let _ = fs::write(&path, pretty);
    }
}

/// Mascara o nome de usuário do Windows/Linux em caminhos locais (ex: `C:\Users\***\...`)
pub fn sanitize_text(input: &str) -> String {
    let mut out = input.to_owned();
    for marker in ["\\users\\", "/users/", "/home/"] {
        out = mask_segment_after_marker(&out, marker);
    }
    out
}

fn mask_segment_after_marker(input: &str, marker_lower: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel_pos) = lower[cursor..].find(marker_lower) {
        let match_start = cursor + rel_pos;
        let after_marker = match_start + marker_lower.len();
        result.push_str(&input[cursor..after_marker]);

        let rest = &input[after_marker..];
        let seg_end_rel = rest
            .find(|c| matches!(c, '\\' | '/' | '\n' | '\r' | '"' | '\''))
            .unwrap_or(rest.len());

        if seg_end_rel > 0 {
            result.push_str("***");
        }
        cursor = after_marker + seg_end_rel;
    }

    result.push_str(&input[cursor..]);
    result
}

/// Converte uma DSN do Sentry (`https://key@host/project_id`) no endpoint REST `/store/`
fn parse_dsn(raw_dsn: &str) -> Option<ParsedDsn> {
    let parsed = url::Url::parse(raw_dsn.trim()).ok()?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https") {
        return None;
    }

    let public_key = parsed.username();
    if public_key.is_empty() {
        return None;
    }

    let host = parsed.host_str()?;
    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();

    let segments: Vec<&str> = parsed
        .path_segments()?
        .filter(|s| !s.is_empty())
        .collect();
    let project_id = *segments.last()?;
    let prefix = if segments.len() > 1 {
        format!("/{}", segments[..segments.len() - 1].join("/"))
    } else {
        String::new()
    };

    let endpoint = format!("{scheme}://{host}{port}{prefix}/api/{project_id}/store/");
    let auth_header = format!(
        "Sentry sentry_version=7, sentry_key={public_key}, sentry_client=prismqr/{APP_VERSION}"
    );

    Some(ParsedDsn {
        endpoint,
        auth_header,
    })
}

/// Monta o payload JSON exato no padrão aceito pela API Store do Sentry com o código de erro
fn build_event_payload(
    code: ErrorCode,
    level: &str,
    message: &str,
    location: &str,
    context_tag: &str,
    timestamp: u64,
) -> Value {
    let safe_message = sanitize_text(message);
    let safe_location = sanitize_text(location);
    let env = if cfg!(debug_assertions) {
        "development"
    } else {
        "production"
    };

    json!({
        "event_id": generate_event_id(),
        "timestamp": timestamp,
        "platform": "rust",
        "level": level,
        "logger": "prismqr",
        "release": format!("prismqr@{APP_VERSION}"),
        "environment": env,
        "message": format!("[{}] [{}] {}", code.code(), context_tag, safe_message),
        "exception": {
            "values": [{
                "type": format!("{}: {}", code.code(), code.sentry_type()),
                "value": safe_message,
            }]
        },
        "tags": {
            "error_code": code.code(),
            "error_module": code.module(),
            "app_name": APP_NAME,
            "app_version": APP_VERSION,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "context": context_tag,
        },
        "extra": {
            "error_label": code.short_label(),
            "location": safe_location,
        }
    })
}

/// Grava a cópia local e envia o evento técnico filtrado para a API Store do Sentry via `ureq`
fn send_event_sync(
    code: ErrorCode,
    level: &str,
    message: &str,
    location: &str,
    context_tag: &str,
    timestamp: u64,
    timeout: Duration,
) -> Result<(), String> {
    let payload = build_event_payload(
        code,
        level,
        message,
        location,
        context_tag,
        timestamp,
    );

    // Salva exatamente a mesma mensagem JSON em disco para inspeção posterior
    save_payload_locally(&payload);

    let Some(raw_dsn) = SENTRY_DSN else {
        return Err("SENTRY_DSN não configurada".to_owned());
    };
    let parsed = parse_dsn(raw_dsn).ok_or_else(|| "SENTRY_DSN inválida".to_owned())?;

    let agent = ureq::AgentBuilder::new().timeout(timeout).build();
    agent
        .post(&parsed.endpoint)
        .set("Content-Type", "application/json")
        .set("X-Sentry-Auth", &parsed.auth_header)
        .send_json(payload)
        .map(|_| ())
        .map_err(|e| format!("Falha HTTP ao enviar para o Sentry: {e}"))
}

/// Chamado pelo panic hook (código Z01): grava o JSON em disco, tenta envio rápido e salva `last_crash.log`
pub fn handle_panic(location: &str, raw_message: &str) {
    let timestamp = unix_timestamp_secs();
    let safe_location = sanitize_text(location);
    let safe_message = sanitize_text(raw_message);

    let sent_immediately = send_event_sync(
        ErrorCode::Z01,
        "fatal",
        &safe_message,
        &safe_location,
        "panic_hook",
        timestamp,
        Duration::from_millis(1500),
    )
    .is_ok();

    let report = CrashReport {
        code: ErrorCode::Z01,
        timestamp,
        version: APP_VERSION.to_owned(),
        location: safe_location,
        message: safe_message,
        sent: sent_immediately,
        attempts: if sent_immediately { 1 } else { 0 },
    };

    let log_path = storage::crash_log_path();
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json_str) = serde_json::to_string_pretty(&report) {
        let _ = fs::write(&log_path, json_str);
    }
}

/// Verifica na inicialização se houve crash na sessão anterior e conclui o envio em segundo plano
pub fn check_pending_crash_async(ctx: egui::Context) -> Option<Receiver<CrashNotice>> {
    let log_path = storage::crash_log_path();
    if !log_path.is_file() {
        return None;
    }

    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let Ok(raw) = fs::read_to_string(&log_path) else {
            return;
        };

        let mut report = serde_json::from_str::<CrashReport>(&raw).unwrap_or_else(|_| CrashReport {
            code: ErrorCode::Z02,
            timestamp: unix_timestamp_secs(),
            version: APP_VERSION.to_owned(),
            location: "sessão anterior".to_owned(),
            message: sanitize_text(&raw),
            sent: false,
            attempts: 0,
        });

        let notice = if report.sent {
            let _ = fs::remove_file(&log_path);
            Some(CrashNotice {
                code: report.code,
                location: report.location,
                sent_to_server: true,
            })
        } else if SENTRY_DSN.is_none() {
            // Modo teste local: gera o JSON final do Sentry em disco para leitura
            let _ = send_event_sync(
                report.code,
                "fatal",
                &report.message,
                &report.location,
                "crash_recovery",
                report.timestamp,
                Duration::from_secs(5),
            );
            let _ = fs::remove_file(&log_path);
            Some(CrashNotice {
                code: report.code,
                location: report.location,
                sent_to_server: false,
            })
        } else {
            let sent_now = send_event_sync(
                report.code,
                "fatal",
                &report.message,
                &report.location,
                "crash_recovery",
                report.timestamp,
                Duration::from_secs(5),
            )
            .is_ok();

            if sent_now {
                let _ = fs::remove_file(&log_path);
                Some(CrashNotice {
                    code: report.code,
                    location: report.location,
                    sent_to_server: true,
                })
            } else {
                // Sem internet no momento: guarda até 3 tentativas para reenviar depois
                report.attempts = report.attempts.saturating_add(1);
                if report.attempts >= 3 {
                    let _ = fs::remove_file(&log_path);
                } else if let Ok(updated) = serde_json::to_string_pretty(&report) {
                    let _ = fs::write(&log_path, updated);
                }
                None
            }
        };

        if let Some(n) = notice {
            let _ = tx.send(n);
            ctx.request_repaint();
        }
    });

    Some(rx)
}

/// Dispara automaticamente um erro interno de execução em segundo plano (com código oficial + cópia local)
pub fn capture_runtime_error_async(
    code: ErrorCode,
    context_tag: &'static str,
    message: impl Into<String>,
    location: &'static str,
) {
    let msg = sanitize_text(&message.into());
    let timestamp = unix_timestamp_secs();

    thread::spawn(move || {
        let _ = send_event_sync(
            code,
            "error",
            &msg,
            location,
            context_tag,
            timestamp,
            Duration::from_secs(5),
        );
    });
}