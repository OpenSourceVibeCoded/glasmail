//! Ende-zu-Ende-Test gegen einen echten CalDAV/CardDAV-Server (z. B. lokal gestartetes Radicale mit TLS).
//! Läuft nur auf Anforderung: `cargo test --lib dav::live_test -- --ignored` mit
//! GLASMAIL_DAV_URL, GLASMAIL_DAV_USER, GLASMAIL_DAV_PASSWORD und GLASMAIL_DAV_CA (PEM-Datei).
//! Erwartet je mindestens einen beschreibbaren Kalender und ein Adressbuch.

use url::Url;

use super::{calendar, contacts, discover, DavClient, Kind};
use crate::pim::{ContactFields, EventInput};

fn client() -> Option<(DavClient, Url, String)> {
    let url = std::env::var("GLASMAIL_DAV_URL").ok()?;
    let user = std::env::var("GLASMAIL_DAV_USER").ok()?;
    let pw = std::env::var("GLASMAIL_DAV_PASSWORD").ok()?;
    let pem = std::fs::read(std::env::var("GLASMAIL_DAV_CA").ok()?).ok()?;
    let url = Url::parse(&url).ok()?;
    let c = DavClient::with_root(&url, &user, &pw, &pem).ok()?;
    Some((c, url, user))
}

#[tokio::test]
#[ignore]
async fn calendar_roundtrip() {
    let Some((c, start, me)) = client() else { panic!("GLASMAIL_DAV_* nicht gesetzt") };
    let home = discover(&c, &[start], Kind::Calendar).await.expect("discover");
    let cals = calendar::calendars(&c, &home).await.expect("calendars");
    assert!(!cals.is_empty(), "kein Kalender gefunden");

    let t0 = 1_800_000_000;
    let mut input = EventInput {
        subject: "Glasmail Test ÄÖÜ, mit Komma; und Semikolon".into(),
        location: "Raum 1".into(),
        start: t0,
        end: t0 + 3600,
        all_day: false,
        body: Some("Zeile 1\nZeile 2".into()),
        attendees: vec![],
        reminder_minutes: Some(15),
        free_busy: "Busy".into(),
        calendar_id: None,
        version: None,
    };
    let id = calendar::create(&c, &home, &input).await.expect("create");

    let list = calendar::list(&c, &home, &me, t0 - 86_400, t0 + 86_400).await.expect("list");
    let ev = list.iter().find(|e| e.id == id).expect("neuer Termin fehlt in der Liste");
    assert_eq!(ev.subject, input.subject);
    assert_eq!((ev.start, ev.end), (t0, t0 + 3600));
    assert!(ev.can_edit);

    let d = calendar::get(&c, &home, &me, &id).await.expect("get");
    assert_eq!(d.body, "Zeile 1\nZeile 2");
    assert!(d.reminder_set);
    assert_eq!(d.reminder_minutes, 15);
    assert_eq!(d.event.location, "Raum 1");
    assert!(d.version.is_some());

    input.subject = "Geändert".into();
    input.start = t0 + 7200;
    input.end = t0 + 10_800;
    input.version = d.version.clone();
    let id2 = calendar::update(&c, &home, &id, &input).await.expect("update");
    let d2 = calendar::get(&c, &home, &me, &id2).await.expect("get nach update");
    assert_eq!(d2.event.subject, "Geändert");
    assert_eq!(d2.event.start, t0 + 7200);

    // Veralteter Stand → Konflikt statt Überschreiben
    input.version = d.version.clone();
    assert!(calendar::update(&c, &home, &id2, &input).await.is_err(), "alter ETag wurde akzeptiert");

    // Ganztägig anlegen
    let all = EventInput { all_day: true, start: t0, end: t0 + 86_400, version: None, ..input.clone() };
    let id3 = calendar::create(&c, &home, &all).await.expect("create ganztägig");
    let d3 = calendar::get(&c, &home, &me, &id3).await.expect("get ganztägig");
    assert!(d3.event.all_day);

    calendar::delete(&c, &home, &id2).await.expect("delete");
    calendar::delete(&c, &home, &id3).await.expect("delete ganztägig");
    let list = calendar::list(&c, &home, &me, t0 - 86_400, t0 + 86_400).await.expect("list nach delete");
    assert!(list.iter().all(|e| e.id != id2 && e.id != id3));
}

#[tokio::test]
#[ignore]
async fn contacts_roundtrip() {
    let Some((c, start, _)) = client() else { panic!("GLASMAIL_DAV_* nicht gesetzt") };
    let home = discover(&c, &[start], Kind::Contacts).await.expect("discover");

    let mut f = ContactFields {
        given_name: "Erika".into(),
        surname: "Mustermann".into(),
        company: "Beispiel GmbH".into(),
        department: "Einkauf".into(),
        email1: "erika@example.com".into(),
        mobile_phone: "+49 170 0000000".into(),
        street: "Hauptstraße 1".into(),
        postal_code: "12345".into(),
        city: "Berlin".into(),
        notes: "Notiz, mit Komma".into(),
        ..Default::default()
    };
    let id = contacts::create(&c, &home, &f).await.expect("create");

    let list = contacts::list(&c, &home).await.expect("list");
    let s = list.iter().find(|s| s.id == id).expect("neuer Kontakt fehlt");
    assert_eq!(s.email, "erika@example.com");

    let d = contacts::get(&c, &home, &id).await.expect("get");
    assert!(d.editable);
    assert_eq!(d.fields.city, "Berlin");
    assert_eq!(d.fields.notes, "Notiz, mit Komma");
    assert_eq!(d.fields.department, "Einkauf");

    f.job_title = "Leitung".into();
    f.city = "Hamburg".into();
    contacts::update(&c, &home, &id, &f, d.version.as_deref()).await.expect("update");
    let d2 = contacts::get(&c, &home, &id).await.expect("get nach update");
    assert_eq!(d2.fields.city, "Hamburg");
    assert_eq!(d2.fields.job_title, "Leitung");

    assert!(
        contacts::update(&c, &home, &id, &f, d.version.as_deref()).await.is_err(),
        "alter ETag wurde akzeptiert"
    );

    contacts::delete(&c, &home, &id).await.expect("delete");
    let list = contacts::list(&c, &home).await.expect("list nach delete");
    assert!(list.iter().all(|s| s.id != id));
}
