//! Auswertung von RFC-5322/MIME-Nachrichten mit `mail-parser`.

use std::collections::HashMap;

use base64::Engine;
use mail_parser::{Address, HeaderValue, Message, MessageParser, MessagePart, MimeHeaders, PartType};
use serde::Serialize;

use crate::db::EmailAddr;
use crate::util::make_preview;

pub fn parse(raw: &[u8]) -> Option<Message<'_>> {
    MessageParser::default().parse(raw)
}

pub fn addresses(a: Option<&Address<'_>>) -> Vec<EmailAddr> {
    let mut out = Vec::new();
    let Some(a) = a else { return out };
    let mut push = |name: Option<&str>, addr: Option<&str>| {
        let address = addr.unwrap_or("").trim().to_string();
        let name = name.unwrap_or("").trim().to_string();
        if !address.is_empty() || !name.is_empty() {
            out.push(EmailAddr { name, address });
        }
    };
    match a {
        Address::List(list) => {
            for x in list {
                push(x.name.as_deref(), x.address.as_deref());
            }
        }
        Address::Group(groups) => {
            for g in groups {
                for x in &g.addresses {
                    push(x.name.as_deref(), x.address.as_deref());
                }
            }
        }
    }
    out
}

fn header_ids(v: &HeaderValue<'_>) -> Vec<String> {
    match v {
        HeaderValue::Text(t) => vec![t.to_string()],
        HeaderValue::TextList(l) => l.iter().map(|s| s.to_string()).collect(),
        _ => Vec::new(),
    }
}

fn angle(id: &str) -> String {
    let t = id.trim();
    if t.starts_with('<') {
        t.to_string()
    } else {
        format!("<{t}>")
    }
}

/// Kopfdaten einer Nachricht, wie sie für die Nachrichtenliste gebraucht werden.
pub struct HeaderInfo {
    pub from: EmailAddr,
    pub to: Vec<EmailAddr>,
    pub cc: Vec<EmailAddr>,
    pub subject: String,
    pub date: Option<i64>,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub multipart_mixed: bool,
}

pub fn parse_headers(header_bytes: &[u8]) -> HeaderInfo {
    let multipart_mixed = header_says_multipart_mixed(header_bytes);
    match parse(header_bytes) {
        Some(m) => {
            let from = addresses(m.from()).into_iter().next().unwrap_or(EmailAddr {
                name: String::new(),
                address: String::new(),
            });
            let refs = header_ids(m.references());
            HeaderInfo {
                from,
                to: addresses(m.to()),
                cc: addresses(m.cc()),
                subject: m.subject().unwrap_or("").trim().to_string(),
                date: m.date().map(|d| d.to_timestamp()),
                message_id: m.message_id().map(angle),
                in_reply_to: header_ids(m.in_reply_to()).first().map(|s| angle(s)),
                references: if refs.is_empty() {
                    None
                } else {
                    Some(refs.iter().map(|s| angle(s)).collect::<Vec<_>>().join(" "))
                },
                multipart_mixed,
            }
        }
        None => HeaderInfo {
            from: EmailAddr { name: String::new(), address: String::new() },
            to: vec![],
            cc: vec![],
            subject: String::new(),
            date: None,
            message_id: None,
            in_reply_to: None,
            references: None,
            multipart_mixed,
        },
    }
}

fn header_says_multipart_mixed(header_bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(header_bytes).to_ascii_lowercase();
    // Fortsetzungszeilen zusammenführen, dann Content-Type prüfen.
    let unfolded = text.replace("\r\n ", " ").replace("\r\n\t", " ").replace("\n ", " ").replace("\n\t", " ");
    unfolded
        .lines()
        .any(|l| l.starts_with("content-type:") && l.contains("multipart/mixed"))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInfo {
    pub index: usize,
    pub filename: String,
    pub mime_type: String,
    pub size: usize,
}

pub struct BodyInfo {
    pub text: Option<String>,
    pub html: Option<String>,
    pub attachments: Vec<AttachmentInfo>,
    /// Content-ID → data:-URI für eingebettete Bilder (z. B. Logos in Newslettern)
    pub inline_images: HashMap<String, String>,
}

fn mime_of(part: &MessagePart<'_>) -> String {
    part.content_type()
        .map(|ct| match ct.subtype() {
            Some(sub) => format!("{}/{}", ct.ctype(), sub),
            None => ct.ctype().to_string(),
        })
        .unwrap_or_else(|| "application/octet-stream".into())
        .to_ascii_lowercase()
}

fn attachment_display_name(part: &MessagePart<'_>, index: usize) -> String {
    if let Some(n) = part.attachment_name() {
        return n.to_string();
    }
    if matches!(part.body, PartType::Message(_)) {
        return "Weitergeleitete Nachricht.eml".into();
    }
    format!("Anhang {}", index + 1)
}

const MAX_INLINE_IMAGE: usize = 2 * 1024 * 1024;

pub fn parse_body(raw: &[u8]) -> BodyInfo {
    let Some(m) = parse(raw) else {
        return BodyInfo {
            text: Some(String::from_utf8_lossy(raw).to_string()),
            html: None,
            attachments: vec![],
            inline_images: HashMap::new(),
        };
    };

    let html = m.html_part(0).and_then(|p| match &p.body {
        PartType::Html(h) => Some(h.to_string()),
        _ => None,
    });
    let text = m.body_text(0).map(|t| t.to_string());

    let mut attachments = Vec::new();
    let mut inline_images = HashMap::new();
    for (index, part) in m.attachments().enumerate() {
        let mime = mime_of(part);
        let content_id = part.content_id().map(|c| c.trim_matches(|ch| ch == '<' || ch == '>').to_string());
        let is_inline = part.content_disposition().map(|d| d.is_inline()).unwrap_or(false);
        let contents = part.contents();

        if let Some(cid) = content_id {
            if mime.starts_with("image/") && contents.len() <= MAX_INLINE_IMAGE {
                let data = base64::engine::general_purpose::STANDARD.encode(contents);
                inline_images.insert(cid, format!("data:{mime};base64,{data}"));
                if is_inline {
                    continue; // eingebettetes Bild, kein eigenständiger Anhang
                }
            }
        }
        attachments.push(AttachmentInfo {
            index,
            filename: attachment_display_name(part, index),
            mime_type: mime,
            size: contents.len(),
        });
    }

    BodyInfo { text, html, attachments, inline_images }
}

/// Liefert Name und Inhalt eines Anhangs anhand seines Index in `attachments()`.
pub fn attachment_bytes(raw: &[u8], index: usize) -> Option<(String, Vec<u8>)> {
    let m = parse(raw)?;
    let part = m.attachments().nth(index)?;
    Some((attachment_display_name(part, index), part.contents().to_vec()))
}

/// Volltext und Vorschau für Suche und Nachrichtenliste.
pub fn text_and_preview(raw: &[u8]) -> (String, String, bool) {
    let body = parse_body(raw);
    let text = body
        .text
        .clone()
        .or_else(|| body.html.as_deref().map(html_to_rough_text))
        .unwrap_or_default();
    let preview = make_preview(&text, 220);
    (text, preview, !body.attachments.is_empty())
}

fn html_to_rough_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "From: \"Anna Beispiel\" <anna@example.org>\r\n\
To: bob@example.org, \"Carl\" <carl@example.org>\r\n\
Subject: =?UTF-8?Q?Gr=C3=BC=C3=9Fe?=\r\n\
Date: Tue, 1 Dec 2026 10:00:00 +0100\r\n\
Message-ID: <abc@example.org>\r\n\
Content-Type: multipart/mixed; boundary=\"b1\"\r\n\
\r\n\
--b1\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Hallo Bob,\r\nwie geht es?\r\n\
--b1\r\n\
Content-Type: application/pdf\r\n\
Content-Disposition: attachment; filename=\"rechnung.pdf\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
JVBERi0xLjQK\r\n\
--b1--\r\n";

    #[test]
    fn parses_headers_and_body() {
        let h = parse_headers(SAMPLE.as_bytes());
        assert_eq!(h.from.address, "anna@example.org");
        assert_eq!(h.from.name, "Anna Beispiel");
        assert_eq!(h.subject, "Grüße");
        assert_eq!(h.to.len(), 2);
        assert_eq!(h.message_id.as_deref(), Some("<abc@example.org>"));
        assert!(h.multipart_mixed);

        let b = parse_body(SAMPLE.as_bytes());
        assert!(b.text.unwrap().contains("wie geht es"));
        assert_eq!(b.attachments.len(), 1);
        assert_eq!(b.attachments[0].filename, "rechnung.pdf");
        let (name, bytes) = attachment_bytes(SAMPLE.as_bytes(), 0).unwrap();
        assert_eq!(name, "rechnung.pdf");
        assert!(bytes.starts_with(b"%PDF"));
    }
}
