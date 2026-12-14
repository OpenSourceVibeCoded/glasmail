**Vorabversion (Pre-release):** Glasmail ist noch in Entwicklung und nicht für den produktiven Einsatz gedacht.

Glasmail 0.3.1 ist ein kleines Update zu 0.3.0: Ordner lassen sich jetzt anlegen, Nachrichten haben ein Rechtsklickmenü, und Löschen wirkt sofort. Die Neuerungen von 0.3.0 (CalDAV/CardDAV und zehn Komfortfunktionen) stehen in den [Release-Notes zu 0.3.0](https://github.com/OpenSourceVibeCoded/glasmail/releases/tag/v0.3.0).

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

- **Neue Ordner anlegen:** über das Zahnrad am Konto („Neuer Ordner…“) oder per Rechtsklick auf einen Ordner („Neuer Unterordner…“). Der Ordner wird direkt auf dem Mailserver angelegt (IMAP inklusive Gmail, GMX und iCloud sowie Exchange) und erscheint damit auch im Webmail. Umbenennen und Löschen von Ordnern gibt es noch nicht.
- **Rechtsklickmenü auf Nachrichten:** Öffnen sowie alle Schnellaktionen (gelesen/ungelesen, markieren, später erinnern, archivieren, verschieben, löschen), auch per Menütaste oder Umschalt+F10.
- **Sofortiges Löschen:** Löschen, Archivieren und Verschieben nehmen die Nachricht sofort aus der Liste; der Mailserver wird im Hintergrund aktualisiert. Schlägt das fehl, erscheint die Nachricht wieder, zusammen mit einer Fehlermeldung.
- **Sanftere Animationen:** Entfernte Zeilen klappen zu, und der Lesebereich blendet weich ein. Die Windows-Einstellung „Animationen anzeigen: aus“ wird beachtet.

## Teststand

- Ordner anlegen, Rechtsklickmenü und sofortiges Löschen (neu in 0.3.1) sind mit Beispieldaten und automatischen Tests geprüft, aber noch nicht gegen echte Mailserver.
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
