//! Tauri-Kommandos: die einzige Schnittstelle zwischen Oberfläche und Mail-Kern.
//! Alle Eingaben werden hier validiert. Zugangsdaten werden nur beim Einrichten
//! einmalig entgegengenommen und nie zurückgegeben.

use std::collections::BTreeMap;
use std::path::PathBuf;

use lettre::message::Mailbox;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::db::{self, AccountInfo, Draft, EmailAddr, FolderInfo, MessageSummary, NewAccount};
use crate::dav;
use crate::error::{AppError, AppResult};
use crate::ews;
use crate::pim;
use crate::imap::{self, ImapAuth};
use crate::mime::{self, AttachmentInfo};
use crate::oauth::GoogleOAuthStatus;
use crate::providers::{self, AuthKind, ProviderPreset, Security, ServerConfig};
use crate::sanitize;
use crate::secrets;
use crate::smtp::{self, Outgoing, OutgoingAttachment, SmtpAuth};
use crate::sync::{self, emit_changed, AppState};
use crate::util::{sanitize_filename, split_recipients};

const MAX_ATTACHMENT_TOTAL: u64 = 25 * 1024 * 1024;
const MAX_BODY_LEN: usize = 5 * 1024 * 1024;

fn ensure_len(value: &str, max: usize, field: &str) -> AppResult<()> {
    if value.len() > max {
        return Err(AppError::Validation(format!("{field} ist zu lang.")));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// App / Plattform
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    version: &'static str,
    backdrop: &'static str,
    /// "windows", "macos" oder "linux"
    platform: &'static str,
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo { version: env!("CARGO_PKG_VERSION"), backdrop: state.backdrop, platform: std::env::consts::OS }
}

/// Windows-Akzentfarben (wie im Explorer), damit die App zur Systemfarbe passt.
#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AccentColors {
    light2: Option<String>,
    light1: Option<String>,
    base: Option<String>,
    dark1: Option<String>,
}

#[tauri::command]
pub fn get_accent_colors() -> AccentColors {
    read_accent_palette().unwrap_or_default()
}

#[cfg(windows)]
fn read_accent_palette() -> Option<AccentColors> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    // AccentPalette: 8 Farben à 4 Bytes (R, G, B, A): Light3, Light2, Light1, Basis, Dark1, Dark2, Dark3, –
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent")
        .ok()?;
    let bytes = key.get_raw_value("AccentPalette").ok()?.bytes;
    if bytes.len() < 32 {
        return None;
    }
    let color = |i: usize| Some(format!("#{:02x}{:02x}{:02x}", bytes[i * 4], bytes[i * 4 + 1], bytes[i * 4 + 2]));
    Some(AccentColors { light2: color(1), light1: color(2), base: color(3), dark1: color(4) })
}

#[cfg(not(windows))]
fn read_accent_palette() -> Option<AccentColors> {
    None
}

#[tauri::command]
pub fn set_window_theme(app: AppHandle, theme: String) -> AppResult<()> {
    let t = match theme.as_str() {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        "system" => None,
        _ => return Err(AppError::Validation("Unbekanntes Farbschema.".into())),
    };
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_theme(t);
    }
    Ok(())
}

/// Öffnet einen Link aus einer E-Mail im Standardbrowser (nur http/https).
#[tauri::command]
pub fn open_external_link(app: AppHandle, url: String) -> AppResult<()> {
    let parsed = url::Url::parse(url.trim()).map_err(|_| AppError::Validation("Ungültiger Link.".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AppError::Validation("Dieser Linktyp wird aus Sicherheitsgründen nicht geöffnet.".into()));
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|_| AppError::Io("Der Browser konnte nicht geöffnet werden.".into()))
}

// ---------------------------------------------------------------------------
// Anbieter & Konten
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_providers() -> Vec<ProviderPreset> {
    providers::presets()
}

#[tauri::command]
pub fn detect_provider(email: String) -> Option<String> {
    providers::detect(&email).map(|p| match p.id {
        "gmx_com" => "gmx".to_string(),
        id => id.to_string(),
    })
}

#[tauri::command]
pub fn google_oauth_status(state: State<'_, AppState>) -> GoogleOAuthStatus {
    state.oauth.status()
}

#[tauri::command]
pub fn configure_google_oauth(
    state: State<'_, AppState>,
    client_id: String,
    client_secret: Option<String>,
) -> AppResult<GoogleOAuthStatus> {
    state.oauth.configure(&client_id, client_secret.as_deref())
}

/// Startet die Google-Anmeldung im Browser. Rückgabe ist nur eine Kennung, kein Token.
#[tauri::command]
pub async fn google_sign_in(app: AppHandle, state: State<'_, AppState>, email: String) -> AppResult<String> {
    validate_email(&email)?;
    state.oauth.begin_google_login(&app, email.trim()).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualConfig {
    imap_host: String,
    imap_port: u32,
    imap_security: String,
    smtp_host: String,
    smtp_port: u32,
    smtp_security: String,
    username: Option<String>,
    save_sent: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInput {
    provider: String,
    email: String,
    display_name: String,
    password: Option<String>,
    oauth_pending_id: Option<String>,
    manual: Option<ManualConfig>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SetupProgress {
    step: &'static str,
    state: &'static str,
}

fn progress(app: &AppHandle, step: &'static str, state: &'static str) {
    let _ = app.emit("setup-progress", SetupProgress { step, state });
}

fn validate_email(email: &str) -> AppResult<lettre::Address> {
    let e = email.trim();
    if e.len() > 254 {
        return Err(AppError::Validation("Die E-Mail-Adresse ist zu lang.".into()));
    }
    e.parse::<lettre::Address>()
        .map_err(|_| AppError::Validation(format!("„{e}“ ist keine gültige E-Mail-Adresse.")))
}

#[tauri::command]
pub async fn add_account(app: AppHandle, state: State<'_, AppState>, input: AccountInput) -> AppResult<AccountInfo> {
    let email = validate_email(&input.email)?.to_string();
    let display_name = {
        let d = input.display_name.trim();
        ensure_len(d, 120, "Der Anzeigename")?;
        if d.is_empty() { providers::local_part(&email).to_string() } else { d.to_string() }
    };

    // 1. Servereinstellungen bestimmen
    let (provider_id, imap_cfg, smtp_cfg, username_candidates, smtp_username, save_sent) = if input.provider == "manual" {
        let m = input
            .manual
            .as_ref()
            .ok_or_else(|| AppError::Validation("Bitte geben Sie die Servereinstellungen ein.".into()))?;
        let imap_cfg = ServerConfig {
            host: providers::validate_host(&m.imap_host)?,
            port: providers::validate_port(m.imap_port)?,
            security: Security::parse(&m.imap_security)?,
        };
        let smtp_cfg = ServerConfig {
            host: providers::validate_host(&m.smtp_host)?,
            port: providers::validate_port(m.smtp_port)?,
            security: Security::parse(&m.smtp_security)?,
        };
        let user = m.username.as_deref().map(str::trim).filter(|u| !u.is_empty()).unwrap_or(&email).to_string();
        ensure_len(&user, 254, "Der Benutzername")?;
        ("manual".to_string(), imap_cfg, smtp_cfg, vec![user.clone()], user, m.save_sent)
    } else {
        let p = providers::resolve(&input.provider, &email)?;
        let candidates = providers::imap_username_candidates(&p, &email);
        (p.id.to_string(), p.imap.clone(), p.smtp.clone(), candidates, email.clone(), !p.server_saves_sent)
    };

    // 2. Anmeldeart
    let auth_kind = if input.oauth_pending_id.is_some() { AuthKind::OauthGoogle } else { AuthKind::Password };
    if auth_kind == AuthKind::OauthGoogle && provider_id != "gmail" {
        return Err(AppError::Validation("Die Google-Anmeldung ist nur für Gmail verfügbar.".into()));
    }
    let password = match auth_kind {
        AuthKind::Password => {
            let mut pw = input.password.clone().unwrap_or_default();
            if provider_id == "gmail" {
                pw.retain(|c| !c.is_whitespace()); // App-Passwörter werden mit Leerzeichen angezeigt
            }
            if pw.is_empty() {
                return Err(AppError::Validation("Bitte geben Sie das Passwort ein.".into()));
            }
            ensure_len(&pw, 1024, "Das Passwort")?;
            Some(pw)
        }
        AuthKind::OauthGoogle => None,
    };
    let access_token = match &input.oauth_pending_id {
        Some(id) => Some(state.oauth.pending_access_token(id).await?),
        None => None,
    };

    // 3. IMAP prüfen
    progress(&app, "imap", "running");
    let mut imap_username = None;
    let mut last_err = None;
    for user in &username_candidates {
        let auth = match (&password, &access_token) {
            (Some(pw), _) => ImapAuth::Password { user: user.clone(), password: pw.clone() },
            (None, Some(tok)) => ImapAuth::XOAuth2 { user: email.clone(), access_token: tok.clone() },
            _ => return Err(AppError::Validation("Keine Anmeldedaten angegeben.".into())),
        };
        match imap::connect(&imap_cfg, &auth).await {
            Ok(conn) => {
                conn.logout().await;
                imap_username = Some(user.clone());
                break;
            }
            Err(e @ AppError::Auth(_)) => last_err = Some(e),
            Err(e) => {
                progress(&app, "imap", "error");
                return Err(sync::with_provider_hint(e, &provider_id, auth_kind));
            }
        }
    }
    let Some(imap_username) = imap_username else {
        progress(&app, "imap", "error");
        let e = last_err.unwrap_or_else(|| AppError::Auth(String::new()));
        return Err(sync::with_provider_hint(e, &provider_id, auth_kind));
    };
    progress(&app, "imap", "ok");

    // 4. SMTP prüfen
    progress(&app, "smtp", "running");
    let smtp_auth = match (&password, &access_token) {
        (Some(pw), _) => SmtpAuth::Password { user: smtp_username.clone(), password: pw.clone() },
        (None, Some(tok)) => SmtpAuth::XOAuth2 { user: email.clone(), access_token: tok.clone() },
        _ => return Err(AppError::Validation("Keine Anmeldedaten angegeben.".into())),
    };
    let transport = smtp::transport(&smtp_cfg, smtp_auth)?;
    if let Err(e) = smtp::test(&transport).await {
        progress(&app, "smtp", "error");
        return Err(sync::with_provider_hint(e, &provider_id, auth_kind));
    }
    progress(&app, "smtp", "ok");

    // 5. Speichern: Konto in SQLite, Geheimnis im Credential Manager
    progress(&app, "save", "running");
    let new = NewAccount {
        kind: db::AccountKind::Imap,
        ews_url: None,
        email: email.clone(),
        display_name,
        provider: provider_id,
        imap: imap_cfg,
        smtp: smtp_cfg,
        auth_kind,
        imap_username,
        smtp_username,
        save_sent,
    };
    let id = state.db.call(move |c| db::insert_account(c, &new)).await?;
    let stored = match (&password, &input.oauth_pending_id) {
        (Some(pw), _) => secrets::store_password(id, pw),
        (None, Some(pending)) => state.oauth.commit_pending(pending, id).await,
        _ => Err(AppError::Validation("Keine Anmeldedaten angegeben.".into())),
    };
    if let Err(e) = stored {
        let _ = state.db.call(move |c| db::delete_account(c, id)).await;
        secrets::delete_account_secrets(id);
        progress(&app, "save", "error");
        return Err(e);
    }
    progress(&app, "save", "ok");
    log::info!("Konto {id} eingerichtet");

    let account = sync::account(&state, id).await?;
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = sync::sync_account(&app2, id).await;
    });
    Ok(account.info())
}

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> AppResult<Vec<AccountInfo>> {
    let rows = state.db.call(|c| db::list_accounts(c)).await?;
    Ok(rows.iter().map(|a| a.info()).collect())
}

#[tauri::command]
pub async fn remove_account(state: State<'_, AppState>, account_id: i64) -> AppResult<()> {
    sync::account(&state, account_id).await?;
    state.pool.remove(account_id).await;
    state.ews.remove(account_id).await;
    state.oauth.forget(account_id).await;
    secrets::delete_account_secrets(account_id);
    state.db.call(move |c| db::delete_account(c, account_id)).await?;
    log::info!("Konto {account_id} entfernt");
    Ok(())
}

// ---------------------------------------------------------------------------
// Ordner & Synchronisierung
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_folders(state: State<'_, AppState>, account_id: i64) -> AppResult<Vec<FolderInfo>> {
    state.db.call(move |c| db::list_folders(c, account_id)).await
}

#[tauri::command]
pub async fn sync_account(app: AppHandle, account_id: i64) -> AppResult<()> {
    sync::sync_account(&app, account_id).await
}

#[tauri::command]
pub async fn sync_folder(app: AppHandle, folder_id: i64, older: Option<bool>) -> AppResult<()> {
    sync::sync_folder(&app, folder_id, older.unwrap_or(false)).await
}

/// Legt auf dem Server einen neuen Mail-Ordner an, wahlweise als Unterordner, und gleicht
/// danach die Ordnerliste ab. Gibt die lokale ID des neuen Ordners zurück, sofern er in der
/// abgeglichenen Liste erscheint.
#[tauri::command]
pub async fn create_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: i64,
    parent_folder_id: Option<i64>,
    name: String,
) -> AppResult<Option<i64>> {
    let account = sync::account(&state, account_id).await?;
    let folders = state.db.call(move |c| db::list_folders(c, account_id)).await?;
    let parent = match parent_folder_id {
        Some(pid) => Some(
            folders
                .iter()
                .find(|f| f.id == pid)
                .cloned()
                .ok_or_else(|| AppError::Validation("Der übergeordnete Ordner gehört nicht zu diesem Konto.".into()))?,
        ),
        None => None,
    };

    if account.kind == db::AccountKind::Ews {
        let name = crate::util::validate_folder_name(&name, Some("/")).map_err(AppError::Validation)?;
        let path = match &parent {
            Some(p) => format!("{}/{}", p.display_name, name),
            None => name.clone(),
        };
        if folders.iter().any(|f| f.display_name.eq_ignore_ascii_case(&path)) {
            return Err(AppError::Validation("Ein Ordner mit diesem Namen existiert dort bereits.".into()));
        }
        let parent_remote = match &parent {
            Some(p) => Some(
                p.remote_id
                    .clone()
                    .ok_or_else(|| AppError::Validation("Der übergeordnete Ordner ist auf dem Server nicht bekannt.".into()))?,
            ),
            None => None,
        };
        let c = state.ews.client(&account).await?;
        let new_id = ews::mail::create_folder(&c, parent_remote.as_deref(), &name).await?;
        log::info!("Ordner in Konto {account_id} angelegt");
        let (_, list) = ews::sync::refresh_folders(&app, &state, &account).await?;
        return Ok(list.iter().find(|f| f.remote_id.as_deref() == Some(new_id.as_str())).map(|f| f.id));
    }

    let delimiter = parent
        .as_ref()
        .and_then(|p| p.delimiter.clone())
        .or_else(|| folders.iter().find_map(|f| f.delimiter.clone()))
        .unwrap_or_else(|| "/".to_string());
    let name = crate::util::validate_folder_name(&name, Some(&delimiter)).map_err(AppError::Validation)?;
    let encoded = crate::util::encode_imap_utf7(&name);
    let full = match &parent {
        Some(p) => format!("{}{}{}", p.name, delimiter, encoded),
        None => {
            // Manche Server (z. B. mit Namensraum „INBOX.“) erlauben Ordner nur unterhalb
            // des Posteingangs. Liegen alle vorhandenen Ordner dort, gilt das auch für neue.
            let prefix = format!("INBOX{delimiter}");
            let others: Vec<&FolderInfo> = folders.iter().filter(|f| !f.name.eq_ignore_ascii_case("INBOX")).collect();
            if !others.is_empty() && others.iter().all(|f| f.name.to_ascii_uppercase().starts_with(&prefix.to_ascii_uppercase())) {
                format!("INBOX{delimiter}{encoded}")
            } else {
                encoded
            }
        }
    };
    if folders.iter().any(|f| f.name.eq_ignore_ascii_case(&full)) {
        return Err(AppError::Validation("Ein Ordner mit diesem Namen existiert dort bereits.".into()));
    }
    let mut guard = sync::checkout(&state, &account).await?;
    let res = async {
        let c = sync::conn(&mut guard)?;
        c.create_folder(&full).await?;
        sync::refresh_imap_folders(&app, &state, c, account_id).await
    }
    .await;
    let list = sync::drop_on_err(&mut guard, res)?;
    log::info!("Ordner in Konto {account_id} angelegt");
    Ok(list.iter().find(|f| f.name == full).map(|f| f.id))
}

// ---------------------------------------------------------------------------
// Nachrichten
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePage {
    messages: Vec<MessageSummary>,
    /// Alle lokal vorhandenen Nachrichten des Ordners.
    local_count: i64,
    /// Davon passend zum Filter.
    matching_count: i64,
}

#[tauri::command]
pub async fn list_messages(
    state: State<'_, AppState>,
    folder_id: i64,
    offset: u32,
    limit: u32,
    view: Option<db::ListQuery>,
) -> AppResult<MessagePage> {
    let limit = limit.clamp(1, 5000);
    let q = view.unwrap_or_default();
    state
        .db
        .call(move |c| {
            Ok(MessagePage {
                messages: db::list_messages(c, folder_id, &q, offset, limit)?,
                local_count: db::count_messages(c, folder_id)?,
                matching_count: db::count_matching(c, folder_id, &q)?,
            })
        })
        .await
}

#[tauri::command]
pub async fn search_messages(
    state: State<'_, AppState>,
    query: String,
    account_id: Option<i64>,
    folder_id: Option<i64>,
    view: Option<db::ListQuery>,
) -> AppResult<crate::nlsearch::SearchResult> {
    let q = query.trim().to_string();
    if q.is_empty() {
        return Ok(crate::nlsearch::SearchResult { messages: vec![], interpretation: vec![] });
    }
    ensure_len(&q, 200, "Der Suchbegriff")?;
    let view = view.unwrap_or_default();
    let spec = crate::nlsearch::parse(&q, chrono::Local::now());
    let interpretation = spec.chips.clone();
    let messages = state.db.call(move |c| db::smart_search(c, &spec, account_id, folder_id, &view, 300)).await?;
    Ok(crate::nlsearch::SearchResult { messages, interpretation })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetail {
    id: i64,
    account_id: i64,
    folder_id: i64,
    subject: String,
    from: EmailAddr,
    to: Vec<EmailAddr>,
    cc: Vec<EmailAddr>,
    reply_to: Vec<EmailAddr>,
    date: i64,
    seen: bool,
    flagged: bool,
    text: Option<String>,
    has_html: bool,
    attachments: Vec<AttachmentInfo>,
    /// Abmeldeziele aus List-Unsubscribe (nur https: und mailto:)
    unsubscribe: Vec<String>,
}

#[tauri::command]
pub async fn get_message(app: AppHandle, state: State<'_, AppState>, message_id: i64) -> AppResult<MessageDetail> {
    let raw = sync::load_raw(&app, message_id).await?;
    let row = state.db.call(move |c| db::get_message(c, message_id)).await?;
    let body = mime::parse_body(&raw);
    let reply_to = mime::parse(&raw).map(|m| mime::addresses(m.reply_to())).unwrap_or_default();
    Ok(MessageDetail {
        id: row.id,
        account_id: row.account_id,
        folder_id: row.folder_id,
        subject: row.subject,
        from: row.from,
        to: row.to,
        cc: row.cc,
        reply_to,
        date: row.date,
        seen: row.seen,
        flagged: row.flagged,
        text: body.text,
        has_html: body.html.is_some(),
        attachments: body.attachments,
        unsubscribe: mime::list_headers(&raw).unsubscribe.map(|u| mime::unsubscribe_targets(&u)).unwrap_or_default(),
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedHtml {
    html: String,
    blocked_remote: bool,
}

#[tauri::command]
pub async fn render_message_html(app: AppHandle, message_id: i64, allow_remote: bool) -> AppResult<RenderedHtml> {
    let raw = sync::load_raw(&app, message_id).await?;
    let body = mime::parse_body(&raw);
    let html = body.html.ok_or_else(|| AppError::NotFound("HTML-Inhalt".into()))?;
    let s = sanitize::sanitize_email_html(&html, &body.inline_images, allow_remote);
    Ok(RenderedHtml { html: s.document, blocked_remote: s.blocked_remote })
}

/// Gruppiert Nachrichten-IDs nach Ordner (Konto ergibt sich aus dem Ordner).
async fn group_by_folder(state: &AppState, ids: Vec<i64>) -> AppResult<BTreeMap<i64, Vec<db::MessageRow>>> {
    if ids.is_empty() || ids.len() > 1000 {
        return Err(AppError::Validation("Ungültige Auswahl.".into()));
    }
    state
        .db
        .call(move |c| {
            let mut map: BTreeMap<i64, Vec<db::MessageRow>> = BTreeMap::new();
            for id in ids {
                let m = db::get_message(c, id)?;
                map.entry(m.folder_id).or_default().push(m);
            }
            Ok(map)
        })
        .await
}

#[tauri::command]
pub async fn set_seen(app: AppHandle, state: State<'_, AppState>, message_ids: Vec<i64>, seen: bool) -> AppResult<()> {
    for (folder_id, msgs) in group_by_folder(&state, message_ids).await? {
        let folder = sync::folder(&state, folder_id).await?;
        let account = sync::account(&state, folder.account_id).await?;
        let changed: Vec<&db::MessageRow> = msgs.iter().filter(|m| m.seen != seen).collect();
        if changed.is_empty() {
            continue;
        }
        let uids: Vec<u32> = changed.iter().map(|m| m.uid).collect();
        let ids: Vec<i64> = changed.iter().map(|m| m.id).collect();
        if account.kind == db::AccountKind::Ews {
            let remote: Vec<String> = changed.iter().filter_map(|m| m.remote_id.clone()).collect();
            let c = state.ews.client(&account).await?;
            ews::mail::set_read(&c, &remote, seen).await?;
        } else {
            let mut guard = sync::checkout(&state, &account).await?;
            let res = async {
                let c = sync::conn(&mut guard)?;
                c.ensure_selected(&folder.name).await?;
                c.store_flag(&uids, seen, "\\Seen").await
            }
            .await;
            sync::drop_on_err(&mut guard, res)?;
        }
        let delta = if seen { -(ids.len() as i64) } else { ids.len() as i64 };
        state
            .db
            .call(move |c| {
                db::set_seen_local(c, &ids, seen)?;
                db::adjust_unread_after_change(c, folder_id, delta)
            })
            .await?;
        emit_changed(&app, account.id, Some(folder_id));
    }
    Ok(())
}

/// Markierung (Fähnchen/Stern) setzen oder entfernen.
#[tauri::command]
pub async fn set_flagged(app: AppHandle, state: State<'_, AppState>, message_ids: Vec<i64>, flagged: bool) -> AppResult<()> {
    for (folder_id, msgs) in group_by_folder(&state, message_ids).await? {
        let folder = sync::folder(&state, folder_id).await?;
        let account = sync::account(&state, folder.account_id).await?;
        let changed: Vec<&db::MessageRow> = msgs.iter().filter(|m| m.flagged != flagged).collect();
        if changed.is_empty() {
            continue;
        }
        let uids: Vec<u32> = changed.iter().map(|m| m.uid).collect();
        let ids: Vec<i64> = changed.iter().map(|m| m.id).collect();
        if account.kind == db::AccountKind::Ews {
            let remote: Vec<String> = changed.iter().filter_map(|m| m.remote_id.clone()).collect();
            let c = state.ews.client(&account).await?;
            ews::mail::set_flag(&c, &remote, flagged).await?;
        } else {
            let mut guard = sync::checkout(&state, &account).await?;
            let res = async {
                let c = sync::conn(&mut guard)?;
                c.ensure_selected(&folder.name).await?;
                c.store_flag(&uids, flagged, "\\Flagged").await
            }
            .await;
            sync::drop_on_err(&mut guard, res)?;
        }
        state.db.call(move |c| db::set_flagged_local(c, &ids, flagged)).await?;
        emit_changed(&app, account.id, Some(folder_id));
    }
    Ok(())
}

#[tauri::command]
pub async fn move_messages(app: AppHandle, state: State<'_, AppState>, message_ids: Vec<i64>, target_folder_id: i64) -> AppResult<()> {
    let target = sync::folder(&state, target_folder_id).await?;
    if !target.selectable {
        return Err(AppError::Validation("In diesen Ordner kann nicht verschoben werden.".into()));
    }
    for (folder_id, msgs) in group_by_folder(&state, message_ids).await? {
        if folder_id == target_folder_id {
            continue;
        }
        let folder = sync::folder(&state, folder_id).await?;
        if folder.account_id != target.account_id {
            return Err(AppError::Validation("Verschieben zwischen Konten wird noch nicht unterstützt.".into()));
        }
        move_or_delete(&app, &state, &folder, &msgs, Some(&target)).await?;
    }
    Ok(())
}

#[tauri::command]
pub async fn delete_messages(app: AppHandle, state: State<'_, AppState>, message_ids: Vec<i64>, permanent: bool) -> AppResult<()> {
    for (folder_id, msgs) in group_by_folder(&state, message_ids).await? {
        let folder = sync::folder(&state, folder_id).await?;
        if permanent {
            move_or_delete(&app, &state, &folder, &msgs, None).await?;
        } else {
            let account_id = folder.account_id;
            let trash = state.db.call(move |c| db::folder_by_role(c, account_id, "trash")).await?;
            match trash {
                Some(t) if t.id != folder.id => move_or_delete(&app, &state, &folder, &msgs, Some(&t)).await?,
                _ => {
                    return Err(AppError::Validation(
                        "Kein Papierkorb vorhanden – die Nachricht kann nur endgültig gelöscht werden.".into(),
                    ))
                }
            }
        }
    }
    Ok(())
}

async fn move_or_delete(
    app: &AppHandle,
    state: &AppState,
    folder: &FolderInfo,
    msgs: &[db::MessageRow],
    target: Option<&FolderInfo>,
) -> AppResult<()> {
    let account = sync::account(state, folder.account_id).await?;
    let uids: Vec<u32> = msgs.iter().map(|m| m.uid).collect();
    let ids: Vec<i64> = msgs.iter().map(|m| m.id).collect();
    let unread = msgs.iter().filter(|m| !m.seen).count() as i64;
    if account.kind == db::AccountKind::Ews {
        let remote: Vec<String> = msgs.iter().filter_map(|m| m.remote_id.clone()).collect();
        let c = state.ews.client(&account).await?;
        match target {
            Some(t) => {
                let tid = t
                    .remote_id
                    .as_deref()
                    .ok_or_else(|| AppError::Validation("Der Zielordner ist auf dem Server nicht bekannt.".into()))?;
                ews::mail::move_items(&c, &remote, tid).await?
            }
            None => ews::mail::delete_items(&c, &remote).await?,
        }
    } else {
        let mut guard = sync::checkout(state, &account).await?;
        let res = async {
            let c = sync::conn(&mut guard)?;
            c.ensure_selected(&folder.name).await?;
            match target {
                Some(t) => c.move_uids(&uids, &t.name).await,
                None => c.delete_permanently(&uids).await,
            }
        }
        .await;
        sync::drop_on_err(&mut guard, res)?;
    }
    let fid = folder.id;
    let target_id = target.map(|t| t.id);
    let moved = ids.len() as i64;
    state
        .db
        .call(move |c| {
            db::delete_message_ids(c, &ids)?;
            db::adjust_unread_after_change(c, fid, -unread)?;
            c.execute("UPDATE folders SET total_count = MAX(0, total_count - ?2) WHERE id = ?1", rusqlite::params![fid, moved])?;
            if let Some(t) = target_id {
                c.execute(
                    "UPDATE folders SET total_count = total_count + ?2, unread_count = unread_count + ?3 WHERE id = ?1",
                    rusqlite::params![t, moved, unread],
                )?;
            }
            Ok(())
        })
        .await?;
    emit_changed(app, account.id, Some(fid));
    if let Some(t) = target {
        emit_changed(app, account.id, Some(t.id));
    }
    Ok(())
}

/// Speichert einen Anhang über den Windows-„Speichern unter“-Dialog.
#[tauri::command]
pub async fn save_attachment(
    app: AppHandle,
    message_id: i64,
    index: usize,
    filename: Option<String>,
) -> AppResult<Option<String>> {
    let raw = sync::load_raw(&app, message_id).await?;
    // Aus dem Anhangsverzeichnis kommt zusätzlich der Name; der Index kann dort von der MIME-Reihenfolge abweichen.
    let index = mime::find_attachment(&raw, index, filename.as_deref()).ok_or_else(|| AppError::NotFound("Anhang".into()))?;
    let (name, bytes) = mime::attachment_bytes(&raw, index).ok_or_else(|| AppError::NotFound("Anhang".into()))?;
    let safe_name = sanitize_filename(&name);

    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app.dialog().file().set_title("Anhang speichern").set_file_name(&safe_name);
    if let Some(ext) = PathBuf::from(&safe_name).extension().and_then(|e| e.to_str()) {
        dialog = dialog.add_filter(format!("{} (*.{ext})", ext.to_uppercase()), &[ext]);
    }
    if let Ok(dir) = app.path().download_dir() {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file(move |p| {
        let _ = tx.send(p);
    });
    let Some(path) = rx.await.map_err(|_| AppError::Cancelled)? else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|_| AppError::Io("Ungültiger Speicherort.".into()))?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::Io("Ungültiger Dateiname.".into()))?;
    if sanitize_filename(file_name) != file_name {
        return Err(AppError::Validation("Der gewählte Dateiname enthält unzulässige Zeichen.".into()));
    }
    tokio::fs::write(&path, &bytes).await?;
    Ok(Some(path.to_string_lossy().to_string()))
}

// ---------------------------------------------------------------------------
// Verfassen, Entwürfe, Senden
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRef {
    /// Lokaler Dateipfad oder `fwd:<Nachrichten-ID>:<Index>` für weitergeleitete Anhänge
    reference: String,
    name: String,
    size: u64,
}

#[tauri::command]
pub async fn pick_attachments(app: AppHandle) -> AppResult<Vec<AttachmentRef>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().set_title("Dateien anhängen").pick_files(move |p| {
        let _ = tx.send(p);
    });
    let Some(paths) = rx.await.map_err(|_| AppError::Cancelled)? else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for p in paths {
        if let Ok(path) = p.into_path() {
            let meta = tokio::fs::metadata(&path).await?;
            if !meta.is_file() {
                continue;
            }
            out.push(AttachmentRef {
                name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                reference: path.to_string_lossy().to_string(),
                size: meta.len(),
            });
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn describe_attachments(app: AppHandle, references: Vec<String>) -> AppResult<Vec<AttachmentRef>> {
    let mut out = Vec::new();
    for r in references {
        let a = load_attachment(&app, &r).await?;
        out.push(AttachmentRef { reference: r, name: a.filename, size: a.data.len() as u64 });
    }
    Ok(out)
}

async fn load_attachment(app: &AppHandle, reference: &str) -> AppResult<OutgoingAttachment> {
    if let Some(rest) = reference.strip_prefix("fwd:") {
        let (mid, idx) = rest
            .split_once(':')
            .and_then(|(m, i)| Some((m.parse::<i64>().ok()?, i.parse::<usize>().ok()?)))
            .ok_or_else(|| AppError::Validation("Ungültiger Anhang.".into()))?;
        let raw = sync::load_raw(app, mid).await?;
        let (name, data) = mime::attachment_bytes(&raw, idx).ok_or_else(|| AppError::NotFound("Anhang".into()))?;
        let filename = sanitize_filename(&name);
        let content_type = mime_guess::from_path(&filename).first_or_octet_stream().to_string();
        return Ok(OutgoingAttachment { filename, content_type, data });
    }
    let path = PathBuf::from(reference);
    if !path.is_absolute() {
        return Err(AppError::Validation("Ungültiger Dateipfad.".into()));
    }
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|_| AppError::NotFound(format!("Datei „{}“", path.display())))?;
    if !meta.is_file() {
        return Err(AppError::Validation("Nur Dateien können angehängt werden.".into()));
    }
    if meta.len() > MAX_ATTACHMENT_TOTAL {
        return Err(AppError::Validation("Ein Anhang ist größer als 25 MB.".into()));
    }
    let data = tokio::fs::read(&path).await?;
    let filename = sanitize_filename(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    let content_type = mime_guess::from_path(&path).first_or_octet_stream().to_string();
    Ok(OutgoingAttachment { filename, content_type, data })
}

fn subject_with_prefix(subject: &str, prefix: &str, known: &[&str]) -> String {
    let s = subject.trim();
    let lower = s.to_lowercase();
    if known.iter().any(|k| lower.starts_with(&k.to_lowercase())) {
        s.to_string()
    } else {
        format!("{prefix} {s}")
    }
}

fn format_addr(a: &EmailAddr) -> String {
    if a.name.is_empty() {
        a.address.clone()
    } else if a.name.contains([',', ';', '"', '<', '>', '@']) {
        format!("\"{}\" <{}>", a.name.replace('"', "'"), a.address)
    } else {
        format!("{} <{}>", a.name, a.address)
    }
}

fn format_list(list: &[EmailAddr]) -> String {
    list.iter().filter(|a| !a.address.is_empty()).map(format_addr).collect::<Vec<_>>().join("; ")
}

fn format_date(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string())
        .unwrap_or_default()
}

/// Erstellt einen vorbefüllten Entwurf für Antworten, Allen antworten oder Weiterleiten.
#[tauri::command]
pub async fn prepare_compose(app: AppHandle, state: State<'_, AppState>, message_id: i64, mode: String) -> AppResult<Draft> {
    let raw = sync::load_raw(&app, message_id).await?;
    let row = state.db.call(move |c| db::get_message(c, message_id)).await?;
    let account = sync::account(&state, row.account_id).await?;
    let me = account.email.to_lowercase();
    let body = mime::parse_body(&raw);
    let reply_to = mime::parse(&raw).map(|m| mime::addresses(m.reply_to())).unwrap_or_default();

    let header_block = format!(
        "\n\n-----Ursprüngliche Nachricht-----\nVon: {}\nGesendet: {}\nAn: {}\n{}Betreff: {}\n\n",
        format_addr(&row.from),
        format_date(row.date),
        format_list(&row.to),
        if row.cc.is_empty() { String::new() } else { format!("Cc: {}\n", format_list(&row.cc)) },
        row.subject
    );
    let original_text = body.text.clone().unwrap_or_default();
    let references = match (&row.references, &row.message_id) {
        (Some(r), Some(id)) => Some(format!("{r} {id}")),
        (None, Some(id)) => Some(id.clone()),
        (r, None) => r.clone(),
    };

    let primary: Vec<EmailAddr> = if reply_to.is_empty() { vec![row.from.clone()] } else { reply_to };
    let not_me = |a: &&EmailAddr| a.address.to_lowercase() != me && !a.address.is_empty();

    let mut d = Draft { account_id: row.account_id, ..Default::default() };
    match mode.as_str() {
        "reply" | "reply_all" => {
            d.to = format_list(&primary);
            if mode == "reply_all" {
                let mut to: Vec<EmailAddr> = primary.clone();
                to.extend(row.to.iter().filter(not_me).cloned());
                to.dedup_by(|a, b| a.address.eq_ignore_ascii_case(&b.address));
                d.to = format_list(&to);
                let cc: Vec<EmailAddr> = row
                    .cc
                    .iter()
                    .filter(not_me)
                    .filter(|a| !to.iter().any(|t| t.address.eq_ignore_ascii_case(&a.address)))
                    .cloned()
                    .collect();
                d.cc = format_list(&cc);
            }
            d.subject = subject_with_prefix(&row.subject, "AW:", &["aw:", "re:"]);
            d.body = format!("{header_block}{original_text}");
            d.in_reply_to = row.message_id.clone();
            d.references = references;
            d.reply_to_message_id = Some(row.id);
        }
        "forward" => {
            d.subject = subject_with_prefix(&row.subject, "WG:", &["wg:", "fw:", "fwd:"]);
            d.body = format!("{header_block}{original_text}");
            d.attachments = body.attachments.iter().map(|a| format!("fwd:{}:{}", row.id, a.index)).collect();
        }
        _ => return Err(AppError::Validation("Unbekannter Modus.".into())),
    }
    Ok(d)
}

fn validate_draft(d: &Draft) -> AppResult<()> {
    ensure_len(&d.to, 10_000, "Das Feld „An“")?;
    ensure_len(&d.cc, 10_000, "Das Feld „Cc“")?;
    ensure_len(&d.bcc, 10_000, "Das Feld „Bcc“")?;
    ensure_len(&d.subject, 1000, "Der Betreff")?;
    if d.body.len() > MAX_BODY_LEN {
        return Err(AppError::Validation("Der Nachrichtentext ist zu lang.".into()));
    }
    if d.attachments.len() > 50 {
        return Err(AppError::Validation("Zu viele Anhänge.".into()));
    }
    Ok(())
}

#[tauri::command]
pub async fn save_draft(state: State<'_, AppState>, draft: Draft) -> AppResult<i64> {
    validate_draft(&draft)?;
    sync::account(&state, draft.account_id).await?;
    state.db.call(move |c| db::save_draft(c, &draft)).await
}

#[tauri::command]
pub async fn list_drafts(state: State<'_, AppState>) -> AppResult<Vec<Draft>> {
    state.db.call(|c| db::list_drafts(c)).await
}

#[tauri::command]
pub async fn get_draft(state: State<'_, AppState>, draft_id: i64) -> AppResult<Draft> {
    state.db.call(move |c| db::get_draft(c, draft_id)).await
}

#[tauri::command]
pub async fn delete_draft(state: State<'_, AppState>, draft_id: i64) -> AppResult<()> {
    state.db.call(move |c| db::delete_draft(c, draft_id)).await
}

fn parse_mailboxes(field: &str, label: &str) -> AppResult<Vec<Mailbox>> {
    split_recipients(field)
        .into_iter()
        .map(|r| {
            r.parse::<Mailbox>()
                .map_err(|_| AppError::Validation(format!("Ungültiger Empfänger im Feld „{label}“: {r}")))
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    warning: Option<String>,
}

#[tauri::command]
pub async fn send_message(app: AppHandle, state: State<'_, AppState>, draft: Draft) -> AppResult<SendResult> {
    validate_draft(&draft)?;
    let account = sync::account(&state, draft.account_id).await?;
    let to = parse_mailboxes(&draft.to, "An")?;
    let cc = parse_mailboxes(&draft.cc, "Cc")?;
    let bcc = parse_mailboxes(&draft.bcc, "Bcc")?;
    if to.is_empty() && cc.is_empty() && bcc.is_empty() {
        return Err(AppError::Validation("Bitte geben Sie mindestens einen Empfänger an.".into()));
    }

    let mut attachments = Vec::new();
    let mut total: u64 = 0;
    for r in &draft.attachments {
        let a = load_attachment(&app, r).await?;
        total += a.data.len() as u64;
        if total > MAX_ATTACHMENT_TOTAL {
            return Err(AppError::Validation("Die Anhänge sind zusammen größer als 25 MB.".into()));
        }
        attachments.push(a);
    }

    // Absender: gewählte Identität des Kontos oder die Hauptadresse
    let (from_name, from_addr) = match draft.identity_id {
        Some(iid) => {
            let ident = state.db.call(move |c| crate::store::get_identity(c, iid)).await?;
            if ident.account_id != account.id {
                return Err(AppError::Validation("Die Absenderidentität gehört zu einem anderen Konto.".into()));
            }
            (ident.name, ident.email)
        }
        None => (account.display_name.clone(), account.email.clone()),
    };
    let from = Mailbox::new(
        Some(from_name).filter(|n| !n.is_empty()),
        from_addr.parse().map_err(|_| AppError::Validation("Ungültige Absenderadresse.".into()))?,
    );
    let msg = smtp::build_message(Outgoing {
        from,
        to,
        cc,
        bcc,
        subject: draft.subject.trim().to_string(),
        body: draft.body.clone(),
        in_reply_to: draft.in_reply_to.clone(),
        references: draft.references.clone(),
        attachments,
    })?;
    let raw = msg.formatted();

    if account.kind == db::AccountKind::Ews {
        let bcc_addrs: Vec<String> = parse_mailboxes(&draft.bcc, "Bcc")?.into_iter().map(|m| m.email.to_string()).collect();
        let c = state.ews.client(&account).await?;
        ews::mail::send_mime(&c, &raw, &bcc_addrs)
            .await
            .map_err(|e| sync::with_provider_hint(e, &account.provider, account.auth_kind))?;
        log::info!("Nachricht von Konto {} über Exchange gesendet", account.id);
        if let Some(id) = draft.id {
            let _ = state.db.call(move |c| db::delete_draft(c, id)).await;
        }
        if let Some(mid) = draft.reply_to_message_id {
            if let Ok(orig) = state.db.call(move |c| db::get_message(c, mid)).await {
                if let Some(rid) = &orig.remote_id {
                    let _ = ews::mail::mark_answered(&c, rid).await;
                }
                let _ = state.db.call(move |c| db::set_answered_local(c, mid)).await;
            }
        }
        emit_changed(&app, account.id, None);
        return Ok(SendResult { warning: None });
    }

    let auth = sync::smtp_auth(&state, &account).await?;
    let transport = smtp::transport(&account.smtp, auth)?;
    smtp::send(&transport, msg)
        .await
        .map_err(|e| sync::with_provider_hint(e, &account.provider, account.auth_kind))?;
    log::info!("Nachricht von Konto {} gesendet", account.id);

    if let Some(id) = draft.id {
        let _ = state.db.call(move |c| db::delete_draft(c, id)).await;
    }

    // Nachgelagerte Schritte: Fehler hier machen den Versand nicht rückgängig.
    let mut warning = None;
    let account_id = account.id;
    let sent_folder = state.db.call(move |c| db::folder_by_role(c, account_id, "sent")).await.ok().flatten();
    let reply_target = match draft.reply_to_message_id {
        Some(mid) => state.db.call(move |c| db::get_message(c, mid)).await.ok(),
        None => None,
    };
    let needs_append = account.save_sent && sent_folder.is_some();
    if needs_append || reply_target.is_some() {
        match sync::checkout(&state, &account).await {
            Ok(mut guard) => {
                let res = async {
                    let c = sync::conn(&mut guard)?;
                    if let (true, Some(f)) = (needs_append, &sent_folder) {
                        if let Err(e) = c.append(&f.name, &raw).await {
                            warning = Some(format!("Gesendet, aber nicht im Ordner „Gesendet“ abgelegt: {e}"));
                        }
                    }
                    if let Some(orig) = &reply_target {
                        if let Ok(f) = sync::folder(&state, orig.folder_id).await {
                            c.ensure_selected(&f.name).await?;
                            c.store_flag(&[orig.uid], true, "\\Answered").await?;
                        }
                    }
                    Ok(())
                }
                .await;
                let _ = sync::drop_on_err(&mut guard, res);
            }
            Err(e) => {
                if needs_append {
                    warning = Some(format!("Gesendet, aber nicht im Ordner „Gesendet“ abgelegt: {e}"));
                }
            }
        }
        if let Some(orig) = &reply_target {
            let id = orig.id;
            let _ = state.db.call(move |c| db::set_answered_local(c, id)).await;
        }
    }
    if account.save_sent && sent_folder.is_none() {
        warning = Some("Gesendet. Auf dem Server wurde kein Ordner „Gesendet“ gefunden, daher wurde keine Kopie abgelegt.".into());
    }
    emit_changed(&app, account.id, None);
    Ok(SendResult { warning })
}

// ---------------------------------------------------------------------------
// Exchange (lokaler Server, EWS)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeInput {
    email: String,
    display_name: String,
    /// DOMÄNE\Benutzer oder benutzer@firma.de; leer = E-Mail-Adresse
    username: String,
    password: String,
    /// Hostname oder EWS-Adresse; leer = Autodiscover
    server: Option<String>,
}

#[tauri::command]
pub async fn add_exchange_account(app: AppHandle, state: State<'_, AppState>, input: ExchangeInput) -> AppResult<AccountInfo> {
    let email = validate_email(&input.email)?.to_string();
    let display_name = {
        let d = input.display_name.trim();
        ensure_len(d, 120, "Der Anzeigename")?;
        if d.is_empty() { providers::local_part(&email).to_string() } else { d.to_string() }
    };
    let login = {
        let u = input.username.trim();
        if u.is_empty() { email.clone() } else { u.to_string() }
    };
    ensure_len(&login, 254, "Der Benutzername")?;
    if login.chars().any(|c| c.is_control()) {
        return Err(AppError::Validation("Der Benutzername enthält ungültige Zeichen.".into()));
    }
    let password = input.password.clone();
    if password.is_empty() {
        return Err(AppError::Validation("Bitte geben Sie das Passwort ein.".into()));
    }
    ensure_len(&password, 1024, "Das Passwort")?;
    let hint = |e: AppError| sync::with_provider_hint(e, "exchange", AuthKind::Password);

    // 1. Server bestimmen
    progress(&app, "discover", "running");
    let server = input.server.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let url = match server {
        Some(s) => ews::normalize_ews_url(s),
        None => ews::autodiscover::discover(&email, &login, &password).await,
    };
    let url = match url {
        Ok(u) => u,
        Err(e) => {
            progress(&app, "discover", "error");
            return Err(hint(e));
        }
    };
    progress(&app, "discover", "ok");

    // 2. Anmeldung und Postfachzugriff prüfen
    progress(&app, "ews", "running");
    let client = ews::EwsClient::new(&url, &login, &password)?;
    match ews::mail::distinguished(&client, &["inbox"]).await {
        Ok(ids) if ids.first().is_some_and(|i| i.is_some()) => {}
        Ok(_) => {
            progress(&app, "ews", "error");
            return Err(AppError::Protocol("Der Posteingang wurde auf dem Exchange-Server nicht gefunden.".into()));
        }
        Err(e) => {
            progress(&app, "ews", "error");
            return Err(hint(e));
        }
    }
    progress(&app, "ews", "ok");

    // 3. Speichern
    progress(&app, "save", "running");
    let host = client.host().to_string();
    let srv = ServerConfig { host, port: 443, security: Security::Tls };
    let new = NewAccount {
        kind: db::AccountKind::Ews,
        ews_url: Some(url),
        email: email.clone(),
        display_name,
        provider: "exchange".into(),
        imap: srv.clone(),
        smtp: srv,
        auth_kind: AuthKind::Password,
        imap_username: login.clone(),
        smtp_username: login,
        save_sent: false,
    };
    let id = state.db.call(move |c| db::insert_account(c, &new)).await?;
    if let Err(e) = secrets::store_password(id, &password) {
        let _ = state.db.call(move |c| db::delete_account(c, id)).await;
        secrets::delete_account_secrets(id);
        progress(&app, "save", "error");
        return Err(e);
    }
    progress(&app, "save", "ok");
    log::info!("Exchange-Konto {id} eingerichtet");

    let account = sync::account(&state, id).await?;
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = sync::sync_account(&app2, id).await;
    });
    Ok(account.info())
}

// ---------------------------------------------------------------------------
// Kalender und Kontakte: Exchange (EWS) oder CalDAV/CardDAV
// ---------------------------------------------------------------------------

/// Zugang zu Kalender bzw. Kontakten eines Kontos.
enum Pim {
    Ews(std::sync::Arc<ews::EwsClient>),
    Dav { client: dav::DavClient, home: url::Url, me: String },
}

async fn pim(state: &AppState, account_id: i64, kind: dav::Kind) -> AppResult<Pim> {
    let account = sync::account(state, account_id).await?;
    if account.kind == db::AccountKind::Ews {
        let c = state
            .ews
            .client(&account)
            .await
            .map_err(|e| sync::with_provider_hint(e, &account.provider, account.auth_kind))?;
        return Ok(Pim::Ews(c));
    }
    let home = match kind {
        dav::Kind::Calendar => account.caldav_url.as_deref(),
        dav::Kind::Contacts => account.carddav_url.as_deref(),
    };
    let Some(home) = home else {
        return Err(AppError::Validation(match kind {
            dav::Kind::Calendar => "Für dieses Konto ist kein Kalender verbunden.".into(),
            dav::Kind::Contacts => "Für dieses Konto sind keine Kontakte verbunden.".into(),
        }));
    };
    let home = dav::https_url(home)?;
    let user = account.dav_username.clone().unwrap_or_else(|| account.email.clone());
    let password = secrets::get_password(account.id)?;
    Ok(Pim::Dav { client: dav::DavClient::new(&home, &user, &password)?, home, me: account.email })
}

/// IDs aus der Oberfläche: EWS-IDs bzw. Base64url-kodierte DAV-Adressen (Prüfung in `dav::decode_id`).
fn check_pim_id(p: &Pim, id: &str) -> AppResult<()> {
    match p {
        Pim::Ews(_) => ews::check_id(id),
        Pim::Dav { .. } => Ok(()),
    }
}

#[tauri::command]
pub async fn list_calendars(state: State<'_, AppState>, account_id: i64) -> AppResult<Vec<pim::CalendarInfo>> {
    match pim(&state, account_id, dav::Kind::Calendar).await? {
        Pim::Ews(_) => Ok(vec![pim::CalendarInfo { id: "default".into(), name: "Kalender".into(), color: None, read_only: false }]),
        Pim::Dav { client, home, .. } => Ok(dav::calendar::infos(&dav::calendar::calendars(&client, &home).await?)),
    }
}

#[tauri::command]
pub async fn list_calendar_events(
    state: State<'_, AppState>,
    account_id: i64,
    start: i64,
    end: i64,
) -> AppResult<Vec<pim::CalendarEvent>> {
    match pim(&state, account_id, dav::Kind::Calendar).await? {
        Pim::Ews(c) => ews::calendar::list(&c, start, end).await,
        Pim::Dav { client, home, me } => dav::calendar::list(&client, &home, &me, start, end).await,
    }
}

#[tauri::command]
pub async fn get_calendar_event(
    state: State<'_, AppState>,
    account_id: i64,
    event_id: String,
) -> AppResult<pim::CalendarEventDetail> {
    let p = pim(&state, account_id, dav::Kind::Calendar).await?;
    check_pim_id(&p, &event_id)?;
    match p {
        Pim::Ews(c) => ews::calendar::get(&c, &event_id).await,
        Pim::Dav { client, home, me } => dav::calendar::get(&client, &home, &me, &event_id).await,
    }
}

/// Legt einen Termin an (ohne `event_id`) oder ändert ihn; liefert die Termin-ID.
#[tauri::command]
pub async fn save_calendar_event(
    state: State<'_, AppState>,
    account_id: i64,
    event_id: Option<String>,
    input: pim::EventInput,
) -> AppResult<String> {
    let p = pim(&state, account_id, dav::Kind::Calendar).await?;
    if let Some(id) = &event_id {
        check_pim_id(&p, id)?;
    }
    match p {
        Pim::Ews(c) => match event_id {
            Some(id) => {
                let existing = ews::calendar::get(&c, &id).await?;
                if existing.event.is_meeting && !existing.event.is_organizer {
                    return Err(AppError::Validation(
                        "Diesen Termin hat jemand anderes organisiert – er kann hier nur zugesagt oder abgesagt werden.".into(),
                    ));
                }
                ews::calendar::update(&c, &id, &input, existing.event.is_meeting).await?;
                Ok(id)
            }
            None => ews::calendar::create(&c, &input).await,
        },
        Pim::Dav { client, home, .. } => match event_id {
            Some(id) => dav::calendar::update(&client, &home, &id, &input).await,
            None => dav::calendar::create(&client, &home, &input).await,
        },
    }
}

#[tauri::command]
pub async fn delete_calendar_event(
    state: State<'_, AppState>,
    account_id: i64,
    event_id: String,
    send_cancellations: bool,
) -> AppResult<()> {
    let p = pim(&state, account_id, dav::Kind::Calendar).await?;
    check_pim_id(&p, &event_id)?;
    match p {
        Pim::Ews(c) => ews::calendar::delete(&c, &event_id, send_cancellations).await,
        Pim::Dav { client, home, .. } => dav::calendar::delete(&client, &home, &event_id).await,
    }
}

#[tauri::command]
pub async fn respond_calendar_event(
    state: State<'_, AppState>,
    account_id: i64,
    event_id: String,
    response: String,
) -> AppResult<()> {
    if !matches!(response.as_str(), "accept" | "tentative" | "decline") {
        return Err(AppError::Validation("Unbekannte Antwort.".into()));
    }
    match pim(&state, account_id, dav::Kind::Calendar).await? {
        Pim::Ews(c) => {
            ews::check_id(&event_id)?;
            ews::calendar::respond(&c, &event_id, &response).await
        }
        Pim::Dav { .. } => Err(AppError::Validation(
            "Antworten auf Einladungen sind für diesen Kalender noch nicht verfügbar.".into(),
        )),
    }
}

#[tauri::command]
pub async fn list_contacts(state: State<'_, AppState>, account_id: i64) -> AppResult<Vec<pim::ContactSummary>> {
    match pim(&state, account_id, dav::Kind::Contacts).await? {
        Pim::Ews(c) => ews::contacts::list(&c).await,
        Pim::Dav { client, home, .. } => dav::contacts::list(&client, &home).await,
    }
}

#[tauri::command]
pub async fn get_contact(state: State<'_, AppState>, account_id: i64, contact_id: String) -> AppResult<pim::ContactDetail> {
    let p = pim(&state, account_id, dav::Kind::Contacts).await?;
    check_pim_id(&p, &contact_id)?;
    match p {
        Pim::Ews(c) => ews::contacts::get(&c, &contact_id).await,
        Pim::Dav { client, home, .. } => dav::contacts::get(&client, &home, &contact_id).await,
    }
}

#[tauri::command]
pub async fn save_contact(
    state: State<'_, AppState>,
    account_id: i64,
    contact_id: Option<String>,
    fields: pim::ContactFields,
    version: Option<String>,
) -> AppResult<String> {
    if version.as_ref().is_some_and(|v| v.len() > 512) {
        return Err(AppError::Validation("Ungültiger Versionsstand.".into()));
    }
    let p = pim(&state, account_id, dav::Kind::Contacts).await?;
    if let Some(id) = &contact_id {
        check_pim_id(&p, id)?;
    }
    match p {
        Pim::Ews(c) => match contact_id {
            Some(id) => {
                ews::contacts::update(&c, &id, &fields).await?;
                Ok(id)
            }
            None => ews::contacts::create(&c, &fields).await,
        },
        Pim::Dav { client, home, .. } => match contact_id {
            Some(id) => {
                dav::contacts::update(&client, &home, &id, &fields, version.as_deref()).await?;
                Ok(id)
            }
            None => dav::contacts::create(&client, &home, &fields).await,
        },
    }
}

#[tauri::command]
pub async fn delete_contact(state: State<'_, AppState>, account_id: i64, contact_id: String) -> AppResult<()> {
    let p = pim(&state, account_id, dav::Kind::Contacts).await?;
    check_pim_id(&p, &contact_id)?;
    match p {
        Pim::Ews(c) => ews::contacts::delete(&c, &contact_id).await,
        Pim::Dav { client, home, .. } => dav::contacts::delete(&client, &home, &contact_id).await,
    }
}

#[tauri::command]
pub async fn search_directory(
    state: State<'_, AppState>,
    account_id: i64,
    query: String,
) -> AppResult<Vec<pim::ContactSummary>> {
    let q = query.trim();
    if q.chars().count() < 2 {
        return Ok(vec![]);
    }
    ensure_len(q, 200, "Der Suchbegriff")?;
    match pim(&state, account_id, dav::Kind::Contacts).await? {
        Pim::Ews(c) => ews::contacts::resolve(&c, q).await,
        Pim::Dav { .. } => Err(AppError::Validation("Ein Firmenadressbuch gibt es nur bei Exchange-Konten.".into())),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DavConnectResult {
    calendar: bool,
    contacts: bool,
    calendar_error: Option<String>,
    contacts_error: Option<String>,
}

async fn discover_one(starts: &[String], user: &str, password: &str, kind: dav::Kind) -> AppResult<String> {
    let mut last = None;
    for s in starts {
        let url = dav::https_url(s)?;
        let c = dav::DavClient::new(&url, user, password)?;
        match dav::discover(&c, std::slice::from_ref(&url), kind).await {
            Ok(home) => {
                // Mindestens eine Collection muss lesbar sein
                dav::collections(&c, &home, kind).await?;
                return Ok(home.to_string());
            }
            Err(e @ AppError::Auth(_)) => return Err(e),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| AppError::Validation("Keine Serveradresse angegeben.".into())))
}

/// Verbindet Kalender und Kontakte eines IMAP-Kontos per CalDAV/CardDAV (gleiche Zugangsdaten wie für E-Mail).
#[tauri::command]
pub async fn connect_dav(
    state: State<'_, AppState>,
    account_id: i64,
    calendar_url: Option<String>,
    contacts_url: Option<String>,
) -> AppResult<DavConnectResult> {
    let account = sync::account(&state, account_id).await?;
    if account.kind != db::AccountKind::Imap {
        return Err(AppError::Validation("Exchange-Konten haben Kalender und Kontakte bereits über EWS.".into()));
    }
    if account.auth_kind != AuthKind::Password {
        return Err(AppError::Validation(
            "Google-Kalender und -Kontakte sind noch nicht verfügbar: Google erlaubt CalDAV/CardDAV nur mit zusätzlichen OAuth-Berechtigungen, die Glasmail noch nicht anfragt.".into(),
        ));
    }
    let clean = |u: Option<String>| -> AppResult<Option<String>> {
        match u.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => {
                ensure_len(s, 2000, "Die Adresse")?;
                Ok(Some(dav::https_url(s)?.to_string()))
            }
            None => Ok(None),
        }
    };
    let cal_override = clean(calendar_url)?;
    let card_override = clean(contacts_url)?;
    let preset = providers::dav_starts(&account.provider, &account.email);
    let (cal_starts, card_starts, user) = match (&preset, &cal_override, &card_override) {
        (Ok(p), _, _) => (
            cal_override.clone().map(|u| vec![u]).unwrap_or_else(|| p.calendar.clone()),
            card_override.clone().map(|u| vec![u]).unwrap_or_else(|| p.contacts.clone()),
            p.username.clone(),
        ),
        (Err(e), None, None) => return Err(e.clone()),
        (Err(_), c, k) => (c.clone().into_iter().collect(), k.clone().into_iter().collect(), account.email.clone()),
    };
    let password = secrets::get_password(account.id)?;
    let (cal, card) = tokio::join!(
        discover_one(&cal_starts, &user, &password, dav::Kind::Calendar),
        discover_one(&card_starts, &user, &password, dav::Kind::Contacts)
    );
    let hint = |e: AppError| sync::with_provider_hint(e, &account.provider, account.auth_kind).to_string();
    let cal_url = cal.as_ref().ok().cloned();
    let card_url = card.as_ref().ok().cloned();
    if cal_url.is_some() || card_url.is_some() {
        // Bereits verbundene Teile bleiben erhalten, wenn ihr erneuter Test fehlschlägt
        let c1 = cal_url.clone().or_else(|| account.caldav_url.clone());
        let c2 = card_url.clone().or_else(|| account.carddav_url.clone());
        let u = user.clone();
        state.db.call(move |c| db::set_dav(c, account_id, c1.as_deref(), c2.as_deref(), Some(&u))).await?;
        log::info!(
            "Konto {account_id}: Kalender {} / Kontakte {} verbunden",
            if cal_url.is_some() { "ja" } else { "nein" },
            if card_url.is_some() { "ja" } else { "nein" }
        );
    } else if let (Err(e), Err(_)) = (&cal, &card) {
        return Err(sync::with_provider_hint(e.clone(), &account.provider, account.auth_kind));
    }
    Ok(DavConnectResult {
        calendar: cal_url.is_some(),
        contacts: card_url.is_some(),
        calendar_error: cal.err().map(hint),
        contacts_error: card.err().map(hint),
    })
}

/// Trennt Kalender und Kontakte (CalDAV/CardDAV) eines Kontos; auf dem Server wird nichts gelöscht.
#[tauri::command]
pub async fn disconnect_dav(state: State<'_, AppState>, account_id: i64) -> AppResult<()> {
    let account = sync::account(&state, account_id).await?;
    if account.kind != db::AccountKind::Imap {
        return Err(AppError::Validation("Bei Exchange-Konten lassen sich Kalender und Kontakte nicht trennen.".into()));
    }
    state.db.call(move |c| db::set_dav(c, account_id, None, None, None)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_prefixes() {
        assert_eq!(subject_with_prefix("Hallo", "AW:", &["aw:", "re:"]), "AW: Hallo");
        assert_eq!(subject_with_prefix("Re: Hallo", "AW:", &["aw:", "re:"]), "Re: Hallo");
        assert_eq!(subject_with_prefix("WG: X", "WG:", &["wg:", "fw:"]), "WG: X");
    }

    #[test]
    fn mailbox_parsing() {
        assert_eq!(parse_mailboxes("a@b.de; \"X, Y\" <c@d.de>", "An").unwrap().len(), 2);
        assert!(parse_mailboxes("kein-empfaenger", "An").is_err());
        assert!(parse_mailboxes("", "An").unwrap().is_empty());
    }
}
