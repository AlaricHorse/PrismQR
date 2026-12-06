use std::net::Ipv4Addr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlCheckResult {
    Valid {
        normalized: String,
        was_fixed: bool,
    },
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineErrorReason {
    InvalidUrl,
    MissingName,
    InvalidName,
    InvalidUrlAndMissingName,
}

impl LineErrorReason {
    pub fn description(self) -> &'static str {
        match self {
            LineErrorReason::InvalidUrl => "link inválido",
            LineErrorReason::MissingName => "falta o nome do aluno",
            LineErrorReason::InvalidName => "nome sem caracteres válidos para arquivo",
            LineErrorReason::InvalidUrlAndMissingName => "link inválido e falta o nome do aluno",
        }
    }
}

#[derive(Debug, Clone)]
pub struct InvalidLine {
    pub line: usize,
    pub reason: LineErrorReason,
}

#[derive(Debug, Clone)]
pub struct ValidLineEntry {
    pub line: usize,
    pub url: String,
    pub name: String,
    pub was_fixed: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LinksValidation {
    pub valid_lines: Vec<usize>,
    pub auto_fixed_count: usize,
    pub invalid_lines: Vec<InvalidLine>,
}

impl LinksValidation {
    pub fn is_line_valid(&self, line_num: usize) -> bool {
        self.valid_lines.binary_search(&line_num).is_ok()
    }

    pub fn is_line_invalid(&self, line_num: usize) -> bool {
        self.invalid_lines
            .binary_search_by_key(&line_num, |item| item.line)
            .is_ok()
    }
}

/// Sanitiza o nome do aluno para uso seguro como nome de arquivo `.png` no Windows.
/// Centralizado aqui para manter 100% de consistência entre a validação da UI e o motor de QR.
pub fn sanitize_filename_opt(raw: &str) -> Option<String> {
    let filtered: String = raw
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();

    let collapsed = filtered.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut clean = collapsed.trim().trim_matches('.').trim().to_owned();

    if clean.is_empty() {
        return None;
    }

    // Protege nomes reservados do Windows mesmo seguidos de ponto ou espaço (ex: "CON.1", "NUL .txt")
    let base_stem = clean
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let is_reserved = matches!(
        base_stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        clean.insert(0, '_');
    }

    // Limita tamanho para evitar estourar MAX_PATH e remove pontos/espaços residuais no fim
    if clean.chars().count() > 120 {
        clean = clean
            .chars()
            .take(120)
            .collect::<String>()
            .trim_end_matches(|c: char| c.is_whitespace() || c == '.')
            .trim()
            .to_owned();
    }

    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn sanitize_filename(raw: &str) -> String {
    sanitize_filename_opt(raw).unwrap_or_else(|| "qrcode".to_owned())
}

/// Detecta erros comuns de digitação em protocolos HTTP/HTTPS (ex: htp, htps, ttp, htpp, http;, www)
/// Exige >= 3 letras para evitar falsos positivos como `hp://` ou `pt://`
fn is_http_typo(prefix_lower: &str) -> bool {
    if prefix_lower == "www" {
        return true;
    }

    let len = prefix_lower.len();
    if !(3..=8).contains(&len) {
        return false;
    }

    if !prefix_lower
        .bytes()
        .all(|b| matches!(b, b'h' | b't' | b'p' | b's' | b';'))
    {
        return false;
    }

    let mut htp_mask = 0u8;
    for b in prefix_lower.bytes() {
        match b {
            b'h' => htp_mask |= 1,
            b't' => htp_mask |= 2,
            b'p' => htp_mask |= 4,
            _ => {}
        }
    }

    htp_mask.count_ones() >= 2
}

/// Verifica se a URL normalizada possui protocolo HTTP/HTTPS e domínio (incluindo Punycode) ou IPv4 válido
fn is_valid_parsed_url(candidate: &str) -> bool {
    let Ok(parsed) = url::Url::parse(candidate) else {
        return false;
    };

    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }

    let Some(host) = parsed.host_str() else {
        return false;
    };

    if host.parse::<Ipv4Addr>().is_ok() {
        return true;
    }

    if host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }

    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() < 2 {
        return false;
    }

    let valid_labels = parts
        .iter()
        .all(|p| !p.is_empty() && !p.starts_with('-') && !p.ends_with('-'));

    let tld_ok = parts
        .last()
        .map(|tld| {
            (tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
                || (tld.len() >= 5
                    && tld.starts_with("xn--")
                    && tld[4..]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-'))
        })
        .unwrap_or(false);

    valid_labels && tld_ok
}

/// Normaliza e valida um link:
/// - Mantém `https://` e `http://` já corretos
/// - Insere `https://` automaticamente se faltar protocolo
/// - Corrige protocolos quebrados (ex: `htp://`, `htps://`, `https:/`, `https//`, `ttp://`)
pub fn normalize_and_validate_url(raw_token: &str) -> UrlCheckResult {
    let token = raw_token.trim();
    if token.is_empty() {
        return UrlCheckResult::Invalid;
    }

    let first_sep = token
        .char_indices()
        .find(|&(_, c)| matches!(c, ':' | '/' | '.'));

    let (candidate, was_fixed) = match first_sep {
        None | Some((_, '.')) => (format!("https://{token}"), true),

        Some((0, _)) => {
            let rest = token.trim_start_matches(|c| matches!(c, ':' | ';' | '/'));
            if rest.is_empty() {
                return UrlCheckResult::Invalid;
            }
            (format!("https://{rest}"), true)
        }

        Some((idx, _)) => {
            let prefix = &token[..idx];
            let after = &token[idx..];
            let prefix_lower = prefix.to_ascii_lowercase();

            if let Some(after_slashes) = after.strip_prefix("://") {
                let clean_rest = after_slashes.trim_start_matches('/');
                let had_extra_slashes = clean_rest.len() != after_slashes.len();

                if prefix_lower == "https" {
                    let fixed = prefix != "https" || had_extra_slashes;
                    (format!("https://{clean_rest}"), fixed)
                } else if prefix_lower == "http" {
                    let fixed = prefix != "http" || had_extra_slashes;
                    (format!("http://{clean_rest}"), fixed)
                } else if is_http_typo(&prefix_lower) {
                    (format!("https://{clean_rest}"), true)
                } else {
                    return UrlCheckResult::Invalid;
                }
            } else if after.starts_with(':') {
                if is_http_typo(&prefix_lower) {
                    let rest = after.trim_start_matches(|c| matches!(c, ':' | ';' | '/'));
                    (format!("https://{rest}"), true)
                } else {
                    return UrlCheckResult::Invalid;
                }
            } else if after.starts_with("//") {
                if is_http_typo(&prefix_lower) {
                    let rest = after.trim_start_matches('/');
                    (format!("https://{rest}"), true)
                } else {
                    return UrlCheckResult::Invalid;
                }
            } else if after.starts_with('/') && is_http_typo(&prefix_lower) {
                let rest = after.trim_start_matches('/');
                (format!("https://{rest}"), true)
            } else {
                return UrlCheckResult::Invalid;
            }
        }
    };

    if is_valid_parsed_url(&candidate) {
        UrlCheckResult::Valid {
            normalized: candidate,
            was_fixed,
        }
    } else {
        UrlCheckResult::Invalid
    }
}

/// Valida todas as linhas não vazias do editor (LINK + NOME)
pub fn validate_links_text(input: &str) -> LinksValidation {
    let mut valid_lines = Vec::new();
    let mut auto_fixed_count = 0usize;
    let mut invalid_lines = Vec::new();

    for (idx, raw_line) in input.split('\n').enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let line_num = idx + 1;
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let first_token = parts.next().unwrap_or("");
        let name_part = parts.next().unwrap_or("").trim();

        let url_result = normalize_and_validate_url(first_token);

        match (url_result, name_part.is_empty()) {
            (UrlCheckResult::Valid { was_fixed, .. }, false) => {
                if sanitize_filename_opt(name_part).is_some() {
                    valid_lines.push(line_num);
                    if was_fixed {
                        auto_fixed_count += 1;
                    }
                } else {
                    invalid_lines.push(InvalidLine {
                        line: line_num,
                        reason: LineErrorReason::InvalidName,
                    });
                }
            }
            (UrlCheckResult::Valid { .. }, true) => {
                invalid_lines.push(InvalidLine {
                    line: line_num,
                    reason: LineErrorReason::MissingName,
                });
            }
            (UrlCheckResult::Invalid, true) => {
                invalid_lines.push(InvalidLine {
                    line: line_num,
                    reason: LineErrorReason::InvalidUrlAndMissingName,
                });
            }
            (UrlCheckResult::Invalid, false) => {
                invalid_lines.push(InvalidLine {
                    line: line_num,
                    reason: LineErrorReason::InvalidUrl,
                });
            }
        }
    }

    LinksValidation {
        valid_lines,
        auto_fixed_count,
        invalid_lines,
    }
}

/// Extrai todas as linhas válidas já com a URL corrigida/normalizada para geração em lote
pub fn extract_valid_entries(input: &str) -> Vec<ValidLineEntry> {
    let mut entries = Vec::new();

    for (idx, raw_line) in input.split('\n').enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let first_token = parts.next().unwrap_or("");
        let name_part = parts.next().unwrap_or("").trim();

        if name_part.is_empty() || sanitize_filename_opt(name_part).is_none() {
            continue;
        }

        if let UrlCheckResult::Valid {
            normalized,
            was_fixed,
        } = normalize_and_validate_url(first_token)
        {
            entries.push(ValidLineEntry {
                line: idx + 1,
                url: normalized,
                name: name_part.to_owned(),
                was_fixed,
            });
        }
    }

    entries
}