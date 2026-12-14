//! Kontakte über EWS: Kontakte-Ordner des Postfachs (lesen, anlegen, ändern, löschen)
//! und Suche im Firmenadressbuch (ResolveNames, nur lesend).

use serde::{Deserialize, Serialize};

use super::{check, first_ok, response_messages, EwsClient};
use crate::error::{AppError, AppResult};
use crate::xml::{self, Element};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactSummary {
    /// Leer bei Einträgen aus dem Firmenadressbuch (nicht bearbeitbar)
    pub id: String,
    pub display_name: String,
    pub given_name: String,
    pub surname: String,
    pub company: String,
    pub job_title: String,
    pub email: String,
    pub phone: String,
    pub is_group: bool,
    /// "mailbox" oder "directory"
    pub source: &'static str,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContactFields {
    pub given_name: String,
    pub surname: String,
    pub display_name: String,
    pub company: String,
    pub department: String,
    pub job_title: String,
    pub email1: String,
    pub email2: String,
    pub email3: String,
    pub business_phone: String,
    pub mobile_phone: String,
    pub home_phone: String,
    pub street: String,
    pub postal_code: String,
    pub city: String,
    pub country: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactDetail {
    pub id: String,
    pub is_group: bool,
    pub source: &'static str,
    #[serde(flatten)]
    pub fields: ContactFields,
}

fn entry(e: &Element, dict: &str, key: &str) -> String {
    e.child(dict)
        .and_then(|d| d.children_named("Entry").find(|x| x.attr("Key") == Some(key)))
        .map(|x| strip_smtp(x.text.trim()))
        .unwrap_or_default()
}

/// Adressen aus dem Verzeichnis kommen als „SMTP:name@firma.de“.
fn strip_smtp(s: &str) -> String {
    match s.split_once(':') {
        Some((p, rest)) if p.eq_ignore_ascii_case("smtp") => rest.to_string(),
        _ => s.to_string(),
    }
}

fn address_part(e: &Element, part: &str) -> String {
    e.child("PhysicalAddresses")
        .and_then(|d| d.children_named("Entry").find(|x| x.attr("Key") == Some("Business")))
        .map(|x| x.text_of(part))
        .unwrap_or_default()
}

fn summary(e: &Element, source: &'static str) -> Option<ContactSummary> {
    let is_group = e.name == "DistributionList";
    let id = if source == "mailbox" { e.child("ItemId")?.attr("Id")?.to_string() } else { String::new() };
    let phone = [entry(e, "PhoneNumbers", "BusinessPhone"), entry(e, "PhoneNumbers", "MobilePhone")]
        .into_iter()
        .find(|p| !p.is_empty())
        .unwrap_or_default();
    Some(ContactSummary {
        id,
        display_name: e.text_of("DisplayName"),
        given_name: e.text_of("GivenName"),
        surname: e.text_of("Surname"),
        company: e.text_of("CompanyName"),
        job_title: e.text_of("JobTitle"),
        email: entry(e, "EmailAddresses", "EmailAddress1"),
        phone,
        is_group,
        source,
    })
}

const LIST_FIELDS: &str = concat!(
    r#"<t:FieldURI FieldURI="contacts:DisplayName"/><t:FieldURI FieldURI="contacts:GivenName"/><t:FieldURI FieldURI="contacts:Surname"/>"#,
    r#"<t:FieldURI FieldURI="contacts:CompanyName"/><t:FieldURI FieldURI="contacts:JobTitle"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:EmailAddress" FieldIndex="EmailAddress1"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhoneNumber" FieldIndex="BusinessPhone"/>"#,
    r#"<t:IndexedFieldURI FieldURI="contacts:PhoneNumber" FieldIndex="MobilePhone"/>"#
);

/// Alle Kontakte des Postfachs (bis 5000), alphabetisch.
pub async fn list(c: &EwsClient) -> AppResult<Vec<ContactSummary>> {
    let mut out = Vec::new();
    loop {
        let body = format!(
            r#"<m:FindItem Traversal="Shallow"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{LIST_FIELDS}</t:AdditionalProperties></m:ItemShape><m:IndexedPageItemView MaxEntriesReturned="500" Offset="{}" BasePoint="Beginning"/><m:SortOrder><t:FieldOrder Order="Ascending"><t:FieldURI FieldURI="contacts:DisplayName"/></t:FieldOrder></m:SortOrder><m:ParentFolderIds><t:DistinguishedFolderId Id="contacts"/></m:ParentFolderIds></m:FindItem>"#,
            out.len()
        );
        let root = c.call(&body).await?;
        let msg = first_ok(&root)?;
        let rf = msg.child("RootFolder");
        let page: Vec<ContactSummary> = rf
            .and_then(|r| r.child("Items"))
            .map(|i| i.children.iter().filter_map(|e| summary(e, "mailbox")).collect())
            .unwrap_or_default();
        let last = rf.and_then(|r| r.attr("IncludesLastItemInRange")) != Some("false");
        let n = page.len();
        out.extend(page);
        if last || n == 0 || out.len() >= 5000 {
            break;
        }
    }
    Ok(out)
}

fn fields_of(e: &Element) -> ContactFields {
    ContactFields {
        given_name: e.text_of("GivenName"),
        surname: e.text_of("Surname"),
        display_name: e.text_of("DisplayName"),
        company: e.text_of("CompanyName"),
        department: e.text_of("Department"),
        job_title: e.text_of("JobTitle"),
        email1: entry(e, "EmailAddresses", "EmailAddress1"),
        email2: entry(e, "EmailAddresses", "EmailAddress2"),
        email3: entry(e, "EmailAddresses", "EmailAddress3"),
        business_phone: entry(e, "PhoneNumbers", "BusinessPhone"),
        mobile_phone: entry(e, "PhoneNumbers", "MobilePhone"),
        home_phone: entry(e, "PhoneNumbers", "HomePhone"),
        street: address_part(e, "Street"),
        postal_code: address_part(e, "PostalCode"),
        city: address_part(e, "City"),
        country: address_part(e, "CountryOrRegion"),
        notes: e.text_of("Body"),
    }
}

pub async fn get(c: &EwsClient, id: &str) -> AppResult<ContactDetail> {
    let body = format!(
        r#"<m:GetItem><m:ItemShape><t:BaseShape>AllProperties</t:BaseShape><t:BodyType>Text</t:BodyType></m:ItemShape><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds></m:GetItem>"#,
        xml::esc(id)
    );
    let root = c.call(&body).await?;
    let msg = first_ok(&root)?;
    let item = msg
        .find("Items")
        .and_then(|i| i.children.first())
        .ok_or_else(|| AppError::NotFound("Kontakt".into()))?;
    Ok(ContactDetail {
        id: id.to_string(),
        is_group: item.name == "DistributionList",
        source: "mailbox",
        fields: fields_of(item),
    })
}

fn validate(f: &ContactFields) -> AppResult<()> {
    let all = [
        &f.given_name, &f.surname, &f.display_name, &f.company, &f.department, &f.job_title, &f.email1, &f.email2,
        &f.email3, &f.business_phone, &f.mobile_phone, &f.home_phone, &f.street, &f.postal_code, &f.city, &f.country,
    ];
    if all.iter().any(|v| v.len() > 255) || f.notes.len() > 100_000 {
        return Err(AppError::Validation("Ein Feld ist zu lang.".into()));
    }
    if display_name(f).is_empty() {
        return Err(AppError::Validation("Bitte geben Sie mindestens einen Namen oder eine Firma ein.".into()));
    }
    for e in [&f.email1, &f.email2, &f.email3] {
        if !e.trim().is_empty() {
            e.trim()
                .parse::<lettre::Address>()
                .map_err(|_| AppError::Validation(format!("„{}“ ist keine gültige E-Mail-Adresse.", e.trim())))?;
        }
    }
    Ok(())
}

fn display_name(f: &ContactFields) -> String {
    let explicit = f.display_name.trim();
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    let full = format!("{} {}", f.given_name.trim(), f.surname.trim()).trim().to_string();
    if full.is_empty() {
        f.company.trim().to_string()
    } else {
        full
    }
}

fn opt(tag: &str, v: &str) -> String {
    let v = v.trim();
    if v.is_empty() {
        String::new()
    } else {
        format!("<t:{tag}>{}</t:{tag}>", xml::esc(v))
    }
}

/// Neuer Kontakt im Kontakte-Ordner. Elementreihenfolge nach EWS-Schema.
pub async fn create(c: &EwsClient, f: &ContactFields) -> AppResult<String> {
    validate(f)?;
    let mut x = String::new();
    if !f.notes.trim().is_empty() {
        x += &format!(r#"<t:Body BodyType="Text">{}</t:Body>"#, xml::esc(&f.notes));
    }
    x += &opt("DisplayName", &display_name(f));
    x += &opt("GivenName", &f.given_name);
    x += &opt("CompanyName", &f.company);
    let emails: String = [("EmailAddress1", &f.email1), ("EmailAddress2", &f.email2), ("EmailAddress3", &f.email3)]
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| format!(r#"<t:Entry Key="{k}">{}</t:Entry>"#, xml::esc(v.trim())))
        .collect();
    if !emails.is_empty() {
        x += &format!("<t:EmailAddresses>{emails}</t:EmailAddresses>");
    }
    let addr = format!(
        "{}{}{}{}",
        opt("Street", &f.street),
        opt("City", &f.city),
        opt("CountryOrRegion", &f.country),
        opt("PostalCode", &f.postal_code)
    );
    if !addr.is_empty() {
        x += &format!(r#"<t:PhysicalAddresses><t:Entry Key="Business">{addr}</t:Entry></t:PhysicalAddresses>"#);
    }
    let phones: String = [("BusinessPhone", &f.business_phone), ("HomePhone", &f.home_phone), ("MobilePhone", &f.mobile_phone)]
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| format!(r#"<t:Entry Key="{k}">{}</t:Entry>"#, xml::esc(v.trim())))
        .collect();
    if !phones.is_empty() {
        x += &format!("<t:PhoneNumbers>{phones}</t:PhoneNumbers>");
    }
    x += &opt("Department", &f.department);
    x += &opt("JobTitle", &f.job_title);
    x += &opt("Surname", &f.surname);
    let body = format!(
        r#"<m:CreateItem><m:SavedItemFolderId><t:DistinguishedFolderId Id="contacts"/></m:SavedItemFolderId><m:Items><t:Contact>{x}</t:Contact></m:Items></m:CreateItem>"#
    );
    let root = c.call(&body).await?;
    let msg = first_ok(&root)?;
    msg.find("ItemId")
        .and_then(|i| i.attr("Id"))
        .map(str::to_string)
        .ok_or_else(|| AppError::Protocol("Der Server hat keine Kontakt-ID geliefert.".into()))
}

fn simple(uri: &str, tag: &str, v: &str) -> String {
    let v = v.trim();
    if v.is_empty() {
        format!(r#"<t:DeleteItemField><t:FieldURI FieldURI="{uri}"/></t:DeleteItemField>"#)
    } else {
        format!(
            r#"<t:SetItemField><t:FieldURI FieldURI="{uri}"/><t:Contact><t:{tag}>{}</t:{tag}></t:Contact></t:SetItemField>"#,
            xml::esc(v)
        )
    }
}

fn indexed(uri: &str, dict: &str, key: &str, v: &str) -> String {
    let v = v.trim();
    if v.is_empty() {
        format!(r#"<t:DeleteItemField><t:IndexedFieldURI FieldURI="{uri}" FieldIndex="{key}"/></t:DeleteItemField>"#)
    } else {
        format!(
            r#"<t:SetItemField><t:IndexedFieldURI FieldURI="{uri}" FieldIndex="{key}"/><t:Contact><t:{dict}><t:Entry Key="{key}">{}</t:Entry></t:{dict}></t:Contact></t:SetItemField>"#,
            xml::esc(v)
        )
    }
}

fn address(part: &str, v: &str) -> String {
    let v = v.trim();
    let uri = format!("contacts:PhysicalAddress:{part}");
    if v.is_empty() {
        format!(r#"<t:DeleteItemField><t:IndexedFieldURI FieldURI="{uri}" FieldIndex="Business"/></t:DeleteItemField>"#)
    } else {
        format!(
            r#"<t:SetItemField><t:IndexedFieldURI FieldURI="{uri}" FieldIndex="Business"/><t:Contact><t:PhysicalAddresses><t:Entry Key="Business"><t:{part}>{}</t:{part}></t:Entry></t:PhysicalAddresses></t:Contact></t:SetItemField>"#,
            xml::esc(v)
        )
    }
}

pub async fn update(c: &EwsClient, id: &str, f: &ContactFields) -> AppResult<()> {
    validate(f)?;
    let mut u = String::new();
    u += &simple("contacts:DisplayName", "DisplayName", &display_name(f));
    u += &simple("contacts:GivenName", "GivenName", &f.given_name);
    u += &simple("contacts:Surname", "Surname", &f.surname);
    u += &simple("contacts:CompanyName", "CompanyName", &f.company);
    u += &simple("contacts:Department", "Department", &f.department);
    u += &simple("contacts:JobTitle", "JobTitle", &f.job_title);
    u += &indexed("contacts:EmailAddress", "EmailAddresses", "EmailAddress1", &f.email1);
    u += &indexed("contacts:EmailAddress", "EmailAddresses", "EmailAddress2", &f.email2);
    u += &indexed("contacts:EmailAddress", "EmailAddresses", "EmailAddress3", &f.email3);
    u += &indexed("contacts:PhoneNumber", "PhoneNumbers", "BusinessPhone", &f.business_phone);
    u += &indexed("contacts:PhoneNumber", "PhoneNumbers", "MobilePhone", &f.mobile_phone);
    u += &indexed("contacts:PhoneNumber", "PhoneNumbers", "HomePhone", &f.home_phone);
    u += &address("Street", &f.street);
    u += &address("PostalCode", &f.postal_code);
    u += &address("City", &f.city);
    u += &address("CountryOrRegion", &f.country);
    if f.notes.trim().is_empty() {
        u += r#"<t:DeleteItemField><t:FieldURI FieldURI="item:Body"/></t:DeleteItemField>"#;
    } else {
        u += &format!(
            r#"<t:SetItemField><t:FieldURI FieldURI="item:Body"/><t:Contact><t:Body BodyType="Text">{}</t:Body></t:Contact></t:SetItemField>"#,
            xml::esc(&f.notes)
        );
    }
    let body = format!(
        r#"<m:UpdateItem ConflictResolution="AlwaysOverwrite"><m:ItemChanges><t:ItemChange><t:ItemId Id="{}"/><t:Updates>{u}</t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>"#,
        xml::esc(id)
    );
    first_ok(&c.call(&body).await?)?;
    Ok(())
}

pub async fn delete(c: &EwsClient, id: &str) -> AppResult<()> {
    let body = format!(
        r#"<m:DeleteItem DeleteType="MoveToDeletedItems"><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds></m:DeleteItem>"#,
        xml::esc(id)
    );
    first_ok(&c.call(&body).await?)?;
    Ok(())
}

/// Suche im Firmenadressbuch (Active Directory) und in den Kontakten des Postfachs.
pub async fn resolve(c: &EwsClient, query: &str) -> AppResult<Vec<ContactSummary>> {
    let body = format!(
        r#"<m:ResolveNames ReturnFullContactData="true" SearchScope="ActiveDirectory"><m:UnresolvedEntry>{}</m:UnresolvedEntry></m:ResolveNames>"#,
        xml::esc(query)
    );
    let root = c.call(&body).await?;
    let Some(msg) = response_messages(&root).into_iter().next() else { return Ok(vec![]) };
    if msg.text_of("ResponseCode") == "ErrorNameResolutionNoResults" {
        return Ok(vec![]);
    }
    check(msg)?;
    let mut out = Vec::new();
    if let Some(set) = msg.find("ResolutionSet") {
        for r in set.children_named("Resolution") {
            let mb = r.child("Mailbox");
            let mut s = r
                .child("Contact")
                .and_then(|ct| summary(ct, "directory"))
                .unwrap_or(ContactSummary {
                    id: String::new(),
                    display_name: String::new(),
                    given_name: String::new(),
                    surname: String::new(),
                    company: String::new(),
                    job_title: String::new(),
                    email: String::new(),
                    phone: String::new(),
                    is_group: false,
                    source: "directory",
                });
            if let Some(mb) = mb {
                if s.display_name.is_empty() {
                    s.display_name = mb.text_of("Name");
                }
                let routing = mb.text_of("RoutingType");
                if s.email.is_empty() && routing.eq_ignore_ascii_case("SMTP") {
                    s.email = mb.text_of("EmailAddress");
                }
                s.is_group = matches!(mb.text_of("MailboxType").as_str(), "PublicDL" | "PrivateDL");
            }
            if !s.display_name.is_empty() || !s.email.is_empty() {
                out.push(s);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_contact_and_directory_entry() {
        let x = r#"<t:Contact xmlns:t="t"><t:ItemId Id="C1"/><t:DisplayName>Muster, Max</t:DisplayName>
<t:GivenName>Max</t:GivenName><t:Surname>Muster</t:Surname><t:CompanyName>Firma</t:CompanyName>
<t:EmailAddresses><t:Entry Key="EmailAddress1">SMTP:max@firma.de</t:Entry></t:EmailAddresses>
<t:PhoneNumbers><t:Entry Key="MobilePhone">+49 170 1</t:Entry></t:PhoneNumbers>
<t:PhysicalAddresses><t:Entry Key="Business"><t:Street>Hauptstr. 1</t:Street><t:City>Köln</t:City></t:Entry></t:PhysicalAddresses>
</t:Contact>"#;
        let e = xml::parse(x).unwrap();
        let s = summary(&e, "mailbox").unwrap();
        assert_eq!(s.id, "C1");
        assert_eq!(s.email, "max@firma.de");
        assert_eq!(s.phone, "+49 170 1");
        let f = fields_of(&e);
        assert_eq!(f.city, "Köln");
        assert_eq!(f.street, "Hauptstr. 1");
    }

    #[test]
    fn contact_validation() {
        let mut f = ContactFields::default();
        assert!(validate(&f).is_err(), "ohne Namen");
        f.company = "Firma".into();
        assert!(validate(&f).is_ok());
        assert_eq!(display_name(&f), "Firma");
        f.email1 = "kaputt".into();
        assert!(validate(&f).is_err());
    }
}
