//! Lokale Komfortfunktionen in SQLite: Später erinnern, Anhangsverzeichnis, Newsletter,
//! lokale Regeln (inkl. stummgeschaltete/blockierte Absender), Identitäten und Favoriten.
//! Nichts davon verlässt das Gerät.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::db::{escape_like, now, summary_from_row, MessageSummary, SUMMARY_COLS};
use crate::error::{AppError, AppResult};

// ---------------------------------------------------------------------------
// Später erinnern
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnoozedMessage {
    #[serde(flatten)]
    pub message: MessageSummary,
    pub until: i64,
}

pub fn set_snooze(c: &Connection, ids: &[i64], until: Option<i64>) -> AppResult<()> {
    for id in ids {
        c.execute("UPDATE messages SET snoozed_until = ?2 WHERE id = ?1", params![id, until])?;
    }
    Ok(())
}

pub fn list_snoozed(c: &Connection) -> AppResult<Vec<SnoozedMessage>> {
    let sql = format!(
        "SELECT {SUMMARY_COLS}, snoozed_until FROM messages WHERE snoozed_until IS NOT NULL ORDER BY snoozed_until ASC LIMIT 2000"
    );
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map([], |r| Ok(SnoozedMessage { message: summary_from_row(r)?, until: r.get(17)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Fällige Erinnerungen: (Nachrichten-ID, Konto)
pub fn due_snoozes(c: &Connection, at: i64) -> AppResult<Vec<(i64, i64)>> {
    let mut stmt = c.prepare("SELECT id, account_id FROM messages WHERE snoozed_until IS NOT NULL AND snoozed_until <= ?1")?;
    let rows = stmt.query_map([at], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn snoozed_count(c: &Connection) -> AppResult<i64> {
    Ok(c.query_row("SELECT COUNT(*) FROM messages WHERE snoozed_until IS NOT NULL", [], |r| r.get(0))?)
}

// ---------------------------------------------------------------------------
// Anhangsverzeichnis
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentEntry {
    pub message_id: i64,
    pub account_id: i64,
    pub folder_id: i64,
    pub index: i64,
    pub filename: String,
    pub mime_type: String,
    pub size: i64,
    pub kind: &'static str,
    pub date: i64,
    pub from_name: String,
    pub from_addr: String,
    pub subject: String,
}

/// Grobe Einordnung für den Filter im Anhangsbereich.
pub fn attachment_kind(mime: &str, filename: &str) -> &'static str {
    let ext = filename.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let m = mime.to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => return "pdf",
        "doc" | "docx" | "docm" | "odt" | "rtf" | "txt" | "pages" | "md" => return "document",
        "xls" | "xlsx" | "xlsm" | "ods" | "csv" | "numbers" => return "spreadsheet",
        "ppt" | "pptx" | "pptm" | "odp" | "key" => return "presentation",
        "zip" | "rar" | "7z" | "gz" | "tar" | "tgz" | "bz2" | "xz" => return "archive",
        "ics" | "vcs" => return "calendar",
        "eml" | "msg" => return "email",
        _ => {}
    }
    if m == "application/pdf" {
        "pdf"
    } else if m.starts_with("image/") {
        "image"
    } else if m.starts_with("audio/") {
        "audio"
    } else if m.starts_with("video/") {
        "video"
    } else if m == "message/rfc822" {
        "email"
    } else if m == "text/calendar" {
        "calendar"
    } else if m.contains("zip") || m.contains("compressed") {
        "archive"
    } else if m.contains("spreadsheet") || m.contains("excel") {
        "spreadsheet"
    } else if m.contains("presentation") || m.contains("powerpoint") {
        "presentation"
    } else if m.contains("word") || m.contains("opendocument.text") || m.starts_with("text/") {
        "document"
    } else {
        "other"
    }
}

pub struct AttachmentQuery<'a> {
    pub account_id: Option<i64>,
    pub address: Option<&'a str>,
    pub text: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub limit: u32,
}

pub fn list_attachments(c: &Connection, q: &AttachmentQuery<'_>) -> AppResult<Vec<AttachmentEntry>> {
    let text = q.text.map(|t| format!("%{}%", escape_like(t.trim())));
    let addr = q.address.map(|a| a.trim().to_lowercase());
    let mut stmt = c.prepare(
        "SELECT a.message_id, m.account_id, m.folder_id, a.idx, a.filename, a.mime_type, a.size,
                m.date, m.from_name, m.from_addr, m.subject
         FROM attachments a JOIN messages m ON m.id = a.message_id
         JOIN folders f ON f.id = m.folder_id
         WHERE (?1 IS NULL OR m.account_id = ?1)
           AND (?2 IS NULL OR lower(m.from_addr) = ?2 OR lower(m.to_json) LIKE '%\"' || ?2 || '\"%')
           AND (?3 IS NULL OR a.filename LIKE ?3 ESCAPE '\\' OR m.subject LIKE ?3 ESCAPE '\\'
                OR m.from_name LIKE ?3 ESCAPE '\\' OR m.from_addr LIKE ?3 ESCAPE '\\')
           AND coalesce(f.role, '') NOT IN ('trash', 'junk')
         ORDER BY m.date DESC, a.idx ASC
         LIMIT 20000",
    )?;
    let rows = stmt.query_map(params![q.account_id, addr, text], |r| {
        let filename: String = r.get(4)?;
        let mime: String = r.get(5)?;
        Ok(AttachmentEntry {
            message_id: r.get(0)?,
            account_id: r.get(1)?,
            folder_id: r.get(2)?,
            index: r.get(3)?,
            kind: attachment_kind(&mime, &filename),
            filename,
            mime_type: mime,
            size: r.get(6)?,
            date: r.get(7)?,
            from_name: r.get(8)?,
            from_addr: r.get(9)?,
            subject: r.get(10)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let e = row?;
        if q.kind.map_or(true, |k| k == e.kind) {
            out.push(e);
            if out.len() >= q.limit as usize {
                break;
            }
        }
    }
    Ok(out)
}

/// Anzahl Nachrichten mit Anhangskennzeichen, deren Anhänge noch nicht verzeichnet sind.
pub fn unindexed_attachment_count(c: &Connection) -> AppResult<i64> {
    Ok(c.query_row(
        "SELECT COUNT(*) FROM messages m WHERE has_attachments = 1
           AND NOT EXISTS (SELECT 1 FROM attachments a WHERE a.message_id = m.id)",
        [],
        |r| r.get(0),
    )?)
}

// ---------------------------------------------------------------------------
// Newsletter und Absender
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Newsletter {
    pub address: String,
    pub name: String,
    pub count: i64,
    pub unread: i64,
    pub last_date: i64,
    /// Abmeldeziele (nur https: und mailto:)
    pub unsubscribe: Vec<String>,
    pub list_id: Option<String>,
    pub muted: bool,
    pub blocked: bool,
}

pub fn newsletters(c: &Connection) -> AppResult<Vec<Newsletter>> {
    let mut stmt = c.prepare(
        "SELECT lower(m.from_addr), m.from_name, m.date, m.seen, m.list_unsubscribe, m.list_id
         FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE (m.list_unsubscribe IS NOT NULL OR m.list_id IS NOT NULL) AND m.from_addr <> ''
           AND coalesce(f.role, '') NOT IN ('sent', 'drafts')
         ORDER BY m.date DESC",
    )?;
    let senders = sender_rule_map(c)?;
    let mut map: HashMap<String, Newsletter> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)? != 0,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<String>>(5)?,
        ))
    })?;
    for row in rows {
        let (addr, name, date, seen, unsub, list_id) = row?;
        let e = map.entry(addr.clone()).or_insert_with(|| {
            order.push(addr.clone());
            let rule = senders.get(&addr).map(String::as_str);
            Newsletter {
                address: addr.clone(),
                name: name.clone(),
                count: 0,
                unread: 0,
                last_date: date,
                unsubscribe: vec![],
                list_id: None,
                muted: rule == Some("mute"),
                blocked: rule == Some("block"),
            }
        });
        e.count += 1;
        if !seen {
            e.unread += 1;
        }
        if e.unsubscribe.is_empty() {
            if let Some(u) = unsub.as_deref() {
                e.unsubscribe = crate::mime::unsubscribe_targets(u);
            }
        }
        if e.list_id.is_none() {
            e.list_id = list_id;
        }
        if e.name.is_empty() {
            e.name = name;
        }
    }
    Ok(order.into_iter().filter_map(|a| map.remove(&a)).collect())
}

/// Nachrichten eines Absenders: (ID, Ordner, Konto)
pub fn message_ids_from(c: &Connection, address: &str, account_id: Option<i64>) -> AppResult<Vec<(i64, i64, i64)>> {
    let mut stmt = c.prepare(
        "SELECT m.id, m.folder_id, m.account_id FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE lower(m.from_addr) = lower(?1) AND (?2 IS NULL OR m.account_id = ?2)
           AND coalesce(f.role, '') NOT IN ('trash', 'sent', 'drafts')
         LIMIT 5000",
    )?;
    let rows = stmt.query_map(params![address, account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ---------------------------------------------------------------------------
// Lokale Regeln
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: i64,
    /// None = alle Konten
    pub account_id: Option<i64>,
    /// "rule", "mute" (stummgeschalteter Absender) oder "block" (blockierter Absender)
    pub kind: String,
    /// "from", "to", "subject" oder "domain"
    pub field: String,
    /// "contains" oder "equals"
    pub op: String,
    pub value: String,
    /// "read", "flag", "move", "archive", "junk", "trash"
    pub action: String,
    pub target_folder_id: Option<i64>,
    pub enabled: bool,
    pub created_at: i64,
}

pub const FIELDS: &[&str] = &["from", "to", "subject", "domain"];
pub const OPS: &[&str] = &["contains", "equals"];
pub const ACTIONS: &[&str] = &["read", "flag", "move", "archive", "junk", "trash"];

fn rule_from_row(r: &rusqlite::Row) -> rusqlite::Result<Rule> {
    Ok(Rule {
        id: r.get(0)?,
        account_id: r.get(1)?,
        kind: r.get(2)?,
        field: r.get(3)?,
        op: r.get(4)?,
        value: r.get(5)?,
        action: r.get(6)?,
        target_folder_id: r.get(7)?,
        enabled: r.get::<_, i64>(8)? != 0,
        created_at: r.get(9)?,
    })
}

const RULE_COLS: &str = "id, account_id, kind, field, op, value, action, target_folder_id, enabled, created_at";

pub fn list_rules(c: &Connection) -> AppResult<Vec<Rule>> {
    let mut stmt = c.prepare(&format!("SELECT {RULE_COLS} FROM rules ORDER BY id"))?;
    let rows = stmt.query_map([], rule_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn active_rules(c: &Connection, account_id: i64) -> AppResult<Vec<Rule>> {
    let mut stmt = c.prepare(&format!(
        "SELECT {RULE_COLS} FROM rules WHERE enabled = 1 AND (account_id IS NULL OR account_id = ?1) ORDER BY id"
    ))?;
    let rows = stmt.query_map([account_id], rule_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub struct NewRule<'a> {
    pub account_id: Option<i64>,
    pub kind: &'a str,
    pub field: &'a str,
    pub op: &'a str,
    pub value: &'a str,
    pub action: &'a str,
    pub target_folder_id: Option<i64>,
}

pub fn insert_rule(c: &Connection, r: &NewRule<'_>) -> AppResult<i64> {
    c.execute(
        "INSERT INTO rules (account_id, kind, field, op, value, action, target_folder_id, enabled, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8)",
        params![r.account_id, r.kind, r.field, r.op, r.value, r.action, r.target_folder_id, now()],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn set_rule_enabled(c: &Connection, id: i64, enabled: bool) -> AppResult<()> {
    let n = c.execute("UPDATE rules SET enabled = ?2 WHERE id = ?1", params![id, enabled as i64])?;
    if n == 0 {
        return Err(AppError::NotFound("Regel".into()));
    }
    Ok(())
}

pub fn delete_rule(c: &Connection, id: i64) -> AppResult<()> {
    c.execute("DELETE FROM rules WHERE id = ?1", [id])?;
    Ok(())
}

/// Stummgeschaltete/blockierte Absender: Adresse (klein) → "mute"/"block"
pub fn sender_rule_map(c: &Connection) -> AppResult<HashMap<String, String>> {
    let mut stmt = c.prepare("SELECT lower(value), kind FROM rules WHERE kind IN ('mute', 'block') AND enabled = 1")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Setzt den Absenderstatus: "mute", "block" oder "none" (aufheben).
pub fn set_sender_rule(c: &Connection, address: &str, state: &str) -> AppResult<()> {
    c.execute("DELETE FROM rules WHERE kind IN ('mute', 'block') AND lower(value) = lower(?1)", [address])?;
    let action = match state {
        "mute" => "read",
        "block" => "junk",
        _ => return Ok(()),
    };
    insert_rule(
        c,
        &NewRule { account_id: None, kind: state, field: "from", op: "equals", value: address, action, target_folder_id: None },
    )?;
    Ok(())
}

/// Posteingangsnachrichten (neueste zuerst), auf die „Regeln jetzt anwenden“ wirkt.
pub fn inbox_message_ids(c: &Connection, account_id: Option<i64>, limit: u32) -> AppResult<Vec<(i64, i64)>> {
    let mut stmt = c.prepare(
        "SELECT m.id, m.account_id FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE f.role = 'inbox' AND (?1 IS NULL OR m.account_id = ?1) AND m.snoozed_until IS NULL
         ORDER BY m.date DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![account_id, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

// ---------------------------------------------------------------------------
// Identitäten
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub id: i64,
    pub account_id: i64,
    pub name: String,
    pub email: String,
    pub signature: String,
    pub is_default: bool,
}

fn identity_from_row(r: &rusqlite::Row) -> rusqlite::Result<Identity> {
    Ok(Identity {
        id: r.get(0)?,
        account_id: r.get(1)?,
        name: r.get(2)?,
        email: r.get(3)?,
        signature: r.get(4)?,
        is_default: r.get::<_, i64>(5)? != 0,
    })
}

pub fn list_identities(c: &Connection) -> AppResult<Vec<Identity>> {
    let mut stmt =
        c.prepare("SELECT id, account_id, name, email, signature, is_default FROM identities ORDER BY account_id, id")?;
    let rows = stmt.query_map([], identity_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get_identity(c: &Connection, id: i64) -> AppResult<Identity> {
    c.query_row("SELECT id, account_id, name, email, signature, is_default FROM identities WHERE id = ?1", [id], identity_from_row)
        .optional()?
        .ok_or_else(|| AppError::NotFound("Identität".into()))
}

pub fn save_identity(
    c: &mut Connection,
    id: Option<i64>,
    account_id: i64,
    name: &str,
    email: &str,
    signature: &str,
    is_default: bool,
) -> AppResult<i64> {
    let tx = c.transaction()?;
    if is_default {
        tx.execute("UPDATE identities SET is_default = 0 WHERE account_id = ?1", [account_id])?;
    }
    let id = match id {
        Some(id) => {
            let n = tx.execute(
                "UPDATE identities SET name = ?3, email = ?4, signature = ?5, is_default = ?6 WHERE id = ?1 AND account_id = ?2",
                params![id, account_id, name, email, signature, is_default as i64],
            )?;
            if n == 0 {
                return Err(AppError::NotFound("Identität".into()));
            }
            id
        }
        None => {
            tx.execute(
                "INSERT INTO identities (account_id, name, email, signature, is_default) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![account_id, name, email, signature, is_default as i64],
            )?;
            tx.last_insert_rowid()
        }
    };
    tx.commit()?;
    Ok(id)
}

pub fn delete_identity(c: &Connection, id: i64) -> AppResult<()> {
    c.execute("DELETE FROM identities WHERE id = ?1", [id])?;
    c.execute("UPDATE drafts SET identity_id = NULL WHERE identity_id = ?1", [id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Favoriten
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Favorite {
    pub address: String,
    pub name: String,
    pub unread: i64,
    pub last_date: Option<i64>,
}

pub fn list_favorites(c: &Connection) -> AppResult<Vec<Favorite>> {
    let mut stmt = c.prepare(
        "SELECT fav.address, fav.name,
                (SELECT COUNT(*) FROM messages m WHERE lower(m.from_addr) = lower(fav.address) AND m.seen = 0
                   AND m.snoozed_until IS NULL),
                (SELECT MAX(date) FROM messages m WHERE lower(m.from_addr) = lower(fav.address))
         FROM favorites fav ORDER BY fav.name COLLATE NOCASE, fav.address",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Favorite { address: r.get(0)?, name: r.get(1)?, unread: r.get(2)?, last_date: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_favorite(c: &Connection, address: &str, name: &str, on: bool) -> AppResult<()> {
    if on {
        c.execute(
            "INSERT INTO favorites (address, name, created_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(address) DO UPDATE SET name = CASE WHEN excluded.name <> '' THEN excluded.name ELSE name END",
            params![address, name, now()],
        )?;
    } else {
        c.execute("DELETE FROM favorites WHERE address = ?1", [address])?;
    }
    Ok(())
}

/// Nachrichten von oder an eine Adresse (alle Konten, ohne Papierkorb/Spam).
pub fn messages_for_address(c: &Connection, address: &str, limit: u32) -> AppResult<Vec<MessageSummary>> {
    let a = address.trim().to_lowercase();
    let sql = format!(
        "SELECT {} FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE (lower(m.from_addr) = ?1 OR lower(m.to_json) LIKE '%\"' || ?2 || '\"%' ESCAPE '\\'
                OR lower(m.cc_json) LIKE '%\"' || ?2 || '\"%' ESCAPE '\\')
           AND coalesce(f.role, '') NOT IN ('trash', 'junk') AND m.snoozed_until IS NULL
         ORDER BY m.date DESC LIMIT ?3",
        SUMMARY_COLS.split(", ").map(|col| format!("m.{col}")).collect::<Vec<_>>().join(", ")
    );
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map(params![a, escape_like(&a), limit as i64], summary_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(attachment_kind("application/octet-stream", "Rechnung.PDF"), "pdf");
        assert_eq!(attachment_kind("image/jpeg", "foto"), "image");
        assert_eq!(attachment_kind("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "x"), "spreadsheet");
        assert_eq!(attachment_kind("application/x-msdownload", "setup.exe"), "other");
    }
}
