//! Lokale Automatik: Regeln (inkl. stummgeschalteter und blockierter Absender) für neu
//! eingetroffene Posteingangsnachrichten sowie das Wiedervorlegen zurückgestellter Nachrichten.
//! Regeln werden nur auf diesem Gerät gespeichert und ausgewertet; die Aktionen selbst
//! (gelesen, verschieben …) werden wie bei einer Bedienung von Hand auf dem Server ausgeführt.

use std::collections::BTreeMap;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::db::{self, MessageRow};
use crate::error::AppResult;
use crate::store::{self, Rule};
use crate::sync::AppState;

fn domain_of(addr: &str) -> &str {
    addr.rsplit_once('@').map(|(_, d)| d).unwrap_or("")
}

/// Prüft eine Regel gegen eine Nachricht (Groß-/Kleinschreibung egal).
pub fn matches(rule: &Rule, m: &MessageRow) -> bool {
    let v = rule.value.trim().to_lowercase();
    if v.is_empty() {
        return false;
    }
    let test = |hay: &str| {
        let hay = hay.to_lowercase();
        match rule.op.as_str() {
            "equals" => hay == v,
            _ => hay.contains(&v),
        }
    };
    match rule.field.as_str() {
        "from" => test(&m.from.address) || (rule.op != "equals" && test(&m.from.name)),
        "to" => m
            .to
            .iter()
            .chain(m.cc.iter())
            .any(|a| test(&a.address) || (rule.op != "equals" && test(&a.name))),
        "subject" => test(&m.subject),
        "domain" => {
            let d = domain_of(&m.from.address).to_lowercase();
            let v = v.trim_start_matches('@');
            d == v || d.ends_with(&format!(".{v}"))
        }
        _ => false,
    }
}

/// Ergebnis der Auswertung: welche Nachrichten welche Aktion erhalten.
#[derive(Default, Debug, PartialEq)]
pub struct Plan {
    pub read: Vec<i64>,
    pub flag: Vec<i64>,
    /// Zielordner-ID → Nachrichten
    pub moves: BTreeMap<i64, Vec<i64>>,
    pub archive: Vec<i64>,
    pub junk: Vec<i64>,
    pub trash: Vec<i64>,
}

impl Plan {
    pub fn total(&self) -> usize {
        self.read.len()
            + self.flag.len()
            + self.moves.values().map(Vec::len).sum::<usize>()
            + self.archive.len()
            + self.junk.len()
            + self.trash.len()
    }
}

/// Alle passenden Regeln greifen; die erste ortsverändernde Aktion (verschieben, archivieren,
/// Spam, Papierkorb) beendet die Auswertung für diese Nachricht.
pub fn plan(rules: &[Rule], msgs: &[MessageRow]) -> Plan {
    let mut p = Plan::default();
    for m in msgs {
        let mut read = false;
        let mut flag = false;
        for r in rules.iter().filter(|r| r.enabled && r.account_id.map_or(true, |a| a == m.account_id)) {
            if !matches(r, m) {
                continue;
            }
            match r.action.as_str() {
                "read" => read = true,
                "flag" => flag = true,
                "move" => {
                    if let Some(t) = r.target_folder_id {
                        if t != m.folder_id {
                            p.moves.entry(t).or_default().push(m.id);
                        }
                        break;
                    }
                }
                "archive" => {
                    p.archive.push(m.id);
                    break;
                }
                "junk" => {
                    p.junk.push(m.id);
                    break;
                }
                "trash" => {
                    p.trash.push(m.id);
                    break;
                }
                _ => {}
            }
        }
        if read && !m.seen {
            p.read.push(m.id);
        }
        if flag && !m.flagged {
            p.flag.push(m.id);
        }
    }
    p
}

/// Wendet die Regeln eines Kontos auf die angegebenen Nachrichten an. Fehler einzelner
/// Aktionen werden protokolliert (ohne Inhalte) und brechen den Abgleich nicht ab.
pub async fn apply(app: &AppHandle, account_id: i64, ids: Vec<i64>) -> AppResult<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let state = app.state::<AppState>();
    let (rules, msgs, archive, junk) = state
        .db
        .call(move |c| {
            let rules = store::active_rules(c, account_id)?;
            if rules.is_empty() {
                return Ok((rules, vec![], None, None));
            }
            let mut msgs = Vec::new();
            for id in &ids {
                if let Ok(m) = db::get_message(c, *id) {
                    msgs.push(m);
                }
            }
            let archive = match db::folder_by_role(c, account_id, "archive")? {
                Some(f) => Some(f),
                None => db::folder_by_role(c, account_id, "all")?,
            };
            let junk = db::folder_by_role(c, account_id, "junk")?;
            Ok((rules, msgs, archive.map(|f| f.id), junk.map(|f| f.id)))
        })
        .await?;
    if rules.is_empty() || msgs.is_empty() {
        return Ok(0);
    }
    let mut p = plan(&rules, &msgs);
    // Archiv/Spam auf Ordner des Kontos abbilden; fehlt der Ordner, entfällt die Aktion.
    if let Some(a) = archive {
        let ids = std::mem::take(&mut p.archive);
        p.moves.entry(a).or_default().extend(ids);
    }
    if let Some(j) = junk {
        let ids = std::mem::take(&mut p.junk);
        p.moves.entry(j).or_default().extend(ids);
    }
    let done = p.total() - p.archive.len() - p.junk.len();
    let log_err = |what: &str, e: crate::error::AppError| log::warn!("Regel ({what}) für Konto {account_id} fehlgeschlagen: {}", e.kind());

    if !p.read.is_empty() {
        if let Err(e) = crate::commands::set_seen(app.clone(), app.state(), p.read.clone(), true).await {
            log_err("gelesen", e);
        }
    }
    if !p.flag.is_empty() {
        if let Err(e) = crate::commands::set_flagged(app.clone(), app.state(), p.flag.clone(), true).await {
            log_err("markieren", e);
        }
    }
    for (target, ids) in p.moves {
        // Nur Ordner desselben Kontos
        let ok = state.db.call(move |c| Ok(db::get_folder(c, target).map(|f| f.account_id == account_id).unwrap_or(false))).await?;
        if !ok {
            continue;
        }
        if let Err(e) = crate::commands::move_messages(app.clone(), app.state(), ids, target).await {
            log_err("verschieben", e);
        }
    }
    if !p.trash.is_empty() {
        if let Err(e) = crate::commands::delete_messages(app.clone(), app.state(), p.trash.clone(), false).await {
            log_err("Papierkorb", e);
        }
    }
    if done > 0 {
        log::info!("Lokale Regeln: {done} Aktionen für Konto {account_id}");
    }
    Ok(done)
}

/// Für den Abgleich: Fehler nur protokollieren.
pub async fn apply_to_new(app: &AppHandle, account_id: i64, ids: Vec<i64>) {
    if let Err(e) = apply(app, account_id, ids).await {
        log::warn!("Lokale Regeln für Konto {account_id} nicht angewendet: {}", e.kind());
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SnoozeDue {
    count: usize,
}

/// Prüft alle 30 Sekunden, ob zurückgestellte Nachrichten fällig sind: Sie erscheinen wieder
/// im Ordner und werden als ungelesen markiert.
pub fn spawn_snooze_watch(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        loop {
            let state = app.state::<AppState>();
            if let Ok(due) = state.db.call(|c| store::due_snoozes(c, db::now())).await {
                if !due.is_empty() {
                    let ids: Vec<i64> = due.iter().map(|(id, _)| *id).collect();
                    let clear = ids.clone();
                    let _ = state.db.call(move |c| store::set_snooze(c, &clear, None)).await;
                    if let Err(e) = crate::commands::set_seen(app.clone(), app.state(), ids.clone(), false).await {
                        log::warn!("Erinnerung: Ungelesen-Markierung fehlgeschlagen: {}", e.kind());
                    }
                    let mut accounts: Vec<i64> = due.iter().map(|(_, a)| *a).collect();
                    accounts.sort_unstable();
                    accounts.dedup();
                    for a in accounts {
                        crate::sync::emit_changed(&app, a, None);
                    }
                    let _ = app.emit("snooze-due", SnoozeDue { count: ids.len() });
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::EmailAddr;

    fn msg(id: i64, from: &str, subject: &str) -> MessageRow {
        MessageRow {
            id,
            account_id: 1,
            folder_id: 10,
            uid: id as u32,
            message_id: None,
            references: None,
            from: EmailAddr { name: "Lena Vogt".into(), address: from.into() },
            to: vec![EmailAddr { name: String::new(), address: "me@example.com".into() }],
            cc: vec![],
            subject: subject.into(),
            date: 0,
            seen: false,
            flagged: false,
            raw: None,
            remote_id: None,
        }
    }

    fn rule(id: i64, field: &str, op: &str, value: &str, action: &str, target: Option<i64>) -> Rule {
        Rule {
            id,
            account_id: None,
            kind: "rule".into(),
            field: field.into(),
            op: op.into(),
            value: value.into(),
            action: action.into(),
            target_folder_id: target,
            enabled: true,
            created_at: 0,
        }
    }

    #[test]
    fn matching_and_plan() {
        let msgs = vec![
            msg(1, "lena@acme.example", "Angebot"),
            msg(2, "news@shop.acme.example", "Rabatt"),
            msg(3, "x@other.example", "Rechnung 42"),
        ];
        let rules = vec![
            rule(1, "domain", "equals", "acme.example", "read", None),
            rule(2, "from", "equals", "news@shop.acme.example", "move", Some(20)),
            rule(3, "subject", "contains", "RECHNUNG", "flag", None),
            rule(4, "subject", "contains", "rechnung", "trash", None),
            rule(5, "from", "contains", "lena vogt", "archive", None),
        ];
        let p = plan(&rules, &msgs);
        assert_eq!(p.read, vec![1, 2]);
        assert_eq!(p.moves.get(&20), Some(&vec![2]));
        assert_eq!(p.flag, vec![3]);
        assert_eq!(p.trash, vec![3]);
        // Nachricht 1: Name passt auf „enthält“; Nachricht 2 wurde vorher verschoben
        assert_eq!(p.archive, vec![1]);
        assert!(!matches(&rule(9, "from", "equals", "lena vogt", "read", None), &msgs[0]));
        let mut off = rule(6, "subject", "contains", "angebot", "trash", None);
        off.enabled = false;
        assert!(plan(&[off], &msgs).trash.is_empty());
    }
}
