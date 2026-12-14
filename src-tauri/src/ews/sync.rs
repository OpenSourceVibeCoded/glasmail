//! Abgleich von Exchange-Postfächern (EWS) mit der lokalen Datenbank.
//! Gleiches Fenster-Prinzip wie bei IMAP: die neuesten Nachrichten zuerst, ältere auf Wunsch.

use std::collections::{HashMap, HashSet};

use tauri::AppHandle;

use super::mail::{self, EwsFolder, EwsItem};
use super::EwsClient;
use crate::db::{self, AccountRow, BodyUpdate, EmailAddr, Flags, FolderInfo, NewMessage, RemoteFolder};
use crate::error::{AppError, AppResult};
use crate::sync::{emit_changed, AppState};

const INITIAL_WINDOW: usize = 300;
const OLDER_BATCH: usize = 200;
const PAGE: usize = 250;
const PREFETCH_BODIES: u32 = 60;
const PREFETCH_MAX_SIZE: u32 = 256 * 1024;
const MIME_CHUNK: usize = 10;

/// Pfad eines Ordners („Posteingang/Projekte“) entlang der Elternkette bis zum Nachrichtenstamm.
fn folder_path(f: &EwsFolder, by_id: &HashMap<&str, &EwsFolder>, root: &str) -> Option<String> {
    let clean = |s: &str| s.replace('/', "∕");
    let mut parts = vec![clean(&f.name)];
    let mut parent = f.parent.as_str();
    for _ in 0..32 {
        if parent == root {
            parts.reverse();
            return Some(parts.join("/"));
        }
        let p = by_id.get(parent)?;
        parts.push(clean(&p.name));
        parent = p.parent.as_str();
    }
    None
}

/// Ordnerliste, Zähler und Posteingang abgleichen.
/// Liefert die IDs neu eingetroffener Posteingangsnachrichten (für lokale Regeln).
pub async fn sync_account(app: &AppHandle, state: &AppState, account: &AccountRow) -> AppResult<Vec<i64>> {
    let (c, folders) = refresh_folders(app, state, account).await?;
    if let Some(inbox) = folders.iter().find(|f| f.role.as_deref() == Some("inbox")) {
        return sync_folder_messages(app, state, &c, account.id, inbox, false).await;
    }
    Ok(vec![])
}

/// Ordnerliste und Zähler abgleichen (ohne Nachrichten).
pub async fn refresh_folders(
    app: &AppHandle,
    state: &AppState,
    account: &AccountRow,
) -> AppResult<(std::sync::Arc<EwsClient>, Vec<FolderInfo>)> {
    let c = state.ews.client(account).await?;
    let names: Vec<&str> = mail::DISTINGUISHED.iter().map(|(n, _)| *n).collect();
    let ids = mail::distinguished(&c, &names).await?;
    let root_id = ids
        .first()
        .cloned()
        .flatten()
        .ok_or_else(|| AppError::Protocol("Der Postfachstamm wurde auf dem Exchange-Server nicht gefunden.".into()))?;
    let roles: HashMap<String, &str> = mail::DISTINGUISHED
        .iter()
        .zip(ids.iter())
        .filter_map(|((_, role), id)| Some((id.clone()?, (*role)?)))
        .collect();

    let all = mail::find_folders(&c).await?;
    let by_id: HashMap<&str, &EwsFolder> = all.iter().map(|f| (f.id.as_str(), f)).collect();
    let mut remote = Vec::new();
    let mut counts: HashMap<String, (u32, u32)> = HashMap::new();
    for f in all.iter().filter(|f| mail::is_mail_folder(&f.class)) {
        let Some(path) = folder_path(f, &by_id, &root_id) else { continue };
        remote.push(RemoteFolder {
            name: path.clone(),
            display_name: path,
            delimiter: Some("/".into()),
            role: roles.get(&f.id).map(|r| r.to_string()),
            selectable: true,
            remote_id: Some(f.id.clone()),
        });
        counts.insert(f.id.clone(), (f.total, f.unread));
    }
    let account_id = account.id;
    state.db.call(move |db| db::replace_folders(db, account_id, &remote)).await?;
    let folders = state.db.call(move |db| db::list_folders(db, account_id)).await?;
    for f in &folders {
        if let Some((total, unread)) = f.remote_id.as_ref().and_then(|r| counts.get(r)).copied() {
            let fid = f.id;
            state.db.call(move |db| db::set_folder_counts(db, fid, total, unread)).await?;
        }
    }
    emit_changed(app, account_id, None);
    Ok((c, folders))
}

pub async fn sync_folder(
    app: &AppHandle,
    state: &AppState,
    account: &AccountRow,
    folder: &FolderInfo,
    older: bool,
) -> AppResult<Vec<i64>> {
    let c = state.ews.client(account).await?;
    sync_folder_messages(app, state, &c, account.id, folder, older).await
}

fn flags_of(i: &EwsItem) -> Flags {
    Flags { seen: i.is_read, flagged: i.flagged, answered: i.answered, deleted: false }
}

fn to_new_message(i: &EwsItem, uid: u32) -> NewMessage {
    let to = i
        .display_to
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|n| EmailAddr { name: n.to_string(), address: String::new() })
        .collect();
    NewMessage {
        uid,
        remote_id: Some(i.id.clone()),
        message_id: i.internet_message_id.clone(),
        in_reply_to: None,
        references: None,
        from: i.from.clone(),
        to,
        cc: vec![],
        subject: i.subject.clone(),
        date: i.received,
        size: i.size,
        flags: flags_of(i),
        has_attachments: i.has_attachments,
        list: Default::default(),
        attachments: None,
    }
}

async fn sync_folder_messages(
    app: &AppHandle,
    state: &AppState,
    c: &EwsClient,
    account_id: i64,
    folder: &FolderInfo,
    older: bool,
) -> AppResult<Vec<i64>> {
    let fid = folder.id;
    let Some(rid) = folder.remote_id.clone() else { return Ok(vec![]) };
    let rules_apply = folder.role.as_deref() == Some("inbox") && folder.last_sync.is_some() && !older;
    let mut new_ids = Vec::new();
    let local = state.db.call(move |db| db::folder_remote_state(db, fid)).await?;

    // 1. Neueste N Elemente vom Server (bzw. so viele wie lokal schon vorhanden, plus ältere)
    let mut want = INITIAL_WINDOW.max(local.len());
    if older {
        want += OLDER_BATCH;
    }
    let mut server: Vec<EwsItem> = Vec::new();
    let mut includes_last = false;
    let mut total = 0;
    while server.len() < want {
        let page = mail::find_items(c, &rid, server.len(), PAGE.min(want - server.len())).await?;
        total = page.total;
        let n = page.items.len();
        server.extend(page.items);
        if page.includes_last || n == 0 {
            includes_last = true;
            break;
        }
    }
    let server_ids: HashSet<&str> = server.iter().map(|i| i.id.as_str()).collect();

    // 2. Auf dem Server entfernte (oder verschobene) Nachrichten lokal löschen
    let oldest = server.iter().map(|i| i.received).min().unwrap_or(i64::MAX);
    let gone: Vec<u32> = local
        .iter()
        .filter(|(id, l)| !server_ids.contains(id.as_str()) && (includes_last || l.date >= oldest))
        .map(|(_, l)| l.uid)
        .collect();
    if !gone.is_empty() {
        state.db.call(move |db| db::delete_uids(db, fid, &gone)).await?;
    }

    // 3. Markierungen vorhandener Nachrichten
    let changed: Vec<(u32, Flags)> = server
        .iter()
        .filter_map(|i| {
            let l = local.get(&i.id)?;
            let f = flags_of(i);
            (l.flags.seen != f.seen || l.flags.flagged != f.flagged || l.flags.answered != f.answered).then_some((l.uid, f))
        })
        .collect();
    if !changed.is_empty() {
        state.db.call(move |db| db::update_flags(db, fid, &changed)).await?;
    }

    // 4. Neue Nachrichten (lokale UID fortlaufend)
    let mut next = state.db.call(move |db| db::max_uid(db, fid)).await? + 1;
    let fresh: Vec<&EwsItem> = server.iter().filter(|i| !local.contains_key(&i.id)).collect();
    for chunk in fresh.chunks(100) {
        let msgs: Vec<NewMessage> = chunk
            .iter()
            .map(|i| {
                let m = to_new_message(i, next);
                next += 1;
                m
            })
            .collect();
        let ids = state.db.call(move |db| db::insert_messages(db, account_id, fid, &msgs)).await?;
        if rules_apply {
            new_ids.extend(ids);
        }
        emit_changed(app, account_id, Some(fid));
    }

    // 5. Kleinere Nachrichten vollständig vorladen (Vorschau, Anhänge, Suche)
    let need = state.db.call(move |db| db::uids_without_body(db, fid, PREFETCH_MAX_SIZE, PREFETCH_BODIES)).await?;
    if !need.is_empty() {
        let by_uid: HashMap<u32, String> = state
            .db
            .call(move |db| db::folder_remote_state(db, fid))
            .await?
            .into_iter()
            .map(|(id, l)| (l.uid, id))
            .collect();
        let pairs: Vec<(u32, String)> = need.iter().filter_map(|u| Some((*u, by_uid.get(u)?.clone()))).collect();
        for chunk in pairs.chunks(MIME_CHUNK) {
            let ids: Vec<String> = chunk.iter().map(|(_, id)| id.clone()).collect();
            let bodies = mail::get_mime(c, &ids).await?;
            let updates: Vec<BodyUpdate> = chunk
                .iter()
                .zip(bodies)
                .filter_map(|((uid, _), raw)| Some(BodyUpdate::from_raw(*uid, raw?)))
                .collect();
            state.db.call(move |db| db::store_bodies(db, fid, &updates)).await?;
            emit_changed(app, account_id, Some(fid));
        }
    }

    // 6. Zähler
    // Ungelesen-Zahl kommt vom Ordner; schlägt die Abfrage fehl, bleiben die bisherigen Werte.
    let counts = mail::folder_counts(c, &rid).await.ok();
    state
        .db
        .call(move |db| {
            if let Some((t, unread)) = counts {
                db::set_folder_counts(db, fid, t.max(total), unread)?;
            }
            db::set_folder_synced(db, fid, 0)
        })
        .await?;
    emit_changed(app, account_id, Some(fid));
    Ok(new_ids)
}

/// Lädt das MIME einer Nachricht (None: auf dem Server nicht mehr vorhanden).
pub async fn load_mime(state: &AppState, account: &AccountRow, remote_id: &str) -> AppResult<Option<Vec<u8>>> {
    let c = state.ews.client(account).await?;
    match mail::get_mime(&c, &[remote_id.to_string()]).await {
        Ok(mut v) => Ok(v.pop().flatten()),
        Err(AppError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: &str, parent: &str, name: &str) -> EwsFolder {
        EwsFolder { id: id.into(), parent: parent.into(), name: name.into(), class: "IPF.Note".into(), total: 0, unread: 0 }
    }

    #[test]
    fn folder_paths() {
        let folders = [f("in", "root", "Posteingang"), f("p", "in", "Projekte"), f("x", "p", "A/B"), f("o", "elsewhere", "X")];
        let by_id: HashMap<&str, &EwsFolder> = folders.iter().map(|f| (f.id.as_str(), f)).collect();
        assert_eq!(folder_path(&folders[0], &by_id, "root").as_deref(), Some("Posteingang"));
        assert_eq!(folder_path(&folders[2], &by_id, "root").as_deref(), Some("Posteingang/Projekte/A∕B"));
        assert_eq!(folder_path(&folders[3], &by_id, "root"), None);
    }
}
