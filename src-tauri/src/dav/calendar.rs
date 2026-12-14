//! Kalender über CalDAV: Kalender auflisten, Termine im Zeitraum lesen, anlegen, ändern, löschen.
//!
//! Bearbeitet werden nur einfache Termine ohne Wiederholung und ohne Teilnehmer; Serien und
//! Besprechungen sind lesbar und löschbar (Löschen entfernt die ganze Serie).

use chrono::Utc;
use futures::future::join_all;
use url::Url;

use super::content::{self, serialize};
use super::ical;
use super::{collections, decode_id, encode_id, Collection, DavClient, Kind};
use crate::error::{AppError, AppResult};
use crate::pim::{validate_event, CalendarEvent, CalendarEventDetail, CalendarInfo, EventInput};

const ICS: &str = "text/calendar; charset=utf-8";

pub async fn calendars(c: &DavClient, home: &Url) -> AppResult<Vec<Collection>> {
    collections(c, home, Kind::Calendar).await
}

pub fn infos(cols: &[Collection]) -> Vec<CalendarInfo> {
    cols.iter()
        .map(|k| CalendarInfo { id: encode_id(&k.url, None), name: k.name.clone(), color: k.color.clone(), read_only: k.read_only })
        .collect()
}

fn stamp(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0).unwrap_or_default().format("%Y%m%dT%H%M%SZ").to_string()
}

/// Kalenderressourcen eines Kalenders im Zeitraum: (Adresse, ETag, iCalendar-Text).
async fn query(c: &DavClient, cal: &Url, start: i64, end: i64) -> AppResult<Vec<(Url, String)>> {
    let body = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"><c:time-range start="{}" end="{}"/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#,
        stamp(start),
        stamp(end)
    );
    let items = c.report(cal, body).await?;
    Ok(items
        .into_iter()
        .filter(|i| c.allowed(&i.url))
        .filter_map(|i| {
            let data = i.props.child("calendar-data")?.text.clone();
            (!data.trim().is_empty()).then_some((i.url, data))
        })
        .collect())
}

fn to_event(o: &ical::Occurrence, url: &Url, col: &Collection, me: &str) -> CalendarEvent {
    let ev = o.event;
    let is_meeting = ev.prop("ATTENDEE").is_some();
    let my_response = ical::my_response(ev, me);
    let organizer = ev.prop("ORGANIZER").map(ical::person).map(|p| if p.name.is_empty() { p.address } else { p.name });
    CalendarEvent {
        id: encode_id(url, o.instance),
        calendar_id: encode_id(&col.url, None),
        calendar_name: col.name.clone(),
        color: col.color.clone(),
        subject: ev.text("SUMMARY"),
        start: o.start,
        end: o.end,
        all_day: o.all_day,
        location: ev.text("LOCATION"),
        organizer: organizer.unwrap_or_default(),
        is_meeting,
        is_recurring: o.recurring,
        is_cancelled: ev.text("STATUS").eq_ignore_ascii_case("CANCELLED"),
        is_organizer: my_response == "Organizer",
        can_edit: !col.read_only && !o.recurring && !is_meeting,
        can_respond: false,
        delete_series: o.recurring,
        free_busy: ical::free_busy(ev),
        my_response,
    }
}

/// Alle Termine aller Kalender im Zeitraum [start, end).
pub async fn list(c: &DavClient, home: &Url, me: &str, start: i64, end: i64) -> AppResult<Vec<CalendarEvent>> {
    if end <= start || end - start > 400 * 86_400 {
        return Err(AppError::Validation("Ungültiger Zeitraum.".into()));
    }
    let cols = calendars(c, home).await?;
    let local = ical::local_tz();
    let results = join_all(cols.iter().map(|col| query(c, &col.url, start, end))).await;
    let mut out = Vec::new();
    let mut first_err = None;
    for (col, res) in cols.iter().zip(results) {
        match res {
            Ok(resources) => {
                for (url, data) in resources {
                    for cal in content::parse(&data).iter().filter(|x| x.name == "VCALENDAR") {
                        for o in ical::occurrences(cal, start, end, local) {
                            out.push(to_event(&o, &url, col, me));
                        }
                    }
                }
            }
            Err(e) => {
                log::warn!("Kalender konnte nicht gelesen werden: {}", e.kind());
                first_err.get_or_insert(e);
            }
        }
    }
    if out.is_empty() {
        if let Some(e) = first_err {
            return Err(e);
        }
    }
    out.sort_by_key(|e| (e.start, e.end));
    Ok(out)
}

/// Kalender, zu dem eine Ressource gehört (längstes passendes Präfix).
fn owner<'a>(cols: &'a [Collection], url: &Url) -> AppResult<&'a Collection> {
    cols.iter()
        .filter(|k| url.as_str().starts_with(k.url.as_str()))
        .max_by_key(|k| k.url.as_str().len())
        .ok_or_else(|| AppError::NotFound("Der Kalender dieses Termins wurde nicht gefunden.".into()))
}

async fn load(c: &DavClient, url: &Url) -> AppResult<(content::Component, Option<String>)> {
    let (body, etag) = c.get(url).await?;
    let cal = content::parse(&body)
        .into_iter()
        .find(|x| x.name == "VCALENDAR")
        .ok_or_else(|| AppError::Protocol("Der Termin konnte nicht gelesen werden.".into()))?;
    Ok((cal, etag))
}

pub async fn get(c: &DavClient, home: &Url, me: &str, id: &str) -> AppResult<CalendarEventDetail> {
    let (url, instance) = decode_id(c, id)?;
    let cols = calendars(c, home).await?;
    let col = owner(&cols, &url)?;
    let (cal, etag) = load(c, &url).await?;
    let local = ical::local_tz();
    // Vorkommen suchen: bei Serien das mit passender RECURRENCE-ID bzw. Startzeit
    let occ = match instance {
        Some(t) => ical::occurrences(&cal, t - 400 * 86_400, t + 400 * 86_400, local).into_iter().find(|o| o.instance == Some(t)),
        None => ical::occurrences(&cal, i64::MIN / 4, i64::MAX / 4, local).into_iter().next(),
    }
    .ok_or_else(|| AppError::NotFound("Termin".into()))?;
    let ev = occ.event;
    let (required, optional) = ical::attendees(ev);
    let reminder = ical::reminder(ev);
    Ok(CalendarEventDetail {
        event: to_event(&occ, &url, col, me),
        body: ev.text("DESCRIPTION"),
        required,
        optional,
        reminder_set: reminder.is_some(),
        reminder_minutes: reminder.unwrap_or(15),
        version: etag,
        can_invite: false,
    })
}

fn writable<'a>(cols: &'a [Collection], wanted: Option<&Url>) -> AppResult<&'a Collection> {
    match wanted {
        Some(u) => cols.iter().find(|k| &k.url == u),
        None => cols.iter().find(|k| !k.read_only),
    }
    .filter(|k| !k.read_only)
    .ok_or_else(|| AppError::Validation("Es ist kein beschreibbarer Kalender vorhanden.".into()))
}

fn new_uid() -> String {
    let r: [u8; 16] = rand::random();
    format!("{}@glasmail", r.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

pub async fn create(c: &DavClient, home: &Url, input: &EventInput) -> AppResult<String> {
    validate_event(input)?;
    if !input.attendees.is_empty() {
        return Err(AppError::Validation("Einladungen an Teilnehmer sind für diesen Kalender noch nicht verfügbar.".into()));
    }
    let cols = calendars(c, home).await?;
    let wanted = match &input.calendar_id {
        Some(id) => Some(decode_id(c, id)?.0),
        None => None,
    };
    let col = writable(&cols, wanted.as_ref())?;
    let uid = new_uid();
    let cal = ical::new_calendar(&uid, input, ical::local_tz(), Utc::now())?;
    let mut base = col.url.clone();
    if !base.path().ends_with('/') {
        base.set_path(&format!("{}/", base.path()));
    }
    let url = base.join(&format!("{}.ics", uid.replace('@', "-"))).map_err(|_| AppError::Validation("Ungültige Adresse.".into()))?;
    c.put(&url, ICS, serialize(&cal), None).await?;
    Ok(encode_id(&url, None))
}

pub async fn update(c: &DavClient, home: &Url, id: &str, input: &EventInput) -> AppResult<String> {
    validate_event(input)?;
    if !input.attendees.is_empty() {
        return Err(AppError::Validation("Einladungen an Teilnehmer sind für diesen Kalender noch nicht verfügbar.".into()));
    }
    let (url, instance) = decode_id(c, id)?;
    let cols = calendars(c, home).await?;
    if owner(&cols, &url)?.read_only {
        return Err(AppError::Validation("Dieser Kalender ist schreibgeschützt.".into()));
    }
    let (mut cal, etag) = load(c, &url).await?;
    let events: Vec<usize> = cal.children.iter().enumerate().filter(|(_, x)| x.name == "VEVENT").map(|(i, _)| i).collect();
    if instance.is_some() || events.len() != 1 || cal.children[events[0]].prop("RRULE").is_some() {
        return Err(AppError::Validation("Serientermine können in Glasmail noch nicht bearbeitet werden.".into()));
    }
    let ev = &mut cal.children[events[0]];
    if ev.prop("ATTENDEE").is_some() {
        return Err(AppError::Validation("Besprechungen mit Teilnehmern können in Glasmail noch nicht bearbeitet werden.".into()));
    }
    ical::apply_input(ev, input, ical::local_tz(), Utc::now())?;
    let expected = input.version.as_deref().or(etag.as_deref()).ok_or_else(|| {
        AppError::Protocol("Der Server liefert keinen Versionsstand; Änderungen werden zur Sicherheit nicht gespeichert.".into())
    })?;
    c.put(&url, ICS, serialize(&cal), Some(expected)).await?;
    Ok(encode_id(&url, None))
}

/// Löscht den Termin; bei Serien die ganze Serie.
pub async fn delete(c: &DavClient, home: &Url, id: &str) -> AppResult<()> {
    let (url, _) = decode_id(c, id)?;
    let cols = calendars(c, home).await?;
    if owner(&cols, &url)?.read_only {
        return Err(AppError::Validation("Dieser Kalender ist schreibgeschützt.".into()));
    }
    c.delete(&url, None).await
}
