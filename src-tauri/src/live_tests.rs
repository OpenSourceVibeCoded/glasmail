//! Netzwerk-Tests gegen die echten Server der Anbieter. Sie prüfen TLS, STARTTLS,
//! Begrüßung und die Einordnung abgelehnter Anmeldungen – mit einer bewusst
//! ungültigen Adresse (example.com), es wird also kein echtes Konto berührt.
//! Ausführen mit: `cargo test -- --ignored`

use crate::error::AppError;
use crate::imap::{self, ImapAuth};
use crate::providers::by_id;
use crate::smtp::{self, SmtpAuth};

const USER: &str = "glasmail-tls-probe@example.com";
const PASS: &str = "invalid-password";

fn assert_auth_rejected(r: Result<(), AppError>, what: &str) {
    match r {
        Err(AppError::Auth(_)) => {}
        other => panic!("{what}: erwartet Anmeldefehler, erhalten: {other:?}"),
    }
}

async fn imap_probe(provider: &str) {
    let p = by_id(provider).unwrap();
    let auth = ImapAuth::Password { user: USER.into(), password: PASS.into() };
    let r = imap::connect(&p.imap, &auth).await.map(|_| ());
    assert_auth_rejected(r, &format!("IMAP {provider}"));
}

async fn smtp_probe(provider: &str) {
    let p = by_id(provider).unwrap();
    let t = smtp::transport(&p.smtp, SmtpAuth::Password { user: USER.into(), password: PASS.into() }).unwrap();
    assert_auth_rejected(smtp::test(&t).await, &format!("SMTP {provider}"));
}

#[tokio::test]
#[ignore]
async fn gmail_rejects_invalid_login() {
    imap_probe("gmail").await;
    smtp_probe("gmail").await; // implizites TLS (465)
}

#[tokio::test]
#[ignore]
async fn gmx_rejects_invalid_login() {
    imap_probe("gmx").await;
    smtp_probe("gmx").await; // STARTTLS (587)
}

#[tokio::test]
#[ignore]
async fn icloud_rejects_invalid_login() {
    imap_probe("icloud").await;
    smtp_probe("icloud").await; // STARTTLS (587)
}
