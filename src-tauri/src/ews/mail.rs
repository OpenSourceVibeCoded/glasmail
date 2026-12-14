//! E-Mail über EWS: Ordner, Nachrichtenliste, MIME-Inhalt, Markierungen, Verschieben,
//! Löschen und Senden. Nachrichten werden als vollständiges MIME geladen, damit Anzeige,
//! Anhänge und HTML-Bereinigung denselben Weg wie bei IMAP nehmen.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;

use super::{check, first_ok, item_ids_xml, parse_time, response_messages, EwsClient};
use crate::db::EmailAddr;
use crate::error::{AppError, AppResult};
use crate::xml::{self, Element};

/// Rollen der Standardordner, abgefragt über ihre festen EWS-Namen.
pub const DISTINGUISHED: [(&str, Option<&str>); 6] = [
    ("msgfolderroot", None),
    ("inbox", Some("inbox")),
    ("sentitems", Some("sent")),
    ("drafts", Some("drafts")),
    ("deleteditems", Some("trash")),
    ("junkemail", Some("junk")),
];

pub struct EwsFolder {
    pub id: String,
    pub parent: String,
    pub name: String,
    pub class: String,
    pub total: u32,
    pub unread: u32,
}

pub struct EwsItem {
    pub id: String,
    pub subject: String,
    pub received: i64,
    pub size: u32,
    pub has_attachments: bool,
    pub is_read: bool,
    pub flagged: bool,
    pub answered: bool,
    pub from: EmailAddr,
    pub display_to: String,
    pub internet_message_id: Option<String>,
}

pub struct ItemPage {
    pub items: Vec<EwsItem>,
    pub total: u32,
    pub includes_last: bool,
}

/// FolderIds der Standardordner (fehlende Ordner → None).
pub async fn distinguished(c: &EwsClient, names: &[&str]) -> AppResult<Vec<Option<String>>> {
    let ids: String = names.iter().map(|n| format!(r#"<t:DistinguishedFolderId Id="{n}"/>"#)).collect();
    let body = format!(
        r#"<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds>{ids}</m:FolderIds></m:GetFolder>"#
    );
    let root = c.call(&body).await?;
    let msgs = response_messages(&root);
    if msgs.is_empty() {
        return Err(AppError::Protocol("Leere Antwort des Exchange-Servers.".into()));
    }
    Ok(msgs
        .iter()
        .map(|m| {
            check(m).ok()?;
            m.find("FolderId").and_then(|f| f.attr("Id")).map(str::to_string)
        })
        .collect())
}

/// Alle Ordner unterhalb des Nachrichtenstamms (alle Arten; gefiltert wird beim Abgleich).
pub async fn find_folders(c: &EwsClient) -> AppResult<Vec<EwsFolder>> {
    let body = r#"<m:FindFolder Traversal="Deep"><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI="folder:DisplayName"/><t:FieldURI FieldURI="folder:ParentFolderId"/><t:FieldURI FieldURI="folder:FolderClass"/><t:FieldURI FieldURI="folder:TotalCount"/><t:FieldURI FieldURI="folder:UnreadCount"/></t:AdditionalProperties></m:FolderShape><m:ParentFolderIds><t:DistinguishedFolderId Id="msgfolderroot"/></m:ParentFolderIds></m:FindFolder>"#;
    let root = c.call(body).await?;
    let msg = first_ok(&root)?;
    let Some(folders) = msg.find("Folders") else { return Ok(vec![]) };
    Ok(folders.children.iter().filter_map(parse_folder).collect())
}

fn parse_folder(f: &Element) -> Option<EwsFolder> {
    Some(EwsFolder {
        id: f.child("FolderId")?.attr("Id")?.to_string(),
        parent: f.child("ParentFolderId").and_then(|p| p.attr("Id")).unwrap_or_default().to_string(),
        name: f.text_of("DisplayName"),
        class: f.text_of("FolderClass"),
        total: f.text_of("TotalCount").parse().unwrap_or(0),
        unread: f.text_of("UnreadCount").parse().unwrap_or(0),
    })
}

/// Ist der Ordner ein Mail-Ordner? (Kalender, Kontakte, Aufgaben … werden ausgelassen)
pub fn is_mail_folder(class: &str) -> bool {
    class.is_empty() || class == "IPF.Note" || class.starts_with("IPF.Note.")
}

/// Legt einen Mail-Ordner an; ohne `parent_id` direkt unter dem Nachrichtenstamm.
pub async fn create_folder(c: &EwsClient, parent_id: Option<&str>, name: &str) -> AppResult<String> {
    let parent = match parent_id {
        Some(id) => format!(r#"<t:FolderId Id="{}"/>"#, xml::esc(id)),
        None => r#"<t:DistinguishedFolderId Id="msgfolderroot"/>"#.to_string(),
    };
    let body = format!(
        r#"<m:CreateFolder><m:ParentFolderId>{parent}</m:ParentFolderId><m:Folders><t:Folder><t:FolderClass>IPF.Note</t:FolderClass><t:DisplayName>{}</t:DisplayName></t:Folder></m:Folders></m:CreateFolder>"#,
        xml::esc(name)
    );
    let root = c.call(&body).await?;
    let msg = first_ok(&root)?;
    msg.find("FolderId")
        .and_then(|f| f.attr("Id"))
        .map(str::to_string)
        .ok_or_else(|| AppError::Protocol("Unerwartete Antwort des Exchange-Servers.".into()))
}

/// Gesamt- und Ungelesen-Zahl einzelner Ordner.
pub async fn folder_counts(c: &EwsClient, id: &str) -> AppResult<(u32, u32)> {
    let body = format!(
        r#"<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI="folder:TotalCount"/><t:FieldURI FieldURI="folder:UnreadCount"/></t:AdditionalProperties></m:FolderShape><m:FolderIds><t:FolderId Id="{}"/></m:FolderIds></m:GetFolder>"#,
        xml::esc(id)
    );
    let root = c.call(&body).await?;
    let msg = first_ok(&root)?;
    let f = msg.find("Folders").and_then(|f| f.children.first());
    Ok(f.map(|f| (f.text_of("TotalCount").parse().unwrap_or(0), f.text_of("UnreadCount").parse().unwrap_or(0)))
        .unwrap_or((0, 0)))
}

/// Eine Seite der Nachrichtenliste, neueste zuerst.
pub async fn find_items(c: &EwsClient, folder_id: &str, offset: usize, max: usize) -> AppResult<ItemPage> {
    let body = format!(
        concat!(
            r#"<m:FindItem Traversal="Shallow"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>"#,
            r#"<t:FieldURI FieldURI="item:Subject"/><t:FieldURI FieldURI="item:DateTimeReceived"/><t:FieldURI FieldURI="item:Size"/>"#,
            r#"<t:FieldURI FieldURI="item:HasAttachments"/><t:FieldURI FieldURI="item:DisplayTo"/><t:FieldURI FieldURI="item:Flag"/>"#,
            r#"<t:FieldURI FieldURI="message:IsRead"/><t:FieldURI FieldURI="message:From"/><t:FieldURI FieldURI="message:InternetMessageId"/>"#,
            r#"<t:ExtendedFieldURI PropertyTag="0x1081" PropertyType="Integer"/>"#,
            r#"</t:AdditionalProperties></m:ItemShape>"#,
            r#"<m:IndexedPageItemView MaxEntriesReturned="{max}" Offset="{offset}" BasePoint="Beginning"/>"#,
            r#"<m:SortOrder><t:FieldOrder Order="Descending"><t:FieldURI FieldURI="item:DateTimeReceived"/></t:FieldOrder></m:SortOrder>"#,
            r#"<m:ParentFolderIds><t:FolderId Id="{id}"/></m:ParentFolderIds></m:FindItem>"#
        ),
        max = max,
        offset = offset,
        id = xml::esc(folder_id)
    );
    let root = c.call(&body).await?;
    let msg = first_ok(&root)?;
    let rf = msg
        .child("RootFolder")
        .ok_or_else(|| AppError::Protocol("Unerwartete Antwort des Exchange-Servers.".into()))?;
    let items = rf.child("Items").map(|i| i.children.iter().filter_map(parse_item).collect()).unwrap_or_default();
    Ok(ItemPage {
        items,
        total: rf.attr("TotalItemsInView").and_then(|v| v.parse().ok()).unwrap_or(0),
        includes_last: rf.attr("IncludesLastItemInRange") == Some("true"),
    })
}

/// Liest den Absender; interne Exchange-Adressen (Routing „EX“) haben keine SMTP-Adresse.
pub fn mailbox(e: Option<&Element>) -> EmailAddr {
    let Some(m) = e.and_then(|e| if e.name == "Mailbox" { Some(e) } else { e.child("Mailbox") }) else {
        return EmailAddr { name: String::new(), address: String::new() };
    };
    let routing = m.text_of("RoutingType");
    let addr = m.text_of("EmailAddress");
    let address = if routing.eq_ignore_ascii_case("EX") || addr.starts_with('/') { String::new() } else { addr };
    EmailAddr { name: m.text_of("Name"), address }
}

fn extended_int(e: &Element, tag: &str) -> Option<i64> {
    e.children_named("ExtendedProperty")
        .find(|p| {
            p.child("ExtendedFieldURI")
                .and_then(|u| u.attr("PropertyTag"))
                .is_some_and(|t| t.eq_ignore_ascii_case(tag))
        })
        .and_then(|p| p.text_of("Value").parse().ok())
}

fn parse_item(e: &Element) -> Option<EwsItem> {
    let verb = extended_int(e, "0x1081");
    Some(EwsItem {
        id: e.child("ItemId")?.attr("Id")?.to_string(),
        subject: e.text_of("Subject"),
        received: parse_time(&e.text_of("DateTimeReceived")).unwrap_or(0),
        size: e.text_of("Size").parse().unwrap_or(0),
        has_attachments: e.bool_of("HasAttachments"),
        // Elemente ohne Lesestatus (z. B. Berichte) gelten als gelesen
        is_read: e.child("IsRead").map(|r| r.text.trim() == "true").unwrap_or(true),
        flagged: e.path(&["Flag", "FlagStatus"]).is_some_and(|f| f.text.trim() == "Flagged"),
        answered: matches!(verb, Some(102) | Some(103)),
        from: mailbox(e.child("From")),
        display_to: e.text_of("DisplayTo"),
        internet_message_id: e.opt_text("InternetMessageId"),
    })
}

/// Vollständiges MIME der Nachrichten (fehlende → None), in Reihenfolge der IDs.
pub async fn get_mime(c: &EwsClient, ids: &[String]) -> AppResult<Vec<Option<Vec<u8>>>> {
    let body = format!(
        r#"<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:IncludeMimeContent>true</t:IncludeMimeContent></m:ItemShape><m:ItemIds>{}</m:ItemIds></m:GetItem>"#,
        item_ids_xml(ids)
    );
    let root = c.call(&body).await?;
    Ok(response_messages(&root)
        .into_iter()
        .map(|m| {
            check(m).ok()?;
            let mime = m.find("MimeContent")?;
            let clean: String = mime.text.chars().filter(|c| !c.is_whitespace()).collect();
            B64.decode(clean).ok()
        })
        .collect())
}

fn ensure_all_ok(root: &Element) -> AppResult<()> {
    for m in response_messages(root) {
        check(m)?;
    }
    Ok(())
}

pub async fn set_read(c: &EwsClient, ids: &[String], read: bool) -> AppResult<()> {
    let changes: String = ids
        .iter()
        .map(|id| {
            format!(
                r#"<t:ItemChange><t:ItemId Id="{}"/><t:Updates><t:SetItemField><t:FieldURI FieldURI="message:IsRead"/><t:Message><t:IsRead>{read}</t:IsRead></t:Message></t:SetItemField></t:Updates></t:ItemChange>"#,
                xml::esc(id)
            )
        })
        .collect();
    let body = format!(
        r#"<m:UpdateItem MessageDisposition="SaveOnly" ConflictResolution="AlwaysOverwrite" SuppressReadReceipts="true"><m:ItemChanges>{changes}</m:ItemChanges></m:UpdateItem>"#
    );
    ensure_all_ok(&c.call(&body).await?)
}

/// Setzt oder entfernt die Nachverfolgungsmarkierung (item:Flag, ab Exchange 2013).
pub async fn set_flag(c: &EwsClient, ids: &[String], flagged: bool) -> AppResult<()> {
    let status = if flagged { "Flagged" } else { "NotFlagged" };
    let changes: String = ids
        .iter()
        .map(|id| {
            format!(
                r#"<t:ItemChange><t:ItemId Id="{}"/><t:Updates><t:SetItemField><t:FieldURI FieldURI="item:Flag"/><t:Message><t:Flag><t:FlagStatus>{status}</t:FlagStatus></t:Flag></t:Message></t:SetItemField></t:Updates></t:ItemChange>"#,
                xml::esc(id)
            )
        })
        .collect();
    let body = format!(
        r#"<m:UpdateItem MessageDisposition="SaveOnly" ConflictResolution="AlwaysOverwrite"><m:ItemChanges>{changes}</m:ItemChanges></m:UpdateItem>"#
    );
    ensure_all_ok(&c.call(&body).await?)
}

/// Markiert eine Nachricht als beantwortet (wie Outlook: PR_LAST_VERB_EXECUTED / PR_ICON_INDEX).
pub async fn mark_answered(c: &EwsClient, id: &str) -> AppResult<()> {
    let prop = |tag: &str, value: i32| {
        format!(
            r#"<t:SetItemField><t:ExtendedFieldURI PropertyTag="{tag}" PropertyType="Integer"/><t:Message><t:ExtendedProperty><t:ExtendedFieldURI PropertyTag="{tag}" PropertyType="Integer"/><t:Value>{value}</t:Value></t:ExtendedProperty></t:Message></t:SetItemField>"#
        )
    };
    let body = format!(
        r#"<m:UpdateItem MessageDisposition="SaveOnly" ConflictResolution="AlwaysOverwrite"><m:ItemChanges><t:ItemChange><t:ItemId Id="{}"/><t:Updates>{}{}</t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>"#,
        xml::esc(id),
        prop("0x1081", 102),
        prop("0x1080", 261)
    );
    ensure_all_ok(&c.call(&body).await?)
}

pub async fn move_items(c: &EwsClient, ids: &[String], target_folder_id: &str) -> AppResult<()> {
    let body = format!(
        r#"<m:MoveItem><m:ToFolderId><t:FolderId Id="{}"/></m:ToFolderId><m:ItemIds>{}</m:ItemIds></m:MoveItem>"#,
        xml::esc(target_folder_id),
        item_ids_xml(ids)
    );
    ensure_all_ok(&c.call(&body).await?)
}

pub async fn delete_items(c: &EwsClient, ids: &[String]) -> AppResult<()> {
    let body = format!(r#"<m:DeleteItem DeleteType="HardDelete"><m:ItemIds>{}</m:ItemIds></m:DeleteItem>"#, item_ids_xml(ids));
    ensure_all_ok(&c.call(&body).await?)
}

/// Sendet eine fertige MIME-Nachricht; Exchange legt die Kopie unter „Gesendete Elemente“ ab.
/// Bcc-Empfänger stehen nicht im MIME-Kopf und werden separat übergeben.
pub async fn send_mime(c: &EwsClient, raw: &[u8], bcc: &[String]) -> AppResult<()> {
    let bcc_xml = if bcc.is_empty() {
        String::new()
    } else {
        let list: String = bcc
            .iter()
            .map(|a| format!("<t:Mailbox><t:EmailAddress>{}</t:EmailAddress></t:Mailbox>", xml::esc(a)))
            .collect();
        format!("<t:BccRecipients>{list}</t:BccRecipients>")
    };
    let body = format!(
        r#"<m:CreateItem MessageDisposition="SendAndSaveCopy"><m:SavedItemFolderId><t:DistinguishedFolderId Id="sentitems"/></m:SavedItemFolderId><m:Items><t:Message><t:MimeContent CharacterSet="UTF-8">{}</t:MimeContent>{bcc_xml}</t:Message></m:Items></m:CreateItem>"#,
        B64.encode(raw)
    );
    ensure_all_ok(&c.call(&body).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_find_item_response() {
        let x = r#"<s:Envelope xmlns:s="s" xmlns:m="m" xmlns:t="t"><s:Body><m:FindItemResponse><m:ResponseMessages>
<m:FindItemResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode>
<m:RootFolder IndexedPagingOffset="2" TotalItemsInView="5" IncludesLastItemInRange="false"><t:Items>
<t:Message><t:ItemId Id="AQMk1" ChangeKey="CQ"/><t:Subject>Angebot</t:Subject>
<t:DateTimeReceived>2026-12-14T09:30:00Z</t:DateTimeReceived><t:Size>2048</t:Size><t:HasAttachments>true</t:HasAttachments>
<t:DisplayTo>Max Muster; Erika</t:DisplayTo><t:Flag><t:FlagStatus>Flagged</t:FlagStatus></t:Flag>
<t:ExtendedProperty><t:ExtendedFieldURI PropertyTag="0x1081" PropertyType="Integer"/><t:Value>102</t:Value></t:ExtendedProperty>
<t:IsRead>false</t:IsRead><t:From><t:Mailbox><t:Name>Chefin</t:Name><t:EmailAddress>/O=FIRMA/OU=EXCHANGE/CN=CHEFIN</t:EmailAddress><t:RoutingType>EX</t:RoutingType></t:Mailbox></t:From>
<t:InternetMessageId>&lt;abc@firma.de&gt;</t:InternetMessageId></t:Message>
<t:MeetingRequest><t:ItemId Id="AQMk2"/><t:Subject>Termin</t:Subject></t:MeetingRequest>
</t:Items></m:RootFolder></m:FindItemResponseMessage></m:ResponseMessages></m:FindItemResponse></s:Body></s:Envelope>"#;
        let root = xml::parse(x).unwrap();
        let msg = first_ok(&root).unwrap();
        let rf = msg.child("RootFolder").unwrap();
        let items: Vec<EwsItem> = rf.child("Items").unwrap().children.iter().filter_map(parse_item).collect();
        assert_eq!(items.len(), 2);
        let a = &items[0];
        assert_eq!(a.id, "AQMk1");
        assert_eq!(a.received, 1_797_240_600);
        assert!(a.has_attachments && a.flagged && a.answered && !a.is_read);
        assert_eq!(a.from.name, "Chefin");
        assert_eq!(a.from.address, "", "Interne X.500-Adresse wird nicht als SMTP-Adresse ausgegeben");
        assert_eq!(a.internet_message_id.as_deref(), Some("<abc@firma.de>"));
        assert!(items[1].is_read);
        assert_eq!(rf.attr("TotalItemsInView"), Some("5"));
    }

    #[test]
    fn mail_folder_classes() {
        assert!(is_mail_folder("IPF.Note"));
        assert!(is_mail_folder("IPF.Note.OutlookHomepage"));
        assert!(is_mail_folder(""));
        assert!(!is_mail_folder("IPF.Appointment"));
        assert!(!is_mail_folder("IPF.Contact"));
    }
}
