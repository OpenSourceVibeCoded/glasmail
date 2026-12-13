//! Zentrale Fehlertypen. Meldungen sind für Nutzer formuliert und enthalten
//! niemals Passwörter, Tokens oder Nachrichteninhalte.

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, Clone, thiserror::Error)]
pub enum AppError {
    #[error("Anmeldung fehlgeschlagen. {0}")]
    Auth(String),
    #[error("Verbindung fehlgeschlagen: {0}")]
    Network(String),
    #[error("Sichere Verbindung (TLS) konnte nicht aufgebaut werden: {0}")]
    Tls(String),
    #[error("Zeitüberschreitung: {0}")]
    Timeout(String),
    #[error("Der Server hat die Anfrage abgelehnt: {0}")]
    Protocol(String),
    #[error("{0}")]
    Validation(String),
    #[error("Nicht gefunden: {0}")]
    NotFound(String),
    #[error("Lokaler Speicherfehler: {0}")]
    Storage(String),
    #[error("Zugriff auf die Windows-Anmeldeinformationsverwaltung fehlgeschlagen: {0}")]
    Credential(String),
    #[error("{0}")]
    OAuth(String),
    #[error("Dateifehler: {0}")]
    Io(String),
    #[error("Vorgang abgebrochen.")]
    Cancelled,
}

impl AppError {
    pub fn kind(&self) -> &'static str {
        match self {
            AppError::Auth(_) => "auth",
            AppError::Network(_) => "network",
            AppError::Tls(_) => "tls",
            AppError::Timeout(_) => "timeout",
            AppError::Protocol(_) => "protocol",
            AppError::Validation(_) => "validation",
            AppError::NotFound(_) => "not_found",
            AppError::Storage(_) => "storage",
            AppError::Credential(_) => "credential",
            AppError::OAuth(_) => "oauth",
            AppError::Io(_) => "io",
            AppError::Cancelled => "cancelled",
        }
    }

    /// Fehler, nach denen eine zwischengespeicherte IMAP-Verbindung verworfen werden sollte.
    pub fn is_connection_error(&self) -> bool {
        matches!(
            self,
            AppError::Network(_) | AppError::Tls(_) | AppError::Timeout(_) | AppError::Auth(_)
        )
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut s = serializer.serialize_struct("AppError", 2)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
        s.end()
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        AppError::Storage(e.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e.to_string())
    }
}

impl From<keyring::Error> for AppError {
    fn from(e: keyring::Error) -> Self {
        match e {
            keyring::Error::NoEntry => {
                AppError::Credential("Für dieses Konto ist kein Kennwort gespeichert.".into())
            }
            // keyring-Fehlermeldungen enthalten keine Geheimnisse, nur Plattformcodes.
            other => AppError::Credential(other.to_string()),
        }
    }
}

impl From<native_tls::Error> for AppError {
    fn from(e: native_tls::Error) -> Self {
        AppError::Tls(e.to_string())
    }
}

/// Kürzt Servermeldungen auf eine lesbare Länge und entfernt Steuerzeichen.
pub fn clean_server_text(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() > 240 {
        let mut s: String = trimmed.chars().take(240).collect();
        s.push('…');
        s
    } else {
        trimmed.to_string()
    }
}
