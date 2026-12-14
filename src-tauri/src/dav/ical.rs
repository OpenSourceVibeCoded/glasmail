//! Termine aus iCalendar-Daten lesen (inkl. Serien und Ausnahmen) und schreiben.
//!
//! Zeitangaben: UTC („…Z“), mit TZID (IANA-Name; Windows-Namen aus Outlook werden
//! umgesetzt), ohne Zone (lokale Zeit) oder als Datum (ganztägig, lokale Mitternacht).
//! Serien werden mit dem `rrule`-Crate aufgelöst; EXDATE und abweichende Vorkommen
//! (RECURRENCE-ID) werden berücksichtigt.

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

use super::content::{escape, Component, Prop};
use crate::db::EmailAddr;
use crate::error::{AppError, AppResult};
use crate::pim::EventInput;

/// Zeitzone des Rechners (IANA), sonst UTC.
pub fn local_tz() -> Tz {
    iana_time_zone::get_timezone().ok().and_then(|n| n.parse().ok()).unwrap_or(Tz::UTC)
}

fn tz_from_id(id: &str, local: Tz) -> Tz {
    let id = id.trim().trim_matches('"');
    if let Ok(tz) = id.parse::<Tz>() {
        return tz;
    }
    // Manche Server/Clients schreiben Präfixe wie „/freeassociation.sourceforge.net/Europe/Berlin“
    if let Some(tz) = id.rsplit('/').collect::<Vec<_>>().windows(2).find_map(|w| format!("{}/{}", w[1], w[0]).parse::<Tz>().ok()) {
        return tz;
    }
    // Windows-Zonennamen (Outlook/Exchange)
    for tz in chrono_tz::TZ_VARIANTS {
        if crate::ews::windows_zone_for(tz.name()) == Some(id) {
            return tz;
        }
    }
    local
}

/// Zeitpunkt einer Eigenschaft (DTSTART, DTEND, RECURRENCE-ID, EXDATE-Einzelwert).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct When {
    pub utc: DateTime<Utc>,
    pub all_day: bool,
    /// Zone, in der die Serie gerechnet wird
    pub tz: Tz,
}

fn resolve(tz: Tz, naive: NaiveDateTime) -> DateTime<Utc> {
    match tz.from_local_datetime(&naive) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(a, _) => a.with_timezone(&Utc),
        // Zeitumstellung: nicht existierende Uhrzeit eine Stunde später
        LocalResult::None => tz
            .from_local_datetime(&(naive + Duration::hours(1)))
            .earliest()
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_else(|| Utc.from_utc_datetime(&naive)),
    }
}

pub fn parse_value(value: &str, tzid: Option<&str>, date_param: bool, local: Tz) -> Option<When> {
    let v = value.trim();
    if date_param || (v.len() == 8 && v.chars().all(|c| c.is_ascii_digit())) {
        let d = NaiveDate::parse_from_str(&v[..8.min(v.len())], "%Y%m%d").ok()?;
        return Some(When { utc: resolve(local, d.and_hms_opt(0, 0, 0)?), all_day: true, tz: local });
    }
    if let Some(z) = v.strip_suffix('Z').or_else(|| v.strip_suffix('z')) {
        let n = NaiveDateTime::parse_from_str(z, "%Y%m%dT%H%M%S").ok()?;
        let tz = tzid.map(|t| tz_from_id(t, local)).unwrap_or(Tz::UTC);
        return Some(When { utc: Utc.from_utc_datetime(&n), all_day: false, tz });
    }
    let n = NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?;
    let tz = tzid.map(|t| tz_from_id(t, local)).unwrap_or(local);
    Some(When { utc: resolve(tz, n), all_day: false, tz })
}

pub fn parse_when(p: &Prop, local: Tz) -> Option<When> {
    let date = p.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
    parse_value(p.value.split(',').next()?, p.param("TZID"), date, local)
}

/// ISO-8601-Dauer (P1D, PT1H30M, -PT15M, P2W) in Sekunden.
pub fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix('P')?;
    let mut total = 0i64;
    let mut num = String::new();
    let mut in_time = false;
    for c in s.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match (c, in_time) {
                    ('W', false) => 604_800,
                    ('D', false) => 86_400,
                    ('H', true) => 3600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
            }
        }
    }
    if !num.is_empty() {
        return None;
    }
    Some(if neg { -total } else { total })
}

/// Ein Vorkommen eines Termins im angefragten Zeitraum.
#[derive(Debug, Clone)]
pub struct Occurrence<'a> {
    pub event: &'a Component,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// Bei Serien: ursprünglicher Beginn dieses Vorkommens (RECURRENCE-ID)
    pub instance: Option<i64>,
    pub recurring: bool,
}

fn span(ev: &Component, start: &When, local: Tz) -> i64 {
    if let Some(end) = ev.prop("DTEND").and_then(|p| parse_when(p, local)) {
        return (end.utc - start.utc).num_seconds().max(0);
    }
    if let Some(d) = ev.prop("DURATION").and_then(|p| parse_duration(&p.value)) {
        return d.max(0);
    }
    if start.all_day {
        86_400
    } else {
        0
    }
}

/// UNTIL in UTC umschreiben (rrule verlangt bei zonierten Startzeiten UTC).
fn normalize_rrule(rule: &str, start: &When) -> String {
    rule.split(';')
        .map(|part| {
            let Some(v) = part.strip_prefix("UNTIL=").or_else(|| part.strip_prefix("until=")) else {
                return part.to_string();
            };
            let until = if v.len() == 8 {
                NaiveDate::parse_from_str(v, "%Y%m%d")
                    .ok()
                    .and_then(|d| d.and_hms_opt(23, 59, 59))
                    .map(|n| resolve(start.tz, n))
            } else if v.ends_with('Z') || v.ends_with('z') {
                NaiveDateTime::parse_from_str(&v[..v.len() - 1], "%Y%m%dT%H%M%S").ok().map(|n| Utc.from_utc_datetime(&n))
            } else {
                NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok().map(|n| resolve(start.tz, n))
            };
            match until {
                Some(u) => format!("UNTIL={}", u.format("%Y%m%dT%H%M%SZ")),
                None => part.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn rtz(tz: Tz) -> rrule::Tz {
    rrule::Tz::Tz(tz)
}

/// Startzeiten einer Serie im Bereich [from, to) (UTC-Sekunden).
fn series_starts(ev: &Component, start: &When, from: i64, to: i64, local: Tz) -> Option<Vec<i64>> {
    let rule = ev.prop("RRULE")?;
    let tz = rtz(start.tz);
    let dt_start = start.utc.with_timezone(&tz);
    let parsed: rrule::RRule<rrule::Unvalidated> = normalize_rrule(&rule.value, start).parse().ok()?;
    let validated = parsed.validate(dt_start).ok()?;
    let mut set = rrule::RRuleSet::new(dt_start).rrule(validated);
    for p in ev.props_named("EXDATE") {
        let date = p.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
        for v in p.value.split(',') {
            if let Some(w) = parse_value(v, p.param("TZID"), date, local) {
                set = set.exdate(w.utc.with_timezone(&tz));
            }
        }
    }
    for p in ev.props_named("RDATE") {
        if p.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("PERIOD")) {
            continue;
        }
        let date = p.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
        for v in p.value.split(',') {
            if let Some(w) = parse_value(v, p.param("TZID"), date, local) {
                set = set.rdate(w.utc.with_timezone(&tz));
            }
        }
    }
    let after = Utc.timestamp_opt(from - 1, 0).single()?.with_timezone(&tz);
    let before = Utc.timestamp_opt(to, 0).single()?.with_timezone(&tz);
    let res = set.after(after).before(before).all(2000);
    Some(res.dates.into_iter().map(|d| d.timestamp()).collect())
}

/// Alle Vorkommen der Termine eines VCALENDAR, die [from, to) berühren.
pub fn occurrences<'a>(cal: &'a Component, from: i64, to: i64, local: Tz) -> Vec<Occurrence<'a>> {
    let events: Vec<&Component> = cal.children.iter().filter(|c| c.name == "VEVENT").collect();
    let mut out = Vec::new();
    for ev in &events {
        if ev.prop("RECURRENCE-ID").is_some() {
            continue;
        }
        let Some(start) = ev.prop("DTSTART").and_then(|p| parse_when(p, local)) else { continue };
        let len = span(ev, &start, local);
        let uid = ev.text("UID");
        // Abweichende Vorkommen dieser Serie
        let overrides: Vec<(i64, &Component)> = events
            .iter()
            .filter(|o| o.text("UID") == uid)
            .filter_map(|o| Some((parse_when(o.prop("RECURRENCE-ID")?, local)?.utc.timestamp(), *o)))
            .collect();
        let recurring = ev.prop("RRULE").is_some();
        if recurring {
            let starts = series_starts(ev, &start, from - len.max(0), to, local).unwrap_or_else(|| vec![start.utc.timestamp()]);
            for s in starts {
                if overrides.iter().any(|(r, _)| *r == s) {
                    continue;
                }
                if s < to && s + len.max(1) > from {
                    out.push(Occurrence { event: ev, start: s, end: s + len, all_day: start.all_day, instance: Some(s), recurring: true });
                }
            }
        } else {
            let s = start.utc.timestamp();
            if s < to && s + len.max(1) > from {
                out.push(Occurrence { event: ev, start: s, end: s + len, all_day: start.all_day, instance: None, recurring: false });
            }
        }
        for (rid, o) in overrides {
            let Some(os) = o.prop("DTSTART").and_then(|p| parse_when(p, local)) else { continue };
            let olen = span(o, &os, local);
            let s = os.utc.timestamp();
            if s < to && s + olen.max(1) > from {
                out.push(Occurrence { event: o, start: s, end: s + olen, all_day: os.all_day, instance: Some(rid), recurring: true });
            }
        }
    }
    // Einzelne Ausnahmen ohne Serie (z. B. nur eine Einladung zu einem Vorkommen)
    for o in &events {
        let Some(rid) = o.prop("RECURRENCE-ID").and_then(|p| parse_when(p, local)) else { continue };
        let uid = o.text("UID");
        if events.iter().any(|m| m.prop("RECURRENCE-ID").is_none() && m.text("UID") == uid) {
            continue;
        }
        let Some(os) = o.prop("DTSTART").and_then(|p| parse_when(p, local)) else { continue };
        let olen = span(o, &os, local);
        let s = os.utc.timestamp();
        if s < to && s + olen.max(1) > from {
            out.push(Occurrence { event: o, start: s, end: s + olen, all_day: os.all_day, instance: Some(rid.utc.timestamp()), recurring: true });
        }
    }
    out
}

pub fn mailto(v: &str) -> String {
    let v = v.trim();
    v.strip_prefix("mailto:").or_else(|| v.strip_prefix("MAILTO:")).unwrap_or(v).to_string()
}

pub fn person(p: &Prop) -> EmailAddr {
    EmailAddr { name: p.param("CN").map(|s| s.trim().to_string()).unwrap_or_default(), address: mailto(&p.value) }
}

/// Teilnehmer, aufgeteilt in Pflicht- und optionale Teilnehmer.
pub fn attendees(ev: &Component) -> (Vec<EmailAddr>, Vec<EmailAddr>) {
    let mut req = Vec::new();
    let mut opt = Vec::new();
    for a in ev.props_named("ATTENDEE") {
        let role = a.param("ROLE").unwrap_or("REQ-PARTICIPANT");
        if role.eq_ignore_ascii_case("NON-PARTICIPANT") {
            continue;
        }
        if role.eq_ignore_ascii_case("OPT-PARTICIPANT") {
            opt.push(person(a));
        } else {
            req.push(person(a));
        }
    }
    (req, opt)
}

/// Eigene Antwort im Stil der EWS-Werte.
pub fn my_response(ev: &Component, me: &str) -> String {
    let organizer = ev.prop("ORGANIZER").map(|p| mailto(&p.value)).unwrap_or_default();
    if ev.prop("ATTENDEE").is_none() || organizer.is_empty() || organizer.eq_ignore_ascii_case(me) {
        return "Organizer".into();
    }
    let Some(a) = ev.props_named("ATTENDEE").find(|a| mailto(&a.value).eq_ignore_ascii_case(me)) else {
        return "Unknown".into();
    };
    match a.param("PARTSTAT").unwrap_or("NEEDS-ACTION").to_ascii_uppercase().as_str() {
        "ACCEPTED" => "Accept",
        "TENTATIVE" => "Tentative",
        "DECLINED" => "Decline",
        _ => "NoResponseReceived",
    }
    .into()
}

pub fn free_busy(ev: &Component) -> String {
    if ev.text("TRANSP").eq_ignore_ascii_case("TRANSPARENT") {
        "Free".into()
    } else if ev.text("STATUS").eq_ignore_ascii_case("TENTATIVE") {
        "Tentative".into()
    } else {
        "Busy".into()
    }
}

/// Erste Erinnerung (Minuten vor Beginn), falls vorhanden.
pub fn reminder(ev: &Component) -> Option<i32> {
    ev.children.iter().filter(|c| c.name == "VALARM").find_map(|a| {
        let t = a.prop("TRIGGER")?;
        if t.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME")) {
            return None;
        }
        let secs = parse_duration(&t.value)?;
        Some(((-secs).max(0) / 60) as i32)
    })
}

fn utc_stamp(t: DateTime<Utc>) -> String {
    t.format("%Y%m%dT%H%M%SZ").to_string()
}

fn date_props(input: &EventInput, local: Tz) -> AppResult<(Prop, Prop)> {
    let to_utc = |s: i64| Utc.timestamp_opt(s, 0).single().ok_or_else(|| AppError::Validation("Ungültige Zeit.".into()));
    if input.all_day {
        let s = to_utc(input.start)?.with_timezone(&local).date_naive();
        let mut e = to_utc(input.end)?.with_timezone(&local).date_naive();
        if e <= s {
            e = s.succ_opt().unwrap_or(s);
        }
        let d = |n: NaiveDate| format!("{:04}{:02}{:02}", n.year(), n.month(), n.day());
        Ok((
            Prop::new("DTSTART", d(s)).with_param("VALUE", "DATE"),
            Prop::new("DTEND", d(e)).with_param("VALUE", "DATE"),
        ))
    } else {
        Ok((Prop::new("DTSTART", utc_stamp(to_utc(input.start)?)), Prop::new("DTEND", utc_stamp(to_utc(input.end)?))))
    }
}

fn alarm(minutes: i32) -> Component {
    let mut a = Component::new("VALARM");
    a.props.push(Prop::new("ACTION", "DISPLAY"));
    a.props.push(Prop::new("DESCRIPTION", "Erinnerung"));
    a.props.push(Prop::new("TRIGGER", if minutes == 0 { "PT0S".to_string() } else { format!("-PT{minutes}M") }));
    a
}

/// Übernimmt die Eingaben in einen (neuen oder vorhandenen) VEVENT. Andere Eigenschaften bleiben erhalten.
pub fn apply_input(ev: &mut Component, input: &EventInput, local: Tz, now: DateTime<Utc>) -> AppResult<()> {
    let (s, e) = date_props(input, local)?;
    ev.set("DTSTART", Some(s));
    ev.remove("DURATION");
    ev.set("DTEND", Some(e));
    ev.set_text("SUMMARY", input.subject.trim());
    ev.set_text("LOCATION", input.location.trim());
    if let Some(b) = &input.body {
        ev.set("DESCRIPTION", (!b.trim().is_empty()).then(|| Prop::new("DESCRIPTION", escape(b))));
    }
    ev.set("TRANSP", Some(Prop::new("TRANSP", if input.free_busy == "Free" { "TRANSPARENT" } else { "OPAQUE" })));
    if input.free_busy == "Tentative" {
        ev.set("STATUS", Some(Prop::new("STATUS", "TENTATIVE")));
    } else if ev.text("STATUS").eq_ignore_ascii_case("TENTATIVE") {
        ev.remove("STATUS");
    }
    let seq = ev.text("SEQUENCE").parse::<i64>().map(|n| n + 1).unwrap_or(0);
    ev.set("SEQUENCE", Some(Prop::new("SEQUENCE", seq.to_string())));
    ev.set("DTSTAMP", Some(Prop::new("DTSTAMP", utc_stamp(now))));
    ev.set("LAST-MODIFIED", Some(Prop::new("LAST-MODIFIED", utc_stamp(now))));
    ev.children.retain(|c| c.name != "VALARM");
    if let Some(m) = input.reminder_minutes {
        ev.children.push(alarm(m));
    }
    Ok(())
}

/// Neuer Kalendereintrag mit genau einem Termin.
pub fn new_calendar(uid: &str, input: &EventInput, local: Tz, now: DateTime<Utc>) -> AppResult<Component> {
    let mut ev = Component::new("VEVENT");
    ev.props.push(Prop::new("UID", escape(uid)));
    ev.props.push(Prop::new("CREATED", utc_stamp(now)));
    apply_input(&mut ev, input, local, now)?;
    let mut cal = Component::new("VCALENDAR");
    cal.props.push(Prop::new("VERSION", "2.0"));
    cal.props.push(Prop::new("PRODID", concat!("-//Glasmail//Glasmail ", env!("CARGO_PKG_VERSION"), "//DE")));
    cal.props.push(Prop::new("CALSCALE", "GREGORIAN"));
    cal.children.push(ev);
    Ok(cal)
}

#[cfg(test)]
mod tests {
    use super::super::content::{parse, serialize};
    use super::*;

    const BERLIN: Tz = chrono_tz::Europe::Berlin;

    fn ts(y: i32, m: u32, d: u32, h: u32, mi: u32) -> i64 {
        Utc.with_ymd_and_hms(y, m, d, h, mi, 0).unwrap().timestamp()
    }

    #[test]
    fn time_values() {
        let w = parse_value("20261214T093000", Some("Europe/Berlin"), false, Tz::UTC).unwrap();
        assert_eq!(w.utc.timestamp(), ts(2026, 12, 14, 8, 30));
        let w = parse_value("20261214T093000Z", None, false, BERLIN).unwrap();
        assert_eq!(w.utc.timestamp(), ts(2026, 12, 14, 9, 30));
        let w = parse_value("20261214", None, true, BERLIN).unwrap();
        assert!(w.all_day);
        assert_eq!(w.utc.timestamp(), ts(2026, 12, 13, 23, 0));
        // Windows-Zonenname aus Outlook
        let w = parse_value("20260701T120000", Some("W. Europe Standard Time"), false, Tz::UTC).unwrap();
        assert_eq!(w.utc.timestamp(), ts(2026, 7, 1, 10, 0));
        assert_eq!(parse_duration("PT1H30M"), Some(5400));
        assert_eq!(parse_duration("-PT15M"), Some(-900));
        assert_eq!(parse_duration("P1W"), Some(604_800));
        assert_eq!(parse_duration("P1DT2H"), Some(93_600));
        assert_eq!(parse_duration("X"), None);
    }

    const SERIES: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:s1\r\nSUMMARY:Jour fixe\r\nDTSTART;TZID=Europe/Berlin:20261102T090000\r\nDTEND;TZID=Europe/Berlin:20261102T093000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20261231T235959Z\r\nEXDATE;TZID=Europe/Berlin:20261116T090000\r\nBEGIN:VALARM\r\nTRIGGER:-PT10M\r\nACTION:DISPLAY\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:s1\r\nRECURRENCE-ID;TZID=Europe/Berlin:20261123T090000\r\nSUMMARY:Jour fixe (verschoben)\r\nDTSTART;TZID=Europe/Berlin:20261124T140000\r\nDTEND;TZID=Europe/Berlin:20261124T143000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn expands_series_with_exdate_and_override() {
        let cal = &parse(SERIES)[0];
        let occ = occurrences(cal, ts(2026, 11, 1, 0, 0), ts(2026, 12, 1, 0, 0), BERLIN);
        let mut starts: Vec<(i64, String)> = occ.iter().map(|o| (o.start, o.event.text("SUMMARY"))).collect();
        starts.sort();
        assert_eq!(
            starts,
            vec![
                (ts(2026, 11, 2, 8, 0), "Jour fixe".into()),
                (ts(2026, 11, 9, 8, 0), "Jour fixe".into()),
                // 16.11. ausgenommen, 23.11. auf den 24.11. verschoben
                (ts(2026, 11, 24, 13, 0), "Jour fixe (verschoben)".into()),
                (ts(2026, 11, 30, 8, 0), "Jour fixe".into()),
            ]
        );
        assert!(occ.iter().all(|o| o.recurring && o.end - o.start == 1800));
        assert_eq!(reminder(occ[0].event), Some(10));
    }

    #[test]
    fn series_across_dst_keeps_local_time() {
        let src = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:d\r\nDTSTART;TZID=Europe/Berlin:20261019T090000\r\nDURATION:PT1H\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let cal = &parse(src)[0];
        let occ = occurrences(cal, ts(2026, 10, 1, 0, 0), ts(2026, 12, 1, 0, 0), BERLIN);
        let s: Vec<i64> = occ.iter().map(|o| o.start).collect();
        // Sommerzeit endet am 25.10.2026: 09:00 Ortszeit bleibt 09:00
        assert_eq!(s, vec![ts(2026, 10, 19, 7, 0), ts(2026, 10, 26, 8, 0), ts(2026, 11, 2, 8, 0)]);
    }

    #[test]
    fn all_day_and_single_events() {
        let src = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Urlaub\r\nDTSTART;VALUE=DATE:20261221\r\nDTEND;VALUE=DATE:20261224\r\nTRANSP:TRANSPARENT\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let cal = &parse(src)[0];
        let occ = occurrences(cal, ts(2026, 12, 1, 0, 0), ts(2027, 1, 1, 0, 0), BERLIN);
        assert_eq!(occ.len(), 1);
        assert!(occ[0].all_day && !occ[0].recurring);
        assert_eq!(occ[0].end - occ[0].start, 3 * 86_400);
        assert_eq!(free_busy(occ[0].event), "Free");
        // außerhalb des Bereichs
        assert!(occurrences(cal, ts(2027, 1, 1, 0, 0), ts(2027, 2, 1, 0, 0), BERLIN).is_empty());
    }

    #[test]
    fn responses_and_attendees() {
        let src = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:m\r\nDTSTART:20261214T090000Z\r\nORGANIZER;CN=Chefin:mailto:chefin@example.com\r\nATTENDEE;CN=Ich;PARTSTAT=TENTATIVE:mailto:ich@example.com\r\nATTENDEE;ROLE=OPT-PARTICIPANT:mailto:gast@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let ev = &parse(src)[0].children[0];
        assert_eq!(my_response(ev, "ICH@example.com"), "Tentative");
        assert_eq!(my_response(ev, "chefin@example.com"), "Organizer");
        let (r, o) = attendees(ev);
        assert_eq!(r[0].name, "Ich");
        assert_eq!(o[0].address, "gast@example.com");
    }

    fn input(all_day: bool) -> EventInput {
        EventInput {
            subject: "Planung; Q1".into(),
            location: "Raum 2".into(),
            start: ts(2026, 12, 14, 9, 0),
            end: ts(2026, 12, 14, 10, 0),
            all_day,
            body: Some("Zeile 1\nZeile 2".into()),
            attendees: vec![],
            reminder_minutes: Some(15),
            free_busy: "Busy".into(),
            calendar_id: None,
            version: None,
        }
    }

    #[test]
    fn writes_and_rereads_event() {
        let now = Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap();
        let cal = new_calendar("uid-1@glasmail", &input(false), BERLIN, now).unwrap();
        let text = serialize(&cal);
        let back = &parse(&text)[0];
        let ev = &back.children[0];
        assert_eq!(ev.text("SUMMARY"), "Planung; Q1");
        assert_eq!(ev.text("DESCRIPTION"), "Zeile 1\nZeile 2");
        assert_eq!(reminder(ev), Some(15));
        let occ = occurrences(back, ts(2026, 12, 14, 0, 0), ts(2026, 12, 15, 0, 0), BERLIN);
        assert_eq!((occ[0].start, occ[0].end), (ts(2026, 12, 14, 9, 0), ts(2026, 12, 14, 10, 0)));

        // Ganztägig: lokale Daten
        let mut i = input(true);
        i.start = ts(2026, 12, 13, 23, 0); // 14.12. 00:00 Berlin
        i.end = ts(2026, 12, 14, 23, 0);
        let cal = new_calendar("uid-2", &i, BERLIN, now).unwrap();
        let ev = &cal.children[0];
        assert_eq!(ev.prop("DTSTART").unwrap().value, "20261214");
        assert_eq!(ev.prop("DTEND").unwrap().value, "20261215");

        // Bearbeiten erhält fremde Eigenschaften und erhöht SEQUENCE
        let mut ev = cal.children[0].clone();
        ev.props.push(Prop::new("X-FREMD", "bleibt"));
        let mut i2 = input(false);
        i2.body = None;
        i2.reminder_minutes = None;
        apply_input(&mut ev, &i2, BERLIN, now).unwrap();
        assert_eq!(ev.text("X-FREMD"), "bleibt");
        assert_eq!(ev.text("DESCRIPTION"), "Zeile 1\nZeile 2");
        assert_eq!(ev.text("SEQUENCE"), "1");
        assert!(reminder(&ev).is_none());
    }
}
