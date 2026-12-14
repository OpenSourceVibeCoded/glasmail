import { useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ArrowLeft, Building2, CircleCheck, CircleX, Cloud, KeyRound, LoaderCircle, Mail, Server, X } from "lucide-react";
import { api, errorMessage } from "../api";
import type { Account, GoogleOAuthStatus, ManualConfig, ProviderPreset, Security, SetupProgressEvent } from "../types";

interface Props {
  canClose: boolean;
  onClose: () => void;
  onDone: (a: Account) => void;
}

type Step = "provider" | "credentials" | "verify";
type StepState = "idle" | "running" | "ok" | "error";

const TILES = [
  { id: "gmail", name: "Gmail", hint: "OAuth 2.0 oder App-Passwort", color: "#ea4335" },
  { id: "gmx", name: "GMX", hint: "IMAP/SMTP mit TLS", color: "#1c449b" },
  { id: "icloud", name: "iCloud Mail", hint: "App-spezifisches Passwort", color: "#3693f3" },
  { id: "exchange", name: "Exchange (lokaler Server)", hint: "Exchange 2013 bis SE · NTLM/Basic", color: "#0f6cbd" },
  { id: "manual", name: "Anderer Anbieter", hint: "IMAP/SMTP manuell", color: "#6b7280" },
];

/** Noch nicht umgesetzt – nur als Hinweis sichtbar, nicht auswählbar. */
const SOON = [{ id: "m365", name: "Microsoft 365 / Outlook.com", hint: "Microsoft Graph – Demnächst", color: "#6b7280" }];

const VERIFY_IMAP = [
  ["imap", "Posteingangsserver (IMAP): Verbindung, TLS und Anmeldung"],
  ["smtp", "Postausgangsserver (SMTP): Verbindung, TLS und Anmeldung"],
  ["save", "Konto speichern (Zugangsdaten in der Windows-Anmeldeinformationsverwaltung)"],
] as const;

const VERIFY_EWS = [
  ["discover", "Exchange-Server ermitteln (Autodiscover oder angegebene Adresse)"],
  ["ews", "Exchange-Webdienste (EWS): Verbindung, TLS-Zertifikat und Anmeldung"],
  ["save", "Konto speichern (Zugangsdaten in der Windows-Anmeldeinformationsverwaltung)"],
] as const;

const DEFAULT_MANUAL: ManualConfig = {
  imapHost: "",
  imapPort: 993,
  imapSecurity: "tls",
  smtpHost: "",
  smtpPort: 587,
  smtpSecurity: "starttls",
  username: "",
  saveSent: true,
};

export function SetupWizard({ canClose, onClose, onDone }: Props) {
  const [step, setStep] = useState<Step>("provider");
  const [providers, setProviders] = useState<ProviderPreset[]>([]);
  const [provider, setProvider] = useState<string>("gmail");
  const [email, setEmail] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [gmailMode, setGmailMode] = useState<"oauth" | "password">("oauth");
  const [oauth, setOauth] = useState<GoogleOAuthStatus | null>(null);
  const [clientId, setClientId] = useState("");
  const [clientSecret, setClientSecret] = useState("");
  const [pendingId, setPendingId] = useState<string | null>(null);
  const [oauthBusy, setOauthBusy] = useState(false);
  const [manual, setManual] = useState<ManualConfig>(DEFAULT_MANUAL);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<Record<string, StepState>>({});
  const [exUser, setExUser] = useState("");
  const [exServer, setExServer] = useState("");
  const [busy, setBusy] = useState(false);
  const [detected, setDetected] = useState<string | null>(null);

  useEffect(() => {
    api.listProviders().then(setProviders).catch(() => undefined);
    api.googleOAuthStatus().then((s) => {
      setOauth(s);
      if (s.clientId) setClientId(s.clientId);
    }).catch(() => undefined);
  }, []);

  useEffect(() => {
    const un = listen<SetupProgressEvent>("setup-progress", (e) =>
      setProgress((p) => ({ ...p, [e.payload.step]: e.payload.state })),
    );
    return () => {
      un.then((f) => f());
    };
  }, []);

  // Anbieter anhand der Adresse vorschlagen
  useEffect(() => {
    const t = window.setTimeout(() => {
      if (!email.includes("@")) return setDetected(null);
      api.detectProvider(email).then(setDetected).catch(() => setDetected(null));
    }, 300);
    return () => window.clearTimeout(t);
  }, [email]);

  const preset = useMemo(() => providers.find((p) => p.id === provider), [providers, provider]);
  const useOAuth = provider === "gmail" && gmailMode === "oauth";
  const isExchange = provider === "exchange";

  const choose = (id: string) => {
    setProvider(id);
    setError(null);
    setPendingId(null);
    setStep("credentials");
  };

  const saveOAuthConfig = async () => {
    setError(null);
    try {
      setOauth(await api.configureGoogleOAuth(clientId, clientSecret || null));
      setClientSecret("");
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const googleSignIn = async () => {
    setError(null);
    if (!email.trim()) return setError("Bitte geben Sie zuerst Ihre Gmail-Adresse ein.");
    setOauthBusy(true);
    try {
      setPendingId(await api.googleSignIn(email.trim()));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setOauthBusy(false);
    }
  };

  const submit = async () => {
    setError(null);
    if (!email.trim()) return setError("Bitte geben Sie Ihre E-Mail-Adresse ein.");
    if (useOAuth && !pendingId) return setError("Bitte melden Sie sich zuerst bei Google an.");
    if (!useOAuth && !password) return setError("Bitte geben Sie das Passwort ein.");
    if (provider === "manual" && (!manual.imapHost.trim() || !manual.smtpHost.trim()))
      return setError("Bitte geben Sie Posteingangs- und Postausgangsserver an.");

    setStep("verify");
    setBusy(true);
    setProgress({});
    try {
      const account = isExchange
        ? await api.addExchangeAccount({
            email: email.trim(),
            displayName: displayName.trim(),
            username: exUser.trim(),
            password,
            server: exServer.trim() || null,
          })
        : await api.addAccount({
        provider,
        email: email.trim(),
        displayName: displayName.trim(),
        password: useOAuth ? null : password,
        oauthPendingId: useOAuth ? pendingId : null,
        manual: provider === "manual" ? { ...manual, username: manual.username?.trim() || null } : null,
      });
      setPassword("");
      onDone(account);
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
      if (useOAuth) setPendingId(null);
    }
  };

  const securityLabel = (s: Security) => (s === "tls" ? "SSL/TLS" : "STARTTLS");

  return (
    <div className="sheet-backdrop">
      <div className="wizard glass-float" role="dialog" aria-modal aria-label="Konto hinzufügen">
        <header className="wizard-head">
          {step !== "provider" && !busy && (
            <button className="icon-btn" onClick={() => { setStep(step === "verify" ? "credentials" : "provider"); setError(null); }} aria-label="Zurück">
              <ArrowLeft size={18} />
            </button>
          )}
          <h2>Konto hinzufügen</h2>
          {canClose && !busy && (
            <button className="icon-btn" onClick={onClose} aria-label="Schließen">
              <X size={18} />
            </button>
          )}
        </header>

        {step === "provider" && (
          <div className="wizard-body">
            <p className="lead">Wählen Sie Ihren E-Mail-Anbieter.</p>
            <div className="provider-grid">
              {TILES.map((t) => (
                <button key={t.id} className="provider-tile" onClick={() => choose(t.id)}>
                  <span className="provider-mark" style={{ background: t.color }}>
                    {t.id === "manual" ? <Server size={20} /> : t.id === "exchange" ? <Building2 size={20} /> : <Mail size={20} />}
                  </span>
                  <span className="provider-name">{t.name}</span>
                  <span className="provider-hint">{t.hint}</span>
                </button>
              ))}
              {SOON.map((t) => (
                <div key={t.id} className="provider-tile soon" aria-disabled title="Noch nicht verfügbar">
                  <span className="provider-mark" style={{ background: t.color }}>
                    <Cloud size={20} />
                  </span>
                  <span className="provider-name">{t.name}</span>
                  <span className="provider-hint">{t.hint}</span>
                  <span className="soon-badge">Demnächst</span>
                </div>
              ))}
            </div>
            <p className="fineprint">
              POP3 wird nicht unterstützt: Ohne serverseitige Ordner und Statusabgleich wäre keine saubere Synchronisierung mit
              mehreren Geräten möglich. Verwenden Sie IMAP.
            </p>
          </div>
        )}

        {step === "credentials" && (
          <form
            className="wizard-body"
            onSubmit={(e) => {
              e.preventDefault();
              void submit();
            }}
          >
            <div className="form-grid">
              <label>
                <span>E-Mail-Adresse</span>
                <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} autoFocus placeholder="name@example.com" spellCheck={false} required />
              </label>
              <label>
                <span>Anzeigename</span>
                <input value={displayName} onChange={(e) => setDisplayName(e.target.value)} placeholder="Ihr Name (für Empfänger sichtbar)" />
              </label>
            </div>
            {detected && detected !== provider && provider !== "manual" && !isExchange && (
              <div className="hint-box">
                Diese Adresse gehört offenbar zu {TILES.find((t) => t.id === detected)?.name}.{" "}
                <button type="button" className="link-btn" onClick={() => setProvider(detected)}>
                  Wechseln
                </button>
              </div>
            )}

            {provider === "gmail" && (
              <div className="segmented" role="radiogroup">
                <button type="button" className={gmailMode === "oauth" ? "on" : ""} onClick={() => setGmailMode("oauth")}>
                  Mit Google anmelden
                </button>
                <button type="button" className={gmailMode === "password" ? "on" : ""} onClick={() => setGmailMode("password")}>
                  App-Passwort
                </button>
              </div>
            )}

            {useOAuth && oauth && !oauth.configured && (
              <div className="config-box">
                <div className="config-title">
                  <KeyRound size={16} /> Google-OAuth einrichten
                </div>
                <p className="fineprint">
                  Glasmail enthält keine eigene Google-Client-ID. Legen Sie in der Google Cloud Console einen OAuth-Client vom
                  Typ „Desktop-App“ an und fügen Sie die Daten hier ein (Anleitung in der README). Das Client-Secret wird in
                  der Windows-Anmeldeinformationsverwaltung gespeichert.
                </p>
                <label>
                  <span>Client-ID</span>
                  <input value={clientId} onChange={(e) => setClientId(e.target.value)} placeholder="…apps.googleusercontent.com" spellCheck={false} />
                </label>
                <label>
                  <span>Client-Secret (bei Desktop-Clients von Google vorgegeben)</span>
                  <input type="password" value={clientSecret} onChange={(e) => setClientSecret(e.target.value)} autoComplete="off" />
                </label>
                <button type="button" className="ghost-btn" onClick={saveOAuthConfig} disabled={!clientId.trim()}>
                  Speichern
                </button>
              </div>
            )}

            {useOAuth && oauth?.configured && (
              <div className="oauth-box">
                {pendingId ? (
                  <div className="ok-line">
                    <CircleCheck size={18} /> Bei Google angemeldet. Jetzt das Konto prüfen und hinzufügen.
                  </div>
                ) : (
                  <>
                    <button type="button" className="ghost-btn" onClick={googleSignIn} disabled={oauthBusy}>
                      {oauthBusy ? <LoaderCircle size={15} className="spin" /> : <KeyRound size={15} />}
                      {oauthBusy ? "Warte auf Anmeldung im Browser…" : "Im Browser bei Google anmelden"}
                    </button>
                    <p className="fineprint">
                      Ihr Standardbrowser öffnet sich. Glasmail erhält nur ein Zugriffstoken für Gmail, nie Ihr Passwort.
                    </p>
                  </>
                )}
              </div>
            )}

            {!useOAuth && (
              <label className="block-label">
                <span>{preset?.passwordLabel ?? "Passwort"}</span>
                <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" />
              </label>
            )}

            {preset && <p className="fineprint">{preset.help}</p>}

            {isExchange && (
              <div className="manual-grid">
                <label className="block-label">
                  <span>Benutzername (DOMÄNE\Benutzer oder benutzer@firma.de; leer = E-Mail-Adresse)</span>
                  <input value={exUser} onChange={(e) => setExUser(e.target.value)} spellCheck={false} autoComplete="off" />
                </label>
                <label className="block-label">
                  <span>Server (leer = automatisch per Autodiscover ermitteln)</span>
                  <input value={exServer} onChange={(e) => setExServer(e.target.value)} placeholder="mail.firma.de oder https://mail.firma.de/EWS/Exchange.asmx" spellCheck={false} />
                </label>
                <p className="fineprint">
                  Glasmail verbindet sich über die Exchange-Webdienste (EWS) per HTTPS mit regulärer Zertifikatsprüfung.
                  Anmeldung per NTLMv2 (auch mit Extended Protection) oder Basic. Reine Kerberos-Anmeldung wird noch nicht
                  unterstützt. Das Passwort wird in der Windows-Anmeldeinformationsverwaltung gespeichert.
                </p>
              </div>
            )}

            {provider === "manual" && (
              <div className="manual-grid">
                <fieldset>
                  <legend>Posteingang (IMAP)</legend>
                  <input placeholder="imap.example.com" value={manual.imapHost} onChange={(e) => setManual({ ...manual, imapHost: e.target.value })} spellCheck={false} />
                  <div className="row2">
                    <input type="number" min={1} max={65535} value={manual.imapPort} onChange={(e) => setManual({ ...manual, imapPort: Number(e.target.value) })} aria-label="IMAP-Port" />
                    <select
                      value={manual.imapSecurity}
                      onChange={(e) => {
                        const s = e.target.value as Security;
                        setManual({ ...manual, imapSecurity: s, imapPort: s === "tls" ? 993 : 143 });
                      }}
                      aria-label="IMAP-Verschlüsselung"
                    >
                      <option value="tls">{securityLabel("tls")}</option>
                      <option value="starttls">{securityLabel("starttls")}</option>
                    </select>
                  </div>
                </fieldset>
                <fieldset>
                  <legend>Postausgang (SMTP)</legend>
                  <input placeholder="smtp.example.com" value={manual.smtpHost} onChange={(e) => setManual({ ...manual, smtpHost: e.target.value })} spellCheck={false} />
                  <div className="row2">
                    <input type="number" min={1} max={65535} value={manual.smtpPort} onChange={(e) => setManual({ ...manual, smtpPort: Number(e.target.value) })} aria-label="SMTP-Port" />
                    <select
                      value={manual.smtpSecurity}
                      onChange={(e) => {
                        const s = e.target.value as Security;
                        setManual({ ...manual, smtpSecurity: s, smtpPort: s === "tls" ? 465 : 587 });
                      }}
                      aria-label="SMTP-Verschlüsselung"
                    >
                      <option value="tls">{securityLabel("tls")}</option>
                      <option value="starttls">{securityLabel("starttls")}</option>
                    </select>
                  </div>
                </fieldset>
                <label className="block-label">
                  <span>Benutzername (leer = E-Mail-Adresse)</span>
                  <input value={manual.username ?? ""} onChange={(e) => setManual({ ...manual, username: e.target.value })} spellCheck={false} />
                </label>
                <label className="check">
                  <input type="checkbox" checked={manual.saveSent} onChange={(e) => setManual({ ...manual, saveSent: e.target.checked })} />
                  Gesendete Nachrichten im Ordner „Gesendet“ ablegen
                </label>
                <p className="fineprint">
                  Anmeldung per Passwort (PLAIN/LOGIN) ausschließlich über verschlüsselte Verbindungen. Unverschlüsselte Verbindungen werden nicht angeboten.
                </p>
              </div>
            )}

            {error && <div className="inline-error" role="alert">{error}</div>}

            <div className="wizard-actions">
              <button type="submit" className="primary-btn">
                Verbindung prüfen und hinzufügen
              </button>
            </div>
          </form>
        )}

        {step === "verify" && (
          <div className="wizard-body">
            <p className="lead">Die Verbindung zu {email} wird geprüft.</p>
            <ul className="verify-list">
              {(isExchange ? VERIFY_EWS : VERIFY_IMAP).map(([key, label]) => (
                <li key={key} className={`verify-${progress[key] ?? "idle"}`}>
                  {progress[key] === "running" && <LoaderCircle size={18} className="spin" />}
                  {progress[key] === "ok" && <CircleCheck size={18} />}
                  {progress[key] === "error" && <CircleX size={18} />}
                  {(progress[key] ?? "idle") === "idle" && <span className="dot-idle" />}
                  <span>{label}</span>
                </li>
              ))}
            </ul>
            {error && (
              <>
                <div className="inline-error" role="alert">{error}</div>
                <div className="wizard-actions">
                  <button className="ghost-btn" onClick={() => setStep("credentials")}>
                    Angaben ändern
                  </button>
                </div>
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
