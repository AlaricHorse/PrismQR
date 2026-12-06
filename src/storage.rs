use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::theme::UserTheme;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppConfig {
    theme: String,
    logo_path: Option<String>,
    output_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SessionDraft {
    links_input: String,
}

pub struct LoadedConfig {
    pub theme: UserTheme,
    pub logo_path: Option<String>,
    pub output_dir: Option<String>,
    pub had_missing_paths: bool,
}

/// Pasta de dados do PrismQR em %APPDATA%\AlaricH\PrismQR\config
fn app_data_dir() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("com", "AlaricH", "PrismQR") {
        proj.config_dir().to_path_buf()
    } else {
        PathBuf::from(".prismqr_data")
    }
}

fn config_file_path() -> PathBuf {
    app_data_dir().join("config.json")
}

fn draft_file_path() -> PathBuf {
    app_data_dir().join("draft.json")
}

/// Caminho do log de erro fatal gravado pelo panic hook (base para a Etapa 4)
pub fn crash_log_path() -> PathBuf {
    app_data_dir().join("last_crash.log")
}

/// Escrita atômica (.tmp -> rename) propagando erros de disco ou permissão
fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Não foi possível criar pasta de dados: {e}"))?;
    }

    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, content)
        .map_err(|e| format!("Não foi possível gravar arquivo temporário: {e}"))?;

    if fs::rename(&tmp_path, path).is_err() {
        let direct = fs::write(path, content);
        let _ = fs::remove_file(&tmp_path);
        direct.map_err(|e| format!("Não foi possível salvar arquivo de dados: {e}"))?;
    }

    Ok(())
}

/// Carrega tema, logo e pasta salvos, validando se os caminhos ainda existem no disco
pub fn load_config() -> LoadedConfig {
    let default = LoadedConfig {
        theme: UserTheme::Dark,
        logo_path: None,
        output_dir: None,
        had_missing_paths: false,
    };

    let Ok(raw) = fs::read_to_string(config_file_path()) else {
        return default;
    };

    let Ok(parsed) = serde_json::from_str::<AppConfig>(&raw) else {
        return default;
    };

    let theme = match parsed.theme.as_str() {
        "light" => UserTheme::Light,
        _ => UserTheme::Dark,
    };

    let mut had_missing_paths = false;

    let logo_path = match parsed.logo_path {
        Some(p) if Path::new(&p).is_file() => Some(p),
        Some(_) => {
            had_missing_paths = true;
            None
        }
        None => None,
    };

    let output_dir = match parsed.output_dir {
        Some(p) if Path::new(&p).is_dir() => Some(p),
        Some(_) => {
            had_missing_paths = true;
            None
        }
        None => None,
    };

    LoadedConfig {
        theme,
        logo_path,
        output_dir,
        had_missing_paths,
    }
}

/// Salva tema, logo e pasta de destino imediatamente em disco
pub fn save_config(
    theme: UserTheme,
    logo_path: &Option<String>,
    output_dir: &Option<String>,
) -> Result<(), String> {
    let cfg = AppConfig {
        theme: match theme {
            UserTheme::Dark => "dark".to_owned(),
            UserTheme::Light => "light".to_owned(),
        },
        logo_path: logo_path.clone(),
        output_dir: output_dir.clone(),
    };

    let json = serde_json::to_string_pretty(&cfg)
        .map_err(|e| format!("Falha ao serializar configuração: {e}"))?;
    atomic_write(&config_file_path(), &json)
}

/// Carrega as linhas salvas da última sessão (normalizando quebras \r\n para \n)
pub fn load_draft() -> Option<String> {
    let raw = fs::read_to_string(draft_file_path()).ok()?;
    let parsed = serde_json::from_str::<SessionDraft>(&raw).ok()?;
    if parsed.links_input.trim().is_empty() {
        clear_draft();
        None
    } else {
        Some(parsed.links_input.replace("\r\n", "\n"))
    }
}

/// Salva as linhas atuais em disco (autosave de 10s e fechamento do app)
pub fn save_draft(links_input: &str) -> Result<(), String> {
    if links_input.trim().is_empty() {
        clear_draft();
        return Ok(());
    }

    let draft = SessionDraft {
        links_input: links_input.to_owned(),
    };

    let json = serde_json::to_string(&draft)
        .map_err(|e| format!("Falha ao serializar rascunho: {e}"))?;
    atomic_write(&draft_file_path(), &json)
}

/// Remove o arquivo de linhas salvas (usado ao limpar a lista ou descartar restauração)
pub fn clear_draft() {
    let _ = fs::remove_file(draft_file_path());
}