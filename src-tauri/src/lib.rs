//! Glasmail – Rust-Kern der Tauri-Anwendung.
//!
//! Schichten:
//! - `providers`  Anbieter-Presets und Erkennung (getrennt von der Protokolllogik)
//! - `imap`/`smtp` allgemeine Protokollimplementierung
//! - `oauth`      Google OAuth 2.0 (PKCE, Loopback)
//! - `secrets`    Windows Credential Manager
//! - `db`         SQLite-Datenhaltung
//! - `mime`/`sanitize` Nachrichten auswerten und HTML entschärfen
//! - `sync`       Abgleich und Verbindungsverwaltung
//! - `ews`/`ntlm` Exchange Web Services (lokale Exchange-Server) mit NTLMv2-Anmeldung
//! - `dav`        CalDAV/CardDAV (Kalender und Kontakte für IMAP-Konten)
//! - `pim`        gemeinsame Kalender-/Kontakttypen für EWS und DAV
//! - `xml`        kleiner XML-Baum für EWS- und WebDAV-Antworten
//! - `commands`   validierte Tauri-Kommandos für die Oberfläche
//! - `store`/`features` lokale Komfortfunktionen (Später erinnern, Anhänge, Newsletter, Regeln,
//!   Identitäten, Favoriten) mit ihren Kommandos
//! - `rules`      lokale Regeln und Wiedervorlage zurückgestellter Nachrichten
//! - `privacy`    Datenschutzübersicht pro Nachricht (lokale Heuristiken)
//! - `nlsearch`   Suche mit Alltagssprache (regelbasiert, lokal)

mod commands;
mod dav;
mod db;
mod error;
mod ews;
mod features;
mod imap;
#[cfg(test)]
mod live_tests;
mod mime;
mod nlsearch;
mod ntlm;
mod oauth;
mod pim;
mod privacy;
mod providers;
mod rules;
mod sanitize;
mod secrets;
mod smtp;
mod store;
mod sync;
mod xml;
mod util;

use tauri::Manager;

/// Setzt den Fensterhintergrund und meldet, welcher Effekt aktiv ist:
/// - Windows 11 ab Build 22523: Acrylic als DWM-Systemhintergrund (durchscheinend mit Unschärfe,
///   ohne Ruckeln beim Größenändern)
/// - frühe Windows-11-Builds: Mica (die ältere Acrylic-API ruckelt beim Verschieben)
/// - Windows 10: kein Effekt, die Oberfläche zeichnet deckende Flächen
#[cfg(windows)]
fn apply_window_effects(app: &tauri::App) -> &'static str {
    use tauri::window::{Effect, EffectsBuilder};
    let Some(window) = app.get_webview_window("main") else { return "none" };
    let build = windows_version::OsVersion::current().build;
    let (effect, name) = if build >= 22523 {
        (Effect::Acrylic, "acrylic")
    } else if build >= 22000 {
        (Effect::Mica, "mica")
    } else {
        return "none";
    };
    match window.set_effects(EffectsBuilder::new().effect(effect).build()) {
        Ok(()) => name,
        Err(_) => "none",
    }
}

#[cfg(not(windows))]
fn apply_window_effects(_app: &tauri::App) -> &'static str {
    "none"
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                // Fremdbibliotheken könnten Protokolldaten loggen – nur Warnungen zulassen.
                .level_for("async_imap", log::LevelFilter::Warn)
                .level_for("lettre", log::LevelFilter::Warn)
                .level_for("rustls", log::LevelFilter::Warn)
                .level_for("reqwest", log::LevelFilter::Warn)
                .level_for("hyper", log::LevelFilter::Warn)
                .level_for("oauth2", log::LevelFilter::Warn)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let config_dir = app.path().app_config_dir()?;
            std::fs::create_dir_all(&config_dir)?;

            let database = db::Db::open(&data_dir.join("mail.db"))?;
            let oauth = oauth::OAuthManager::new(config_dir.join("settings.json"));
            let backdrop = apply_window_effects(app);
            app.manage(sync::AppState::new(database, oauth, backdrop));
            sync::spawn_periodic_sync(app.handle().clone());
            rules::spawn_snooze_watch(app.handle().clone());
            log::info!("Glasmail gestartet (Fensterhintergrund: {backdrop})");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::get_accent_colors,
            commands::set_window_theme,
            commands::open_external_link,
            commands::list_providers,
            commands::detect_provider,
            commands::google_oauth_status,
            commands::configure_google_oauth,
            commands::google_sign_in,
            commands::add_account,
            commands::list_accounts,
            commands::remove_account,
            commands::list_folders,
            commands::sync_account,
            commands::sync_folder,
            commands::list_messages,
            commands::search_messages,
            commands::get_message,
            commands::render_message_html,
            commands::set_seen,
            commands::set_flagged,
            commands::move_messages,
            commands::create_folder,
            commands::delete_messages,
            commands::save_attachment,
            commands::pick_attachments,
            commands::describe_attachments,
            commands::prepare_compose,
            commands::save_draft,
            commands::list_drafts,
            commands::get_draft,
            commands::delete_draft,
            commands::send_message,
            commands::add_exchange_account,
            commands::list_calendars,
            commands::list_calendar_events,
            commands::get_calendar_event,
            commands::save_calendar_event,
            commands::delete_calendar_event,
            commands::respond_calendar_event,
            commands::list_contacts,
            commands::get_contact,
            commands::save_contact,
            commands::delete_contact,
            commands::search_directory,
            commands::connect_dav,
            commands::disconnect_dav,
            features::snooze_messages,
            features::list_snoozed,
            features::local_counts,
            features::list_attachments,
            features::list_newsletters,
            features::set_sender_state,
            features::sender_bulk_action,
            features::list_rules,
            features::add_rule,
            features::set_rule_enabled,
            features::delete_rule,
            features::apply_rules_now,
            features::list_identities,
            features::save_identity,
            features::delete_identity,
            features::list_favorites,
            features::set_favorite,
            features::messages_for_address,
            features::privacy_report,
        ])
        .run(tauri::generate_context!())
        .expect("Glasmail konnte nicht gestartet werden");
}
