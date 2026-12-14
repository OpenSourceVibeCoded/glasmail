import { useCallback, useEffect, useRef, useState } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import { LoaderCircle, Paperclip, Send, Trash2, X } from "lucide-react";
import { api, errorMessage } from "../api";
import type { Account, AttachmentRef, Draft, Identity } from "../types";
import { formatSize } from "../format";

interface Props {
  initial: Draft;
  accounts: Account[];
  onClose: (reason: "closed" | "sent" | "discarded") => void;
  onToast: (msg: string, kind?: "info" | "error") => void;
  onDraftsChanged: () => void;
  /** Übergibt den gespeicherten Entwurf an die Sendewarteschlange (Senden rückgängig machen). */
  onQueueSend: (draft: Draft) => void;
}

type Fields = Pick<Draft, "accountId" | "to" | "cc" | "bcc" | "subject" | "body">;

const QUOTE_MARK = "\n\n-----Ursprüngliche Nachricht-----";

function sigBlock(signature: string): string {
  return signature.trim() ? `\n\n-- \n${signature.trim()}` : "";
}

/** Ersetzt die zuletzt eingefügte Signatur oder setzt die neue über das Zitat bzw. ans Ende. */
function swapSignature(body: string, oldBlock: string, newBlock: string): string {
  if (oldBlock && body.includes(oldBlock)) return body.replace(oldBlock, newBlock);
  if (!newBlock) return body;
  const q = body.indexOf(QUOTE_MARK);
  if (q >= 0) return body.slice(0, q) + newBlock + body.slice(q);
  return body.replace(/\s+$/, "") + newBlock;
}

export function Composer({ initial, accounts, onClose, onToast, onDraftsChanged, onQueueSend }: Props) {
  const [fields, setFields] = useState<Fields>({
    accountId: initial.accountId,
    to: initial.to,
    cc: initial.cc,
    bcc: initial.bcc,
    subject: initial.subject,
    body: initial.body,
  });
  const [showCc, setShowCc] = useState(Boolean(initial.cc || initial.bcc));
  const [attachments, setAttachments] = useState<AttachmentRef[]>([]);
  const [identities, setIdentities] = useState<Identity[]>([]);
  const [identityId, setIdentityId] = useState<number | null>(initial.identityId ?? null);
  const sigRef = useRef("");
  const [draftId, setDraftId] = useState<number | null>(initial.id ?? null);
  const [dirty, setDirty] = useState(false);
  const [savedAt, setSavedAt] = useState<Date | null>(null);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const toRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLTextAreaElement>(null);
  const savingRef = useRef<Promise<number | null> | null>(null);

  useEffect(() => {
    if (initial.attachments.length > 0) {
      api
        .describeAttachments(initial.attachments)
        .then(setAttachments)
        .catch((e) => setError(errorMessage(e)));
    }
    api
      .listIdentities()
      .then((list) => {
        setIdentities(list);
        // Neuer Entwurf ohne gewählte Identität: Standardidentität des Kontos samt Signatur einsetzen
        if (initial.id == null && initial.identityId == null) {
          const def = list.find((i) => i.accountId === initial.accountId && i.isDefault);
          if (def) applyIdentity(initial.accountId, def, false);
        } else if (initial.identityId != null) {
          const cur = list.find((i) => i.id === initial.identityId);
          if (cur) sigRef.current = sigBlock(cur.signature);
        }
      })
      .catch(() => undefined);
    if (initial.to) {
      bodyRef.current?.focus();
      bodyRef.current?.setSelectionRange(0, 0);
    } else {
      toRef.current?.focus();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const currentDraft = useCallback(
    (): Draft => ({
      id: draftId,
      ...fields,
      identityId,
      inReplyTo: initial.inReplyTo ?? null,
      references: initial.references ?? null,
      replyToMessageId: initial.replyToMessageId ?? null,
      attachments: attachments.map((a) => a.reference),
    }),
    [draftId, fields, identityId, attachments, initial],
  );

  const saveDraft = useCallback(async (): Promise<number | null> => {
    if (savingRef.current) await savingRef.current;
    const p = api
      .saveDraft(currentDraft())
      .then((id) => {
        setDraftId(id);
        setDirty(false);
        setSavedAt(new Date());
        onDraftsChanged();
        return id;
      })
      .catch((e) => {
        setError(errorMessage(e));
        return null;
      });
    savingRef.current = p;
    const r = await p;
    savingRef.current = null;
    return r;
  }, [currentDraft, onDraftsChanged]);

  // Automatisches lokales Zwischenspeichern
  useEffect(() => {
    if (!dirty || sending) return;
    const t = window.setTimeout(() => void saveDraft(), 1500);
    return () => window.clearTimeout(t);
  }, [dirty, fields, identityId, attachments, sending, saveDraft]);

  const update = (patch: Partial<Fields>) => {
    setFields((f) => ({ ...f, ...patch }));
    setDirty(true);
    setError(null);
  };

  /** Wechselt Konto/Identität und tauscht die Signatur im Text aus. */
  const applyIdentity = (accountId: number, ident: Identity | null, markDirty = true) => {
    const block = sigBlock(ident?.signature ?? "");
    const old = sigRef.current;
    sigRef.current = block;
    setIdentityId(ident?.id ?? null);
    setFields((f) => ({ ...f, accountId, body: swapSignature(f.body, old, block) }));
    if (markDirty) setDirty(true);
  };

  const addAttachments = async () => {
    try {
      const picked = await api.pickAttachments();
      if (picked.length) {
        setAttachments((a) => [...a, ...picked.filter((p) => !a.some((x) => x.reference === p.reference))]);
        setDirty(true);
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  };

  const send = async () => {
    if (sending) return;
    const hasRecipient = [fields.to, fields.cc, fields.bcc].some((f) => f.trim().length > 0);
    if (!hasRecipient) {
      setError("Bitte geben Sie mindestens einen Empfänger an.");
      toRef.current?.focus();
      return;
    }
    const total = attachments.reduce((s, a) => s + a.size, 0);
    if (total > 25 * 1024 * 1024) {
      setError("Die Anhänge sind zusammen größer als 25 MB.");
      return;
    }
    if (!fields.subject.trim()) {
      const ok = await ask("Diese Nachricht hat keinen Betreff. Trotzdem senden?", {
        title: "Ohne Betreff senden",
        kind: "warning",
        okLabel: "Senden",
        cancelLabel: "Abbrechen",
      });
      if (!ok) return;
    }
    setSending(true);
    setError(null);
    // Erst lokal speichern: Wird das Senden rückgängig gemacht oder schlägt es fehl, bleibt der Entwurf erhalten.
    if (savingRef.current) await savingRef.current;
    try {
      const id = await api.saveDraft(currentDraft());
      onDraftsChanged();
      onQueueSend({ ...currentDraft(), id });
      onClose("sent");
    } catch (e) {
      setError(errorMessage(e));
      setSending(false);
    }
  };

  const close = async () => {
    const hasContent = Boolean(fields.to || fields.cc || fields.bcc || fields.subject || fields.body.trim() || attachments.length);
    if (dirty && hasContent) {
      await saveDraft();
    }
    if (hasContent && (dirty || draftId)) onToast("Entwurf lokal gespeichert.");
    onClose("closed");
  };

  const discard = async () => {
    const ok = await ask("Diesen Entwurf verwerfen?", {
      title: "Entwurf verwerfen",
      kind: "warning",
      okLabel: "Verwerfen",
      cancelLabel: "Abbrechen",
    });
    if (!ok) return;
    if (savingRef.current) await savingRef.current;
    if (draftId != null) {
      try {
        await api.deleteDraft(draftId);
        onDraftsChanged();
      } catch (e) {
        onToast(errorMessage(e), "error");
      }
    }
    onClose("discarded");
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.ctrlKey && e.key === "Enter") {
      e.preventDefault();
      void send();
    } else if (e.ctrlKey && (e.key === "s" || e.key === "S")) {
      e.preventDefault();
      void saveDraft();
    } else if (e.key === "Escape") {
      e.preventDefault();
      void close();
    }
    e.stopPropagation();
  };

  const showFrom = accounts.length > 1 || identities.length > 0;
  const primaryIdentity = (accountId: number) => {
    const email = accounts.find((a) => a.id === accountId)?.email.toLowerCase();
    return identities.find((i) => i.accountId === accountId && i.email.toLowerCase() === email) ?? null;
  };
  const fromValue = `${fields.accountId}:${identityId ?? primaryIdentity(fields.accountId)?.id ?? ""}`;
  const pickFrom = (value: string) => {
    const [acc, ident] = value.split(":");
    const accountId = Number(acc);
    const chosen = ident ? identities.find((i) => i.id === Number(ident)) ?? null : null;
    applyIdentity(accountId, chosen);
  };

  return (
    <div className="sheet-backdrop" onKeyDown={onKeyDown}>
      <div className="composer glass-float" role="dialog" aria-label="Neue Nachricht" aria-modal>
        <header className="composer-head">
          <button className="primary-btn" onClick={send} disabled={sending} title="Senden (Strg+Eingabe)">
            {sending ? <LoaderCircle size={16} className="spin" /> : <Send size={16} />}
            Senden
          </button>
          <button className="icon-btn" onClick={addAttachments} title="Datei anhängen" disabled={sending}>
            <Paperclip size={17} />
          </button>
          <div className="composer-status muted">
            {savedAt ? `Lokal gespeichert ${savedAt.toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit" })}` : ""}
          </div>
          <button className="icon-btn" onClick={discard} title="Entwurf verwerfen" disabled={sending}>
            <Trash2 size={17} />
          </button>
          <button className="icon-btn" onClick={close} title="Schließen (Esc)" disabled={sending}>
            <X size={18} />
          </button>
        </header>

        {error && <div className="inline-error" role="alert">{error}</div>}

        <div className="composer-fields">
          {showFrom && (
            <label className="field-row">
              <span>Von</span>
              <select value={fromValue} onChange={(e) => pickFrom(e.target.value)}>
                {accounts.map((a) => {
                  const own = identities.filter((i) => i.accountId === a.id);
                  // Gibt es eine Identität mit der Hauptadresse, ersetzt sie den einfachen Eintrag (sie trägt die Signatur).
                  const primaryAsIdentity = own.some((i) => i.email.toLowerCase() === a.email.toLowerCase());
                  return (
                    <optgroup key={a.id} label={a.email}>
                      {!primaryAsIdentity && (
                        <option value={`${a.id}:`}>
                          {a.displayName} &lt;{a.email}&gt;
                        </option>
                      )}
                      {own.map((i) => (
                        <option key={i.id} value={`${a.id}:${i.id}`}>
                          {i.name} &lt;{i.email}&gt;
                        </option>
                      ))}
                    </optgroup>
                  );
                })}
              </select>
            </label>
          )}
          <label className="field-row">
            <span>An</span>
            <input
              ref={toRef}
              value={fields.to}
              onChange={(e) => update({ to: e.target.value })}
              placeholder="name@example.com; weitere@example.com"
              spellCheck={false}
            />
            {!showCc && (
              <button className="link-btn" onClick={() => setShowCc(true)} type="button">
                Cc/Bcc
              </button>
            )}
          </label>
          {showCc && (
            <>
              <label className="field-row">
                <span>Cc</span>
                <input value={fields.cc} onChange={(e) => update({ cc: e.target.value })} spellCheck={false} />
              </label>
              <label className="field-row">
                <span>Bcc</span>
                <input value={fields.bcc} onChange={(e) => update({ bcc: e.target.value })} spellCheck={false} />
              </label>
            </>
          )}
          <label className="field-row">
            <span>Betreff</span>
            <input value={fields.subject} onChange={(e) => update({ subject: e.target.value })} />
          </label>
        </div>

        {attachments.length > 0 && (
          <div className="composer-attachments">
            {attachments.map((a) => (
              <span key={a.reference} className="attachment-chip static">
                <Paperclip size={13} />
                <span className="att-name">{a.name}</span>
                <span className="att-size muted">{formatSize(a.size)}</span>
                <button
                  className="chip-remove"
                  aria-label={`${a.name} entfernen`}
                  onClick={() => {
                    setAttachments((l) => l.filter((x) => x.reference !== a.reference));
                    setDirty(true);
                  }}
                >
                  <X size={12} />
                </button>
              </span>
            ))}
          </div>
        )}

        <textarea
          ref={bodyRef}
          className="composer-body"
          value={fields.body}
          onChange={(e) => update({ body: e.target.value })}
          placeholder="Nachricht schreiben…"
        />
        <footer className="composer-foot muted">Nur-Text-Nachricht · Strg+Eingabe zum Senden · Esc schließt und speichert lokal</footer>
      </div>
    </div>
  );
}
