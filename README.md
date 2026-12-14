# Glasmail

This Project is in an Alpha State and will be completlty rewritten when V1.0 releases. Currently the Code is VibeCoded with Time the Code will be changed to Human written Code but this will take Time.

E-Mail-Client für Windows 10 und 11, macOS und Linux. Der Mail-, Konten- und Speicherkern ist in Rust geschrieben, die Desktop-Shell ist Tauri 2 und die Oberfläche React + TypeScript. Bedienung und Anordnung orientieren sich an einem modernen Desktop-Mailprogramm: Konten- und Ordnerleiste, Nachrichtenliste und Lesebereich. Die Optik folgt einem zurückhaltenden „Liquid Glass“-Stil.

> **Stand: Version 0.2.0 (Vorabversion).** Getestet wurden laut [Versionshinweisen](https://github.com/OpenSourceVibeCoded/glasmail/releases):
> - Exchange (lokaler Server) unter Windows erfolgreich mit einem On-Premises-Server; die NTLM-Anmeldung zusätzlich gegen die offiziellen Testwerte aus der Spezifikation (MS-NLMP)
> - unter Windows der E-Mail-Abruf mit einem Gmail-Konto
> - GMX und iCloud bisher nur bis zur Anmeldung: Verbindung, TLS bzw. STARTTLS mit Zertifikatsprüfung und korrekte Erkennung einer abgelehnten Anmeldung für IMAP und SMTP
> - der Build und der Start der App sowie die Unit-Tests (MIME-Parsing, HTML-Bereinigung, Dateinamen, SQLite-Trennung, Nachrichtenaufbau, NTLM usw.)
>
> macOS und Linux werden per GitHub Actions gebaut, sind auf diesen Systemen aber noch nicht von Hand getestet.
>
> Auf `main` gibt es seit 0.2.0 zusätzlich Kalender und Kontakte per CalDAV/CardDAV für IMAP-Konten. Das ist noch in keinem Release enthalten; in 0.2.0 ist es als „Demnächst“ gekennzeichnet.
>
> Siehe [Status](#status).

## Download

Fertige Installer für Windows (`.exe`, `.msi`), macOS (`.dmg`, Universal) und Linux (`.deb`, `.rpm`, `.AppImage`) gibt es unter [Releases](https://github.com/OpenSourceVibeCoded/glasmail/releases).

| Plattform | Zugangsdaten gespeichert in | Fenster |
|---|---|---|
| Windows | Windows-Anmeldeinformationsverwaltung | rahmenlos, Acrylic-Hintergrund, Windows-Akzentfarbe |
| macOS | Schlüsselbund | native Ampelknöpfe über der Titelleiste, deckender Hintergrund |
| Linux | Secret Service (GNOME Keyring oder KWallet) | Fensterrahmen des Desktops, deckender Hintergrund |

macOS und Linux werden per GitHub Actions gebaut, sind auf diesen Systemen aber noch nicht von Hand getestet. Die macOS-App ist nur ad-hoc signiert und nicht notarisiert; beim ersten Start muss sie unter *Systemeinstellungen › Datenschutz & Sicherheit* freigegeben werden.

### Neues Release erstellen

1. Version in `package.json`, `src-tauri/Cargo.toml` und `src-tauri/tauri.conf.json` erhöhen.
2. `.github/release-notes.md` anpassen.
3. Tag pushen: `git tag v0.2.0 && git push origin v0.2.0`

Der Workflow [`.github/workflows/release.yml`](.github/workflows/release.yml) erledigt den Rest:

1. Er legt einen Release-Entwurf an.
2. Er baut parallel auf Windows, macOS und Ubuntu 22.04 und hängt die Installer an.
3. Er erzeugt `SHA256SUMS.txt` und veröffentlicht das Release.

## Starten unter Windows

### Voraussetzungen

| Werkzeug | Zweck | Installation |
|---|---|---|
| Rust (stable, MSVC) | Rust-Kern | `winget install Rustlang.Rustup` |
| Visual Studio 2022 Build Tools mit „Desktopentwicklung mit C++“ | Linker, Windows SDK, SQLite-Kompilierung | `winget install Microsoft.VisualStudio.2022.BuildTools` (Workload *VCTools*) |
| Node.js LTS | Frontend-Build | `winget install OpenJS.NodeJS.LTS` |
| WebView2 Runtime | Anzeige | bei Windows 11 vorinstalliert; der Installer lädt sie bei Bedarf nach |

### Entwicklung

```powershell
git clone https://github.com/OpenSourceVibeCoded/glasmail.git
cd glasmail
npm install
npm run app:dev        # startet Vite und die Tauri-App mit Hot Reload
```

### Release-Build und Installer

```powershell
npm run app:build
```

Ergebnis:

- `src-tauri\target\release\glasmail.exe` (direkt startbar)
- `src-tauri\target\release\bundle\nsis\Glasmail_0.1.0_x64-setup.exe` (Installer)
- `src-tauri\target\release\bundle\msi\Glasmail_0.1.0_x64_en-US.msi` (MSI-Paket; die Installer-Oberfläche ist englisch)

### Checks

```powershell
npm run build                                       # TypeScript-Prüfung + Vite-Build
cd src-tauri
cargo test                                          # Rust-Unit-Tests
cargo test -- --ignored                             # Live-Tests: TLS/STARTTLS + Anmeldeablehnung bei Gmail, GMX, iCloud (Netzwerk nötig)
                                                    # sowie CalDAV/CardDAV gegen einen eigenen Server (GLASMAIL_DAV_URL, _USER, _PASSWORD, _CA; siehe src/dav/live_test.rs)
cargo clippy --all-targets -- -D warnings           # Lints
```

## Status

| Funktion | Stand |
|---|---|
| Einrichtungsassistent: Anbieterwahl, Erkennung über die Domain, manuelle IMAP/SMTP-Konfiguration | implementiert |
| Verbindung (IMAP + SMTP inkl. TLS und Anmeldung) wird **vor** dem Speichern geprüft | implementiert |
| Mehrere Konten | implementiert |
| Ordner (Posteingang, Gesendet, Entwürfe, Archiv, Spam, Papierkorb) über SPECIAL-USE, sonst über übliche Namen | implementiert |
| Nachrichtenliste mit Absender, Betreff, Vorschau, Datum, Ungelesen-, Anhangs- und Beantwortet-Kennzeichnung | implementiert |
| Abgleich: neueste 300 Nachrichten pro Ordner, Nachladen älterer, Flag-Abgleich, Erkennung gelöschter Nachrichten, UIDVALIDITY | implementiert |
| Gelesen/Ungelesen, Verschieben, Archivieren, Löschen (Papierkorb bzw. endgültig mit Rückfrage) | implementiert |
| Antworten, Allen antworten, Weiterleiten (inkl. Originalanhängen), neue Nachricht, Versand per SMTP | implementiert |
| Ablage gesendeter Mails im Ordner „Gesendet“ per IMAP APPEND (nicht bei Gmail, das macht der Server selbst) | implementiert |
| Lokale Entwürfe (automatisch gespeichert) | implementiert, **nur lokal**, kein Abgleich mit dem Entwürfe-Ordner des Servers |
| Suche nach Absender, Betreff und Inhalt | implementiert, **lokal** über bereits geladene Nachrichten (Inhalt nur, wenn die Nachricht geladen wurde). Versteht einfache deutsche Angaben wie „die Rechnung von letzter Woche“ (regelbasiert, keine KI; nur auf `main`) |
| Anhänge anzeigen und über den Windows-Speichern-Dialog sichern; Dateien anhängen | implementiert |
| HTML-Mails sicher anzeigen, externe Bilder nur auf Klick | implementiert |
| Heller/dunkler Modus; rahmenloses Fenster mit eigener Titelleiste; Acrylic-Hintergrund (Windows 11 ab Build 22523, sonst Mica bzw. unter Windows 10 deckend); Windows-Akzentfarbe | implementiert. Die Snap-Layouts beim Überfahren des Maximieren-Knopfs fehlen bei eigener Titelleiste; Win+Pfeiltasten und Ziehen an den Bildschirmrand funktionieren. |
| Gmail per OAuth 2.0 (XOAUTH2) | implementiert, braucht eine eigene Google-Client-ID (siehe unten). E-Mail-Abruf mit einem Gmail-Konto unter Windows erprobt |
| Gmail per App-Passwort | implementiert. E-Mail-Abruf mit einem Gmail-Konto unter Windows erprobt |
| GMX (IMAP/SMTP, TLS) | implementiert, nur bis zur Anmeldung getestet |
| iCloud (app-spezifisches Passwort) | implementiert, nur bis zur Anmeldung getestet |
| POP3 | **nicht implementiert.** Ohne serverseitige Ordner und Statusabgleich wäre keine saubere Synchronisierung möglich; der Assistent weist darauf hin. |
| HTML-Editor beim Verfassen | nicht implementiert, es werden Nur-Text-Mails gesendet |
| IMAP IDLE (Push) | nicht implementiert; Abgleich alle 5 Minuten sowie mit F5/F9 |
| Exchange lokal (2013/2016/2019/SE) über EWS: E-Mail, Kalender, Kontakte | implementiert, unter Windows mit einem On-Premises-Server erfolgreich getestet (siehe „Exchange (lokaler Server)“) |
| Kalender (Tag/Arbeitswoche/Woche/Monat, Termine anlegen/ändern/löschen, Besprechungen zu-/absagen) | implementiert für Exchange-Konten (seit 0.2.0) und IMAP-Konten mit CalDAV (nur auf `main`, noch in keinem Release); Daten werden live geladen, kein Offline-Speicher |
| Kontakte (eigene Kontakte bearbeiten, Firmenadressbuch durchsuchen) | implementiert für Exchange-Konten (seit 0.2.0) und IMAP-Konten mit CardDAV (nur auf `main`, noch in keinem Release; Firmenadressbuch nur Exchange); live, kein Offline-Speicher |
| Kalender/Kontakte per CalDAV/CardDAV für IMAP-Konten (iCloud, GMX, andere Server) | implementiert auf `main`, **noch in keinem Release** (in 0.2.0 als „Demnächst“ gekennzeichnet); **gegen einen lokalen Radicale-Server getestet, noch nicht gegen iCloud oder GMX** (siehe „Kalender und Kontakte per CalDAV/CardDAV“) |
| Kalender/Kontakte für Gmail-Konten | **Demnächst** – in der Oberfläche als solches gekennzeichnet, nicht implementiert |
| Microsoft 365 / Outlook.com (Microsoft Graph, OAuth) | **Demnächst** – im Assistenten sichtbar, aber nicht auswählbar |
| Später erinnern, Senden rückgängig machen, Anhangsübersicht, Newsletter & Absender, lokale Regeln, Schnellaktionen, Datenschutzübersicht, Identitäten & Signaturen, Favoriten | implementiert auf `main`, **noch in keinem Release**; nur mit Beispieldaten und automatischen Tests geprüft, noch nicht gegen echte Postfächer (siehe „Lokale Komfortfunktionen“) |
| Mehrfachauswahl in der Liste | nicht implementiert |
| Code-Signatur der Installer | nicht eingerichtet (SmartScreen warnt beim ersten Start) |

## Lokale Komfortfunktionen

Alle folgenden Funktionen speichern und verarbeiten ihre Daten nur in der lokalen Datenbank auf diesem PC. Aktionen, die den Server betreffen (verschieben, als gelesen markieren, löschen), werden genauso ausgeführt wie von Hand.

| Funktion | Verhalten und Grenzen |
|---|---|
| Später erinnern | Blendet eine Nachricht nur in Glasmail aus; zum gewählten Zeitpunkt erscheint sie wieder als ungelesen. Auf dem Server bleibt sie unverändert, andere Mailprogramme zeigen sie weiter an. Ist Glasmail zum Zeitpunkt geschlossen, erscheint sie beim nächsten Start. |
| Senden rückgängig machen | Die Nachricht wird zuerst als lokaler Entwurf gespeichert und erst nach der eingestellten Wartezeit (Aus, 5, 10, 20 oder 30 s; Standard 10 s) gesendet. „Rückgängig“ öffnet sie wieder im Editor. Wird Glasmail in der Wartezeit beendet, wird sie nicht gesendet und bleibt unter „Lokale Entwürfe“. |
| Anhänge (Strg+4) | Kontenübergreifende Liste aller Anhänge, nach Dateityp, Konto, Person und Text filterbar, mit Sprung zur Nachricht. IMAP-Konten: verzeichnet über BODYSTRUCTURE beim Abgleich. Exchange-Konten: erst, wenn der Nachrichteninhalt geladen wurde. Papierkorb und Spam sind ausgenommen. |
| Newsletter & Regeln | Newsletter werden an den Kopfzeilen `List-Unsubscribe`/`List-Id` erkannt. „Abmelden“ öffnet die angegebene Abmeldeseite (nur `https:`) im Browser oder bereitet eine Abmelde-E-Mail vor, die erst nach Klick auf „Senden“ verschickt wird; ein automatischer Abmelde-Aufruf im Hintergrund findet nicht statt. Stummschalten markiert neue Nachrichten des Absenders als gelesen, Blockieren verschiebt sie in den Spam-Ordner. |
| Lokale Regeln | „Wenn Absender/Empfänger/Betreff/Domain … dann gelesen/markieren/verschieben/archivieren/Spam/Papierkorb“. Gelten für neu eintreffende Nachrichten im Posteingang, **nur solange Glasmail läuft**, und lassen sich von Hand auf den Posteingang anwenden. Keine serverseitigen Filter (Sieve o. ä.). |
| Schnellaktionen | Bis zu vier Aktionen (Archivieren, Gelesen, Markieren, Verschieben, Löschen, Später) beim Überfahren einer Nachricht, wählbar unter „Ansicht“; optional mit Einzeltasten. |
| Datenschutzübersicht | Zeigt pro Nachricht externe Bilder, mutmaßliche Zählpixel, Links mit abweichendem Ziel, Linkkürzer, IP-Adressen oder Punycode, Tracking-Parameter, SPF/DKIM/DMARC-Ergebnisse des empfangenden Servers und riskante Anhangstypen. Heuristisch und ohne Netzwerkzugriff; kein Virenscanner. |
| Identitäten & Signaturen | Mehrere Absenderadressen pro Konto mit eigener Signatur (Kontomenü → „Identitäten & Signaturen…“). Der Mailserver muss das Senden mit der Adresse erlauben (Alias bzw. „Senden als“), sonst lehnt er die Nachricht ab. |
| Favoriten | Wichtige Absender per Stern im Lesebereich markieren; in der Seitenleiste lassen sich alle Nachrichten von und an die Person sowie ihre Anhänge öffnen. |
| Suche in natürlicher Sprache | Regelbasierte Deutung deutscher Angaben (z. B. „gestern“, „letzte Woche“, „im März“, „von Ben“, „mit PDF“, „ungelesen“); die erkannte Deutung wird über den Treffern angezeigt. Keine KI, alles lokal. |

## Anbieter

Die Servereinstellungen stehen ausschließlich in `src-tauri/src/providers.rs`, getrennt von der allgemeinen Protokolllogik:

| Anbieter | IMAP | SMTP | Anmeldung |
|---|---|---|---|
| Gmail | imap.gmail.com:993 SSL/TLS | smtp.gmail.com:465 SSL/TLS | OAuth 2.0 (XOAUTH2) oder App-Passwort |
| GMX (.de/.net/.at/.ch) | imap.gmx.net:993 SSL/TLS | mail.gmx.net:587 STARTTLS | Passwort; „POP3/IMAP Abruf“ muss im GMX-Postfach aktiviert sein |
| GMX (.com) | imap.gmx.com:993 SSL/TLS | mail.gmx.com:587 STARTTLS | Passwort |
| iCloud Mail | imap.mail.me.com:993 SSL/TLS | smtp.mail.me.com:587 STARTTLS | app-spezifisches Passwort; IMAP-Benutzername erst ohne, dann mit Domain |
| Andere | manuell | manuell | Passwort (PLAIN/LOGIN), nur über SSL/TLS oder STARTTLS |
| Exchange (lokal) | – | – | EWS über HTTPS; NTLMv2 (auch per „Negotiate“) oder Basic |

### Kalender und Kontakte per CalDAV/CardDAV

> Nur auf `main`, noch in keinem Release enthalten. In 0.2.0 ist die Funktion als „Demnächst“ gekennzeichnet.

IMAP-Konten mit Passwort lassen sich in der Kalender- bzw. Kontaktansicht mit „Verbinden“ um CalDAV und CardDAV ergänzen. Es gelten dieselben Zugangsdaten wie für E-Mail (Benutzername: die E-Mail-Adresse).

| Anbieter | CalDAV | CardDAV | Hinweis |
|---|---|---|---|
| iCloud | https://caldav.icloud.com/ | https://contacts.icloud.com/ | app-spezifisches Passwort |
| GMX (.de/.net/.at/.ch) | https://caldav.gmx.net/ | https://carddav.gmx.net/ | |
| GMX (.com) | https://caldav.gmx.com/ | https://carddav.gmx.com/ | |
| Andere | `https://<Domain der Adresse>/` mit `/.well-known/caldav` bzw. `/.well-known/carddav` | ebenso | oder Adressen von Hand angeben |
| Gmail | – | – | **Demnächst**: Google erlaubt CalDAV/CardDAV nur mit zusätzlichen OAuth-Berechtigungen |

- **Ermittlung:** nach RFC 6764 über `current-user-principal` und `calendar-home-set` bzw. `addressbook-home-set`. Angezeigt werden alle Kalender (mit Terminen) und alle Adressbücher.
- **Anmeldung:** nur HTTP Basic über HTTPS. Weiterleitungen werden höchstens sechsmal und nur innerhalb derselben Domain verfolgt, damit Zugangsdaten nie an fremde Server gehen.
- **Kalender:**
  - Serien (RRULE, Ausnahmen, geänderte Vorkommen) werden angezeigt.
  - Bearbeiten lassen sich nur Einzeltermine ohne Teilnehmer. Löschen eines Serientermins löscht die ganze Serie; die Oberfläche weist darauf hin.
  - Einladungen verschicken und beantworten ist per CalDAV nicht möglich.
- **Kontakte:** Beim Bearbeiten bleiben unbekannte Felder (Fotos, Geburtstag, Fax, eigene Beschriftungen) erhalten. Kontaktgruppen sind nur lesbar.
- **Gleichzeitige Änderungen:** Gespeichert wird nur, wenn sich der Eintrag auf dem Server seit dem Öffnen nicht geändert hat (ETag); sonst kommt die Bitte, neu zu laden.
- **Getestet:** gegen Radicale 3.9 (lokal, TLS). Noch nicht gegen iCloud, GMX oder andere Server.

### Exchange (lokaler Server)

Glasmail spricht lokale Exchange-Server über die Exchange-Webdienste (EWS, `https://<server>/EWS/Exchange.asmx`) an.

- **Serveradresse:** Bleibt das Feld leer, wird sie per Autodiscover (POX) unter `https://autodiscover.<domain>/autodiscover/autodiscover.xml` und `https://<domain>/autodiscover/autodiscover.xml` ermittelt. DNS-SRV-Einträge und die Active-Directory-Suche (SCP) werden nicht ausgewertet; dann den Server von Hand eintragen.
- **Anmeldung:** NTLMv2 (eigene Implementierung nach MS-NLMP, inkl. Kanalbindung für *Extended Protection*, die ab Exchange 2019 CU14 standardmäßig aktiv ist) oder Basic, je nachdem, was der Server anbietet. Benutzername als `DOMÄNE\Benutzer` oder `benutzer@firma.de`. **Nur-Kerberos-Server werden nicht unterstützt**; Glasmail meldet das.
- **TLS:** Das Serverzertifikat wird regulär über den Zertifikatsspeicher des Systems geprüft. Interne Zertifizierungsstellen müssen dort als vertrauenswürdig eingetragen sein.
- **E-Mail:** Ordner, Abgleich (gleiches Fenster-Prinzip wie bei IMAP), Gelesen/Ungelesen, Verschieben, Löschen, Senden (Kopie in „Gesendete Elemente“ legt der Server ab). Unterhaltungen werden bei Exchange-Konten nur über den Betreff gruppiert.
- **Kalender:** Serien werden angezeigt; neue Termine sind immer Einzeltermine, Änderungen an einem Serientermin betreffen nur dieses Vorkommen.
- **Getestet:** unter Windows erfolgreich mit einem On-Premises-Exchange-Server. Die NTLM-Anmeldung ist zusätzlich gegen die offiziellen Testwerte aus der Spezifikation (MS-NLMP) geprüft.

### Gmail mit OAuth einrichten

Google verlangt für den IMAP/SMTP-Zugriff per OAuth den Scope `https://mail.google.com/`. Glasmail bringt **keine** eigene Client-ID mit.

1. Unter <https://console.cloud.google.com/> ein Projekt anlegen und die **Gmail API** aktivieren.
2. Den **OAuth-Zustimmungsbildschirm** konfigurieren (Typ „Extern“, Status „Testing“) und die eigene Google-Adresse als **Testnutzer** eintragen.
3. Unter *Anmeldedaten* eine **OAuth-Client-ID** vom Typ **Desktop-App** erstellen.
4. Im Assistenten von Glasmail „Gmail“ › „Mit Google anmelden“ wählen und Client-ID und Client-Secret eintragen. Die Client-ID landet in `%APPDATA%\app.glasmail.desktop\settings.json`, das Secret in der Windows-Anmeldeinformationsverwaltung.
5. „Im Browser bei Google anmelden“ startet den Standardbrowser (Authorization Code + PKCE, Weiterleitung an `127.0.0.1` auf einem zufälligen Port).

Im Testing-Modus können Refresh-Tokens nach 7 Tagen ablaufen. Glasmail meldet das dann als Anmeldefehler; das Konto muss danach neu eingerichtet werden.

Ohne OAuth geht es auch mit einem **App-Passwort** (Voraussetzung: Bestätigung in zwei Schritten ist aktiv).

## Architektur

```
src/                     React-Oberfläche (keinerlei Netzwerkzugriff, keine Zugangsdaten im State)
  api.ts                 typisierte Aufrufe der Tauri-Kommandos
  components/            Sidebar, MessageList, ReadingPane, HtmlFrame, Composer, SetupWizard
src-tauri/src/
  commands.rs            validierte Tauri-Kommandos (einzige Schnittstelle zur UI)
  providers.rs           Anbieter-Presets, Erkennung, Host-/Port-Validierung
  dav/                   CalDAV/CardDAV: Ermittlung, iCalendar (inkl. Serien), vCard
  ews/                   Exchange-Webdienste (EWS, NTLMv2, Autodiscover)
  imap.rs                anbieterunabhängiger IMAP-Client, Verbindungspool (eine Sitzung pro Konto)
  smtp.rs                SMTP-Submission und Aufbau der MIME-Nachricht
  oauth.rs               Google OAuth 2.0 (PKCE, Loopback), Token-Erneuerung
  secrets.rs             Windows-Anmeldeinformationsverwaltung
  db.rs                  SQLite-Schema und -Zugriffe
  sync.rs                Abgleich, Verbindungsaufbau mit gespeicherten Zugangsdaten, Ereignisse an die UI
  mime.rs                MIME-Auswertung (Kopfzeilen, Text, HTML, Anhänge)
  sanitize.rs            HTML-Bereinigung
  util.rs                modified UTF-7, sichere Dateinamen, UID-Mengen, Empfängerlisten
```

Netzwerkzugriffe laufen asynchron auf der tokio-Laufzeit von Tauri. SQLite-Zugriffe laufen über `spawn_blocking`, sodass der UI-Thread nie blockiert. Die UI erfährt Änderungen über die Ereignisse `mail-changed`, `sync-status` und `setup-progress`.

### Bibliotheken (Auswahl und Begründung)

| Bereich | Crate | Warum |
|---|---|---|
| IMAP | `async-imap` 0.10 (runtime-tokio) | asynchron, gepflegt (u. a. von Delta Chat genutzt), unterstützt AUTHENTICATE (XOAUTH2), MOVE, UIDPLUS, APPEND, STATUS |
| TLS | `native-tls` / `tokio-native-tls` | nutzt unter Windows SChannel und den Windows-Zertifikatspeicher; reguläre Ketten- und Hostnamenprüfung, mindestens TLS 1.2 |
| SMTP | `lettre` 0.11 (tokio1-native-tls) | etablierter SMTP-Client mit SSL/TLS, STARTTLS, PLAIN/LOGIN/XOAUTH2; Bcc landet nicht in den Kopfzeilen |
| MIME | `mail-parser` 0.11 | robuster RFC-5322/MIME-Parser ohne Abhängigkeiten, Zeichensätze und Kodierungen |
| HTML | `ammonia` 4 | Positivlisten-Sanitizer auf Basis von html5ever |
| OAuth | `oauth2` 5 | Standard-Crate für OAuth 2.0 inkl. PKCE |
| SQLite | `rusqlite` 0.32 (bundled) | synchron, ausgereift; gebündeltes SQLite vermeidet System-DLLs |
| Geheimnisse | `keyring` 3 (windows-native) | Windows-Anmeldeinformationsverwaltung (Credential Manager) |
| Serientermine | `rrule` 0.14, `chrono-tz` 0.10 | RFC-5545-Wiederholungsregeln mit Zeitzonen (inkl. Sommerzeitwechsel) |

## Sicherheit und Datenschutz

- **Zugangsdaten:** Passwörter, OAuth-Refresh-Tokens und das Google-Client-Secret liegen ausschließlich in der Windows-Anmeldeinformationsverwaltung (Dienstname „Glasmail“). Access-Tokens werden nur im Arbeitsspeicher gehalten. Die Oberfläche sieht Passwörter nur einmal bei der Eingabe; Tokens erreichen sie nie.
- **Lokale Daten:** `%LOCALAPPDATA%\app.glasmail.desktop\mail.db` (SQLite, WAL). Konten, Ordner, Nachrichten und Entwürfe sind über Fremdschlüssel mit `ON DELETE CASCADE` getrennt. Die App-Einstellungen liegen in `%APPDATA%\app.glasmail.desktop\`. Die Datenbank ist nicht zusätzlich verschlüsselt; sie liegt im Benutzerprofil.
- **Netzwerk:** nur SSL/TLS oder STARTTLS (bei STARTTLS verpflichtend), Zertifikate werden regulär geprüft. Ein unverschlüsselter Modus wird nicht angeboten.
- **HTML-Mails:**
  - Sie werden in Rust mit ammonia bereinigt: keine Skripte, Event-Handler, Formulare, iframes oder `javascript:`-Links.
  - Die Anzeige läuft in einem `sandbox`-iframe ohne `allow-scripts`, mit eigener Content-Security-Policy (`default-src 'none'`).
  - Externe Bilder werden erst nach Klick auf „Bilder laden“ geladen. Eingebettete `cid:`-Bilder werden lokal aufgelöst.
  - Links öffnen nur über ein Rust-Kommando im Standardbrowser, und nur bei http/https.
- **Anhänge:**
  - Speichern geht nur über den Windows-Dialog „Speichern unter“.
  - Der Dateiname wird bereinigt: keine Pfadanteile, keine reservierten Namen wie `CON`/`NUL`, keine Steuer- oder Bidi-Zeichen, höchstens 150 Zeichen.
  - Anhänge werden nicht automatisch geöffnet.
- **Logs:** `%LOCALAPPDATA%\app.glasmail.desktop\logs\`. Protokolliert werden nur Kontonummern, Fehlerarten und Ereignisse, keine Adressen, Inhalte, Passwörter oder Tokens. Fremdbibliotheken sind auf Warnungen beschränkt.
- **Tauri-Berechtigungen:** Das Frontend darf außer den eigenen Kommandos nur Bestätigungsdialoge anzeigen. Dateisystem-, Shell- und HTTP-Plugins sind nicht freigegeben.

## Tastenkürzel

| Kürzel | Aktion |
|---|---|
| Strg+1 / Strg+2 / Strg+3 | E-Mail / Kalender / Kontakte |
| Strg+N | Neue E-Mail |
| Strg+R / Strg+Umschalt+R | Antworten / Allen antworten |
| Strg+F | Weiterleiten |
| Strg+Q / Strg+U | Als gelesen / ungelesen markieren |
| Entf | Löschen |
| ↑ / ↓ | Vorherige / nächste Nachricht |
| Strg+E | Suche |
| F5 / F9 | Senden/Empfangen (alle Konten abgleichen) |
| Strg+Eingabe | Senden (im Verfassen-Fenster) |
| Strg+S | Entwurf speichern (im Verfassen-Fenster) |
| Esc | Verfassen schließen (Entwurf bleibt lokal erhalten) / Suche leeren |

## Lizenz

Glasmail steht unter der [GNU General Public License v3.0 oder neuer](LICENSE). Abgeleitete Werke müssen ebenfalls unter der GPL veröffentlicht werden. Weitere Aenderungen folgen.
