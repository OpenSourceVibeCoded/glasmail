//! Tauri-Kommandos für die lokalen Komfortfunktionen (Später erinnern, Anhangsbereich,
//! Newsletter/Absender, Regeln, Identitäten, Favoriten, Datenschutzübersicht).
//! Alle Eingaben aus der Oberfläche werden hier geprüft.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::db::{self, MessageSummary};
use crate::error::{AppError, AppResult};
use crate::privacy::{self, PrivacyReport};
use crate::store::{self, AttachmentEntry, Favorite, Identity, Newsletter, Rule, SnoozedMessage};
use crate::sync::{self, AppState};

const MAX_SNOOZE_SECS: i64 = 2 * 366 * 24 * 3600;

fn clean_text(v: &str, max: usize, field: &str) -> AppResult<String> {
    let v = v.trim();
    if v.chars().count() > max {
        return Err(AppError::Validation(format!("{field} ist zu lang.")));
    }
    if v.chars().any(|c| c.is_control()) {
        return Err(AppError::Validation(format!("{field} enthält unzulässige Zeichen.")));
    }
    Ok(v.to_string())
}

fn check_address(a: &str) -> AppResult<String> {
    let a = clean_text(a, 320, "Die Adresse")?.to_lowercase();
    a.parse::<lettre::Address>().map_err(|_| AppError::Validation(format!("„{a}“ ist keine gültige E-Mail-Adresse.")))?;
    Ok(a)
}

fn check_ids(ids: &[i64]) -> AppResult<()> {
    if ids.is_empty() || ids.len() > 1000 {
        return Err(AppError::Validation("Ungültige Auswahl.".into()));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Später erinnern
// ---------------------------------------------------------------------------

/// Stellt Nachrichten bis `until` zurück (None = sofort zurückholen). Nur lokal; auf dem
/// Server bleibt die Nachricht unverändert im Ordner.
#[tauri::command]
pub async fn snooze_messages(app: AppHandle, state: State<'_, AppState>, message_ids: Vec<i64>, until: Option<i64>) -> AppResult<()> {
    check_ids(&message_ids)?;
    let now = db::now();
    if let Some(u) = until {
        if u <= now || u > now + MAX_SNOOZE_SECS {
            return Err(AppError::Validation("Bitte einen Zeitpunkt in der Zukunft (höchstens zwei Jahre) wählen.".into()));
        }
    }
    let ids = message_ids.clone();
    let accounts: Vec<i64> = state
        .db
        .call(move |c| {
            store::set_snooze(c, &ids, until)?;
            let mut a = Vec::new();
            for id in &ids {
                if let Ok(m) = db::get_message(c, *id) {
                    a.push(m.account_id);
                }
            }
            Ok(a)
        })
        .await?;
    let mut accounts = accounts;
    accounts.sort_unstable();
    accounts.dedup();
    for a in accounts {
        sync::emit_changed(&app, a, None);
    }
    Ok(())
}

#[tauri::command]
pub async fn list_snoozed(state: State<'_, AppState>) -> AppResult<Vec<SnoozedMessage>> {
    state.db.call(|c| store::list_snoozed(c)).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalCounts {
    snoozed: i64,
    unindexed_attachments: i64,
}

#[tauri::command]
pub async fn local_counts(state: State<'_, AppState>) -> AppResult<LocalCounts> {
    state
        .db
        .call(|c| Ok(LocalCounts { snoozed: store::snoozed_count(c)?, unindexed_attachments: store::unindexed_attachment_count(c)? }))
        .await
}

// ---------------------------------------------------------------------------
// Anhangsbereich
// ---------------------------------------------------------------------------

const KINDS: &[&str] = &["pdf", "image", "document", "spreadsheet", "presentation", "archive", "audio", "video", "calendar", "email", "other"];

#[tauri::command]
pub async fn list_attachments(
    state: State<'_, AppState>,
    account_id: Option<i64>,
    address: Option<String>,
    text: Option<String>,
    kind: Option<String>,
) -> AppResult<Vec<AttachmentEntry>> {
    let text = text.map(|t| clean_text(&t, 200, "Der Suchbegriff")).transpose()?.filter(|t| !t.is_empty());
    let address = address.map(|a| check_address(&a)).transpose()?;
    if let Some(k) = kind.as_deref() {
        if !KINDS.contains(&k) {
            return Err(AppError::Validation("Unbekannter Dateityp.".into()));
        }
    }
    state
        .db
        .call(move |c| {
            store::list_attachments(
                c,
                &store::AttachmentQuery {
                    account_id,
                    address: address.as_deref(),
                    text: text.as_deref(),
                    kind: kind.as_deref(),
                    limit: 3000,
                },
            )
        })
        .await
}

// ---------------------------------------------------------------------------
// Newsletter und Absender
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_newsletters(state: State<'_, AppState>) -> AppResult<Vec<Newsletter>> {
    state.db.call(|c| store::newsletters(c)).await
}

/// "mute" (neue Mails automatisch als gelesen), "block" (neue Mails in den Spam-Ordner) oder "none".
#[tauri::command]
pub async fn set_sender_state(state: State<'_, AppState>, address: String, sender_state: String) -> AppResult<()> {
    let address = check_address(&address)?;
    if !["mute", "block", "none"].contains(&sender_state.as_str()) {
        return Err(AppError::Validation("Unbekannte Aktion.".into()));
    }
    state.db.call(move |c| store::set_sender_rule(c, &address, &sender_state)).await
}

/// Massenaktion für alle vorhandenen Mails eines Absenders: "read", "trash", "archive" oder "move".
/// Liefert die Anzahl betroffener Nachrichten.
#[tauri::command]
pub async fn sender_bulk_action(
    app: AppHandle,
    state: State<'_, AppState>,
    address: String,
    action: String,
    target_folder_id: Option<i64>,
) -> AppResult<usize> {
    let address = check_address(&address)?;
    let target = match (action.as_str(), target_folder_id) {
        ("move", Some(t)) => Some(sync::folder(&state, t).await?),
        ("move", None) => return Err(AppError::Validation("Bitte einen Zielordner wählen.".into())),
        ("read" | "trash" | "archive", _) => None,
        _ => return Err(AppError::Validation("Unbekannte Aktion.".into())),
    };
    let account_filter = target.as_ref().map(|t| t.account_id);
    let rows = state.db.call(move |c| store::message_ids_from(c, &address, account_filter)).await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let mut by_account: BTreeMap<i64, Vec<(i64, i64)>> = BTreeMap::new();
    for (id, folder, account) in rows {
        by_account.entry(account).or_default().push((id, folder));
    }
    let mut n = 0;
    for (account_id, list) in by_account {
        let ids: Vec<i64> = list.iter().map(|(id, _)| *id).collect();
        match action.as_str() {
            "read" => crate::commands::set_seen(app.clone(), state.clone(), ids.clone(), true).await?,
            "trash" => {
                // Nachrichten, die schon im Papierkorb liegen, sind ausgeschlossen
                crate::commands::delete_messages(app.clone(), state.clone(), ids.clone(), false).await?
            }
            "archive" => {
                let archive = state
                    .db
                    .call(move |c| match db::folder_by_role(c, account_id, "archive")? {
                        Some(f) => Ok(Some(f)),
                        None => db::folder_by_role(c, account_id, "all"),
                    })
                    .await?;
                let Some(archive) = archive else { continue };
                let move_ids: Vec<i64> = list.iter().filter(|(_, f)| *f != archive.id).map(|(id, _)| *id).collect();
                if move_ids.is_empty() {
                    continue;
                }
                crate::commands::move_messages(app.clone(), state.clone(), move_ids.clone(), archive.id).await?;
                n += move_ids.len();
                continue;
            }
            _ => {
                let t = target.as_ref().map(|t| t.id).unwrap_or_default();
                let move_ids: Vec<i64> = list.iter().filter(|(_, f)| *f != t).map(|(id, _)| *id).collect();
                if move_ids.is_empty() {
                    continue;
                }
                crate::commands::move_messages(app.clone(), state.clone(), move_ids.clone(), t).await?;
                n += move_ids.len();
                continue;
            }
        }
        n += ids.len();
    }
    Ok(n)
}

// ---------------------------------------------------------------------------
// Regeln
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleInput {
    account_id: Option<i64>,
    field: String,
    op: String,
    value: String,
    action: String,
    target_folder_id: Option<i64>,
}

#[tauri::command]
pub async fn list_rules(state: State<'_, AppState>) -> AppResult<Vec<Rule>> {
    state.db.call(|c| store::list_rules(c)).await
}

#[tauri::command]
pub async fn add_rule(state: State<'_, AppState>, input: RuleInput) -> AppResult<i64> {
    if !store::FIELDS.contains(&input.field.as_str()) || !store::OPS.contains(&input.op.as_str()) || !store::ACTIONS.contains(&input.action.as_str()) {
        return Err(AppError::Validation("Ungültige Regel.".into()));
    }
    let value = clean_text(&input.value, 200, "Der Wert")?;
    if value.is_empty() {
        return Err(AppError::Validation("Bitte einen Wert für die Bedingung eingeben.".into()));
    }
    if let Some(a) = input.account_id {
        sync::account(&state, a).await?;
    }
    let target = if input.action == "move" {
        let (Some(a), Some(t)) = (input.account_id, input.target_folder_id) else {
            return Err(AppError::Validation("Zum Verschieben bitte ein Konto und einen Zielordner wählen.".into()));
        };
        let f = sync::folder(&state, t).await?;
        if f.account_id != a || !f.selectable {
            return Err(AppError::Validation("Der Zielordner gehört nicht zu diesem Konto.".into()));
        }
        Some(t)
    } else {
        None
    };
    state
        .db
        .call(move |c| {
            store::insert_rule(
                c,
                &store::NewRule {
                    account_id: input.account_id,
                    kind: "rule",
                    field: &input.field,
                    op: &input.op,
                    value: &value,
                    action: &input.action,
                    target_folder_id: target,
                },
            )
        })
        .await
}

#[tauri::command]
pub async fn set_rule_enabled(state: State<'_, AppState>, rule_id: i64, enabled: bool) -> AppResult<()> {
    state.db.call(move |c| store::set_rule_enabled(c, rule_id, enabled)).await
}

#[tauri::command]
pub async fn delete_rule(state: State<'_, AppState>, rule_id: i64) -> AppResult<()> {
    state.db.call(move |c| store::delete_rule(c, rule_id)).await
}

/// Wendet alle aktiven Regeln auf die neuesten Nachrichten im Posteingang an.
#[tauri::command]
pub async fn apply_rules_now(app: AppHandle, state: State<'_, AppState>, account_id: Option<i64>) -> AppResult<usize> {
    let rows = state.db.call(move |c| store::inbox_message_ids(c, account_id, 1000)).await?;
    let mut by_account: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for (id, a) in rows {
        by_account.entry(a).or_default().push(id);
    }
    let mut n = 0;
    for (a, ids) in by_account {
        n += crate::rules::apply(&app, a, ids).await?;
    }
    Ok(n)
}

// ---------------------------------------------------------------------------
// Identitäten
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityInput {
    id: Option<i64>,
    account_id: i64,
    name: String,
    email: String,
    signature: String,
    is_default: bool,
}

#[tauri::command]
pub async fn list_identities(state: State<'_, AppState>) -> AppResult<Vec<Identity>> {
    state.db.call(|c| store::list_identities(c)).await
}

#[tauri::command]
pub async fn save_identity(state: State<'_, AppState>, input: IdentityInput) -> AppResult<i64> {
    sync::account(&state, input.account_id).await?;
    let name = clean_text(&input.name, 200, "Der Name")?;
    let email = check_address(&input.email)?;
    let signature = input.signature.replace("\r\n", "\n");
    if signature.chars().count() > 5000 {
        return Err(AppError::Validation("Die Signatur ist zu lang (höchstens 5000 Zeichen).".into()));
    }
    if signature.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(AppError::Validation("Die Signatur enthält unzulässige Zeichen.".into()));
    }
    if let Some(id) = input.id {
        let existing = state.db.call(move |c| store::get_identity(c, id)).await?;
        if existing.account_id != input.account_id {
            return Err(AppError::Validation("Die Identität gehört zu einem anderen Konto.".into()));
        }
    }
    state
        .db
        .call(move |c| store::save_identity(c, input.id, input.account_id, &name, &email, &signature, input.is_default))
        .await
}

#[tauri::command]
pub async fn delete_identity(state: State<'_, AppState>, identity_id: i64) -> AppResult<()> {
    state.db.call(move |c| store::delete_identity(c, identity_id)).await
}

// ---------------------------------------------------------------------------
// Favoriten
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_favorites(state: State<'_, AppState>) -> AppResult<Vec<Favorite>> {
    state.db.call(|c| store::list_favorites(c)).await
}

#[tauri::command]
pub async fn set_favorite(state: State<'_, AppState>, address: String, name: String, favorite: bool) -> AppResult<()> {
    let address = check_address(&address)?;
    let name = clean_text(&name, 200, "Der Name")?;
    state.db.call(move |c| store::set_favorite(c, &address, &name, favorite)).await
}

#[tauri::command]
pub async fn messages_for_address(state: State<'_, AppState>, address: String) -> AppResult<Vec<MessageSummary>> {
    let address = check_address(&address)?;
    state.db.call(move |c| store::messages_for_address(c, &address, 1000)).await
}

// ---------------------------------------------------------------------------
// Datenschutzübersicht
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn privacy_report(app: AppHandle, message_id: i64) -> AppResult<PrivacyReport> {
    let raw = sync::load_raw(&app, message_id).await?;
    tauri::async_runtime::spawn_blocking(move || privacy::analyze(&raw))
        .await
        .map_err(|_| AppError::Io("Die Analyse ist fehlgeschlagen.".into()))
}
