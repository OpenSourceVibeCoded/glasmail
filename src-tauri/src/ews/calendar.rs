//! Kalender über EWS: Zeitraum lesen (Serien werden vom Server aufgelöst), Termin lesen,
//! anlegen, ändern, löschen sowie Besprechungsanfragen beantworten.

use serde::{Deserialize, Serialize};

use super::mail::mailbox;
use super::{first_ok, fmt_time, local_timezone_id, parse_time, EwsClient};
use crate::db::EmailAddr;
use crate::error::{AppError, AppResult};
use crate::xml::{self, Element};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub id: String,
    pub subject: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub location: String,
    pub organizer: String,
    pub is_meeting: bool,
    pub is_recurring: bool,
    pub is_cancelled: bool,
    /// Organizer, Accept, Tentative, Decline, NoResponseReceived, Unknown
    pub my_response: String,
    /// Free, Tentative, Busy, OOF, WorkingElsewhere, NoData
    pub free_busy: String,
    pub is_organizer: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEventDetail {
    #[serde(flatten)]
    pub event: CalendarEvent,
    pub body: String,
    pub required: Vec<EmailAddr>,
    pub optional: Vec<EmailAddr>,
    pub reminder_set: bool,
    pub reminder_minutes: i32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventInput {
    pub subject: String,
    pub location: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// None = Beschreibung unverändert lassen (beim Bearbeiten)
    pub body: Option<String>,
    /// Pflichtteilnehmer (E-Mail-Adressen); nicht leer → Besprechungsanfrage
    pub attendees: Vec<String>,
    pub reminder_minutes: Option<i32>,
    pub free_busy: String,
}

const VIEW_FIELDS: &str = concat!(
    r#"<t:FieldURI FieldURI="item:Subject"/><t:FieldURI FieldURI="calendar:Start"/><t:FieldURI FieldURI="calendar:End"/>"#,
    r#"<t:FieldURI FieldURI="calendar:IsAllDayEvent"/><t:FieldURI FieldURI="calendar:Location"/><t:FieldURI FieldURI="calendar:Organizer"/>"#,
    r#"<t:FieldURI FieldURI="calendar:IsMeeting"/><t:FieldURI FieldURI="calendar:IsRecurring"/><t:FieldURI FieldURI="calendar:IsCancelled"/>"#,
    r#"<t:FieldURI FieldURI="calendar:MyResponseType"/><t:FieldURI FieldURI="calendar:LegacyFreeBusyStatus"/>"#
);

fn parse_event(e: &Element) -> Option<CalendarEvent> {
    let my_response = e.text_of("MyResponseType");
    let is_meeting = e.bool_of("IsMeeting");
    let organizer = mailbox(e.child("Organizer"));
    Some(CalendarEvent {
        id: e.child("ItemId")?.attr("Id")?.to_string(),
        subject: e.text_of("Subject"),
        start: parse_time(&e.text_of("Start"))?,
        end: parse_time(&e.text_of("End"))?,
        all_day: e.bool_of("IsAllDayEvent"),
        location: e.text_of("Location"),
        organizer: if organizer.name.is_empty() { organizer.address } else { organizer.name },
        is_meeting,
        is_recurring: e.bool_of("IsRecurring"),
        is_cancelled: e.bool_of("IsCancelled"),
        is_organizer: !is_meeting || my_response == "Organizer",
        my_response,
        free_busy: e.text_of("LegacyFreeBusyStatus"),
    })
}

/// Termine im Zeitraum [start, end) (Unix-Sekunden). Exchange begrenzt auf 1000 Einträge.
pub async fn list(c: &EwsClient, start: i64, end: i64) -> AppResult<Vec<CalendarEvent>> {
    if end <= start || end - start > 400 * 86_400 {
        return Err(AppError::Validation("Ungültiger Zeitraum.".into()));
    }
    let body = format!(
        r#"<m:FindItem Traversal="Shallow"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties>{VIEW_FIELDS}</t:AdditionalProperties></m:ItemShape><m:CalendarView MaxEntriesReturned="1000" StartDate="{}" EndDate="{}"/><m:ParentFolderIds><t:DistinguishedFolderId Id="calendar"/></m:ParentFolderIds></m:FindItem>"#,
        fmt_time(start),
        fmt_time(end)
    );
    let root = c.call(&body).await?;
    let msg = first_ok(&root)?;
    let mut out: Vec<CalendarEvent> =
        msg.find("Items").map(|i| i.children.iter().filter_map(parse_event).collect()).unwrap_or_default();
    out.sort_by_key(|e| (e.start, e.end));
    Ok(out)
}

fn attendees(e: &Element, name: &str) -> Vec<EmailAddr> {
    e.child(name)
        .map(|list| list.children_named("Attendee").map(|a| mailbox(a.child("Mailbox"))).collect())
        .unwrap_or_default()
}

pub async fn get(c: &EwsClient, id: &str) -> AppResult<CalendarEventDetail> {
    let body = format!(
        r#"<m:GetItem><m:ItemShape><t:BaseShape>AllProperties</t:BaseShape><t:BodyType>Text</t:BodyType></m:ItemShape><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds></m:GetItem>"#,
        xml::esc(id)
    );
    let root = c.call(&body).await?;
    let msg = first_ok(&root)?;
    let item = msg
        .find("CalendarItem")
        .ok_or_else(|| AppError::NotFound("Termin".into()))?;
    let event = parse_event(item).ok_or_else(|| AppError::Protocol("Der Termin konnte nicht gelesen werden.".into()))?;
    Ok(CalendarEventDetail {
        event,
        body: item.text_of("Body"),
        required: attendees(item, "RequiredAttendees"),
        optional: attendees(item, "OptionalAttendees"),
        reminder_set: item.bool_of("ReminderIsSet"),
        reminder_minutes: item.text_of("ReminderMinutesBeforeStart").parse().unwrap_or(15),
    })
}

fn validate(input: &EventInput) -> AppResult<()> {
    if input.subject.trim().is_empty() {
        return Err(AppError::Validation("Bitte geben Sie einen Titel ein.".into()));
    }
    if input.subject.len() > 255 || input.location.len() > 255 {
        return Err(AppError::Validation("Titel oder Ort sind zu lang.".into()));
    }
    if input.end <= input.start {
        return Err(AppError::Validation("Das Ende muss nach dem Beginn liegen.".into()));
    }
    if input.body.as_ref().is_some_and(|b| b.len() > 1_000_000) || input.attendees.len() > 500 {
        return Err(AppError::Validation("Der Termin ist zu umfangreich.".into()));
    }
    if !matches!(input.free_busy.as_str(), "Free" | "Tentative" | "Busy" | "OOF" | "WorkingElsewhere") {
        return Err(AppError::Validation("Ungültiger Status.".into()));
    }
    for a in &input.attendees {
        a.parse::<lettre::Address>()
            .map_err(|_| AppError::Validation(format!("„{a}“ ist keine gültige E-Mail-Adresse.")))?;
    }
    Ok(())
}

fn attendees_xml(list: &[String]) -> String {
    let inner: String = list
        .iter()
        .map(|a| format!("<t:Attendee><t:Mailbox><t:EmailAddress>{}</t:EmailAddress></t:Mailbox></t:Attendee>", xml::esc(a)))
        .collect();
    format!("<t:RequiredAttendees>{inner}</t:RequiredAttendees>")
}

/// Legt einen Termin an; mit Teilnehmern wird eine Besprechungsanfrage versendet.
pub async fn create(c: &EwsClient, input: &EventInput) -> AppResult<String> {
    validate(input)?;
    let mut x = format!("<t:Subject>{}</t:Subject>", xml::esc(input.subject.trim()));
    if let Some(b) = input.body.as_deref().filter(|b| !b.trim().is_empty()) {
        x += &format!(r#"<t:Body BodyType="Text">{}</t:Body>"#, xml::esc(b));
    }
    match input.reminder_minutes {
        Some(m) => x += &format!("<t:ReminderIsSet>true</t:ReminderIsSet><t:ReminderMinutesBeforeStart>{}</t:ReminderMinutesBeforeStart>", m.clamp(0, 40_320)),
        None => x += "<t:ReminderIsSet>false</t:ReminderIsSet>",
    }
    x += &format!(
        "<t:Start>{}</t:Start><t:End>{}</t:End><t:IsAllDayEvent>{}</t:IsAllDayEvent><t:LegacyFreeBusyStatus>{}</t:LegacyFreeBusyStatus>",
        fmt_time(input.start),
        fmt_time(input.end),
        input.all_day,
        input.free_busy
    );
    if !input.location.trim().is_empty() {
        x += &format!("<t:Location>{}</t:Location>", xml::esc(input.location.trim()));
    }
    let invite = !input.attendees.is_empty();
    if invite {
        x += &attendees_xml(&input.attendees);
    }
    let body = format!(
        r#"<m:CreateItem SendMeetingInvitations="{}"><m:SavedItemFolderId><t:DistinguishedFolderId Id="calendar"/></m:SavedItemFolderId><m:Items><t:CalendarItem>{x}</t:CalendarItem></m:Items></m:CreateItem>"#,
        if invite { "SendToAllAndSaveCopy" } else { "SendToNone" }
    );
    let tz = local_timezone_id();
    let root = c.call_tz(&body, Some(&tz)).await?;
    let msg = first_ok(&root)?;
    msg.find("ItemId")
        .and_then(|i| i.attr("Id"))
        .map(str::to_string)
        .ok_or_else(|| AppError::Protocol("Der Server hat keine Termin-ID geliefert.".into()))
}

fn set_field(uri: &str, inner: &str) -> String {
    format!(r#"<t:SetItemField><t:FieldURI FieldURI="{uri}"/><t:CalendarItem>{inner}</t:CalendarItem></t:SetItemField>"#)
}

fn delete_field(uri: &str) -> String {
    format!(r#"<t:DeleteItemField><t:FieldURI FieldURI="{uri}"/></t:DeleteItemField>"#)
}

/// Ändert einen Termin. Bei Serien betrifft die Änderung nur das gewählte Vorkommen.
pub async fn update(c: &EwsClient, id: &str, input: &EventInput, is_organizer_meeting: bool) -> AppResult<()> {
    validate(input)?;
    let mut u = set_field("item:Subject", &format!("<t:Subject>{}</t:Subject>", xml::esc(input.subject.trim())));
    if let Some(b) = &input.body {
        u += &set_field("item:Body", &format!(r#"<t:Body BodyType="Text">{}</t:Body>"#, xml::esc(b)));
    }
    match input.reminder_minutes {
        Some(m) => {
            u += &set_field("item:ReminderIsSet", "<t:ReminderIsSet>true</t:ReminderIsSet>");
            u += &set_field(
                "item:ReminderMinutesBeforeStart",
                &format!("<t:ReminderMinutesBeforeStart>{}</t:ReminderMinutesBeforeStart>", m.clamp(0, 40_320)),
            );
        }
        None => u += &set_field("item:ReminderIsSet", "<t:ReminderIsSet>false</t:ReminderIsSet>"),
    }
    u += &set_field("calendar:Start", &format!("<t:Start>{}</t:Start>", fmt_time(input.start)));
    u += &set_field("calendar:End", &format!("<t:End>{}</t:End>", fmt_time(input.end)));
    u += &set_field("calendar:IsAllDayEvent", &format!("<t:IsAllDayEvent>{}</t:IsAllDayEvent>", input.all_day));
    u += &set_field(
        "calendar:LegacyFreeBusyStatus",
        &format!("<t:LegacyFreeBusyStatus>{}</t:LegacyFreeBusyStatus>", input.free_busy),
    );
    if input.location.trim().is_empty() {
        u += &delete_field("calendar:Location");
    } else {
        u += &set_field("calendar:Location", &format!("<t:Location>{}</t:Location>", xml::esc(input.location.trim())));
    }
    if is_organizer_meeting || !input.attendees.is_empty() {
        if input.attendees.is_empty() {
            u += &delete_field("calendar:RequiredAttendees");
        } else {
            u += &set_field("calendar:RequiredAttendees", &attendees_xml(&input.attendees));
        }
    }
    let send = if is_organizer_meeting || !input.attendees.is_empty() { "SendToAllAndSaveCopy" } else { "SendToNone" };
    let body = format!(
        r#"<m:UpdateItem ConflictResolution="AlwaysOverwrite" SendMeetingInvitationsOrCancellations="{send}"><m:ItemChanges><t:ItemChange><t:ItemId Id="{}"/><t:Updates>{u}</t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>"#,
        xml::esc(id)
    );
    let tz = local_timezone_id();
    first_ok(&c.call_tz(&body, Some(&tz)).await?)?;
    Ok(())
}

/// Löscht einen Termin (in „Gelöschte Elemente“). Als Organisator einer Besprechung
/// werden Absagen an die Teilnehmer gesendet.
pub async fn delete(c: &EwsClient, id: &str, send_cancellations: bool) -> AppResult<()> {
    let body = format!(
        r#"<m:DeleteItem DeleteType="MoveToDeletedItems" SendMeetingCancellations="{}"><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds></m:DeleteItem>"#,
        if send_cancellations { "SendToAllAndSaveCopy" } else { "SendToNone" },
        xml::esc(id)
    );
    first_ok(&c.call(&body).await?)?;
    Ok(())
}

/// Antwort auf eine Besprechung: "accept", "tentative" oder "decline".
pub async fn respond(c: &EwsClient, id: &str, response: &str) -> AppResult<()> {
    let tag = match response {
        "accept" => "AcceptItem",
        "tentative" => "TentativelyAcceptItem",
        "decline" => "DeclineItem",
        _ => return Err(AppError::Validation("Ungültige Antwort.".into())),
    };
    let body = format!(
        r#"<m:CreateItem MessageDisposition="SendAndSaveCopy"><m:Items><t:{tag}><t:ReferenceItemId Id="{}"/></t:{tag}></m:Items></m:CreateItem>"#,
        xml::esc(id)
    );
    first_ok(&c.call(&body).await?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_calendar_item() {
        let x = r#"<t:CalendarItem xmlns:t="t"><t:ItemId Id="CAL1"/><t:Subject>Jour fixe</t:Subject>
<t:Start>2026-12-14T09:30:00Z</t:Start><t:End>2026-12-14T10:00:00Z</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent>
<t:Location>Raum 2</t:Location><t:IsMeeting>true</t:IsMeeting><t:IsRecurring>true</t:IsRecurring>
<t:MyResponseType>Accept</t:MyResponseType><t:LegacyFreeBusyStatus>Busy</t:LegacyFreeBusyStatus>
<t:Organizer><t:Mailbox><t:Name>Chefin</t:Name></t:Mailbox></t:Organizer></t:CalendarItem>"#;
        let e = parse_event(&xml::parse(x).unwrap()).unwrap();
        assert_eq!(e.id, "CAL1");
        assert_eq!(e.end - e.start, 1800);
        assert!(e.is_meeting && e.is_recurring && !e.is_organizer);
        assert_eq!(e.organizer, "Chefin");
    }

    #[test]
    fn validates_input() {
        let mut i = EventInput {
            subject: "Test".into(),
            location: String::new(),
            start: 100,
            end: 200,
            all_day: false,
            body: None,
            attendees: vec!["a@b.de".into()],
            reminder_minutes: Some(15),
            free_busy: "Busy".into(),
        };
        assert!(validate(&i).is_ok());
        i.end = 50;
        assert!(validate(&i).is_err());
        i.end = 200;
        i.attendees = vec!["kein".into()];
        assert!(validate(&i).is_err());
        i.attendees = vec![];
        i.free_busy = "<x>".into();
        assert!(validate(&i).is_err());
    }
}
