//! Anwendungszustand, Verbindungsaufbau mit gespeicherten Zugangsdaten und
//! Synchronisierung von Ordnern und Nachrichten.

use std::collections::HashSet;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Mutex;

use crate::db::{self, AccountRow, BodyUpdate, Db, FolderInfo, NewMessage};
use crate::error::{AppError, AppResult};
use crate::imap::{self, Conn, ConnGuard, ImapAuth, ImapPool};
use crate::mime;
use crate::oauth::OAuthManager;
use crate::providers::AuthKind;
use crate::secrets;
use crate::smtp::SmtpAuth;

/// Nachrichten, die beim ersten Abgleich eines Ordners geladen werden (neueste zuerst).
const INITIAL_WINDOW: usize = 300;
/// Nachrichten pro Klick auf „Ältere Nachrichten laden“.
const OLDER_BATCH: usize = 200;
const HEADER_CHUNK: usize = 100;
const FLAG_CHUNK: usize = 500;
/// Vollständig vorgeladene Nachrichten (für Vorschau und Suche) pro Abgleich und Maximalgröße.
const PREFETCH_BODIES: u32 = 60;
const PREFETCH_MAX_SIZE: u32 = 256 * 1024;
/// Höchstzahl Nachrichten pro Abgleich, deren Anhangsliste per BODYSTRUCTURE nachgetragen wird
const STRUCTURE_BATCH: u32 = 300;

pub struct AppState {
    pub db: Db,
    pub pool: ImapPool,
    pub oauth: OAuthManager,
    /// Aktiver Fensterhintergrund: "acrylic", "mica" oder "none"
    pub backdrop: &'static str,
    /// Exchange-Clients (EWS) je Konto
    pub ews: crate::ews::EwsPool,
    syncing: Mutex<HashSet<i64>>,
}

impl AppState {
    pub fn new(db: Db, oauth: OAuthManager, backdrop: &'static str) -> Self {
        Self { db, pool: ImapPool::default(), oauth, backdrop, ews: crate::ews::EwsPool::default(), syncing: Mutex::new(HashSet::new()) }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusEvent {
    pub account_id: i64,
    pub syncing: bool,
    pub error: Option<AppError>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailChangedEvent {
    pub account_id: i64,
    pub folder_id: Option<i64>,
}

pub fn emit_changed(app: &AppHandle, account_id: i64, folder_id: Option<i64>) {
    let _ = app.emit("mail-changed", MailChangedEvent { account_id, folder_id });
}

/// Ergänzt Anmeldefehler um einen anbieterspezifischen Hinweis.
pub fn with_provider_hint(e: AppError, provider: &str, auth_kind: AuthKind) -> AppError {
    match e {
        AppError::Auth(msg) => {
            let hint = match (provider, auth_kind) {
                ("gmail", AuthKind::Password) => " Gmail akzeptiert hier nur ein App-Passwort (nicht Ihr normales Google-Passwort) oder die Anmeldung mit Google.",
                ("gmail", AuthKind::OauthGoogle) => " Bitte melden Sie sich erneut mit Google an.",
                ("gmx" | "gmx_com", _) => " Prüfen Sie Adresse und Passwort und ob in den GMX-Einstellungen der Zugriff per POP3/IMAP aktiviert ist.",
                ("exchange", _) => " Prüfen Sie Passwort und Benutzername (Form DOMÄNE\\Benutzer oder benutzer@firma.de).",
                ("icloud", _) => " iCloud verlangt ein app-spezifisches Passwort (account.apple.com), nicht das Apple-Account-Passwort.",
                _ => " Bitte prüfen Sie Benutzername und Passwort.",
            };
            AppError::Auth(format!("{msg}{hint}"))
        }
        other => other,
    }
}

pub async fn imap_auth(state: &AppState, account: &AccountRow) -> AppResult<ImapAuth> {
    Ok(match account.auth_kind {
        AuthKind::Password => ImapAuth::Password {
            user: account.imap_username.clone(),
            password: secrets::get_password(account.id)?,
        },
        AuthKind::OauthGoogle => ImapAuth::XOAuth2 {
            user: account.email.clone(),
            access_token: state.oauth.access_token(account.id).await?,
        },
    })
}

pub async fn smtp_auth(state: &AppState, account: &AccountRow) -> AppResult<SmtpAuth> {
    Ok(match account.auth_kind {
        AuthKind::Password => SmtpAuth::Password {
            user: account.smtp_username.clone(),
            password: secrets::get_password(account.id)?,
        },
        AuthKind::OauthGoogle => SmtpAuth::XOAuth2 {
            user: account.email.clone(),
            access_token: state.oauth.access_token(account.id).await?,
        },
    })
}

/// Liefert eine verbundene IMAP-Sitzung für das Konto (wiederverwendet oder neu aufgebaut).
pub async fn checkout(state: &AppState, account: &AccountRow) -> AppResult<ConnGuard> {
    let slot = state.pool.slot(account.id).await;
    let mut guard = slot.lock_owned().await;
    if let Some(conn) = (*guard).as_mut() {
        if conn.noop().await.is_ok() {
            return Ok(guard);
        }
        *guard = None;
    }
    let auth = imap_auth(state, account).await?;
    let conn = match imap::connect(&account.imap, &auth).await {
        Ok(c) => c,
        Err(AppError::Auth(_)) if account.auth_kind == AuthKind::OauthGoogle => {
            // Token könnte serverseitig widerrufen/abgelaufen sein: einmal erneuern.
            state.oauth.forget(account.id).await;
            let auth = imap_auth(state, account).await?;
            imap::connect(&account.imap, &auth).await
                .map_err(|e| with_provider_hint(e, &account.provider, account.auth_kind))?
        }
        Err(e) => return Err(with_provider_hint(e, &account.provider, account.auth_kind)),
    };
    *guard = Some(conn);
    Ok(guard)
}

/// Gibt die Verbindung aus dem Guard zurück (nach `checkout` immer vorhanden).
pub fn conn(guard: &mut ConnGuard) -> AppResult<&mut Conn> {
    (**guard).as_mut().ok_or_else(|| AppError::Network("Keine Verbindung zum Server.".into()))
}

/// Verwirft die Verbindung bei Netzwerkfehlern, damit der nächste Zugriff neu verbindet.
pub fn drop_on_err<T>(guard: &mut ConnGuard, res: AppResult<T>) -> AppResult<T> {
    if let Err(e) = &res {
        if e.is_connection_error() || matches!(e, AppError::Protocol(_)) {
            **guard = None;
        }
    }
    res
}

pub async fn account(state: &AppState, id: i64) -> AppResult<AccountRow> {
    state.db.call(move |c| db::get_account(c, id)).await
}

pub async fn folder(state: &AppState, id: i64) -> AppResult<FolderInfo> {
    state.db.call(move |c| db::get_folder(c, id)).await
}

/// Ordnerliste, Zähler und Posteingang eines Kontos abgleichen.
pub async fn sync_account(app: &AppHandle, account_id: i64) -> AppResult<()> {
    let state = app.state::<AppState>();
    if !state.syncing.lock().await.insert(account_id) {
        return Ok(()); // läuft bereits
    }
    let _ = app.emit("sync-status", SyncStatusEvent { account_id, syncing: true, error: None });
    let res = sync_account_inner(app, &state, account_id).await;
    state.syncing.lock().await.remove(&account_id);
    if let Err(e) = &res {
        log::warn!("Synchronisierung von Konto {account_id} fehlgeschlagen: {}", e.kind());
    }
    let _ = app.emit(
        "sync-status",
        SyncStatusEvent { account_id, syncing: false, error: res.as_ref().err().cloned() },
    );
    res
}

async fn sync_account_inner(app: &AppHandle, state: &AppState, account_id: i64) -> AppResult<()> {
    let account = account(state, account_id).await?;
    if account.kind == db::AccountKind::Ews {
        let new = crate::ews::sync::sync_account(app, state, &account)
            .await
            .map_err(|e| with_provider_hint(e, &account.provider, account.auth_kind))?;
        crate::rules::apply_to_new(app, account_id, new).await;
        return Ok(());
    }
    let mut guard = checkout(state, &account).await?;
    let mut new_in_inbox = Vec::new();
    let res = async {
        let c = conn(&mut guard)?;
        let folders = refresh_imap_folders(app, state, c, account_id).await?;
        if let Some(inbox) = folders.iter().find(|f| f.role.as_deref() == Some("inbox")) {
            new_in_inbox = sync_messages(app, state, c, account_id, inbox, false).await?;
        }
        Ok(())
    }
    .await;
    drop_on_err(&mut guard, res)?;
    drop(guard); // Regeln brauchen die Verbindung selbst
    crate::rules::apply_to_new(app, account_id, new_in_inbox).await;
    Ok(())
}

/// Ordnerliste und Zähler eines IMAP-Kontos abgleichen (ohne Nachrichten).
pub async fn refresh_imap_folders(app: &AppHandle, state: &AppState, c: &mut Conn, account_id: i64) -> AppResult<Vec<FolderInfo>> {
    let remote = c.list_folders().await?;
    state.db.call(move |db| db::replace_folders(db, account_id, &remote)).await?;
    let folders = state.db.call(move |db| db::list_folders(db, account_id)).await?;
    for f in folders.iter().filter(|f| f.selectable) {
        if let Ok((total, unseen)) = c.status(&f.name).await {
            let fid = f.id;
            state.db.call(move |db| db::set_folder_counts(db, fid, total, unseen)).await?;
        }
    }
    emit_changed(app, account_id, None);
    Ok(folders)
}

/// Einen Ordner abgleichen; mit `older = true` werden ältere Nachrichten nachgeladen.
pub async fn sync_folder(app: &AppHandle, folder_id: i64, older: bool) -> AppResult<()> {
    let state = app.state::<AppState>();
    let folder = folder(&state, folder_id).await?;
    if !folder.selectable {
        return Ok(());
    }
    let account = account(&state, folder.account_id).await?;
    let new = if account.kind == db::AccountKind::Ews {
        crate::ews::sync::sync_folder(app, &state, &account, &folder, older).await?
    } else {
        let mut guard = checkout(&state, &account).await?;
        let res = async {
            let c = conn(&mut guard)?;
            sync_messages(app, &state, c, account.id, &folder, older).await
        }
        .await;
        drop_on_err(&mut guard, res)?
    };
    crate::rules::apply_to_new(app, account.id, new).await;
    Ok(())
}

async fn sync_messages(
    app: &AppHandle,
    state: &AppState,
    c: &mut Conn,
    account_id: i64,
    folder: &FolderInfo,
    older: bool,
) -> AppResult<Vec<i64>> {
    let folder_id = folder.id;
    // Regeln gelten für neu eingetroffene Nachrichten im Posteingang, nicht für den Erstimport.
    let rules_apply = folder.role.as_deref() == Some("inbox") && folder.last_sync.is_some() && !older;
    let mut new_ids = Vec::new();
    let sel = c.select(&folder.name).await?;
    if folder.uidvalidity.is_some() && folder.uidvalidity != Some(sel.uidvalidity) {
        log::info!("UIDVALIDITY von Ordner {folder_id} geändert, lokaler Bestand wird neu aufgebaut");
        state.db.call(move |db| db::clear_folder_messages(db, folder_id)).await?;
    }

    let server = c.uid_search_all().await?; // aufsteigend
    let local: HashSet<u32> = state.db.call(move |db| db::folder_uids(db, folder_id)).await?.into_iter().collect();
    let server_set: HashSet<u32> = server.iter().copied().collect();

    // Auf dem Server entfernte Nachrichten lokal löschen.
    let gone: Vec<u32> = local.iter().filter(|u| !server_set.contains(u)).copied().collect();
    if !gone.is_empty() {
        state.db.call(move |db| db::delete_uids(db, folder_id, &gone)).await?;
    }
    let remaining: Vec<u32> = local.iter().filter(|u| server_set.contains(u)).copied().collect();

    // Ziel-Fenster bestimmen: neueste N, alles ab der ältesten lokal vorhandenen UID, optional ältere.
    let mut floor_idx = server.len().saturating_sub(INITIAL_WINDOW);
    if let Some(min_local) = remaining.iter().min() {
        if let Some(pos) = server.iter().position(|u| u >= min_local) {
            floor_idx = floor_idx.min(pos);
        }
    }
    if older {
        floor_idx = floor_idx.saturating_sub(OLDER_BATCH);
    }
    let mut wanted: Vec<u32> = server[floor_idx..].iter().filter(|u| !local.contains(u)).copied().collect();
    wanted.reverse(); // neueste zuerst

    for chunk in wanted.chunks(HEADER_CHUNK) {
        let fetched = c.fetch_headers(chunk).await?;
        let msgs: Vec<NewMessage> = fetched
            .into_iter()
            .filter(|f| !f.flags.deleted)
            .map(|f| {
                let h = mime::parse_headers(&f.header);
                NewMessage {
                    uid: f.uid,
                    remote_id: None,
                    message_id: h.message_id,
                    in_reply_to: h.in_reply_to,
                    references: h.references,
                    from: h.from,
                    to: h.to,
                    cc: h.cc,
                    subject: h.subject,
                    date: f.internal_date.or(h.date).unwrap_or(0),
                    size: f.size,
                    flags: f.flags,
                    has_attachments: h.multipart_mixed,
                    list: h.list,
                    attachments: f.attachments,
                }
            })
            .collect();
        let ids = state.db.call(move |db| db::insert_messages(db, account_id, folder_id, &msgs)).await?;
        if rules_apply {
            new_ids.extend(ids);
        }
        emit_changed(app, account_id, Some(folder_id));
    }

    // Markierungen bestehender Nachrichten aktualisieren.
    for chunk in remaining.chunks(FLAG_CHUNK) {
        let flags = c.fetch_flags(chunk).await?;
        let deleted: Vec<u32> = flags.iter().filter(|(_, f)| f.deleted).map(|(u, _)| *u).collect();
        let keep: Vec<_> = flags.into_iter().filter(|(_, f)| !f.deleted).collect();
        state.db.call(move |db| {
            db::update_flags(db, folder_id, &keep)?;
            db::delete_uids(db, folder_id, &deleted)
        })
        .await?;
    }

    // Kleinere Nachrichten vollständig vorladen (Vorschautext, Anhangserkennung, Suche).
    let need_body = state
        .db
        .call(move |db| db::uids_without_body(db, folder_id, PREFETCH_MAX_SIZE, PREFETCH_BODIES))
        .await?;
    for chunk in need_body.chunks(20) {
        let bodies = c.fetch_bodies(chunk).await?;
        let updates: Vec<BodyUpdate> = bodies.into_iter().map(|(uid, raw)| BodyUpdate::from_raw(uid, raw)).collect();
        state.db.call(move |db| db::store_bodies(db, folder_id, &updates)).await?;
        emit_changed(app, account_id, Some(folder_id));
    }

    // Anhangsverzeichnis für ältere Nachrichten ohne geladenen Inhalt nachtragen (nur Struktur, kein Download).
    let need_structure = state.db.call(move |db| db::uids_without_attachment_index(db, folder_id, STRUCTURE_BATCH)).await?;
    for chunk in need_structure.chunks(HEADER_CHUNK) {
        let items = c.fetch_structure(chunk).await?;
        state.db.call(move |db| db::store_attachment_index(db, folder_id, &items)).await?;
    }

    // Zähler: Gesamt aus der UID-Liste, Ungelesene per Suche.
    let unseen = c.session.uid_search("UNSEEN").await.map_err(imap::map_imap_err)?.len() as u32;
    let total = server.len() as u32;
    let uidvalidity = sel.uidvalidity;
    state
        .db
        .call(move |db| {
            db::set_folder_counts(db, folder_id, total, unseen)?;
            db::set_folder_synced(db, folder_id, uidvalidity)
        })
        .await?;
    emit_changed(app, account_id, Some(folder_id));
    Ok(new_ids)
}

/// Liefert die Rohnachricht; lädt sie bei Bedarf vom Server.
pub async fn load_raw(app: &AppHandle, message_id: i64) -> AppResult<Vec<u8>> {
    let state = app.state::<AppState>();
    let msg = state.db.call(move |db| db::get_message(db, message_id)).await?;
    if let Some(raw) = msg.raw {
        return Ok(raw);
    }
    let folder = folder(&state, msg.folder_id).await?;
    let account = account(&state, msg.account_id).await?;
    let bodies: Vec<(u32, Vec<u8>)> = if account.kind == db::AccountKind::Ews {
        let rid = msg
            .remote_id
            .clone()
            .ok_or_else(|| AppError::NotFound("Die Nachricht ist auf dem Server nicht mehr vorhanden.".into()))?;
        crate::ews::sync::load_mime(&state, &account, &rid).await?.map(|raw| (msg.uid, raw)).into_iter().collect()
    } else {
        let mut guard = checkout(&state, &account).await?;
        let res = async {
            let c = conn(&mut guard)?;
            c.ensure_selected(&folder.name).await?;
            c.fetch_bodies(&[msg.uid]).await
        }
        .await;
        drop_on_err(&mut guard, res)?
    };
    let Some((uid, raw)) = bodies.into_iter().next() else {
        let fid = folder.id;
        let uid = msg.uid;
        state.db.call(move |db| db::delete_uids(db, fid, &[uid])).await?;
        emit_changed(app, account.id, Some(fid));
        return Err(AppError::NotFound("Die Nachricht ist auf dem Server nicht mehr vorhanden.".into()));
    };
    let fid = folder.id;
    let update = BodyUpdate::from_raw(uid, raw.clone());
    state.db.call(move |db| db::store_bodies(db, fid, &[update])).await?;
    Ok(raw)
}

/// Startet die regelmäßige Hintergrund-Synchronisierung aller Konten.
pub fn spawn_periodic_sync(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        loop {
            let ids: Vec<i64> = {
                let state = app.state::<AppState>();
                match state.db.call(|c| db::list_accounts(c)).await {
                    Ok(a) => a.into_iter().map(|a| a.id).collect(),
                    Err(_) => vec![],
                }
            };
            for id in ids {
                let _ = sync_account(&app, id).await;
            }
            tokio::time::sleep(std::time::Duration::from_secs(5 * 60)).await;
        }
    });
}
