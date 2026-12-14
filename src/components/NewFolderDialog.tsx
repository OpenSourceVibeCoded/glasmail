import { useMemo, useState } from "react";
import { FolderPlus, LoaderCircle, X } from "lucide-react";
import type { Account, Folder } from "../types";
import { api, errorMessage } from "../api";
import { folderLabel, sortFolders } from "./Sidebar";

interface Props {
  account: Account;
  folders: Folder[];
  /** Vorausgewählter übergeordneter Ordner (null = oberste Ebene) */
  parentId: number | null;
  onClose: () => void;
  onCreated: (folderId: number | null, name: string) => void;
}

/** Legt einen neuen Ordner auf dem Mailserver an. */
export function NewFolderDialog({ account, folders, parentId, onClose, onCreated }: Props) {
  const [name, setName] = useState("");
  const [parent, setParent] = useState<number | null>(parentId);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Unterordner nur unter eigenen Ordnern; Standardordner (Posteingang, Gesendet …)
  // lehnen Unterordner je nach Server ab.
  const parents = useMemo(() => sortFolders(folders).filter((f) => !f.role || f.id === parentId), [folders, parentId]);
  const delimiter = folders.find((f) => f.delimiter)?.delimiter ?? null;
  const trimmed = name.trim();
  const localError =
    trimmed.length > 100
      ? "Der Name ist zu lang (höchstens 100 Zeichen)."
      : delimiter && trimmed.includes(delimiter)
        ? `Der Name darf das Zeichen „${delimiter}“ nicht enthalten.`
        : null;

  const submit = async () => {
    if (!trimmed || localError || busy) return;
    setBusy(true);
    setError(null);
    try {
      const id = await api.createFolder(account.id, parent, trimmed);
      onCreated(id, trimmed);
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
    }
  };

  return (
    <div className="sheet-backdrop" onKeyDown={(e) => e.key === "Escape" && !busy && onClose()}>
      <form
        className="dialog glass-float new-folder"
        role="dialog"
        aria-modal
        aria-label="Neuer Ordner"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <header className="dialog-head">
          <h2>Neuer Ordner</h2>
          <span className="muted small ellipsis">{account.email}</span>
          <span className="grow" />
          <button type="button" className="icon-btn" onClick={onClose} disabled={busy} aria-label="Schließen">
            <X size={18} />
          </button>
        </header>
        {(error || localError) && <div className="inline-error">{error ?? localError}</div>}
        <label className="field-row">
          <span>Name</span>
          <input autoFocus value={name} maxLength={120} onChange={(e) => setName(e.target.value)} disabled={busy} />
        </label>
        <label className="field-row">
          <span>Ort</span>
          <select
            value={parent ?? ""}
            onChange={(e) => setParent(e.target.value ? Number(e.target.value) : null)}
            disabled={busy}
          >
            <option value="">Oberste Ebene</option>
            {parents.map((f) => (
              <option key={f.id} value={f.id}>
                {f.role ? folderLabel(f) : f.displayName}
              </option>
            ))}
          </select>
        </label>
        <p className="fineprint">
          Der Ordner wird direkt auf dem Mailserver angelegt und erscheint damit auch in anderen Programmen und im Webmail.
        </p>
        <div className="dialog-actions">
          <button type="button" className="ghost-btn" onClick={onClose} disabled={busy}>
            Abbrechen
          </button>
          <button type="submit" className="primary-btn" disabled={!trimmed || !!localError || busy}>
            {busy ? <LoaderCircle size={15} className="spin" /> : <FolderPlus size={15} />} Anlegen
          </button>
        </div>
      </form>
    </div>
  );
}
