//! Exchange Web Services (EWS) für lokale Exchange-Server (2013, 2016, 2019, Subscription Edition).
//!
//! - Transport: HTTPS (HTTP/1.1) über native-tls mit regulärer Zertifikatsprüfung.
//! - Anmeldung: NTLMv2 (auch über „Negotiate“, mit Kanalbindung für Extended Protection)
//!   oder Basic; das Verfahren wird anhand der Server-Antwort gewählt. Kerberos-only-Server
//!   werden erkannt und mit einer klaren Meldung abgelehnt.
//! - Zugangsdaten liegen nur im Speicher dieses Moduls und im Credential Manager; sie werden
//!   nie protokolliert oder an die Oberfläche gegeben.

pub mod autodiscover;
pub mod calendar;
pub mod contacts;
pub mod mail;
pub mod sync;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, WWW_AUTHENTICATE};
use reqwest::StatusCode;
use tokio::sync::Mutex;

use crate::db::AccountRow;
use crate::error::{clean_server_text, AppError, AppResult};
use crate::ntlm;
use crate::secrets;
use crate::xml::{self, Element};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scheme {
    Ntlm,
    Negotiate,
    Basic,
}

impl Scheme {
    fn name(self) -> &'static str {
        match self {
            Scheme::Ntlm => "NTLM",
            Scheme::Negotiate => "Negotiate",
            Scheme::Basic => "Basic",
        }
    }
}

/// HTTP-Client für einen EWS-Endpunkt mit Anmeldung.
pub struct EwsClient {
    http: reqwest::Client,
    url: url::Url,
    login: String,
    password: String,
    scheme: Mutex<Option<Scheme>>,
    /// NTLM ist verbindungsgebunden: Anfragen eines Kontos laufen nacheinander über
    /// dieselbe (einzige) Keep-Alive-Verbindung.
    gate: Mutex<()>,
}

/// Prüft und normalisiert eine Serverangabe: Hostname oder vollständige https-Adresse.
pub fn normalize_ews_url(input: &str) -> AppResult<String> {
    let s = input.trim();
    if s.is_empty() {
        return Err(AppError::Validation("Bitte geben Sie den Exchange-Server an.".into()));
    }
    let candidate = if s.contains("://") { s.to_string() } else { format!("https://{s}/EWS/Exchange.asmx") };
    let url = parse_https_url(&candidate)?;
    Ok(url.to_string())
}

fn parse_https_url(s: &str) -> AppResult<url::Url> {
    let url = url::Url::parse(s).map_err(|_| AppError::Validation(format!("„{s}“ ist keine gültige Serveradresse.")))?;
    if url.scheme() != "https" {
        return Err(AppError::Validation("Exchange-Server werden nur über HTTPS angesprochen.".into()));
    }
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Validation("Die Serveradresse ist ungültig.".into()));
    }
    Ok(url)
}

pub(crate) fn map_reqwest(e: reqwest::Error) -> AppError {
    if e.is_timeout() {
        return AppError::Timeout("Der Exchange-Server antwortet nicht.".into());
    }
    // Ursachenkette lesen (TLS-/Zertifikatsfehler stecken in der Quelle)
    let mut detail = String::new();
    let mut src: Option<&dyn std::error::Error> = Some(&e);
    while let Some(s) = src {
        detail = s.to_string();
        src = s.source();
    }
    let lower = detail.to_lowercase();
    if lower.contains("certificate") || lower.contains("zertifikat") || lower.contains("tls") || lower.contains("ssl") {
        return AppError::Tls(clean_server_text(&detail));
    }
    AppError::Network(clean_server_text(&detail))
}

fn http_status_error(s: StatusCode) -> AppError {
    match s.as_u16() {
        401 => AppError::Auth("Benutzername oder Passwort wurden vom Exchange-Server abgelehnt.".into()),
        403 => AppError::Auth("Der Exchange-Server verweigert den Zugriff (HTTP 403).".into()),
        404 => AppError::Validation("Unter dieser Adresse wurde kein Exchange-Webdienst gefunden (HTTP 404).".into()),
        301 | 302 | 303 | 307 | 308 => AppError::Protocol(format!(
            "Der Server leitet weiter (HTTP {}). Bitte geben Sie die EWS-Adresse direkt an.",
            s.as_u16()
        )),
        503 => AppError::Protocol("Der Exchange-Server ist vorübergehend nicht verfügbar (HTTP 503).".into()),
        n => AppError::Protocol(format!("Unerwartete Antwort des Servers (HTTP {n}).")),
    }
}

impl EwsClient {
    pub fn new(url: &str, login: &str, password: &str) -> AppResult<Self> {
        let url = parse_https_url(url)?;
        let http = reqwest::Client::builder()
            .tls_info(true)
            .http1_only()
            .pool_max_idle_per_host(1)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(90))
            .user_agent(concat!("Glasmail/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(map_reqwest)?;
        Ok(Self {
            http,
            url,
            login: login.trim().to_string(),
            password: password.to_string(),
            scheme: Mutex::new(None),
            gate: Mutex::new(()),
        })
    }

    pub fn host(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }

    async fn send(&self, body: &str, auth: Option<String>) -> AppResult<reqwest::Response> {
        let mut req = self
            .http
            .post(self.url.clone())
            .header(CONTENT_TYPE, "text/xml; charset=utf-8")
            .body(body.to_string());
        if let Some(a) = auth {
            req = req.header(AUTHORIZATION, a);
        }
        req.send().await.map_err(map_reqwest)
    }

    fn offered_schemes(resp: &reqwest::Response) -> Vec<Scheme> {
        let mut out = Vec::new();
        for v in resp.headers().get_all(WWW_AUTHENTICATE) {
            let Ok(v) = v.to_str() else { continue };
            let name = v.split_whitespace().next().unwrap_or("");
            let s = if name.eq_ignore_ascii_case("NTLM") {
                Scheme::Ntlm
            } else if name.eq_ignore_ascii_case("Negotiate") {
                Scheme::Negotiate
            } else if name.eq_ignore_ascii_case("Basic") {
                Scheme::Basic
            } else {
                continue;
            };
            out.push(s);
        }
        out
    }

    /// Fragt einmal ohne Anmeldung an und wählt aus den angebotenen Verfahren.
    async fn detect(&self, body: &str) -> AppResult<Scheme> {
        let resp = self.send(body, None).await?;
        let status = resp.status();
        let offered = Self::offered_schemes(&resp);
        let _ = resp.bytes().await;
        if status != StatusCode::UNAUTHORIZED {
            return Err(if status.is_success() || status.as_u16() == 500 {
                AppError::Protocol("Der Server verlangt keine Anmeldung – das ist für Exchange ungewöhnlich. Bitte prüfen Sie die Adresse.".into())
            } else {
                http_status_error(status)
            });
        }
        for preferred in [Scheme::Ntlm, Scheme::Negotiate, Scheme::Basic] {
            if offered.contains(&preferred) {
                return Ok(preferred);
            }
        }
        Err(AppError::Auth(
            "Der Server bietet kein unterstütztes Anmeldeverfahren an (unterstützt: NTLM, Negotiate mit NTLM, Basic).".into(),
        ))
    }

    async fn ntlm_round(&self, body: &str, scheme: Scheme) -> AppResult<reqwest::Response> {
        let name = scheme.name();
        let t1 = ntlm::negotiate();
        let r1 = self.send(body, Some(format!("{name} {}", B64.encode(&t1)))).await?;
        if r1.status() != StatusCode::UNAUTHORIZED {
            return Ok(r1);
        }
        let challenge = r1
            .headers()
            .get_all(WWW_AUTHENTICATE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|v| v.split_once(' '))
            .filter(|(n, _)| n.eq_ignore_ascii_case(name))
            .find_map(|(_, token)| B64.decode(token.trim()).ok())
            .and_then(|b| ntlm::parse_challenge(&b));
        let binding = r1
            .extensions()
            .get::<reqwest::tls::TlsInfo>()
            .and_then(|i| i.peer_certificate())
            .map(ntlm::channel_binding_hash);
        let _ = r1.bytes().await; // Verbindung für den zweiten Schritt freigeben
        let Some(ch) = challenge else {
            return Err(AppError::Auth(
                "Der Server hat die NTLM-Anmeldung nicht fortgesetzt. Vermutlich ist dort nur Kerberos erlaubt – das unterstützt Glasmail noch nicht.".into(),
            ));
        };
        let creds = ntlm::Credentials::parse(&self.login, &self.password);
        let client_challenge: [u8; 8] = rand::random();
        let spn = format!("HTTP/{}", self.host());
        let t3 = ntlm::authenticate(&creds, &t1, &ch, binding, &spn, client_challenge, ntlm::ntlm_time_now());
        self.send(body, Some(format!("{name} {}", B64.encode(&t3)))).await
    }

    /// Sendet einen XML-Text mit Anmeldung und liefert Status und Antworttext.
    pub async fn post(&self, body: &str) -> AppResult<(StatusCode, String)> {
        let _gate = self.gate.lock().await;
        let known = *self.scheme.lock().await;
        let scheme = match known {
            Some(s) => s,
            None => {
                let s = self.detect(body).await?;
                *self.scheme.lock().await = Some(s);
                s
            }
        };
        let resp = match scheme {
            Scheme::Basic => {
                let token = B64.encode(format!("{}:{}", self.login, self.password));
                self.send(body, Some(format!("Basic {token}"))).await?
            }
            Scheme::Ntlm | Scheme::Negotiate => self.ntlm_round(body, scheme).await?,
        };
        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED {
            *self.scheme.lock().await = None;
            let _ = resp.bytes().await;
            return Err(http_status_error(status));
        }
        let text = resp.text().await.map_err(map_reqwest)?;
        Ok((status, text))
    }

    /// EWS-Operation ausführen; prüft SOAP-Fehler und HTTP-Status.
    pub async fn call(&self, body: &str) -> AppResult<Element> {
        self.call_tz(body, None).await
    }

    /// Wie [`call`], mit Zeitzonen-Kontext (für Termine).
    pub async fn call_tz(&self, body: &str, tz: Option<&str>) -> AppResult<Element> {
        let (status, text) = self.post(&envelope(body, tz)).await?;
        let Ok(root) = xml::parse(&text) else {
            return Err(if status.is_success() {
                AppError::Protocol("Unerwartete Antwort des Exchange-Servers.".into())
            } else {
                http_status_error(status)
            });
        };
        if let Some(fault) = root.find("Fault") {
            let code = fault.find("ResponseCode").map(|e| e.text.trim().to_string()).unwrap_or_default();
            let msg = fault.text_of("faultstring");
            return Err(match code.as_str() {
                "ErrorServerBusy" => AppError::Protocol("Der Exchange-Server ist ausgelastet. Bitte später erneut versuchen.".into()),
                "ErrorInvalidServerVersion" => {
                    AppError::Protocol("Der Exchange-Server ist zu alt (benötigt wird Exchange 2013 oder neuer).".into())
                }
                _ => AppError::Protocol(clean_server_text(if msg.is_empty() { &code } else { &msg })),
            });
        }
        if !status.is_success() {
            return Err(http_status_error(status));
        }
        Ok(root)
    }
}

pub const NAMESPACES: &str = r#"xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/" xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types" xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages""#;

pub fn envelope(body: &str, tz: Option<&str>) -> String {
    let tz = tz
        .map(|id| format!(r#"<t:TimeZoneContext><t:TimeZoneDefinition Id="{}"/></t:TimeZoneContext>"#, xml::esc(id)))
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><soap:Envelope {NAMESPACES}><soap:Header><t:RequestServerVersion Version="Exchange2013"/>{tz}</soap:Header><soap:Body>{body}</soap:Body></soap:Envelope>"#
    )
}

/// Einzelne Antwortnachrichten (`…ResponseMessage`) einer Operation.
pub fn response_messages(root: &Element) -> Vec<&Element> {
    root.find("ResponseMessages").map(|r| r.children.iter().collect()).unwrap_or_default()
}

/// Wandelt eine fehlgeschlagene Antwortnachricht in einen Fehler um.
pub fn check(msg: &Element) -> AppResult<()> {
    match msg.attr("ResponseClass") {
        Some("Success") | Some("Warning") => Ok(()),
        _ => {
            let code = msg.text_of("ResponseCode");
            let text = msg.text_of("MessageText");
            Err(match code.as_str() {
                "ErrorItemNotFound" | "ErrorFolderNotFound" => {
                    AppError::NotFound("Das Element ist auf dem Exchange-Server nicht mehr vorhanden.".into())
                }
                "ErrorAccessDenied" => AppError::Auth("Keine Berechtigung für diesen Vorgang.".into()),
                "ErrorQuotaExceeded" => AppError::Protocol("Das Postfach ist voll.".into()),
                _ => AppError::Protocol(clean_server_text(if text.is_empty() { &code } else { &text })),
            })
        }
    }
}

/// Erste Antwortnachricht, geprüft.
pub fn first_ok(root: &Element) -> AppResult<&Element> {
    let m = response_messages(root)
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Protocol("Leere Antwort des Exchange-Servers.".into()))?;
    check(m)?;
    Ok(m)
}

/// Prüft eine vom Frontend übergebene Item-/Folder-ID (Base64, begrenzte Länge).
pub fn check_id(id: &str) -> AppResult<()> {
    let ok = !id.is_empty()
        && id.len() <= 1024
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '-' | '_'));
    if ok {
        Ok(())
    } else {
        Err(AppError::Validation("Ungültige Kennung.".into()))
    }
}

pub fn item_ids_xml(ids: &[String]) -> String {
    ids.iter().map(|id| format!(r#"<t:ItemId Id="{}"/>"#, xml::esc(id))).collect()
}

pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp())
        .ok()
        .or_else(|| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok().map(|n| n.and_utc().timestamp()))
}

pub fn fmt_time(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Windows-Zeitzonen-ID des Systems (für ganztägige Termine).
pub fn local_timezone_id() -> String {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        let key = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey("SYSTEM\\CurrentControlSet\\Control\\TimeZoneInformation")
            .and_then(|k| k.get_value::<String, _>("TimeZoneKeyName"));
        if let Ok(name) = key {
            let name = name.trim_end_matches('\0').trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
        "UTC".into()
    }
    #[cfg(not(windows))]
    {
        let iana = std::fs::read_link("/etc/localtime")
            .ok()
            .and_then(|p| p.to_str().and_then(|s| s.split("zoneinfo/").nth(1).map(str::to_string)))
            .or_else(|| std::env::var("TZ").ok());
        iana.as_deref().and_then(windows_zone_for).unwrap_or("UTC").into()
    }
}

/// Zuordnung gängiger IANA-Zeitzonen zu Windows-IDs (Auszug aus CLDR windowsZones).
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn windows_zone_for(iana: &str) -> Option<&'static str> {
    Some(match iana {
        "Europe/Berlin" | "Europe/Amsterdam" | "Europe/Vienna" | "Europe/Zurich" | "Europe/Rome" | "Europe/Stockholm"
        | "Europe/Oslo" | "Europe/Luxembourg" | "Europe/Monaco" | "Europe/Malta" | "Europe/Vaduz" | "Europe/Busingen" => {
            "W. Europe Standard Time"
        }
        "Europe/Paris" | "Europe/Brussels" | "Europe/Madrid" | "Europe/Copenhagen" => "Romance Standard Time",
        "Europe/Warsaw" | "Europe/Sarajevo" | "Europe/Skopje" | "Europe/Zagreb" => "Central European Standard Time",
        "Europe/Prague" | "Europe/Budapest" | "Europe/Bratislava" | "Europe/Ljubljana" | "Europe/Belgrade" => {
            "Central Europe Standard Time"
        }
        "Europe/London" | "Europe/Dublin" | "Europe/Lisbon" => "GMT Standard Time",
        "Europe/Helsinki" | "Europe/Kiev" | "Europe/Kyiv" | "Europe/Riga" | "Europe/Sofia" | "Europe/Tallinn"
        | "Europe/Vilnius" => "FLE Standard Time",
        "Europe/Athens" | "Europe/Bucharest" => "GTB Standard Time",
        "Europe/Istanbul" => "Turkey Standard Time",
        "Europe/Moscow" => "Russian Standard Time",
        "America/New_York" | "America/Toronto" | "America/Detroit" => "Eastern Standard Time",
        "America/Chicago" => "Central Standard Time",
        "America/Denver" => "Mountain Standard Time",
        "America/Phoenix" => "US Mountain Standard Time",
        "America/Los_Angeles" | "America/Vancouver" => "Pacific Standard Time",
        "Asia/Tokyo" => "Tokyo Standard Time",
        "Asia/Shanghai" | "Asia/Hong_Kong" => "China Standard Time",
        "Asia/Kolkata" => "India Standard Time",
        "Australia/Sydney" | "Australia/Melbourne" => "AUS Eastern Standard Time",
        "UTC" | "Etc/UTC" | "Etc/GMT" => "UTC",
        _ => return None,
    })
}

/// Ein Client je Exchange-Konto (Passwort aus dem Credential Manager).
#[derive(Default)]
pub struct EwsPool {
    clients: Mutex<HashMap<i64, Arc<EwsClient>>>,
}

impl EwsPool {
    pub async fn client(&self, account: &AccountRow) -> AppResult<Arc<EwsClient>> {
        let mut map = self.clients.lock().await;
        if let Some(c) = map.get(&account.id) {
            return Ok(c.clone());
        }
        let url = account
            .ews_url
            .as_deref()
            .ok_or_else(|| AppError::Validation("Für dieses Konto ist keine Exchange-Adresse gespeichert.".into()))?;
        let password = secrets::get_password(account.id)?;
        let client = Arc::new(EwsClient::new(url, &account.imap_username, &password)?);
        map.insert(account.id, client.clone());
        Ok(client)
    }

    pub async fn remove(&self, account_id: i64) {
        self.clients.lock().await.remove(&account_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_normalization() {
        assert_eq!(normalize_ews_url("mail.firma.de").unwrap(), "https://mail.firma.de/EWS/Exchange.asmx");
        assert_eq!(
            normalize_ews_url("https://ex.firma.local/EWS/Exchange.asmx").unwrap(),
            "https://ex.firma.local/EWS/Exchange.asmx"
        );
        assert!(normalize_ews_url("http://mail.firma.de/EWS/Exchange.asmx").is_err());
        assert!(normalize_ews_url("https://user:pw@mail.firma.de/").is_err());
        assert!(normalize_ews_url("").is_err());
    }

    #[test]
    fn ids_and_times() {
        assert!(check_id("AAMkAGI2TG93AAA=").is_ok());
        assert!(check_id("a\"b").is_err());
        assert_eq!(parse_time("2026-12-14T09:30:00Z"), Some(1_797_240_600));
        assert_eq!(fmt_time(1_797_240_600), "2026-12-14T09:30:00Z");
        assert_eq!(windows_zone_for("Europe/Berlin"), Some("W. Europe Standard Time"));
    }

    #[test]
    fn soap_fault_and_messages() {
        let x = r#"<s:Envelope xmlns:s="s"><s:Body><m:X xmlns:m="m"><m:ResponseMessages>
          <m:GetItemResponseMessage ResponseClass="Error"><m:MessageText>Weg</m:MessageText>
          <m:ResponseCode>ErrorItemNotFound</m:ResponseCode></m:GetItemResponseMessage>
          </m:ResponseMessages></m:X></s:Body></s:Envelope>"#;
        let root = xml::parse(x).unwrap();
        assert!(matches!(first_ok(&root), Err(AppError::NotFound(_))));
    }
}
