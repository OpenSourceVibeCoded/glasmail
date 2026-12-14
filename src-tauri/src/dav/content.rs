//! Inhaltszeilen von iCalendar (RFC 5545) und vCard (RFC 6350/2426): Entfalten,
//! Eigenschaften mit Parametern, Komponenten-Baum und Rückschreiben (mit Faltung).
//! Unbekannte Eigenschaften bleiben beim Bearbeiten unverändert erhalten.

#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    /// Gruppe (vCard, z. B. „item1“ aus „item1.EMAIL“)
    pub group: Option<String>,
    /// Name in Großbuchstaben
    pub name: String,
    /// Parameter (Name in Großbuchstaben, Wert ohne Anführungszeichen)
    pub params: Vec<(String, String)>,
    /// Roher Wert (noch mit Escape-Sequenzen)
    pub value: String,
}

impl Prop {
    pub fn new(name: &str, value: impl Into<String>) -> Self {
        Prop { group: None, name: name.to_string(), params: vec![], value: value.into() }
    }
    pub fn with_param(mut self, k: &str, v: &str) -> Self {
        self.params.push((k.to_string(), v.to_string()));
        self
    }
    pub fn param(&self, k: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
    /// Alle Werte von TYPE (auch kommagetrennt bzw. mehrfach angegeben), in Kleinbuchstaben.
    pub fn types(&self) -> Vec<String> {
        self.params
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("TYPE"))
            .flat_map(|(_, v)| v.split(',').map(|t| t.trim().to_ascii_lowercase()).collect::<Vec<_>>())
            .collect()
    }
    /// Wert als Text (Escape-Sequenzen aufgelöst).
    pub fn text(&self) -> String {
        unescape(&self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Component {
    pub name: String,
    pub props: Vec<Prop>,
    pub children: Vec<Component>,
}

impl Component {
    pub fn new(name: &str) -> Self {
        Component { name: name.to_string(), props: vec![], children: vec![] }
    }
    pub fn prop(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.name == name)
    }
    pub fn props_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Prop> + 'a {
        self.props.iter().filter(move |p| p.name == name)
    }
    pub fn text(&self, name: &str) -> String {
        self.prop(name).map(|p| p.text()).unwrap_or_default()
    }
    pub fn remove(&mut self, name: &str) {
        self.props.retain(|p| p.name != name);
    }
    /// Ersetzt alle Eigenschaften dieses Namens durch `p` (oder entfernt sie bei None).
    pub fn set(&mut self, name: &str, p: Option<Prop>) {
        let pos = self.props.iter().position(|x| x.name == name);
        self.remove(name);
        if let Some(p) = p {
            match pos {
                Some(i) if i <= self.props.len() => self.props.insert(i, p),
                _ => self.props.push(p),
            }
        }
    }
    pub fn set_text(&mut self, name: &str, value: &str) {
        let v = value.trim();
        self.set(name, (!v.is_empty()).then(|| Prop::new(name, escape(v))));
    }
}

/// Escape-Sequenzen nach RFC 5545 3.3.11 / RFC 6350 3.4 auflösen.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Text für einen Eigenschaftswert maskieren.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// Teilt einen strukturierten Wert (N, ADR, ORG) an unmaskierten Semikolons und löst Escapes auf.
pub fn split_structured(value: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut esc = false;
    for c in value.chars() {
        if esc {
            parts.last_mut().unwrap().push('\\');
            parts.last_mut().unwrap().push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == ';' {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    parts.into_iter().map(|p| unescape(&p)).collect()
}

fn unfold(input: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in input.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !line.is_empty() {
            lines.push(line.to_string());
        }
    }
    lines
}

fn parse_line(line: &str) -> Option<Prop> {
    // Name und Parameter enden am ersten Doppelpunkt außerhalb von Anführungszeichen.
    let mut in_quotes = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = Vec::new();
    let mut cur = String::new();
    in_quotes = false;
    for c in head.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            ';' if !in_quotes => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    let full_name = parts.first()?.trim().to_string();
    if full_name.is_empty() {
        return None;
    }
    let (group, name) = match full_name.rsplit_once('.') {
        Some((g, n)) => (Some(g.to_string()), n.to_ascii_uppercase()),
        None => (None, full_name.to_ascii_uppercase()),
    };
    let params = parts[1..]
        .iter()
        .filter_map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p.as_str(), ""));
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_ascii_uppercase(), v.to_string()))
        })
        .collect();
    Some(Prop { group, name, params, value: value.to_string() })
}

/// Liest alle Komponenten der obersten Ebene (z. B. VCALENDAR oder mehrere VCARD).
pub fn parse(input: &str) -> Vec<Component> {
    let mut roots = Vec::new();
    let mut stack: Vec<Component> = Vec::new();
    for line in unfold(input) {
        let Some(p) = parse_line(&line) else { continue };
        match p.name.as_str() {
            "BEGIN" => stack.push(Component::new(&p.value.trim().to_ascii_uppercase())),
            "END" => {
                let Some(done) = stack.pop() else { continue };
                match stack.last_mut() {
                    Some(parent) => parent.children.push(done),
                    None => roots.push(done),
                }
                if stack.len() > 32 {
                    break;
                }
            }
            _ => {
                if let Some(cur) = stack.last_mut() {
                    cur.props.push(p);
                }
            }
        }
    }
    roots
}

fn needs_quotes(v: &str) -> bool {
    v.contains([':', ';', ','])
}

fn write_line(out: &mut String, line: &str) {
    // Faltung nach 75 Oktetten, ohne UTF-8-Zeichen zu zerteilen.
    let mut count = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if count + n > 75 {
            out.push_str("\r\n ");
            count = 1;
        }
        out.push(c);
        count += n;
    }
    out.push_str("\r\n");
}

pub fn serialize(c: &Component) -> String {
    let mut out = String::new();
    write_component(&mut out, c);
    out
}

fn write_component(out: &mut String, c: &Component) {
    write_line(out, &format!("BEGIN:{}", c.name));
    for p in &c.props {
        let mut line = String::new();
        if let Some(g) = &p.group {
            line.push_str(g);
            line.push('.');
        }
        line.push_str(&p.name);
        for (k, v) in &p.params {
            line.push(';');
            line.push_str(k);
            line.push('=');
            if needs_quotes(v) {
                line.push('"');
                line.push_str(&v.replace('"', ""));
                line.push('"');
            } else {
                line.push_str(v);
            }
        }
        line.push(':');
        line.push_str(&p.value.replace(['\r', '\n'], ""));
        write_line(out, &line);
    }
    for ch in &c.children {
        write_component(out, ch);
    }
    write_line(out, &format!("END:{}", c.name));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_folded_lines_and_params() {
        let src = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Erika\r\n  Mustermann\r\nitem1.EMAIL;type=INTERNET;type=pref:erika@example.com\r\nNOTE:Zeile 1\\nZeile\\, 2\r\nX-Q;PARAM=\"a:b;c\":wert\r\nEND:VCARD\r\n";
        let v = &parse(src)[0];
        assert_eq!(v.name, "VCARD");
        assert_eq!(v.text("FN"), "Erika Mustermann");
        let e = v.prop("EMAIL").unwrap();
        assert_eq!(e.group.as_deref(), Some("item1"));
        assert_eq!(e.types(), vec!["internet", "pref"]);
        assert_eq!(v.text("NOTE"), "Zeile 1\nZeile, 2");
        assert_eq!(v.prop("X-Q").unwrap().param("param"), Some("a:b;c"));
        // Rückschreiben und erneut lesen ergibt dasselbe
        assert_eq!(&parse(&serialize(v))[0], v);
    }

    #[test]
    fn folds_long_lines_without_splitting_chars() {
        let mut c = Component::new("VEVENT");
        c.set_text("SUMMARY", &"Ä".repeat(100));
        let s = serialize(&c);
        assert!(s.lines().all(|l| l.len() <= 76));
        assert_eq!(parse(&s)[0].text("SUMMARY"), "Ä".repeat(100));
    }

    #[test]
    fn structured_values() {
        assert_eq!(split_structured("Muster;Erika;;Dr.;"), vec!["Muster", "Erika", "", "Dr.", ""]);
        assert_eq!(split_structured("A\\;B;C"), vec!["A;B", "C"]);
    }
}
