// Newsletter, stummgeschaltete/blockierte Absender und lokale Regeln.
// Regeln werden nur auf diesem Gerät gespeichert und auf neu eintreffende Posteingangs-
// nachrichten angewendet, solange Glasmail läuft.
import { useCallback, useEffect, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import {
  Archive,
  Ban,
  BellOff,
  Eye,
  ListFilter,
  LoaderCircle,
  MailCheck,
  MailMinus,
  Newspaper,
  Play,
  Plus,
  Trash2,
  Undo2,
} from "lucide-react";
import { api, errorMessage } from "../api";
import type { Account, Folder, Newsletter, Rule, RuleAction, RuleField, RuleInput, RuleOp } from "../types";
import { listDate } from "../format";
import { folderLabel, sortFolders } from "./Sidebar";

type Tab = "newsletter" | "senders" | "rules";

interface Props {
  accounts: Account[];
  folders: Record<number, Folder[]>;
  onShowSender: (address: string, name: string) => void;
  onUnsubscribe: (target: string) => void;
  onToast: (msg: string, kind?: "info" | "error") => void;
}

const FIELD_LABELS: Record<RuleField, string> = {
  from: "Absender",
  to: "Empfänger (An/Cc)",
  subject: "Betreff",
  domain: "Absender-Domain",
};
const OP_LABELS: Record<RuleOp, string> = { contains: "enthält", equals: "ist gleich" };
const ACTION_LABELS: Record<RuleAction, string> = {
  read: "Als gelesen markieren",
  flag: "Markieren",
  move: "In Ordner verschieben",
  archive: "Archivieren",
  junk: "In den Spam-Ordner",
  trash: "In den Papierkorb",
};

export function SendersView({ accounts, folders, onShowSender, onUnsubscribe, onToast }: Props) {
  const [tab, setTab] = useState<Tab>("newsletter");
  const [letters, setLetters] = useState<Newsletter[] | null>(null);
  const [rules, setRules] = useState<Rule[]>([]);
  const [busy, setBusy] = useState<string | null>(null);

  const reload = useCallback(() => {
    api.listNewsletters().then(setLetters).catch((e) => onToast(errorMessage(e), "error"));
    api.listRules().then(setRules).catch((e) => onToast(errorMessage(e), "error"));
  }, [onToast]);
  useEffect(reload, [reload]);

  const run = async (key: string, f: () => Promise<unknown>, done?: string) => {
    setBusy(key);
    try {
      await f();
      if (done) onToast(done);
      reload();
    } catch (e) {
      onToast(errorMessage(e), "error");
    } finally {
      setBusy(null);
    }
  };

  const bulk = async (n: Newsletter, action: "read" | "trash" | "archive") => {
    if (action === "trash") {
      const ok = await ask(`Alle ${n.count} Nachrichten von ${n.address} in den Papierkorb verschieben?`, {
        title: "Nachrichten löschen",
        kind: "warning",
        okLabel: "In den Papierkorb",
        cancelLabel: "Abbrechen",
      });
      if (!ok) return;
    }
    await run(`${n.address}:${action}`, async () => {
      const count = await api.senderBulkAction(n.address, action);
      onToast(
        action === "read"
          ? `${count} Nachrichten als gelesen markiert.`
          : action === "archive"
            ? `${count} Nachrichten archiviert.`
            : `${count} Nachrichten in den Papierkorb verschoben.`,
      );
    });
  };

  const senderRules = rules.filter((r) => r.kind !== "rule");
  const plainRules = rules.filter((r) => r.kind === "rule");

  return (
    <section className="senders-view surface" aria-label="Newsletter und Regeln">
      <header className="pane-header">
        <div className="pane-title">
          <h1>Newsletter &amp; Regeln</h1>
          <div className="pane-sub">Alles wird lokal auf diesem Gerät gespeichert und ausgewertet.</div>
        </div>
      </header>
      <div className="segmented tabs" role="tablist">
        {(
          [
            ["newsletter", "Newsletter", Newspaper],
            ["senders", "Stumm & blockiert", BellOff],
            ["rules", "Regeln", ListFilter],
          ] as const
        ).map(([id, label, Icon]) => (
          <button key={id} role="tab" aria-selected={tab === id} className={tab === id ? "active" : ""} onClick={() => setTab(id)}>
            <Icon size={14} /> {label}
          </button>
        ))}
      </div>

      <div className="senders-scroll">
        {tab === "newsletter" && (
          <>
            <p className="fineprint">
              Erkannt an den Kopfzeilen „List-Unsubscribe“ bzw. „List-Id“. „Abmelden“ öffnet die vom Absender angegebene
              Abmeldeseite im Browser oder eine vorbereitete Abmelde-Mail; Glasmail meldet nicht selbst im Hintergrund ab.
            </p>
            {!letters && <LoaderCircle className="spin" size={20} />}
            {letters?.length === 0 && <div className="state-box"><Newspaper size={26} /><p>Keine Newsletter in den geladenen Nachrichten.</p></div>}
            {letters?.map((n) => {
              const web = n.unsubscribe.find((u) => u.toLowerCase().startsWith("https://"));
              const mail = n.unsubscribe.find((u) => u.toLowerCase().startsWith("mailto:"));
              return (
                <div key={n.address} className="sender-row">
                  <div className="sender-main">
                    <div className="sender-title">
                      <span className="ellipsis">{n.name || n.address}</span>
                      {n.muted && <span className="tag">stumm</span>}
                      {n.blocked && <span className="tag danger">blockiert</span>}
                    </div>
                    <div className="muted small ellipsis">
                      {n.address} · {n.count} {n.count === 1 ? "Nachricht" : "Nachrichten"}
                      {n.unread > 0 && ` · ${n.unread} ungelesen`} · zuletzt {listDate(n.lastDate)}
                    </div>
                  </div>
                  <div className="sender-actions">
                    {(web || mail) && (
                      <button className="ghost-btn small" onClick={() => onUnsubscribe((web ?? mail)!)} title={web ? "Abmeldeseite öffnen" : "Abmelde-Mail vorbereiten"}>
                        <MailMinus size={14} /> Abmelden
                      </button>
                    )}
                    <button className="icon-btn small" title="Nachrichten anzeigen" onClick={() => onShowSender(n.address, n.name)}>
                      <Eye size={15} />
                    </button>
                    <button className="icon-btn small" title="Alle als gelesen markieren" disabled={busy != null || n.unread === 0} onClick={() => bulk(n, "read")}>
                      <MailCheck size={15} />
                    </button>
                    <button className="icon-btn small" title="Alle archivieren" disabled={busy != null} onClick={() => bulk(n, "archive")}>
                      <Archive size={15} />
                    </button>
                    <button className="icon-btn small" title="Alle in den Papierkorb" disabled={busy != null} onClick={() => bulk(n, "trash")}>
                      <Trash2 size={15} />
                    </button>
                    <button
                      className={`icon-btn small ${n.muted ? "pressed" : ""}`}
                      title={n.muted ? "Stummschaltung aufheben" : "Stummschalten: neue Mails automatisch als gelesen"}
                      onClick={() => run(`${n.address}:mute`, () => api.setSenderState(n.address, n.muted ? "none" : "mute"))}
                    >
                      <BellOff size={15} />
                    </button>
                    <button
                      className={`icon-btn small ${n.blocked ? "pressed" : ""}`}
                      title={n.blocked ? "Blockierung aufheben" : "Blockieren: neue Mails in den Spam-Ordner"}
                      onClick={() => run(`${n.address}:block`, () => api.setSenderState(n.address, n.blocked ? "none" : "block"))}
                    >
                      <Ban size={15} />
                    </button>
                  </div>
                </div>
              );
            })}
          </>
        )}

        {tab === "senders" && (
          <>
            <p className="fineprint">
              Stummgeschaltet: neue Mails werden automatisch als gelesen markiert. Blockiert: neue Mails werden in den
              Spam-Ordner des Kontos verschoben. Gilt für alle Konten und neu eintreffende Nachrichten im Posteingang.
            </p>
            <SenderForm onAdd={(addr, state) => run(`add:${addr}`, () => api.setSenderState(addr, state))} />
            {senderRules.length === 0 && <p className="muted">Keine stummgeschalteten oder blockierten Absender.</p>}
            {senderRules.map((r) => (
              <div key={r.id} className="sender-row">
                <div className="sender-main">
                  <div className="sender-title">
                    <span className="ellipsis">{r.value}</span>
                    <span className={`tag ${r.kind === "block" ? "danger" : ""}`}>{r.kind === "block" ? "blockiert" : "stumm"}</span>
                  </div>
                </div>
                <div className="sender-actions">
                  <button className="ghost-btn small" onClick={() => run(`none:${r.value}`, () => api.setSenderState(r.value, "none"))}>
                    <Undo2 size={14} /> Aufheben
                  </button>
                </div>
              </div>
            ))}
          </>
        )}

        {tab === "rules" && (
          <>
            <p className="fineprint">
              Regeln werden auf diesem Gerät gespeichert und auf neu eintreffende Nachrichten im Posteingang angewendet, solange
              Glasmail läuft. Die Aktionen selbst (verschieben, gelesen …) werden wie von Hand auf dem Server ausgeführt.
            </p>
            <RuleForm accounts={accounts} folders={folders} onAdd={(input) => run("add-rule", () => api.addRule(input), "Regel angelegt.")} />
            <div className="rules-head">
              <h2>Regeln</h2>
              <button
                className="ghost-btn small"
                disabled={busy != null || plainRules.length + senderRules.length === 0}
                onClick={() =>
                  run("apply", async () => {
                    const n = await api.applyRulesNow(null);
                    onToast(n === 0 ? "Keine Nachricht im Posteingang passt auf die Regeln." : `${n} Aktionen ausgeführt.`);
                  })
                }
                title="Auf die neuesten 1000 Nachrichten im Posteingang anwenden"
              >
                {busy === "apply" ? <LoaderCircle size={14} className="spin" /> : <Play size={14} />} Jetzt auf Posteingang anwenden
              </button>
            </div>
            {plainRules.length === 0 && <p className="muted">Noch keine Regeln.</p>}
            {plainRules.map((r) => (
              <div key={r.id} className={`rule-row ${r.enabled ? "" : "disabled"}`}>
                <label className="switch" title={r.enabled ? "Aktiv" : "Inaktiv"}>
                  <input type="checkbox" checked={r.enabled} onChange={(e) => run(`en:${r.id}`, () => api.setRuleEnabled(r.id, e.target.checked))} />
                  <span />
                </label>
                <div className="rule-text">
                  Wenn <b>{FIELD_LABELS[r.field]}</b> {OP_LABELS[r.op]} „{r.value}“ → <b>{describeAction(r, folders)}</b>
                  <div className="muted small">{r.accountId == null ? "Alle Konten" : accounts.find((a) => a.id === r.accountId)?.email}</div>
                </div>
                <button className="icon-btn small" title="Regel löschen" onClick={() => run(`del:${r.id}`, () => api.deleteRule(r.id))}>
                  <Trash2 size={15} />
                </button>
              </div>
            ))}
          </>
        )}
      </div>
    </section>
  );
}

function describeAction(r: Rule, folders: Record<number, Folder[]>): string {
  if (r.action !== "move") return ACTION_LABELS[r.action];
  if (r.targetFolderId == null) return "Verschieben (Zielordner fehlt – Regel wirkungslos)";
  for (const list of Object.values(folders)) {
    const f = list.find((x) => x.id === r.targetFolderId);
    if (f) return `Nach „${folderLabel(f)}“ verschieben`;
  }
  return "In Ordner verschieben";
}

function SenderForm({ onAdd }: { onAdd: (addr: string, state: "mute" | "block") => void }) {
  const [addr, setAddr] = useState("");
  const [state, setState] = useState<"mute" | "block">("mute");
  return (
    <form
      className="inline-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (addr.trim()) onAdd(addr.trim(), state);
        setAddr("");
      }}
    >
      <input value={addr} onChange={(e) => setAddr(e.target.value)} placeholder="absender@example.com" spellCheck={false} />
      <select value={state} onChange={(e) => setState(e.target.value as "mute" | "block")}>
        <option value="mute">Stummschalten</option>
        <option value="block">Blockieren</option>
      </select>
      <button className="ghost-btn small" type="submit" disabled={!addr.includes("@")}>
        <Plus size={14} /> Hinzufügen
      </button>
    </form>
  );
}

function RuleForm({
  accounts,
  folders,
  onAdd,
}: {
  accounts: Account[];
  folders: Record<number, Folder[]>;
  onAdd: (input: RuleInput) => void;
}) {
  const [accountId, setAccountId] = useState<number | null>(null);
  const [field, setField] = useState<RuleField>("from");
  const [op, setOp] = useState<RuleOp>("contains");
  const [value, setValue] = useState("");
  const [action, setAction] = useState<RuleAction>("move");
  const [target, setTarget] = useState<number | null>(null);
  const targets = accountId != null ? sortFolders(folders[accountId] ?? []) : [];
  const needsTarget = action === "move";
  const valid = value.trim().length > 0 && (!needsTarget || (accountId != null && target != null));

  return (
    <form
      className="rule-form"
      onSubmit={(e) => {
        e.preventDefault();
        if (!valid) return;
        onAdd({ accountId, field, op: field === "domain" ? "equals" : op, value: value.trim(), action, targetFolderId: needsTarget ? target : null });
        setValue("");
      }}
    >
      <div className="rule-line">
        <span>Wenn</span>
        <select value={field} onChange={(e) => setField(e.target.value as RuleField)}>
          {Object.entries(FIELD_LABELS).map(([k, v]) => (
            <option key={k} value={k}>
              {v}
            </option>
          ))}
        </select>
        {field !== "domain" && (
          <select value={op} onChange={(e) => setOp(e.target.value as RuleOp)}>
            <option value="contains">enthält</option>
            <option value="equals">ist gleich</option>
          </select>
        )}
        <input
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder={field === "domain" ? "example.com" : field === "subject" ? "Rechnung" : "name@example.com"}
          spellCheck={false}
        />
      </div>
      <div className="rule-line">
        <span>dann</span>
        <select value={action} onChange={(e) => setAction(e.target.value as RuleAction)}>
          {Object.entries(ACTION_LABELS).map(([k, v]) => (
            <option key={k} value={k}>
              {v}
            </option>
          ))}
        </select>
        {needsTarget && (
          <select value={target ?? ""} onChange={(e) => setTarget(e.target.value ? Number(e.target.value) : null)} disabled={accountId == null}>
            <option value="">{accountId == null ? "Erst Konto wählen" : "Zielordner …"}</option>
            {targets.map((f) => (
              <option key={f.id} value={f.id}>
                {folderLabel(f)}
              </option>
            ))}
          </select>
        )}
      </div>
      <div className="rule-line">
        <span>Konto</span>
        <select
          value={accountId ?? ""}
          onChange={(e) => {
            setAccountId(e.target.value ? Number(e.target.value) : null);
            setTarget(null);
          }}
        >
          <option value="">Alle Konten</option>
          {accounts.map((a) => (
            <option key={a.id} value={a.id}>
              {a.email}
            </option>
          ))}
        </select>
        <span className="grow" />
        <button className="primary-btn small" type="submit" disabled={!valid}>
          <Plus size={14} /> Regel anlegen
        </button>
      </div>
    </form>
  );
}
