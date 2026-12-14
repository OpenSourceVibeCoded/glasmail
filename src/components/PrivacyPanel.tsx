// Datenschutzübersicht einer Nachricht: lokale, heuristische Auswertung im Rust-Kern.
import { useEffect, useState } from "react";
import { AlertTriangle, CheckCircle2, Eye, Link2, Paperclip, ShieldCheck, X } from "lucide-react";
import { api, errorMessage } from "../api";
import type { PrivacyReport } from "../types";

interface Props {
  messageId: number;
  onClose: () => void;
}

function hostList(items: { host: string; count: number }[]) {
  return items
    .slice(0, 6)
    .map((h) => (h.count > 1 ? `${h.host} (${h.count})` : h.host))
    .join(", ");
}

export function PrivacyPanel({ messageId, onClose }: Props) {
  const [report, setReport] = useState<PrivacyReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    setReport(null);
    setError(null);
    api
      .privacyReport(messageId)
      .then((r) => alive && setReport(r))
      .catch((e) => alive && setError(errorMessage(e)));
    return () => {
      alive = false;
    };
  }, [messageId]);

  const authFail = report?.auth.filter((a) => !["pass", "none", "neutral"].includes(a.result)) ?? [];
  const warnings =
    (report?.trackers.length ?? 0) +
    (report?.suspiciousLinks.length ?? 0) +
    (report?.riskyAttachments.length ?? 0) +
    authFail.length +
    (report?.replyToDiffers ? 1 : 0);

  return (
    <aside className="privacy-panel glass-float" aria-label="Datenschutzübersicht">
      <header className="dialog-head">
        <ShieldCheck size={18} />
        <h3>Datenschutzübersicht</h3>
        <span className="grow" />
        <button className="icon-btn small" onClick={onClose} aria-label="Schließen">
          <X size={16} />
        </button>
      </header>
      {error && <div className="inline-error">{error}</div>}
      {!report && !error && <p className="muted">Wird lokal ausgewertet …</p>}
      {report && (
        <div className="privacy-body">
          <p className={`privacy-summary ${warnings ? "warn" : "ok"}`}>
            {warnings ? <AlertTriangle size={16} /> : <CheckCircle2 size={16} />}
            {warnings ? `${warnings} Auffälligkeit${warnings === 1 ? "" : "en"} gefunden` : "Keine Auffälligkeiten gefunden"}
          </p>

          <section>
            <h4>
              <Eye size={14} /> Externe Inhalte
            </h4>
            {!report.hasHtml && <p className="muted small">Reine Textnachricht – keine externen Inhalte möglich.</p>}
            {report.hasHtml && (
              <p className="small">
                {report.remoteImages === 0
                  ? "Keine externen Bilder."
                  : `${report.remoteImages} externe${report.remoteImages === 1 ? "s Bild" : " Bilder"} von ${hostList(report.imageHosts)}. Sie werden nur geladen, wenn Sie sie freigeben.`}
              </p>
            )}
            {report.trackers.length > 0 && (
              <ul className="privacy-list">
                {report.trackers.map((t, i) => (
                  <li key={i}>
                    <strong>{t.host}</strong> – {t.reason}
                  </li>
                ))}
              </ul>
            )}
          </section>

          <section>
            <h4>
              <Link2 size={14} /> Links
            </h4>
            <p className="small">
              {report.links === 0 ? "Keine Links." : `${report.links} Link${report.links === 1 ? "" : "s"} zu ${hostList(report.linkHosts)}.`}
              {report.trackingParamLinks > 0 && ` ${report.trackingParamLinks} davon mit Tracking-Parametern (z. B. utm_…).`}
            </p>
            {report.suspiciousLinks.length > 0 && (
              <ul className="privacy-list warn">
                {report.suspiciousLinks.map((l, i) => (
                  <li key={i}>
                    <span className="ellipsis" title={l.target}>
                      „{l.text || "(ohne Text)"}“ → {l.target}
                    </span>
                    <span className="muted small">{l.reasons.join(" · ")}</span>
                  </li>
                ))}
              </ul>
            )}
          </section>

          <section>
            <h4>
              <ShieldCheck size={14} /> Absender
            </h4>
            {report.auth.length === 0 ? (
              <p className="muted small">Keine Authentifizierungsergebnisse im Kopf der Nachricht.</p>
            ) : (
              <p className="small">
                {report.auth.map((a) => `${a.method.toUpperCase()}: ${a.result}`).join(" · ")}
                {report.authServer && <span className="muted"> (laut {report.authServer})</span>}
              </p>
            )}
            {report.replyToDiffers && (
              <p className="small warn-text">Antworten gehen an eine andere Domain: {report.replyToDiffers}</p>
            )}
            {report.newsletter && <p className="muted small">Als Newsletter/Verteiler gekennzeichnet.</p>}
          </section>

          {report.riskyAttachments.length > 0 && (
            <section>
              <h4>
                <Paperclip size={14} /> Anhänge
              </h4>
              <ul className="privacy-list warn">
                {report.riskyAttachments.map((a, i) => (
                  <li key={i}>
                    <strong>{a.filename}</strong> – {a.reason}
                  </li>
                ))}
              </ul>
            </section>
          )}

          <p className="fineprint">
            Heuristische Prüfung auf diesem Gerät, ohne Netzwerkzugriff. Sie ersetzt keinen Virenscanner und kann Tracking oder
            Phishing übersehen oder harmlose Inhalte markieren.
          </p>
        </div>
      )}
    </aside>
  );
}
