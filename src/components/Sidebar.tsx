import { useCallback, useState } from "react";
import {
  Archive,
  ChevronDown,
  ChevronRight,
  Clock,
  FileText,
  Folder as FolderIcon,
  FolderPlus,
  HardDrive,
  Inbox,
  Layers,
  LoaderCircle,
  Monitor,
  Moon,
  Newspaper,
  Paperclip,
  PenLine,
  Plus,
  Send,
  Settings,
  ShieldAlert,
  Star,
  Sun,
  Trash2,
  TriangleAlert,
  UserMinus,
  X,
} from "lucide-react";
import type { Account, Favorite, Folder, FolderRole } from "../types";
import { PROVIDER_LABELS, ROLE_LABELS, ROLE_ORDER } from "../format";
import { Popover } from "./Popover";
import { ContextMenu } from "./ContextMenu";

export type Selection =
  | { kind: "folder"; folderId: number; accountId: number }
  | { kind: "drafts" }
  | { kind: "snoozed" }
  | { kind: "person"; address: string; name: string }
  | { kind: "senders" };

/** Wählbare Verzögerung für „Senden rückgängig machen“ (Sekunden, 0 = sofort senden) */
export const UNDO_DELAYS = [0, 5, 10, 20, 30] as const;
export type ThemePref = "system" | "light" | "dark";

const ROLE_ICONS: Record<FolderRole, typeof Inbox> = {
  inbox: Inbox,
  drafts: FileText,
  sent: Send,
  archive: Archive,
  all: Layers,
  flagged: Star,
  junk: ShieldAlert,
  trash: Trash2,
};

interface Props {
  accounts: Account[];
  folders: Record<number, Folder[]>;
  selection: Selection | null;
  syncing: Record<number, boolean>;
  syncErrors: Record<number, string | null>;
  localDraftCount: number;
  theme: ThemePref;
  version: string;
  onSelect: (s: Selection) => void;
  onAddAccount: () => void;
  onRemoveAccount: (a: Account) => void;
  onTheme: (t: ThemePref) => void;
  favorites: Favorite[];
  snoozedCount: number;
  undoDelay: number;
  onUndoDelay: (s: number) => void;
  onIdentities: (a: Account) => void;
  /** Dialog „Neuer Ordner“ öffnen (parentId null = oberste Ebene) */
  onNewFolder: (a: Account, parentId: number | null) => void;
  onFavoriteAttachments: (f: Favorite) => void;
  onRemoveFavorite: (f: Favorite) => void;
}

export function folderLabel(f: Folder): string {
  if (f.role && f.role !== "inbox") return ROLE_LABELS[f.role];
  if (f.role === "inbox") return ROLE_LABELS.inbox;
  const d = f.delimiter;
  return d ? f.displayName.split(d).pop() || f.displayName : f.displayName;
}

export function sortFolders(list: Folder[]): Folder[] {
  return list
    .filter((f) => f.selectable)
    .sort((a, b) => {
      const ra = a.role ? ROLE_ORDER.indexOf(a.role) : 99;
      const rb = b.role ? ROLE_ORDER.indexOf(b.role) : 99;
      if (ra !== rb) return ra - rb;
      return a.displayName.localeCompare(b.displayName, "de");
    });
}

function depth(f: Folder): number {
  if (f.role || !f.delimiter) return 0;
  const parts = f.displayName.split(f.delimiter);
  // Gmail-Unterordner von „[Gmail]“ nicht einrücken
  return Math.min(4, Math.max(0, parts.length - 1 - (parts[0] === "[Gmail]" || parts[0] === "[Google Mail]" ? 1 : 0)));
}

export function Sidebar(p: Props) {
  const [collapsed, setCollapsed] = useState<Record<number, boolean>>({});
  const [menuFor, setMenuFor] = useState<number | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [ctx, setCtx] = useState<{ x: number; y: number; account: Account; folder: Folder } | null>(null);
  const closeCtx = useCallback(() => setCtx(null), []);

  return (
    <aside className="sidebar glass">
      <div className="sidebar-scroll">
        {p.accounts.map((a) => {
          const list = sortFolders(p.folders[a.id] ?? []);
          const isCollapsed = collapsed[a.id];
          return (
            <section key={a.id} className="account">
              <div className="account-head">
                <button
                  className="account-toggle"
                  onClick={() => setCollapsed((c) => ({ ...c, [a.id]: !c[a.id] }))}
                  aria-expanded={!isCollapsed}
                  title={a.email}
                >
                  {isCollapsed ? <ChevronRight size={14} /> : <ChevronDown size={14} />}
                  <span className="account-name">{a.displayName || a.email}</span>
                  <span className="account-provider">{PROVIDER_LABELS[a.provider] ?? a.provider}</span>
                </button>
                {p.syncing[a.id] && <LoaderCircle size={14} className="spin muted" aria-label="Wird synchronisiert" />}
                {!p.syncing[a.id] && p.syncErrors[a.id] && (
                  <span title={p.syncErrors[a.id] ?? ""} className="warn-icon">
                    <TriangleAlert size={14} />
                  </span>
                )}
                <div className="account-menu-anchor">
                  <button className="icon-btn small" onClick={() => setMenuFor(a.id)} aria-label="Kontooptionen">
                    <Settings size={14} />
                  </button>
                  <Popover open={menuFor === a.id} onClose={() => setMenuFor(null)} align="right">
                    <div className="menu-caption">{a.email}</div>
                    <button
                      className="menu-item"
                      onClick={() => {
                        setMenuFor(null);
                        p.onNewFolder(a, null);
                      }}
                    >
                      <FolderPlus size={15} /> Neuer Ordner…
                    </button>
                    <button
                      className="menu-item"
                      onClick={() => {
                        setMenuFor(null);
                        p.onIdentities(a);
                      }}
                    >
                      <PenLine size={15} /> Identitäten &amp; Signaturen…
                    </button>
                    <button
                      className="menu-item danger"
                      onClick={() => {
                        setMenuFor(null);
                        p.onRemoveAccount(a);
                      }}
                    >
                      <UserMinus size={15} /> Konto entfernen…
                    </button>
                  </Popover>
                </div>
              </div>
              {!isCollapsed && (
                <ul className="folder-list">
                  {list.length === 0 && (
                    <li className="folder-empty">{p.syncing[a.id] ? "Ordner werden geladen…" : "Keine Ordner"}</li>
                  )}
                  {list.map((f) => {
                    const Icon = f.role ? ROLE_ICONS[f.role] : FolderIcon;
                    const active = p.selection?.kind === "folder" && p.selection.folderId === f.id;
                    const showUnread = f.unread > 0 && f.role !== "sent" && f.role !== "trash" && f.role !== "drafts";
                    return (
                      <li key={f.id}>
                        <button
                          className={`folder ${active ? "active" : ""}`}
                          style={{ paddingLeft: 14 + depth(f) * 14 }}
                          onClick={() => p.onSelect({ kind: "folder", folderId: f.id, accountId: a.id })}
                          onContextMenu={(e) => {
                            e.preventDefault();
                            setCtx({ x: e.clientX, y: e.clientY, account: a, folder: f });
                          }}
                          title={f.displayName}
                        >
                          <Icon size={16} className="folder-icon" />
                          <span className="folder-name">{folderLabel(f)}</span>
                          {showUnread && <span className="badge">{f.unread > 999 ? "999+" : f.unread}</span>}
                        </button>
                      </li>
                    );
                  })}
                </ul>
              )}
            </section>
          );
        })}

        {p.favorites.length > 0 && (
          <section className="account">
            <div className="account-head static">
              <Star size={14} className="muted" />
              <span className="account-name">Favoriten</span>
            </div>
            <ul className="folder-list">
              {p.favorites.map((f) => {
                const active = p.selection?.kind === "person" && p.selection.address.toLowerCase() === f.address.toLowerCase();
                return (
                  <li key={f.address} className="fav-item">
                    <button
                      className={`folder ${active ? "active" : ""}`}
                      onClick={() => p.onSelect({ kind: "person", address: f.address, name: f.name })}
                      title={f.address}
                    >
                      <span className="fav-initial" aria-hidden>
                        {(f.name || f.address).trim().charAt(0).toUpperCase()}
                      </span>
                      <span className="folder-name">{f.name || f.address}</span>
                      {f.unread > 0 && <span className="badge">{f.unread > 999 ? "999+" : f.unread}</span>}
                    </button>
                    <span className="fav-tools">
                      <button className="icon-btn tiny" title="Anhänge dieser Person" onClick={() => p.onFavoriteAttachments(f)}>
                        <Paperclip size={13} />
                      </button>
                      <button className="icon-btn tiny" title="Aus Favoriten entfernen" onClick={() => p.onRemoveFavorite(f)}>
                        <X size={13} />
                      </button>
                    </span>
                  </li>
                );
              })}
            </ul>
          </section>
        )}

        <section className="account">
          <div className="account-head static">
            <HardDrive size={14} className="muted" />
            <span className="account-name">Auf diesem PC</span>
          </div>
          <ul className="folder-list">
            <li>
              <button
                className={`folder ${p.selection?.kind === "drafts" ? "active" : ""}`}
                onClick={() => p.onSelect({ kind: "drafts" })}
              >
                <FileText size={16} className="folder-icon" />
                <span className="folder-name">Lokale Entwürfe</span>
                {p.localDraftCount > 0 && <span className="badge subtle">{p.localDraftCount}</span>}
              </button>
            </li>
            <li>
              <button
                className={`folder ${p.selection?.kind === "snoozed" ? "active" : ""}`}
                onClick={() => p.onSelect({ kind: "snoozed" })}
                title="Nachrichten, die später wieder erscheinen"
              >
                <Clock size={16} className="folder-icon" />
                <span className="folder-name">Zurückgestellt</span>
                {p.snoozedCount > 0 && <span className="badge subtle">{p.snoozedCount}</span>}
              </button>
            </li>
            <li>
              <button
                className={`folder ${p.selection?.kind === "senders" ? "active" : ""}`}
                onClick={() => p.onSelect({ kind: "senders" })}
              >
                <Newspaper size={16} className="folder-icon" />
                <span className="folder-name">Newsletter &amp; Regeln</span>
              </button>
            </li>
          </ul>
        </section>
      </div>

      {ctx && (
        <ContextMenu x={ctx.x} y={ctx.y} onClose={closeCtx} label={`Ordner ${folderLabel(ctx.folder)}`}>
          <div className="menu-caption">{folderLabel(ctx.folder)}</div>
          {!ctx.folder.role && (
            <button
              className="menu-item"
              onClick={() => {
                setCtx(null);
                p.onNewFolder(ctx.account, ctx.folder.id);
              }}
            >
              <FolderPlus size={15} /> Neuer Unterordner…
            </button>
          )}
          <button
            className="menu-item"
            onClick={() => {
              setCtx(null);
              p.onNewFolder(ctx.account, null);
            }}
          >
            <FolderPlus size={15} /> Neuer Ordner…
          </button>
        </ContextMenu>
      )}

      <div className="sidebar-footer">
        <button className="ghost-btn" onClick={p.onAddAccount}>
          <Plus size={16} /> Konto hinzufügen
        </button>
        <div className="account-menu-anchor">
          <button className="icon-btn" onClick={() => setSettingsOpen(true)} aria-label="Einstellungen" title="Einstellungen">
            {p.theme === "dark" ? <Moon size={16} /> : p.theme === "light" ? <Sun size={16} /> : <Monitor size={16} />}
          </button>
          <Popover open={settingsOpen} onClose={() => setSettingsOpen(false)} align="right" className="up">
            <div className="menu-caption">Darstellung</div>
            {(
              [
                ["system", "Wie Windows", Monitor],
                ["light", "Hell", Sun],
                ["dark", "Dunkel", Moon],
              ] as const
            ).map(([key, label, Icon]) => (
              <button
                key={key}
                className={`menu-item ${p.theme === key ? "checked" : ""}`}
                onClick={() => {
                  p.onTheme(key);
                  setSettingsOpen(false);
                }}
              >
                <Icon size={15} /> {label}
              </button>
            ))}
            <div className="menu-caption">Senden rückgängig machen</div>
            <div className="menu-seg">
              {UNDO_DELAYS.map((d) => (
                <button key={d} className={p.undoDelay === d ? "on" : ""} onClick={() => p.onUndoDelay(d)}>
                  {d === 0 ? "Aus" : `${d} s`}
                </button>
              ))}
            </div>
            <div className="menu-caption small wrap">
              Gesendet wird erst nach Ablauf der Zeit. Wird Glasmail vorher beendet, bleibt die Nachricht als lokaler Entwurf
              liegen und wird nicht gesendet.
            </div>
            <div className="menu-caption small">Glasmail {p.version}</div>
          </Popover>
        </div>
      </div>
    </aside>
  );
}
