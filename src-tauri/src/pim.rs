//! Gemeinsame Datentypen für Kalender und Kontakte – unabhängig davon, ob sie von
//! Exchange (EWS) oder von CalDAV/CardDAV stammen. Die Oberfläche sieht nur diese Typen.

use serde::{Deserialize, Serialize};

use crate::db::EmailAddr;
use crate::error::{AppError, AppResult};

/// Ein Kalender eines Kontos (bei Exchange nur der Standardkalender).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarInfo {
    pub id: String,
    pub name: String,
    /// CSS-Farbe (#rrggbb), falls der Server eine liefert
    pub color: Option<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub id: String,
    pub calendar_id: String,
    pub calendar_name: String,
    pub color: Option<String>,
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
    /// Darf in Glasmail bearbeitet werden
    pub can_edit: bool,
    /// Besprechungsanfrage, die zu-/abgesagt werden kann
    pub can_respond: bool,
    /// Löschen entfernt die ganze Serie (CalDAV), nicht nur dieses Vorkommen
    pub delete_series: bool,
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
    /// Stand des Termins auf dem Server (ETag); beim Speichern zurückgeben
    pub version: Option<String>,
    /// Teilnehmer können eingeladen werden (nur Exchange)
    pub can_invite: bool,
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
    /// Pflichtteilnehmer (E-Mail-Adressen); nicht leer → Besprechungsanfrage (nur Exchange)
    #[serde(default)]
    pub attendees: Vec<String>,
    pub reminder_minutes: Option<i32>,
    pub free_busy: String,
    /// Zielkalender beim Anlegen (CalDAV); None = Standardkalender
    #[serde(default)]
    pub calendar_id: Option<String>,
    /// Stand beim Öffnen (ETag), schützt vor dem Überschreiben fremder Änderungen
    #[serde(default)]
    pub version: Option<String>,
}

pub fn validate_event(input: &EventInput) -> AppResult<()> {
    if input.subject.trim().is_empty() {
        return Err(AppError::Validation("Bitte geben Sie einen Titel ein.".into()));
    }
    if input.subject.len() > 255 || input.location.len() > 255 {
        return Err(AppError::Validation("Titel oder Ort sind zu lang.".into()));
    }
    if input.end <= input.start {
        return Err(AppError::Validation("Das Ende muss nach dem Beginn liegen.".into()));
    }
    if input.end - input.start > 366 * 86_400 * 5 {
        return Err(AppError::Validation("Der Termin ist zu lang.".into()));
    }
    if input.body.as_ref().is_some_and(|b| b.len() > 1_000_000) || input.attendees.len() > 500 {
        return Err(AppError::Validation("Der Termin ist zu umfangreich.".into()));
    }
    if !matches!(input.free_busy.as_str(), "Free" | "Tentative" | "Busy" | "OOF" | "WorkingElsewhere") {
        return Err(AppError::Validation("Ungültiger Status.".into()));
    }
    if input.reminder_minutes.is_some_and(|m| !(0..=40_320).contains(&m)) {
        return Err(AppError::Validation("Ungültige Erinnerung.".into()));
    }
    for a in &input.attendees {
        a.parse::<lettre::Address>()
            .map_err(|_| AppError::Validation(format!("„{a}“ ist keine gültige E-Mail-Adresse.")))?;
    }
    Ok(())
}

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
    /// "mailbox" (eigene Kontakte) oder "directory" (Firmenadressbuch)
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
    /// Stand auf dem Server (ETag); beim Speichern zurückgeben
    pub version: Option<String>,
    pub editable: bool,
}

/// Anzeigename: ausdrücklich gesetzt, sonst Vor- und Nachname, sonst Firma.
pub fn contact_display_name(f: &ContactFields) -> String {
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

pub fn validate_contact(f: &ContactFields) -> AppResult<()> {
    let all = [
        &f.given_name, &f.surname, &f.display_name, &f.company, &f.department, &f.job_title, &f.email1, &f.email2,
        &f.email3, &f.business_phone, &f.mobile_phone, &f.home_phone, &f.street, &f.postal_code, &f.city, &f.country,
    ];
    if all.iter().any(|v| v.len() > 255) || f.notes.len() > 100_000 {
        return Err(AppError::Validation("Ein Feld ist zu lang.".into()));
    }
    if all.iter().any(|v| v.chars().any(|c| c.is_control())) {
        return Err(AppError::Validation("Ein Feld enthält ungültige Zeichen.".into()));
    }
    if contact_display_name(f).is_empty() {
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
