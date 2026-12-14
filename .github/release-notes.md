**Vorabversion (Pre-release):** Glasmail ist noch in Entwicklung und nicht für den produktiven Einsatz gedacht.

Glasmail 0.3.0 bringt Kalender und Kontakte für IMAP-Konten (CalDAV/CardDAV) sowie zehn lokale Komfortfunktionen, darunter Später erinnern, Senden rückgängig machen und eine Datenschutzübersicht.

## Downloads

| System | Datei | Hinweis |
|---|---|---|
| Windows 10/11 | `Glasmail_*_x64-setup.exe` | Empfohlen; Installation ohne Administratorrechte |
| Windows 10/11 | `Glasmail_*_x64_en-US.msi` | MSI-Paket (Installer-Oberfläche englisch) |
| macOS 11+ (Apple Silicon und Intel) | `Glasmail_*_universal.dmg` | Universal-Build |
| Debian, Ubuntu, Mint … | `Glasmail_*_amd64.deb` | `sudo apt install ./Glasmail_*_amd64.deb` |
| Fedora, openSUSE … | `Glasmail-*.x86_64.rpm` | `sudo dnf install ./Glasmail-*.x86_64.rpm` |
| Andere Linux-Distributionen | `Glasmail_*_amd64.AppImage` | `chmod +x` und starten |

Prüfsummen stehen in `SHA256SUMS.txt`. Ein Update über eine vorhandene Installation behält Konten, Nachrichten und gespeicherte Zugangsdaten.

## Erster Start

- **Windows:** Der Installer ist nicht signiert. SmartScreen warnt: „Weitere Informationen“ › „Trotzdem ausführen“.
- **macOS:** Die App ist nur ad-hoc signiert, nicht von Apple notarisiert. Freigeben unter *Systemeinstellungen › Datenschutz & Sicherheit › „Dennoch öffnen“* oder im Terminal: `xattr -dr com.apple.quarantine /Applications/Glasmail.app`
- **Linux:** Zugangsdaten werden über den Secret Service gespeichert (GNOME Keyring oder KWallet mit Secret-Service-Unterstützung).

## Neu in dieser Version

- **Kalender und Kontakte per CalDAV/CardDAV** für IMAP-Konten (z. B. iCloud, GMX oder eigene Server), über „Verbinden“ im Kalender bzw. in den Kontakten. Gmail bleibt vorerst ohne Kalender und Kontakte.
- **Später erinnern:** Eine Nachricht wird in Glasmail ausgeblendet und erscheint zum gewählten Zeitpunkt wieder als ungelesen. Auf dem Server bleibt sie unverändert.
- **Senden rückgängig machen:** Gesendet wird erst nach einer einstellbaren Wartezeit (Aus, 5, 10, 20 oder 30 Sekunden). Bis dahin lässt sich der Versand abbrechen oder sofort auslösen.
- **Anhänge an einem Ort** (Strg+4): alle Anhänge aus allen Konten, nach Dateityp, Konto, Person und Text filterbar, mit Sprung zur Nachricht.
- **Newsletter & Regeln:**
  - Newsletter gesammelt anzeigen, mit „Abmelden“ (öffnet die Abmeldeseite oder bereitet eine Abmelde-Mail vor)
  - Absender stummschalten (neue Mails gelten als gelesen) oder blockieren (neue Mails gehen in den Spam-Ordner)
  - Lokale Regeln wie „Wenn Absender-Domain …, dann in Ordner … verschieben“
- **Schnellaktionen:** Archivieren, Gelesen, Markieren, Verschieben, Löschen oder Später direkt an der Nachricht in der Liste, frei wählbar und optional mit Einzeltasten.
- **Datenschutzübersicht** pro Nachricht: externe Bilder, mutmaßliche Zählpixel, auffällige Links, Tracking-Parameter, SPF/DKIM/DMARC-Ergebnis und riskante Anhangstypen.
- **Identitäten und Signaturen:** mehrere Absenderadressen pro Konto, jeweils mit eigener Signatur.
- **Favoriten:** wichtige Kontakte in der Seitenleiste, mit schnellem Zugriff auf ihre Nachrichten und Anhänge.
- **Suche in natürlicher Sprache:** Angaben wie „die Rechnung von letzter Woche“ oder „von Lena mit PDF“ werden erkannt; die Deutung steht über den Treffern. Regelbasiert, keine KI.
- Markieren per Strg+Umschalt+G.

## Teststand

- CalDAV/CardDAV wurde gegen einen lokalen Radicale-Server getestet, noch nicht gegen iCloud oder GMX.
- Die neuen Komfortfunktionen sind mit Beispieldaten und automatischen Tests geprüft, aber noch nicht gegen echte Postfächer.
- Exchange (lokaler Server) wurde mit 0.2.0 unter Windows mit einem On-Premises-Server erfolgreich getestet; die NTLM-Anmeldung ist zusätzlich gegen die Testwerte der Spezifikation (MS-NLMP) geprüft.
- Windows: E-Mail-Abruf mit einem Gmail-Konto erprobt. GMX und iCloud sind bisher nur bis zur Anmeldung getestet.
- macOS und Linux werden per GitHub Actions gebaut, sind auf diesen Systemen aber noch nicht von Hand getestet.
- Einschränkungen:
  - Zurückstellen, Regeln, Stummschalten und Blockieren wirken nur in Glasmail und nur, solange Glasmail läuft; es werden keine Filter auf dem Server angelegt.
  - „Abmelden“ öffnet nur die Abmeldeseite oder eine vorbereitete Mail; eine Abmeldung im Hintergrund gibt es nicht.
  - Die Datenschutzübersicht ist eine heuristische Prüfung und ersetzt keinen Virenscanner.
  - Zusätzliche Absenderadressen funktionieren nur, wenn der Mailserver das Senden damit erlaubt.
  - Exchange-Konten: Anhänge erscheinen in der Übersicht erst, wenn die Nachricht geladen wurde.
  - Exchange-Server, die nur Kerberos erlauben, werden nicht unterstützt.
  - Kalender und Kontakte werden live vom Server geladen und sind offline nicht verfügbar.
  - Entwürfe nur lokal, Suche nur über geladene Nachrichten, Senden nur als Nur-Text, kein POP3, kein IMAP IDLE.

Mehr in der [README](https://github.com/OpenSourceVibeCoded/glasmail#readme).
