//! Anbieter-Erkennung und -Konfiguration. Bewusst getrennt von der allgemeinen
//! IMAP-/SMTP-Logik: Hier stehen nur die dokumentierten Servereinstellungen
//! der unterstützten Anbieter.
//!
//! Quellen (Stand der Implementierung):
//! - Gmail:  imap.gmail.com:993 (SSL/TLS), smtp.gmail.com:465 (SSL/TLS); OAuth 2.0/XOAUTH2 oder App-Passwort
//! - GMX:    imap.gmx.net:993 (SSL/TLS), mail.gmx.net:587 (STARTTLS); IMAP-Zugriff muss im GMX-Postfach aktiviert sein
//! - GMX international (gmx.com): imap.gmx.com:993 (SSL/TLS), mail.gmx.com:587 (STARTTLS)
//! - iCloud: imap.mail.me.com:993 (SSL/TLS), smtp.mail.me.com:587 (STARTTLS); app-spezifisches Passwort
//!
//! Kalender/Kontakte (CalDAV/CardDAV) – nur Startadressen, der Rest wird nach RFC 6764 ermittelt:
//! - iCloud: https://caldav.icloud.com, https://contacts.icloud.com (app-spezifisches Passwort)
//! - GMX (.de/.net/.at/.ch): https://caldav.gmx.net, https://carddav.gmx.net
//!   (DAVx⁵-Kompatibilitätsliste; GMX selbst nennt in der englischen Hilfe die .com-Hosts)
//! - GMX (gmx.com): https://caldav.gmx.com, https://carddav.gmx.com (support.gmx.com)
//! - Gmail: nur mit OAuth und zusätzlichen Google-Berechtigungen möglich – noch nicht umgesetzt
//! - Andere: https://<Domain der E-Mail-Adresse>/.well-known/caldav bzw. /carddav oder eine
//!   von Hand eingetragene Adresse

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    /// Implizites TLS (z. B. IMAPS 993, SMTPS 465)
    Tls,
    /// Klartext-Verbindung, die per STARTTLS verpflichtend auf TLS gehoben wird
    Starttls,
}

impl Security {
    pub fn as_str(&self) -> &'static str {
        match self {
            Security::Tls => "tls",
            Security::Starttls => "starttls",
        }
    }
    pub fn parse(s: &str) -> AppResult<Self> {
        match s {
            "tls" => Ok(Security::Tls),
            "starttls" => Ok(Security::Starttls),
            _ => Err(AppError::Validation(
                "Unbekannte Verschlüsselungsart. Erlaubt sind SSL/TLS und STARTTLS.".into(),
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    Password,
    OauthGoogle,
}

impl AuthKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AuthKind::Password => "password",
            AuthKind::OauthGoogle => "oauth_google",
        }
    }
    pub fn parse(s: &str) -> AppResult<Self> {
        match s {
            "password" => Ok(AuthKind::Password),
            "oauth_google" => Ok(AuthKind::OauthGoogle),
            _ => Err(AppError::Validation("Unbekannte Anmeldeart.".into())),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UsernameStyle {
    FullAddress,
    /// Nur der Teil vor dem @ (iCloud IMAP); die volle Adresse wird als Alternative probiert.
    LocalPartThenFull,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub domains: &'static [&'static str],
    pub imap: ServerConfig,
    pub smtp: ServerConfig,
    pub auth_kinds: Vec<AuthKind>,
    #[serde(skip)]
    pub imap_username: UsernameStyle,
    /// Legt der Server gesendete Mails selbst im Gesendet-Ordner ab?
    pub server_saves_sent: bool,
    pub password_label: &'static str,
    pub help: &'static str,
}

fn server(host: &str, port: u16, security: Security) -> ServerConfig {
    ServerConfig { host: host.to_string(), port, security }
}

pub fn presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            id: "gmail",
            name: "Gmail",
            domains: &["gmail.com", "googlemail.com"],
            imap: server("imap.gmail.com", 993, Security::Tls),
            smtp: server("smtp.gmail.com", 465, Security::Tls),
            auth_kinds: vec![AuthKind::OauthGoogle, AuthKind::Password],
            imap_username: UsernameStyle::FullAddress,
            server_saves_sent: true,
            password_label: "App-Passwort",
            help: "Empfohlen: Anmeldung mit Google (OAuth 2.0). Alternativ ein App-Passwort, das Google nur bei aktivierter Bestätigung in zwei Schritten anbietet (myaccount.google.com › Sicherheit › App-Passwörter).",
        },
        ProviderPreset {
            id: "gmx",
            name: "GMX",
            domains: &["gmx.de", "gmx.net", "gmx.at", "gmx.ch"],
            imap: server("imap.gmx.net", 993, Security::Tls),
            smtp: server("mail.gmx.net", 587, Security::Starttls),
            auth_kinds: vec![AuthKind::Password],
            imap_username: UsernameStyle::FullAddress,
            server_saves_sent: false,
            password_label: "GMX-Passwort",
            help: "Der Zugriff per POP3/IMAP muss in den GMX-Einstellungen unter „E-Mail › POP3/IMAP Abruf“ aktiviert sein.",
        },
        ProviderPreset {
            id: "gmx_com",
            name: "GMX (gmx.com)",
            domains: &["gmx.com"],
            imap: server("imap.gmx.com", 993, Security::Tls),
            smtp: server("mail.gmx.com", 587, Security::Starttls),
            auth_kinds: vec![AuthKind::Password],
            imap_username: UsernameStyle::FullAddress,
            server_saves_sent: false,
            password_label: "GMX-Passwort",
            help: "Der Zugriff per POP3/IMAP muss in den GMX-Einstellungen aktiviert sein.",
        },
        ProviderPreset {
            id: "icloud",
            name: "iCloud Mail",
            domains: &["icloud.com", "me.com", "mac.com"],
            imap: server("imap.mail.me.com", 993, Security::Tls),
            smtp: server("smtp.mail.me.com", 587, Security::Starttls),
            auth_kinds: vec![AuthKind::Password],
            imap_username: UsernameStyle::LocalPartThenFull,
            server_saves_sent: false,
            password_label: "App-spezifisches Passwort",
            help: "iCloud akzeptiert nur ein app-spezifisches Passwort. Erstellen Sie es unter account.apple.com › Anmelden und Sicherheit › App-spezifische Passwörter. Dafür ist die Zwei-Faktor-Authentifizierung nötig.",
        },
    ]
}

pub fn by_id(id: &str) -> Option<ProviderPreset> {
    presets().into_iter().find(|p| p.id == id)
}

pub fn domain_of(email: &str) -> Option<String> {
    email.rsplit_once('@').map(|(_, d)| d.trim().to_ascii_lowercase())
}

pub fn local_part(email: &str) -> &str {
    email.rsplit_once('@').map(|(l, _)| l).unwrap_or(email)
}

/// Ermittelt den Anbieter ausschließlich anhand bekannter Domains.
pub fn detect(email: &str) -> Option<ProviderPreset> {
    let domain = domain_of(email)?;
    presets().into_iter().find(|p| p.domains.contains(&domain.as_str()))
}

/// Löst die gewählte Anbieterkachel zusammen mit der Adresse in ein konkretes Preset auf
/// (z. B. GMX → gmx.com-Server, wenn die Adresse auf gmx.com endet).
pub fn resolve(provider_id: &str, email: &str) -> AppResult<ProviderPreset> {
    if provider_id == "gmx" && domain_of(email).as_deref() == Some("gmx.com") {
        return by_id("gmx_com").ok_or_else(|| AppError::NotFound("Anbieter".into()));
    }
    by_id(provider_id).ok_or_else(|| AppError::Validation("Unbekannter Anbieter.".into()))
}

/// Benutzernamen, die für die IMAP-Anmeldung der Reihe nach probiert werden.
pub fn imap_username_candidates(preset: &ProviderPreset, email: &str) -> Vec<String> {
    match preset.imap_username {
        UsernameStyle::FullAddress => vec![email.to_string()],
        UsernameStyle::LocalPartThenFull => vec![local_part(email).to_string(), email.to_string()],
    }
}

/// Validiert einen Hostnamen aus der manuellen Konfiguration.
pub fn validate_host(host: &str) -> AppResult<String> {
    let h = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let valid = !h.is_empty()
        && h.len() <= 253
        && !h.contains("://")
        && h.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        });
    if valid {
        Ok(h)
    } else {
        Err(AppError::Validation(format!(
            "„{}“ ist kein gültiger Servername (Beispiel: imap.example.com).",
            host.trim()
        )))
    }
}

pub fn validate_port(port: u32) -> AppResult<u16> {
    if (1..=65535).contains(&port) {
        Ok(port as u16)
    } else {
        Err(AppError::Validation("Der Port muss zwischen 1 und 65535 liegen.".into()))
    }
}

/// Startadressen für CalDAV/CardDAV eines Anbieters.
pub struct DavStarts {
    pub calendar: Vec<String>,
    pub contacts: Vec<String>,
    /// Benutzername für CalDAV/CardDAV (bei allen unterstützten Anbietern die volle Adresse)
    pub username: String,
}

/// Liefert die Startadressen oder einen Hinweis, warum Kalender/Kontakte (noch) nicht gehen.
pub fn dav_starts(provider: &str, email: &str) -> AppResult<DavStarts> {
    let username = email.to_string();
    let (cal, card): (Vec<String>, Vec<String>) = match provider {
        "icloud" => (vec!["https://caldav.icloud.com/".into()], vec!["https://contacts.icloud.com/".into()]),
        "gmx" => (vec!["https://caldav.gmx.net/".into()], vec!["https://carddav.gmx.net/".into()]),
        "gmx_com" => (vec!["https://caldav.gmx.com/".into()], vec!["https://carddav.gmx.com/".into()]),
        "gmail" => {
            return Err(AppError::Validation(
                "Google-Kalender und -Kontakte sind noch nicht verfügbar: Google erlaubt CalDAV/CardDAV nur mit zusätzlichen OAuth-Berechtigungen, die Glasmail noch nicht anfragt.".into(),
            ))
        }
        "exchange" => return Err(AppError::Validation("Exchange-Konten haben Kalender und Kontakte bereits über EWS.".into())),
        _ => {
            let d = domain_of(email).ok_or_else(|| AppError::Validation("Ungültige E-Mail-Adresse.".into()))?;
            (vec![format!("https://{d}/")], vec![format!("https://{d}/")])
        }
    };
    Ok(DavStarts { calendar: cal, contacts: card, username })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_known_domains() {
        assert_eq!(detect("a@gmail.com").unwrap().id, "gmail");
        assert_eq!(detect("a@GMX.de").unwrap().id, "gmx");
        assert_eq!(detect("a@gmx.com").unwrap().id, "gmx_com");
        assert_eq!(detect("a@me.com").unwrap().id, "icloud");
        assert!(detect("a@example.org").is_none());
    }

    #[test]
    fn resolves_gmx_com() {
        assert_eq!(resolve("gmx", "x@gmx.com").unwrap().imap.host, "imap.gmx.com");
        assert_eq!(resolve("gmx", "x@gmx.de").unwrap().imap.host, "imap.gmx.net");
    }

    #[test]
    fn icloud_username_candidates() {
        let p = by_id("icloud").unwrap();
        assert_eq!(imap_username_candidates(&p, "emily@icloud.com"), vec!["emily", "emily@icloud.com"]);
    }

    #[test]
    fn host_validation() {
        assert!(validate_host("imap.example.com").is_ok());
        assert!(validate_host("https://imap.example.com").is_err());
        assert!(validate_host("bad host").is_err());
        assert!(validate_host("").is_err());
    }
}
