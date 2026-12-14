// Ansichtseinstellungen der Nachrichtenliste: Layout (global) und Ordneransicht
// (Sortierung, Filter, Gruppen, Unterhaltungen – pro Ordner wie in Evolution).
// Gespeichert wird nur in localStorage; es sind keine Konten- oder Zugangsdaten enthalten.

import type { MessageSummary } from "./types";
import { dateGroup } from "./format";

export type ReadingPanePos = "right" | "bottom" | "off";
export type ListLayout = "compact" | "columns";
export type Density = "roomy" | "medium" | "compact";
export type SortKey = "date" | "from" | "to" | "subject" | "size" | "flagged" | "attachments" | "unread";
export type ListFilter = "all" | "unread" | "flagged" | "attachments";
export type ColumnId = "status" | "flag" | "attach" | "from" | "subject" | "date" | "size" | "folder";

export interface LayoutSettings {
  readingPane: ReadingPanePos;
  listLayout: ListLayout;
  density: Density;
  previewLines: 0 | 1 | 2 | 3;
  showAvatars: boolean;
  showStatusbar: boolean;
  toolbarLabels: boolean;
  zoom: number;
  columns: ColumnId[];
  colWidths: Partial<Record<ColumnId, number>>;
  listWidth: number;
  listHeight: number;
  sidebarWidth: number;
  /** Schnellaktionen beim Überfahren einer Zeile (höchstens 4, Reihenfolge = Anzeige) */
  quickActions: QuickAction[];
  /** Optionale Einzeltasten (ohne Strg) je Aktion */
  actionKeys: Partial<Record<QuickAction, string>>;
}

/** Schnellaktionen in der Nachrichtenliste (beim Überfahren einer Zeile) und per Taste */
export type QuickAction = "archive" | "read" | "flag" | "move" | "delete" | "snooze";

export const QUICK_ACTIONS: { id: QuickAction; label: string }[] = [
  { id: "archive", label: "Archivieren" },
  { id: "read", label: "Gelesen/Ungelesen" },
  { id: "flag", label: "Markieren" },
  { id: "snooze", label: "Später erinnern" },
  { id: "move", label: "Verschieben" },
  { id: "delete", label: "Löschen" },
];

export interface FolderView {
  sort: SortKey;
  descending: boolean;
  filter: ListFilter;
  showGroups: boolean;
  conversations: boolean;
}

export const ALL_COLUMNS: { id: ColumnId; label: string; sort?: SortKey; fixed?: boolean }[] = [
  { id: "status", label: "Status", sort: "unread" },
  { id: "flag", label: "Markierung", sort: "flagged" },
  { id: "attach", label: "Anlage", sort: "attachments" },
  { id: "from", label: "Von / An", sort: "from" },
  { id: "subject", label: "Betreff", sort: "subject", fixed: true },
  { id: "date", label: "Datum", sort: "date" },
  { id: "size", label: "Größe", sort: "size" },
  { id: "folder", label: "Ordner" },
];

export const DEFAULT_COL_WIDTHS: Record<ColumnId, number> = {
  status: 26,
  flag: 26,
  attach: 26,
  from: 200,
  subject: 0, // nimmt den restlichen Platz ein
  date: 120,
  size: 72,
  folder: 130,
};

export const SORT_LABELS: Record<SortKey, string> = {
  date: "Datum",
  from: "Von",
  to: "An",
  subject: "Betreff",
  size: "Größe",
  flagged: "Markierung",
  attachments: "Anlagen",
  unread: "Gelesen-Status",
};

export const FILTER_LABELS: Record<ListFilter, string> = {
  all: "Alle",
  unread: "Ungelesen",
  flagged: "Markiert",
  attachments: "Mit Anlagen",
};

/** Sinnvolle Standardrichtung je Sortierfeld (wie Outlook: neueste/größte/markierte zuerst). */
export const DEFAULT_DESCENDING: Record<SortKey, boolean> = {
  date: true,
  from: false,
  to: false,
  subject: false,
  size: true,
  flagged: true,
  attachments: true,
  unread: true,
};

export const DEFAULT_LAYOUT: LayoutSettings = {
  readingPane: "right",
  listLayout: "compact",
  density: "medium",
  previewLines: 2,
  showAvatars: false,
  showStatusbar: true,
  toolbarLabels: true,
  zoom: 1,
  columns: ["status", "flag", "attach", "from", "subject", "date", "size"],
  colWidths: {},
  listWidth: 380,
  listHeight: 300,
  sidebarWidth: 236,
  quickActions: ["archive", "read", "snooze", "delete"],
  actionKeys: {},
};

export const DEFAULT_FOLDER_VIEW: FolderView = {
  sort: "date",
  descending: true,
  filter: "all",
  showGroups: true,
  conversations: false,
};

export interface Preset {
  id: string;
  name: string;
  hint: string;
  layout: Pick<LayoutSettings, "readingPane" | "listLayout">;
}

/** Vorlagen wie „Ansicht ändern“ in Outlook, ergänzt um Evolutions klassische Ansicht. */
export const PRESETS: Preset[] = [
  { id: "compact", name: "Kompakt", hint: "Mehrzeilige Liste, Lesebereich rechts", layout: { readingPane: "right", listLayout: "compact" } },
  { id: "single", name: "Einzeln", hint: "Spaltenliste, Lesebereich rechts", layout: { readingPane: "right", listLayout: "columns" } },
  { id: "classic", name: "Klassisch", hint: "Spaltenliste, Lesebereich unten", layout: { readingPane: "bottom", listLayout: "columns" } },
  { id: "preview", name: "Vorschau", hint: "Nur Liste, Lesen mit Doppelklick", layout: { readingPane: "off", listLayout: "columns" } },
];

export function activePreset(l: LayoutSettings): string | null {
  return PRESETS.find((p) => p.layout.readingPane === l.readingPane && p.layout.listLayout === l.listLayout)?.id ?? null;
}

// ---------------------------------------------------------------- Speicher

function read<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return fallback;
    const v = JSON.parse(raw);
    return v && typeof v === "object" ? { ...fallback, ...v } : fallback;
  } catch {
    return fallback;
  }
}

export function loadLayout(): LayoutSettings {
  const l = read<LayoutSettings>("view.layout", { ...DEFAULT_LAYOUT, listWidth: Number(localStorage.getItem("listWidth")) || 380 });
  const known = new Set(ALL_COLUMNS.map((c) => c.id));
  l.columns = l.columns.filter((c) => known.has(c));
  if (!l.columns.includes("subject")) l.columns.push("subject");
  l.zoom = Math.min(1.5, Math.max(0.8, Number(l.zoom) || 1));
  const qa = new Set(QUICK_ACTIONS.map((a) => a.id));
  l.quickActions = (Array.isArray(l.quickActions) ? l.quickActions : DEFAULT_LAYOUT.quickActions).filter((a) => qa.has(a)).slice(0, 4);
  const keys: Partial<Record<QuickAction, string>> = {};
  for (const [k, v] of Object.entries(l.actionKeys && typeof l.actionKeys === "object" ? l.actionKeys : {})) {
    if (qa.has(k as QuickAction) && typeof v === "string" && /^[a-z0-9]$/.test(v)) keys[k as QuickAction] = v;
  }
  l.actionKeys = keys;
  return l;
}

export function saveLayout(l: LayoutSettings) {
  localStorage.setItem("view.layout", JSON.stringify(l));
}

export function loadDefaultFolderView(): FolderView {
  return read<FolderView>("view.folderDefault", DEFAULT_FOLDER_VIEW);
}

export function loadFolderViews(): Record<string, FolderView> {
  try {
    const v = JSON.parse(localStorage.getItem("view.folders") || "{}");
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

export function saveFolderViews(defaultView: FolderView, perFolder: Record<string, FolderView>) {
  localStorage.setItem("view.folderDefault", JSON.stringify(defaultView));
  localStorage.setItem("view.folders", JSON.stringify(perFolder));
}

// ---------------------------------------------------------------- Betreff, Größe, Gruppen

const PREFIX_RE = /^\s*(re|aw|antw|wg|fw|fwd|sv|vs|tr|rif|r|res|enc)\s*(\[\d+\]|\(\d+\))?\s*:\s*/i;

/** Betreff ohne „Re:“, „AW:“, „WG:“ … (gleiche Regeln wie im Rust-Kern). */
export function normalizeSubject(s: string): string {
  let out = s;
  for (let i = 0; i < 10; i++) {
    const n = out.replace(PREFIX_RE, "");
    if (n === out) break;
    out = n;
  }
  return out.trim();
}

function sizeBucket(bytes: number): string {
  if (bytes > 5 * 1024 * 1024) return "Riesig (> 5 MB)";
  if (bytes > 1024 * 1024) return "Sehr groß (1–5 MB)";
  if (bytes > 100 * 1024) return "Groß (100 KB – 1 MB)";
  if (bytes > 25 * 1024) return "Mittel (25–100 KB)";
  if (bytes > 10 * 1024) return "Klein (10–25 KB)";
  return "Sehr klein (< 10 KB)";
}

export function senderLabel(m: MessageSummary): string {
  return m.fromName || m.fromAddr || "(Unbekannter Absender)";
}

export function recipientLabel(m: MessageSummary): string {
  return m.toDisplay || "(Keine Empfänger)";
}

function groupLabel(m: MessageSummary, sort: SortKey, showRecipients: boolean): string {
  switch (sort) {
    case "date":
      return dateGroup(m.date);
    case "from":
      return showRecipients ? recipientLabel(m) : senderLabel(m);
    case "to":
      return recipientLabel(m);
    case "subject":
      return normalizeSubject(m.subject) || "(Kein Betreff)";
    case "size":
      return sizeBucket(m.size);
    case "flagged":
      return m.flagged ? "Markiert" : "Nicht markiert";
    case "attachments":
      return m.hasAttachments ? "Mit Anlagen" : "Ohne Anlagen";
    case "unread":
      return m.seen ? "Gelesen" : "Ungelesen";
  }
}

// ---------------------------------------------------------------- Unterhaltungen

function refIds(m: MessageSummary): string[] {
  const ids = (m.references ?? "").split(/\s+/).filter(Boolean);
  if (m.inReplyTo) ids.push(m.inReplyTo);
  return ids;
}

/**
 * Fasst die geladenen Nachrichten zu Unterhaltungen zusammen: über Message-ID,
 * In-Reply-To und References; Nachrichten ohne diese Kopfzeilen, deren Betreff
 * mit „AW:“/„Re:“ beginnt, werden über den bereinigten Betreff zugeordnet.
 * Ergebnis: Unterhaltungsschlüssel je Nachrichten-ID.
 */
export function threadKeys(messages: MessageSummary[]): Map<number, string> {
  const parent = new Map<string, string>();
  const find = (x: string): string => {
    let r = x;
    while (parent.has(r) && parent.get(r) !== r) r = parent.get(r)!;
    let c = x;
    while (c !== r) {
      const n = parent.get(c)!;
      parent.set(c, r);
      c = n;
    }
    return r;
  };
  const union = (a: string, b: string) => {
    const ra = find(a);
    const rb = find(b);
    if (ra !== rb) parent.set(ra, rb);
  };
  const nodeOf = (m: MessageSummary) => (m.messageId ? `id:${m.messageId}` : `msg:${m.id}`);

  const bySubject = new Map<string, string>();
  for (const m of messages) {
    const node = nodeOf(m);
    if (!parent.has(node)) parent.set(node, node);
    for (const r of refIds(m)) {
      const rn = `id:${r}`;
      if (!parent.has(rn)) parent.set(rn, rn);
      union(node, rn);
    }
  }
  // Betreff-Rückfall nur für Antworten ohne Verweis-Kopfzeilen
  for (const m of messages) {
    const norm = normalizeSubject(m.subject).toLowerCase();
    if (!norm) continue;
    const key = `subj:${norm}`;
    const isReply = norm !== m.subject.trim().toLowerCase();
    if (!bySubject.has(key)) bySubject.set(key, nodeOf(m));
    if (isReply && refIds(m).length === 0) union(nodeOf(m), bySubject.get(key)!);
  }
  const out = new Map<number, string>();
  for (const m of messages) out.set(m.id, find(nodeOf(m)));
  return out;
}

// ---------------------------------------------------------------- Zeilenmodell

export type Row =
  | { kind: "group"; key: string; label: string; count: number; unread: number; collapsed: boolean }
  | {
      kind: "msg";
      msg: MessageSummary;
      depth: 0 | 1;
      threadKey: string | null;
      threadSize: number;
      threadUnread: number;
      expanded: boolean;
    };

export interface RowOptions {
  view: FolderView;
  grouped: boolean;
  showRecipients: boolean;
  collapsedGroups: Set<string>;
  expandedThreads: Set<string>;
}

/** Baut die sichtbaren Zeilen: Gruppenköpfe, Unterhaltungen (ein-/ausgeklappt) und Nachrichten. */
export function buildRows(messages: MessageSummary[], o: RowOptions): Row[] {
  // 1. Einheiten bilden: einzelne Nachrichten oder Unterhaltungen (an der Position ihres ersten Mitglieds)
  type Unit = { head: MessageSummary; members: MessageSummary[]; key: string | null };
  const units: Unit[] = [];
  if (o.view.conversations) {
    const keys = threadKeys(messages);
    const byKey = new Map<string, Unit>();
    for (const m of messages) {
      const k = keys.get(m.id)!;
      const u = byKey.get(k);
      if (u) u.members.push(m);
      else {
        const nu: Unit = { head: m, members: [m], key: k };
        byKey.set(k, nu);
        units.push(nu);
      }
    }
  } else {
    for (const m of messages) units.push({ head: m, members: [m], key: null });
  }

  // 2. Zeilen mit Gruppenköpfen
  const rows: Row[] = [];
  let currentGroup: Extract<Row, { kind: "group" }> | null = null;
  for (const u of units) {
    if (o.grouped) {
      const label = groupLabel(u.head, o.view.sort, o.showRecipients);
      const gkey = label.toLowerCase();
      if (!currentGroup || currentGroup.key !== gkey) {
        currentGroup = { kind: "group", key: gkey, label, count: 0, unread: 0, collapsed: o.collapsedGroups.has(gkey) };
        rows.push(currentGroup);
      }
      currentGroup.count += u.members.length;
      currentGroup.unread += u.members.filter((m) => !m.seen).length;
      if (currentGroup.collapsed) continue;
    }
    const size = u.members.length;
    const unread = u.members.filter((m) => !m.seen).length;
    const expanded = u.key != null && size > 1 && o.expandedThreads.has(u.key);
    rows.push({
      kind: "msg",
      msg: u.head,
      depth: 0,
      threadKey: size > 1 ? u.key : null,
      threadSize: size,
      threadUnread: unread,
      expanded,
    });
    if (expanded) {
      const rest = u.members.filter((m) => m !== u.head).sort((a, b) => b.date - a.date);
      for (const m of rest) {
        rows.push({ kind: "msg", msg: m, depth: 1, threadKey: u.key, threadSize: 1, threadUnread: m.seen ? 0 : 1, expanded: false });
      }
    }
  }
  return rows;
}
