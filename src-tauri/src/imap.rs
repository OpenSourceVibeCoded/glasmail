//! Allgemeine IMAP-Logik (anbieterunabhängig) auf Basis von `async-imap` + tokio.
//! TLS über `tokio-native-tls` (SChannel unter Windows) mit regulärer Zertifikatsprüfung.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_imap::types::{Fetch, Flag, NameAttribute};
use async_imap::{Client, Session};
use futures::TryStreamExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::time::timeout;

use crate::db::{Flags, IndexedAttachment, RemoteFolder};
use async_imap::imap_proto::types::{BodyContentCommon, BodyParams, BodyStructure, ContentEncoding};
use crate::error::{clean_server_text, AppError, AppResult};
use crate::providers::{Security, ServerConfig};
use crate::util::{decode_imap_utf7, uid_set};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);

pub trait ImapIo: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug> ImapIo for T {}

pub type ImapSession = Session<Box<dyn ImapIo>>;

pub enum ImapAuth {
    Password { user: String, password: String },
    XOAuth2 { user: String, access_token: String },
}

/// SASL XOAUTH2 (https://developers.google.com/gmail/imap/xoauth2-protocol).
/// Bei einem Fehler sendet der Server eine JSON-Challenge, die mit einer leeren Antwort quittiert wird.
struct XOAuth2 {
    payload: String,
    sent: bool,
}

impl async_imap::Authenticator for XOAuth2 {
    type Response = String;
    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        if self.sent {
            String::new()
        } else {
            self.sent = true;
            self.payload.clone()
        }
    }
}

pub fn map_imap_err(e: async_imap::error::Error) -> AppError {
    use async_imap::error::Error as E;
    match e {
        E::Io(io) => AppError::Network(io.to_string()),
        E::ConnectionLost => AppError::Network("Die Verbindung zum Server wurde unterbrochen.".into()),
        other => AppError::Protocol(clean_server_text(&other.to_string())),
    }
}

fn map_login_err(e: async_imap::error::Error) -> AppError {
    use async_imap::error::Error as E;
    match e {
        E::Io(io) => AppError::Network(io.to_string()),
        E::ConnectionLost => AppError::Network("Die Verbindung zum Server wurde unterbrochen.".into()),
        other => AppError::Auth(format!("Antwort des Servers: {}", clean_server_text(&other.to_string()))),
    }
}

async fn with_timeout<T>(d: Duration, what: &str, fut: impl std::future::Future<Output = AppResult<T>>) -> AppResult<T> {
    match timeout(d, fut).await {
        Ok(r) => r,
        Err(_) => Err(AppError::Timeout(format!("{what} dauerte zu lange."))),
    }
}

fn tls_connector() -> AppResult<tokio_native_tls::TlsConnector> {
    // Standard-Konfiguration: Zertifikatskette und Hostname werden geprüft.
    let c = native_tls::TlsConnector::builder()
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .build()?;
    Ok(tokio_native_tls::TlsConnector::from(c))
}

async fn tcp(server: &ServerConfig) -> AppResult<TcpStream> {
    with_timeout(CONNECT_TIMEOUT, "Der Verbindungsaufbau", async {
        TcpStream::connect((server.host.as_str(), server.port))
            .await
            .map_err(|e| AppError::Network(format!("{} ({}:{})", e, server.host, server.port)))
    })
    .await
}

async fn open_client(server: &ServerConfig) -> AppResult<Client<Box<dyn ImapIo>>> {
    let connector = tls_connector()?;
    match server.security {
        Security::Tls => {
            let stream = tcp(server).await?;
            let tls = with_timeout(CONNECT_TIMEOUT, "Der TLS-Handshake", async {
                connector.connect(&server.host, stream).await.map_err(AppError::from)
            })
            .await?;
            let mut client = Client::new(Box::new(tls) as Box<dyn ImapIo>);
            read_greeting(&mut client).await?;
            Ok(client)
        }
        Security::Starttls => {
            let stream = tcp(server).await?;
            let mut plain = Client::new(stream);
            read_greeting(&mut plain).await?;
            with_timeout(CONNECT_TIMEOUT, "STARTTLS", async {
                plain
                    .run_command_and_check_ok("STARTTLS", None)
                    .await
                    .map_err(|e| AppError::Tls(format!("STARTTLS wurde abgelehnt: {}", map_imap_err(e))))
            })
            .await?;
            let stream = plain.into_inner();
            let tls = with_timeout(CONNECT_TIMEOUT, "Der TLS-Handshake", async {
                connector.connect(&server.host, stream).await.map_err(AppError::from)
            })
            .await?;
            Ok(Client::new(Box::new(tls) as Box<dyn ImapIo>))
        }
    }
}

async fn read_greeting<T: ImapIo>(client: &mut Client<T>) -> AppResult<()> {
    with_timeout(CONNECT_TIMEOUT, "Die Begrüßung des Servers", async {
        match client.read_response().await {
            Some(Ok(_)) => Ok(()),
            Some(Err(e)) => Err(AppError::Network(e.to_string())),
            None => Err(AppError::Network("Der Server hat die Verbindung ohne Begrüßung beendet.".into())),
        }
    })
    .await
}

pub struct Conn {
    pub session: ImapSession,
    selected: Option<String>,
    has_move: bool,
    has_uidplus: bool,
}

pub async fn connect(server: &ServerConfig, auth: &ImapAuth) -> AppResult<Conn> {
    let client = open_client(server).await?;
    let mut session = with_timeout(LOGIN_TIMEOUT, "Die Anmeldung", async {
        match auth {
            ImapAuth::Password { user, password } => {
                client.login(user, password).await.map_err(|(e, _)| map_login_err(e))
            }
            ImapAuth::XOAuth2 { user, access_token } => {
                let payload = format!("user={user}\x01auth=Bearer {access_token}\x01\x01");
                client
                    .authenticate("XOAUTH2", XOAuth2 { payload, sent: false })
                    .await
                    .map_err(|(e, _)| map_login_err(e))
            }
        }
    })
    .await?;

    let caps = session.capabilities().await.map_err(map_imap_err)?;
    let has_move = caps.has_str("MOVE");
    let has_uidplus = caps.has_str("UIDPLUS");
    Ok(Conn { session, selected: None, has_move, has_uidplus })
}

pub struct SelectInfo {
    pub uidvalidity: u32,
}

#[derive(Debug)]
pub struct FetchedHeader {
    pub uid: u32,
    pub flags: Flags,
    pub internal_date: Option<i64>,
    pub size: u32,
    pub header: Vec<u8>,
    /// Anhänge laut BODYSTRUCTURE (None, wenn der Server keine Struktur geliefert hat)
    pub attachments: Option<Vec<IndexedAttachment>>,
}

/// Anhänge aus der BODYSTRUCTURE: Teile mit Dateinamen oder „attachment“-Disposition
/// sowie weitergeleitete Nachrichten. Eingebettete Bilder ohne Namen zählen nicht.
pub fn attachments_from_structure(bs: &BodyStructure<'_>) -> Vec<IndexedAttachment> {
    fn param<'a>(p: &'a BodyParams<'_>, key: &str) -> Option<&'a str> {
        p.as_ref()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_ref())
    }
    fn rfc2231(v: &str) -> String {
        // charset'lang'percent-encoded
        let enc = v.splitn(3, '\'').nth(2).unwrap_or(v);
        let mut bytes = Vec::new();
        let b = enc.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Ok(x) = u8::from_str_radix(&enc[i + 1..i + 3], 16) {
                    bytes.push(x);
                    i += 3;
                    continue;
                }
            }
            bytes.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&bytes).to_string()
    }
    fn name_of(common: &BodyContentCommon<'_>) -> Option<String> {
        let disp = common.disposition.as_ref().map(|d| &d.params);
        if let Some(v) = disp.and_then(|p| param(p, "filename*")) {
            return Some(rfc2231(v));
        }
        disp.and_then(|p| param(p, "filename"))
            .or_else(|| param(&common.ty.params, "name"))
            .map(crate::mime::decode_header_value)
            .or_else(|| param(&common.ty.params, "name*").map(rfc2231))
    }
    fn walk(bs: &BodyStructure<'_>, out: &mut Vec<IndexedAttachment>, top: bool) {
        let (common, octets, enc, is_msg) = match bs {
            BodyStructure::Multipart { bodies, .. } => {
                for b in bodies {
                    walk(b, out, false);
                }
                return;
            }
            BodyStructure::Basic { common, other, .. } | BodyStructure::Text { common, other, .. } => {
                (common, other.octets, &other.transfer_encoding, false)
            }
            BodyStructure::Message { common, other, .. } => (common, other.octets, &other.transfer_encoding, true),
        };
        if top {
            return; // Einteilige Nachricht: der Inhalt selbst ist kein Anhang
        }
        let mime = format!("{}/{}", common.ty.ty, common.ty.subtype).to_ascii_lowercase();
        let attachment_disp = common.disposition.as_ref().is_some_and(|d| d.ty.eq_ignore_ascii_case("attachment"));
        let name = name_of(common);
        if name.is_none() && !attachment_disp && !is_msg {
            return;
        }
        let size = if matches!(enc, ContentEncoding::Base64) { octets as u64 * 3 / 4 } else { octets as u64 };
        let filename = name.unwrap_or_else(|| {
            if is_msg { "Weitergeleitete Nachricht.eml".into() } else { format!("Anhang {}", out.len() + 1) }
        });
        out.push(IndexedAttachment { index: out.len(), filename, mime_type: mime, size });
    }
    let mut out = Vec::new();
    walk(bs, &mut out, true);
    out
}

fn flags_of(f: &Fetch) -> Flags {
    let mut out = Flags::default();
    for flag in f.flags() {
        match flag {
            Flag::Seen => out.seen = true,
            Flag::Flagged => out.flagged = true,
            Flag::Answered => out.answered = true,
            Flag::Deleted => out.deleted = true,
            _ => {}
        }
    }
    out
}

impl Conn {
    pub async fn noop(&mut self) -> AppResult<()> {
        with_timeout(Duration::from_secs(10), "NOOP", async {
            self.session.noop().await.map_err(map_imap_err)
        })
        .await
    }

    pub async fn select(&mut self, name: &str) -> AppResult<SelectInfo> {
        self.selected = None;
        let mb = with_timeout(COMMAND_TIMEOUT, "Das Öffnen des Ordners", async {
            self.session.select(name).await.map_err(map_imap_err)
        })
        .await?;
        self.selected = Some(name.to_string());
        Ok(SelectInfo { uidvalidity: mb.uid_validity.unwrap_or(0) })
    }

    pub async fn ensure_selected(&mut self, name: &str) -> AppResult<()> {
        if self.selected.as_deref() != Some(name) {
            self.select(name).await?;
        }
        Ok(())
    }

    pub async fn list_folders(&mut self) -> AppResult<Vec<RemoteFolder>> {
        let names: Vec<async_imap::types::Name> = with_timeout(COMMAND_TIMEOUT, "Das Abrufen der Ordner", async {
            let stream = self.session.list(Some(""), Some("*")).await.map_err(map_imap_err)?;
            stream.try_collect().await.map_err(map_imap_err)
        })
        .await?;

        let mut folders: Vec<RemoteFolder> = names
            .iter()
            .map(|n| {
                let attrs = n.attributes();
                let selectable = !attrs.iter().any(|a| matches!(a, NameAttribute::NoSelect));
                let role = special_use_role(attrs).or_else(|| {
                    if n.name().eq_ignore_ascii_case("INBOX") {
                        Some("inbox".to_string())
                    } else {
                        None
                    }
                });
                RemoteFolder {
                    name: n.name().to_string(),
                    display_name: decode_imap_utf7(n.name()),
                    delimiter: n.delimiter().map(|d| d.to_string()),
                    role,
                    selectable,
                    remote_id: None,
                }
            })
            .collect();
        assign_roles_by_name(&mut folders);
        Ok(folders)
    }

    /// Liefert (Gesamtzahl, Ungelesene) über STATUS.
    pub async fn status(&mut self, name: &str) -> AppResult<(u32, u32)> {
        let mb = with_timeout(COMMAND_TIMEOUT, "STATUS", async {
            self.session.status(name, "(MESSAGES UNSEEN)").await.map_err(map_imap_err)
        })
        .await?;
        Ok((mb.exists, mb.unseen.unwrap_or(0)))
    }

    pub async fn uid_search_all(&mut self) -> AppResult<Vec<u32>> {
        let set = with_timeout(COMMAND_TIMEOUT, "Die Suche nach Nachrichten", async {
            self.session.uid_search("ALL").await.map_err(map_imap_err)
        })
        .await?;
        let mut v: Vec<u32> = set.into_iter().collect();
        v.sort_unstable();
        Ok(v)
    }

    async fn uid_fetch(&mut self, uids: &[u32], query: &str) -> AppResult<Vec<Fetch>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let set = uid_set(uids);
        with_timeout(COMMAND_TIMEOUT, "Das Abrufen der Nachrichten", async {
            let stream = self.session.uid_fetch(&set, query).await.map_err(map_imap_err)?;
            stream.try_collect().await.map_err(map_imap_err)
        })
        .await
    }

    pub async fn fetch_headers(&mut self, uids: &[u32]) -> AppResult<Vec<FetchedHeader>> {
        let fetches = self
            .uid_fetch(uids, "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER] BODYSTRUCTURE)")
            .await?;
        Ok(fetches
            .iter()
            .filter_map(|f| {
                Some(FetchedHeader {
                    uid: f.uid?,
                    flags: flags_of(f),
                    internal_date: f.internal_date().map(|d| d.timestamp()),
                    size: f.size.unwrap_or(0),
                    header: f.header().map(|h| h.to_vec()).unwrap_or_default(),
                    attachments: f.bodystructure().map(attachments_from_structure),
                })
            })
            .collect())
    }

    /// Nur die Struktur (Anhangsliste) bereits bekannter Nachrichten abrufen.
    pub async fn fetch_structure(&mut self, uids: &[u32]) -> AppResult<Vec<(u32, Vec<IndexedAttachment>)>> {
        let fetches = self.uid_fetch(uids, "(UID BODYSTRUCTURE)").await?;
        Ok(fetches
            .iter()
            .filter_map(|f| Some((f.uid?, attachments_from_structure(f.bodystructure()?))))
            .collect())
    }

    pub async fn fetch_flags(&mut self, uids: &[u32]) -> AppResult<Vec<(u32, Flags)>> {
        let fetches = self.uid_fetch(uids, "(UID FLAGS)").await?;
        Ok(fetches.iter().filter_map(|f| Some((f.uid?, flags_of(f)))).collect())
    }

    /// Lädt vollständige Nachrichten, ohne sie als gelesen zu markieren (BODY.PEEK).
    pub async fn fetch_bodies(&mut self, uids: &[u32]) -> AppResult<Vec<(u32, Vec<u8>)>> {
        let fetches = self.uid_fetch(uids, "(UID BODY.PEEK[])").await?;
        Ok(fetches
            .iter()
            .filter_map(|f| Some((f.uid?, f.body()?.to_vec())))
            .collect())
    }

    pub async fn store_flag(&mut self, uids: &[u32], add: bool, flag: &str) -> AppResult<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uid_set(uids);
        let query = format!("{}FLAGS.SILENT ({})", if add { "+" } else { "-" }, flag);
        with_timeout(COMMAND_TIMEOUT, "Das Setzen der Markierung", async {
            let stream = self.session.uid_store(&set, &query).await.map_err(map_imap_err)?;
            let _: Vec<Fetch> = stream.try_collect().await.map_err(map_imap_err)?;
            Ok(())
        })
        .await
    }

    async fn expunge_uids(&mut self, uids: &[u32]) -> AppResult<()> {
        let set = uid_set(uids);
        let has_uidplus = self.has_uidplus;
        with_timeout(COMMAND_TIMEOUT, "Das endgültige Löschen", async {
            if has_uidplus {
                let stream = self.session.uid_expunge(&set).await.map_err(map_imap_err)?;
                let _: Vec<u32> = stream.try_collect().await.map_err(map_imap_err)?;
            } else {
                let stream = self.session.expunge().await.map_err(map_imap_err)?;
                let _: Vec<u32> = stream.try_collect().await.map_err(map_imap_err)?;
            }
            Ok(())
        })
        .await
    }

    pub async fn move_uids(&mut self, uids: &[u32], target: &str) -> AppResult<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uid_set(uids);
        if self.has_move {
            with_timeout(COMMAND_TIMEOUT, "Das Verschieben", async {
                self.session.uid_mv(&set, target).await.map_err(map_imap_err)
            })
            .await
        } else {
            with_timeout(COMMAND_TIMEOUT, "Das Kopieren", async {
                self.session.uid_copy(&set, target).await.map_err(map_imap_err)
            })
            .await?;
            self.store_flag(uids, true, "\\Deleted").await?;
            self.expunge_uids(uids).await
        }
    }

    pub async fn delete_permanently(&mut self, uids: &[u32]) -> AppResult<()> {
        if uids.is_empty() {
            return Ok(());
        }
        self.store_flag(uids, true, "\\Deleted").await?;
        self.expunge_uids(uids).await
    }

    pub async fn append(&mut self, folder: &str, raw: &[u8]) -> AppResult<()> {
        with_timeout(COMMAND_TIMEOUT, "Das Ablegen der Nachricht", async {
            self.session
                .append(folder, Some("(\\Seen)"), None, raw)
                .await
                .map_err(map_imap_err)
        })
        .await
    }

    /// Legt einen Ordner an (Name bereits in modified UTF-7) und abonniert ihn, damit er
    /// auch in anderen Programmen erscheint. Ein fehlgeschlagenes Abonnieren ist kein Fehler.
    pub async fn create_folder(&mut self, name: &str) -> AppResult<()> {
        with_timeout(COMMAND_TIMEOUT, "Das Anlegen des Ordners", async {
            self.session.create(name).await.map_err(map_imap_err)
        })
        .await?;
        if let Err(e) = with_timeout(COMMAND_TIMEOUT, "Das Abonnieren des Ordners", async {
            self.session.subscribe(name).await.map_err(map_imap_err)
        })
        .await
        {
            log::warn!("Neuer Ordner konnte nicht abonniert werden: {}", e.kind());
        }
        Ok(())
    }

    pub async fn logout(mut self) {
        let _ = timeout(Duration::from_secs(5), self.session.logout()).await;
    }
}

fn special_use_role(attrs: &[NameAttribute<'_>]) -> Option<String> {
    for a in attrs {
        let role = match a {
            NameAttribute::Sent => "sent",
            NameAttribute::Drafts => "drafts",
            NameAttribute::Trash => "trash",
            NameAttribute::Junk => "junk",
            NameAttribute::Archive => "archive",
            NameAttribute::All => "all",
            NameAttribute::Flagged => "flagged",
            _ => continue,
        };
        return Some(role.to_string());
    }
    None
}

/// Ergänzt Rollen anhand üblicher Ordnernamen, wenn der Server kein SPECIAL-USE meldet.
fn assign_roles_by_name(folders: &mut [RemoteFolder]) {
    const NAMES: &[(&str, &[&str])] = &[
        ("sent", &["sent", "sent items", "sent messages", "sent mail", "gesendet", "gesendete objekte", "gesendete elemente", "gesendete nachrichten"]),
        ("drafts", &["drafts", "draft", "entwürfe", "entwurf"]),
        ("trash", &["trash", "deleted items", "deleted messages", "papierkorb", "gelöschte elemente", "gelöscht", "gelöschte objekte"]),
        ("junk", &["spam", "junk", "junk e-mail", "junk-e-mail", "spamverdacht", "bulk mail"]),
        ("archive", &["archive", "archiv"]),
    ];
    for (role, names) in NAMES {
        if folders.iter().any(|f| f.role.as_deref() == Some(*role)) {
            continue;
        }
        if let Some(f) = folders.iter_mut().find(|f| {
            if f.role.is_some() || !f.selectable {
                return false;
            }
            let leaf = match &f.delimiter {
                Some(d) if !d.is_empty() => f.display_name.rsplit(d.as_str()).next().unwrap_or(&f.display_name),
                _ => &f.display_name,
            };
            names.contains(&leaf.trim().to_lowercase().as_str())
        }) {
            f.role = Some(role.to_string());
        }
    }
}

/// Hält höchstens eine IMAP-Verbindung pro Konto offen; Zugriffe werden serialisiert.
#[derive(Default)]
pub struct ImapPool {
    slots: Mutex<HashMap<i64, Arc<Mutex<Option<Conn>>>>>,
}

pub type ConnGuard = OwnedMutexGuard<Option<Conn>>;

impl ImapPool {
    pub async fn slot(&self, account_id: i64) -> Arc<Mutex<Option<Conn>>> {
        let mut slots = self.slots.lock().await;
        slots.entry(account_id).or_default().clone()
    }

    pub async fn remove(&self, account_id: i64) {
        let slot = self.slots.lock().await.remove(&account_id);
        if let Some(slot) = slot {
            if let Some(conn) = slot.lock().await.take() {
                conn.logout().await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str) -> RemoteFolder {
        RemoteFolder {
            name: name.into(),
            display_name: decode_imap_utf7(name),
            delimiter: Some("/".into()),
            role: None,
            selectable: true,
            remote_id: None,
        }
    }

    #[test]
    fn roles_by_name_for_gmx_style_folders() {
        let mut v = vec![f("INBOX"), f("Gesendet"), f("Entw&APw-rfe"), f("Spamverdacht"), f("Papierkorb")];
        v[0].role = Some("inbox".into());
        assign_roles_by_name(&mut v);
        let roles: Vec<_> = v.iter().map(|x| x.role.clone().unwrap_or_default()).collect();
        assert_eq!(roles, vec!["inbox", "sent", "drafts", "junk", "trash"]);
    }

    #[test]
    fn attachments_from_bodystructure() {
        use async_imap::imap_proto::{parser::parse_response, AttributeValue, Response};
        let line = b"* 1 FETCH (UID 5 BODYSTRUCTURE ((\"TEXT\" \"PLAIN\" (\"CHARSET\" \"utf-8\") NIL NIL \"7BIT\" 12 1 NIL NIL NIL NIL)(\"APPLICATION\" \"PDF\" (\"NAME\" \"=?UTF-8?Q?R=C3=A9sum=C3=A9.pdf?=\") NIL NIL \"BASE64\" 4000 NIL (\"ATTACHMENT\" (\"FILENAME\" \"=?UTF-8?Q?R=C3=A9sum=C3=A9.pdf?=\")) NIL NIL)(\"IMAGE\" \"PNG\" NIL \"<logo@x>\" NIL \"BASE64\" 400 NIL (\"INLINE\" NIL) NIL NIL)(\"APPLICATION\" \"OCTET-STREAM\" NIL NIL NIL \"BASE64\" 800 NIL (\"ATTACHMENT\" (\"FILENAME*\" \"utf-8''Gr%C3%BC%C3%9Fe.txt\")) NIL NIL) \"MIXED\" (\"BOUNDARY\" \"b\") NIL NIL NIL))\r\n";
        let (_, resp) = parse_response(line).expect("parse");
        let Response::Fetch(_, attrs) = resp else { panic!("kein FETCH") };
        let bs = attrs
            .iter()
            .find_map(|a| if let AttributeValue::BodyStructure(b) = a { Some(b) } else { None })
            .expect("BODYSTRUCTURE");
        let list = attachments_from_structure(bs);
        assert_eq!(list.len(), 2, "Text und eingebettetes Bild ohne Namen zählen nicht");
        assert_eq!(list[0].filename, "Résumé.pdf");
        assert_eq!(list[0].mime_type, "application/pdf");
        assert_eq!(list[0].size, 3000);
        assert_eq!(list[1].filename, "Grüße.txt");
    }
}
