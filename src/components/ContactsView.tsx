// Kontakte: Exchange (eigener Kontakte-Ordner und Firmenadressbuch) oder CardDAV
// (alle Adressbücher des Kontos). Daten werden live vom Server geholt.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import {
  Building2,
  BookUser,
  Briefcase,
  LoaderCircle,
  Mail,
  MapPin,
  Pencil,
  Phone,
  Plus,
  RefreshCw,
  Search,
  Trash2,
  Users,
  X,
} from "lucide-react";
import { api, errorMessage } from "../api";
import type { Account, ContactDetail, ContactFields, ContactSummary } from "../types";
import { Avatar } from "./Avatar";
import { ComingSoon } from "./ComingSoon";
import { DavConnect } from "./DavConnect";

type Source = "mailbox" | "directory";

const EMPTY: ContactFields = {
  givenName: "",
  surname: "",
  displayName: "",
  company: "",
  department: "",
  jobTitle: "",
  email1: "",
  email2: "",
  email3: "",
  businessPhone: "",
  mobilePhone: "",
  homePhone: "",
  street: "",
  postalCode: "",
  city: "",
  country: "",
  notes: "",
};

const nameOf = (c: ContactSummary) =>
  c.displayName || [c.givenName, c.surname].filter(Boolean).join(" ") || c.email || "(Ohne Namen)";

interface Props {
  accounts: Account[];
  onToast: (text: string, kind?: "info" | "error") => void;
  onCompose: (accountId: number, to: string) => void;
  onAddAccount: () => void;
  onAccountsChanged: () => void;
}

export function ContactsView({ accounts, onToast, onCompose, onAddAccount, onAccountsChanged }: Props) {
  const withContacts = accounts.filter((a) => a.hasContacts);
  const [accountId, setAccountId] = useState<number | null>(() => withContacts[0]?.id ?? accounts[0]?.id ?? null);
  const account = accounts.find((a) => a.id === accountId) ?? null;
  const [source, setSource] = useState<Source>("mailbox");
  const [contacts, setContacts] = useState<ContactSummary[]>([]);
  const [directory, setDirectory] = useState<ContactSummary[]>([]);
  const [query, setQuery] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<ContactSummary | null>(null);
  const [editor, setEditor] = useState<{ id: string | null; fields: ContactFields; version: string | null } | null>(null);
  const [reload, setReload] = useState(0);
  const dirReq = useRef(0);

  useEffect(() => {
    if (accountId == null || !accounts.some((a) => a.id === accountId)) setAccountId(withContacts[0]?.id ?? accounts[0]?.id ?? null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [accounts]);

  const isEws = account?.kind === "ews";
  const connected = account?.hasContacts === true;

  const loadContacts = useCallback(async () => {
    if (!account || !account.hasContacts) return;
    setLoading(true);
    setError(null);
    try {
      setContacts(await api.listContacts(account.id));
    } catch (e) {
      setContacts([]);
      setError(errorMessage(e));
    } finally {
      setLoading(false);
    }
  }, [account]);

  useEffect(() => {
    void loadContacts();
  }, [loadContacts, reload]);

  // Firmenadressbuch: Suche beim Tippen (mind. 2 Zeichen)
  useEffect(() => {
    if (source !== "directory" || !account || account.kind !== "ews") return;
    const q = query.trim();
    if (q.length < 2) {
      setDirectory([]);
      return;
    }
    const id = ++dirReq.current;
    const t = window.setTimeout(async () => {
      setLoading(true);
      setError(null);
      try {
        const r = await api.searchDirectory(account.id, q);
        if (id === dirReq.current) setDirectory(r);
      } catch (e) {
        if (id === dirReq.current) {
          setDirectory([]);
          setError(errorMessage(e));
        }
      } finally {
        if (id === dirReq.current) setLoading(false);
      }
    }, 350);
    return () => window.clearTimeout(t);
  }, [query, source, account]);

  const visible = useMemo(() => {
    if (source === "directory") return directory;
    const q = query.trim().toLowerCase();
    if (!q) return contacts;
    return contacts.filter((c) =>
      [c.displayName, c.givenName, c.surname, c.company, c.email, c.phone].some((v) => v.toLowerCase().includes(q)),
    );
  }, [source, directory, contacts, query]);

  if (!account) {
    return (
      <ComingSoon icon={<BookUser size={28} />} title="Kein Konto eingerichtet">
        <p>Fügen Sie ein Exchange-Konto hinzu, um Ihre Kontakte zu sehen.</p>
        <button className="primary-btn" onClick={onAddAccount}>Konto hinzufügen</button>
      </ComingSoon>
    );
  }

  const header = (
    <header className="commandbar">
      <button className="cmd-new" onClick={() => setEditor({ id: null, fields: { ...EMPTY }, version: null })} disabled={!connected} title="Neuer Kontakt">
        <Plus size={16} /> Neuer Kontakt
      </button>
      <div className="toolbar-sep" />
      {isEws && (
        <div className="segmented" role="radiogroup" aria-label="Quelle">
          <button className={source === "mailbox" ? "on" : ""} onClick={() => { setSource("mailbox"); setSelected(null); setError(null); }}>
            Meine Kontakte
          </button>
          <button className={source === "directory" ? "on" : ""} onClick={() => { setSource("directory"); setSelected(null); setError(null); }}>
            Firmenadressbuch
          </button>
        </div>
      )}
      <div className="commandbar-spacer" />
      {connected && source === "mailbox" && (
        <button className="icon-btn" onClick={() => setReload((n) => n + 1)} title="Aktualisieren">
          <RefreshCw size={15} className={loading ? "spin" : ""} />
        </button>
      )}
      {accounts.length > 1 && (
        <select className="cal-account" value={account.id} onChange={(e) => { setAccountId(Number(e.target.value)); setSelected(null); }} aria-label="Konto">
          {accounts.map((a) => (
            <option key={a.id} value={a.id}>{a.email}{a.hasContacts ? "" : " (nicht verbunden)"}</option>
          ))}
        </select>
      )}
    </header>
  );

  if (!connected) {
    return (
      <div className="module">
        {header}
        <DavConnect account={account} icon={<BookUser size={28} />} onConnected={onAccountsChanged} />
      </div>
    );
  }

  return (
    <div className="module">
      {header}
      {error && (
        <div className="banner error" role="alert">
          <span>{error}</span>
          {source === "mailbox" && <button className="link-btn" onClick={() => setReload((n) => n + 1)}>Erneut versuchen</button>}
        </div>
      )}
      <div className="contacts-body">
        <div className="contacts-list">
          <div className="contacts-search">
            <Search size={14} className="muted" />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={source === "directory" ? "Firmenadressbuch durchsuchen (mind. 2 Zeichen)" : "Kontakte filtern"}
              spellCheck={false}
              aria-label="Kontakte durchsuchen"
            />
            {loading && <LoaderCircle size={14} className="spin muted" />}
          </div>
          <div className="contacts-scroll">
            {visible.map((c, i) => (
              <button
                key={c.id || `${c.email}:${i}`}
                className={`contact-row ${selected && (selected.id ? selected.id === c.id : selected.email === c.email && nameOf(selected) === nameOf(c)) ? "selected" : ""}`}
                onClick={() => setSelected(c)}
              >
                {c.isGroup ? <span className="avatar group"><Users size={14} /></span> : <Avatar name={nameOf(c)} address={c.email} />}
                <span className="contact-row-text">
                  <span className="contact-name">{nameOf(c)}</span>
                  <span className="contact-sub">{[c.email, c.company].filter(Boolean).join(" · ")}</span>
                </span>
              </button>
            ))}
            {!loading && visible.length === 0 && (
              <div className="empty small">
                {source === "directory"
                  ? query.trim().length < 2 ? "Geben Sie einen Namen oder eine Adresse ein." : "Keine Treffer im Firmenadressbuch."
                  : query ? "Keine passenden Kontakte." : "Keine Kontakte vorhanden."}
              </div>
            )}
            {source === "directory" && directory.length >= 100 && (
              <div className="empty small">Es werden höchstens 100 Treffer angezeigt – bitte Suche verfeinern.</div>
            )}
          </div>
        </div>
        <div className="contact-detail-wrap">
          {selected ? (
            <ContactCard
              key={selected.id || selected.email}
              accountId={account.id}
              summary={selected}
              onCompose={(to) => onCompose(account.id, to)}
              onEdit={(id, fields, version) => setEditor({ id, fields, version })}
              onDeleted={() => { setSelected(null); setReload((n) => n + 1); onToast("Kontakt gelöscht."); }}
              onToast={onToast}
            />
          ) : (
            <div className="empty">
              <BookUser size={30} className="muted" />
              <span>Wählen Sie einen Kontakt aus.</span>
            </div>
          )}
        </div>
      </div>
      {editor && (
        <ContactEditor
          accountId={account.id}
          contactId={editor.id}
          initial={editor.fields}
          version={editor.version}
          onClose={() => setEditor(null)}
          onSaved={(id, f) => {
            setEditor(null);
            setReload((n) => n + 1);
            setSource("mailbox");
            setSelected({
              id,
              displayName: f.displayName || [f.givenName, f.surname].filter(Boolean).join(" "),
              givenName: f.givenName,
              surname: f.surname,
              company: f.company,
              jobTitle: f.jobTitle,
              email: f.email1,
              phone: f.businessPhone || f.mobilePhone,
              isGroup: false,
              source: "mailbox",
            });
            onToast(editor.id ? "Kontakt gespeichert." : "Kontakt angelegt.");
          }}
        />
      )}
    </div>
  );
}

function ContactCard({ accountId, summary, onCompose, onEdit, onDeleted, onToast }: {
  accountId: number;
  summary: ContactSummary;
  onCompose: (to: string) => void;
  onEdit: (id: string, f: ContactFields, version: string | null) => void;
  onDeleted: () => void;
  onToast: (text: string, kind?: "info" | "error") => void;
}) {
  const [d, setD] = useState<ContactDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const loadable = summary.source === "mailbox" && summary.id !== "";

  useEffect(() => {
    if (!loadable) return;
    let alive = true;
    api.getContact(accountId, summary.id)
      .then((x) => alive && setD(x))
      .catch((e) => alive && setError(errorMessage(e)));
    return () => { alive = false; };
  }, [accountId, summary.id, loadable]);
  const editable = d?.editable === true;

  const f: ContactFields = d ?? {
    ...EMPTY,
    displayName: summary.displayName,
    givenName: summary.givenName,
    surname: summary.surname,
    company: summary.company,
    jobTitle: summary.jobTitle,
    email1: summary.email,
    businessPhone: summary.phone,
  };
  const name = f.displayName || [f.givenName, f.surname].filter(Boolean).join(" ") || f.email1 || "(Ohne Namen)";
  const emails = [f.email1, f.email2, f.email3].filter(Boolean);
  const phones: [string, string][] = (
    [["Geschäftlich", f.businessPhone], ["Mobil", f.mobilePhone], ["Privat", f.homePhone]] as [string, string][]
  ).filter(([, v]) => v);
  const address = [f.street, [f.postalCode, f.city].filter(Boolean).join(" "), f.country].filter(Boolean);

  const remove = async () => {
    const ok = await ask(`Kontakt „${name}“ löschen?`, { title: "Kontakt löschen", kind: "warning", okLabel: "Löschen", cancelLabel: "Abbrechen" });
    if (!ok) return;
    try {
      await api.deleteContact(accountId, summary.id);
      onDeleted();
    } catch (e) {
      onToast(errorMessage(e), "error");
    }
  };

  return (
    <div className="contact-card">
      <div className="contact-hero">
        {summary.isGroup ? <span className="avatar group large"><Users size={22} /></span> : <Avatar name={name} address={f.email1} />}
        <div>
          <h2>{name}</h2>
          {(f.jobTitle || f.company) && (
            <div className="muted">{[f.jobTitle, f.department, f.company].filter(Boolean).join(" · ")}</div>
          )}
          <div className="muted small">
            {summary.source === "directory" ? "Firmenadressbuch (nur lesend)" : summary.isGroup ? "Kontaktgruppe (hier nicht bearbeitbar)" : "Meine Kontakte"}
          </div>
        </div>
      </div>
      <div className="contact-actions">
        {f.email1 && (
          <button className="primary-btn" onClick={() => onCompose(f.email1)}><Mail size={15} /> E-Mail schreiben</button>
        )}
        {editable && (
          <button className="ghost-btn" onClick={() => onEdit(summary.id, f, d?.version ?? null)} disabled={!d}><Pencil size={15} /> Bearbeiten</button>
        )}
        {editable && (
          <button className="ghost-btn danger" onClick={remove}><Trash2 size={15} /> Löschen</button>
        )}
      </div>
      {error && <div className="inline-error" role="alert">{error}</div>}
      {loadable && !d && !error && <LoaderCircle className="spin muted" />}
      <dl className="contact-fields">
        {emails.map((e, i) => (
          <div key={e + i}>
            <dt><Mail size={14} /> E-Mail{emails.length > 1 ? ` ${i + 1}` : ""}</dt>
            <dd><button className="link-btn" onClick={() => onCompose(e)}>{e}</button></dd>
          </div>
        ))}
        {phones.map(([l, v]) => (
          <div key={l}><dt><Phone size={14} /> {l}</dt><dd className="selectable">{v}</dd></div>
        ))}
        {f.company && <div><dt><Building2 size={14} /> Firma</dt><dd>{f.company}{f.department ? `, ${f.department}` : ""}</dd></div>}
        {f.jobTitle && <div><dt><Briefcase size={14} /> Position</dt><dd>{f.jobTitle}</dd></div>}
        {address.length > 0 && <div><dt><MapPin size={14} /> Adresse (geschäftlich)</dt><dd className="selectable">{address.map((l) => <div key={l}>{l}</div>)}</dd></div>}
      </dl>
      {f.notes.trim() && <pre className="cal-notes">{f.notes.trim()}</pre>}
    </div>
  );
}

const FIELD_GROUPS: { title: string; fields: [keyof ContactFields, string][] }[] = [
  { title: "Name", fields: [["givenName", "Vorname"], ["surname", "Nachname"], ["displayName", "Anzeigename (leer = automatisch)"]] },
  { title: "Arbeit", fields: [["company", "Firma"], ["department", "Abteilung"], ["jobTitle", "Position"]] },
  { title: "E-Mail", fields: [["email1", "E-Mail"], ["email2", "E-Mail 2"], ["email3", "E-Mail 3"]] },
  { title: "Telefon", fields: [["businessPhone", "Geschäftlich"], ["mobilePhone", "Mobil"], ["homePhone", "Privat"]] },
  { title: "Adresse (geschäftlich)", fields: [["street", "Straße"], ["postalCode", "PLZ"], ["city", "Ort"], ["country", "Land"]] },
];

function ContactEditor({ accountId, contactId, initial, version, onClose, onSaved }: {
  accountId: number;
  contactId: string | null;
  version: string | null;
  initial: ContactFields;
  onClose: () => void;
  onSaved: (id: string, f: ContactFields) => void;
}) {
  const [f, setF] = useState<ContactFields>(initial);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const save = async () => {
    setError(null);
    if (![f.givenName, f.surname, f.displayName, f.company].some((v) => v.trim())) {
      return setError("Bitte geben Sie mindestens einen Namen oder eine Firma an.");
    }
    setBusy(true);
    try {
      const trimmed = Object.fromEntries(Object.entries(f).map(([k, v]) => [k, k === "notes" ? v : String(v).trim()])) as unknown as ContactFields;
      onSaved(await api.saveContact(accountId, contactId, trimmed, version), trimmed);
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
    }
  };

  return (
    <div className="sheet-backdrop">
      <form
        className="wizard glass-float contact-editor"
        role="dialog"
        aria-modal
        aria-label={contactId ? "Kontakt bearbeiten" : "Neuer Kontakt"}
        onSubmit={(e) => { e.preventDefault(); void save(); }}
      >
        <header className="wizard-head">
          <h2>{contactId ? "Kontakt bearbeiten" : "Neuer Kontakt"}</h2>
          {!busy && <button type="button" className="icon-btn" onClick={onClose} aria-label="Schließen"><X size={18} /></button>}
        </header>
        <div className="wizard-body">
          {FIELD_GROUPS.map((g) => (
            <fieldset key={g.title} className="contact-group">
              <legend>{g.title}</legend>
              <div className="form-grid">
                {g.fields.map(([k, label], i) => (
                  <label key={k}>
                    <span>{label}</span>
                    <input
                      type={k.startsWith("email") ? "email" : k.endsWith("Phone") ? "tel" : "text"}
                      value={f[k]}
                      onChange={(e) => setF({ ...f, [k]: e.target.value })}
                      maxLength={255}
                      spellCheck={false}
                      autoFocus={i === 0 && g.title === "Name"}
                    />
                  </label>
                ))}
              </div>
            </fieldset>
          ))}
          <label className="block-label">
            <span>Notizen</span>
            <textarea value={f.notes} onChange={(e) => setF({ ...f, notes: e.target.value })} rows={4} />
          </label>
          {error && <div className="inline-error" role="alert">{error}</div>}
          <div className="wizard-actions">
            <button type="button" className="ghost-btn" onClick={onClose} disabled={busy}>Abbrechen</button>
            <button type="submit" className="primary-btn" disabled={busy}>
              {busy && <LoaderCircle size={15} className="spin" />} Speichern
            </button>
          </div>
        </div>
      </form>
    </div>
  );
}
