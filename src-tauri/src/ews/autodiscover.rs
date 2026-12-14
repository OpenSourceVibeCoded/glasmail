//! Autodiscover (POX) für lokale Exchange-Server: ermittelt die EWS-Adresse aus der
//! E-Mail-Adresse. Geprüft werden die beiden üblichen HTTPS-Adressen der Domäne;
//! DNS-SRV und Active-Directory-SCP werden nicht abgefragt.

use super::EwsClient;
use crate::error::{AppError, AppResult};
use crate::providers;
use crate::xml::{self, Element};

fn request(email: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><Autodiscover xmlns="http://schemas.microsoft.com/exchange/autodiscover/outlook/requestschema/2006"><Request><EMailAddress>{}</EMailAddress><AcceptableResponseSchema>http://schemas.microsoft.com/exchange/autodiscover/outlook/responseschema/2006a</AcceptableResponseSchema></Request></Autodiscover>"#,
        xml::esc(email)
    )
}

enum Outcome {
    Url(String),
    Redirect(String),
    Nothing,
}

fn evaluate(root: &Element) -> Outcome {
    let mut protocols = Vec::new();
    root.find_all("Protocol", &mut protocols);
    for wanted in ["EXCH", "EXPR"] {
        if let Some(url) = protocols
            .iter()
            .filter(|p| p.text_of("Type") == wanted)
            .find_map(|p| p.opt_text("EwsUrl"))
        {
            return Outcome::Url(url);
        }
    }
    if let Some(addr) = root.find("RedirectAddr").map(|e| e.text.trim().to_string()).filter(|s| s.contains('@')) {
        return Outcome::Redirect(addr);
    }
    Outcome::Nothing
}

/// Sucht die EWS-Adresse. Anmeldefehler werden sofort gemeldet; nicht erreichbare
/// Adressen werden übersprungen.
pub async fn discover(email: &str, login: &str, password: &str) -> AppResult<String> {
    let mut address = email.to_string();
    for _ in 0..2 {
        let domain = providers::domain_of(&address)
            .ok_or_else(|| AppError::Validation("Ungültige E-Mail-Adresse.".into()))?;
        let candidates = [
            format!("https://autodiscover.{domain}/autodiscover/autodiscover.xml"),
            format!("https://{domain}/autodiscover/autodiscover.xml"),
        ];
        let mut redirected = None;
        for url in candidates {
            let client = EwsClient::new(&url, login, password)?;
            match client.post(&request(&address)).await {
                Ok((status, text)) if status.is_success() => {
                    let Ok(root) = xml::parse(&text) else { continue };
                    match evaluate(&root) {
                        Outcome::Url(u) => return super::normalize_ews_url(&u),
                        Outcome::Redirect(a) => {
                            redirected = Some(a);
                            break;
                        }
                        Outcome::Nothing => continue,
                    }
                }
                Ok(_) => continue,
                Err(e @ AppError::Auth(_)) => return Err(e),
                Err(_) => continue,
            }
        }
        match redirected {
            Some(a) if a != address => address = a,
            _ => break,
        }
    }
    Err(AppError::Validation(
        "Der Exchange-Server konnte nicht automatisch gefunden werden. Bitte geben Sie die Serveradresse an (z. B. mail.firma.de)."
            .into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ews_url() {
        let x = r#"<Autodiscover xmlns="a"><Response xmlns="b"><Account><Protocol><Type>EXPR</Type><EwsUrl>https://extern.firma.de/EWS/Exchange.asmx</EwsUrl></Protocol>
<Protocol><Type>EXCH</Type><EwsUrl>https://mail.firma.local/EWS/Exchange.asmx</EwsUrl></Protocol></Account></Response></Autodiscover>"#;
        match evaluate(&xml::parse(x).unwrap()) {
            Outcome::Url(u) => assert_eq!(u, "https://mail.firma.local/EWS/Exchange.asmx"),
            _ => panic!("keine URL"),
        }
        let r = r#"<Autodiscover><Response><Account><Action>redirectAddr</Action><RedirectAddr>m@neu.de</RedirectAddr></Account></Response></Autodiscover>"#;
        assert!(matches!(evaluate(&xml::parse(r).unwrap()), Outcome::Redirect(a) if a == "m@neu.de"));
    }
}
