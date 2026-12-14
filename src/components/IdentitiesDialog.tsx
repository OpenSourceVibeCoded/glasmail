// Absenderidentitäten und Signaturen eines Kontos (lokal gespeichert).
import { useEffect, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { Plus, Save, Trash2, X } from "lucide-react";
import { api, errorMessage } from "../api";
import type { Account, Identity, IdentityInput } from "../types";

interface Props {
  account: Account;
  onClose: () => void;
  onChanged: () => void;
  onToast: (msg: string, kind?: "info" | "error") => void;
}

export function IdentitiesDialog({ account, onClose, onChanged, onToast }: Props) {
  const [list, setList] = useState<Identity[]>([]);
  const [edit, setEdit] = useState<IdentityInput | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = () =>
    api
      .listIdentities()
      .then((all) => setList(all.filter((i) => i.accountId === account.id)))
      .catch((e) => setError(errorMessage(e)));
  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [account.id]);

  const blank = (): IdentityInput => ({
    id: null,
    accountId: account.id,
    name: account.displayName,
    email: list.some((i) => i.email.toLowerCase() === account.email.toLowerCase()) ? "" : account.email,
    signature: "",
    isDefault: list.length === 0,
  });

  const save = async () => {
    if (!edit) return;
    try {
      await api.saveIdentity(edit);
      setEdit(null);
      setError(null);
      await load();
      onChanged();
      onToast("Identität gespeichert.");
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const remove = async (i: Identity) => {
    const ok = await ask(`Identität ${i.email} löschen?`, { title: "Identität löschen", kind: "warning", okLabel: "Löschen", cancelLabel: "Abbrechen" });
    if (!ok) return;
    try {
      await api.deleteIdentity(i.id);
      if (edit?.id === i.id) setEdit(null);
      await load();
      onChanged();
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  return (
    <div className="sheet-backdrop" onKeyDown={(e) => e.key === "Escape" && onClose()}>
      <div className="dialog glass-float identities" role="dialog" aria-modal aria-label="Identitäten und Signaturen">
        <header className="dialog-head">
          <h2>Identitäten &amp; Signaturen</h2>
          <span className="muted small">{account.email}</span>
          <span className="grow" />
          <button className="icon-btn" onClick={onClose} aria-label="Schließen">
            <X size={18} />
          </button>
        </header>
        {error && <div className="inline-error">{error}</div>}
        <p className="fineprint">
          Beim Verfassen lässt sich zwischen diesen Absenderadressen wechseln; die passende Signatur wird eingesetzt. Der
          Mailserver muss das Senden mit der Adresse erlauben (z. B. als Alias oder mit „Senden als“-Berechtigung), sonst lehnt
          er die Nachricht ab. Für die Hauptadresse kann hier eine Signatur hinterlegt werden.
        </p>
        <div className="identity-list">
          {list.map((i) => (
            <div key={i.id} className={`identity-row ${edit?.id === i.id ? "active" : ""}`}>
              <button className="identity-pick" onClick={() => setEdit({ ...i })}>
                <span className="ellipsis">
                  {i.name} &lt;{i.email}&gt;
                </span>
                {i.isDefault && <span className="tag">Standard</span>}
                {i.signature && <span className="muted small">mit Signatur</span>}
              </button>
              <button className="icon-btn small" title="Löschen" onClick={() => remove(i)}>
                <Trash2 size={15} />
              </button>
            </div>
          ))}
          {list.length === 0 && <p className="muted">Noch keine Identitäten – es wird die Hauptadresse ohne Signatur verwendet.</p>}
          <button className="ghost-btn small" onClick={() => setEdit(blank())}>
            <Plus size={14} /> Identität hinzufügen
          </button>
        </div>
        {edit && (
          <div className="identity-form">
            <label className="field-row">
              <span>Name</span>
              <input value={edit.name} onChange={(e) => setEdit({ ...edit, name: e.target.value })} />
            </label>
            <label className="field-row">
              <span>Adresse</span>
              <input value={edit.email} onChange={(e) => setEdit({ ...edit, email: e.target.value })} spellCheck={false} placeholder="name@example.com" />
            </label>
            <label className="field-col">
              <span>Signatur</span>
              <textarea
                value={edit.signature}
                onChange={(e) => setEdit({ ...edit, signature: e.target.value })}
                rows={5}
                placeholder={"Viele Grüße\nAnna Beispiel"}
              />
            </label>
            <label className="check-row">
              <input type="checkbox" checked={edit.isDefault} onChange={(e) => setEdit({ ...edit, isDefault: e.target.checked })} />
              Standard für neue Nachrichten dieses Kontos
            </label>
            <div className="dialog-actions">
              <button className="ghost-btn" onClick={() => setEdit(null)}>
                Abbrechen
              </button>
              <button className="primary-btn" onClick={save} disabled={!edit.email.includes("@")}>
                <Save size={15} /> Speichern
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
