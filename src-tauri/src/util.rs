//! Kleine, gut testbare Hilfsfunktionen.

use base64::Engine;

/// Dekodiert IMAP-„modified UTF-7“ (RFC 3501, Abschnitt 5.1.3) für die Anzeige von Ordnernamen.
/// Für Serverbefehle wird immer der unveränderte Originalname verwendet.
pub fn decode_imap_utf7(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        if let Some(after) = rest.strip_prefix('&') {
            if let Some(end) = after.find('-') {
                let segment = &after[..end];
                if segment.is_empty() {
                    out.push('&');
                } else {
                    match decode_utf7_segment(segment) {
                        Some(s) => out.push_str(&s),
                        None => out.push_str(&rest[..end + 2]),
                    }
                }
                i += end + 2;
                continue;
            }
            out.push_str(rest);
            break;
        }
        let ch = rest.chars().next().unwrap_or('\u{FFFD}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_utf7_segment(segment: &str) -> Option<String> {
    let b64 = segment.replace(',', "/");
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(b64.as_bytes())
        .ok()?;
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16(&units).ok()
}

/// Kodiert einen Ordnernamen als IMAP-„modified UTF-7“ (RFC 3501, Abschnitt 5.1.3),
/// z. B. für CREATE. Gegenstück zu [`decode_imap_utf7`].
pub fn encode_imap_utf7(input: &str) -> String {
    fn flush(out: &mut String, buf: &mut Vec<u16>) {
        if buf.is_empty() {
            return;
        }
        let bytes: Vec<u8> = buf.iter().flat_map(|u| u.to_be_bytes()).collect();
        let b64 = base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes);
        out.push('&');
        out.push_str(&b64.replace('/', ","));
        out.push('-');
        buf.clear();
    }
    let mut out = String::with_capacity(input.len());
    let mut buf: Vec<u16> = Vec::new();
    for ch in input.chars() {
        if (' '..='~').contains(&ch) {
            flush(&mut out, &mut buf);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut units = [0u16; 2];
            buf.extend_from_slice(ch.encode_utf16(&mut units));
        }
    }
    flush(&mut out, &mut buf);
    out
}

/// Prüft einen neuen Ordnernamen und gibt ihn bereinigt zurück. `delimiter` ist das
/// Trennzeichen der Ordnerhierarchie, das im Namen nicht vorkommen darf.
pub fn validate_folder_name(name: &str, delimiter: Option<&str>) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Bitte einen Ordnernamen eingeben.".into());
    }
    if name.chars().count() > 100 {
        return Err("Der Ordnername ist zu lang (höchstens 100 Zeichen).".into());
    }
    if name.chars().any(|c| c.is_control()) {
        return Err("Der Ordnername enthält unzulässige Zeichen.".into());
    }
    if let Some(d) = delimiter.filter(|d| !d.is_empty()) {
        if name.contains(d) {
            return Err(format!("Der Ordnername darf das Zeichen „{d}“ nicht enthalten."));
        }
    }
    if name.contains('*') || name.contains('%') {
        return Err("Der Ordnername darf die Zeichen „*“ und „%“ nicht enthalten.".into());
    }
    if name.eq_ignore_ascii_case("INBOX") {
        return Err("Dieser Name ist für den Posteingang reserviert.".into());
    }
    Ok(name.to_string())
}

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const MAX_FILENAME_CHARS: usize = 150;

/// Macht einen Anhangsnamen aus einer (nicht vertrauenswürdigen) E-Mail zu einem sicheren
/// Windows-Dateinamen: keine Pfadbestandteile, keine reservierten Namen und Zeichen,
/// keine Steuer- oder Bidi-Zeichen (die z. B. „exe.pdf“ als „fdp.exe“ tarnen könnten), begrenzte Länge.
pub fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mapped: String = base
        .chars()
        .filter(|c| {
            !matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut s = mapped
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .to_string();
    if s.is_empty() {
        s = "Anhang".to_string();
    }

    // Länge begrenzen, Dateiendung möglichst erhalten.
    if s.chars().count() > MAX_FILENAME_CHARS {
        let (stem, ext) = split_ext(&s);
        let ext_len = ext.chars().count();
        if ext_len > 0 && ext_len < 20 {
            let keep = MAX_FILENAME_CHARS - ext_len - 1;
            s = format!("{}.{}", stem.chars().take(keep).collect::<String>(), ext);
        } else {
            s = s.chars().take(MAX_FILENAME_CHARS).collect();
        }
    }

    let (stem, _) = split_ext(&s);
    let stem_upper = stem.trim().to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&stem_upper.as_str()) {
        s = format!("_{s}");
    }
    s
}

fn split_ext(s: &str) -> (&str, &str) {
    match s.rfind('.') {
        Some(i) if i > 0 => (&s[..i], &s[i + 1..]),
        _ => (s, ""),
    }
}

/// Fasst UIDs zu einer kompakten IMAP-Sequenzmenge zusammen („1:5,7,9:12“).
pub fn uid_set(uids: &[u32]) -> String {
    let mut sorted: Vec<u32> = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts: Vec<String> = Vec::new();
    let mut iter = sorted.into_iter();
    let Some(mut start) = iter.next() else {
        return String::new();
    };
    let mut prev = start;
    for uid in iter {
        if uid == prev + 1 {
            prev = uid;
            continue;
        }
        parts.push(range(start, prev));
        start = uid;
        prev = uid;
    }
    parts.push(range(start, prev));
    parts.join(",")
}

fn range(a: u32, b: u32) -> String {
    if a == b {
        a.to_string()
    } else {
        format!("{a}:{b}")
    }
}

/// Teilt eine Empfängerliste an Komma/Semikolon, respektiert dabei Anführungszeichen und <…>.
pub fn split_recipients(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut in_angle = false;
    for c in input.chars() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                current.push(c);
            }
            '<' if !in_quotes => {
                in_angle = true;
                current.push(c);
            }
            '>' if !in_quotes => {
                in_angle = false;
                current.push(c);
            }
            ',' | ';' if !in_quotes && !in_angle => {
                let t = current.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
                current.clear();
            }
            _ => current.push(c),
        }
    }
    let t = current.trim();
    if !t.is_empty() {
        out.push(t.to_string());
    }
    out
}

/// HTML-Escaping für selbst erzeugtes Markup.
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Entfernt Antwort- und Weiterleitungspräfixe („Re:“, „AW:“, „WG:“, „Fwd:“, „Re[2]:“ …)
/// am Anfang eines Betreffs, auch mehrfach hintereinander.
pub fn normalize_subject(subject: &str) -> &str {
    const PREFIXES: [&str; 13] = ["re", "aw", "antw", "wg", "fw", "fwd", "sv", "vs", "tr", "rif", "r", "res", "enc"];
    let mut s = subject.trim_start();
    loop {
        let Some(colon) = s.find(':') else { return s };
        let head = &s[..colon];
        // „Re[2]“ oder „Re(2)“ → „Re“
        let word = head.split(['[', '(']).next().unwrap_or("").trim();
        let rest_ok = head[word.len()..].trim().chars().all(|c| c.is_ascii_digit() || "[]() ".contains(c));
        if word.is_empty() || !rest_ok || !PREFIXES.iter().any(|p| p.eq_ignore_ascii_case(word)) {
            return s;
        }
        s = s[colon + 1..].trim_start();
    }
}

/// Erzeugt eine kurze, einzeilige Vorschau aus Nachrichtentext.
pub fn make_preview(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut last_space = true;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('>') {
            continue; // zitierten Text überspringen
        }
        for c in l.chars() {
            if c.is_whitespace() || c.is_control() {
                if !last_space {
                    out.push(' ');
                    last_space = true;
                }
            } else {
                out.push(c);
                last_space = false;
            }
            if out.chars().count() >= max_chars {
                return out.trim().to_string();
            }
        }
        if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subject_prefixes() {
        assert_eq!(normalize_subject("AW: WG: Re[2]: Angebot"), "Angebot");
        assert_eq!(normalize_subject("Fwd:Re: Termin"), "Termin");
        assert_eq!(normalize_subject("Rechnung: März"), "Rechnung: März");
        assert_eq!(normalize_subject("Re"), "Re");
        assert_eq!(normalize_subject("  Wichtig"), "Wichtig");
    }

    #[test]
    fn utf7_encoding() {
        assert_eq!(encode_imap_utf7("Entwürfe"), "Entw&APw-rfe");
        assert_eq!(encode_imap_utf7("Projekte & Kunden"), "Projekte &- Kunden");
        assert_eq!(encode_imap_utf7("Plain"), "Plain");
        for s in ["Gelöscht", "日本語", "Größe 😀 Test", "äöü&ß"] {
            assert_eq!(decode_imap_utf7(&encode_imap_utf7(s)), s);
        }
    }

    #[test]
    fn folder_names() {
        assert_eq!(validate_folder_name("  Rechnungen ", Some("/")).unwrap(), "Rechnungen");
        assert!(validate_folder_name("", Some("/")).is_err());
        assert!(validate_folder_name("a/b", Some("/")).is_err());
        assert!(validate_folder_name("a.b", Some(".")).is_err());
        assert!(validate_folder_name("a.b", Some("/")).is_ok());
        assert!(validate_folder_name("x\u{7}y", None).is_err());
        assert!(validate_folder_name("inbox", None).is_err());
        assert!(validate_folder_name("a*", None).is_err());
        assert!(validate_folder_name(&"x".repeat(101), None).is_err());
    }

    #[test]
    fn utf7_decoding() {
        assert_eq!(decode_imap_utf7("Entw&APw-rfe"), "Entwürfe");
        assert_eq!(decode_imap_utf7("Gel&APY-scht"), "Gelöscht");
        assert_eq!(decode_imap_utf7("A&-B"), "A&B");
        assert_eq!(decode_imap_utf7("[Gmail]/Gesendet"), "[Gmail]/Gesendet");
    }

    #[test]
    fn filenames_are_sanitized() {
        assert_eq!(sanitize_filename("..\\..\\Windows\\evil.exe"), "evil.exe");
        assert_eq!(sanitize_filename("a/b/c.txt"), "c.txt");
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("re:port?.pdf"), "re_port_.pdf");
        assert_eq!(sanitize_filename("rechnung\u{202E}fdp.exe"), "rechnungfdp.exe");
        assert_eq!(sanitize_filename("  ...  "), "Anhang");
        assert_eq!(sanitize_filename("file. . "), "file");
        let long = format!("{}.pdf", "a".repeat(400));
        let s = sanitize_filename(&long);
        assert!(s.chars().count() <= 150);
        assert!(s.ends_with(".pdf"));
    }

    #[test]
    fn uid_sets() {
        assert_eq!(uid_set(&[5, 1, 2, 3, 7, 9, 10, 11]), "1:3,5,7,9:11");
        assert_eq!(uid_set(&[4]), "4");
        assert_eq!(uid_set(&[]), "");
    }

    #[test]
    fn recipients_split() {
        assert_eq!(
            split_recipients("\"Müller, Anna\" <anna@x.de>; bob@y.de,  "),
            vec!["\"Müller, Anna\" <anna@x.de>", "bob@y.de"]
        );
    }

    #[test]
    fn preview_skips_quotes() {
        assert_eq!(make_preview("Hallo\n\n> alt\nWelt   da", 100), "Hallo Welt da");
    }
}
