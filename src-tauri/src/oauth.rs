//! OAuth 2.0 für Gmail (Authorization Code + PKCE, Loopback-Redirect auf 127.0.0.1)
//! nach Googles Vorgaben für installierte Anwendungen. Verwendet das `oauth2`-Crate.
//!
//! Glasmail liefert keine eigene Google-Client-ID mit. Nutzer hinterlegen die
//! Client-ID eines eigenen Google-Cloud-Projekts (Typ „Desktop-App“); siehe README.
//! Refresh-Tokens liegen im Windows Credential Manager, Access-Tokens nur im Arbeitsspeicher.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use oauth2::basic::BasicClient;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, PkceCodeChallenge, RedirectUrl, RefreshToken,
    RequestTokenError, Scope, TokenResponse, TokenUrl,
};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use crate::error::{AppError, AppResult};
use crate::secrets;

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GMAIL_SCOPE: &str = "https://mail.google.com/";
const LOGIN_WAIT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    google_client_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleOAuthStatus {
    pub configured: bool,
    pub client_id: Option<String>,
    pub has_client_secret: bool,
}

struct CachedToken {
    access_token: String,
    expires: Instant,
}

pub struct PendingGoogleLogin {
    pub refresh_token: String,
    access_token: String,
    expires: Instant,
}

pub struct OAuthManager {
    settings_path: PathBuf,
    tokens: Mutex<HashMap<i64, CachedToken>>,
    pending: Mutex<HashMap<String, PendingGoogleLogin>>,
}

fn http_client() -> AppResult<oauth2::reqwest::Client> {
    oauth2::reqwest::ClientBuilder::new()
        // Laut oauth2-Dokumentation: keine Weiterleitungen folgen (SSRF-Schutz).
        .redirect(oauth2::reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| AppError::Network(e.to_string()))
}

fn token_error<RE: std::error::Error + 'static, T: oauth2::ErrorResponse + 'static>(
    e: RequestTokenError<RE, T>,
) -> AppError {
    match e {
        RequestTokenError::ServerResponse(r) => {
            let code = serde_json::to_value(&r)
                .ok()
                .and_then(|v| v.get("error").and_then(|x| x.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "unbekannt".into());
            if code == "invalid_grant" {
                AppError::Auth("Die Google-Anmeldung ist abgelaufen oder wurde widerrufen. Bitte entfernen Sie das Konto und richten Sie es erneut ein.".into())
            } else {
                AppError::OAuth(format!("Google hat die Anfrage abgelehnt (Fehlercode: {code})."))
            }
        }
        RequestTokenError::Request(_) => AppError::Network("Google ist nicht erreichbar.".into()),
        RequestTokenError::Parse(_, _) => AppError::OAuth("Unerwartete Antwort von Google.".into()),
        RequestTokenError::Other(s) => AppError::OAuth(s),
    }
}

impl OAuthManager {
    pub fn new(settings_path: PathBuf) -> Self {
        Self { settings_path, tokens: Mutex::new(HashMap::new()), pending: Mutex::new(HashMap::new()) }
    }

    fn load_settings(&self) -> Settings {
        std::fs::read_to_string(&self.settings_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn status(&self) -> GoogleOAuthStatus {
        let s = self.load_settings();
        GoogleOAuthStatus {
            configured: s.google_client_id.is_some(),
            client_id: s.google_client_id,
            has_client_secret: secrets::get_google_client_secret().is_some(),
        }
    }

    pub fn configure(&self, client_id: &str, client_secret: Option<&str>) -> AppResult<GoogleOAuthStatus> {
        let id = client_id.trim();
        if id.is_empty() || id.len() > 200 || !id.ends_with(".apps.googleusercontent.com") || id.contains(char::is_whitespace) {
            return Err(AppError::Validation(
                "Die Client-ID muss auf „.apps.googleusercontent.com“ enden.".into(),
            ));
        }
        let mut s = self.load_settings();
        s.google_client_id = Some(id.to_string());
        let json = serde_json::to_string_pretty(&s).map_err(|e| AppError::Io(e.to_string()))?;
        std::fs::write(&self.settings_path, json)?;
        match client_secret.map(str::trim) {
            Some(sec) if !sec.is_empty() => secrets::store_google_client_secret(sec)?,
            _ => secrets::delete_google_client_secret(),
        }
        Ok(self.status())
    }

    fn client_parts(&self) -> AppResult<(String, Option<String>)> {
        let id = self.load_settings().google_client_id.ok_or_else(|| {
            AppError::OAuth("Für die Google-Anmeldung ist noch keine OAuth-Client-ID hinterlegt.".into())
        })?;
        Ok((id, secrets::get_google_client_secret()))
    }

    /// Startet die Anmeldung im Standardbrowser und wartet auf die Weiterleitung.
    /// Gibt eine Kennung für den vorläufigen Login zurück; Tokens verlassen Rust nicht.
    pub async fn begin_google_login(&self, app: &AppHandle, login_hint: &str) -> AppResult<String> {
        let (client_id, client_secret) = self.client_parts()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let redirect = format!("http://127.0.0.1:{port}");

        let mut client = BasicClient::new(ClientId::new(client_id))
            .set_auth_uri(AuthUrl::new(AUTH_URL.into()).map_err(|e| AppError::OAuth(e.to_string()))?)
            .set_token_uri(TokenUrl::new(TOKEN_URL.into()).map_err(|e| AppError::OAuth(e.to_string()))?)
            .set_redirect_uri(RedirectUrl::new(redirect).map_err(|e| AppError::OAuth(e.to_string()))?);
        if let Some(sec) = client_secret {
            client = client.set_client_secret(ClientSecret::new(sec));
        }

        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, csrf) = client
            .authorize_url(CsrfToken::new_random)
            .add_scope(Scope::new(GMAIL_SCOPE.into()))
            .add_extra_param("access_type", "offline")
            .add_extra_param("prompt", "consent")
            .add_extra_param("login_hint", login_hint)
            .set_pkce_challenge(challenge)
            .url();

        app.opener()
            .open_url(url.as_str(), None::<&str>)
            .map_err(|_| AppError::OAuth("Der Standardbrowser konnte nicht geöffnet werden.".into()))?;

        let (code, state) = match tokio::time::timeout(LOGIN_WAIT, wait_for_redirect(listener)).await {
            Ok(r) => r?,
            Err(_) => return Err(AppError::Timeout("Die Google-Anmeldung wurde nicht abgeschlossen.".into())),
        };
        if state != *csrf.secret() {
            return Err(AppError::OAuth("Ungültige Antwort (State stimmt nicht überein). Bitte erneut versuchen.".into()));
        }

        let http = http_client()?;
        let token = client
            .exchange_code(AuthorizationCode::new(code))
            .set_pkce_verifier(verifier)
            .request_async(&http)
            .await
            .map_err(token_error)?;

        let refresh_token = token
            .refresh_token()
            .map(|r| r.secret().clone())
            .ok_or_else(|| AppError::OAuth("Google hat kein Refresh-Token geliefert.".into()))?;
        let expires = Instant::now() + token.expires_in().unwrap_or(Duration::from_secs(3000));
        let pending = PendingGoogleLogin {
            refresh_token,
            access_token: token.access_token().secret().clone(),
            expires,
        };
        let id = CsrfToken::new_random().secret().clone();
        self.pending.lock().await.insert(id.clone(), pending);
        Ok(id)
    }

    pub async fn pending_access_token(&self, pending_id: &str) -> AppResult<String> {
        let p = self.pending.lock().await;
        let login = p
            .get(pending_id)
            .ok_or_else(|| AppError::OAuth("Die Google-Anmeldung ist abgelaufen. Bitte erneut anmelden.".into()))?;
        Ok(login.access_token.clone())
    }

    /// Übernimmt einen vorläufigen Login für ein gespeichertes Konto.
    pub async fn commit_pending(&self, pending_id: &str, account_id: i64) -> AppResult<()> {
        let login = self
            .pending
            .lock()
            .await
            .remove(pending_id)
            .ok_or_else(|| AppError::OAuth("Die Google-Anmeldung ist abgelaufen.".into()))?;
        secrets::store_refresh_token(account_id, &login.refresh_token)?;
        self.tokens.lock().await.insert(
            account_id,
            CachedToken { access_token: login.access_token, expires: login.expires },
        );
        Ok(())
    }

    /// Liefert ein gültiges Access-Token und erneuert es bei Bedarf über das Refresh-Token.
    pub async fn access_token(&self, account_id: i64) -> AppResult<String> {
        {
            let tokens = self.tokens.lock().await;
            if let Some(t) = tokens.get(&account_id) {
                if t.expires > Instant::now() + Duration::from_secs(60) {
                    return Ok(t.access_token.clone());
                }
            }
        }
        let refresh = secrets::get_refresh_token(account_id)?;
        let (client_id, client_secret) = self.client_parts()?;
        let mut client = BasicClient::new(ClientId::new(client_id))
            .set_auth_uri(AuthUrl::new(AUTH_URL.into()).map_err(|e| AppError::OAuth(e.to_string()))?)
            .set_token_uri(TokenUrl::new(TOKEN_URL.into()).map_err(|e| AppError::OAuth(e.to_string()))?);
        if let Some(sec) = client_secret {
            client = client.set_client_secret(ClientSecret::new(sec));
        }
        let http = http_client()?;
        let token = client
            .exchange_refresh_token(&RefreshToken::new(refresh))
            .request_async(&http)
            .await
            .map_err(token_error)?;
        if let Some(new_refresh) = token.refresh_token() {
            secrets::store_refresh_token(account_id, new_refresh.secret())?;
        }
        let access = token.access_token().secret().clone();
        self.tokens.lock().await.insert(
            account_id,
            CachedToken {
                access_token: access.clone(),
                expires: Instant::now() + token.expires_in().unwrap_or(Duration::from_secs(3000)),
            },
        );
        Ok(access)
    }

    pub async fn forget(&self, account_id: i64) {
        self.tokens.lock().await.remove(&account_id);
    }
}

/// Nimmt genau die Weiterleitung von Google auf dem Loopback-Port entgegen.
async fn wait_for_redirect(listener: TcpListener) -> AppResult<(String, String)> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let mut len = 0;
        loop {
            let n = stream.read(&mut buf[len..]).await?;
            if n == 0 {
                break;
            }
            len += n;
            if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") || len == buf.len() {
                break;
            }
        }
        let request = String::from_utf8_lossy(&buf[..len]).to_string();
        let path = request
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("/")
            .to_string();
        let url = url::Url::parse(&format!("http://127.0.0.1{path}"))
            .map_err(|_| AppError::OAuth("Ungültige Weiterleitung.".into()))?;
        let params: HashMap<String, String> = url.query_pairs().into_owned().collect();

        let (status, message, result) = if let (Some(code), Some(state)) = (params.get("code"), params.get("state")) {
            ("200 OK", "Anmeldung abgeschlossen. Sie können dieses Fenster schließen und zu Glasmail zurückkehren.", Some(Ok((code.clone(), state.clone()))))
        } else if let Some(err) = params.get("error") {
            let msg = if err == "access_denied" {
                AppError::OAuth("Die Google-Anmeldung wurde abgebrochen oder der Zugriff verweigert.".into())
            } else {
                AppError::OAuth(format!("Google meldet einen Fehler ({}).", crate::util::escape_html(err)))
            };
            ("200 OK", "Die Anmeldung wurde nicht abgeschlossen. Sie können dieses Fenster schließen.", Some(Err(msg)))
        } else {
            ("404 Not Found", "Nicht gefunden.", None)
        };

        let body = format!(
            "<!DOCTYPE html><html lang=\"de\"><head><meta charset=\"utf-8\"><title>Glasmail</title></head><body style=\"font-family:Segoe UI,sans-serif;padding:40px\"><p>{message}</p></body></html>"
        );
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        if let Some(r) = result {
            return r;
        }
    }
}
