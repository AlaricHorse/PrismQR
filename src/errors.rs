use std::fmt;

use serde::{Deserialize, Serialize};

/// Catálogo oficial de códigos de erro técnicos do PrismQR.
/// Prefixos:
/// - A: Arquivos & Disco
/// - L: Logo Central
/// - Q: Motor de QR HD
/// - U: Atualizador GitHub (Etapa 4B)
/// - Z: Sistema / Fatal
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    // --- A: Arquivos & Disco ---
    /// Falha ao gravar o arquivo de configurações (config.json)
    A01,
    /// Falha no autosave silencioso da fila de links (draft)
    A02,
    /// Falha ao acessar ou criar a pasta de destino
    A03,

    // --- L: Logo Central ---
    /// Falha ao abrir ou decodificar a imagem da logo central
    L01,
    /// Falha interna ao preparar o buffer RGBA da logo em HD
    L02,

    // --- Q: Motor de QR HD ---
    /// Falha ao codificar os dados no QR Code (ex: URL longa demais para nível H)
    Q01,
    /// Falha ao alocar o buffer Pixmap HD (1200x1200) na memória
    Q02,
    /// Falha ao gravar o arquivo PNG gerado no disco
    Q03,
    /// Thread do motor de geração encerrou inesperadamente
    Q04,

    // --- U: Atualizador GitHub (reservados para Etapa 4B) ---
    /// Falha ao consultar a API de Releases do GitHub
    U01,
    /// Falha ao baixar o novo executável portátil
    U02,
    /// Falha ao substituir o executável atual durante a atualização
    U03,

    // --- Z: Sistema / Fatal ---
    /// Fechamento inesperado capturado pelo panic hook
    Z01,
    /// Erro crítico não identificado recuperado da sessão anterior
    Z02,
}

#[allow(dead_code)]
impl ErrorCode {
    pub const fn code(self) -> &'static str {
        match self {
            Self::A01 => "A01",
            Self::A02 => "A02",
            Self::A03 => "A03",
            Self::L01 => "L01",
            Self::L02 => "L02",
            Self::Q01 => "Q01",
            Self::Q02 => "Q02",
            Self::Q03 => "Q03",
            Self::Q04 => "Q04",
            Self::U01 => "U01",
            Self::U02 => "U02",
            Self::U03 => "U03",
            Self::Z01 => "Z01",
            Self::Z02 => "Z02",
        }
    }

    pub const fn module(self) -> &'static str {
        match self {
            Self::A01 | Self::A02 | Self::A03 => "storage",
            Self::L01 | Self::L02 => "logo",
            Self::Q01 | Self::Q02 | Self::Q03 | Self::Q04 => "qr_engine",
            Self::U01 | Self::U02 | Self::U03 => "updater",
            Self::Z01 | Self::Z02 => "system",
        }
    }

    pub const fn sentry_type(self) -> &'static str {
        match self {
            Self::A01 => "ConfigSaveError",
            Self::A02 => "DraftAutosaveError",
            Self::A03 => "OutputDirAccessError",
            Self::L01 => "LogoOpenError",
            Self::L02 => "LogoPixmapError",
            Self::Q01 => "QrEncodeError",
            Self::Q02 => "BufferAllocError",
            Self::Q03 => "PngSaveError",
            Self::Q04 => "WorkerThreadDisconnected",
            Self::U01 => "UpdateCheckError",
            Self::U02 => "UpdateDownloadError",
            Self::U03 => "UpdateReplaceError",
            Self::Z01 => "PanicFatal",
            Self::Z02 => "UnknownCrash",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::A01 => "Erro ao salvar configurações",
            Self::A02 => "Erro no autosave da lista",
            Self::A03 => "Pasta de destino inacessível",
            Self::L01 => "Imagem da logo inválida",
            Self::L02 => "Erro ao preparar logo HD",
            Self::Q01 => "Limite do QR Code excedido",
            Self::Q02 => "Memória insuficiente para HD",
            Self::Q03 => "Erro ao gravar arquivo PNG",
            Self::Q04 => "Interrupção inesperada do motor",
            Self::U01 => "Falha ao verificar atualização",
            Self::U02 => "Falha ao baixar atualização",
            Self::U03 => "Falha ao aplicar atualização",
            Self::Z01 => "Fechamento inesperado",
            Self::Z02 => "Falha crítica na sessão anterior",
        }
    }

    pub fn badge_text(self) -> String {
        format!("Erro {}", self.code())
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}