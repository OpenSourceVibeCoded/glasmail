//! SQLite-Datenhaltung (rusqlite, gebündeltes SQLite). Konten, Ordner und Nachrichten
//! sind über Fremdschlüssel mit ON DELETE CASCADE getrennt; jede Nachricht gehört genau
//! zu einem Ordner eines Kontos. Geheimnisse werden hier nie gespeichert.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::providers::{AuthKind, Security, ServerConfig};

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    pub fn open(path: &Path) -> AppResult<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
        register_functions(&conn)?;
        migrate(&conn)?;
        Ok(Self { conn: Arc::new(Mutex::new(conn)) })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        register_functions(&conn)?;
        migrate(&conn)?;
        Ok(Self { conn: Arc::new(Mutex::new(conn)) })
    }

    /// Führt eine Datenbankoperation außerhalb der asynchronen Laufzeit aus.
    pub async fn call<F, R>(&self, f: F) -> AppResult<R>
    where
        F: FnOnce(&mut Connection) -> AppResult<R> + Send + 'static,
        R: Send + 'static,
    {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = conn
                .lock()
                .map_err(|_| AppError::Storage("Datenbankzugriff blockiert.".into()))?;
            f(&mut guard)
        })
        .await
        .map_err(|e| AppError::Storage(e.to_string()))?
    }
}

const SCHEMA_V1: &str = r#"
CREATE TABLE accounts (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    email           TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    provider        TEXT NOT NULL,
    imap_host       TEXT NOT NULL,
    imap_port       INTEGER NOT NULL,
    imap_security   TEXT NOT NULL,
    smtp_host       TEXT NOT NULL,
    smtp_port       INTEGER NOT NULL,
    smtp_security   TEXT NOT NULL,
    auth_kind       TEXT NOT NULL,
    imap_username   TEXT NOT NULL,
    smtp_username   TEXT NOT NULL,
    save_sent       INTEGER NOT NULL DEFAULT 1,
    created_at      INTEGER NOT NULL,
    UNIQUE(email, imap_host)
);

CREATE TABLE folders (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id      INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    name            TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    delimiter       TEXT,
    role            TEXT,
    selectable      INTEGER NOT NULL DEFAULT 1,
    uidvalidity     INTEGER,
    unread_count    INTEGER NOT NULL DEFAULT 0,
    total_count     INTEGER NOT NULL DEFAULT 0,
    last_sync       INTEGER,
    UNIQUE(account_id, name)
);

CREATE TABLE messages (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id      INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id       INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    uid             INTEGER NOT NULL,
    message_id_hdr  TEXT,
    in_reply_to     TEXT,
    references_hdr  TEXT,
    from_name       TEXT NOT NULL DEFAULT '',
    from_addr       TEXT NOT NULL DEFAULT '',
    to_json         TEXT NOT NULL DEFAULT '[]',
    cc_json         TEXT NOT NULL DEFAULT '[]',
    subject         TEXT NOT NULL DEFAULT '',
    preview         TEXT NOT NULL DEFAULT '',
    date            INTEGER NOT NULL DEFAULT 0,
    size            INTEGER NOT NULL DEFAULT 0,
    seen            INTEGER NOT NULL DEFAULT 0,
    flagged         INTEGER NOT NULL DEFAULT 0,
    answered        INTEGER NOT NULL DEFAULT 0,
    has_attachments INTEGER NOT NULL DEFAULT 0,
    body_loaded     INTEGER NOT NULL DEFAULT 0,
    body_text       TEXT,
    raw             BLOB,
    UNIQUE(folder_id, uid)
);
CREATE INDEX idx_messages_folder_date ON messages(folder_id, date DESC);
CREATE INDEX idx_messages_account ON messages(account_id);

CREATE TABLE drafts (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id      INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    to_field        TEXT NOT NULL DEFAULT '',
    cc_field        TEXT NOT NULL DEFAULT '',
    bcc_field       TEXT NOT NULL DEFAULT '',
    subject         TEXT NOT NULL DEFAULT '',
    body            TEXT NOT NULL DEFAULT '',
    in_reply_to     TEXT,
    references_hdr  TEXT,
    reply_to_message_id INTEGER,
    attachments_json TEXT NOT NULL DEFAULT '[]',
    updated_at      INTEGER NOT NULL
);
"#;

/// SQL-Hilfsfunktion `norm_subject(text)`: Betreff ohne Antwort-/Weiterleitungspräfixe,
/// damit „AW: Angebot“ beim Sortieren neben „Angebot“ steht.
fn register_functions(conn: &Connection) -> AppResult<()> {
    use rusqlite::functions::FunctionFlags;
    conn.create_scalar_function(
        "norm_subject",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let s: Option<String> = ctx.get(0)?;
            Ok(crate::util::normalize_subject(s.as_deref().unwrap_or("")).to_lowercase())
        },
    )?;
    Ok(())
}

/// Version 2: Exchange-Konten (EWS). Ordner und Nachrichten erhalten die Server-ID,
/// weil EWS keine IMAP-UIDs kennt; `uid` wird für EWS lokal fortlaufend vergeben.
const SCHEMA_V2: &str = r#"
ALTER TABLE accounts ADD COLUMN kind TEXT NOT NULL DEFAULT 'imap';
ALTER TABLE accounts ADD COLUMN ews_url TEXT;
ALTER TABLE folders ADD COLUMN remote_id TEXT;
ALTER TABLE messages ADD COLUMN remote_id TEXT;
CREATE INDEX idx_messages_remote ON messages(folder_id, remote_id);
"#;

/// v3: Kalender/Kontakte per CalDAV/CardDAV (Home-Collections und Benutzername)
const SCHEMA_V3: &str = r#"
ALTER TABLE accounts ADD COLUMN caldav_url TEXT;
ALTER TABLE accounts ADD COLUMN carddav_url TEXT;
ALTER TABLE accounts ADD COLUMN dav_username TEXT;
"#;

/// v4: lokale Komfortfunktionen. Alles bleibt auf diesem Gerät.
/// - Newsletter-Kopfzeilen, „Später erinnern“ (snoozed_until), Anhangsverzeichnis
/// - lokale Regeln (inkl. stummgeschaltete/blockierte Absender), Identitäten, Favoriten
const SCHEMA_V4: &str = r#"
ALTER TABLE messages ADD COLUMN list_unsubscribe TEXT;
ALTER TABLE messages ADD COLUMN list_id TEXT;
ALTER TABLE messages ADD COLUMN snoozed_until INTEGER;
ALTER TABLE drafts ADD COLUMN identity_id INTEGER;
CREATE INDEX idx_messages_snoozed ON messages(snoozed_until) WHERE snoozed_until IS NOT NULL;
CREATE INDEX idx_messages_from ON messages(from_addr COLLATE NOCASE);
CREATE TABLE attachments (
    message_id  INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    idx         INTEGER NOT NULL,
    filename    TEXT NOT NULL,
    mime_type   TEXT NOT NULL,
    size        INTEGER NOT NULL,
    PRIMARY KEY (message_id, idx)
);
CREATE TABLE rules (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id       INTEGER REFERENCES accounts(id) ON DELETE CASCADE,
    kind             TEXT NOT NULL DEFAULT 'rule',
    field            TEXT NOT NULL,
    op               TEXT NOT NULL,
    value            TEXT NOT NULL,
    action           TEXT NOT NULL,
    target_folder_id INTEGER REFERENCES folders(id) ON DELETE SET NULL,
    enabled          INTEGER NOT NULL DEFAULT 1,
    created_at       INTEGER NOT NULL
);
CREATE TABLE identities (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    email       TEXT NOT NULL,
    signature   TEXT NOT NULL DEFAULT '',
    is_default  INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE favorites (
    address     TEXT PRIMARY KEY COLLATE NOCASE,
    name        TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL
);
"#;

fn migrate(conn: &Connection) -> AppResult<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 1 {
        conn.execute_batch(&format!("BEGIN; {SCHEMA_V1} PRAGMA user_version = 1; COMMIT;"))?;
    }
    if version < 2 {
        conn.execute_batch(&format!("BEGIN; {SCHEMA_V2} PRAGMA user_version = 2; COMMIT;"))?;
    }
    if version < 3 {
        conn.execute_batch(&format!("BEGIN; {SCHEMA_V3} PRAGMA user_version = 3; COMMIT;"))?;
    }
    if version < 4 {
        conn.execute_batch(&format!("BEGIN; {SCHEMA_V4} PRAGMA user_version = 4; COMMIT;"))?;
    }
    Ok(())
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

// ---------------------------------------------------------------------------
// Konten
// ---------------------------------------------------------------------------

/// Art des Kontos: IMAP/SMTP oder Exchange Web Services.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AccountKind {
    Imap,
    Ews,
}

impl AccountKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AccountKind::Imap => "imap",
            AccountKind::Ews => "ews",
        }
    }
    fn parse(s: &str) -> Self {
        if s == "ews" {
            AccountKind::Ews
        } else {
            AccountKind::Imap
        }
    }
}

#[derive(Debug, Clone)]
pub struct AccountRow {
    pub id: i64,
    pub kind: AccountKind,
    /// Nur Exchange: EWS-Adresse (https://…/EWS/Exchange.asmx)
    pub ews_url: Option<String>,
    /// CalDAV: Home-Collection der Kalender (None = nicht verbunden)
    pub caldav_url: Option<String>,
    /// CardDAV: Home-Collection der Adressbücher (None = nicht verbunden)
    pub carddav_url: Option<String>,
    /// Benutzername für CalDAV/CardDAV
    pub dav_username: Option<String>,
    pub email: String,
    pub display_name: String,
    pub provider: String,
    pub imap: ServerConfig,
    pub smtp: ServerConfig,
    pub auth_kind: AuthKind,
    pub imap_username: String,
    pub smtp_username: String,
    pub save_sent: bool,
}

/// Konteninformationen, die an die Oberfläche gehen (ohne Zugangsdaten).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub id: i64,
    pub email: String,
    pub display_name: String,
    pub provider: String,
    pub auth_kind: AuthKind,
    pub kind: AccountKind,
    /// Kalender verfügbar (Exchange oder verbundenes CalDAV)
    pub has_calendar: bool,
    /// Kontakte verfügbar (Exchange oder verbundenes CardDAV)
    pub has_contacts: bool,
}

impl AccountRow {
    pub fn info(&self) -> AccountInfo {
        AccountInfo {
            id: self.id,
            kind: self.kind,
            email: self.email.clone(),
            display_name: self.display_name.clone(),
            provider: self.provider.clone(),
            auth_kind: self.auth_kind,
            has_calendar: self.kind == AccountKind::Ews || self.caldav_url.is_some(),
            has_contacts: self.kind == AccountKind::Ews || self.carddav_url.is_some(),
        }
    }
}

fn account_from_row(r: &Row) -> rusqlite::Result<(AccountRow, String, String, String)> {
    Ok((
        AccountRow {
            id: r.get("id")?,
            kind: AccountKind::parse(&r.get::<_, String>("kind")?),
            ews_url: r.get("ews_url")?,
            caldav_url: r.get("caldav_url")?,
            carddav_url: r.get("carddav_url")?,
            dav_username: r.get("dav_username")?,
            email: r.get("email")?,
            display_name: r.get("display_name")?,
            provider: r.get("provider")?,
            imap: ServerConfig {
                host: r.get("imap_host")?,
                port: r.get::<_, i64>("imap_port")? as u16,
                security: Security::Tls,
            },
            smtp: ServerConfig {
                host: r.get("smtp_host")?,
                port: r.get::<_, i64>("smtp_port")? as u16,
                security: Security::Tls,
            },
            auth_kind: AuthKind::Password,
            imap_username: r.get("imap_username")?,
            smtp_username: r.get("smtp_username")?,
            save_sent: r.get::<_, i64>("save_sent")? != 0,
        },
        r.get("imap_security")?,
        r.get("smtp_security")?,
        r.get("auth_kind")?,
    ))
}

fn finish_account(t: (AccountRow, String, String, String)) -> AppResult<AccountRow> {
    let (mut a, is, ss, ak) = t;
    a.imap.security = Security::parse(&is)?;
    a.smtp.security = Security::parse(&ss)?;
    a.auth_kind = AuthKind::parse(&ak)?;
    Ok(a)
}

pub struct NewAccount {
    pub kind: AccountKind,
    pub ews_url: Option<String>,
    pub email: String,
    pub display_name: String,
    pub provider: String,
    pub imap: ServerConfig,
    pub smtp: ServerConfig,
    pub auth_kind: AuthKind,
    pub imap_username: String,
    pub smtp_username: String,
    pub save_sent: bool,
}

pub fn insert_account(c: &Connection, a: &NewAccount) -> AppResult<i64> {
    let exists: Option<i64> = c
        .query_row(
            "SELECT id FROM accounts WHERE lower(email) = lower(?1) AND imap_host = ?2",
            params![a.email, a.imap.host],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_some() {
        return Err(AppError::Validation("Dieses Konto ist bereits eingerichtet.".into()));
    }
    c.execute(
        "INSERT INTO accounts (email, display_name, provider, imap_host, imap_port, imap_security,
            smtp_host, smtp_port, smtp_security, auth_kind, imap_username, smtp_username, save_sent, created_at,
            kind, ews_url)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            a.email,
            a.display_name,
            a.provider,
            a.imap.host,
            a.imap.port as i64,
            a.imap.security.as_str(),
            a.smtp.host,
            a.smtp.port as i64,
            a.smtp.security.as_str(),
            a.auth_kind.as_str(),
            a.imap_username,
            a.smtp_username,
            a.save_sent as i64,
            now(),
            a.kind.as_str(),
            a.ews_url
        ],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn list_accounts(c: &Connection) -> AppResult<Vec<AccountRow>> {
    let mut stmt = c.prepare("SELECT * FROM accounts ORDER BY id")?;
    let rows = stmt.query_map([], account_from_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(finish_account(r?)?);
    }
    Ok(out)
}

pub fn get_account(c: &Connection, id: i64) -> AppResult<AccountRow> {
    let t = c
        .query_row("SELECT * FROM accounts WHERE id = ?1", [id], account_from_row)
        .optional()?
        .ok_or_else(|| AppError::NotFound("Konto".into()))?;
    finish_account(t)
}

/// Speichert (oder löscht mit None) die CalDAV-/CardDAV-Verbindung eines Kontos.
pub fn set_dav(c: &Connection, id: i64, caldav: Option<&str>, carddav: Option<&str>, user: Option<&str>) -> AppResult<()> {
    c.execute(
        "UPDATE accounts SET caldav_url = ?2, carddav_url = ?3, dav_username = ?4 WHERE id = ?1",
        rusqlite::params![id, caldav, carddav, user],
    )?;
    Ok(())
}

pub fn delete_account(c: &Connection, id: i64) -> AppResult<()> {
    c.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Ordner
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfo {
    pub id: i64,
    pub account_id: i64,
    #[serde(skip)]
    pub name: String,
    pub display_name: String,
    pub delimiter: Option<String>,
    pub role: Option<String>,
    pub selectable: bool,
    #[serde(skip)]
    pub uidvalidity: Option<u32>,
    pub unread: i64,
    pub total: i64,
    pub last_sync: Option<i64>,
    /// Nur Exchange: FolderId auf dem Server
    #[serde(skip)]
    pub remote_id: Option<String>,
}

fn folder_from_row(r: &Row) -> rusqlite::Result<FolderInfo> {
    Ok(FolderInfo {
        id: r.get("id")?,
        account_id: r.get("account_id")?,
        name: r.get("name")?,
        display_name: r.get("display_name")?,
        delimiter: r.get("delimiter")?,
        role: r.get("role")?,
        selectable: r.get::<_, i64>("selectable")? != 0,
        uidvalidity: r.get::<_, Option<i64>>("uidvalidity")?.map(|v| v as u32),
        unread: r.get("unread_count")?,
        total: r.get("total_count")?,
        last_sync: r.get("last_sync")?,
        remote_id: r.get("remote_id")?,
    })
}

pub struct RemoteFolder {
    pub name: String,
    pub display_name: String,
    pub delimiter: Option<String>,
    pub role: Option<String>,
    pub selectable: bool,
    /// Nur Exchange: FolderId
    pub remote_id: Option<String>,
}

/// Gleicht die Ordnerliste mit dem Server ab; lokal entfernte Ordner verlieren ihre Nachrichten.
pub fn replace_folders(c: &mut Connection, account_id: i64, remote: &[RemoteFolder]) -> AppResult<()> {
    let tx = c.transaction()?;
    {
        let mut upsert = tx.prepare(
            "INSERT INTO folders (account_id, name, display_name, delimiter, role, selectable, remote_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(account_id, name) DO UPDATE SET
               display_name = excluded.display_name, delimiter = excluded.delimiter,
               role = excluded.role, selectable = excluded.selectable, remote_id = excluded.remote_id",
        )?;
        for f in remote {
            upsert.execute(params![
                account_id,
                f.name,
                f.display_name,
                f.delimiter,
                f.role,
                f.selectable as i64,
                f.remote_id
            ])?;
        }
        let names: HashSet<&str> = remote.iter().map(|f| f.name.as_str()).collect();
        let mut stmt = tx.prepare("SELECT id, name FROM folders WHERE account_id = ?1")?;
        let existing: Vec<(i64, String)> = stmt
            .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (id, name) in existing {
            if !names.contains(name.as_str()) {
                tx.execute("DELETE FROM folders WHERE id = ?1", [id])?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn list_folders(c: &Connection, account_id: i64) -> AppResult<Vec<FolderInfo>> {
    let mut stmt = c.prepare("SELECT * FROM folders WHERE account_id = ?1 ORDER BY name")?;
    let rows = stmt.query_map([account_id], folder_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get_folder(c: &Connection, id: i64) -> AppResult<FolderInfo> {
    c.query_row("SELECT * FROM folders WHERE id = ?1", [id], folder_from_row)
        .optional()?
        .ok_or_else(|| AppError::NotFound("Ordner".into()))
}

pub fn folder_by_role(c: &Connection, account_id: i64, role: &str) -> AppResult<Option<FolderInfo>> {
    Ok(c.query_row(
        "SELECT * FROM folders WHERE account_id = ?1 AND role = ?2 AND selectable = 1 LIMIT 1",
        params![account_id, role],
        folder_from_row,
    )
    .optional()?)
}

pub fn set_folder_counts(c: &Connection, folder_id: i64, total: u32, unread: u32) -> AppResult<()> {
    c.execute(
        "UPDATE folders SET total_count = ?2, unread_count = ?3 WHERE id = ?1",
        params![folder_id, total as i64, unread as i64],
    )?;
    Ok(())
}

pub fn set_folder_synced(c: &Connection, folder_id: i64, uidvalidity: u32) -> AppResult<()> {
    c.execute(
        "UPDATE folders SET uidvalidity = ?2, last_sync = ?3 WHERE id = ?1",
        params![folder_id, uidvalidity as i64, now()],
    )?;
    Ok(())
}

/// UIDVALIDITY hat sich geändert: alle lokalen UIDs dieses Ordners sind ungültig.
pub fn clear_folder_messages(c: &Connection, folder_id: i64) -> AppResult<()> {
    c.execute("DELETE FROM messages WHERE folder_id = ?1", [folder_id])?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Nachrichten
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EmailAddr {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub id: i64,
    pub account_id: i64,
    pub folder_id: i64,
    pub from_name: String,
    pub from_addr: String,
    /// Empfänger (An) als Anzeigetext, z. B. für den Gesendet-Ordner.
    pub to_display: String,
    pub subject: String,
    pub preview: String,
    pub date: i64,
    pub size: i64,
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub has_attachments: bool,
    /// Kopfzeilen für die Unterhaltungsansicht (Message-ID, In-Reply-To, References).
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
}

pub const SUMMARY_COLS: &str = "id, account_id, folder_id, from_name, from_addr, subject, preview, date, seen, flagged, answered, has_attachments, to_json, size, message_id_hdr, in_reply_to, references_hdr";

fn to_display(json: &str) -> String {
    let list: Vec<EmailAddr> = serde_json::from_str(json).unwrap_or_default();
    list.iter()
        .map(|a| if a.name.trim().is_empty() { a.address.clone() } else { a.name.clone() })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn summary_from_row(r: &Row) -> rusqlite::Result<MessageSummary> {
    Ok(MessageSummary {
        id: r.get(0)?,
        account_id: r.get(1)?,
        folder_id: r.get(2)?,
        from_name: r.get(3)?,
        from_addr: r.get(4)?,
        subject: r.get(5)?,
        preview: r.get(6)?,
        date: r.get(7)?,
        seen: r.get::<_, i64>(8)? != 0,
        flagged: r.get::<_, i64>(9)? != 0,
        answered: r.get::<_, i64>(10)? != 0,
        has_attachments: r.get::<_, i64>(11)? != 0,
        to_display: to_display(&r.get::<_, String>(12)?),
        size: r.get(13)?,
        message_id: r.get(14)?,
        in_reply_to: r.get(15)?,
        references: r.get(16)?,
    })
}

/// Sortierfeld der Nachrichtenliste. Nur diese festen Werte werden in SQL übersetzt.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    #[default]
    Date,
    From,
    To,
    Subject,
    Size,
    Flagged,
    Attachments,
    Unread,
}

/// Filter der Nachrichtenliste.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ListFilter {
    #[default]
    All,
    Unread,
    Flagged,
    Attachments,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListQuery {
    pub sort: SortKey,
    pub descending: bool,
    pub filter: ListFilter,
}

impl ListQuery {
    pub fn order_by(&self) -> String {
        let key = match self.sort {
            SortKey::Date => "date",
            SortKey::From => "coalesce(nullif(trim(from_name), ''), from_addr) COLLATE NOCASE",
            SortKey::To => {
                "coalesce(nullif(trim(json_extract(to_json, '$[0].name')), ''), json_extract(to_json, '$[0].address'), '') COLLATE NOCASE"
            }
            SortKey::Subject => "norm_subject(subject)",
            SortKey::Size => "size",
            SortKey::Flagged => "flagged",
            SortKey::Attachments => "has_attachments",
            SortKey::Unread => "(1 - seen)",
        };
        let dir = if self.descending { "DESC" } else { "ASC" };
        format!("{key} {dir}, date DESC, id DESC")
    }

    pub fn filter_sql(&self) -> &'static str {
        match self.filter {
            ListFilter::All => "1",
            ListFilter::Unread => "seen = 0",
            ListFilter::Flagged => "flagged = 1",
            ListFilter::Attachments => "has_attachments = 1",
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Flags {
    pub seen: bool,
    pub flagged: bool,
    pub answered: bool,
    pub deleted: bool,
}

pub struct NewMessage {
    pub uid: u32,
    /// Nur Exchange: ItemId
    pub remote_id: Option<String>,
    pub message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub from: EmailAddr,
    pub to: Vec<EmailAddr>,
    pub cc: Vec<EmailAddr>,
    pub subject: String,
    pub date: i64,
    pub size: u32,
    pub flags: Flags,
    pub has_attachments: bool,
    pub list: crate::mime::ListHeaders,
    /// Anhänge laut BODYSTRUCTURE (IMAP); None = unbekannt
    pub attachments: Option<Vec<IndexedAttachment>>,
}

/// Eintrag im lokalen Anhangsverzeichnis.
#[derive(Debug, Clone)]
pub struct IndexedAttachment {
    pub index: usize,
    pub filename: String,
    pub mime_type: String,
    pub size: u64,
}

fn replace_attachments(tx: &Connection, message_id: i64, list: &[IndexedAttachment]) -> AppResult<()> {
    tx.execute("DELETE FROM attachments WHERE message_id = ?1", [message_id])?;
    let mut stmt = tx.prepare(
        "INSERT OR REPLACE INTO attachments (message_id, idx, filename, mime_type, size) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for a in list.iter().take(200) {
        let name: String = a.filename.chars().filter(|c| !c.is_control()).take(300).collect();
        stmt.execute(params![message_id, a.index as i64, name, a.mime_type, a.size as i64])?;
    }
    Ok(())
}

/// Fügt neue Nachrichten ein und liefert die IDs der tatsächlich neuen Zeilen.
pub fn insert_messages(c: &mut Connection, account_id: i64, folder_id: i64, msgs: &[NewMessage]) -> AppResult<Vec<i64>> {
    let tx = c.transaction()?;
    let mut new_ids = Vec::new();
    {
        let mut stmt = tx.prepare(
            "INSERT OR IGNORE INTO messages (account_id, folder_id, uid, message_id_hdr, in_reply_to, references_hdr,
                from_name, from_addr, to_json, cc_json, subject, date, size, seen, flagged, answered, has_attachments,
                remote_id, list_unsubscribe, list_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
        )?;
        for m in msgs {
            stmt.execute(params![
                account_id,
                folder_id,
                m.uid as i64,
                m.message_id,
                m.in_reply_to,
                m.references,
                m.from.name,
                m.from.address,
                serde_json::to_string(&m.to).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(&m.cc).unwrap_or_else(|_| "[]".into()),
                m.subject,
                m.date,
                m.size as i64,
                m.flags.seen as i64,
                m.flags.flagged as i64,
                m.flags.answered as i64,
                m.attachments.as_ref().map(|a| !a.is_empty()).unwrap_or(m.has_attachments) as i64,
                m.remote_id,
                m.list.unsubscribe,
                m.list.list_id,
            ])?;
            if tx.changes() > 0 {
                let id = tx.last_insert_rowid();
                if let Some(list) = &m.attachments {
                    replace_attachments(&tx, id, list)?;
                }
                new_ids.push(id);
            }
        }
    }
    tx.commit()?;
    Ok(new_ids)
}

/// IMAP-UIDs mit Anhangskennzeichen, aber ohne Einträge im Anhangsverzeichnis.
pub fn uids_without_attachment_index(c: &Connection, folder_id: i64, limit: u32) -> AppResult<Vec<u32>> {
    let mut stmt = c.prepare(
        "SELECT uid FROM messages m WHERE folder_id = ?1 AND has_attachments = 1 AND body_loaded = 0
           AND NOT EXISTS (SELECT 1 FROM attachments a WHERE a.message_id = m.id)
         ORDER BY date DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![folder_id, limit as i64], |r| r.get::<_, i64>(0))?;
    Ok(rows.map(|r| r.map(|v| v as u32)).collect::<Result<_, _>>()?)
}

/// Anhangsliste aus BODYSTRUCTURE für bereits vorhandene Nachrichten speichern.
pub fn store_attachment_index(c: &mut Connection, folder_id: i64, items: &[(u32, Vec<IndexedAttachment>)]) -> AppResult<()> {
    let tx = c.transaction()?;
    for (uid, list) in items {
        let id: Option<i64> = tx
            .query_row("SELECT id FROM messages WHERE folder_id = ?1 AND uid = ?2", params![folder_id, *uid as i64], |r| r.get(0))
            .optional()?;
        if let Some(id) = id {
            replace_attachments(&tx, id, list)?;
            tx.execute("UPDATE messages SET has_attachments = ?2 WHERE id = ?1", params![id, !list.is_empty() as i64])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn folder_uids(c: &Connection, folder_id: i64) -> AppResult<Vec<u32>> {
    let mut stmt = c.prepare("SELECT uid FROM messages WHERE folder_id = ?1")?;
    let rows = stmt.query_map([folder_id], |r| r.get::<_, i64>(0))?;
    Ok(rows.map(|r| r.map(|v| v as u32)).collect::<Result<_, _>>()?)
}

/// Lokaler Stand eines Exchange-Ordners: ItemId → (uid, Datum, Markierungen).
pub struct LocalRemote {
    pub uid: u32,
    pub date: i64,
    pub flags: Flags,
}

pub fn folder_remote_state(c: &Connection, folder_id: i64) -> AppResult<std::collections::HashMap<String, LocalRemote>> {
    let mut stmt = c.prepare(
        "SELECT remote_id, uid, date, seen, flagged, answered FROM messages WHERE folder_id = ?1 AND remote_id IS NOT NULL",
    )?;
    let rows = stmt.query_map([folder_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            LocalRemote {
                uid: r.get::<_, i64>(1)? as u32,
                date: r.get(2)?,
                flags: Flags {
                    seen: r.get::<_, i64>(3)? != 0,
                    flagged: r.get::<_, i64>(4)? != 0,
                    answered: r.get::<_, i64>(5)? != 0,
                    deleted: false,
                },
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn max_uid(c: &Connection, folder_id: i64) -> AppResult<u32> {
    let v: Option<i64> = c.query_row("SELECT MAX(uid) FROM messages WHERE folder_id = ?1", [folder_id], |r| r.get(0))?;
    Ok(v.unwrap_or(0) as u32)
}

pub fn uids_without_body(c: &Connection, folder_id: i64, max_size: u32, limit: u32) -> AppResult<Vec<u32>> {
    let mut stmt = c.prepare(
        "SELECT uid FROM messages WHERE folder_id = ?1 AND body_loaded = 0 AND size <= ?2
         ORDER BY date DESC LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![folder_id, max_size as i64, limit as i64], |r| r.get::<_, i64>(0))?;
    Ok(rows.map(|r| r.map(|v| v as u32)).collect::<Result<_, _>>()?)
}

pub fn delete_uids(c: &mut Connection, folder_id: i64, uids: &[u32]) -> AppResult<()> {
    let tx = c.transaction()?;
    {
        let mut stmt = tx.prepare("DELETE FROM messages WHERE folder_id = ?1 AND uid = ?2")?;
        for uid in uids {
            stmt.execute(params![folder_id, *uid as i64])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn update_flags(c: &mut Connection, folder_id: i64, flags: &[(u32, Flags)]) -> AppResult<()> {
    let tx = c.transaction()?;
    {
        let mut stmt = tx.prepare(
            "UPDATE messages SET seen = ?3, flagged = ?4, answered = ?5 WHERE folder_id = ?1 AND uid = ?2",
        )?;
        for (uid, f) in flags {
            stmt.execute(params![folder_id, *uid as i64, f.seen as i64, f.flagged as i64, f.answered as i64])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub struct BodyUpdate {
    pub uid: u32,
    pub raw: Vec<u8>,
    pub body_text: String,
    pub preview: String,
    pub has_attachments: bool,
    pub attachments: Vec<IndexedAttachment>,
    pub list: crate::mime::ListHeaders,
}

impl BodyUpdate {
    pub fn from_raw(uid: u32, raw: Vec<u8>) -> Self {
        let b = crate::mime::body_index(&raw);
        BodyUpdate {
            uid,
            body_text: b.text,
            preview: b.preview,
            has_attachments: !b.attachments.is_empty(),
            attachments: b
                .attachments
                .into_iter()
                .map(|a| IndexedAttachment { index: a.index, filename: a.filename, mime_type: a.mime_type, size: a.size as u64 })
                .collect(),
            list: b.list,
            raw,
        }
    }
}

pub fn store_bodies(c: &mut Connection, folder_id: i64, bodies: &[BodyUpdate]) -> AppResult<()> {
    let tx = c.transaction()?;
    {
        let mut stmt = tx.prepare(
            "UPDATE messages SET raw = ?3, body_text = ?4, preview = ?5, has_attachments = ?6, body_loaded = 1,
               list_unsubscribe = coalesce(?7, list_unsubscribe), list_id = coalesce(?8, list_id)
             WHERE folder_id = ?1 AND uid = ?2 RETURNING id",
        )?;
        for b in bodies {
            let id: Option<i64> = stmt
                .query_row(
                    params![
                        folder_id,
                        b.uid as i64,
                        b.raw,
                        b.body_text,
                        b.preview,
                        b.has_attachments as i64,
                        b.list.unsubscribe,
                        b.list.list_id
                    ],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = id {
                replace_attachments(&tx, id, &b.attachments)?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn list_messages(
    c: &Connection,
    folder_id: i64,
    q: &ListQuery,
    offset: u32,
    limit: u32,
) -> AppResult<Vec<MessageSummary>> {
    let sql = format!(
        "SELECT {SUMMARY_COLS} FROM messages WHERE folder_id = ?1 AND snoozed_until IS NULL AND {} ORDER BY {} LIMIT ?2 OFFSET ?3",
        q.filter_sql(),
        q.order_by()
    );
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map(params![folder_id, limit as i64, offset as i64], summary_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn count_messages(c: &Connection, folder_id: i64) -> AppResult<i64> {
    Ok(c.query_row("SELECT COUNT(*) FROM messages WHERE folder_id = ?1 AND snoozed_until IS NULL", [folder_id], |r| r.get(0))?)
}

/// Anzahl der lokal vorhandenen Nachrichten eines Ordners, auf die der Filter passt.
pub fn count_matching(c: &Connection, folder_id: i64, q: &ListQuery) -> AppResult<i64> {
    let sql = format!("SELECT COUNT(*) FROM messages WHERE folder_id = ?1 AND snoozed_until IS NULL AND {}", q.filter_sql());
    Ok(c.query_row(&sql, [folder_id], |r| r.get(0))?)
}

pub fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

#[derive(Debug, Clone)]
pub struct MessageRow {
    pub id: i64,
    pub account_id: i64,
    pub folder_id: i64,
    pub uid: u32,
    pub message_id: Option<String>,
    pub references: Option<String>,
    pub from: EmailAddr,
    pub to: Vec<EmailAddr>,
    pub cc: Vec<EmailAddr>,
    pub subject: String,
    pub date: i64,
    pub seen: bool,
    pub flagged: bool,
    pub raw: Option<Vec<u8>>,
    /// Nur Exchange: ItemId
    pub remote_id: Option<String>,
}

pub fn get_message(c: &Connection, id: i64) -> AppResult<MessageRow> {
    c.query_row(
        "SELECT id, account_id, folder_id, uid, message_id_hdr, references_hdr, from_name, from_addr,
                to_json, cc_json, subject, date, seen, flagged, raw, remote_id
         FROM messages WHERE id = ?1",
        [id],
        |r| {
            let to: String = r.get(8)?;
            let cc: String = r.get(9)?;
            Ok(MessageRow {
                id: r.get(0)?,
                account_id: r.get(1)?,
                folder_id: r.get(2)?,
                uid: r.get::<_, i64>(3)? as u32,
                message_id: r.get(4)?,
                references: r.get(5)?,
                from: EmailAddr { name: r.get(6)?, address: r.get(7)? },
                to: serde_json::from_str(&to).unwrap_or_default(),
                cc: serde_json::from_str(&cc).unwrap_or_default(),
                subject: r.get(10)?,
                date: r.get(11)?,
                seen: r.get::<_, i64>(12)? != 0,
                flagged: r.get::<_, i64>(13)? != 0,
                raw: r.get(14)?,
                remote_id: r.get(15)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| AppError::NotFound("Nachricht".into()))
}

pub fn set_seen_local(c: &Connection, ids: &[i64], seen: bool) -> AppResult<()> {
    for id in ids {
        c.execute("UPDATE messages SET seen = ?2 WHERE id = ?1", params![id, seen as i64])?;
    }
    Ok(())
}

pub fn set_flagged_local(c: &Connection, ids: &[i64], flagged: bool) -> AppResult<()> {
    for id in ids {
        c.execute("UPDATE messages SET flagged = ?2 WHERE id = ?1", params![id, flagged as i64])?;
    }
    Ok(())
}

/// Suche nach der Deutung aus `nlsearch` (Alias `m`).
pub fn smart_search(
    c: &Connection,
    spec: &crate::nlsearch::SearchSpec,
    account_id: Option<i64>,
    folder_id: Option<i64>,
    q: &ListQuery,
    limit: u32,
) -> AppResult<Vec<MessageSummary>> {
    let (cond, mut p) = crate::nlsearch::where_clause(spec);
    let n = p.len();
    p.push(rusqlite::types::Value::from(account_id));
    p.push(rusqlite::types::Value::from(folder_id));
    p.push(rusqlite::types::Value::Integer(limit as i64));
    let cols = SUMMARY_COLS.split(", ").map(|col| format!("m.{col}")).collect::<Vec<_>>().join(", ");
    let order = q.order_by();
    let sql = format!(
        "SELECT {cols} FROM messages m
         WHERE (?{a} IS NULL OR m.account_id = ?{a}) AND (?{f} IS NULL OR m.folder_id = ?{f})
           AND {cond} AND {filter}
         ORDER BY {order} LIMIT ?{l}",
        a = n + 1,
        f = n + 2,
        l = n + 3,
        filter = q.filter_sql(),
    );
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(p.iter()), summary_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_answered_local(c: &Connection, id: i64) -> AppResult<()> {
    c.execute("UPDATE messages SET answered = 1 WHERE id = ?1", [id])?;
    Ok(())
}

pub fn delete_message_ids(c: &Connection, ids: &[i64]) -> AppResult<()> {
    for id in ids {
        c.execute("DELETE FROM messages WHERE id = ?1", [id])?;
    }
    Ok(())
}

/// Ungelesen-Zähler aus dem lokalen Bestand neu berechnen (nach lokalen Änderungen).
pub fn adjust_unread_after_change(c: &Connection, folder_id: i64, delta: i64) -> AppResult<()> {
    c.execute(
        "UPDATE folders SET unread_count = MAX(0, unread_count + ?2) WHERE id = ?1",
        params![folder_id, delta],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Entwürfe (lokal)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    #[serde(default)]
    pub id: Option<i64>,
    pub account_id: i64,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references: Option<String>,
    #[serde(default)]
    pub reply_to_message_id: Option<i64>,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub updated_at: i64,
    /// Absenderidentität (Tabelle identities); None = Hauptadresse des Kontos
    #[serde(default)]
    pub identity_id: Option<i64>,
}

pub fn save_draft(c: &Connection, d: &Draft) -> AppResult<i64> {
    let atts = serde_json::to_string(&d.attachments).unwrap_or_else(|_| "[]".into());
    match d.id {
        Some(id) => {
            let n = c.execute(
                "UPDATE drafts SET account_id=?2, to_field=?3, cc_field=?4, bcc_field=?5, subject=?6, body=?7,
                   in_reply_to=?8, references_hdr=?9, reply_to_message_id=?10, attachments_json=?11, updated_at=?12,
                   identity_id=?13
                 WHERE id=?1",
                params![id, d.account_id, d.to, d.cc, d.bcc, d.subject, d.body, d.in_reply_to, d.references,
                        d.reply_to_message_id, atts, now(), d.identity_id],
            )?;
            if n == 0 {
                return Err(AppError::NotFound("Entwurf".into()));
            }
            Ok(id)
        }
        None => {
            c.execute(
                "INSERT INTO drafts (account_id, to_field, cc_field, bcc_field, subject, body, in_reply_to,
                   references_hdr, reply_to_message_id, attachments_json, updated_at, identity_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![d.account_id, d.to, d.cc, d.bcc, d.subject, d.body, d.in_reply_to, d.references,
                        d.reply_to_message_id, atts, now(), d.identity_id],
            )?;
            Ok(c.last_insert_rowid())
        }
    }
}

fn draft_from_row(r: &Row) -> rusqlite::Result<Draft> {
    let atts: String = r.get("attachments_json")?;
    Ok(Draft {
        id: Some(r.get("id")?),
        account_id: r.get("account_id")?,
        to: r.get("to_field")?,
        cc: r.get("cc_field")?,
        bcc: r.get("bcc_field")?,
        subject: r.get("subject")?,
        body: r.get("body")?,
        in_reply_to: r.get("in_reply_to")?,
        references: r.get("references_hdr")?,
        reply_to_message_id: r.get("reply_to_message_id")?,
        attachments: serde_json::from_str(&atts).unwrap_or_default(),
        updated_at: r.get("updated_at")?,
        identity_id: r.get("identity_id")?,
    })
}

pub fn list_drafts(c: &Connection) -> AppResult<Vec<Draft>> {
    let mut stmt = c.prepare("SELECT * FROM drafts ORDER BY updated_at DESC")?;
    let rows = stmt.query_map([], draft_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get_draft(c: &Connection, id: i64) -> AppResult<Draft> {
    c.query_row("SELECT * FROM drafts WHERE id = ?1", [id], draft_from_row)
        .optional()?
        .ok_or_else(|| AppError::NotFound("Entwurf".into()))
}

pub fn delete_draft(c: &Connection, id: i64) -> AppResult<()> {
    c.execute("DELETE FROM drafts WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_account() -> NewAccount {
        NewAccount {
            kind: AccountKind::Imap,
            ews_url: None,
            email: "a@example.org".into(),
            display_name: "A".into(),
            provider: "manual".into(),
            imap: ServerConfig { host: "imap.example.org".into(), port: 993, security: Security::Tls },
            smtp: ServerConfig { host: "smtp.example.org".into(), port: 587, security: Security::Starttls },
            auth_kind: AuthKind::Password,
            imap_username: "a@example.org".into(),
            smtp_username: "a@example.org".into(),
            save_sent: true,
        }
    }

    #[tokio::test]
    async fn accounts_folders_messages_are_separated() {
        let db = Db::open_in_memory().unwrap();
        db.call(|c| {
            let a1 = insert_account(c, &sample_account())?;
            let mut second = sample_account();
            second.email = "b@example.org".into();
            let a2 = insert_account(c, &second)?;
            assert!(insert_account(c, &sample_account()).is_err(), "Duplikate müssen abgelehnt werden");

            let folder = |name: &str| RemoteFolder {
                name: name.into(),
                display_name: name.into(),
                delimiter: Some("/".into()),
                role: None,
                selectable: true,
                remote_id: None,
            };
            replace_folders(c, a1, &[folder("INBOX")])?;
            replace_folders(c, a2, &[folder("INBOX")])?;
            let f1 = list_folders(c, a1)?[0].id;
            let f2 = list_folders(c, a2)?[0].id;
            assert_ne!(f1, f2);

            let msg = |uid| NewMessage {
                uid,
                remote_id: None,
                message_id: None,
                in_reply_to: None,
                references: None,
                from: EmailAddr { name: "X".into(), address: "x@y.z".into() },
                to: vec![],
                cc: vec![],
                subject: "Rechnung 100%".into(),
                date: uid as i64,
                size: 10,
                flags: Flags::default(),
                has_attachments: false,
                list: Default::default(),
                attachments: None,
            };
            let mut with_pdf = msg(1);
            with_pdf.attachments = Some(vec![IndexedAttachment {
                index: 0,
                filename: "Angebot.pdf".into(),
                mime_type: "application/pdf".into(),
                size: 1000,
            }]);
            let mut newsletter = msg(2);
            newsletter.list = crate::mime::ListHeaders {
                unsubscribe: Some("<https://y.z/u>".into()),
                list_id: Some("news.y.z".into()),
            };
            let ids = insert_messages(c, a1, f1, &[with_pdf, newsletter])?;
            assert_eq!(ids.len(), 2);
            assert!(insert_messages(c, a1, f1, &[msg(1)])?.is_empty(), "Doppelte UIDs sind nicht neu");
            insert_messages(c, a2, f2, &[msg(1)])?;
            assert_eq!(count_messages(c, f1)?, 2);
            assert_eq!(count_messages(c, f2)?, 1);
            let all = ListQuery::default();
            let now = chrono::Local::now();
            let search = |c: &Connection, q: &str, a: Option<i64>| {
                smart_search(c, &crate::nlsearch::parse(q, now), a, None, &all, 10).map(|v| v.len())
            };
            assert_eq!(search(c, "100%", Some(a1))?, 2);
            assert_eq!(search(c, "rechnung", None)?, 3);
            assert_eq!(search(c, "pdf", None)?, 1);
            assert_eq!(search(c, "angebot", None)?, 1, "Dateinamen werden mit durchsucht");

            // Anhangsverzeichnis und Newsletter
            let att = crate::store::list_attachments(
                c,
                &crate::store::AttachmentQuery { account_id: None, address: None, text: None, kind: Some("pdf"), limit: 10 },
            )?;
            assert_eq!(att.len(), 1);
            assert_eq!(att[0].filename, "Angebot.pdf");
            assert_eq!(crate::store::newsletters(c)?.len(), 1);

            // Zurückgestellte Nachrichten verschwinden aus Liste und Suche
            crate::store::set_snooze(c, &[ids[0]], Some(now.timestamp() + 3600))?;
            assert_eq!(count_messages(c, f1)?, 1);
            assert_eq!(search(c, "rechnung", Some(a1))?, 1);
            assert_eq!(crate::store::list_snoozed(c)?.len(), 1);
            assert!(crate::store::due_snoozes(c, now.timestamp())?.is_empty());
            assert_eq!(crate::store::due_snoozes(c, now.timestamp() + 7200)?.len(), 1);

            delete_account(c, a1)?;
            assert_eq!(count_messages(c, f1)?, 0, "Kaskadierendes Löschen");
            assert_eq!(count_messages(c, f2)?, 1);
            Ok(())
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn sort_and_filter() {
        let db = Db::open_in_memory().unwrap();
        db.call(|c| {
            let a = insert_account(c, &sample_account())?;
            let inbox = RemoteFolder {
                name: "INBOX".into(),
                display_name: "INBOX".into(),
                delimiter: Some("/".into()),
                role: None,
                selectable: true,
                remote_id: None,
            };
            replace_folders(c, a, &[inbox])?;
            let f = list_folders(c, a)?[0].id;
            let msg = |uid: u32, from: &str, subject: &str, size: u32, seen: bool, flagged: bool| NewMessage {
                uid,
                remote_id: None,
                message_id: None,
                in_reply_to: None,
                references: None,
                from: EmailAddr { name: from.into(), address: format!("{from}@x.de") },
                to: vec![EmailAddr { name: String::new(), address: "ich@x.de".into() }],
                cc: vec![],
                subject: subject.into(),
                date: uid as i64,
                size,
                flags: Flags { seen, flagged, ..Flags::default() },
                has_attachments: uid == 2,
                list: Default::default(),
                attachments: None,
            };
            insert_messages(
                c,
                a,
                f,
                &[
                    msg(1, "bert", "AW: Zebra", 500, true, false),
                    msg(2, "Anna", "Apfel", 100, false, true),
                    msg(3, "carl", "Mango", 900, false, false),
                ],
            )?;
            let ids = |q: ListQuery| -> AppResult<Vec<String>> {
                Ok(list_messages(c, f, &q, 0, 10)?.into_iter().map(|m| m.from_name).collect())
            };
            let q = |sort, descending, filter| ListQuery { sort, descending, filter };
            assert_eq!(ids(q(SortKey::Date, true, ListFilter::All))?, ["carl", "Anna", "bert"]);
            assert_eq!(ids(q(SortKey::From, false, ListFilter::All))?, ["Anna", "bert", "carl"]);
            assert_eq!(ids(q(SortKey::Subject, false, ListFilter::All))?, ["Anna", "carl", "bert"], "AW: wird ignoriert");
            assert_eq!(ids(q(SortKey::Size, true, ListFilter::All))?, ["carl", "bert", "Anna"]);
            assert_eq!(ids(q(SortKey::Date, true, ListFilter::Unread))?, ["carl", "Anna"]);
            assert_eq!(ids(q(SortKey::Date, true, ListFilter::Flagged))?, ["Anna"]);
            assert_eq!(ids(q(SortKey::Date, true, ListFilter::Attachments))?, ["Anna"]);
            assert_eq!(count_matching(c, f, &q(SortKey::Date, true, ListFilter::Unread))?, 2);
            let first = &list_messages(c, f, &ListQuery::default(), 0, 1)?[0];
            assert_eq!(first.to_display, "ich@x.de");
            Ok(())
        })
        .await
        .unwrap();
    }
}
