pub const APP_NAME: &str = "PrismQR";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const AUTHOR_NAME: &str = "AlaricH";

/// Deixe `true` para simular uma nova versão e testar o ícone + modal de atualização offline
pub const TEST_SHOW_UPDATE_ARROW: bool = false;

/// Repositório público no GitHub no formato `"usuario/repositorio"` para atualizações automáticas.
/// Deixe `None` enquanto estiver em modo teste local.
/// Exemplo em produção: `Some("AlaricHorse/PrismQR")`
pub const GITHUB_REPO: Option<&str> = Some("AlaricHorse/PrismQR");

/// Nome fixo do executável portátil anexado nas Releases do GitHub
pub const UPDATE_ASSET_NAME: &str = "PrismQR.exe";

/// Telemetria automática de erros (Sentry)
/// Deixe `None` para modo teste local.
/// Para ativar em produção, substitua por:
/// `Some("https://sua_chave@o000000.ingest.us.sentry.io/0000000")`
pub const SENTRY_DSN: Option<&str> = option_env!("SENTRY_DSN");