import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ask } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  Archive,
  ArrowLeft,
  BookUser,
  CalendarDays,
  Clock,
  FolderInput,
  Forward,
  LayoutPanelLeft,
  LoaderCircle,
  MailOpen,
  Mail,
  PanelLeft,
  Paperclip,
  RefreshCw,
  Reply,
  ReplyAll,
  Search,
  SquarePen,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import { api, errorMessage, type ListQuery } from "./api";
import type {
  Account,
  AppInfo,
  AttachmentEntry,
  Draft,
  Favorite,
  Folder,
  LocalCounts,
  MailChangedEvent,
  MessageDetail,
  MessageSummary,
  SnoozedMessage,
  SyncStatusEvent,
} from "./types";
import { DraftList, MessageList } from "./components/MessageList";
import { ReadingPane } from "./components/ReadingPane";
import { Composer } from "./components/Composer";
import { SetupWizard } from "./components/SetupWizard";
import { Selection, Sidebar, ThemePref, UNDO_DELAYS, folderLabel, sortFolders } from "./components/Sidebar";
import { Popover } from "./components/Popover";
import { TitleBar } from "./components/TitleBar";
import { ViewPanel } from "./components/ViewPanel";
import { CalendarView } from "./components/CalendarView";
import { ContactsView } from "./components/ContactsView";
import { AttachmentsView } from "./components/AttachmentsView";
import { SendersView } from "./components/SendersView";
import { IdentitiesDialog } from "./components/IdentitiesDialog";
import { NewFolderDialog } from "./components/NewFolderDialog";
import { SnoozeMenu, formatWhen } from "./components/SnoozeMenu";
import {
  DEFAULT_FOLDER_VIEW,
  DEFAULT_LAYOUT,
  FILTER_LABELS,
  FolderView,
  LayoutSettings,
  QuickAction,
  buildRows,
  loadDefaultFolderView,
  loadFolderViews,
  loadLayout,
  saveFolderViews,
  saveLayout,
} from "./view";

const PAGE = 500;
/** Dauer der Ausblend-Animation einer Zeile (muss zu .message-row[data-leaving] passen) */
const ROW_OUT_MS = 220;

type Module = "mail" | "calendar" | "contacts" | "attachments";

/** Nachricht in der Sendewarteschlange („Senden rückgängig machen“) */
interface PendingSend {
  id: number;
  draft: Draft;
  sendAt: number;
}

function loadUndoDelay(): number {
  const v = Number(localStorage.getItem("send.undoDelay") ?? "10");
  return (UNDO_DELAYS as readonly number[]).includes(v) ? v : 10;
}

/** Zerlegt einen mailto:-Link in Empfänger, Betreff und Text. */
function parseMailto(href: string): { to: string; subject: string; body: string } {
  const rest = href.slice(7);
  const [addr, query = ""] = rest.split("?", 2);
  const params = new URLSearchParams(query);
  const dec = (v: string) => {
    try {
      return decodeURIComponent(v);
    } catch {
      return v;
    }
  };
  return { to: dec(addr ?? ""), subject: params.get("subject") ?? "", body: params.get("body") ?? "" };
}
interface Toast {
  id: number;
  text: string;
  kind: "info" | "error";
}

function emptyDraft(accountId: number, to = ""): Draft {
  return { id: null, accountId, to, cc: "", bcc: "", subject: "", body: "", attachments: [] };
}

function isEditable(t: EventTarget | null): boolean {
  const el = t as HTMLElement | null;
  if (!el) return false;
  return el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable;
}

export default function App() {
  const [info, setInfo] = useState<AppInfo>({ version: "", backdrop: "none", platform: "" });
  const [accounts, setAccounts] = useState<Account[] | null>(null);
  const [folders, setFolders] = useState<Record<number, Folder[]>>({});
  const [selection, setSelection] = useState<Selection | null>(null);
  const [messages, setMessages] = useState<MessageSummary[]>([]);
  /** Nachrichten, die gerade aus der Liste herausanimiert werden */
  const [leaving, setLeaving] = useState<ReadonlySet<number>>(new Set());
  /** Nachrichten, deren Löschen/Verschieben auf dem Server noch läuft: bleiben ausgeblendet */
  const pendingRemoval = useRef(new Set<number>());
  const withoutPending = (l: MessageSummary[]) =>
    pendingRemoval.current.size ? l.filter((m) => !pendingRemoval.current.has(m.id)) : l;
  const [localCount, setLocalCount] = useState(0);
  const [limit, setLimit] = useState(PAGE);
  const [listLoading, setListLoading] = useState(false);
  const [listError, setListError] = useState<string | null>(null);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [query, setQuery] = useState("");
  const [searchResults, setSearchResults] = useState<MessageSummary[] | null>(null);
  /** Erzwingt eine erneute Suche (z. B. wenn eine Nachricht nach einem Fehler zurückkehrt) */
  const [searchNonce, setSearchNonce] = useState(0);
  const [syncing, setSyncing] = useState<Record<number, boolean>>({});
  const [syncErrors, setSyncErrors] = useState<Record<number, string | null>>({});
  const [composer, setComposer] = useState<{ key: number; draft: Draft } | null>(null);
  const [wizardOpen, setWizardOpen] = useState(false);
  const [drafts, setDrafts] = useState<Draft[]>([]);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [theme, setTheme] = useState<ThemePref>(() => (localStorage.getItem("theme") as ThemePref) || "system");
  const [moveOpen, setMoveOpen] = useState(false);
  const [sidebarHidden, setSidebarHidden] = useState(() => window.innerWidth < 980);
  const [module, setModule] = useState<Module>(() => {
    const m = localStorage.getItem("view.module");
    return m === "calendar" || m === "contacts" || m === "attachments" ? m : "mail";
  });
  const [layout, setLayout] = useState<LayoutSettings>(loadLayout);
  useEffect(() => localStorage.setItem("view.module", module), [module]);
  const [defaultView, setDefaultView] = useState<FolderView>(loadDefaultFolderView);
  const [folderViews, setFolderViews] = useState<Record<string, FolderView>>(loadFolderViews);
  const [viewOpen, setViewOpen] = useState(false);
  const [readerOpen, setReaderOpen] = useState(false);
  const [collapsedGroups, setCollapsedGroups] = useState<Set<string>>(() => new Set());
  const [expandedThreads, setExpandedThreads] = useState<Set<string>>(() => new Set());
  const [matchingCount, setMatchingCount] = useState(0);
  const [searchInterp, setSearchInterp] = useState<string[]>([]);
  const [favorites, setFavorites] = useState<Favorite[]>([]);
  const [counts, setCounts] = useState<LocalCounts>({ snoozed: 0, unindexedAttachments: 0 });
  const [snoozeOpen, setSnoozeOpen] = useState(false);
  const [identitiesFor, setIdentitiesFor] = useState<Account | null>(null);
  const [newFolder, setNewFolder] = useState<{ account: Account; parentId: number | null } | null>(null);
  const [attachmentAddress, setAttachmentAddress] = useState<string | null>(null);
  const [undoDelay, setUndoDelay] = useState(loadUndoDelay);
  const [pending, setPending] = useState<PendingSend[]>([]);
  const [, setTick] = useState(0);
  const sendTimers = useRef(new Map<number, number>());
  const pendingOpenRef = useRef<number | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  useEffect(() => localStorage.setItem("send.undoDelay", String(undoDelay)), [undoDelay]);

  // ---------------------------------------------------------------- Hilfen
  const toast = useCallback((text: string, kind: "info" | "error" = "info") => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t.slice(-3), { id, text, kind }]);
    window.setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === "error" ? 8000 : 4500);
  }, []);

  const currentFolder = useMemo(() => {
    if (selection?.kind !== "folder") return null;
    return (folders[selection.accountId] ?? []).find((f) => f.id === selection.folderId) ?? null;
  }, [selection, folders]);

  const currentAccountId = selection?.kind === "folder" ? selection.accountId : accounts?.[0]?.id ?? null;
  const visible = searchResults ?? messages;
  const selectedSummary = visible.find((m) => m.id === selectedId) ?? null;

  // ---------------------------------------------------------------- Ansicht
  const folderKey = selection?.kind === "folder" ? String(selection.folderId) : null;
  const folderView = (folderKey && folderViews[folderKey]) || defaultView;
  const showRecipients = !searchResults && (currentFolder?.role === "sent" || currentFolder?.role === "drafts");
  const listQuery = useMemo<ListQuery>(
    () => ({
      sort: folderView.sort === "from" && showRecipients ? "to" : folderView.sort,
      descending: folderView.descending,
      filter: folderView.filter,
    }),
    [folderView.sort, folderView.descending, folderView.filter, showRecipients],
  );
  const queryRef = useRef(listQuery);
  queryRef.current = listQuery;

  const rows = useMemo(
    () =>
      buildRows(visible, {
        view: folderView,
        grouped: folderView.showGroups,
        showRecipients,
        collapsedGroups,
        expandedThreads,
      }),
    [visible, folderView, showRecipients, collapsedGroups, expandedThreads],
  );
  const navIds = useMemo(
    () => rows.flatMap((r) => (r.kind === "msg" && !leaving.has(r.msg.id) ? [r.msg.id] : [])),
    [rows, leaving],
  );

  const updateLayout = useCallback((patch: Partial<LayoutSettings>) => setLayout((l) => ({ ...l, ...patch })), []);
  const updateView = (patch: Partial<FolderView>) => {
    const next = { ...folderView, ...patch };
    if (folderKey) setFolderViews((v) => ({ ...v, [folderKey]: next }));
    else setDefaultView(next);
  };

  useEffect(() => {
    const t = window.setTimeout(() => saveLayout(layout), 300);
    return () => window.clearTimeout(t);
  }, [layout]);
  useEffect(() => saveFolderViews(defaultView, folderViews), [defaultView, folderViews]);
  useEffect(() => {
    getCurrentWebview()
      .setZoom(layout.zoom)
      .catch(() => undefined);
  }, [layout.zoom]);
  useEffect(() => {
    if (layout.readingPane !== "off") setReaderOpen(false);
  }, [layout.readingPane]);

  // ---------------------------------------------------------------- Darstellung
  useEffect(() => {
    localStorage.setItem("theme", theme);
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const dark = theme === "dark" || (theme === "system" && mq.matches);
      document.documentElement.dataset.theme = dark ? "dark" : "light";
    };
    apply();
    api.setWindowTheme(theme).catch(() => undefined);
    mq.addEventListener("change", apply);
    return () => mq.removeEventListener("change", apply);
  }, [theme]);

  useEffect(() => {
    api.appInfo().then((i) => {
      setInfo(i);
      document.documentElement.dataset.backdrop = i.backdrop;
      document.documentElement.dataset.platform = i.platform;
    });
    // Windows-Akzentfarbe übernehmen (wie im Explorer und in Rustyfiles)
    api
      .accentColors()
      .then((c) => {
        const root = document.documentElement.style;
        if (c.base) root.setProperty("--sys-accent", c.base);
        if (c.light1) root.setProperty("--sys-accent-light", c.light1);
        if (c.light2) root.setProperty("--sys-accent-lighter", c.light2);
        if (c.dark1) root.setProperty("--sys-accent-dark", c.dark1);
      })
      .catch(() => undefined);
    const onResize = () => {
      if (window.innerWidth < 980) setSidebarHidden(true);
    };
    window.addEventListener("resize", onResize);
    // Browser-Kontextmenü (Neu laden, Untersuchen …) außerhalb von Eingabefeldern unterdrücken
    const onContext = (e: MouseEvent) => {
      if (!isEditable(e.target)) e.preventDefault();
    };
    window.addEventListener("contextmenu", onContext);
    return () => {
      window.removeEventListener("resize", onResize);
      window.removeEventListener("contextmenu", onContext);
    };
  }, []);

  // ---------------------------------------------------------------- Daten laden
  const loadAccounts = useCallback(async () => {
    try {
      const list = await api.listAccounts();
      setAccounts(list);
      if (list.length === 0) setWizardOpen(true);
      return list;
    } catch (e) {
      toast(errorMessage(e), "error");
      setAccounts([]);
      return [];
    }
  }, [toast]);

  const loadFolders = useCallback(async (accountId: number) => {
    try {
      const list = await api.listFolders(accountId);
      setFolders((f) => ({ ...f, [accountId]: list }));
    } catch {
      /* Konto wurde evtl. entfernt */
    }
  }, []);

  const loadDrafts = useCallback(() => {
    api.listDrafts().then(setDrafts).catch(() => undefined);
  }, []);

  const loadFavorites = useCallback(() => {
    api.listFavorites().then(setFavorites).catch(() => undefined);
  }, []);
  const loadCounts = useCallback(() => {
    api.localCounts().then(setCounts).catch(() => undefined);
  }, []);

  useEffect(() => {
    loadAccounts().then((list) => list.forEach((a) => loadFolders(a.id)));
    loadDrafts();
    loadFavorites();
    loadCounts();
  }, [loadAccounts, loadFolders, loadDrafts, loadFavorites, loadCounts]);

  // Standardauswahl: Posteingang des ersten Kontos
  useEffect(() => {
    if (selection || !accounts?.length) return;
    for (const a of accounts) {
      const inbox = (folders[a.id] ?? []).find((f) => f.role === "inbox");
      if (inbox) {
        setSelection({ kind: "folder", folderId: inbox.id, accountId: a.id });
        return;
      }
    }
  }, [accounts, folders, selection]);

  const selectionRef = useRef(selection);
  selectionRef.current = selection;
  const limitRef = useRef(limit);
  limitRef.current = limit;

  const requestRef = useRef(0);
  const loadList = useCallback(async (silent = false) => {
    const sel = selectionRef.current;
    if (sel?.kind !== "folder" && sel?.kind !== "snoozed" && sel?.kind !== "person") return;
    const req = ++requestRef.current;
    if (!silent) setListLoading(true);
    try {
      let page;
      if (sel.kind === "folder") {
        page = await api.listMessages(sel.folderId, 0, limitRef.current, queryRef.current);
      } else {
        const list = sel.kind === "snoozed" ? await api.listSnoozed() : await api.messagesForAddress(sel.address);
        page = { messages: list, localCount: list.length, matchingCount: list.length };
      }
      // Nur die jüngste Anfrage übernehmen (Ordner- oder Ansichtswechsel während des Ladens)
      if (req === requestRef.current) {
        setMessages(withoutPending(page.messages));
        setLocalCount(page.localCount);
        setMatchingCount(page.matchingCount);
        setListError(null);
      }
    } catch (e) {
      if (req === requestRef.current) setListError(errorMessage(e));
    } finally {
      if (req === requestRef.current) setListLoading(false);
    }
  }, []);

  // Ordnerwechsel: lokale Daten sofort zeigen, dann mit dem Server abgleichen
  useEffect(() => {
    setSelectedId(null);
    setMessages([]);
    setLimit(PAGE);
    setQuery("");
    setSearchResults(null);
    setReaderOpen(false);
    setCollapsedGroups(new Set());
    setExpandedThreads(new Set());
    setListError(null);
    // Sprung aus der Anhangsübersicht: die gewünschte Nachricht gleich auswählen
    const want = pendingOpenRef.current;
    pendingOpenRef.current = null;
    if (want != null) setSelectedId(want);
    if (selection?.kind === "snoozed" || selection?.kind === "person") {
      void loadList();
      return;
    }
    if (selection?.kind !== "folder") return;
    void loadList();
    api.syncFolder(selection.folderId).catch((e) => setListError(errorMessage(e)));
  }, [selection, loadList]);

  // Sortierung oder Filter geändert: lokal neu abfragen (kein Serverzugriff nötig)
  const firstQuery = useRef(true);
  useEffect(() => {
    if (firstQuery.current) {
      firstQuery.current = false;
      return;
    }
    void loadList(true);
  }, [listQuery, loadList]);

  // Ereignisse aus dem Rust-Kern
  useEffect(() => {
    let timer: number | undefined;
    const pendingAccounts = new Set<number>();
    let reloadList = false;
    const flush = () => {
      pendingAccounts.forEach((id) => loadFolders(id));
      pendingAccounts.clear();
      if (reloadList) void loadList(true);
      reloadList = false;
      loadCounts();
      loadFavorites();
    };
    const un1 = listen<MailChangedEvent>("mail-changed", (e) => {
      pendingAccounts.add(e.payload.accountId);
      const sel = selectionRef.current;
      if (sel?.kind === "folder" && (e.payload.folderId === null || e.payload.folderId === sel.folderId)) reloadList = true;
      if (sel?.kind === "snoozed" || sel?.kind === "person") reloadList = true;
      window.clearTimeout(timer);
      timer = window.setTimeout(flush, 250);
    });
    const un2 = listen<SyncStatusEvent>("sync-status", (e) => {
      const { accountId, syncing: s, error } = e.payload;
      setSyncing((x) => ({ ...x, [accountId]: s }));
      if (!s) setSyncErrors((x) => ({ ...x, [accountId]: error ? error.message : null }));
    });
    const un3 = listen<{ count: number }>("snooze-due", (e) => {
      const n = e.payload.count;
      toast(n === 1 ? "Eine zurückgestellte Nachricht ist wieder im Posteingang." : `${n} zurückgestellte Nachrichten sind wieder im Posteingang.`);
    });
    return () => {
      window.clearTimeout(timer);
      un1.then((f) => f());
      un2.then((f) => f());
      un3.then((f) => f());
    };
  }, [loadFolders, loadList, loadCounts, loadFavorites, toast]);

  // Suche (lokal, über bereits synchronisierte Nachrichten)
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setSearchResults(null);
      setSearchInterp([]);
      return;
    }
    const t = window.setTimeout(() => {
      api
        .searchMessages(q, selection?.kind === "folder" ? selection.accountId : null, null, listQuery)
        .then((r) => {
          setSearchResults(withoutPending(r.messages));
          setSearchInterp(r.interpretation);
        })
        .catch((e) => toast(errorMessage(e), "error"));
    }, 250);
    return () => window.clearTimeout(t);
  }, [query, selection, toast, listQuery, searchNonce]);

  // ---------------------------------------------------------------- Aktionen
  const patchMessages = (ids: number[], patch: Partial<MessageSummary>) => {
    const upd = (l: MessageSummary[]) => l.map((m) => (ids.includes(m.id) ? { ...m, ...patch } : m));
    setMessages(upd);
    setSearchResults((r) => (r ? upd(r) : r));
  };

  /** Entfernt Nachrichten aus der Liste: Auswahl springt sofort weiter, die Zeile klappt animiert zu. */
  const removeFromList = (ids: number[]) => {
    if (ids.includes(selectedId ?? -1)) {
      const idx = navIds.indexOf(selectedId ?? -1);
      const remaining = navIds.filter((id) => !ids.includes(id));
      const next = remaining[Math.min(Math.max(idx, 0), remaining.length - 1)] ?? null;
      setSelectedId(next);
      if (next == null) setReaderOpen(false);
    }
    setLeaving((s) => new Set([...s, ...ids]));
    window.setTimeout(() => {
      setMessages((l) => l.filter((m) => !ids.includes(m.id)));
      setSearchResults((r) => (r ? r.filter((m) => !ids.includes(m.id)) : r));
      setLeaving((s) => {
        const n = new Set(s);
        ids.forEach((id) => n.delete(id));
        return n;
      });
    }, ROW_OUT_MS);
  };

  /**
   * Entfernt Nachrichten sofort aus der Oberfläche und führt die Serveraktion im Hintergrund aus.
   * Schlägt sie fehl, erscheinen die Nachrichten wieder und es gibt eine Fehlermeldung –
   * ein Erfolg wird nie vorgetäuscht.
   */
  const removeInBackground = (ids: number[], op: () => Promise<void>, failure: string, onDone?: () => void) => {
    ids.forEach((id) => pendingRemoval.current.add(id));
    removeFromList(ids);
    op()
      .then(() => {
        ids.forEach((id) => pendingRemoval.current.delete(id));
        onDone?.();
      })
      .catch((e) => {
        ids.forEach((id) => pendingRemoval.current.delete(id));
        toast(`${failure}: ${errorMessage(e)} Die Nachricht ist wieder in der Liste.`, "error");
        void loadList(true);
        setSearchNonce((n) => n + 1);
      });
  };

  const toggleSet = (setter: typeof setCollapsedGroups, key: string, on?: boolean) =>
    setter((s) => {
      const n = new Set(s);
      const want = on ?? !n.has(key);
      if (want) n.add(key);
      else n.delete(key);
      return n;
    });

  const openMessage = (id: number) => {
    setSelectedId(id);
    if (layout.readingPane === "off") setReaderOpen(true);
  };

  const onDetailLoaded = useCallback((d: MessageDetail) => {
    if (!d.seen) {
      api
        .setSeen([d.id], true)
        .then(() => patchMessages([d.id], { seen: true }))
        .catch(() => undefined);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const openComposer = (draft: Draft) => setComposer({ key: Date.now(), draft });

  const newMessage = (to = "") => {
    const accountId = currentAccountId;
    if (accountId == null) {
      setWizardOpen(true);
      return;
    }
    openComposer(emptyDraft(accountId, to));
  };

  const respond = async (mode: "reply" | "reply_all" | "forward") => {
    if (selectedId == null) return;
    try {
      openComposer(await api.prepareCompose(selectedId, mode));
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const toggleRead = async (force?: boolean, target: MessageSummary | null = selectedSummary) => {
    if (!target) return;
    const seen = force ?? !target.seen;
    try {
      await api.setSeen([target.id], seen);
      patchMessages([target.id], { seen });
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const toggleFlag = async (target: MessageSummary | null = selectedSummary) => {
    if (!target) return;
    const flagged = !target.flagged;
    try {
      await api.setFlagged([target.id], flagged);
      patchMessages([target.id], { flagged });
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const archiveFor = (m: MessageSummary | null) => {
    const list = m ? sortFolders(folders[m.accountId] ?? []) : [];
    return list.find((f) => f.role === "archive") ?? list.find((f) => f.role === "all") ?? null;
  };
  const accountFolders = selectedSummary ? sortFolders(folders[selectedSummary.accountId] ?? []) : [];
  const archiveTarget = archiveFor(selectedSummary);

  const moveTo = async (target: Folder, msg: MessageSummary | null = selectedSummary) => {
    setMoveOpen(false);
    if (!msg || target.id === msg.folderId) return;
    const id = msg.id;
    removeInBackground([id], () => api.moveMessages([id], target.id), "Verschieben fehlgeschlagen", () =>
      toast(`Verschoben nach „${folderLabel(target)}“.`),
    );
  };

  const archive = (msg: MessageSummary | null = selectedSummary) => {
    const target = archiveFor(msg);
    if (!msg) return;
    if (!target) {
      toast("Für dieses Konto wurde kein Archivordner gefunden.", "error");
      return;
    }
    if (target.id === msg.folderId) return;
    void moveTo(target, msg);
  };

  const snooze = async (until: Date, msg: MessageSummary | null = selectedSummary) => {
    setSnoozeOpen(false);
    if (!msg) return;
    try {
      await api.snoozeMessages([msg.id], Math.floor(until.getTime() / 1000));
      removeFromList([msg.id]);
      loadCounts();
      toast(`Zurückgestellt bis ${formatWhen(until)}.`);
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const unsnooze = async (msg: MessageSummary | null = selectedSummary) => {
    if (!msg) return;
    try {
      await api.snoozeMessages([msg.id], null);
      removeFromList([msg.id]);
      loadCounts();
      toast("Nachricht ist wieder im ursprünglichen Ordner.");
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const deleteSelected = async (msg: MessageSummary | null = selectedSummary) => {
    const selectedSummary = msg;
    if (!selectedSummary) return;
    const list = folders[selectedSummary.accountId] ?? [];
    const src = list.find((f) => f.id === selectedSummary.folderId);
    const trash = list.find((f) => f.role === "trash" && f.selectable);
    const permanent = !trash || src?.role === "trash";
    if (permanent) {
      const ok = await ask(
        trash
          ? "Die Nachricht wird endgültig vom Server gelöscht. Dies kann nicht rückgängig gemacht werden."
          : "Für dieses Konto wurde kein Papierkorb gefunden. Die Nachricht wird endgültig vom Server gelöscht.",
        { title: "Endgültig löschen", kind: "warning", okLabel: "Löschen", cancelLabel: "Abbrechen" },
      );
      if (!ok) return;
    }
    const id = selectedSummary.id;
    removeInBackground([id], () => api.deleteMessages([id], permanent), "Löschen fehlgeschlagen");
  };

  const syncAll = async () => {
    for (const a of accounts ?? []) {
      api.syncAccount(a.id).catch(() => undefined); // Fehler kommen über „sync-status“
    }
    if (selection?.kind === "folder" && currentFolder?.role !== "inbox") {
      api.syncFolder(selection.folderId).catch((e) => toast(errorMessage(e), "error"));
    }
  };

  const loadOlder = async () => {
    if (selection?.kind !== "folder") return;
    setLoadingOlder(true);
    try {
      await api.syncFolder(selection.folderId, true);
      setLimit((l) => l + PAGE);
      limitRef.current += PAGE;
      await loadList(true);
    } catch (e) {
      toast(errorMessage(e), "error");
    } finally {
      setLoadingOlder(false);
    }
  };

  const quickAction = (m: MessageSummary, action: QuickAction) => {
    switch (action) {
      case "archive":
        archive(m);
        break;
      case "read":
        void toggleRead(undefined, m);
        break;
      case "flag":
        void toggleFlag(m);
        break;
      case "delete":
        void deleteSelected(m);
        break;
      case "move":
        setSelectedId(m.id);
        setMoveOpen(true);
        break;
      case "snooze":
        if (selection?.kind === "snoozed") {
          void unsnooze(m);
        } else {
          setSelectedId(m.id);
          setSnoozeOpen(true);
        }
        break;
    }
  };

  // ---------------------------------------------------------------- Senden rückgängig machen
  const sendNow = async (draft: Draft) => {
    try {
      const r = await api.sendMessage(draft);
      toast(r.warning ?? "Nachricht gesendet.", r.warning ? "error" : "info");
    } catch (e) {
      toast(`Nicht gesendet: ${errorMessage(e)} Die Nachricht liegt unter „Lokale Entwürfe“.`, "error");
    } finally {
      loadDrafts();
    }
  };

  const queueSend = (draft: Draft) => {
    if (undoDelay === 0) {
      void sendNow(draft);
      return;
    }
    const id = Date.now() + Math.random();
    const timer = window.setTimeout(() => {
      sendTimers.current.delete(id);
      setPending((l) => l.filter((x) => x.id !== id));
      void sendNow(draft);
    }, undoDelay * 1000);
    sendTimers.current.set(id, timer);
    setPending((l) => [...l, { id, draft, sendAt: Date.now() + undoDelay * 1000 }]);
  };

  const undoSend = (p: PendingSend) => {
    const t = sendTimers.current.get(p.id);
    if (t == null) return; // bereits unterwegs
    window.clearTimeout(t);
    sendTimers.current.delete(p.id);
    setPending((l) => l.filter((x) => x.id !== p.id));
    openComposer(p.draft);
  };

  const sendPendingNow = (p: PendingSend) => {
    const t = sendTimers.current.get(p.id);
    if (t == null) return;
    window.clearTimeout(t);
    sendTimers.current.delete(p.id);
    setPending((l) => l.filter((x) => x.id !== p.id));
    void sendNow(p.draft);
  };

  // Countdown anzeigen, solange etwas in der Warteschlange liegt
  useEffect(() => {
    if (pending.length === 0) return;
    const i = window.setInterval(() => setTick((t) => t + 1), 250);
    return () => window.clearInterval(i);
  }, [pending.length]);

  // ---------------------------------------------------------------- Absender, Favoriten, Abmelden
  const favoriteSet = useMemo(() => new Set(favorites.map((f) => f.address.toLowerCase())), [favorites]);

  const toggleFavorite = async (address: string, name: string, favorite: boolean) => {
    try {
      await api.setFavorite(address, name, favorite);
      loadFavorites();
      toast(favorite ? `${name || address} zu Favoriten hinzugefügt.` : `${name || address} aus Favoriten entfernt.`);
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const setSenderState = async (address: string, state: "mute" | "block" | "none") => {
    try {
      await api.setSenderState(address, state);
      toast(
        state === "mute"
          ? `${address} ist stummgeschaltet: neue Nachrichten werden als gelesen markiert.`
          : state === "block"
            ? `${address} ist blockiert: neue Nachrichten werden in den Spam-Ordner verschoben.`
            : `Stummschaltung/Blockierung für ${address} aufgehoben.`,
      );
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const showPerson = (address: string, name: string) => {
    setModule("mail");
    setSelection({ kind: "person", address, name });
  };

  const unsubscribe = (target: string) => {
    if (target.toLowerCase().startsWith("mailto:")) {
      const accountId = selectedSummary?.accountId ?? currentAccountId;
      if (accountId == null) return;
      const m = parseMailto(target);
      openComposer({ ...emptyDraft(accountId, m.to), subject: m.subject || "unsubscribe", body: m.body });
      toast("Abmelde-E-Mail vorbereitet. Sie wird erst gesendet, wenn Sie auf „Senden“ klicken.");
      return;
    }
    api
      .openExternalLink(target)
      .then(() => toast("Abmeldeseite im Browser geöffnet. Die Abmeldung muss dort bestätigt werden."))
      .catch((e) => toast(errorMessage(e), "error"));
  };

  const jumpToAttachment = (a: AttachmentEntry) => {
    pendingOpenRef.current = a.messageId;
    setModule("mail");
    setSelection({ kind: "folder", folderId: a.folderId, accountId: a.accountId });
  };

  const openLink = (href: string) => {
    if (href.toLowerCase().startsWith("mailto:")) {
      const addr = decodeURIComponent(href.slice(7).split("?")[0] ?? "");
      newMessage(addr);
      return;
    }
    api.openExternalLink(href).catch((e) => toast(errorMessage(e), "error"));
  };

  const removeAccount = async (a: Account) => {
    const ok = await ask(
      `Das Konto ${a.email} wird aus Glasmail entfernt. Lokal gespeicherte Nachrichten, Entwürfe und die gespeicherten Zugangsdaten werden gelöscht. Auf dem Server bleibt alles erhalten.`,
      { title: "Konto entfernen", kind: "warning", okLabel: "Entfernen", cancelLabel: "Abbrechen" },
    );
    if (!ok) return;
    try {
      await api.removeAccount(a.id);
      setFolders((f) => {
        const n = { ...f };
        delete n[a.id];
        return n;
      });
      if (selection?.kind === "folder" && selection.accountId === a.id) setSelection(null);
      await loadAccounts();
      loadDrafts();
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  // ---------------------------------------------------------------- Tastenkürzel (Windows/Outlook-üblich)
  const keyRef = useRef<(e: KeyboardEvent) => void>(() => undefined);
  keyRef.current = (e: KeyboardEvent) => {
    if (composer || wizardOpen) return;
    const ctrl = e.ctrlKey || e.metaKey;
    const key = e.key.toLowerCase();
    // Strg+1/2/3/4 wechselt zwischen E-Mail, Kalender, Kontakten und Anhängen (wie in Outlook)
    if (ctrl && !e.shiftKey && !e.altKey && (key === "1" || key === "2" || key === "3" || key === "4")) {
      e.preventDefault();
      setModule(key === "1" ? "mail" : key === "2" ? "calendar" : key === "3" ? "contacts" : "attachments");
      return;
    }
    if (module !== "mail") return;
    if (ctrl && key === "e") {
      e.preventDefault();
      searchRef.current?.focus();
      searchRef.current?.select();
      return;
    }
    if (e.key === "F5" || e.key === "F9") {
      e.preventDefault();
      void syncAll();
      return;
    }
    if (ctrl && key === "n") {
      e.preventDefault();
      newMessage();
      return;
    }
    if (isEditable(e.target)) {
      if (e.key === "Escape" && e.target === searchRef.current) {
        setQuery("");
        searchRef.current?.blur();
      }
      return;
    }
    // Frei belegbare Einzeltasten für Schnellaktionen
    if (!ctrl && !e.altKey && !e.shiftKey && selectedSummary) {
      const hit = (Object.entries(layout.actionKeys) as [QuickAction, string][]).find(([, k]) => k === key);
      if (hit) {
        e.preventDefault();
        quickAction(selectedSummary, hit[0]);
        return;
      }
    }
    if (e.key === "Escape" && readerOpen) {
      e.preventDefault();
      setReaderOpen(false);
      return;
    }
    if (e.key === "Enter" && selectedId != null && layout.readingPane === "off" && !readerOpen) {
      e.preventDefault();
      setReaderOpen(true);
      return;
    }
    if ((e.key === "ArrowRight" || e.key === "ArrowLeft") && !ctrl && selectedId != null && !readerOpen) {
      const row = rows.find((r) => r.kind === "msg" && r.msg.id === selectedId);
      if (row?.kind === "msg" && row.threadKey) {
        e.preventDefault();
        if (e.key === "ArrowLeft" && row.depth === 1) {
          const head = rows.find((r) => r.kind === "msg" && r.depth === 0 && r.threadKey === row.threadKey);
          if (head?.kind === "msg") setSelectedId(head.msg.id);
        }
        toggleSet(setExpandedThreads, row.threadKey, e.key === "ArrowRight");
      }
      return;
    }
    if (ctrl && e.shiftKey && key === "r") {
      e.preventDefault();
      void respond("reply_all");
    } else if (ctrl && key === "r") {
      e.preventDefault();
      void respond("reply");
    } else if (ctrl && key === "f") {
      e.preventDefault();
      void respond("forward");
    } else if (ctrl && key === "q") {
      e.preventDefault();
      void toggleRead(true);
    } else if (ctrl && key === "u") {
      e.preventDefault();
      void toggleRead(false);
    } else if (e.key === "Delete") {
      e.preventDefault();
      void deleteSelected();
    } else if (ctrl && e.shiftKey && key === "g") {
      e.preventDefault();
      void toggleFlag();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const idx = navIds.indexOf(selectedId ?? -1);
      const next = e.key === "ArrowDown" ? Math.min(navIds.length - 1, idx + 1) : Math.max(0, idx - 1);
      if (navIds[next] != null) setSelectedId(navIds[next]);
    } else if (ctrl && (key === "p" || key === "s" || key === "g")) {
      e.preventDefault(); // Browser-Funktionen, die in einer Desktop-App nichts bewirken sollen
    }
  };
  useEffect(() => {
    const h = (e: KeyboardEvent) => keyRef.current(e);
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, []);

  // ---------------------------------------------------------------- Splitter
  const drag = (e: React.PointerEvent, apply: (dx: number, dy: number) => void) => {
    e.preventDefault();
    const x0 = e.clientX;
    const y0 = e.clientY;
    document.body.classList.add("dragging");
    const move = (ev: PointerEvent) => apply(ev.clientX - x0, ev.clientY - y0);
    const up = () => {
      document.body.classList.remove("dragging");
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  const startListDrag = (e: React.PointerEvent) => {
    const { listWidth: w0, listHeight: h0 } = layout;
    drag(e, (dx, dy) =>
      layout.readingPane === "bottom"
        ? updateLayout({ listHeight: Math.min(window.innerHeight - 220, Math.max(120, h0 + dy)) })
        : updateLayout({ listWidth: Math.min(Math.max(620, window.innerWidth * 0.6), Math.max(280, w0 + dx)) }),
    );
  };
  const startSidebarDrag = (e: React.PointerEvent) => {
    const w0 = layout.sidebarWidth;
    drag(e, (dx) => updateLayout({ sidebarWidth: Math.min(420, Math.max(180, w0 + dx)) }));
  };

  // ---------------------------------------------------------------- Darstellung
  if (accounts === null) {
    return (
      <div className="boot">
        <LoaderCircle className="spin" />
      </div>
    );
  }

  const anySyncing = Object.values(syncing).some(Boolean);
  const hasSelection = selectedSummary != null;
  const accountName = (id: number) => accounts.find((a) => a.id === id)?.email ?? "";
  const listTitle = searchResults
    ? "Suchergebnisse"
    : currentFolder
      ? folderLabel(currentFolder)
      : selection?.kind === "snoozed"
        ? "Zurückgestellt"
        : selection?.kind === "person"
          ? selection.name || selection.address
          : "Nachrichten";
  const listSubtitle = searchResults
    ? `${searchResults.length} Treffer in geladenen Nachrichten`
    : currentFolder
      ? `${accountName(currentFolder.accountId)} · ${currentFolder.unread > 0 ? `${currentFolder.unread} ungelesen · ` : ""}${currentFolder.total} insgesamt`
      : selection?.kind === "snoozed"
        ? "Nur in Glasmail ausgeblendet · erscheinen zum gewählten Zeitpunkt wieder als ungelesen"
        : selection?.kind === "person"
          ? `${selection.address} · Nachrichten von und an diese Adresse (lokal geladen)`
          : undefined;
  const snoozedUntil = selection?.kind === "snoozed" && selectedSummary ? (selectedSummary as SnoozedMessage).until : null;
  const syncError = currentAccountId != null ? syncErrors[currentAccountId] : null;
  const filtered = !searchResults && folderView.filter !== "all";
  const folderName = (folderId: number) => {
    for (const list of Object.values(folders)) {
      const f = list.find((x) => x.id === folderId);
      if (f) return folderLabel(f);
    }
    return "";
  };
  const pane = layout.readingPane;
  const soloReader = pane === "off" && readerOpen && selectedId != null;
  const readingPane = (
    <ReadingPane
      messageId={selectedId}
      onLoaded={onDetailLoaded}
      onOpenLink={openLink}
      onToast={toast}
      favorites={favoriteSet}
      onToggleFavorite={toggleFavorite}
      onUnsubscribe={unsubscribe}
      onShowSender={showPerson}
      onSenderState={setSenderState}
    />
  );

  return (
    <div
      className={`app ${sidebarHidden ? "sidebar-hidden" : ""}`}
      data-density={layout.density}
      data-preview={layout.previewLines}
      data-labels={layout.toolbarLabels ? "on" : "off"}
      style={{ ["--sidebar-w" as string]: `${layout.sidebarWidth}px`, ["--preview-lines" as string]: layout.previewLines }}
    >
      <TitleBar customControls={info.platform === "windows"}>
        <button className="tb-btn" onClick={() => setSidebarHidden((h) => !h)} title="Seitenleiste ein-/ausblenden" disabled={module !== "mail"}>
          <PanelLeft size={16} />
        </button>
        <div className="tb-brand" data-tauri-drag-region>
          <span className="tb-logo" aria-hidden>
            <Mail size={13} strokeWidth={2.2} />
          </span>
          <span data-tauri-drag-region>Glasmail</span>
        </div>
        <div className="tb-center" data-tauri-drag-region>
          {module === "mail" && (
          <div className="search-field">
            <Search size={14} className="muted" />
            <input
              ref={searchRef}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={
                currentFolder ? `${accountName(currentFolder.accountId)} durchsuchen (Strg+E)` : "Suchen (Strg+E)"
              }
              aria-label="Nachrichten durchsuchen"
              spellCheck={false}
            />
            {query && (
              <button className="chip-remove" onClick={() => setQuery("")} aria-label="Suche löschen">
                <X size={12} />
              </button>
            )}
          </div>
          )}
        </div>
        <button className="tb-btn" onClick={syncAll} title="Senden/Empfangen (F9)" disabled={!accounts.length}>
          <RefreshCw size={15} className={anySyncing ? "spin" : ""} />
        </button>
      </TitleBar>

      <div className="body">
      <nav className="module-rail" aria-label="Bereiche">
        {(
          [
            ["mail", Mail, "E-Mail (Strg+1)"],
            ["calendar", CalendarDays, "Kalender (Strg+2)"],
            ["contacts", BookUser, "Kontakte (Strg+3)"],
            ["attachments", Paperclip, "Anhänge (Strg+4)"],
          ] as const
        ).map(([m, Icon, label]) => (
          <button
            key={m}
            className={`rail-btn ${module === m ? "active" : ""}`}
            onClick={() => setModule(m)}
            title={label}
            aria-label={label}
            aria-current={module === m ? "page" : undefined}
          >
            <Icon size={19} />
          </button>
        ))}
      </nav>
      {module === "calendar" && (
        <main className="main">
          <CalendarView
            accounts={accounts}
            onToast={toast}
            onAddAccount={() => setWizardOpen(true)}
            onAccountsChanged={() => void loadAccounts()}
          />
        </main>
      )}
      {module === "contacts" && (
        <main className="main">
          <ContactsView
            accounts={accounts}
            onToast={toast}
            onAddAccount={() => setWizardOpen(true)}
            onAccountsChanged={() => void loadAccounts()}
            onCompose={(accountId, to) => openComposer(emptyDraft(accountId, to))}
          />
        </main>
      )}
      {module === "attachments" && (
        <main className="main">
          <AttachmentsView
            accounts={accounts}
            address={attachmentAddress}
            onClearAddress={() => setAttachmentAddress(null)}
            onOpenMessage={jumpToAttachment}
            onToast={toast}
          />
        </main>
      )}
      {module === "mail" && !sidebarHidden && (
        <Sidebar
          accounts={accounts}
          folders={folders}
          selection={selection}
          syncing={syncing}
          syncErrors={syncErrors}
          localDraftCount={drafts.length}
          theme={theme}
          version={info.version}
          onSelect={(s) => {
            setSelection(s);
            if (s.kind === "drafts") loadDrafts();
            if (window.innerWidth < 980) setSidebarHidden(true);
          }}
          onAddAccount={() => setWizardOpen(true)}
          onRemoveAccount={removeAccount}
          onTheme={setTheme}
          favorites={favorites}
          snoozedCount={counts.snoozed}
          undoDelay={undoDelay}
          onUndoDelay={setUndoDelay}
          onIdentities={setIdentitiesFor}
          onNewFolder={(account, parentId) => setNewFolder({ account, parentId })}
          onFavoriteAttachments={(f) => {
            setAttachmentAddress(f.address);
            setModule("attachments");
          }}
          onRemoveFavorite={(f) => void toggleFavorite(f.address, f.name, false)}
        />
      )}
      {module === "mail" && !sidebarHidden && (
        <div className="splitter sidebar-splitter" onPointerDown={startSidebarDrag} role="separator" aria-orientation="vertical" />
      )}

      {module === "mail" && (
      <main className="main">
        <header className="commandbar">
          <button className="cmd-new" onClick={() => newMessage()} title="Neue E-Mail (Strg+N)">
            <SquarePen size={16} /> Neue E-Mail
          </button>
          <div className="toolbar-sep" />
          <div className="toolbar-group">
            <button className="tool-btn" disabled={!hasSelection} onClick={() => respond("reply")} title="Antworten (Strg+R)">
              <Reply size={17} />
              <span>Antworten</span>
            </button>
            <button className="tool-btn" disabled={!hasSelection} onClick={() => respond("reply_all")} title="Allen antworten (Strg+Umschalt+R)">
              <ReplyAll size={17} />
              <span>Allen</span>
            </button>
            <button className="tool-btn" disabled={!hasSelection} onClick={() => respond("forward")} title="Weiterleiten (Strg+F)">
              <Forward size={17} />
              <span>Weiterleiten</span>
            </button>
          </div>
          <div className="toolbar-sep" />
          <div className="toolbar-group">
            <button
              className="tool-btn"
              disabled={!hasSelection || !archiveTarget || archiveTarget.id === selectedSummary?.folderId}
              onClick={() => archiveTarget && moveTo(archiveTarget)}
              title={archiveTarget ? `Archivieren (${folderLabel(archiveTarget)})` : "Kein Archivordner vorhanden"}
            >
              <Archive size={17} />
              <span>Archivieren</span>
            </button>
            <div className="account-menu-anchor">
              <button className="tool-btn" disabled={!hasSelection} onClick={() => setMoveOpen(true)} title="Verschieben">
                <FolderInput size={17} />
                <span>Verschieben</span>
              </button>
              <Popover open={moveOpen} onClose={() => setMoveOpen(false)} className="move-menu">
                <div className="menu-caption">Verschieben nach</div>
                {accountFolders
                  .filter((f) => f.id !== selectedSummary?.folderId)
                  .map((f) => (
                    <button key={f.id} className="menu-item" onClick={() => moveTo(f)}>
                      {folderLabel(f)}
                      {!f.role && f.displayName !== folderLabel(f) && <span className="muted small"> · {f.displayName}</span>}
                    </button>
                  ))}
              </Popover>
            </div>
            <button className="tool-btn" disabled={!hasSelection} onClick={() => deleteSelected()} title="Löschen (Entf)">
              <Trash2 size={17} />
              <span>Löschen</span>
            </button>
            <button
              className="tool-btn"
              disabled={!hasSelection}
              onClick={() => toggleRead()}
              title={selectedSummary?.seen ? "Als ungelesen markieren (Strg+U)" : "Als gelesen markieren (Strg+Q)"}
            >
              {selectedSummary?.seen === false ? <MailOpen size={17} /> : <Mail size={17} />}
              <span>{selectedSummary?.seen === false ? "Gelesen" : "Ungelesen"}</span>
            </button>
            {selection?.kind === "snoozed" ? (
              <button className="tool-btn" disabled={!hasSelection} onClick={() => unsnooze()} title="Jetzt zurückholen">
                <Undo2 size={17} />
                <span>Zurückholen</span>
              </button>
            ) : (
              <div className="account-menu-anchor">
                <button className="tool-btn" disabled={!hasSelection} onClick={() => setSnoozeOpen(true)} title="Später erinnern">
                  <Clock size={17} />
                  <span>Später</span>
                </button>
                <Popover open={snoozeOpen} onClose={() => setSnoozeOpen(false)} className="snooze-popover">
                  <SnoozeMenu onPick={(until) => void snooze(until)} />
                </Popover>
              </div>
            )}
          </div>
          <div className="commandbar-spacer" />
          <div className="account-menu-anchor">
            <button className={`tool-btn ${viewOpen ? "pressed" : ""}`} onClick={() => setViewOpen(true)} title="Ansicht anpassen">
              <LayoutPanelLeft size={17} />
              <span>Ansicht</span>
            </button>
            <Popover open={viewOpen} onClose={() => setViewOpen(false)} align="right" className="view-popover">
              <ViewPanel
                layout={layout}
                view={folderView}
                folderLabel={currentFolder ? folderLabel(currentFolder) : null}
                hasOverride={folderKey != null && folderKey in folderViews}
                onLayout={updateLayout}
                onView={updateView}
                onApplyToAll={() => {
                  setDefaultView(folderView);
                  setFolderViews({});
                  toast("Ansicht für alle Ordner übernommen.");
                }}
                onResetFolder={() =>
                  setFolderViews((v) => {
                    const n = { ...v };
                    if (folderKey) delete n[folderKey];
                    return n;
                  })
                }
                onResetAll={() => {
                  setLayout({ ...DEFAULT_LAYOUT });
                  setDefaultView({ ...DEFAULT_FOLDER_VIEW });
                  setFolderViews({});
                }}
              />
            </Popover>
          </div>
        </header>

        {syncError && (
          <div className="banner error" role="alert">
            <span>{syncError}</span>
            {currentAccountId != null && (
              <button className="link-btn" onClick={() => api.syncAccount(currentAccountId).catch(() => undefined)}>
                Erneut versuchen
              </button>
            )}
          </div>
        )}

        {selection?.kind === "senders" ? (
          <div className="panes pane-full">
            <SendersView
              accounts={accounts}
              folders={folders}
              onShowSender={showPerson}
              onUnsubscribe={unsubscribe}
              onToast={toast}
            />
          </div>
        ) : (
        <div className={`panes pane-${pane}`}>
          {soloReader ? (
            <div className="reader-solo">
              <div className="reader-back">
                <button className="ghost-btn" onClick={() => setReaderOpen(false)} title="Zurück zur Liste (Esc)">
                  <ArrowLeft size={15} /> Zurück zur Liste
                </button>
              </div>
              {readingPane}
            </div>
          ) : (
            <>
              <div
                className="list-wrap"
                style={pane === "right" ? { width: layout.listWidth } : pane === "bottom" ? { height: layout.listHeight } : undefined}
              >
                {selection?.kind === "drafts" ? (
                  <DraftList drafts={drafts} onOpen={(d) => openComposer(d)} />
                ) : (
                  <MessageList
                    title={listTitle}
                    subtitle={listSubtitle}
                    rows={rows}
                    messageCount={visible.length}
                    selectedId={selectedId}
                    loading={listLoading}
                    error={listError}
                    searchActive={searchResults !== null}
                    canLoadOlder={currentFolder != null && localCount < currentFolder.total}
                    loadingOlder={loadingOlder}
                    syncing={currentAccountId != null && Boolean(syncing[currentAccountId])}
                    layout={layout}
                    view={folderView}
                    showRecipients={showRecipients}
                    folderName={folderName}
                    onSelect={(m) => setSelectedId(m.id)}
                    onOpen={(m) => openMessage(m.id)}
                    onToggleGroup={(k) => toggleSet(setCollapsedGroups, k)}
                    onToggleThread={(k) => toggleSet(setExpandedThreads, k)}
                    onView={updateView}
                    onColWidth={(id, w) => updateLayout({ colWidths: { ...layout.colWidths, [id]: w } })}
                    onLoadOlder={loadOlder}
                    onQuickAction={quickAction}
                    leavingIds={leaving}
                    snoozeUndoes={selection?.kind === "snoozed"}
                    searchChips={searchInterp}
                    emptyText={
                      selection?.kind === "snoozed"
                        ? "Keine zurückgestellten Nachrichten."
                        : selection?.kind === "person"
                          ? "Keine lokal geladenen Nachrichten von oder an diese Adresse."
                          : undefined
                    }
                    onRetry={() => {
                      setListError(null);
                      if (selection?.kind === "folder") api.syncFolder(selection.folderId).catch((e) => setListError(errorMessage(e)));
                      void loadList();
                    }}
                  />
                )}
              </div>
              {pane !== "off" && (
                <div
                  className={`splitter ${pane === "bottom" ? "horizontal" : ""}`}
                  onPointerDown={startListDrag}
                  role="separator"
                  aria-orientation={pane === "bottom" ? "horizontal" : "vertical"}
                />
              )}
              {pane !== "off" && readingPane}
            </>
          )}
        </div>
        )}

        {layout.showStatusbar && (
        <footer className="statusbar">
          {selection?.kind === "drafts" ? (
            <span>{drafts.length} lokale Entwürfe</span>
          ) : selection?.kind === "senders" ? (
            <span>Regeln und Absendereinstellungen werden nur auf diesem PC gespeichert</span>
          ) : (
            <>
              <span>
                {filtered
                  ? `${matchingCount} von ${localCount} geladenen Nachrichten · Filter: ${FILTER_LABELS[folderView.filter]}`
                  : `${visible.length} ${visible.length === 1 ? "Nachricht" : "Nachrichten"}${
                      searchResults ? " gefunden" : currentFolder && localCount < currentFolder.total ? ` geladen von ${currentFolder.total}` : ""
                    }`}
              </span>
              {currentFolder && currentFolder.unread > 0 && !searchResults && <span>{currentFolder.unread} ungelesen</span>}
              {selectedSummary && <span>1 ausgewählt</span>}
              {snoozedUntil != null && <span>Erscheint wieder: {formatWhen(new Date(snoozedUntil * 1000))}</span>}
            </>
          )}
          <span className="statusbar-spacer" />
          <span>{anySyncing ? "Synchronisiere …" : accounts.length ? "Aktuell" : ""}</span>
        </footer>
        )}
      </main>
      )}
      </div>

      {composer && accounts.length > 0 && (
        <Composer
          key={composer.key}
          initial={composer.draft}
          accounts={accounts}
          onToast={toast}
          onDraftsChanged={loadDrafts}
          onQueueSend={queueSend}
          onClose={() => setComposer(null)}
        />
      )}

      {newFolder && (
        <NewFolderDialog
          account={newFolder.account}
          folders={folders[newFolder.account.id] ?? []}
          parentId={newFolder.parentId}
          onClose={() => setNewFolder(null)}
          onCreated={async (id, name) => {
            const accountId = newFolder.account.id;
            setNewFolder(null);
            await loadFolders(accountId);
            toast(`Ordner „${name}“ angelegt.`);
            if (id != null) setSelection({ kind: "folder", folderId: id, accountId });
          }}
        />
      )}

      {identitiesFor && (
        <IdentitiesDialog
          account={identitiesFor}
          onClose={() => setIdentitiesFor(null)}
          onChanged={() => undefined}
          onToast={toast}
        />
      )}

      {wizardOpen && (
        <SetupWizard
          canClose={accounts.length > 0}
          onClose={() => setWizardOpen(false)}
          onDone={async (a) => {
            setWizardOpen(false);
            toast(`Konto ${a.email} hinzugefügt. Nachrichten werden abgerufen …`);
            await loadAccounts();
            await loadFolders(a.id);
            setSyncing((x) => ({ ...x, [a.id]: true }));
          }}
        />
      )}

      <div className="toasts" aria-live="polite">
        {pending.map((p) => {
          const left = Math.max(0, Math.ceil((p.sendAt - Date.now()) / 1000));
          return (
            <div key={p.id} className="toast glass-float send-pending">
              <span className="grow">
                „{p.draft.subject.trim() || "(Kein Betreff)"}“ wird in {left} s gesendet
              </span>
              <button className="link-btn" onClick={() => undoSend(p)}>
                Rückgängig
              </button>
              <button className="link-btn" onClick={() => sendPendingNow(p)}>
                Jetzt senden
              </button>
            </div>
          );
        })}
        {toasts.map((t) => (
          <div key={t.id} className={`toast glass-float ${t.kind}`}>
            {t.text}
          </div>
        ))}
      </div>
    </div>
  );
}
