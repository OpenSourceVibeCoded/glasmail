//! Kontakte aus vCards (3.0 und 4.0) lesen und schreiben.
//!
//! Beim Bearbeiten werden nur die Felder geändert, die Glasmail anzeigt; alles andere
//! (Fotos, weitere Nummern und Adressen, Geburtstag, Etiketten von iCloud usw.) bleibt
//! unverändert erhalten.

use super::content::{escape, split_structured, Component, Prop};
use crate::pim::{contact_display_name, ContactFields, ContactSummary};

fn has_type(p: &Prop, t: &str) -> bool {
    p.types().iter().any(|x| x == t)
}

fn tel_value(p: &Prop) -> String {
    let v = p.text();
    v.strip_prefix("tel:").map(str::to_string).unwrap_or(v)
}

fn slot_work_tel(p: &Prop) -> bool {
    has_type(p, "work") && !has_type(p, "fax") && !has_type(p, "cell")
}
fn slot_cell(p: &Prop) -> bool {
    has_type(p, "cell") || has_type(p, "mobile") || has_type(p, "iphone")
}
fn slot_home_tel(p: &Prop) -> bool {
    has_type(p, "home") && !has_type(p, "fax") && !has_type(p, "cell")
}

/// Index der geschäftlichen Adresse: TYPE=WORK, sonst die erste ohne TYPE=HOME.
fn business_adr(v: &Component) -> Option<usize> {
    let adrs: Vec<usize> = v.props.iter().enumerate().filter(|(_, p)| p.name == "ADR").map(|(i, _)| i).collect();
    adrs.iter()
        .copied()
        .find(|i| has_type(&v.props[*i], "work"))
        .or_else(|| adrs.iter().copied().find(|i| !has_type(&v.props[*i], "home")))
}

pub fn is_group(v: &Component) -> bool {
    v.text("KIND").eq_ignore_ascii_case("group") || v.text("X-ADDRESSBOOKSERVER-KIND").eq_ignore_ascii_case("group")
}

pub fn fields(v: &Component) -> ContactFields {
    let n = v.prop("N").map(|p| split_structured(&p.value)).unwrap_or_default();
    let org = v.prop("ORG").map(|p| split_structured(&p.value)).unwrap_or_default();
    let emails: Vec<String> = v.props_named("EMAIL").map(|p| p.text().trim().to_string()).collect();
    let tel = |f: fn(&Prop) -> bool| v.props_named("TEL").find(|p| f(p)).map(tel_value).unwrap_or_default();
    let adr = business_adr(v).map(|i| split_structured(&v.props[i].value)).unwrap_or_default();
    let part = |a: &Vec<String>, i: usize| a.get(i).cloned().unwrap_or_default();
    ContactFields {
        given_name: part(&n, 1),
        surname: part(&n, 0),
        display_name: v.text("FN"),
        company: part(&org, 0),
        department: org.iter().skip(1).filter(|x| !x.trim().is_empty()).cloned().collect::<Vec<_>>().join(", "),
        job_title: v.text("TITLE"),
        email1: emails.first().cloned().unwrap_or_default(),
        email2: emails.get(1).cloned().unwrap_or_default(),
        email3: emails.get(2).cloned().unwrap_or_default(),
        business_phone: tel(slot_work_tel),
        mobile_phone: tel(slot_cell),
        home_phone: tel(slot_home_tel),
        street: part(&adr, 2),
        city: part(&adr, 3),
        postal_code: part(&adr, 5),
        country: part(&adr, 6),
        notes: v.text("NOTE"),
    }
}

pub fn summary(v: &Component, id: String) -> ContactSummary {
    let f = fields(v);
    let phone = [&f.business_phone, &f.mobile_phone, &f.home_phone]
        .into_iter()
        .find(|p| !p.is_empty())
        .cloned()
        .or_else(|| v.prop("TEL").map(tel_value))
        .unwrap_or_default();
    ContactSummary {
        id,
        display_name: contact_display_name(&f),
        given_name: f.given_name,
        surname: f.surname,
        company: f.company,
        job_title: f.job_title,
        email: f.email1,
        phone,
        is_group: is_group(v),
        source: "mailbox",
    }
}

fn structured(parts: &[String]) -> String {
    parts.iter().map(|p| escape(p)).collect::<Vec<_>>().join(";")
}

/// Entfernt Eigenschaften einer vCard-Gruppe (z. B. „item1.X-ABLabel“), wenn ihr Hauptfeld entfällt.
fn drop_group(v: &mut Component, group: &Option<String>) {
    if let Some(g) = group {
        v.props.retain(|p| p.group.as_deref() != Some(g.as_str()));
    }
}

/// Übernimmt die Felder in eine vorhandene (oder neue) vCard.
pub fn apply(v: &mut Component, f: &ContactFields) {
    let version4 = v.text("VERSION").starts_with('4');

    // Name
    let mut n = v.prop("N").map(|p| split_structured(&p.value)).unwrap_or_default();
    n.resize(n.len().max(5), String::new());
    n[0] = f.surname.trim().to_string();
    n[1] = f.given_name.trim().to_string();
    v.set("N", Some(Prop::new("N", structured(&n))));
    v.set("FN", Some(Prop::new("FN", escape(&contact_display_name(f)))));

    // Firma, Abteilung, Position
    let org: Vec<String> = [f.company.trim(), f.department.trim()].iter().map(|s| s.to_string()).collect();
    if org.iter().all(|s| s.is_empty()) {
        v.remove("ORG");
    } else {
        let org = if org[1].is_empty() { vec![org[0].clone()] } else { org };
        v.set("ORG", Some(Prop::new("ORG", structured(&org))));
    }
    v.set_text("TITLE", &f.job_title);

    // E-Mail: die ersten drei Adressen ersetzen, weitere bleiben
    let old: Vec<Prop> = v.props_named("EMAIL").cloned().collect();
    let wanted: Vec<&str> = [f.email1.trim(), f.email2.trim(), f.email3.trim()].into_iter().filter(|e| !e.is_empty()).collect();
    let insert_at = v.props.iter().position(|p| p.name == "EMAIL").unwrap_or(v.props.len());
    v.remove("EMAIL");
    let mut new_emails = Vec::new();
    for (i, e) in wanted.iter().enumerate() {
        let mut p = old.get(i).cloned().unwrap_or_else(|| {
            let p = Prop::new("EMAIL", "");
            if version4 { p.with_param("TYPE", "work") } else { p.with_param("TYPE", "INTERNET") }
        });
        p.value = escape(e);
        new_emails.push(p);
    }
    for (i, o) in old.iter().enumerate() {
        if i >= 3 {
            new_emails.push(o.clone());
        } else if i >= wanted.len() {
            drop_group(v, &o.group);
        }
    }
    let at = insert_at.min(v.props.len());
    v.props.splice(at..at, new_emails);

    // Telefon: drei feste Plätze
    type Slot<'a> = (fn(&Prop) -> bool, &'a str, &'a str);
    let slots: [Slot; 3] = [
        (slot_work_tel, f.business_phone.trim(), "WORK,VOICE"),
        (slot_cell, f.mobile_phone.trim(), "CELL"),
        (slot_home_tel, f.home_phone.trim(), "HOME,VOICE"),
    ];
    for (matches, value, ty) in slots {
        match v.props.iter().position(|p| p.name == "TEL" && matches(p)) {
            Some(i) if value.is_empty() => {
                let g = v.props[i].group.clone();
                v.props.remove(i);
                drop_group(v, &g);
            }
            Some(i) => {
                let p = &mut v.props[i];
                p.params.retain(|(k, _)| !k.eq_ignore_ascii_case("VALUE"));
                p.value = escape(value);
            }
            None if !value.is_empty() => {
                let ty = if version4 { ty.to_ascii_lowercase() } else { ty.to_string() };
                let p = Prop::new("TEL", escape(value)).with_param("TYPE", &ty);
                v.props.push(p);
            }
            None => {}
        }
    }

    // Geschäftsadresse
    let adr_empty = [&f.street, &f.postal_code, &f.city, &f.country].iter().all(|s| s.trim().is_empty());
    match business_adr(v) {
        Some(i) if adr_empty => {
            let g = v.props[i].group.clone();
            v.props.remove(i);
            drop_group(v, &g);
        }
        Some(i) => {
            let mut a = split_structured(&v.props[i].value);
            a.resize(a.len().max(7), String::new());
            a[2] = f.street.trim().to_string();
            a[3] = f.city.trim().to_string();
            a[5] = f.postal_code.trim().to_string();
            a[6] = f.country.trim().to_string();
            v.props[i].params.retain(|(k, _)| !k.eq_ignore_ascii_case("LABEL"));
            v.props[i].value = structured(&a);
        }
        None if !adr_empty => {
            let a = vec![
                String::new(),
                String::new(),
                f.street.trim().to_string(),
                f.city.trim().to_string(),
                String::new(),
                f.postal_code.trim().to_string(),
                f.country.trim().to_string(),
            ];
            v.props.push(Prop::new("ADR", structured(&a)).with_param("TYPE", if version4 { "work" } else { "WORK" }));
        }
        None => {}
    }

    // Notizen (mehrzeilig, ohne Trimmen des Inhalts)
    if f.notes.trim().is_empty() {
        v.remove("NOTE");
    } else {
        v.set("NOTE", Some(Prop::new("NOTE", escape(&f.notes))));
    }
    v.remove("REV");
    v.props.push(Prop::new("REV", chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string()));
}

/// Neue vCard 3.0 (von iCloud, GMX und den meisten Servern unterstützt).
pub fn new_card(uid: &str, f: &ContactFields) -> Component {
    let mut v = Component::new("VCARD");
    v.props.push(Prop::new("VERSION", "3.0"));
    v.props.push(Prop::new("PRODID", concat!("-//Glasmail//Glasmail ", env!("CARGO_PKG_VERSION"), "//DE")));
    v.props.push(Prop::new("UID", escape(uid)));
    apply(&mut v, f);
    v
}

#[cfg(test)]
mod tests {
    use super::super::content::{parse, serialize};
    use super::*;

    const ICLOUD: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Apple Inc.//iOS 18//EN\r\nN:Muster;Erika;;;\r\nFN:Erika Muster\r\nORG:ACME GmbH;Einkauf;\r\nTITLE:Leiterin\r\nitem1.EMAIL;type=INTERNET;type=pref:erika@example.com\r\nitem1.X-ABLabel:_$!<Other>!$_\r\nitem2.EMAIL;type=INTERNET:erika.privat@example.net\r\nitem2.X-ABLabel:privat\r\nTEL;type=CELL;type=VOICE;type=pref:+49 170 1234567\r\nTEL;type=WORK;type=FAX:+49 30 999\r\nitem3.ADR;type=WORK;type=pref:;;Hauptstr. 1;Berlin;;10115;Deutschland\r\nPHOTO;ENCODING=b;TYPE=JPEG:QUJD\r\nBDAY:1980-05-01\r\nEND:VCARD\r\n";

    #[test]
    fn reads_icloud_card() {
        let v = &parse(ICLOUD)[0];
        let f = fields(v);
        assert_eq!((f.given_name.as_str(), f.surname.as_str()), ("Erika", "Muster"));
        assert_eq!((f.company.as_str(), f.department.as_str()), ("ACME GmbH", "Einkauf"));
        assert_eq!(f.email1, "erika@example.com");
        assert_eq!(f.email2, "erika.privat@example.net");
        assert_eq!(f.mobile_phone, "+49 170 1234567");
        assert_eq!(f.business_phone, ""); // Fax zählt nicht
        assert_eq!((f.street.as_str(), f.postal_code.as_str(), f.city.as_str()), ("Hauptstr. 1", "10115", "Berlin"));
        let s = summary(v, "x".into());
        assert_eq!(s.display_name, "Erika Muster");
        assert_eq!(s.phone, "+49 170 1234567");
        assert!(!s.is_group);
    }

    #[test]
    fn editing_preserves_unknown_fields() {
        let mut v = parse(ICLOUD)[0].clone();
        let mut f = fields(&v);
        f.email2.clear();
        f.business_phone = "+49 30 123".into();
        f.city = "Potsdam".into();
        f.notes = "Erste Zeile\nZweite; Zeile".into();
        apply(&mut v, &f);
        let back = &parse(&serialize(&v))[0];
        let g = fields(back);
        assert_eq!(g.email1, "erika@example.com");
        assert_eq!(g.email2, "");
        assert_eq!(g.business_phone, "+49 30 123");
        assert_eq!(g.city, "Potsdam");
        assert_eq!(g.street, "Hauptstr. 1");
        assert_eq!(g.notes, "Erste Zeile\nZweite; Zeile");
        // Foto, Geburtstag, Fax und das Etikett der ersten Adresse bleiben; das der entfernten Adresse nicht
        assert!(back.prop("PHOTO").is_some() && back.prop("BDAY").is_some());
        assert!(back.props_named("TEL").any(|p| has_type(p, "fax")));
        assert!(back.props.iter().any(|p| p.group.as_deref() == Some("item1") && p.name == "X-ABLABEL"));
        assert!(!back.props.iter().any(|p| p.group.as_deref() == Some("item2")));
        // Typ-Parameter der ersten Adresse bleiben erhalten
        assert!(has_type(back.prop("EMAIL").unwrap(), "pref"));
    }

    #[test]
    fn new_card_roundtrip() {
        let f = ContactFields {
            given_name: "Max".into(),
            surname: "Beispiel".into(),
            company: "ACME Corp".into(),
            email1: "max@example.com".into(),
            mobile_phone: "+49 151 000".into(),
            street: "Weg 2".into(),
            postal_code: "12345".into(),
            city: "Musterstadt".into(),
            ..Default::default()
        };
        let v = new_card("uid-1", &f);
        let back = &parse(&serialize(&v))[0];
        let g = fields(back);
        assert_eq!(back.text("FN"), "Max Beispiel");
        assert_eq!(back.text("UID"), "uid-1");
        assert_eq!(g.email1, "max@example.com");
        assert_eq!(g.mobile_phone, "+49 151 000");
        assert_eq!(g.city, "Musterstadt");
        assert_eq!(g.company, "ACME Corp");
    }

    #[test]
    fn detects_groups() {
        let v = &parse("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Team\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nEND:VCARD\r\n")[0];
        assert!(is_group(v));
    }
}
