import { Fragment, useEffect, useState } from "react";
import {
  Ban,
  BellOff,
  Download,
  FileText,
  ImageOff,
  ListFilter,
  LoaderCircle,
  Mail,
  MailMinus,
  MoreHorizontal,
  Paperclip,
  ShieldCheck,
  Star,
  TriangleAlert,
  Undo2,
} from "lucide-react";
import { api, errorMessage } from "../api";
import type { MessageDetail, RenderedHtml } from "../types";
import { addrFull, addrLabel, formatSize, longDate } from "../format";
import { Avatar } from "./Avatar";
import { HtmlFrame } from "./HtmlFrame";
import { Popover } from "./Popover";
import { PrivacyPanel } from "./PrivacyPanel";

interface Props {
  messageId: number | null;
  onLoaded: (d: MessageDetail) => void;
  onOpenLink: (href: string) => void;
  onToast: (msg: string, kind?: "info" | "error") => void;
  /** Kleingeschriebene Adressen der Favoriten */
  favorites: Set<string>;
  onToggleFavorite: (address: string, name: string, favorite: boolean) => void;
  onUnsubscribe: (target: string) => void;
  onShowSender: (address: string, name: string) => void;
  onSenderState: (address: string, state: "mute" | "block" | "none") => void;
}

const URL_RE = /(https?:\/\/[^\s<>"')\]]+)/g;

function PlainText({ text, onLink }: { text: string; onLink: (href: string) => void }) {
  const parts = text.split(URL_RE);
  return (
    <pre className="plain-body">
      {parts.map((part, i) =>
        i % 2 === 1 ? (
          <a
            key={i}
            href={part}
            onClick={(e) => {
              e.preventDefault();
              onLink(part);
            }}
          >
            {part}
          </a>
        ) : (
          <Fragment key={i}>{part}</Fragment>
        ),
      )}
    </pre>
  );
}

export function ReadingPane({
  messageId,
  onLoaded,
  onOpenLink,
  onToast,
  favorites,
  onToggleFavorite,
  onUnsubscribe,
  onShowSender,
  onSenderState,
}: Props) {
  const [detail, setDetail] = useState<MessageDetail | null>(null);
  const [html, setHtml] = useState<RenderedHtml | null>(null);
  const [allowRemote, setAllowRemote] = useState(false);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState<number | null>(null);
  const [privacyOpen, setPrivacyOpen] = useState(false);
  const [senderMenu, setSenderMenu] = useState(false);

  useEffect(() => {
    setDetail(null);
    setHtml(null);
    setAllowRemote(false);
    setError(null);
    setPrivacyOpen(false);
    if (messageId == null) return;
    let cancelled = false;
    setLoading(true);
    api
      .getMessage(messageId)
      .then(async (d) => {
        if (cancelled) return;
        setDetail(d);
        onLoaded(d);
        if (d.hasHtml) {
          const r = await api.renderHtml(d.id, false);
          if (!cancelled) setHtml(r);
        }
      })
      .catch((e) => !cancelled && setError(errorMessage(e)))
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [messageId]);

  const loadRemote = async () => {
    if (!detail) return;
    try {
      setAllowRemote(true);
      setHtml(await api.renderHtml(detail.id, true));
    } catch (e) {
      onToast(errorMessage(e), "error");
    }
  };

  const saveAttachment = async (index: number) => {
    if (!detail) return;
    setSaving(index);
    try {
      const name = detail.attachments.find((a) => a.index === index)?.filename ?? null;
      const path = await api.saveAttachment(detail.id, index, name);
      if (path) onToast(`Gespeichert: ${path}`);
    } catch (e) {
      onToast(errorMessage(e), "error");
    } finally {
      setSaving(null);
    }
  };

  const isFavorite = detail ? favorites.has(detail.from.address.toLowerCase()) : false;
  const unsubscribeTarget =
    detail?.unsubscribe.find((u) => u.toLowerCase().startsWith("https://")) ??
    detail?.unsubscribe.find((u) => u.toLowerCase().startsWith("mailto:")) ??
    null;

  if (messageId == null) {
    return (
      <section className="reader-pane surface empty-reader">
        <div className="state-box">
          <Mail size={34} strokeWidth={1.4} />
          <p>Wählen Sie eine Nachricht aus, um sie zu lesen.</p>
        </div>
      </section>
    );
  }

  return (
    <section className="reader-pane surface" aria-label="Lesebereich">
      {loading && !detail && (
        <div className="state-box delayed">
          <LoaderCircle size={22} className="spin" />
          <p>Nachricht wird geladen…</p>
        </div>
      )}
      {error && (
        <div className="state-box error">
          <TriangleAlert size={22} />
          <p>{error}</p>
        </div>
      )}
      {detail && (
        <article key={detail.id} className="reader-scroll enter">
          <h2 className="reader-subject">{detail.subject || "(Kein Betreff)"}</h2>
          <div className="reader-head">
            <Avatar name={detail.from.name} address={detail.from.address} size={42} />
            <div className="reader-meta">
              <div className="reader-from">
                <strong>{addrLabel(detail.from)}</strong>
                {detail.from.name && <span className="muted"> &lt;{detail.from.address}&gt;</span>}
              </div>
              <div className="reader-recipients muted">
                {detail.to.length > 0 && <span>An: {detail.to.map(addrLabel).join(", ")}</span>}
                {detail.cc.length > 0 && <span> · Cc: {detail.cc.map(addrLabel).join(", ")}</span>}
              </div>
              {detail.replyTo.length > 0 &&
                detail.replyTo[0].address.toLowerCase() !== detail.from.address.toLowerCase() && (
                  <div className="reader-recipients muted">Antwort an: {detail.replyTo.map(addrFull).join(", ")}</div>
                )}
            </div>
            <div className="reader-side">
              <time className="reader-date muted">{longDate(detail.date)}</time>
              <div className="reader-actions">
                {unsubscribeTarget && (
                  <button
                    className="pill-btn"
                    onClick={() => onUnsubscribe(unsubscribeTarget)}
                    title={
                      unsubscribeTarget.toLowerCase().startsWith("mailto:")
                        ? "Öffnet eine vorbereitete Abmelde-E-Mail an den Absender"
                        : "Öffnet die Abmeldeseite des Absenders im Browser"
                    }
                  >
                    <MailMinus size={13} /> Abmelden
                  </button>
                )}
                <button
                  className={`icon-btn small ${privacyOpen ? "pressed" : ""}`}
                  onClick={() => setPrivacyOpen((o) => !o)}
                  title="Datenschutzübersicht"
                  aria-pressed={privacyOpen}
                >
                  <ShieldCheck size={16} />
                </button>
                <button
                  className={`icon-btn small ${isFavorite ? "fav-on" : ""}`}
                  onClick={() => onToggleFavorite(detail.from.address, detail.from.name ?? "", !isFavorite)}
                  title={isFavorite ? "Aus Favoriten entfernen" : "Absender zu Favoriten hinzufügen"}
                  aria-pressed={isFavorite}
                  disabled={!detail.from.address}
                >
                  <Star size={16} />
                </button>
                <div className="account-menu-anchor">
                  <button className="icon-btn small" onClick={() => setSenderMenu(true)} title="Absender" disabled={!detail.from.address}>
                    <MoreHorizontal size={16} />
                  </button>
                  <Popover open={senderMenu} onClose={() => setSenderMenu(false)} align="right">
                    <div className="menu-caption">{detail.from.address}</div>
                    {(
                      [
                        ["all", "Alle Nachrichten anzeigen", ListFilter],
                        ["mute", "Stummschalten (als gelesen markieren)", BellOff],
                        ["block", "Blockieren (in Spam verschieben)", Ban],
                        ["none", "Stumm/Blockiert aufheben", Undo2],
                      ] as const
                    ).map(([key, label, Icon]) => (
                      <button
                        key={key}
                        className="menu-item"
                        onClick={() => {
                          setSenderMenu(false);
                          if (key === "all") onShowSender(detail.from.address, detail.from.name ?? "");
                          else onSenderState(detail.from.address, key);
                        }}
                      >
                        <Icon size={15} /> {label}
                      </button>
                    ))}
                    <div className="menu-caption small">Gilt für neue Nachrichten im Posteingang, solange Glasmail läuft.</div>
                  </Popover>
                </div>
              </div>
            </div>
          </div>

          {privacyOpen && <PrivacyPanel messageId={detail.id} onClose={() => setPrivacyOpen(false)} />}

          {detail.attachments.length > 0 && (
            <div className="attachments">
              <div className="attachments-label">
                <Paperclip size={14} /> {detail.attachments.length}{" "}
                {detail.attachments.length === 1 ? "Anhang" : "Anhänge"}
              </div>
              <div className="attachment-chips">
                {detail.attachments.map((a) => (
                  <button
                    key={a.index}
                    className="attachment-chip"
                    onClick={() => saveAttachment(a.index)}
                    title={`${a.filename} speichern`}
                    disabled={saving === a.index}
                  >
                    <FileText size={18} className="muted" />
                    <span className="att-name">{a.filename}</span>
                    <span className="att-size muted">{formatSize(a.size)}</span>
                    {saving === a.index ? <LoaderCircle size={14} className="spin" /> : <Download size={14} />}
                  </button>
                ))}
              </div>
            </div>
          )}

          {html?.blockedRemote && !allowRemote && (
            <div className="privacy-bar">
              <ImageOff size={16} />
              <span>Externe Bilder wurden zum Schutz Ihrer Privatsphäre nicht geladen.</span>
              <button className="link-btn" onClick={loadRemote}>
                Bilder laden
              </button>
            </div>
          )}

          <div className="reader-body">
            {detail.hasHtml && html ? (
              <div className="paper">
                <HtmlFrame html={html.html} onLink={onOpenLink} />
              </div>
            ) : detail.hasHtml && !html ? (
              <div className="state-box small">
                <LoaderCircle size={18} className="spin" />
              </div>
            ) : (
              <PlainText text={detail.text ?? ""} onLink={onOpenLink} />
            )}
          </div>
        </article>
      )}
    </section>
  );
}
