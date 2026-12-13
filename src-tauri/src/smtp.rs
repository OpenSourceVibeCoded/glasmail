//! SMTP-Submission mit `lettre` (tokio + native-tls). Implizites TLS (465) oder
//! verpflichtendes STARTTLS (587); unverschlüsselte Übertragung wird nicht angeboten.

use std::time::Duration;

use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::error::{clean_server_text, AppError, AppResult};
use crate::providers::{Security, ServerConfig};

pub enum SmtpAuth {
    Password { user: String, password: String },
    XOAuth2 { user: String, access_token: String },
}

pub fn map_smtp_err(e: lettre::transport::smtp::Error) -> AppError {
    let text = clean_server_text(&e.to_string());
    if e.is_timeout() {
        return AppError::Timeout("Der Mailserver (SMTP) antwortet nicht.".into());
    }
    if e.is_tls() {
        return AppError::Tls(text);
    }
    let lower = text.to_lowercase();
    if lower.contains("535") || lower.contains("534") || lower.contains("530") || lower.contains("authentication") {
        return AppError::Auth(format!("Der Postausgangsserver hat die Anmeldung abgelehnt ({text})."));
    }
    if e.is_permanent() || e.is_transient() {
        return AppError::Protocol(text);
    }
    AppError::Network(text)
}

pub fn transport(server: &ServerConfig, auth: SmtpAuth) -> AppResult<AsyncSmtpTransport<Tokio1Executor>> {
    let builder = match server.security {
        Security::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&server.host),
        Security::Starttls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&server.host),
    }
    .map_err(|e| AppError::Tls(clean_server_text(&e.to_string())))?;

    let (creds, mechanisms) = match auth {
        SmtpAuth::Password { user, password } => {
            (Credentials::new(user, password), vec![Mechanism::Plain, Mechanism::Login])
        }
        SmtpAuth::XOAuth2 { user, access_token } => (Credentials::new(user, access_token), vec![Mechanism::Xoauth2]),
    };

    Ok(builder
        .port(server.port)
        .credentials(creds)
        .authentication(mechanisms)
        .timeout(Some(Duration::from_secs(30)))
        .build())
}

/// Baut eine Verbindung inkl. TLS und Anmeldung auf und meldet sich wieder ab.
pub async fn test(t: &AsyncSmtpTransport<Tokio1Executor>) -> AppResult<()> {
    match t.test_connection().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(AppError::Network("Der Postausgangsserver ist nicht erreichbar.".into())),
        // Beim Verbindungstest wird nur angemeldet; eine dauerhafte Ablehnung betrifft daher
        // Konto oder Zugangsdaten (iCloud antwortet z. B. mit 550 statt 535).
        Err(e) if e.is_permanent() => Err(AppError::Auth(format!(
            "Der Postausgangsserver hat die Anmeldung abgelehnt ({}).",
            clean_server_text(&e.to_string())
        ))),
        Err(e) => Err(map_smtp_err(e)),
    }
}

pub async fn send(t: &AsyncSmtpTransport<Tokio1Executor>, msg: Message) -> AppResult<()> {
    t.send(msg).await.map(|_| ()).map_err(map_smtp_err)
}

pub struct OutgoingAttachment {
    pub filename: String,
    pub content_type: String,
    pub data: Vec<u8>,
}

pub struct Outgoing {
    pub from: Mailbox,
    pub to: Vec<Mailbox>,
    pub cc: Vec<Mailbox>,
    pub bcc: Vec<Mailbox>,
    pub subject: String,
    pub body: String,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub attachments: Vec<OutgoingAttachment>,
}

/// Erzeugt die MIME-Nachricht. Bcc wird von lettre nur für den Umschlag verwendet
/// und nicht in die Kopfzeilen geschrieben.
pub fn build_message(o: Outgoing) -> AppResult<Message> {
    let mut b = Message::builder()
        .from(o.from)
        .subject(o.subject)
        .message_id(None)
        .user_agent(format!("Glasmail {}", env!("CARGO_PKG_VERSION")));
    for m in o.to {
        b = b.to(m);
    }
    for m in o.cc {
        b = b.cc(m);
    }
    for m in o.bcc {
        b = b.bcc(m);
    }
    if let Some(r) = o.in_reply_to {
        b = b.in_reply_to(r);
    }
    if let Some(r) = o.references {
        b = b.references(r);
    }

    let result = if o.attachments.is_empty() {
        b.singlepart(SinglePart::plain(o.body))
    } else {
        let mut mp = MultiPart::mixed().singlepart(SinglePart::plain(o.body));
        for a in o.attachments {
            let ct = ContentType::parse(&a.content_type)
                .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("gültiger MIME-Typ"));
            mp = mp.singlepart(Attachment::new(a.filename).body(a.data, ct));
        }
        b.multipart(mp)
    };
    result.map_err(|e| AppError::Validation(format!("Die Nachricht konnte nicht erstellt werden: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_message_without_bcc_header() {
        let msg = build_message(Outgoing {
            from: "Anna <anna@example.org>".parse().unwrap(),
            to: vec!["bob@example.org".parse().unwrap()],
            cc: vec![],
            bcc: vec!["secret@example.org".parse().unwrap()],
            subject: "Test".into(),
            body: "Hallo".into(),
            in_reply_to: Some("<a@b>".into()),
            references: Some("<a@b>".into()),
            attachments: vec![OutgoingAttachment {
                filename: "a.txt".into(),
                content_type: "text/plain".into(),
                data: b"x".to_vec(),
            }],
        })
        .unwrap();
        let raw = String::from_utf8(msg.formatted()).unwrap();
        assert!(!raw.to_lowercase().contains("secret@example.org"));
        assert!(raw.contains("In-Reply-To: <a@b>"));
        assert!(msg.envelope().to().iter().any(|a| a.to_string() == "secret@example.org"));
    }
}
