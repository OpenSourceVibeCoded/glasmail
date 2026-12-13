//! Eingehendes HTML ist nicht vertrauenswürdig. Es wird mit `ammonia` (html5ever-basiert)
//! auf eine Positivliste reduziert: keine Skripte, keine Formulare, keine Event-Handler,
//! keine iframes/objects. Externe Bilder werden standardmäßig entfernt.
//!
//! Zusätzlich wird das Ergebnis im Frontend in einem iframe mit `sandbox` ohne
//! `allow-scripts` und mit einer restriktiven Content-Security-Policy angezeigt.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ammonia::Builder;

pub struct SanitizedHtml {
    pub document: String,
    pub blocked_remote: bool,
}

fn is_remote(v: &str) -> bool {
    let l = v.trim_start().to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("//")
}

pub fn sanitize_email_html(raw: &str, inline_images: &HashMap<String, String>, allow_remote: bool) -> SanitizedHtml {
    let blocked = Arc::new(AtomicBool::new(false));
    let blocked_cb = blocked.clone();
    let cids = inline_images.clone();

    let mut b = Builder::default();
    b.add_tags(&["style", "font", "center", "big", "small"]);
    b.clean_content_tags(HashSet::from(["script"]));
    b.add_generic_attributes(&[
        "style", "class", "align", "valign", "width", "height", "bgcolor", "color", "border",
        "cellpadding", "cellspacing", "dir", "background",
    ]);
    b.add_tag_attributes("font", &["face", "size", "color"]);
    b.add_url_schemes(&["data", "cid"]);
    b.link_rel(Some("noopener noreferrer"));
    b.attribute_filter(move |element, attribute, value| -> Option<Cow<'_, str>> {
        match (element, attribute) {
            ("img", "src") | (_, "background") => {
                let v = value.trim();
                let lower = v.to_ascii_lowercase();
                if lower.starts_with("data:image/") {
                    Some(Cow::Borrowed(value))
                } else if let Some(cid) = lower.strip_prefix("cid:").map(|_| &v[4..]) {
                    cids.get(cid.trim_matches(|c| c == '<' || c == '>'))
                        .map(|d| Cow::Owned(d.clone()))
                } else if is_remote(v) {
                    if allow_remote {
                        Some(Cow::Borrowed(value))
                    } else {
                        blocked_cb.store(true, Ordering::Relaxed);
                        None
                    }
                } else {
                    None
                }
            }
            ("a", "href") => {
                let lower = value.trim().to_ascii_lowercase();
                if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
                    Some(Cow::Borrowed(value))
                } else {
                    None
                }
            }
            (_, "style") => {
                if !allow_remote && value.to_ascii_lowercase().contains("url(") {
                    blocked_cb.store(true, Ordering::Relaxed);
                }
                Some(Cow::Borrowed(value))
            }
            _ => Some(Cow::Borrowed(value)),
        }
    });

    let body = b.clean(raw).to_string();
    if !allow_remote && body.to_ascii_lowercase().contains("url(http") {
        blocked.store(true, Ordering::Relaxed);
    }
    SanitizedHtml {
        document: wrap_document(&body, allow_remote),
        blocked_remote: blocked.load(Ordering::Relaxed),
    }
}

/// Bettet den bereinigten Inhalt in ein Dokument mit eigener, restriktiver CSP ein.
/// Selbst wenn ein Filter versagt, verhindert die CSP Skripte und (ohne Freigabe) externe Ressourcen.
fn wrap_document(body: &str, allow_remote: bool) -> String {
    let img_src = if allow_remote { "data: https: http:" } else { "data:" };
    format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src {img_src}; style-src 'unsafe-inline'; font-src data:; form-action 'none'; base-uri 'none'"><meta name="referrer" content="no-referrer"><style>html,body{{margin:0;padding:0}}body{{padding:20px 24px;font-family:"Segoe UI Variable Text","Segoe UI",system-ui,sans-serif;font-size:14px;line-height:1.55;color:#1c1c1e;background:#ffffff;overflow-wrap:anywhere}}img{{max-width:100%;height:auto}}table{{max-width:100%}}blockquote{{margin:0 0 0 .6em;padding-left:.8em;border-left:3px solid #c7c7cc;color:#4a4a50}}pre{{white-space:pre-wrap}}a{{color:#0a64d6}}</style></head><body>{body}</body></html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_scripts_and_handlers() {
        let s = sanitize_email_html(
            r#"<p onclick="evil()">Hi</p><script>alert(1)</script><iframe src="x"></iframe><form><input></form><a href="javascript:alert(1)">x</a>"#,
            &HashMap::new(),
            false,
        );
        let d = s.document.to_lowercase();
        assert!(!d.contains("<script"));
        assert!(!d.contains("onclick"));
        assert!(!d.contains("<iframe"));
        assert!(!d.contains("<form"));
        assert!(!d.contains("javascript:"));
        assert!(d.contains("hi"));
    }

    #[test]
    fn blocks_remote_images_by_default() {
        let html = r#"<img src="https://tracker.example/p.gif"><p>x</p>"#;
        let s = sanitize_email_html(html, &HashMap::new(), false);
        assert!(s.blocked_remote);
        assert!(!s.document.contains("tracker.example"));
        let allowed = sanitize_email_html(html, &HashMap::new(), true);
        assert!(allowed.document.contains("tracker.example"));
    }

    #[test]
    fn resolves_cid_images() {
        let mut map = HashMap::new();
        map.insert("logo@x".to_string(), "data:image/png;base64,AAAA".to_string());
        let s = sanitize_email_html(r#"<img src="cid:logo@x">"#, &map, false);
        assert!(s.document.contains("data:image/png;base64,AAAA"));
        assert!(!s.blocked_remote);
    }
}
