//! Datenschutzübersicht für eine Nachricht: externe Bilder, wahrscheinliche Tracking-Pixel,
//! auffällige Links, Tracking-Parameter, Absenderprüfung laut Server-Kopfzeile und riskante
//! Anhänge. Alles wird lokal aus der gespeicherten Nachricht ermittelt; es werden keine
//! Adressen aufgerufen. Die Erkennung beruht auf Heuristiken und ist kein Virenschutz.

use std::cell::RefCell;
use std::collections::BTreeMap;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};
use serde::Serialize;
use url::{Host, Url};

use crate::mime;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostCount {
    pub host: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerHit {
    pub host: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkIssue {
    /// Angezeigter Linktext (gekürzt)
    pub text: String,
    /// Tatsächliches Ziel (Host)
    pub target: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthCheck {
    pub method: String,
    pub result: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskyAttachment {
    pub filename: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyReport {
    pub has_html: bool,
    pub remote_images: usize,
    pub image_hosts: Vec<HostCount>,
    pub trackers: Vec<TrackerHit>,
    pub links: usize,
    pub link_hosts: Vec<HostCount>,
    pub suspicious_links: Vec<LinkIssue>,
    pub tracking_param_links: usize,
    /// Ergebnisse aus der obersten Authentication-Results-Kopfzeile (vom empfangenden Server)
    pub auth: Vec<AuthCheck>,
    pub auth_server: Option<String>,
    /// Antwortadresse, wenn ihre Domain von der Absenderdomain abweicht
    pub reply_to_differs: Option<String>,
    pub risky_attachments: Vec<RiskyAttachment>,
    pub newsletter: bool,
}

#[derive(Default)]
struct Collected {
    images: Vec<(String, bool, Option<String>)>, // (url, winzig/versteckt, Grund)
    links: Vec<(String, String)>,                // (href, text)
    in_a: Option<(String, String)>,
    in_style: bool,
}

struct Sink(RefCell<Collected>);

fn attr<'a>(t: &'a Tag, name: &str) -> Option<&'a str> {
    t.attrs.iter().find(|a| &*a.name.local == name).map(|a| &*a.value)
}

fn css_urls(css: &str) -> Vec<String> {
    let lower = css.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut rest = 0;
    while let Some(pos) = lower[rest..].find("url(") {
        let start = rest + pos + 4;
        let Some(end) = lower[start..].find(')') else { break };
        let v = css[start..start + end].trim().trim_matches(|c| c == '"' || c == '\'').to_string();
        if v.starts_with("http://") || v.starts_with("https://") || v.starts_with("//") {
            out.push(v);
        }
        rest = start + end;
    }
    out
}

fn px(v: Option<&str>) -> Option<u32> {
    v.and_then(|s| s.trim().trim_end_matches("px").trim().parse::<f32>().ok()).map(|f| f as u32)
}

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut st = self.0.borrow_mut();
        match token {
            Token::TagToken(t) => {
                let name = &*t.name;
                match (t.kind, name) {
                    (TagKind::StartTag, "img") => {
                        if let Some(src) = attr(&t, "src") {
                            let style = attr(&t, "style").unwrap_or("").to_ascii_lowercase().replace(' ', "");
                            let tiny = matches!((px(attr(&t, "width")), px(attr(&t, "height"))), (Some(w), Some(h)) if w <= 2 && h <= 2)
                                || style.contains("width:1px")
                                || style.contains("height:1px")
                                || style.contains("width:0")
                                || style.contains("height:0");
                            let hidden = style.contains("display:none") || style.contains("visibility:hidden");
                            let reason = if tiny {
                                Some("Winziges Bild (1×1)".to_string())
                            } else if hidden {
                                Some("Verstecktes Bild".to_string())
                            } else {
                                None
                            };
                            st.images.push((src.to_string(), tiny || hidden, reason));
                        }
                        if let Some(style) = attr(&t, "style") {
                            for u in css_urls(style) {
                                st.images.push((u, false, None));
                            }
                        }
                    }
                    (TagKind::StartTag, "a") => {
                        if let Some(href) = attr(&t, "href") {
                            st.in_a = Some((href.to_string(), String::new()));
                        }
                    }
                    (TagKind::EndTag, "a") => {
                        if let Some((href, text)) = st.in_a.take() {
                            st.links.push((href, text));
                        }
                    }
                    (TagKind::StartTag, "style") => st.in_style = true,
                    (TagKind::EndTag, "style") => st.in_style = false,
                    (TagKind::StartTag, _) => {
                        let mut urls = Vec::new();
                        if let Some(style) = attr(&t, "style") {
                            urls.extend(css_urls(style));
                        }
                        if let Some(bg) = attr(&t, "background") {
                            if bg.starts_with("http") || bg.starts_with("//") {
                                urls.push(bg.to_string());
                            }
                        }
                        for u in urls {
                            st.images.push((u, false, None));
                        }
                    }
                    _ => {}
                }
            }
            Token::CharacterTokens(s) => {
                if st.in_style {
                    for u in css_urls(&s) {
                        st.images.push((u, false, None));
                    }
                } else if let Some((_, text)) = st.in_a.as_mut() {
                    if text.len() < 300 {
                        text.push_str(&s);
                    }
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn collect(html: &str) -> Collected {
    let tok = Tokenizer::new(Sink(RefCell::new(Collected::default())), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(html));
    let _ = tok.feed(&input);
    tok.end();
    tok.sink.0.take()
}

/// Registrierbare Domain grob bestimmen (letzte zwei Labels, bei co.uk & Co. drei).
fn site(host: &str) -> String {
    crate::dav::site_of(host)
}

const SHORTENERS: &[&str] = &["bit.ly", "tinyurl.com", "t.co", "goo.gl", "ow.ly", "is.gd", "buff.ly", "rebrand.ly", "cutt.ly", "shorturl.at", "rb.gy", "t.ly"];
const TRACKING_PARAMS: &[&str] = &["fbclid", "gclid", "dclid", "yclid", "msclkid", "mc_cid", "mc_eid", "_hsenc", "_hsmi", "mkt_tok", "igshid", "oly_enc_id", "vero_id"];
/// Bekannte Versanddienste mit Öffnungszählung (Bestandteile des Hostnamens)
const TRACKER_HOSTS: &[&str] = &["list-manage.com", "mailchimp", "sendgrid.net", "mandrillapp", "sparkpost", "mailgun", "exacttarget", "rs6.net", "hubspot", "hs-analytics", "mailjet", "sendinblue", "brevo", "klaviyo", "cmail", "createsend", "awstrack.me", "pstmrk.it", "mixpanel", "doubleclick", "google-analytics", "emltrk", "mailtrack", "getnotify", "yesware", "bananatag", "streak.com", "mailstat", "newsletter2go", "cleverreach", "rapidmail", "mailerlite"];
const TRACKER_PATHS: &[&str] = &["/open", "open.php", "open.aspx", "/track", "tracking", "pixel", "beacon", "/o.gif", "/wf/open", "openrate", "/e/o/"];

fn parse_url(u: &str) -> Option<Url> {
    let u = u.trim();
    if u.starts_with("//") {
        Url::parse(&format!("https:{u}")).ok()
    } else {
        Url::parse(u).ok()
    }
}

fn host_counts(hosts: impl Iterator<Item = String>) -> Vec<HostCount> {
    let mut m: BTreeMap<String, usize> = BTreeMap::new();
    for h in hosts {
        *m.entry(h).or_default() += 1;
    }
    let mut v: Vec<HostCount> = m.into_iter().map(|(host, count)| HostCount { host, count }).collect();
    v.sort_by(|a, b| b.count.cmp(&a.count).then(a.host.cmp(&b.host)));
    v
}

/// Angezeigter Text wirkt wie eine Adresse? Liefert den Host.
fn text_host(text: &str) -> Option<String> {
    let t = text.trim().trim_end_matches('/');
    if t.is_empty() || t.contains(char::is_whitespace) || !t.contains('.') {
        return None;
    }
    let candidate = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    let u = Url::parse(&candidate).ok()?;
    let h = u.host_str()?.to_lowercase();
    // Mindestens ein Punkt und eine plausible Endung, sonst ist es eher Fließtext („z.B.“)
    let tld = h.rsplit('.').next()?;
    (tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())).then_some(h)
}

fn link_issues(href: &str, text: &str) -> Option<(LinkIssue, bool)> {
    let u = parse_url(href)?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return None;
    }
    let host = u.host_str()?.to_lowercase();
    let mut reasons = Vec::new();
    if let Some(shown) = text_host(text) {
        if site(&shown) != site(&host) {
            reasons.push(format!("Angezeigt wird „{shown}“, der Link führt aber zu „{host}“"));
        }
    }
    if matches!(u.host(), Some(Host::Ipv4(_)) | Some(Host::Ipv6(_))) {
        reasons.push("Ziel ist eine IP-Adresse statt eines Namens".into());
    }
    if host.split('.').any(|l| l.starts_with("xn--")) {
        reasons.push("Internationalisierte Domain (Punycode) – Verwechslungsgefahr mit ähnlich aussehenden Namen".into());
    }
    if !u.username().is_empty() {
        reasons.push("Adresse enthält einen Benutzernamen vor dem Host (beliebter Trick)".into());
    }
    if SHORTENERS.iter().any(|s| host == *s || host.ends_with(&format!(".{s}"))) {
        reasons.push("Kurzlink – das eigentliche Ziel ist nicht erkennbar".into());
    }
    if u.scheme() == "http" {
        reasons.push("Unverschlüsselte Verbindung (http)".into());
    }
    let tracking = u.query_pairs().any(|(k, _)| {
        let k = k.to_ascii_lowercase();
        k.starts_with("utm_") || TRACKING_PARAMS.contains(&k.as_str())
    });
    let shown: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    Some((LinkIssue { text: shown, target: host, reasons }, tracking))
}

fn auth_results(headers: &[(String, String)]) -> (Vec<AuthCheck>, Option<String>) {
    // Oberste Kopfzeile = vom eigenen (zuletzt empfangenden) Server eingetragen
    let Some((_, v)) = headers.iter().find(|(k, _)| k == "authentication-results") else {
        return (vec![], None);
    };
    let mut parts = v.split(';');
    let server = parts.next().map(|s| s.trim().chars().take(100).collect::<String>()).filter(|s| !s.is_empty());
    let mut out: Vec<AuthCheck> = Vec::new();
    for p in parts {
        let p = p.trim();
        if let Some((method, rest)) = p.split_once('=') {
            let method = method.trim().to_ascii_lowercase();
            if !["spf", "dkim", "dmarc", "arc"].contains(&method.as_str()) || out.iter().any(|a| a.method == method) {
                continue;
            }
            let result: String = rest.split_whitespace().next().unwrap_or("").chars().take(20).collect::<String>().to_ascii_lowercase();
            out.push(AuthCheck { method, result });
        }
    }
    (out, server)
}

const RISKY_EXT: &[&str] = &["exe", "scr", "com", "pif", "bat", "cmd", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "msi", "msp", "lnk", "ps1", "jar", "reg", "cpl", "dll", "iso", "img", "vhd", "vhdx", "appx", "msix", "chm", "url", "scf"];
const MACRO_EXT: &[&str] = &["docm", "xlsm", "pptm", "dotm", "xltm", "xlam", "ppam"];

fn risky(filename: &str) -> Option<String> {
    let lower = filename.to_ascii_lowercase();
    let parts: Vec<&str> = lower.rsplit('.').collect();
    let ext = *parts.first()?;
    if parts.len() < 2 {
        return None;
    }
    if RISKY_EXT.contains(&ext) {
        if parts.len() >= 3 && ["pdf", "doc", "docx", "jpg", "png", "txt", "xls", "xlsx", "zip"].contains(&parts[1]) {
            return Some(format!("Doppelte Endung – sieht aus wie .{}, ist aber .{ext}", parts[1]));
        }
        return Some(format!("Ausführbarer Dateityp (.{ext})"));
    }
    if MACRO_EXT.contains(&ext) {
        return Some(format!("Office-Datei mit Makros (.{ext})"));
    }
    if ext == "html" || ext == "htm" || ext == "svg" {
        return Some(format!("Webseite als Anhang (.{ext}) – häufig für gefälschte Anmeldeseiten genutzt"));
    }
    None
}

pub fn analyze(raw: &[u8]) -> PrivacyReport {
    let body = mime::parse_body(raw);
    let headers = mime::raw_headers(raw);
    let mut r = PrivacyReport { has_html: body.html.is_some(), ..Default::default() };

    if let Some(html) = body.html.as_deref() {
        let c = collect(html);
        let mut img_hosts = Vec::new();
        for (src, hidden, reason) in &c.images {
            let Some(u) = parse_url(src) else { continue };
            if u.scheme() != "http" && u.scheme() != "https" {
                continue; // data:, cid: sind eingebettet
            }
            let host = u.host_str().unwrap_or("").to_lowercase();
            r.remote_images += 1;
            img_hosts.push(host.clone());
            let path = u.path().to_ascii_lowercase();
            let known = TRACKER_HOSTS.iter().any(|t| host.contains(t));
            let path_hit = TRACKER_PATHS.iter().any(|p| path.contains(p));
            let why = if *hidden {
                reason.clone()
            } else if known && path_hit {
                Some("Adresse eines Versanddienstes mit Öffnungszählung".into())
            } else if path_hit && (path.ends_with(".gif") || u.query().is_some()) {
                Some("Adresse sieht nach Öffnungszählung aus".into())
            } else {
                None
            };
            if let Some(reason) = why {
                if !r.trackers.iter().any(|t| t.host == host && t.reason == reason) {
                    r.trackers.push(TrackerHit { host, reason });
                }
            }
        }
        r.image_hosts = host_counts(img_hosts.into_iter());

        let mut hosts = Vec::new();
        for (href, text) in &c.links {
            if let Some((issue, tracking)) = link_issues(href, text) {
                r.links += 1;
                hosts.push(issue.target.clone());
                if tracking {
                    r.tracking_param_links += 1;
                }
                if !issue.reasons.is_empty() && r.suspicious_links.len() < 50 {
                    r.suspicious_links.push(issue);
                }
            }
        }
        r.link_hosts = host_counts(hosts.into_iter());
    }

    let (auth, server) = auth_results(&headers);
    r.auth = auth;
    r.auth_server = server;

    if let Some(m) = mime::parse(raw) {
        let from = mime::addresses(m.from()).into_iter().next().map(|a| a.address.to_lowercase()).unwrap_or_default();
        let reply = mime::addresses(m.reply_to()).into_iter().next().map(|a| a.address.to_lowercase());
        if let (Some(reply), Some((_, fd))) = (reply, from.rsplit_once('@')) {
            if let Some((_, rd)) = reply.rsplit_once('@') {
                if site(rd) != site(fd) {
                    r.reply_to_differs = Some(reply.clone());
                }
            }
        }
    }
    r.risky_attachments = body
        .attachments
        .iter()
        .filter_map(|a| risky(&a.filename).map(|reason| RiskyAttachment { filename: a.filename.clone(), reason }))
        .collect();
    r.newsletter = headers.iter().any(|(k, _)| k == "list-unsubscribe" || k == "list-id");
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_trackers_links_and_risks() {
        let raw = concat!(
            "From: Shop <news@shop.example>\r\n",
            "Reply-To: support@other.example\r\n",
            "Authentication-Results: mx.example.com; spf=pass smtp.mailfrom=shop.example; dkim=fail header.d=shop.example; dmarc=pass\r\n",
            "Authentication-Results: older.example; spf=fail\r\n",
            "List-Unsubscribe: <https://shop.example/u>\r\n",
            "Content-Type: multipart/mixed; boundary=b\r\n\r\n",
            "--b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n",
            "<p><img src=\"https://cdn.shop.example/logo.png\" width=\"200\">",
            "<img src=\"https://t.sendgrid.net/wf/open?u=1\" width=\"1\" height=\"1\">",
            "<div style=\"background:url('https://img.shop.example/bg.jpg')\"></div>",
            "<a href=\"https://evil.example/login\">www.mybank.example</a>",
            "<a href=\"http://192.168.1.4/x\">hier</a>",
            "<a href=\"https://shop.example/a?utm_source=nl\">Angebot</a>",
            "<a href=\"https://bit.ly/abc\">Mehr</a></p>\r\n",
            "--b\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"rechnung.pdf.exe\"\r\n\r\nMZ\r\n",
            "--b--\r\n"
        );
        let r = analyze(raw.as_bytes());
        assert!(r.has_html);
        assert_eq!(r.remote_images, 3);
        assert_eq!(r.trackers.len(), 1);
        assert_eq!(r.trackers[0].host, "t.sendgrid.net");
        assert_eq!(r.links, 4);
        assert_eq!(r.tracking_param_links, 1);
        assert_eq!(r.suspicious_links.len(), 3);
        assert!(r.suspicious_links[0].reasons[0].contains("www.mybank.example"));
        assert_eq!(r.auth.len(), 3);
        assert_eq!(r.auth[1].method, "dkim");
        assert_eq!(r.auth[1].result, "fail");
        assert_eq!(r.auth_server.as_deref(), Some("mx.example.com"));
        assert_eq!(r.reply_to_differs.as_deref(), Some("support@other.example"));
        assert_eq!(r.risky_attachments.len(), 1);
        assert!(r.risky_attachments[0].reason.contains("Doppelte Endung"));
        assert!(r.newsletter);
    }

    #[test]
    fn plain_text_has_no_findings() {
        let r = analyze(b"From: a@example.com\r\nSubject: x\r\n\r\nHallo z.B. heute");
        assert!(!r.has_html);
        assert_eq!(r.remote_images + r.links, 0);
        assert!(risky("bericht.docx").is_none());
        assert!(risky("tabelle.xlsm").is_some());
    }
}
