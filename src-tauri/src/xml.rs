//! Kleiner XML-Baum für SOAP-Antworten (EWS). Namensräume werden ignoriert, es zählt
//! der lokale Name. Externe Entitäten und DTDs werden nicht ausgewertet.

use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug, Clone, Default)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}

impl Element {
    /// Erstes direktes Kind mit diesem lokalen Namen.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// Folgt einem Pfad direkter Kinder, z. B. `["Body", "FindItemResponse"]`.
    pub fn path(&self, names: &[&str]) -> Option<&Element> {
        let mut cur = self;
        for n in names {
            cur = cur.child(n)?;
        }
        Some(cur)
    }

    /// Erstes Element mit diesem Namen in der Tiefe (inklusive self).
    pub fn find(&self, name: &str) -> Option<&Element> {
        if self.name == name {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(name))
    }

    /// Alle Elemente mit diesem Namen in der Tiefe.
    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Element>) {
        if self.name == name {
            out.push(self);
        }
        for c in &self.children {
            c.find_all(name, out);
        }
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// Text eines direkten Kindes (leer, wenn nicht vorhanden).
    pub fn text_of(&self, name: &str) -> String {
        self.child(name).map(|c| c.text.trim().to_string()).unwrap_or_default()
    }

    pub fn opt_text(&self, name: &str) -> Option<String> {
        self.child(name).map(|c| c.text.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn bool_of(&self, name: &str) -> bool {
        self.child(name).map(|c| c.text.trim() == "true").unwrap_or(false)
    }
}

fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_string()
}

fn resolve_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => return None,
    })
}

/// Liest ein XML-Dokument in einen Baum. Liefert das Wurzelelement.
pub fn parse(input: &str) -> Result<Element, String> {
    let mut reader = Reader::from_str(input);
    let mut stack: Vec<Element> = vec![Element { name: "#document".into(), ..Default::default() }];
    loop {
        let ev = reader.read_event().map_err(|e| format!("Ungültiges XML: {e}"))?;
        match ev {
            Event::Start(e) => {
                stack.push(start_element(&e)?);
            }
            Event::Empty(e) => {
                let el = start_element(&e)?;
                stack.last_mut().ok_or("XML-Struktur fehlerhaft")?.children.push(el);
            }
            Event::End(_) => {
                let el = stack.pop().ok_or("XML-Struktur fehlerhaft")?;
                stack.last_mut().ok_or("XML-Struktur fehlerhaft")?.children.push(el);
            }
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.xml10_content());
                }
            }
            Event::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.into_inner());
                }
            }
            Event::GeneralRef(r) => {
                let ch = if r.is_char_ref() {
                    r.resolve_char_ref().ok().flatten()
                } else {
                    resolve_entity(&r.xml10_content())
                };
                if let (Some(top), Some(c)) = (stack.last_mut(), ch) {
                    top.text.push(c);
                }
            }
            Event::DocType(_) => return Err("XML mit DTD wird nicht verarbeitet.".into()),
            Event::Eof => break,
            _ => {}
        }
        if stack.len() > 256 {
            return Err("XML ist zu tief verschachtelt.".into());
        }
    }
    if stack.len() != 1 {
        return Err("XML ist unvollständig.".into());
    }
    let doc = stack.pop().unwrap_or_default();
    doc.children.into_iter().next().ok_or_else(|| "Leeres XML-Dokument.".into())
}

fn start_element(e: &quick_xml::events::BytesStart) -> Result<Element, String> {
    let name = local(e.name().as_ref());
    let mut attrs = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(|e| format!("Ungültiges XML-Attribut: {e}"))?;
        let v = a
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|e| format!("Ungültiges XML-Attribut: {e}"))?;
        attrs.push((local(a.key.as_ref()), v.into_owned()));
    }
    Ok(Element { name, attrs, ..Default::default() })
}

/// Maskiert Text für XML-Inhalte und Attributwerte.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // In XML 1.0 unzulässige Steuerzeichen weglassen
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_soap_with_namespaces_and_entities() {
        let x = r#"<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body>
<m:GetItemResponse xmlns:m="m" xmlns:t="t"><m:ResponseMessages>
<m:GetItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode>
<m:Items><t:Message><t:ItemId Id="AAA=" ChangeKey="CK"/><t:Subject>Tom &amp; Jerry &#228;</t:Subject></t:Message></m:Items>
</m:GetItemResponseMessage></m:ResponseMessages></m:GetItemResponse></s:Body></s:Envelope>"#;
        let root = parse(x).unwrap();
        assert_eq!(root.name, "Envelope");
        let msg = root.find("Message").unwrap();
        assert_eq!(msg.child("ItemId").unwrap().attr("Id"), Some("AAA="));
        assert_eq!(msg.text_of("Subject"), "Tom & Jerry ä");
        let rm = root.find("GetItemResponseMessage").unwrap();
        assert_eq!(rm.attr("ResponseClass"), Some("Success"));
    }

    #[test]
    fn rejects_dtd() {
        assert!(parse(r#"<!DOCTYPE x [<!ENTITY a "b">]><x>&a;</x>"#).is_err());
    }

    #[test]
    fn escaping() {
        assert_eq!(esc("a<b>&\"'\u{1}"), "a&lt;b&gt;&amp;&quot;&apos;");
    }
}
