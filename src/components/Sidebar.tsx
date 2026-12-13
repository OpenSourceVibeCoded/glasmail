import { useState } from "react";
import {
  Archive,
  ChevronDown,
  ChevronRight,
  FileText,
  Folder as FolderIcon,
  HardDrive,
  Inbox,
  Layers,
  LoaderCircle,
  Monitor,
  Moon,
  Plus,
  Send,
  Settings,
  ShieldAlert,
  Star,
  Sun,
  Trash2,
  TriangleAlert,
  UserMinus,
} from "lucide-react";
import type { Account, Folder, FolderRole } from "../types";
import { PROVIDER_LABELS, ROLE_LABELS, ROLE_ORDER } from "../format";
import { Popover } from "./Popover";

export type Selection = { kind: "folder"; folderId: number; accountId: number } | { kind: "drafts" };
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
          </ul>
        </section>
      </div>

      <div className="sidebar-footer">
        <button className="ghost-btn" onClick={p.onAddAccount}>
          <Plus size={16} /> Konto hinzufügen
        </button>
        <div className="account-menu-anchor">
          <button className="icon-btn" onClick={() => setSettingsOpen(true)} aria-label="Darstellung">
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
            <div className="menu-caption small">Glasmail {p.version}</div>
          </Popover>
        </div>
      </div>
    </aside>
  );
}
