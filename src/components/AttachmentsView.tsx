// Anhangsbereich: alle Anhänge kontenübergreifend, nach Typ filtern, speichern, zur Mail springen.
// Grundlage ist das lokale Anhangsverzeichnis (aus BODYSTRUCTURE bzw. geladenen Nachrichten).
import { useEffect, useMemo, useState } from "react";
import {
  Archive,
  CalendarDays,
  Download,
  File,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
  FileAudio,
  LoaderCircle,
  Mail,
  Paperclip,
  Presentation,
  Search,
  SquareArrowOutUpRight,
  X,
} from "lucide-react";
import { api, errorMessage } from "../api";
import type { Account, AttachmentEntry, AttachmentKind } from "../types";
import { formatSize, listDate } from "../format";

const KIND_FILTERS: { id: AttachmentKind | null; label: string }[] = [
  { id: null, label: "Alle" },
  { id: "pdf", label: "PDF" },
  { id: "image", label: "Bilder" },
  { id: "document", label: "Dokumente" },
  { id: "spreadsheet", label: "Tabellen" },
  { id: "presentation", label: "Präsentationen" },
  { id: "archive", label: "Archive" },
  { id: "other", label: "Sonstige" },
];

const KIND_ICON: Record<AttachmentKind, typeof File> = {
  pdf: FileText,
  image: FileImage,
  document: FileText,
  spreadsheet: FileSpreadsheet,
  presentation: Presentation,
  archive: Archive,
  audio: FileAudio,
  video: FileVideo,
  calendar: CalendarDays,
  email: Mail,
  other: File,
};

interface Props {
  accounts: Account[];
  /** Vorauswahl: nur Anhänge von/an diese Adresse (z. B. aus den Favoriten) */
  address: string | null;
  onClearAddress: () => void;
  onOpenMessage: (e: AttachmentEntry) => void;
  onToast: (msg: string, kind?: "info" | "error") => void;
}

export function AttachmentsView({ accounts, address, onClearAddress, onOpenMessage, onToast }: Props) {
  const [kind, setKind] = useState<AttachmentKind | null>(null);
  const [accountId, setAccountId] = useState<number | null>(null);
  const [text, setText] = useState("");
  const [items, setItems] = useState<AttachmentEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(0);
  const [saving, setSaving] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    const t = window.setTimeout(() => {
      api
        .listAttachments(accountId, address, text.trim() || null, kind)
        .then((l) => {
          if (!alive) return;
          setItems(l);
          setError(null);
        })
        .catch((e) => alive && setError(errorMessage(e)));
      api
        .localCounts()
        .then((c) => alive && setPending(c.unindexedAttachments))
        .catch(() => undefined);
    }, 200);
    return () => {
      alive = false;
      window.clearTimeout(t);
    };
  }, [kind, accountId, text, address]);

  const totalSize = useMemo(() => (items ?? []).reduce((s, a) => s + a.size, 0), [items]);
  const accountName = (id: number) => accounts.find((a) => a.id === id)?.email ?? "";

  const save = async (a: AttachmentEntry) => {
    const key = `${a.messageId}:${a.index}`;
    setSaving(key);
    try {
      const path = await api.saveAttachment(a.messageId, a.index, a.filename);
      if (path) onToast(`Gespeichert: ${path}`);
    } catch (e) {
      onToast(errorMessage(e), "error");
    } finally {
      setSaving(null);
    }
  };

  return (
    <section className="attachments-view surface" aria-label="Anhänge">
      <header className="pane-header attachments-head">
        <div className="pane-title">
          <h1>Anhänge</h1>
          <div className="pane-sub">
            {items ? `${items.length} ${items.length === 1 ? "Datei" : "Dateien"} · ${formatSize(totalSize)}` : "Wird geladen …"}
          </div>
        </div>
        <div className="search-field inline">
          <Search size={14} className="muted" />
          <input
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder="Dateiname, Betreff oder Absender"
            aria-label="Anhänge durchsuchen"
            spellCheck={false}
          />
          {text && (
            <button className="chip-remove" onClick={() => setText("")} aria-label="Suche löschen">
              <X size={12} />
            </button>
          )}
        </div>
        {accounts.length > 1 && (
          <select
            className="select-sm"
            value={accountId ?? ""}
            onChange={(e) => setAccountId(e.target.value ? Number(e.target.value) : null)}
            aria-label="Konto"
          >
            <option value="">Alle Konten</option>
            {accounts.map((a) => (
              <option key={a.id} value={a.id}>
                {a.email}
              </option>
            ))}
          </select>
        )}
      </header>

      <div className="kind-chips" role="toolbar" aria-label="Dateityp">
        {KIND_FILTERS.map((k) => (
          <button key={k.label} className={`pill-btn ${kind === k.id ? "active" : ""}`} onClick={() => setKind(k.id)}>
            {k.label}
          </button>
        ))}
        {address && (
          <span className="filter-chip">
            Von/an {address}
            <button className="chip-remove" onClick={onClearAddress} aria-label="Personenfilter entfernen">
              <X size={12} />
            </button>
          </span>
        )}
      </div>

      <div className="attachments-scroll">
        {error && <div className="inline-error">{error}</div>}
        {!items && !error && (
          <div className="state-box">
            <LoaderCircle className="spin" size={22} />
          </div>
        )}
        {items && items.length === 0 && (
          <div className="state-box">
            <Paperclip size={26} />
            <p>Keine Anhänge gefunden.</p>
          </div>
        )}
        {items?.map((a) => {
          const Icon = KIND_ICON[a.kind] ?? File;
          const key = `${a.messageId}:${a.index}`;
          return (
            <div key={key} className="attachment-row" onDoubleClick={() => onOpenMessage(a)}>
              <span className={`att-icon kind-${a.kind}`}>
                <Icon size={18} />
              </span>
              <div className="att-main">
                <div className="att-title">
                  <span className="ellipsis">{a.filename}</span>
                  <span className="muted small">{formatSize(a.size)}</span>
                </div>
                <div className="att-meta muted small ellipsis">
                  {a.fromName || a.fromAddr} · {a.subject || "(Kein Betreff)"}
                  {accounts.length > 1 && ` · ${accountName(a.accountId)}`}
                </div>
              </div>
              <span className="att-date muted small">{listDate(a.date)}</span>
              <button className="icon-btn small" title="Speichern unter …" onClick={() => save(a)} disabled={saving === key}>
                {saving === key ? <LoaderCircle size={15} className="spin" /> : <Download size={15} />}
              </button>
              <button className="icon-btn small" title="Zur Nachricht" onClick={() => onOpenMessage(a)}>
                <SquareArrowOutUpRight size={15} />
              </button>
            </div>
          );
        })}
      </div>
      <footer className="statusbar">
        <span>Lokales Verzeichnis aller abgeglichenen Nachrichten (ohne Papierkorb und Spam).</span>
        <span className="statusbar-spacer" />
        {pending > 0 && (
          <span title="IMAP-Konten: beim nächsten Abgleich. Exchange-Konten: sobald die Nachricht geöffnet oder vorgeladen wurde.">
            {pending} Nachrichten mit Anhang noch nicht verzeichnet
          </span>
        )}
      </footer>
    </section>
  );
}
