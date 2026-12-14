//! Kontakte über CardDAV: alle Adressbücher lesen, Kontakte anlegen, ändern, löschen.
//! Kontaktgruppen werden angezeigt, aber nicht bearbeitet.

use futures::future::join_all;
use url::Url;

use super::content::{self, serialize};
use super::vcard;
use super::{collections, decode_id, encode_id, Collection, DavClient, Item, Kind};
use crate::error::{AppError, AppResult};
use crate::pim::{validate_contact, ContactDetail, ContactFields, ContactSummary};
use crate::xml;

const VCF: &str = "text/vcard; charset=utf-8";
const MULTIGET_CHUNK: usize = 100;
const MAX_CONTACTS: usize = 10_000;

async fn books(c: &DavClient, home: &Url) -> AppResult<Vec<Collection>> {
    collections(c, home, Kind::Contacts).await
}

/// Mitglieder eines Adressbuchs (ohne Unter-Collections).
async fn members(c: &DavClient, book: &Url) -> AppResult<Vec<Url>> {
    let (_, items) = c.propfind(book, "1", "<d:resourcetype/><d:getetag/>").await?;
    Ok(items
        .into_iter()
        .filter(|i| &i.url != book && c.allowed(&i.url))
        .filter(|i| i.props.child("resourcetype").map_or(true, |r| r.child("collection").is_none()))
        .map(|i| i.url)
        .take(MAX_CONTACTS)
        .collect())
}

async fn multiget(c: &DavClient, book: &Url, urls: &[Url]) -> AppResult<Vec<Item>> {
    let hrefs: String = urls.iter().map(|u| format!("<d:href>{}</d:href>", xml::esc(u.path()))).collect();
    let body = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><a:addressbook-multiget xmlns:d="DAV:" xmlns:a="urn:ietf:params:xml:ns:carddav"><d:prop><d:getetag/><a:address-data/></d:prop>{hrefs}</a:addressbook-multiget>"#
    );
    c.report(book, body).await
}

async fn book_contacts(c: &DavClient, book: &Collection) -> AppResult<Vec<ContactSummary>> {
    let urls = members(c, &book.url).await?;
    let mut out = Vec::new();
    for chunk in urls.chunks(MULTIGET_CHUNK) {
        for it in multiget(c, &book.url, chunk).await? {
            if !c.allowed(&it.url) {
                continue;
            }
            let Some(data) = it.props.child("address-data").map(|d| d.text.clone()) else { continue };
            if let Some(card) = content::parse(&data).into_iter().find(|x| x.name == "VCARD") {
                out.push(vcard::summary(&card, encode_id(&it.url, None)));
            }
        }
    }
    Ok(out)
}

pub async fn list(c: &DavClient, home: &Url) -> AppResult<Vec<ContactSummary>> {
    let books = books(c, home).await?;
    let results = join_all(books.iter().map(|b| book_contacts(c, b))).await;
    let mut out = Vec::new();
    let mut first_err = None;
    for r in results {
        match r {
            Ok(v) => out.extend(v),
            Err(e) => {
                log::warn!("Adressbuch konnte nicht gelesen werden: {}", e.kind());
                first_err.get_or_insert(e);
            }
        }
    }
    if out.is_empty() {
        if let Some(e) = first_err {
            return Err(e);
        }
    }
    out.sort_by_cached_key(|s| s.display_name.to_lowercase());
    Ok(out)
}

fn owner<'a>(books: &'a [Collection], url: &Url) -> AppResult<&'a Collection> {
    books
        .iter()
        .filter(|k| url.as_str().starts_with(k.url.as_str()))
        .max_by_key(|k| k.url.as_str().len())
        .ok_or_else(|| AppError::NotFound("Das Adressbuch dieses Kontakts wurde nicht gefunden.".into()))
}

async fn load(c: &DavClient, url: &Url) -> AppResult<(content::Component, Option<String>)> {
    let (body, etag) = c.get(url).await?;
    let card = content::parse(&body)
        .into_iter()
        .find(|x| x.name == "VCARD")
        .ok_or_else(|| AppError::Protocol("Der Kontakt konnte nicht gelesen werden.".into()))?;
    Ok((card, etag))
}

pub async fn get(c: &DavClient, home: &Url, id: &str) -> AppResult<ContactDetail> {
    let (url, _) = decode_id(c, id)?;
    let books = books(c, home).await?;
    let book = owner(&books, &url)?;
    let (card, etag) = load(c, &url).await?;
    let group = vcard::is_group(&card);
    Ok(ContactDetail {
        id: id.to_string(),
        is_group: group,
        source: "mailbox",
        fields: vcard::fields(&card),
        editable: !group && !book.read_only && etag.is_some(),
        version: etag,
    })
}

fn new_uid() -> String {
    let r: [u8; 16] = rand::random();
    r.iter().map(|b| format!("{b:02x}")).collect()
}

pub async fn create(c: &DavClient, home: &Url, f: &ContactFields) -> AppResult<String> {
    validate_contact(f)?;
    let books = books(c, home).await?;
    let book = books
        .iter()
        .find(|b| !b.read_only)
        .ok_or_else(|| AppError::Validation("Es ist kein beschreibbares Adressbuch vorhanden.".into()))?;
    let uid = new_uid();
    let mut base = book.url.clone();
    if !base.path().ends_with('/') {
        base.set_path(&format!("{}/", base.path()));
    }
    let url = base.join(&format!("{uid}.vcf")).map_err(|_| AppError::Validation("Ungültige Adresse.".into()))?;
    c.put(&url, VCF, serialize(&vcard::new_card(&uid, f)), None).await?;
    Ok(encode_id(&url, None))
}

pub async fn update(c: &DavClient, home: &Url, id: &str, f: &ContactFields, version: Option<&str>) -> AppResult<()> {
    validate_contact(f)?;
    let (url, _) = decode_id(c, id)?;
    let books = books(c, home).await?;
    if owner(&books, &url)?.read_only {
        return Err(AppError::Validation("Dieses Adressbuch ist schreibgeschützt.".into()));
    }
    let (mut card, etag) = load(c, &url).await?;
    if vcard::is_group(&card) {
        return Err(AppError::Validation("Kontaktgruppen können in Glasmail noch nicht bearbeitet werden.".into()));
    }
    vcard::apply(&mut card, f);
    let expected = version.or(etag.as_deref()).ok_or_else(|| {
        AppError::Protocol("Der Server liefert keinen Versionsstand; Änderungen werden zur Sicherheit nicht gespeichert.".into())
    })?;
    c.put(&url, VCF, serialize(&card), Some(expected)).await?;
    Ok(())
}

pub async fn delete(c: &DavClient, home: &Url, id: &str) -> AppResult<()> {
    let (url, _) = decode_id(c, id)?;
    let books = books(c, home).await?;
    if owner(&books, &url)?.read_only {
        return Err(AppError::Validation("Dieses Adressbuch ist schreibgeschützt.".into()));
    }
    c.delete(&url, None).await
}
