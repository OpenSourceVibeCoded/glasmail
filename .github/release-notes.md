Glasmail gibt es jetzt auch für macOS und Linux. Die Installer werden automatisch von GitHub Actions gebaut.

## Downloads

| System | Datei | Hinweis |
|---|---|---|
| Windows 10/11 | `Glasmail_*_x64-setup.exe` | Empfohlen; Installation ohne Administratorrechte |
| Windows 10/11 | `Glasmail_*_x64_en-US.msi` | MSI-Paket (Installer-Oberfläche englisch) |
| macOS 11+ (Apple Silicon und Intel) | `Glasmail_*_universal.dmg` | Universal-Build |
| Debian, Ubuntu, Mint … | `Glasmail_*_amd64.deb` | `sudo apt install ./Glasmail_*_amd64.deb` |
| Fedora, openSUSE … | `Glasmail-*.x86_64.rpm` | `sudo dnf install ./Glasmail-*.x86_64.rpm` |
| Andere Linux-Distributionen | `Glasmail_*_amd64.AppImage` | `chmod +x` und starten |

Prüfsummen stehen in `SHA256SUMS.txt`.

## Erster Start

- **Windows:** Der Installer ist nicht signiert. SmartScreen warnt: „Weitere Informationen“ › „Trotzdem ausführen“.
- **macOS:** Die App ist nur ad-hoc signiert, nicht von Apple notarisiert. macOS blockiert deshalb den ersten Start.
  - Freigeben unter *Systemeinstellungen › Datenschutz & Sicherheit › „Dennoch öffnen“*.
  - Alternativ im Terminal: `xattr -dr com.apple.quarantine /Applications/Glasmail.app`
- **Linux:** Zugangsdaten werden über den Secret Service gespeichert (GNOME Keyring oder KWallet mit Secret-Service-Unterstützung). Ohne laufenden Schlüsselbund-Dienst kann Glasmail keine Konten speichern.

## Neu in dieser Version

- macOS- und Linux-Versionen:
  - Zugangsdaten landen im jeweiligen Systemspeicher: Schlüsselbund (macOS) bzw. Secret Service (Linux).
  - macOS: native Fensterknöpfe über der Titelleiste. Linux: normaler Fensterrahmen.
  - Der durchscheinende Acrylic-Hintergrund und die Übernahme der Akzentfarbe gibt es weiterhin nur unter Windows; macOS und Linux zeigen deckende Flächen.
- Automatischer Build aller Installer per GitHub Actions

## Teststand

- Die macOS- und Linux-Versionen sind auf diesen Systemen noch nicht von Hand getestet worden. Bitte melden Sie Probleme als Issue.
- Windows: E-Mail-Abruf mit einem Gmail-Konto erprobt. GMX und iCloud sind bisher nur bis zur Anmeldung getestet (Verbindung, TLS, Ablehnung ungültiger Zugangsdaten).
- Einschränkungen wie in 0.1.0:
  - Entwürfe nur lokal
  - Suche nur über geladene Nachrichten
  - Senden nur als Nur-Text
  - kein POP3, kein IMAP IDLE

Mehr in der [README](https://github.com/OpenSourceVibeCoded/glasmail#readme).
