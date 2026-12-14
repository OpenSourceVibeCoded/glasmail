# Glasmail

This project is in an alpha state and will be completely rewritten for v1.0. The code is currently vibe-coded; over time it will be replaced with human-written code, but that will take a while.

Email client for Windows 10 and 11, macOS and Linux. The mail, account and storage core is written in Rust, the desktop shell is Tauri 2 and the interface is React + TypeScript. Layout and handling follow a modern desktop email program: account and folder pane, message list and reading pane. The look follows a restrained "Liquid Glass" style.

Website: <https://opensourcevibecoded.github.io/glasmail/>

> **Status: version 0.3.1 (pre-release).** According to the [release notes](https://github.com/OpenSourceVibeCoded/glasmail/releases), the following has been tested:
> - Exchange (on-premises server) on Windows, successfully against an on-premises server; NTLM sign-in additionally against the official test values from the specification (MS-NLMP)
> - fetching email with a Gmail account on Windows
> - GMX and iCloud only up to sign-in so far: connection, TLS or STARTTLS with certificate validation, and correct detection of a rejected sign-in for IMAP and SMTP
> - building and starting the app, and the unit tests (MIME parsing, HTML sanitizing, file names, SQLite separation, message building, NTLM etc.)
> - CalDAV/CardDAV (new in 0.3.0) against a local Radicale server, not yet against iCloud or GMX
> - the local convenience features (new in 0.3.0) only with sample data and automated tests, not yet against real mailboxes
> - creating folders, the right-click menu and instant deleting (new in 0.3.1) only with sample data and automated tests, not yet against real mail servers
>
> macOS and Linux are built with GitHub Actions but have not been tested by hand on those systems yet.
>
> See [Status](#status).

## Download

Ready-made installers for Windows (`.exe`, `.msi`), macOS (`.dmg`, Universal) and Linux (`.deb`, `.rpm`, `.AppImage`) are available under [Releases](https://github.com/OpenSourceVibeCoded/glasmail/releases).

| Platform | Credentials stored in | Window |
|---|---|---|
| Windows | Windows Credential Manager | frameless, Acrylic background, Windows accent color |
| macOS | Keychain | native traffic-light buttons over the title bar, opaque background |
| Linux | Secret Service (GNOME Keyring or KWallet) | desktop window frame, opaque background |

macOS and Linux are built with GitHub Actions but have not been tested by hand on those systems yet. The macOS app is only ad-hoc signed and not notarized; on first launch it has to be allowed under *System Settings › Privacy & Security*.

### Creating a new release

1. Bump the version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`.
2. Update `.github/release-notes.md`.
3. Push a tag: `git tag v0.3.1 && git push origin v0.3.1`

The workflow [`.github/workflows/release.yml`](.github/workflows/release.yml) does the rest:

1. It creates a draft release.
2. It builds on Windows, macOS and Ubuntu 22.04 in parallel and attaches the installers.
3. It generates `SHA256SUMS.txt` and publishes the release.

The [website](https://opensourcevibecoded.github.io/glasmail/) reads the version, file names, new features and test status from the latest release. For that, the release notes need the sections `## Neu in dieser Version` (or `## What's new`) and `## Teststand` (or `## Testing`).

## Running on Windows

### Prerequisites

| Tool | Purpose | Installation |
|---|---|---|
| Rust (stable, MSVC) | Rust core | `winget install Rustlang.Rustup` |
| Visual Studio 2022 Build Tools with "Desktop development with C++" | linker, Windows SDK, SQLite compilation | `winget install Microsoft.VisualStudio.2022.BuildTools` (workload *VCTools*) |
| Node.js LTS | frontend build | `winget install OpenJS.NodeJS.LTS` |
| WebView2 Runtime | rendering | preinstalled on Windows 11; the installer downloads it if needed |

### Development

```powershell
git clone https://github.com/OpenSourceVibeCoded/glasmail.git
cd glasmail
npm install
npm run app:dev        # starts Vite and the Tauri app with hot reload
```

### Release build and installers

```powershell
npm run app:build
```

Output:

- `src-tauri\target\release\glasmail.exe` (runs directly)
- `src-tauri\target\release\bundle\nsis\Glasmail_<version>_x64-setup.exe` (installer)
- `src-tauri\target\release\bundle\msi\Glasmail_<version>_x64_en-US.msi` (MSI package)

### Checks

```powershell
npm run build                                       # TypeScript check + Vite build
cd src-tauri
cargo test                                          # Rust unit tests
cargo test -- --ignored                             # live tests: TLS/STARTTLS + sign-in rejection at Gmail, GMX, iCloud (network required)
                                                    # plus CalDAV/CardDAV against your own server (GLASMAIL_DAV_URL, _USER, _PASSWORD, _CA; see src/dav/live_test.rs)
cargo clippy --all-targets -- -D warnings           # lints
```

## Status

| Feature | Status |
|---|---|
| Setup wizard: provider choice, detection from the domain, manual IMAP/SMTP configuration | implemented |
| Connection (IMAP + SMTP incl. TLS and sign-in) is checked **before** saving | implemented |
| Multiple accounts | implemented |
| Folders (Inbox, Sent, Drafts, Archive, Spam, Trash) via SPECIAL-USE, otherwise via common names | implemented |
| Creating folders and subfolders on the server (IMAP CREATE, then SUBSCRIBE), from the account menu or by right-clicking a folder | implemented since 0.3.1, so far only tested with sample data, not against real mail servers. Renaming and deleting folders is not implemented. |
| Right-click menu on messages: open, read/unread, flag, snooze, archive, move, delete (the same actions as the hover buttons) | implemented since 0.3.1 |
| Message list with sender, subject, preview, date, unread, attachment and replied indicators | implemented |
| Sync: newest 300 messages per folder, loading older ones, flag sync, detection of deleted messages, UIDVALIDITY | implemented |
| Read/unread, move, archive, delete (to Trash, or permanently after confirmation) | implemented |
| Reply, reply all, forward (incl. original attachments), new message, sending via SMTP | implemented |
| Storing sent mail in the "Sent" folder via IMAP APPEND (not for Gmail, where the server does it) | implemented |
| Local drafts (saved automatically) | implemented, **local only**, not synced with the server's Drafts folder |
| Search by sender, subject and content | implemented, **local** over messages already loaded (content only if the message has been loaded). Understands simple German phrases such as „die Rechnung von letzter Woche“ (rule-based, no AI; since 0.3.0) |
| Viewing attachments and saving them via the Windows save dialog; attaching files | implemented |
| Displaying HTML mail safely, external images only on click | implemented |
| Light/dark mode; frameless window with custom title bar; Acrylic background (Windows 11 from build 22523, otherwise Mica, or opaque on Windows 10); Windows accent color | implemented. The Snap Layouts flyout on hovering the maximize button is missing with the custom title bar; Win+arrow keys and dragging to the screen edge work. |
| Gmail via OAuth 2.0 (XOAUTH2) | implemented, needs your own Google client ID (see below). Fetching email with a Gmail account tried on Windows |
| Gmail via app password | implemented. Fetching email with a Gmail account tried on Windows |
| GMX (IMAP/SMTP, TLS) | implemented, only tested up to sign-in |
| iCloud (app-specific password) | implemented, only tested up to sign-in |
| POP3 | **not implemented.** Without server-side folders and status sync, clean synchronization would not be possible; the wizard points this out. |
| HTML editor when composing | not implemented, plain-text mail is sent |
| IMAP IDLE (push) | not implemented; sync every 5 minutes and with F5/F9 |
| Exchange on-premises (2013/2016/2019/SE) via EWS: mail, calendar, contacts | implemented, tested successfully on Windows with an on-premises server (see "Exchange (on-premises server)") |
| Calendar (day/work week/week/month, create/edit/delete events, accept/decline meetings) | implemented for Exchange accounts (since 0.2.0) and IMAP accounts with CalDAV (since 0.3.0); data is loaded live, no offline storage |
| Contacts (edit your own contacts, search the company directory) | implemented for Exchange accounts (since 0.2.0) and IMAP accounts with CardDAV (since 0.3.0; company directory Exchange only); live, no offline storage |
| Calendar/contacts via CalDAV/CardDAV for IMAP accounts (iCloud, GMX, other servers) | implemented since 0.3.0; **tested against a local Radicale server, not yet against iCloud or GMX** (see "Calendar and contacts via CalDAV/CardDAV") |
| Calendar/contacts for Gmail accounts | **Coming soon** – marked as such in the interface, not implemented |
| Microsoft 365 / Outlook.com (Microsoft Graph, OAuth) | **Coming soon** – visible in the wizard but not selectable |
| Snooze, undo send, attachments overview, newsletters & senders, local rules, quick actions, privacy overview, identities & signatures, favourites | implemented since 0.3.0; checked only with sample data and automated tests, not yet against real mailboxes (see “Local convenience features”) |
| Multiple selection in the list | not implemented |
| Code signing of the installers | not set up (SmartScreen warns on first launch) |

## Local convenience features

All of the following features store and process their data only in the local database on this PC. Actions that affect the server (move, mark as read, delete) are carried out exactly as if done by hand.

| Feature | Behaviour and limits |
|---|---|
| Snooze | Hides a message in Glasmail only; at the chosen time it reappears as unread. The message is unchanged on the server, so other mail apps keep showing it. If Glasmail is closed at that time, the message reappears on the next start. |
| Undo send | The message is first saved as a local draft and only sent after the configured delay (off, 5, 10, 20 or 30 s; default 10 s). “Rückgängig” (undo) reopens it in the editor. If Glasmail is closed during the delay, nothing is sent and the message stays under “Lokale Entwürfe”. |
| Attachments (Ctrl+4) | List of attachments across all accounts, filterable by file type, account, person and text, with a jump to the message. IMAP accounts: indexed from BODYSTRUCTURE during sync. Exchange accounts: only once the message body has been loaded. Trash and junk are excluded. |
| Newsletters & rules | Newsletters are recognised by the `List-Unsubscribe`/`List-Id` headers. “Abmelden” (unsubscribe) opens the given unsubscribe page (`https:` only) in the browser or prepares an unsubscribe email that is only sent when you click “Senden”; there is no automatic unsubscribe request in the background. Muting marks new messages from the sender as read, blocking moves them to junk. |
| Local rules | “If sender/recipient/subject/domain … then read/flag/move/archive/junk/trash”. Applied to new messages in the inbox **only while Glasmail is running**, and can be applied to the inbox by hand. No server-side filters (Sieve or similar). |
| Quick actions | Up to four actions (archive, read, flag, move, delete, snooze) when hovering a message, chosen under “Ansicht”; optionally with single keys. |
| Privacy overview | Shows per message: remote images, likely tracking pixels, links whose target differs from the shown text, URL shorteners, IP addresses or punycode, tracking parameters, the SPF/DKIM/DMARC results of the receiving server and risky attachment types. Heuristic and without network access; not a virus scanner. |
| Identities & signatures | Several sender addresses per account, each with its own signature (account menu → “Identitäten & Signaturen…”). The mail server must allow sending with that address (alias or “send as”), otherwise it rejects the message. |
| Favourites | Mark important senders with the star in the reading pane; the sidebar then opens all messages from and to that person as well as their attachments. |
| Natural-language search | Rule-based interpretation of German phrases (e.g. „gestern“, „letzte Woche“, „im März“, „von Ben“, „mit PDF“, „ungelesen“); the recognised interpretation is shown above the results. No AI, everything local. |

## Providers

Server settings live exclusively in `src-tauri/src/providers.rs`, separate from the general protocol logic:

| Provider | IMAP | SMTP | Sign-in |
|---|---|---|---|
| Gmail | imap.gmail.com:993 SSL/TLS | smtp.gmail.com:465 SSL/TLS | OAuth 2.0 (XOAUTH2) or app password |
| GMX (.de/.net/.at/.ch) | imap.gmx.net:993 SSL/TLS | mail.gmx.net:587 STARTTLS | password; "POP3/IMAP Abruf" must be enabled in the GMX mailbox |
| GMX (.com) | imap.gmx.com:993 SSL/TLS | mail.gmx.com:587 STARTTLS | password |
| iCloud Mail | imap.mail.me.com:993 SSL/TLS | smtp.mail.me.com:587 STARTTLS | app-specific password; IMAP user name first without, then with domain |
| Other | manual | manual | password (PLAIN/LOGIN), only over SSL/TLS or STARTTLS |
| Exchange (on-premises) | – | – | EWS over HTTPS; NTLMv2 (also via "Negotiate") or Basic |

### Calendar and contacts via CalDAV/CardDAV

> Since 0.3.0. Tested against a local Radicale server, not yet against iCloud or GMX.

IMAP accounts with a password can be extended with CalDAV and CardDAV via "Connect" in the calendar or contacts view. The same credentials as for email apply (user name: the email address).

| Provider | CalDAV | CardDAV | Note |
|---|---|---|---|
| iCloud | https://caldav.icloud.com/ | https://contacts.icloud.com/ | app-specific password |
| GMX (.de/.net/.at/.ch) | https://caldav.gmx.net/ | https://carddav.gmx.net/ | |
| GMX (.com) | https://caldav.gmx.com/ | https://carddav.gmx.com/ | |
| Other | `https://<domain of the address>/` with `/.well-known/caldav` or `/.well-known/carddav` | likewise | or enter the addresses manually |
| Gmail | – | – | **Coming soon**: Google only allows CalDAV/CardDAV with additional OAuth permissions |

- **Discovery:** per RFC 6764 via `current-user-principal` and `calendar-home-set` or `addressbook-home-set`. All calendars (with events) and all address books are shown.
- **Sign-in:** HTTP Basic over HTTPS only. Redirects are followed at most six times and only within the same domain, so credentials never go to other servers.
- **Calendar:**
  - Recurring events (RRULE, exceptions, modified occurrences) are shown.
  - Only single events without attendees can be edited. Deleting a recurring event deletes the whole series; the interface points this out.
  - Sending and answering invitations is not possible via CalDAV.
- **Contacts:** When editing, unknown fields (photos, birthday, fax, custom labels) are preserved. Contact groups are read-only.
- **Concurrent changes:** An entry is only saved if it has not changed on the server since it was opened (ETag); otherwise you are asked to reload.
- **Tested:** against Radicale 3.9 (local, TLS). Not yet against iCloud, GMX or other servers.

### Exchange (on-premises server)

Glasmail talks to on-premises Exchange servers via Exchange Web Services (EWS, `https://<server>/EWS/Exchange.asmx`).

- **Server address:** If the field is left empty, it is determined via Autodiscover (POX) at `https://autodiscover.<domain>/autodiscover/autodiscover.xml` and `https://<domain>/autodiscover/autodiscover.xml`. DNS SRV records and the Active Directory lookup (SCP) are not evaluated; in that case enter the server manually.
- **Sign-in:** NTLMv2 (own implementation following MS-NLMP, incl. channel binding for *Extended Protection*, which is enabled by default from Exchange 2019 CU14) or Basic, depending on what the server offers. User name as `DOMAIN\user` or `user@company.com`. **Kerberos-only servers are not supported**; Glasmail reports this.
- **TLS:** The server certificate is validated normally against the system's certificate store. Internal certificate authorities must be trusted there.
- **Mail:** folders (creating new ones via CreateFolder, not yet tested against a real Exchange server), sync (same window principle as for IMAP), read/unread, move, delete, send (the server stores the copy in "Sent Items"). For Exchange accounts, conversations are grouped by subject only.
- **Calendar:** Recurring events are shown; new events are always single events, and changes to an occurrence of a series affect only that occurrence.
- **Tested:** successfully on Windows with an on-premises Exchange server. NTLM sign-in is additionally checked against the official test values from the specification (MS-NLMP).

### Setting up Gmail with OAuth

For IMAP/SMTP access via OAuth, Google requires the scope `https://mail.google.com/`. Glasmail does **not** ship its own client ID.

1. Create a project at <https://console.cloud.google.com/> and enable the **Gmail API**.
2. Configure the **OAuth consent screen** (type "External", status "Testing") and add your own Google address as a **test user**.
3. Under *Credentials*, create an **OAuth client ID** of type **Desktop app**.
4. In the Glasmail wizard, choose "Gmail" › "Mit Google anmelden" (sign in with Google) and enter the client ID and client secret. The client ID is stored in `%APPDATA%\app.glasmail.desktop\settings.json`, the secret in the Windows Credential Manager.
5. "Im Browser bei Google anmelden" (sign in with Google in the browser) opens the default browser (authorization code + PKCE, redirect to `127.0.0.1` on a random port).

In testing mode, refresh tokens can expire after 7 days. Glasmail then reports a sign-in error, and the account has to be set up again.

Without OAuth you can also use an **app password** (requires 2-Step Verification to be enabled).

## Architecture

```
src/                     React interface (no network access at all, no credentials in state)
  api.ts                 typed calls to the Tauri commands
  components/            Sidebar, MessageList, ReadingPane, HtmlFrame, Composer, SetupWizard
src-tauri/src/
  commands.rs            validated Tauri commands (the only interface to the UI)
  providers.rs           provider presets, detection, host/port validation
  dav/                   CalDAV/CardDAV: discovery, iCalendar (incl. recurrence), vCard
  ews/                   Exchange Web Services (EWS, NTLMv2, Autodiscover)
  imap.rs                provider-independent IMAP client, connection pool (one session per account)
  smtp.rs                SMTP submission and building the MIME message
  oauth.rs               Google OAuth 2.0 (PKCE, loopback), token refresh
  secrets.rs             Windows Credential Manager
  db.rs                  SQLite schema and access
  sync.rs                sync, connecting with stored credentials, events to the UI
  mime.rs                MIME parsing (headers, text, HTML, attachments)
  sanitize.rs            HTML sanitizing
  util.rs                modified UTF-7, safe file names, UID sets, recipient lists
```

Network access runs asynchronously on Tauri's tokio runtime. SQLite access runs via `spawn_blocking`, so the UI thread never blocks. The UI learns about changes through the events `mail-changed`, `sync-status` and `setup-progress`.

### Libraries (selection and rationale)

| Area | Crate | Why |
|---|---|---|
| IMAP | `async-imap` 0.10 (runtime-tokio) | asynchronous, maintained (used by Delta Chat among others), supports AUTHENTICATE (XOAUTH2), MOVE, UIDPLUS, APPEND, STATUS |
| TLS | `native-tls` / `tokio-native-tls` | uses SChannel and the Windows certificate store on Windows; regular chain and host name validation, at least TLS 1.2 |
| SMTP | `lettre` 0.11 (tokio1-native-tls) | established SMTP client with SSL/TLS, STARTTLS, PLAIN/LOGIN/XOAUTH2; Bcc does not end up in the headers |
| MIME | `mail-parser` 0.11 | robust RFC 5322/MIME parser without dependencies, character sets and encodings |
| HTML | `ammonia` 4 | allow-list sanitizer based on html5ever |
| OAuth | `oauth2` 5 | standard crate for OAuth 2.0 incl. PKCE |
| SQLite | `rusqlite` 0.32 (bundled) | synchronous, mature; bundled SQLite avoids system DLLs |
| Secrets | `keyring` 3 (windows-native) | Windows Credential Manager |
| Recurring events | `rrule` 0.14, `chrono-tz` 0.10 | RFC 5545 recurrence rules with time zones (incl. daylight saving changes) |

## Security and privacy

- **Credentials:** Passwords, OAuth refresh tokens and the Google client secret are stored exclusively in the Windows Credential Manager (service name "Glasmail"). Access tokens are kept in memory only. The interface sees passwords only once, when they are entered; tokens never reach it.
- **Local data:** `%LOCALAPPDATA%\app.glasmail.desktop\mail.db` (SQLite, WAL). Accounts, folders, messages and drafts are separated via foreign keys with `ON DELETE CASCADE`. App settings live in `%APPDATA%\app.glasmail.desktop\`. The database is not additionally encrypted; it is stored in the user profile.
- **Network:** SSL/TLS or STARTTLS only (mandatory with STARTTLS), certificates are validated normally. No unencrypted mode is offered.
- **HTML mail:**
  - It is sanitized in Rust with ammonia: no scripts, event handlers, forms, iframes or `javascript:` links.
  - It is displayed in a `sandbox` iframe without `allow-scripts`, with its own Content Security Policy (`default-src 'none'`).
  - External images are only loaded after clicking "Bilder laden" (load images). Embedded `cid:` images are resolved locally.
  - Links open only via a Rust command in the default browser, and only for http/https.
- **Attachments:**
  - Saving is only possible via the Windows "Save as" dialog.
  - The file name is sanitized: no path components, no reserved names such as `CON`/`NUL`, no control or bidi characters, at most 150 characters.
  - Attachments are never opened automatically.
- **Logs:** `%LOCALAPPDATA%\app.glasmail.desktop\logs\`. Only account numbers, error types and events are logged, no addresses, content, passwords or tokens. Third-party libraries are limited to warnings.
- **Tauri permissions:** Apart from its own commands, the frontend may only show confirmation dialogs. File system, shell and HTTP plugins are not enabled.

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| Ctrl+1 / Ctrl+2 / Ctrl+3 / Ctrl+4 | Mail / Calendar / Contacts / Attachments |
| Ctrl+N | New email |
| Ctrl+R / Ctrl+Shift+R | Reply / Reply all |
| Ctrl+F | Forward |
| Ctrl+Q / Ctrl+U | Mark as read / unread |
| Ctrl+Shift+G | Flag / unflag |
| Single keys (optional) | Quick actions, assigned under “Ansicht” |
| Del | Delete |
| ↑ / ↓ | Previous / next message |
| Ctrl+E | Search |
| F5 / F9 | Send/receive (sync all accounts) |
| Ctrl+Enter | Send (in the compose window) |
| Ctrl+S | Save draft (in the compose window) |
| Esc | Close compose (draft stays saved locally) / clear search |

## License

Glasmail is licensed under the [GNU General Public License v3.0 or later](LICENSE). Derivative works must also be published under the GPL. More changes to follow.
