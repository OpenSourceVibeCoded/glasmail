//! CalDAV (RFC 4791) und CardDAV (RFC 6352) für IMAP-Konten.
//!
//! - Transport: HTTPS mit regulärer Zertifikatsprüfung (native-tls); unverschlüsselte Adressen
//!   werden abgelehnt.
//! - Anmeldung: HTTP Basic mit Benutzername und Passwort des Kontos (bei iCloud das
//!   app-spezifische Passwort). OAuth (Google) ist hier nicht umgesetzt.
//! - Weiterleitungen werden selbst verfolgt, und zwar nur über HTTPS und innerhalb derselben
//!   Domain (z. B. caldav.icloud.com → p52-caldav.icloud.com). So gehen Zugangsdaten nie an
//!   einen fremden Server.
//! - Erkennung nach RFC 6764: Startadresse bzw. /.well-known/… → current-user-principal →
//!   calendar-home-set / addressbook-home-set.

pub mod calendar;
pub mod contacts;
pub mod content;
pub mod ical;
pub mod vcard;

#[cfg(test)]
mod live_test;

use std::time::Duration;

use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use base64::Engine;
use reqwest::header::{HeaderMap, AUTHORIZATION, CONTENT_TYPE, ETAG, LOCATION, WWW_AUTHENTICATE};
use reqwest::{Method, StatusCode};
use url::Url;

use crate::error::{AppError, AppResult};
use crate::ews::map_reqwest;
use crate::xml::{self, Element};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Calendar,
    Contacts,
}

impl Kind {
    fn well_known(self) -> &'static str {
        match self {
            Kind::Calendar => "/.well-known/caldav",
            Kind::Contacts => "/.well-known/carddav",
        }
    }
    fn home_prop(self) -> &'static str {
        match self {
            Kind::Calendar => "calendar-home-set",
            Kind::Contacts => "addressbook-home-set",
        }
    }
    fn home_prop_xml(self) -> &'static str {
        match self {
            Kind::Calendar => r#"<c:calendar-home-set xmlns:c="urn:ietf:params:xml:ns:caldav"/>"#,
            Kind::Contacts => r#"<a:addressbook-home-set xmlns:a="urn:ietf:params:xml:ns:carddav"/>"#,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Kind::Calendar => "Kalender",
            Kind::Contacts => "Adressbuch",
        }
    }
}

/// Registrierbare Domain (Näherung): die letzten zwei Labels, bei Länderdomains mit
/// zweistufiger Endung (co.uk, com.au …) die letzten drei.
pub fn site_of(host: &str) -> String {
    let labels: Vec<&str> = host.trim_end_matches('.').split('.').collect();
    let n = labels.len();
    if n <= 2 {
        return host.to_ascii_lowercase();
    }
    let second = labels[n - 2];
    let take = if labels[n - 1].len() == 2 && matches!(second, "co" | "com" | "net" | "org" | "ac" | "gv" | "or") { 3 } else { 2 };
    labels[n.saturating_sub(take)..].join(".").to_ascii_lowercase()
}

pub fn https_url(s: &str) -> AppResult<Url> {
    let s = s.trim();
    let candidate = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let url = Url::parse(&candidate).map_err(|_| AppError::Validation(format!("„{s}“ ist keine gültige Serveradresse.")))?;
    if url.scheme() != "https" {
        return Err(AppError::Validation("Kalender- und Kontaktserver werden nur über HTTPS angesprochen.".into()));
    }
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err(AppError::Validation("Die Serveradresse ist ungültig.".into()));
    }
    Ok(url)
}

pub struct Response {
    pub status: StatusCode,
    pub url: Url,
    pub etag: Option<String>,
    pub body: String,
}

pub struct DavClient {
    http: reqwest::Client,
    user: String,
    password: String,
    site: String,
}

impl DavClient {
    /// `origin`: Adresse, für deren Domain die Zugangsdaten gelten.
    pub fn new(origin: &Url, user: &str, password: &str) -> AppResult<Self> {
        Self::build(origin, user, password, Self::builder())
    }

    fn builder() -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60))
            .user_agent(concat!("Glasmail/", env!("CARGO_PKG_VERSION")))
    }

    /// Nur für Tests gegen einen lokalen Server mit eigenem Zertifikat (Prüfung bleibt aktiv).
    #[cfg(test)]
    pub fn with_root(origin: &Url, user: &str, password: &str, pem: &[u8]) -> AppResult<Self> {
        let cert = reqwest::Certificate::from_pem(pem).map_err(map_reqwest)?;
        Self::build(origin, user, password, Self::builder().add_root_certificate(cert))
    }

    fn build(origin: &Url, user: &str, password: &str, b: reqwest::ClientBuilder) -> AppResult<Self> {
        let http = b.build().map_err(map_reqwest)?;
        Ok(Self {
            http,
            user: user.to_string(),
            password: password.to_string(),
            site: site_of(origin.host_str().unwrap_or_default()),
        })
    }

    /// Gehört die Adresse zur Domain dieses Kontos (und ist sie HTTPS)?
    pub fn allowed(&self, url: &Url) -> bool {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.host_str().is_some_and(|h| {
                let h = h.to_ascii_lowercase();
                h == self.site || h.ends_with(&format!(".{}", self.site))
            })
    }

    pub async fn request(
        &self,
        method: &str,
        url: &Url,
        depth: Option<&str>,
        body: Option<(&str, String)>,
        extra: &[(&'static str, String)],
    ) -> AppResult<Response> {
        let method = Method::from_bytes(method.as_bytes()).map_err(|_| AppError::Validation("Ungültige Methode.".into()))?;
        let mut url = url.clone();
        for _ in 0..6 {
            if !self.allowed(&url) {
                return Err(AppError::Protocol("Der Server leitet auf eine fremde Adresse weiter; die Anfrage wurde abgebrochen.".into()));
            }
            let mut req = self
                .http
                .request(method.clone(), url.clone())
                .header(AUTHORIZATION, format!("Basic {}", B64.encode(format!("{}:{}", self.user, self.password))));
            if let Some(d) = depth {
                req = req.header("Depth", d);
            }
            if let Some((ct, b)) = &body {
                req = req.header(CONTENT_TYPE, *ct).body(b.clone());
            }
            for (k, v) in extra {
                req = req.header(*k, v.as_str());
            }
            let resp = req.send().await.map_err(map_reqwest)?;
            let status = resp.status();
            if status.is_redirection() && status != StatusCode::NOT_MODIFIED {
                let loc = resp
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|l| url.join(l).ok())
                    .ok_or_else(|| AppError::Protocol("Weiterleitung ohne Ziel.".into()))?;
                url = loc;
                continue;
            }
            if status == StatusCode::UNAUTHORIZED {
                return Err(auth_error(resp.headers()));
            }
            let etag = resp.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_string);
            let body = resp.text().await.map_err(map_reqwest)?;
            return Ok(Response { status, url, etag, body });
        }
        Err(AppError::Protocol("Zu viele Weiterleitungen.".into()))
    }

    pub async fn propfind(&self, url: &Url, depth: &str, props: &str) -> AppResult<(Url, Vec<Item>)> {
        let body = format!(r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop>{props}</d:prop></d:propfind>"#);
        let r = self.request("PROPFIND", url, Some(depth), Some(("application/xml; charset=utf-8", body)), &[]).await?;
        check_status(r.status)?;
        Ok((r.url.clone(), multistatus(&r.body, &r.url)?))
    }

    pub async fn report(&self, url: &Url, body: String) -> AppResult<Vec<Item>> {
        let r = self.request("REPORT", url, Some("1"), Some(("application/xml; charset=utf-8", body)), &[]).await?;
        check_status(r.status)?;
        multistatus(&r.body, &r.url)
    }

    pub async fn get(&self, url: &Url) -> AppResult<(String, Option<String>)> {
        let r = self.request("GET", url, None, None, &[]).await?;
        check_status(r.status)?;
        Ok((r.body, r.etag))
    }

    /// Legt an (`if_match` None → nur, wenn noch nicht vorhanden) oder ersetzt (nur bei passendem Stand).
    pub async fn put(&self, url: &Url, content_type: &str, body: String, if_match: Option<&str>) -> AppResult<Option<String>> {
        let cond = match if_match {
            Some(e) => ("If-Match", e.to_string()),
            None => ("If-None-Match", "*".to_string()),
        };
        let r = self.request("PUT", url, None, Some((content_type, body)), &[cond]).await?;
        check_status(r.status)?;
        Ok(r.etag)
    }

    pub async fn delete(&self, url: &Url, if_match: Option<&str>) -> AppResult<()> {
        let extra: Vec<(&'static str, String)> = if_match.map(|e| ("If-Match", e.to_string())).into_iter().collect();
        let r = self.request("DELETE", url, None, None, &extra).await?;
        if r.status == StatusCode::NOT_FOUND {
            return Ok(()); // bereits gelöscht
        }
        check_status(r.status)
    }
}

fn auth_error(h: &HeaderMap) -> AppError {
    let schemes: Vec<String> = h
        .get_all(WWW_AUTHENTICATE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split_whitespace().next())
        .map(str::to_ascii_lowercase)
        .collect();
    if !schemes.is_empty() && !schemes.iter().any(|s| s == "basic") {
        return AppError::Auth(format!(
            "Der Server verlangt ein Anmeldeverfahren, das Glasmail für Kalender/Kontakte noch nicht unterstützt ({}).",
            schemes.join(", ")
        ));
    }
    AppError::Auth("Benutzername oder Passwort wurden vom Kalender-/Kontaktserver abgelehnt.".into())
}

fn check_status(s: StatusCode) -> AppResult<()> {
    if s.is_success() || s.as_u16() == 207 {
        return Ok(());
    }
    Err(match s.as_u16() {
        403 => AppError::Auth("Der Server verweigert den Zugriff (HTTP 403).".into()),
        404 => AppError::NotFound("Das Element ist auf dem Server nicht (mehr) vorhanden.".into()),
        405 | 501 => AppError::Protocol("Der Server unterstützt diese Funktion nicht.".into()),
        409 | 412 => AppError::Protocol(
            "Das Element wurde inzwischen auf dem Server geändert. Bitte die Ansicht aktualisieren und erneut versuchen.".into(),
        ),
        413 => AppError::Validation("Das Element ist für den Server zu groß.".into()),
        507 => AppError::Protocol("Der Speicherplatz auf dem Server ist voll.".into()),
        n => AppError::Protocol(format!("Unerwartete Antwort des Servers (HTTP {n}).")),
    })
}

/// Ein Eintrag einer Multistatus-Antwort: absolute Adresse und die mit 200 gelieferten Eigenschaften.
#[derive(Debug, Clone)]
pub struct Item {
    pub url: Url,
    pub props: Element,
}

impl Item {
    pub fn text(&self, name: &str) -> String {
        self.props.child(name).map(|e| e.text.trim().to_string()).unwrap_or_default()
    }
    pub fn href_of(&self, name: &str, base: &Url) -> Option<Url> {
        let href = self.props.child(name)?.find("href")?.text.trim().to_string();
        base.join(&href).ok()
    }
}

fn multistatus(body: &str, base: &Url) -> AppResult<Vec<Item>> {
    let root = xml::parse(body).map_err(|_| AppError::Protocol("Unerwartete Antwort des Servers (kein gültiges WebDAV-XML).".into()))?;
    if root.name != "multistatus" {
        return Err(AppError::Protocol("Unerwartete Antwort des Servers.".into()));
    }
    let mut out = Vec::new();
    for r in root.children_named("response") {
        let Some(href) = r.child("href").map(|h| h.text.trim().to_string()) else { continue };
        let Ok(url) = base.join(&href) else { continue };
        let mut props = Element { name: "prop".into(), ..Default::default() };
        for ps in r.children_named("propstat") {
            let ok = ps.child("status").map(|s| s.text.contains(" 200")).unwrap_or(false);
            if let (true, Some(p)) = (ok, ps.child("prop")) {
                props.children.extend(p.children.iter().cloned());
            }
        }
        out.push(Item { url, props });
    }
    Ok(out)
}

/// Sucht die Home-Collection (Kalender bzw. Adressbücher) ausgehend von den Startadressen.
pub async fn discover(c: &DavClient, starts: &[Url], kind: Kind) -> AppResult<Url> {
    let props = format!(r#"<d:current-user-principal/>{}"#, kind.home_prop_xml());
    let mut last_err = None;
    for start in starts {
        let mut candidates = vec![start.clone()];
        if start.path() == "/" || start.path().is_empty() {
            if let Ok(w) = start.join(kind.well_known()) {
                candidates.push(w);
            }
        }
        for url in candidates {
            match c.propfind(&url, "0", &props).await {
                Ok((final_url, items)) => {
                    let Some(item) = items.first() else { continue };
                    if let Some(home) = item.href_of(kind.home_prop(), &final_url) {
                        return Ok(home);
                    }
                    let Some(principal) = item.href_of("current-user-principal", &final_url) else { continue };
                    match c.propfind(&principal, "0", kind.home_prop_xml()).await {
                        Ok((purl, pitems)) => {
                            if let Some(home) = pitems.first().and_then(|i| i.href_of(kind.home_prop(), &purl)) {
                                return Ok(home);
                            }
                        }
                        Err(e @ AppError::Auth(_)) => return Err(e),
                        Err(e) => last_err = Some(e),
                    }
                }
                Err(e @ AppError::Auth(_)) => return Err(e),
                Err(e) => last_err = Some(e),
            }
        }
    }
    Err(match last_err {
        Some(AppError::Tls(m)) => AppError::Tls(m),
        Some(AppError::Network(m)) => AppError::Network(m),
        _ => AppError::Validation(format!(
            "Auf dem Server wurde kein {} gefunden. Bitte prüfen Sie die Adresse (z. B. die CalDAV-/CardDAV-Adresse aus der Hilfe Ihres Anbieters).",
            kind.label()
        )),
    })
}

/// Eine Kalender- bzw. Adressbuch-Collection.
#[derive(Debug, Clone)]
pub struct Collection {
    pub url: Url,
    pub name: String,
    pub color: Option<String>,
    pub read_only: bool,
}

fn css_color(s: &str) -> Option<String> {
    let s = s.trim();
    let hex = s.strip_prefix('#')?;
    if !(hex.len() == 6 || hex.len() == 8) || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{}", hex[..6].to_ascii_lowercase()))
}

pub async fn collections(c: &DavClient, home: &Url, kind: Kind) -> AppResult<Vec<Collection>> {
    let props = r#"<d:resourcetype/><d:displayname/><d:current-user-privilege-set/><x:calendar-color xmlns:x="http://apple.com/ns/ical/"/><c:supported-calendar-component-set xmlns:c="urn:ietf:params:xml:ns:caldav"/>"#;
    let (_, items) = c.propfind(home, "1", props).await?;
    let wanted = match kind {
        Kind::Calendar => "calendar",
        Kind::Contacts => "addressbook",
    };
    let mut out = Vec::new();
    for it in items {
        let Some(rt) = it.props.child("resourcetype") else { continue };
        if rt.child(wanted).is_none() || !c.allowed(&it.url) {
            continue;
        }
        if kind == Kind::Calendar {
            if let Some(set) = it.props.child("supported-calendar-component-set") {
                if !set.children_named("comp").any(|cp| cp.attr("name").is_some_and(|n| n.eq_ignore_ascii_case("VEVENT"))) {
                    continue; // z. B. reine Aufgabenlisten
                }
            }
        }
        let read_only = it.props.child("current-user-privilege-set").is_some_and(|set| {
            let mut privs = Vec::new();
            set.find_all("privilege", &mut privs);
            !privs.iter().any(|p| {
                p.children.iter().any(|x| matches!(x.name.as_str(), "write" | "write-content" | "all" | "bind"))
            })
        });
        let name = it.text("displayname");
        out.push(Collection {
            name: if name.is_empty() { kind.label().to_string() } else { name },
            color: css_color(&it.text("calendar-color")),
            read_only,
            url: it.url,
        });
    }
    Ok(out)
}

/// Kennung für die Oberfläche: Adresse (und ggf. Vorkommen) Base64url-kodiert.
pub fn encode_id(url: &Url, instance: Option<i64>) -> String {
    let raw = match instance {
        Some(t) => format!("{url}\u{1f}{t}"),
        None => url.to_string(),
    };
    B64URL.encode(raw)
}

/// Prüft und dekodiert eine Kennung aus der Oberfläche.
pub fn decode_id(c: &DavClient, id: &str) -> AppResult<(Url, Option<i64>)> {
    let bad = || AppError::Validation("Ungültige Kennung.".into());
    if id.is_empty() || id.len() > 4096 {
        return Err(bad());
    }
    let raw = String::from_utf8(B64URL.decode(id).map_err(|_| bad())?).map_err(|_| bad())?;
    let (u, inst) = match raw.split_once('\u{1f}') {
        Some((u, t)) => (u, Some(t.parse::<i64>().map_err(|_| bad())?)),
        None => (raw.as_str(), None),
    };
    let url = Url::parse(u).map_err(|_| bad())?;
    if !c.allowed(&url) {
        return Err(bad());
    }
    Ok((url, inst))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_detection() {
        assert_eq!(site_of("p52-caldav.icloud.com"), "icloud.com");
        assert_eq!(site_of("caldav.gmx.net"), "gmx.net");
        assert_eq!(site_of("dav.example.co.uk"), "example.co.uk");
        let c = DavClient::new(&Url::parse("https://caldav.icloud.com/").unwrap(), "u", "p").unwrap();
        assert!(c.allowed(&Url::parse("https://p52-caldav.icloud.com:443/123/calendars/").unwrap()));
        assert!(!c.allowed(&Url::parse("http://p52-caldav.icloud.com/").unwrap()));
        assert!(!c.allowed(&Url::parse("https://icloud.com.evil.net/").unwrap()));
        assert!(!c.allowed(&Url::parse("https://evil-icloud.com/").unwrap()));
    }

    #[test]
    fn id_roundtrip_and_validation() {
        let c = DavClient::new(&Url::parse("https://dav.example.org/").unwrap(), "u", "p").unwrap();
        let u = Url::parse("https://dav.example.org/cal/home/event%201.ics").unwrap();
        let id = encode_id(&u, Some(1_797_240_600));
        assert!(id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        assert_eq!(decode_id(&c, &id).unwrap(), (u, Some(1_797_240_600)));
        let foreign = encode_id(&Url::parse("https://other.net/x.ics").unwrap(), None);
        assert!(decode_id(&c, &foreign).is_err());
        assert!(decode_id(&c, "%%%").is_err());
    }

    #[test]
    fn parses_multistatus() {
        let body = r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
<d:response><d:href>/cal/home/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>Privat</d:displayname></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
<d:propstat><d:prop><x:calendar-color xmlns:x="http://apple.com/ns/ical/"/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response>
</d:multistatus>"#;
        let base = Url::parse("https://dav.example.org/cal/").unwrap();
        let items = multistatus(body, &base).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url.as_str(), "https://dav.example.org/cal/home/");
        assert_eq!(items[0].text("displayname"), "Privat");
        assert!(items[0].props.child("calendar-color").is_none());
        assert_eq!(css_color("#FF2968FF").as_deref(), Some("#ff2968"));
        assert_eq!(css_color("red"), None);
    }
}
