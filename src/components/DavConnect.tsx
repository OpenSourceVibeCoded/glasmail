// Kalender und Kontakte eines IMAP-Kontos per CalDAV/CardDAV verbinden.
// Die Verbindung wird im Rust-Kern geprüft und gespeichert; hier werden nur Adressen eingegeben.
import { useState, type ReactNode } from "react";
import { ChevronDown, ChevronRight, CircleCheck, CircleX, LoaderCircle } from "lucide-react";
import { api, errorMessage } from "../api";
import type { Account, DavConnectResult } from "../types";
import { ComingSoon } from "./ComingSoon";

const HELP: Record<string, string> = {
  icloud:
    "Glasmail verbindet sich mit iCloud-Kalender und iCloud-Kontakte. Verwendet wird dasselbe app-spezifische Passwort wie für E-Mail.",
  gmx: "Glasmail verbindet sich mit dem GMX-Kalender und dem GMX-Adressbuch (caldav.gmx.net, carddav.gmx.net) mit Ihrem E-Mail-Passwort.",
  gmx_com:
    "Glasmail verbindet sich mit dem GMX-Kalender und dem GMX-Adressbuch (caldav.gmx.com, carddav.gmx.com) mit Ihrem E-Mail-Passwort.",
};

interface Props {
  account: Account;
  icon: ReactNode;
  onConnected: () => void;
}

export function DavConnect({ account, icon, onConnected }: Props) {
  const [advanced, setAdvanced] = useState(false);
  const [calUrl, setCalUrl] = useState("");
  const [cardUrl, setCardUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<DavConnectResult | null>(null);

  if (account.provider === "gmail") {
    return (
      <ComingSoon icon={icon} title="Google-Kalender und -Kontakte – Demnächst" soon>
        <p>
          Google erlaubt Kalender und Kontakte (CalDAV/CardDAV) nur mit zusätzlichen OAuth-Berechtigungen. Glasmail fragt
          diese noch nicht an; die Anbindung ist geplant.
        </p>
      </ComingSoon>
    );
  }

  const domain = account.email.split("@")[1] ?? "";
  const help =
    HELP[account.provider] ??
    `Glasmail sucht Kalender und Adressbuch unter https://${domain}/.well-known/caldav bzw. /carddav. Nennt Ihr Anbieter andere Adressen, tragen Sie sie unter „Adressen selbst angeben“ ein.`;

  const connect = async () => {
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      const r = await api.connectDav(account.id, calUrl.trim() || null, cardUrl.trim() || null);
      setResult(r);
      if (r.calendar || r.contacts) onConnected();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="coming-soon">
      <div className="coming-soon-icon">{icon}</div>
      <h2>Kalender und Kontakte verbinden</h2>
      <div className="coming-soon-text">
        <p>{help}</p>
        <p className="small">
          Die Verbindung läuft verschlüsselt (HTTPS) mit den gespeicherten Zugangsdaten des Kontos {account.email}.
        </p>
      </div>
      <div className="dav-form">
        <button type="button" className="link-btn dav-adv" onClick={() => setAdvanced((a) => !a)}>
          {advanced ? <ChevronDown size={14} /> : <ChevronRight size={14} />} Adressen selbst angeben
        </button>
        {advanced && (
          <>
            <label className="block-label">
              <span>CalDAV-Adresse (Kalender)</span>
              <input value={calUrl} onChange={(e) => setCalUrl(e.target.value)} placeholder="https://dav.example.org/" spellCheck={false} />
            </label>
            <label className="block-label">
              <span>CardDAV-Adresse (Kontakte)</span>
              <input value={cardUrl} onChange={(e) => setCardUrl(e.target.value)} placeholder="https://dav.example.org/" spellCheck={false} />
            </label>
          </>
        )}
        {result && (
          <ul className="verify-list">
            <li className={result.calendar ? "verify-ok" : "verify-error"}>
              {result.calendar ? <CircleCheck size={18} /> : <CircleX size={18} />}
              <span>Kalender{result.calendar ? " verbunden" : `: ${result.calendarError ?? "nicht gefunden"}`}</span>
            </li>
            <li className={result.contacts ? "verify-ok" : "verify-error"}>
              {result.contacts ? <CircleCheck size={18} /> : <CircleX size={18} />}
              <span>Kontakte{result.contacts ? " verbunden" : `: ${result.contactsError ?? "nicht gefunden"}`}</span>
            </li>
          </ul>
        )}
        {error && <div className="inline-error" role="alert">{error}</div>}
        <button className="primary-btn" onClick={connect} disabled={busy}>
          {busy && <LoaderCircle size={15} className="spin" />} {busy ? "Verbinde …" : "Verbinden"}
        </button>
      </div>
    </div>
  );
}
