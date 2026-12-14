import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { ask } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  Archive,
  ArrowLeft,
  BookUser,
  CalendarDays,
  FolderInput,
  Forward,
  LayoutPanelLeft,
  LoaderCircle,
  MailOpen,
  Mail,
  PanelLeft,
  RefreshCw,
  Reply,
  ReplyAll,
  Search,
  SquarePen,
  Trash2,
  X,
} from "lucide-react";
import { api, errorMessage, type ListQuery } from "./api";
import type {
  Account,
  AppInfo,
  Draft,
  Folder,
  MailChangedEvent,
  MessageDetail,
  MessageSummary,
  SyncStatusEvent,
} from "./types";
import { DraftList, MessageList } from "./components/MessageList";
import { ReadingPane } from "./components/ReadingPane";
import { Composer } from "./components/Composer";
import { SetupWizard } from "./components/SetupWizard";
import { Selection, Sidebar, ThemePref, folderLabel, sortFolders } from "./components/Sidebar";
import { Popover } from "./components/Popover";
import { TitleBar } from "./components/TitleBar";
import { ViewPanel } from "./components/ViewPanel";
import { CalendarView } from "./components/CalendarView";
import { ContactsView } from "./components/ContactsView";
import {
  DEFAULT_FOLDER_VIEW,
  DEFAULT_LAYOUT,
  FILTER_LABELS,
  FolderView,
  LayoutSettings,
  buildRows,
  loadDefaultFolderView,
  loadFolderViews,
  loadLayout,
  saveFolderViews,
  saveLayout,
} from "./view";

const PAGE = 500;

type Module = "mail" | "calendar" | "contacts";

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
  const [localCount, setLocalCount] = useState(0);
  const [limit, setLimit] = useState(PAGE);
  const [listLoading, setListLoading] = useState(false);
  const [listError, setListError] = useState<string | null>(null);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [query, setQuery] = useState("");
  const [searchResults, setSearchResults] = useState<MessageSummary[] | null>(null);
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
    return m === "calendar" || m === "contacts" ? m : "mail";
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
  const searchRef = useRef<HTMLInputElement>(null);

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
  const navIds = useMemo(() => rows.flatMap((r) => (r.kind === "msg" ? [r.msg.id] : [])), [rows]);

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

  useEffect(() => {
    loadAccounts().then((list) => list.forEach((a) => loadFolders(a.id)));
    loadDrafts();
  }, [loadAccounts, loadFolders, loadDrafts]);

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
    if (sel?.kind !== "folder") return;
    const req = ++requestRef.current;
    if (!silent) setListLoading(true);
    try {
      const page = await api.listMessages(sel.folderId, 0, limitRef.current, queryRef.current);
      // Nur die jüngste Anfrage übernehmen (Ordner- oder Ansichtswechsel während des Ladens)
      if (req === requestRef.current) {
        setMessages(page.messages);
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
    };
    const un1 = listen<MailChangedEvent>("mail-changed", (e) => {
      pendingAccounts.add(e.payload.accountId);
      const sel = selectionRef.current;
      if (sel?.kind === "folder" && (e.payload.folderId === null || e.payload.folderId === sel.folderId)) reloadList = true;
      window.clearTimeout(timer);
      timer = window.setTimeout(flush, 250);
    });
    const un2 = listen<SyncStatusEvent>("sync-status", (e) => {
      const { accountId, syncing: s, error } = e.payload;
      setSyncing((x) => ({ ...x, [accountId]: s }));
      if (!s) setSyncErrors((x) => ({ ...x, [accountId]: error ? error.message : null }));
    });
    return () => {
      window.clearTimeout(timer);
      un1.then((f) => f());
      un2.then((f) => f());
    };
  }, [loadFolders, loadList]);

  // Suche (lokal, über bereits synchronisierte Nachrichten)
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setSearchResults(null);
      return;
    }
    const t = window.setTimeout(() => {
      api
        .searchMessages(q, selection?.kind === "folder" ? selection.accountId : null, null, listQuery)
        .then(setSearchResults)
        .catch((e) => toast(errorMessage(e), "error"));
    }, 250);
    return () => window.clearTimeout(t);
  }, [query, selection, toast, listQuery]);

  // ---------------------------------------------------------------- Aktionen
  const patchMessages = (ids: number[], patch: Partial<MessageSummary>) => {
    const upd = (l: MessageSummary[]) => l.map((m) => (ids.includes(m.id) ? { ...m, ...patch } : m));
    setMessages(upd);
    setSearchResults((r) => (r ? upd(r) : r));
  };

  const removeFromList = (ids: number[]) => {
    const idx = navIds.indexOf(selectedId ?? -1);
    const remaining = navIds.filter((id) => !ids.includes(id));
    const next = remaining[Math.min(Math.max(idx, 0), remaining.length - 1)] ?? null;
    setMessages((l) => l.filter((m) => !ids.includes(m.id)));
    setSearchResults((r) => (r ? r.filter((m) => !ids.includes(m.id)) : r));
    setSelectedId(next);
    if (next == null) setReaderOpen(false);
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

  const toggleRead = async (force?: boolean) => {
    if (!selectedSummary) return;
    const seen = force ?? !selectedSummary.seen;
    try {
      await api.setSeen([selectedSummary.id], seen);
      patchMessages([selectedSummary.id], { seen });
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const accountFolders = selectedSummary ? sortFolders(folders[selectedSummary.accountId] ?? []) : [];
  const archiveTarget =
    accountFolders.find((f) => f.role === "archive") ?? accountFolders.find((f) => f.role === "all") ?? null;

  const moveTo = async (target: Folder) => {
    setMoveOpen(false);
    if (!selectedSummary || target.id === selectedSummary.folderId) return;
    const id = selectedSummary.id;
    try {
      await api.moveMessages([id], target.id);
      removeFromList([id]);
      toast(`Verschoben nach „${folderLabel(target)}“.`);
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  };

  const deleteSelected = async () => {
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
    try {
      await api.deleteMessages([id], permanent);
      removeFromList([id]);
    } catch (e) {
      toast(errorMessage(e), "error");
    }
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
    // Strg+1/2/3 wechselt zwischen E-Mail, Kalender und Kontakte (wie in Outlook)
    if (ctrl && !e.shiftKey && !e.altKey && (key === "1" || key === "2" || key === "3")) {
      e.preventDefault();
      setModule(key === "1" ? "mail" : key === "2" ? "calendar" : "contacts");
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
  const listTitle = searchResults ? "Suchergebnisse" : currentFolder ? folderLabel(currentFolder) : "Nachrichten";
  const listSubtitle = searchResults
    ? `${searchResults.length} Treffer in geladenen Nachrichten`
    : currentFolder
      ? `${accountName(currentFolder.accountId)} · ${currentFolder.unread > 0 ? `${currentFolder.unread} ungelesen · ` : ""}${currentFolder.total} insgesamt`
      : undefined;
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
    <ReadingPane messageId={selectedId} onLoaded={onDetailLoaded} onOpenLink={openLink} onToast={toast} />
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
            <button className="tool-btn" disabled={!hasSelection} onClick={deleteSelected} title="Löschen (Entf)">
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

        {layout.showStatusbar && (
        <footer className="statusbar">
          {selection?.kind === "drafts" ? (
            <span>{drafts.length} lokale Entwürfe</span>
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
          onClose={() => setComposer(null)}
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
        {toasts.map((t) => (
          <div key={t.id} className={`toast glass-float ${t.kind}`}>
            {t.text}
          </div>
        ))}
      </div>
    </div>
  );
}
