Glasmail 0.2.0 bringt Exchange für lokale Server mit E-Mail, Kalender und Kontakten sowie frei anpassbare Ansichten.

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

- **Exchange (lokaler Server)** für Exchange 2013, 2016, 2019 und Subscription Edition über die Exchange-Webdienste (EWS):
  - Einrichtung mit Benutzername (`DOMÄNE\Benutzer` oder `benutzer@firma.de`); die Serveradresse wird per Autodiscover gefunden oder von Hand eingetragen.
  - Anmeldung per **NTLMv2** (auch mit *Extended Protection*) oder Basic, über HTTPS mit regulärer Zertifikatsprüfung.
  - E-Mail: Ordner, Abgleich, Gelesen/Ungelesen, Verschieben, Löschen und Senden; die Kopie in „Gesendete Elemente“ legt der Server ab.
- **Kalender** (für Exchange-Konten):
  - Ansichten Tag, Arbeitswoche, Woche und Monat
  - Termine anlegen, ändern und löschen, mit Ort, Erinnerung, Status und Teilnehmern
  - Besprechungsanfragen zusagen, mit Vorbehalt zusagen oder absagen
- **Kontakte** (für Exchange-Konten):
  - Eigene Kontakte anlegen, bearbeiten und löschen
  - Firmenadressbuch durchsuchen
  - Direkt eine E-Mail an einen Kontakt schreiben
- Neue **Bereichsleiste** links für E-Mail, Kalender und Kontakte (Strg+1, Strg+2, Strg+3).
- **Anpassbare Ansichten** wie in Outlook und Evolution (Knopf „Ansicht“):
  - Vorlagen Kompakt, Einzeln, Klassisch und Vorschau
  - Lesebereich rechts, unten oder aus; bei „aus“ öffnet ein Doppelklick die Nachricht
  - Nachrichtenliste mehrzeilig oder in Spalten: Spalten ein- und ausblenden, in der Breite ziehen, per Klick sortieren
  - Sortieren nach Datum, Von, An, Betreff, Größe, Markierung, Anlage oder Ungelesen
  - Filter: alle, ungelesen, markiert, mit Anlage
  - Gruppen (z. B. „Heute“, „Gestern“) und Unterhaltungen, beides ein- und ausklappbar
  - Dichte, Zeilen der Textvorschau, Textgröße, Absenderbilder, Beschriftungen der Befehlsleiste und Statusleiste einstellbar
  - Sortierung und Filter merkt sich Glasmail pro Ordner, auf Wunsch für alle Ordner gleich
- **Demnächst**, in der App als solches gekennzeichnet und noch ohne Funktion:
  - Microsoft 365 / Outlook.com (Microsoft Graph)
  - Kalender und Kontakte für IMAP-Konten über CalDAV/CardDAV (z. B. iCloud, GMX, Google)

## Teststand

- Exchange (lokaler Server) wurde unter Windows mit einem On-Premises-Server erfolgreich getestet.
- Die NTLM-Anmeldung ist zusätzlich gegen die offiziellen Testwerte aus der Spezifikation (MS-NLMP) geprüft.
- Windows: E-Mail-Abruf mit einem Gmail-Konto erprobt. GMX und iCloud sind bisher nur bis zur Anmeldung getestet.
- macOS und Linux werden per GitHub Actions gebaut, sind auf diesen Systemen aber noch nicht von Hand getestet.
- Einschränkungen:
  - Exchange-Server, die nur Kerberos erlauben, werden nicht unterstützt.
  - Neue Termine sind immer Einzeltermine; Änderungen an einem Serientermin betreffen nur dieses Vorkommen.
  - Kalender und Kontakte werden live vom Server geladen und sind offline nicht verfügbar.
  - Entwürfe nur lokal, Suche nur über geladene Nachrichten, Senden nur als Nur-Text, kein POP3, kein IMAP IDLE.

Mehr in der [README](https://github.com/OpenSourceVibeCoded/glasmail#readme).
