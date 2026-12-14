//! Lokale Suche mit Alltagssprache, z. B. „die Rechnung von letzter Woche“ oder
//! „PDFs von Lena im März“. Regelbasiert (keine KI, kein Netzwerk): Zeitangaben, Absender,
//! Empfänger, Anhänge und Status werden erkannt, der Rest wird als Suchbegriff verwendet.
//! Die erkannte Deutung wird als Liste („Chips“) zurückgegeben, damit sie sichtbar ist.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone};
use rusqlite::types::Value;
use serde::Serialize;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct SearchSpec {
    pub terms: Vec<String>,
    pub from: Vec<String>,
    pub to: Vec<String>,
    pub after: Option<i64>,
    pub before: Option<i64>,
    pub attachment: bool,
    pub attachment_kind: Option<&'static str>,
    pub unread: bool,
    pub flagged: bool,
    pub chips: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub messages: Vec<crate::db::MessageSummary>,
    /// Erkannte Deutung der Eingabe
    pub interpretation: Vec<String>,
}

const STOP: &[&str] = &[
    "die", "der", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "mail", "mails", "e-mail", "e-mails",
    "email", "emails", "nachricht", "nachrichten", "zeig", "zeige", "zeigen", "such", "suche", "suchen", "finde", "finden",
    "alle", "meine", "mein", "meinen", "mir", "mich", "ich", "zu", "zum", "zur", "über", "ueber", "wegen", "bezüglich",
    "bzgl", "und", "oder", "aus", "im", "in", "am", "um", "bis", "mit", "vom", "von", "an", "für", "fuer", "was", "wo",
    "welche", "welcher", "gab", "gibt", "es", "habe", "hab", "hat", "bekommen", "erhalten", "geschickt", "geschrieben",
    "gesendet", "kam", "kamen", "da", "noch", "bitte", "irgendwas", "irgendwann",
];

const MONTHS: &[(&str, u32)] = &[
    ("januar", 1), ("jan", 1), ("jänner", 1), ("februar", 2), ("feb", 2), ("märz", 3), ("maerz", 3), ("mär", 3),
    ("april", 4), ("apr", 4), ("mai", 5), ("juni", 6), ("jun", 6), ("juli", 7), ("jul", 7), ("august", 8), ("aug", 8),
    ("september", 9), ("sep", 9), ("sept", 9), ("oktober", 10), ("okt", 10), ("november", 11), ("nov", 11),
    ("dezember", 12), ("dez", 12),
];

fn month(w: &str) -> Option<u32> {
    MONTHS.iter().find(|(n, _)| *n == w.trim_end_matches('.')).map(|(_, m)| *m)
}

fn number(w: &str) -> Option<i64> {
    match w {
        "einem" | "einer" | "einen" | "ein" | "eine" => Some(1),
        "zwei" => Some(2),
        "drei" => Some(3),
        "vier" => Some(4),
        "fünf" | "fuenf" => Some(5),
        "sechs" => Some(6),
        "sieben" => Some(7),
        "acht" => Some(8),
        "zehn" => Some(10),
        "zwölf" | "zwoelf" => Some(12),
        _ => w.parse().ok().filter(|n| (1..=1000).contains(n)),
    }
}

fn is_last(w: &str) -> bool {
    matches!(w, "letzte" | "letzten" | "letzter" | "letztes" | "vorige" | "vorigen" | "voriger" | "voriges" | "vergangene" | "vergangenen" | "vergangener")
}
fn is_this(w: &str) -> bool {
    matches!(w, "diese" | "diesen" | "dieser" | "dieses" | "aktuelle" | "aktuellen")
}

/// Wörter, die eine Zeitangabe einleiten (dann ist „von“ kein Absender)
fn starts_time(w: &str) -> bool {
    is_last(w) || is_this(w) || month(w).is_some() || matches!(w, "heute" | "gestern" | "vorgestern" | "vor" | "seit")
        || w.parse::<i32>().is_ok_and(|y| (1990..=2100).contains(&y))
        || parse_date(w, 2000).is_some()
}

fn parse_date(w: &str, default_year: i32) -> Option<NaiveDate> {
    let parts: Vec<&str> = w.trim_end_matches('.').split('.').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let d: u32 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let y: i32 = match parts.get(2) {
        Some(y) if !y.is_empty() => {
            let y: i32 = y.parse().ok()?;
            if y < 100 { 2000 + y } else { y }
        }
        _ => default_year,
    };
    NaiveDate::from_ymd_opt(y, m, d)
}

fn tokenize(q: &str) -> Vec<(String, String)> {
    // (klein, original); Text in Anführungszeichen bleibt ein Begriff
    let mut out = Vec::new();
    let mut rest = q.trim();
    while !rest.is_empty() {
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '„' | '“' | '»'));
        if let Some(qc) = quote {
            let inner = &rest[qc.len_utf8()..];
            let end = inner.find(['"', '“', '”', '«']).unwrap_or(inner.len());
            let phrase = inner[..end].trim();
            if !phrase.is_empty() {
                out.push((format!("\"{}", phrase.to_lowercase()), phrase.to_string()));
            }
            rest = inner[end..].trim_start_matches(['"', '“', '”', '«']).trim_start();
            continue;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let w = rest[..end].trim_matches(|c: char| matches!(c, ',' | ';' | '?' | '!' | ':' | '(' | ')'));
        if !w.is_empty() {
            out.push((w.to_lowercase(), w.to_string()));
        }
        rest = rest[end..].trim_start();
    }
    out
}

fn stem(w: &str) -> String {
    let n = w.chars().count();
    let strip = |s: &str, k: usize| s.chars().take(n - k).collect::<String>();
    if n >= 7 && w.ends_with("en") {
        strip(w, 2)
    } else if n >= 6 && (w.ends_with('n') || w.ends_with('e') || w.ends_with('s')) {
        strip(w, 1)
    } else {
        w.to_string()
    }
}

fn day_start(d: NaiveDate) -> i64 {
    Local
        .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap_or_default())
        .earliest()
        .map(|t| t.timestamp())
        .unwrap_or(0)
}

fn fmt(d: NaiveDate) -> String {
    d.format("%d.%m.%Y").to_string()
}

fn first_of(y: i32, m: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, 1).unwrap_or_default()
}
fn next_month(d: NaiveDate) -> NaiveDate {
    if d.month() == 12 { first_of(d.year() + 1, 1) } else { first_of(d.year(), d.month() + 1) }
}

pub fn parse(query: &str, now: DateTime<Local>) -> SearchSpec {
    let today = now.date_naive();
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let toks = tokenize(query);
    let mut s = SearchSpec::default();
    let mut range: Option<(NaiveDate, NaiveDate, String)> = None; // [von, bis)
    let mut since: Option<(NaiveDate, String)> = None;
    let mut i = 0;
    let word = |k: usize| toks.get(k).map(|t| t.0.as_str()).unwrap_or("");

    while i < toks.len() {
        let w = word(i);
        let next = word(i + 1);
        let orig = &toks[i].1;
        if let Some(phrase) = w.strip_prefix('"') {
            s.terms.push(phrase.to_string());
            i += 1;
            continue;
        }
        // Zeitangaben
        match w {
            "heute" => {
                range = Some((today, today + Duration::days(1), "heute".into()));
                i += 1;
                continue;
            }
            "gestern" => {
                let d = today - Duration::days(1);
                range = Some((d, today, "gestern".into()));
                i += 1;
                continue;
            }
            "vorgestern" => {
                let d = today - Duration::days(2);
                range = Some((d, d + Duration::days(1), "vorgestern".into()));
                i += 1;
                continue;
            }
            _ => {}
        }
        if is_this(w) || is_last(w) {
            let last = is_last(w);
            // „letzte 3 Tage“
            if let Some(n) = number(next) {
                let unit = word(i + 2);
                if let Some(days) = unit_days(unit, n) {
                    let from = today - Duration::days(days);
                    since = Some((from, format!("letzte {n} {}", unit_label(unit, n))));
                    i += 3;
                    continue;
                }
            }
            let r = match next {
                "woche" => Some(if last {
                    (monday - Duration::days(7), monday, "letzte Woche".to_string())
                } else {
                    (monday, today + Duration::days(1), "diese Woche".to_string())
                }),
                "monat" => {
                    let this = first_of(today.year(), today.month());
                    Some(if last {
                        let prev = if this.month() == 1 { first_of(this.year() - 1, 12) } else { first_of(this.year(), this.month() - 1) };
                        (prev, this, "letzter Monat".to_string())
                    } else {
                        (this, today + Duration::days(1), "dieser Monat".to_string())
                    })
                }
                "jahr" => Some(if last {
                    (first_of(today.year() - 1, 1), first_of(today.year(), 1), format!("{}", today.year() - 1))
                } else {
                    (first_of(today.year(), 1), today + Duration::days(1), "dieses Jahr".to_string())
                }),
                _ => None,
            };
            if let Some(r) = r {
                range = Some(r);
                i += 2;
                continue;
            }
        }
        if w == "vorjahr" {
            range = Some((first_of(today.year() - 1, 1), first_of(today.year(), 1), format!("{}", today.year() - 1)));
            i += 1;
            continue;
        }
        // „vor 3 Tagen“ / „vor einer Woche“
        if w == "vor" {
            if let (Some(n), Some(days)) = (number(next), number(next).and_then(|n| unit_days(word(i + 2), n))) {
                let d = today - Duration::days(days);
                let unit = word(i + 2);
                if unit.starts_with("tag") {
                    range = Some((d, d + Duration::days(1), format!("vor {n} {}", unit_label(unit, n))));
                } else {
                    // ungefähr: ± halbe Einheit
                    let half = (days / n / 2).max(1);
                    range = Some((d - Duration::days(half), d + Duration::days(half + 1), format!("vor {n} {}", unit_label(unit, n))));
                }
                i += 3;
                continue;
            }
        }
        // „in den letzten 14 Tagen“
        if w == "in" && next == "den" && is_last(word(i + 2)) {
            if let Some(n) = number(word(i + 3)) {
                if let Some(days) = unit_days(word(i + 4), n) {
                    since = Some((today - Duration::days(days), format!("letzte {n} {}", unit_label(word(i + 4), n))));
                    i += 5;
                    continue;
                }
            }
        }
        if w == "seit" {
            if let Some(m) = month(next) {
                let y = if m > today.month() { today.year() - 1 } else { today.year() };
                since = Some((first_of(y, m), format!("seit {}", fmt(first_of(y, m)))));
                i += 2;
                continue;
            }
            if let Some(d) = parse_date(next, today.year()) {
                since = Some((d, format!("seit {}", fmt(d))));
                i += 2;
                continue;
            }
        }
        if let Some(m) = month(w) {
            // „März“ allein nur als Zeitangabe, wenn kein üblicher Begriff gemeint sein kann („mai“ ist eindeutig genug)
            let year = word(i + 1).parse::<i32>().ok().filter(|y| (1990..=2100).contains(y));
            let y = year.unwrap_or(if m > today.month() { today.year() - 1 } else { today.year() });
            let from = first_of(y, m);
            range = Some((from, next_month(from), from.format("%m/%Y").to_string()));
            i += if year.is_some() { 2 } else { 1 };
            continue;
        }
        if let Ok(y) = w.parse::<i32>() {
            if (1990..=2100).contains(&y) && w.len() == 4 {
                range = Some((first_of(y, 1), first_of(y + 1, 1), y.to_string()));
                i += 1;
                continue;
            }
        }
        if let Some(d) = parse_date(w, today.year()) {
            range = Some((d, d + Duration::days(1), fmt(d)));
            i += 1;
            continue;
        }
        // Absender / Empfänger
        if (w == "von" || w == "vom" || w == "from") && !next.is_empty() && !starts_time(next) {
            // „von der Bank“: Artikel überspringen
            let (who, skip) = if matches!(next, "der" | "dem" | "den") { (word(i + 2), 3) } else { (next, 2) };
            if !who.is_empty() && !starts_time(who) && !STOP.contains(&who) {
                s.from.push(who.to_string());
                i += skip;
                continue;
            }
        }
        if (w == "an" || w == "to") && !next.is_empty() {
            let o = &toks[i + 1].1;
            if o.contains('@') || o.chars().next().is_some_and(char::is_uppercase) {
                s.to.push(next.to_string());
                i += 2;
                continue;
            }
        }
        if w.contains('@') && w.contains('.') {
            s.from.push(w.to_string());
            i += 1;
            continue;
        }
        // Anhänge
        if w == "mit" {
            if let Some(k) = attachment_word(next) {
                s.attachment = true;
                if k.is_some() {
                    s.attachment_kind = k;
                }
                i += 2;
                continue;
            }
            if next == "stern" || next == "markierung" || next == "fähnchen" {
                s.flagged = true;
                i += 2;
                continue;
            }
        }
        if matches!(w, "pdf" | "pdfs") {
            s.attachment = true;
            s.attachment_kind = Some("pdf");
            i += 1;
            continue;
        }
        if matches!(w, "anhang" | "anhänge" | "anhängen" | "anlage" | "anlagen" | "attachment" | "attachments") {
            s.attachment = true;
            i += 1;
            continue;
        }
        if matches!(w, "ungelesen" | "ungelesene" | "ungelesenen" | "neue" | "neuen") {
            s.unread = true;
            i += 1;
            continue;
        }
        if matches!(w, "markiert" | "markierte" | "markierten" | "gekennzeichnet" | "gekennzeichnete" | "favorisiert") {
            s.flagged = true;
            i += 1;
            continue;
        }
        if !STOP.contains(&w) && w.chars().count() >= 2 {
            let _ = orig;
            s.terms.push(stem(w));
        }
        i += 1;
    }

    if let Some((from, to, label)) = range {
        s.after = Some(day_start(from));
        s.before = Some(day_start(to));
        let last = to - Duration::days(1);
        s.chips.push(if from == last {
            format!("Zeitraum: {label} ({})", fmt(from))
        } else {
            format!("Zeitraum: {label} ({} – {})", fmt(from), fmt(last))
        });
    } else if let Some((from, label)) = since {
        s.after = Some(day_start(from));
        s.chips.push(format!("Zeitraum: {label} (ab {})", fmt(from)));
    }
    for f in &s.from {
        s.chips.push(format!("Von: {f}"));
    }
    for t in &s.to {
        s.chips.push(format!("An: {t}"));
    }
    match (s.attachment, s.attachment_kind) {
        (true, Some(k)) => s.chips.push(format!("Anhang: {}", kind_label(k))),
        (true, None) => s.chips.push("Mit Anhang".into()),
        _ => {}
    }
    if s.unread {
        s.chips.push("Ungelesen".into());
    }
    if s.flagged {
        s.chips.push("Markiert".into());
    }
    for t in &s.terms {
        s.chips.push(format!("Text: „{t}“"));
    }
    s
}

fn unit_days(unit: &str, n: i64) -> Option<i64> {
    if unit.starts_with("tag") {
        Some(n)
    } else if unit.starts_with("woche") {
        Some(n * 7)
    } else if unit.starts_with("monat") {
        Some(n * 30)
    } else if unit.starts_with("jahr") {
        Some(n * 365)
    } else {
        None
    }
}

fn unit_label(unit: &str, n: i64) -> &'static str {
    let one = n == 1;
    if unit.starts_with("tag") {
        if one { "Tag" } else { "Tage" }
    } else if unit.starts_with("woche") {
        if one { "Woche" } else { "Wochen" }
    } else if unit.starts_with("monat") {
        if one { "Monat" } else { "Monate" }
    } else if one {
        "Jahr"
    } else {
        "Jahre"
    }
}

/// Some(None) = Anhang allgemein, Some(Some(kind)) = bestimmter Typ
fn attachment_word(w: &str) -> Option<Option<&'static str>> {
    Some(match w {
        "anhang" | "anhängen" | "anhänge" | "anlage" | "anlagen" | "datei" | "dateien" | "attachment" => None,
        "pdf" | "pdfs" => Some("pdf"),
        "bild" | "bildern" | "bilder" | "foto" | "fotos" => Some("image"),
        "excel" | "tabelle" | "tabellen" => Some("spreadsheet"),
        "word" | "dokument" | "dokumenten" | "dokumente" => Some("document"),
        "präsentation" | "präsentationen" | "powerpoint" | "folien" => Some("presentation"),
        "zip" | "archiv" => Some("archive"),
        _ => return None,
    })
}

fn kind_label(k: &str) -> &'static str {
    match k {
        "pdf" => "PDF",
        "image" => "Bilder",
        "spreadsheet" => "Tabellen",
        "document" => "Dokumente",
        "presentation" => "Präsentationen",
        "archive" => "Archive",
        _ => "Datei",
    }
}

fn kind_sql(k: &str) -> &'static str {
    match k {
        "pdf" => "(lower(a.filename) LIKE '%.pdf' OR a.mime_type = 'application/pdf')",
        "image" => "(a.mime_type LIKE 'image/%')",
        "spreadsheet" => "(lower(a.filename) LIKE '%.xls%' OR lower(a.filename) LIKE '%.ods' OR lower(a.filename) LIKE '%.csv' OR a.mime_type LIKE '%spreadsheet%')",
        "document" => "(lower(a.filename) LIKE '%.doc%' OR lower(a.filename) LIKE '%.odt' OR lower(a.filename) LIKE '%.rtf' OR lower(a.filename) LIKE '%.txt')",
        "presentation" => "(lower(a.filename) LIKE '%.ppt%' OR lower(a.filename) LIKE '%.odp' OR lower(a.filename) LIKE '%.key')",
        "archive" => "(lower(a.filename) LIKE '%.zip' OR lower(a.filename) LIKE '%.rar' OR lower(a.filename) LIKE '%.7z' OR a.mime_type LIKE '%zip%')",
        _ => "1",
    }
}

/// SQL-Bedingungen und Parameter für die Suche (Alias `m` für messages).
pub fn where_clause(s: &SearchSpec) -> (String, Vec<Value>) {
    let mut sql = vec!["m.snoozed_until IS NULL".to_string()];
    let mut p: Vec<Value> = Vec::new();
    let like = |t: &str| Value::Text(format!("%{}%", crate::db::escape_like(t)));
    for t in &s.terms {
        let n = p.len() + 1;
        sql.push(format!(
            "(m.subject LIKE ?{n} ESCAPE '\\' OR m.from_name LIKE ?{n} ESCAPE '\\' OR m.from_addr LIKE ?{n} ESCAPE '\\'
              OR m.preview LIKE ?{n} ESCAPE '\\' OR m.body_text LIKE ?{n} ESCAPE '\\' OR m.to_json LIKE ?{n} ESCAPE '\\'
              OR EXISTS (SELECT 1 FROM attachments a WHERE a.message_id = m.id AND a.filename LIKE ?{n} ESCAPE '\\'))"
        ));
        p.push(like(t));
    }
    for f in &s.from {
        let n = p.len() + 1;
        sql.push(format!("(m.from_name LIKE ?{n} ESCAPE '\\' OR m.from_addr LIKE ?{n} ESCAPE '\\')"));
        p.push(like(f));
    }
    for t in &s.to {
        let n = p.len() + 1;
        sql.push(format!("(m.to_json LIKE ?{n} ESCAPE '\\' OR m.cc_json LIKE ?{n} ESCAPE '\\')"));
        p.push(like(t));
    }
    if let Some(a) = s.after {
        sql.push(format!("m.date >= ?{}", p.len() + 1));
        p.push(Value::Integer(a));
    }
    if let Some(b) = s.before {
        sql.push(format!("m.date < ?{}", p.len() + 1));
        p.push(Value::Integer(b));
    }
    if let Some(k) = s.attachment_kind {
        sql.push(format!("EXISTS (SELECT 1 FROM attachments a WHERE a.message_id = m.id AND {})", kind_sql(k)));
    } else if s.attachment {
        sql.push("m.has_attachments = 1".into());
    }
    if s.unread {
        sql.push("m.seen = 0".into());
    }
    if s.flagged {
        sql.push("m.flagged = 1".into());
    }
    (sql.join(" AND "), p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(y: i32, m: u32, d: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, m, d, 15, 0, 0).unwrap()
    }
    fn day(y: i32, m: u32, d: u32) -> i64 {
        day_start(NaiveDate::from_ymd_opt(y, m, d).unwrap())
    }

    #[test]
    fn invoice_last_week() {
        // Montag, 14.12.2026
        let s = parse("die Rechnung von letzter Woche", at(2026, 12, 14));
        assert_eq!(s.terms, vec!["rechnung"]);
        assert!(s.from.is_empty());
        assert_eq!(s.after, Some(day(2026, 12, 7)));
        assert_eq!(s.before, Some(day(2026, 12, 14)));
        assert_eq!(s.chips[0], "Zeitraum: letzte Woche (07.12.2026 – 13.12.2026)");
    }

    #[test]
    fn sender_month_and_pdf() {
        let s = parse("PDFs von Lena im März", at(2026, 12, 14));
        assert_eq!(s.from, vec!["lena"]);
        assert_eq!(s.attachment_kind, Some("pdf"));
        assert_eq!(s.after, Some(day(2026, 3, 1)));
        assert_eq!(s.before, Some(day(2026, 4, 1)));
        assert!(s.terms.is_empty());

        let s = parse("Angebote mit Anhang aus dem November 2025", at(2026, 12, 14));
        assert_eq!(s.terms, vec!["angebot"]);
        assert!(s.attachment && s.attachment_kind.is_none());
        assert_eq!(s.after, Some(day(2025, 11, 1)));
    }

    #[test]
    fn relative_and_status() {
        let s = parse("ungelesene Mails der letzten 3 Tage", at(2026, 12, 14));
        assert!(s.unread);
        assert_eq!(s.after, Some(day(2026, 12, 11)));
        assert_eq!(s.before, None);

        let s = parse("gestern an Tom", at(2026, 12, 14));
        assert_eq!(s.to, vec!["tom"]);
        assert_eq!((s.after, s.before), (Some(day(2026, 12, 13)), Some(day(2026, 12, 14))));

        let s = parse("Kontoauszug von der Sparkasse", at(2026, 12, 14));
        assert_eq!(s.from, vec!["sparkasse"]);
        assert_eq!(s.terms, vec!["kontoauszug"]);

        let s = parse("an mich wegen Urlaub", at(2026, 12, 14));
        assert!(s.to.is_empty());
        assert_eq!(s.terms, vec!["urlaub"]);

        let s = parse("\"von zu Hause\" vor 2 Wochen", at(2026, 12, 14));
        assert_eq!(s.terms, vec!["von zu hause"]);
        assert!(s.after.is_some());
    }

    #[test]
    fn plain_words_stay_terms() {
        let s = parse("Projekt Phoenix", at(2026, 12, 14));
        assert_eq!(s.terms, vec!["projekt", "phoenix"]);
        assert!(s.after.is_none() && s.from.is_empty());
        let (sql, p) = where_clause(&s);
        assert_eq!(p.len(), 2);
        assert!(sql.contains("?2"));
    }
}
