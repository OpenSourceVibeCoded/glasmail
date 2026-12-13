import { useEffect, useRef } from "react";
import { Inbox, LoaderCircle, Paperclip, Reply, SearchX, Star, TriangleAlert } from "lucide-react";
import type { Draft, MessageSummary } from "../types";
import { dateGroup, listDate } from "../format";

interface Props {
  title: string;
  subtitle?: string;
  messages: MessageSummary[];
  selectedId: number | null;
  loading: boolean;
  error: string | null;
  searchActive: boolean;
  canLoadOlder: boolean;
  loadingOlder: boolean;
  syncing: boolean;
  onSelect: (m: MessageSummary) => void;
  onLoadOlder: () => void;
  onRetry: () => void;
}

export function MessageList(p: Props) {
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (p.selectedId == null) return;
    const el = listRef.current?.querySelector<HTMLElement>(`[data-id="${p.selectedId}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [p.selectedId]);

  let lastGroup = "";
  return (
    <section className="list-pane surface" aria-label="Nachrichtenliste">
      <header className="pane-header">
        <div>
          <h1>{p.title}</h1>
          {p.subtitle && <div className="pane-sub">{p.subtitle}</div>}
        </div>
        {p.syncing && <LoaderCircle size={16} className="spin muted" aria-label="Synchronisierung läuft" />}
      </header>

      <div className="message-scroll" ref={listRef} role="listbox" aria-label={p.title}>
        {p.error && (
          <div className="state-box error">
            <TriangleAlert size={22} />
            <p>{p.error}</p>
            <button className="ghost-btn" onClick={p.onRetry}>
              Erneut versuchen
            </button>
          </div>
        )}
        {!p.error && p.loading && p.messages.length === 0 && (
          <div className="skeletons" aria-label="Wird geladen">
            {Array.from({ length: 7 }).map((_, i) => (
              <div className="skeleton-row" key={i}>
                <div className="sk sk-line w40" />
                <div className="sk sk-line w80" />
                <div className="sk sk-line w60" />
              </div>
            ))}
          </div>
        )}
        {!p.error && !p.loading && p.messages.length === 0 && (
          <div className="state-box">
            {p.searchActive ? <SearchX size={26} /> : <Inbox size={26} />}
            <p>
              {p.searchActive
                ? "Keine Treffer in den bisher geladenen Nachrichten."
                : p.syncing
                  ? "Nachrichten werden abgerufen…"
                  : "Dieser Ordner ist leer."}
            </p>
          </div>
        )}

        {p.messages.map((m) => {
          const group = p.searchActive ? "" : dateGroup(m.date);
          const showGroup = group !== lastGroup;
          lastGroup = group;
          const sender = m.fromName || m.fromAddr || "(Unbekannter Absender)";
          return (
            <div key={m.id}>
              {showGroup && group && <div className="group-label">{group}</div>}
              <button
                data-id={m.id}
                role="option"
                aria-selected={p.selectedId === m.id}
                className={`message-row ${p.selectedId === m.id ? "selected" : ""} ${m.seen ? "" : "unread"}`}
                onClick={() => p.onSelect(m)}
              >
                <span className="unread-dot" aria-label={m.seen ? undefined : "Ungelesen"} />
                <div className="row-main">
                  <div className="row-top">
                    <span className="row-sender">{sender}</span>
                    <span className="row-icons">
                      {m.answered && <Reply size={13} aria-label="Beantwortet" />}
                      {m.hasAttachments && <Paperclip size={13} aria-label="Mit Anhang" />}
                      {m.flagged && <Star size={13} className="flag" aria-label="Markiert" />}
                    </span>
                    <span className="row-date">{listDate(m.date)}</span>
                  </div>
                  <div className="row-subject">{m.subject || "(Kein Betreff)"}</div>
                  <div className="row-preview">{m.preview || " "}</div>
                </div>
              </button>
            </div>
          );
        })}

        {!p.searchActive && p.canLoadOlder && p.messages.length > 0 && (
          <div className="load-older">
            <button className="ghost-btn" onClick={p.onLoadOlder} disabled={p.loadingOlder}>
              {p.loadingOlder ? <LoaderCircle size={14} className="spin" /> : null}
              Ältere Nachrichten vom Server laden
            </button>
          </div>
        )}
      </div>
    </section>
  );
}

export function DraftList({
  drafts,
  onOpen,
}: {
  drafts: Draft[];
  onOpen: (d: Draft) => void;
}) {
  return (
    <section className="list-pane surface" aria-label="Lokale Entwürfe">
      <header className="pane-header">
        <div>
          <h1>Lokale Entwürfe</h1>
          <div className="pane-sub">Nur auf diesem PC gespeichert, nicht im Entwürfe-Ordner des Servers</div>
        </div>
      </header>
      <div className="message-scroll">
        {drafts.length === 0 && (
          <div className="state-box">
            <Inbox size={26} />
            <p>Keine lokalen Entwürfe.</p>
          </div>
        )}
        {drafts.map((d) => (
          <button key={d.id ?? 0} className="message-row" onClick={() => onOpen(d)}>
            <span className="unread-dot" />
            <div className="row-main">
              <div className="row-top">
                <span className="row-sender draft-label">{d.to || "(Keine Empfänger)"}</span>
                <span className="row-date">{d.updatedAt ? listDate(d.updatedAt) : ""}</span>
              </div>
              <div className="row-subject">{d.subject || "(Kein Betreff)"}</div>
              <div className="row-preview">{d.body.trim().slice(0, 140) || " "}</div>
            </div>
          </button>
        ))}
      </div>
    </section>
  );
}
