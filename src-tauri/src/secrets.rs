//! Geheimnisse (Passwörter, OAuth-Refresh-Tokens, OAuth-Client-Secret) werden
//! ausschließlich in der Windows-Anmeldeinformationsverwaltung (Credential Manager)
//! über das `keyring`-Crate mit dem Backend `windows-native` gespeichert.
//! Sie landen nie in SQLite, Konfigurationsdateien, Logs oder im Frontend.

use keyring::Entry;

use crate::error::AppResult;

const SERVICE: &str = "Glasmail";

fn entry(name: &str) -> AppResult<Entry> {
    Ok(Entry::new(SERVICE, name)?)
}

fn password_key(account_id: i64) -> String {
    format!("account-{account_id}-password")
}

fn refresh_key(account_id: i64) -> String {
    format!("account-{account_id}-oauth-refresh")
}

const GOOGLE_CLIENT_SECRET_KEY: &str = "google-oauth-client-secret";

pub fn store_password(account_id: i64, password: &str) -> AppResult<()> {
    entry(&password_key(account_id))?.set_password(password)?;
    Ok(())
}

pub fn get_password(account_id: i64) -> AppResult<String> {
    Ok(entry(&password_key(account_id))?.get_password()?)
}

pub fn store_refresh_token(account_id: i64, token: &str) -> AppResult<()> {
    entry(&refresh_key(account_id))?.set_password(token)?;
    Ok(())
}

pub fn get_refresh_token(account_id: i64) -> AppResult<String> {
    Ok(entry(&refresh_key(account_id))?.get_password()?)
}

pub fn store_google_client_secret(secret: &str) -> AppResult<()> {
    entry(GOOGLE_CLIENT_SECRET_KEY)?.set_password(secret)?;
    Ok(())
}

pub fn get_google_client_secret() -> Option<String> {
    entry(GOOGLE_CLIENT_SECRET_KEY).ok()?.get_password().ok()
}

pub fn delete_google_client_secret() {
    if let Ok(e) = entry(GOOGLE_CLIENT_SECRET_KEY) {
        let _ = e.delete_credential();
    }
}

/// Entfernt alle Geheimnisse eines Kontos. Fehlende Einträge sind kein Fehler.
pub fn delete_account_secrets(account_id: i64) {
    for key in [password_key(account_id), refresh_key(account_id)] {
        if let Ok(e) = entry(&key) {
            let _ = e.delete_credential();
        }
    }
}
