import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Archive,
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  ChevronDown,
  ChevronRight,
  Clock,
  ClockArrowUp,
  ExternalLink,
  Filter,
  FolderInput,
  Inbox,
  LoaderCircle,
  Mail,
  MailOpen,
  Paperclip,
  Reply,
  SearchX,
  Star,
  Trash2,
  TriangleAlert,
} from "lucide-react";
import type { Draft, MessageSummary } from "../types";
import { formatSize, listDate } from "../format";
import { Avatar } from "./Avatar";
import { Popover } from "./Popover";
import { ContextMenu } from "./ContextMenu";
import {
  ALL_COLUMNS,
  ColumnId,
  DEFAULT_COL_WIDTHS,
  DEFAULT_DESCENDING,
  FILTER_LABELS,
  FolderView,
  LayoutSettings,
  ListFilter,
  QUICK_ACTIONS,
  QuickAction,
  Row,
  SORT_LABELS,
  SortKey,
  recipientLabel,
  senderLabel,
} from "../view";

interface Props {
  title: string;
  subtitle?: string;
  rows: Row[];
  messageCount: number;
  selectedId: number | null;
  loading: boolean;
  error: string | null;
  searchActive: boolean;
  canLoadOlder: boolean;
  loadingOlder: boolean;
  syncing: boolean;
  layout: LayoutSettings;
  view: FolderView;
  /** Im Gesendet-/Entwürfe-Ordner zeigt Outlook die Empfänger statt des Absenders. */
  showRecipients: boolean;
  folderName: (folderId: number) => string;
  onSelect: (m: MessageSummary) => void;
  onOpen: (m: MessageSummary) => void;
  onToggleGroup: (key: string) => void;
  onToggleThread: (key: string) => void;
  onView: (patch: Partial<FolderView>) => void;
  onColWidth: (id: ColumnId, width: number) => void;
  onLoadOlder: () => void;
  onRetry: () => void;
  /** Schnellaktion beim Überfahren einer Zeile; fehlt sie, werden keine Aktionen gezeigt. */
  onQuickAction?: (m: MessageSummary, action: QuickAction) => void;
  /** In „Zurückgestellt“ holt „Später erinnern“ die Nachricht zurück. */
  snoozeUndoes?: boolean;
  /** Zeilen, die gerade entfernt werden (klappen animiert zu) */
  leavingIds?: ReadonlySet<number>;
  /** Leerer Zustand mit eigenem Text (z. B. für „Zurückgestellt“) */
  emptyText?: string;
  /** Deutung der Suchanfrage durch die lokale, regelbasierte Suche */
  searchChips?: string[];
}

const QA_ICONS: Record<QuickAction, typeof Archive> = {
  archive: Archive,
  read: MailOpen,
  flag: Star,
  move: FolderInput,
  delete: Trash2,
  snooze: Clock,
};

/** Symbol und Beschriftung einer Schnellaktion für genau diese Nachricht. */
function actionInfo(m: MessageSummary, a: QuickAction, snoozeUndoes: boolean): { Icon: typeof Archive; label: string } {
  if (a === "read") return m.seen ? { Icon: Mail, label: "Als ungelesen markieren" } : { Icon: MailOpen, label: "Als gelesen markieren" };
  if (a === "flag" && m.flagged) return { Icon: Star, label: "Markierung entfernen" };
  if (a === "snooze" && snoozeUndoes) return { Icon: ClockArrowUp, label: "Jetzt wieder anzeigen" };
  if (a === "move") return { Icon: QA_ICONS.move, label: "Verschieben…" };
  if (a === "snooze") return { Icon: QA_ICONS.snooze, label: "Später erinnern…" };
  return { Icon: QA_ICONS[a], label: QUICK_ACTIONS.find((x) => x.id === a)?.label ?? a };
}

/** Reihenfolge im Rechtsklickmenü (alle Schnellaktionen, unabhängig von der Hover-Auswahl). */
const MENU_ACTIONS: QuickAction[] = ["read", "flag", "snooze", "archive", "move", "delete"];

function QuickActions({
  m,
  actions,
  keys,
  onAction,
  snoozeUndoes,
}: {
  m: MessageSummary;
  actions: QuickAction[];
  keys: Partial<Record<QuickAction, string>>;
  onAction: (m: MessageSummary, a: QuickAction) => void;
  snoozeUndoes: boolean;
}) {
  if (actions.length === 0) return null;
  return (
    <span className="quick-actions" onDoubleClick={(e) => e.stopPropagation()}>
      {actions.map((a) => {
        const { Icon, label: full } = actionInfo(m, a, snoozeUndoes);
        const base = full.replace(/…$/, "");
        const label = keys[a] ? `${base} (${keys[a]!.toUpperCase()})` : base;
        return (
          <span
            key={a}
            role="button"
            tabIndex={-1}
            className={`qa-btn qa-${a} ${a === "flag" && m.flagged ? "on" : ""}`}
            title={label}
            aria-label={label}
            onClick={(e) => {
              e.stopPropagation();
              onAction(m, a);
            }}
          >
            <Icon size={14} />
          </span>
        );
      })}
    </span>
  );
}

const SORT_CHOICES: SortKey[] = ["date", "from", "subject", "size", "unread", "flagged", "attachments"];
const FILTER_CHOICES: ListFilter[] = ["all", "unread", "flagged", "attachments"];

export function MessageList(p: Props) {
  const listRef = useRef<HTMLDivElement>(null);
  const [sortOpen, setSortOpen] = useState(false);
  const [filterOpen, setFilterOpen] = useState(false);
  const [ctx, setCtx] = useState<{ x: number; y: number; m: MessageSummary } | null>(null);
  const closeCtx = useCallback(() => setCtx(null), []);

  // Zu entfernende Zeilen: aktuelle Höhe festhalten, dann per CSS auf 0 zuklappen lassen
  useLayoutEffect(() => {
    const root = listRef.current;
    if (!root || !p.leavingIds?.size) return;
    for (const id of p.leavingIds) {
      const el = root.querySelector<HTMLElement>(`.message-row[data-id="${id}"]`);
      if (!el || el.hasAttribute("data-leaving")) continue;
      el.style.height = `${el.offsetHeight}px`;
      void el.offsetHeight; // Layout erzwingen, damit der Übergang bei dieser Höhe startet
      el.setAttribute("data-leaving", "");
    }
  }, [p.leavingIds]);

  useEffect(() => {
    if (p.selectedId == null) return;
    const el = listRef.current?.querySelector<HTMLElement>(`[data-id="${p.selectedId}"]`);
    el?.scrollIntoView({ block: "nearest" });
  }, [p.selectedId]);

  const columns = p.layout.listLayout === "columns";
  const widths = { ...DEFAULT_COL_WIDTHS, ...p.layout.colWidths };
  const visibleCols = ALL_COLUMNS.filter((c) => p.layout.columns.includes(c.id) && (c.id !== "folder" || p.searchActive));
  const gridTemplate = visibleCols.map((c) => (c.id === "subject" ? "minmax(120px, 1fr)" : `${widths[c.id]}px`)).join(" ");
  const sortLabel = p.view.sort === "from" && p.showRecipients ? "An" : SORT_LABELS[p.view.sort];

  const sortBy = (key: SortKey) => {
    if (key === p.view.sort) p.onView({ descending: !p.view.descending });
    else p.onView({ sort: key, descending: DEFAULT_DESCENDING[key] });
  };

  const empty = !p.error && !p.loading && p.messageCount === 0;

  return (
    <section className={`list-pane surface layout-${p.layout.listLayout}`} aria-label="Nachrichtenliste">
      <header className="pane-header">
        <div className="pane-title">
          <h1>{p.title}</h1>
          {p.subtitle && <div className="pane-sub">{p.subtitle}</div>}
        </div>
        {p.syncing && <LoaderCircle size={16} className="spin muted" aria-label="Synchronisierung läuft" />}
        <div className="pane-tools">
          <div className="account-menu-anchor">
            <button
              className={`pill-btn ${p.view.filter !== "all" ? "active" : ""}`}
              onClick={() => setFilterOpen(true)}
              title="Filter"
            >
              <Filter size={13} />
              <span>{FILTER_LABELS[p.view.filter]}</span>
            </button>
            <Popover open={filterOpen} onClose={() => setFilterOpen(false)} align="right">
              <div className="menu-caption">Anzeigen</div>
              {FILTER_CHOICES.map((f) => (
                <button
                  key={f}
                  className={`menu-item ${p.view.filter === f ? "checked" : ""}`}
                  onClick={() => {
                    p.onView({ filter: f });
                    setFilterOpen(false);
                  }}
                >
                  {FILTER_LABELS[f]}
                </button>
              ))}
              <div className="menu-caption small">Filtert die lokal geladenen Nachrichten dieses Ordners.</div>
            </Popover>
          </div>
          <div className="account-menu-anchor">
            <button className="pill-btn" onClick={() => setSortOpen(true)} title="Sortieren und gruppieren">
              <ArrowUpDown size={13} />
              <span>{sortLabel}</span>
              {p.view.descending ? <ArrowDown size={12} /> : <ArrowUp size={12} />}
            </button>
            <Popover open={sortOpen} onClose={() => setSortOpen(false)} align="right">
              <div className="menu-caption">Sortieren nach</div>
              {SORT_CHOICES.map((k) => (
                <button
                  key={k}
                  className={`menu-item ${p.view.sort === k ? "checked" : ""}`}
                  onClick={() => p.onView({ sort: k, descending: DEFAULT_DESCENDING[k] })}
                >
                  {k === "from" && p.showRecipients ? "An" : SORT_LABELS[k]}
                </button>
              ))}
              <div className="menu-caption small">Reihenfolge</div>
              <button className={`menu-item ${!p.view.descending ? "checked" : ""}`} onClick={() => p.onView({ descending: false })}>
                Aufsteigend
              </button>
              <button className={`menu-item ${p.view.descending ? "checked" : ""}`} onClick={() => p.onView({ descending: true })}>
                Absteigend
              </button>
              <div className="menu-caption small">Darstellung</div>
              <button className={`menu-item ${p.view.showGroups ? "checked" : ""}`} onClick={() => p.onView({ showGroups: !p.view.showGroups })}>
                In Gruppen anzeigen
              </button>
              <button
                className={`menu-item ${p.view.conversations ? "checked" : ""}`}
                onClick={() => p.onView({ conversations: !p.view.conversations })}
              >
                Als Unterhaltungen anzeigen
              </button>
            </Popover>
          </div>
        </div>
      </header>

      {p.searchActive && p.searchChips && p.searchChips.length > 0 && (
        <div className="search-chips" title="Regelbasierte Deutung der Eingabe (lokal, ohne KI)">
          <span className="muted small">Erkannt:</span>
          {p.searchChips.map((c) => (
            <span key={c} className="tag">
              {c}
            </span>
          ))}
        </div>
      )}

      {columns && (
        <div className="col-header" style={{ gridTemplateColumns: gridTemplate }} role="row">
          {visibleCols.map((c) => {
            const active = c.sort != null && (p.view.sort === c.sort || (c.id === "from" && p.view.sort === "to"));
            return (
              <div key={c.id} className={`col-head col-${c.id} ${active ? "active" : ""}`} role="columnheader">
                <button
                  className="col-head-btn"
                  disabled={!c.sort}
                  onClick={() => c.sort && sortBy(c.sort)}
                  title={c.sort ? `Nach ${c.label} sortieren` : c.label}
                  aria-sort={active ? (p.view.descending ? "descending" : "ascending") : undefined}
                >
                  {c.id === "status" ? (
                    <Mail size={12} />
                  ) : c.id === "flag" ? (
                    <Star size={12} />
                  ) : c.id === "attach" ? (
                    <Paperclip size={12} />
                  ) : (
                    <span>{c.id === "from" ? (p.showRecipients ? "An" : "Von") : c.label}</span>
                  )}
                  {active && c.id !== "status" && c.id !== "flag" && c.id !== "attach" &&
                    (p.view.descending ? <ArrowDown size={11} /> : <ArrowUp size={11} />)}
                </button>
                {c.id !== "subject" && widths[c.id] > 40 && (
                  <ColResizer width={widths[c.id]} onChange={(w) => p.onColWidth(c.id, w)} />
                )}
              </div>
            );
          })}
        </div>
      )}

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
        {!p.error && p.loading && p.messageCount === 0 && (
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
        {empty && (
          <div className="state-box">
            {p.searchActive ? <SearchX size={26} /> : <Inbox size={26} />}
            <p>
              {p.emptyText
                ? p.emptyText
                : p.searchActive
                ? "Keine Treffer in den bisher geladenen Nachrichten."
                : p.view.filter !== "all"
                  ? `Keine Nachrichten für den Filter „${FILTER_LABELS[p.view.filter]}“.`
                  : p.syncing
                    ? "Nachrichten werden abgerufen…"
                    : "Dieser Ordner ist leer."}
            </p>
            {p.view.filter !== "all" && (
              <button className="ghost-btn" onClick={() => p.onView({ filter: "all" })}>
                Filter aufheben
              </button>
            )}
          </div>
        )}

        {p.rows.map((r, i) => {
          if (r.kind === "group") {
            // Index im Schlüssel: Gruppen gleichen Namens können (z. B. mit Unterhaltungen) mehrfach vorkommen
            return (
              <button key={`g:${i}:${r.key}`} className="group-label" onClick={() => p.onToggleGroup(r.key)} aria-expanded={!r.collapsed}>
                {r.collapsed ? <ChevronRight size={13} /> : <ChevronDown size={13} />}
                <span>{r.label}</span>
                <span className="group-count">
                  {r.count}
                  {r.unread > 0 && ` · ${r.unread} ungelesen`}
                </span>
              </button>
            );
          }
          const m = r.msg;
          const selected = p.selectedId === m.id;
          const unread = r.expanded || r.threadSize === 1 ? !m.seen : r.threadUnread > 0;
          const who = p.showRecipients ? recipientLabel(m) : senderLabel(m);
          const toggle =
            r.threadKey && r.depth === 0 ? (
              <span
                className="thread-toggle"
                role="button"
                aria-label={r.expanded ? "Unterhaltung zuklappen" : "Unterhaltung aufklappen"}
                onClick={(e) => {
                  e.stopPropagation();
                  p.onToggleThread(r.threadKey!);
                }}
                onDoubleClick={(e) => e.stopPropagation()}
              >
                {r.expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
              </span>
            ) : null;
          const common = {
            "data-id": m.id,
            role: "option",
            "aria-selected": selected,
            onClick: () => p.onSelect(m),
            onDoubleClick: () => p.onOpen(m),
            onContextMenu: (e: React.MouseEvent<HTMLElement>) => {
              e.preventDefault();
              p.onSelect(m);
              // Menütaste/Umschalt+F10 liefern keine Mausposition – dann an der Zeile öffnen
              let { clientX: x, clientY: y } = e;
              if (x === 0 && y === 0) {
                const r = e.currentTarget.getBoundingClientRect();
                x = r.left + 24;
                y = r.top + r.height / 2;
              }
              setCtx({ x, y, m });
            },
          };
          const cls = `message-row ${selected ? "selected" : ""} ${unread ? "unread" : ""} ${r.depth ? "child" : ""}`;
          const qa = p.onQuickAction ? (
            <QuickActions
              m={m}
              actions={p.layout.quickActions}
              keys={p.layout.actionKeys}
              onAction={p.onQuickAction}
              snoozeUndoes={!!p.snoozeUndoes}
            />
          ) : null;

          if (columns) {
            return (
              <button key={m.id} {...common} className={`${cls} grid-row`} style={{ gridTemplateColumns: gridTemplate }}>
                {visibleCols.map((c) => (
                  <span key={c.id} className={`cell cell-${c.id}`}>
                    {c.id === "status" &&
                      (m.answered ? (
                        <Reply size={13} aria-label="Beantwortet" />
                      ) : m.seen ? (
                        <MailOpen size={13} className="faint" aria-label="Gelesen" />
                      ) : (
                        <Mail size={13} className="accent" aria-label="Ungelesen" />
                      ))}
                    {c.id === "flag" && m.flagged && <Star size={13} className="flag" aria-label="Markiert" />}
                    {c.id === "attach" && m.hasAttachments && <Paperclip size={13} aria-label="Mit Anhang" />}
                    {c.id === "from" && <span className="ellipsis">{who}</span>}
                    {c.id === "subject" && (
                      <>
                        {toggle}
                        <span className="ellipsis">{m.subject || "(Kein Betreff)"}</span>
                        {r.threadKey && r.depth === 0 && <span className="thread-count">{r.threadSize}</span>}
                        {p.layout.previewLines > 0 && m.preview && <span className="cell-preview ellipsis">{m.preview}</span>}
                      </>
                    )}
                    {c.id === "date" && listDate(m.date)}
                    {c.id === "size" && formatSize(m.size)}
                    {c.id === "folder" && <span className="ellipsis">{p.folderName(m.folderId)}</span>}
                  </span>
                ))}
                {qa}
              </button>
            );
          }

          return (
            <button key={m.id} {...common} className={cls}>
              <span className="unread-dot" aria-label={unread ? "Ungelesen" : undefined}>
                {toggle}
              </span>
              {p.layout.showAvatars && r.depth === 0 && (
                <span className="row-avatar">
                  <Avatar
                    name={p.showRecipients ? m.toDisplay : m.fromName}
                    address={p.showRecipients ? m.toDisplay : m.fromAddr}
                    size={p.layout.density === "compact" ? 26 : 32}
                  />
                </span>
              )}
              <div className="row-main">
                <div className="row-top">
                  <span className="row-sender">{who}</span>
                  {r.threadKey && r.depth === 0 && <span className="thread-count">{r.threadSize}</span>}
                  <span className="row-icons">
                    {m.answered && <Reply size={13} aria-label="Beantwortet" />}
                    {m.hasAttachments && <Paperclip size={13} aria-label="Mit Anhang" />}
                    {m.flagged && <Star size={13} className="flag" aria-label="Markiert" />}
                  </span>
                  <span className="row-date">{listDate(m.date)}</span>
                </div>
                <div className="row-subject">{m.subject || "(Kein Betreff)"}</div>
                {p.layout.previewLines > 0 && <div className="row-preview">{m.preview || " "}</div>}
              </div>
              {qa}
            </button>
          );
        })}

        {!p.searchActive && p.canLoadOlder && p.messageCount > 0 && (
          <div className="load-older">
            <button className="ghost-btn" onClick={p.onLoadOlder} disabled={p.loadingOlder}>
              {p.loadingOlder ? <LoaderCircle size={14} className="spin" /> : null}
              Ältere Nachrichten vom Server laden
            </button>
          </div>
        )}
      </div>
      {ctx && (
        <ContextMenu x={ctx.x} y={ctx.y} onClose={closeCtx} label="Nachrichtenoptionen">
          <button
            className="menu-item"
            onClick={() => {
              setCtx(null);
              p.onOpen(ctx.m);
            }}
          >
            <ExternalLink size={15} /> Öffnen
          </button>
          {p.onQuickAction && <div className="menu-sep" role="separator" />}
          {p.onQuickAction &&
            MENU_ACTIONS.map((a) => {
              const { Icon, label } = actionInfo(ctx.m, a, !!p.snoozeUndoes);
              const key = p.layout.actionKeys[a];
              return (
                <button
                  key={a}
                  className={`menu-item ${a === "delete" ? "danger" : ""}`}
                  onClick={() => {
                    const m = ctx.m;
                    setCtx(null);
                    p.onQuickAction!(m, a);
                  }}
                >
                  <Icon size={15} /> {label}
                  {key && <kbd className="menu-key">{key.toUpperCase()}</kbd>}
                </button>
              );
            })}
        </ContextMenu>
      )}
    </section>
  );
}

function ColResizer({ width, onChange }: { width: number; onChange: (w: number) => void }) {
  const start = (e: React.PointerEvent) => {
    e.preventDefault();
    e.stopPropagation();
    const x0 = e.clientX;
    const move = (ev: PointerEvent) => onChange(Math.min(600, Math.max(50, width + ev.clientX - x0)));
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  return <span className="col-resizer" onPointerDown={start} role="separator" aria-orientation="vertical" />;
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
        <div className="pane-title">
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
              <div className="row-preview">{d.body.trim().slice(0, 140) || " "}</div>
            </div>
          </button>
        ))}
      </div>
    </section>
  );
}
