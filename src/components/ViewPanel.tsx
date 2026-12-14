import { ReactNode } from "react";
import {
  ALL_COLUMNS,
  ColumnId,
  DEFAULT_DESCENDING,
  FILTER_LABELS,
  FolderView,
  LayoutSettings,
  ListFilter,
  PRESETS,
  QUICK_ACTIONS,
  QuickAction,
  SORT_LABELS,
  SortKey,
  activePreset,
} from "../view";

interface Props {
  layout: LayoutSettings;
  view: FolderView;
  folderLabel: string | null;
  hasOverride: boolean;
  onLayout: (patch: Partial<LayoutSettings>) => void;
  onView: (patch: Partial<FolderView>) => void;
  onApplyToAll: () => void;
  onResetFolder: () => void;
  onResetAll: () => void;
}

function Seg<T extends string | number>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: [T, string][];
  onChange: (v: T) => void;
  label: string;
}) {
  return (
    <div className="seg" role="radiogroup" aria-label={label}>
      {options.map(([v, text]) => (
        <button key={String(v)} role="radio" aria-checked={value === v} className={value === v ? "on" : ""} onClick={() => onChange(v)}>
          {text}
        </button>
      ))}
    </div>
  );
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="vp-field">
      <span className="vp-label">{label}</span>
      {children}
    </div>
  );
}

function Check({ checked, onChange, children }: { checked: boolean; onChange: (v: boolean) => void; children: ReactNode }) {
  return (
    <label className="vp-check">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span>{children}</span>
    </label>
  );
}

/** Kleine Skizze der Fensteraufteilung für die Ansichtsvorlagen. */
function PresetSketch({ pane, list }: { pane: LayoutSettings["readingPane"]; list: LayoutSettings["listLayout"] }) {
  const lines = (n: number, w: number) =>
    Array.from({ length: n }).map((_, i) => <i key={i} className={list === "columns" ? "ln thin" : "ln"} style={{ width: `${w}%` }} />);
  return (
    <span className={`sketch pane-${pane}`} aria-hidden>
      <span className="sk-side" />
      <span className="sk-list">{lines(list === "columns" ? 6 : 4, 86)}</span>
      {pane !== "off" && <span className="sk-read" />}
    </span>
  );
}

export function ViewPanel(p: Props) {
  const l = p.layout;
  const preset = activePreset(l);
  const toggleColumn = (id: ColumnId, on: boolean) => {
    const order = ALL_COLUMNS.map((c) => c.id);
    const set = new Set(l.columns);
    if (on) set.add(id);
    else set.delete(id);
    p.onLayout({ columns: order.filter((c) => set.has(c)) });
  };

  return (
    <div className="view-panel">
      <div className="vp-section">
        <div className="vp-title">Ansicht ändern</div>
        <div className="presets">
          {PRESETS.map((pr) => (
            <button
              key={pr.id}
              className={`preset ${preset === pr.id ? "on" : ""}`}
              onClick={() => p.onLayout(pr.layout)}
              title={pr.hint}
            >
              <PresetSketch pane={pr.layout.readingPane} list={pr.layout.listLayout} />
              <span>{pr.name}</span>
            </button>
          ))}
        </div>
      </div>

      <div className="vp-section">
        <div className="vp-title">Layout</div>
        <Field label="Lesebereich">
          <Seg
            label="Lesebereich"
            value={l.readingPane}
            options={[
              ["right", "Rechts"],
              ["bottom", "Unten"],
              ["off", "Aus"],
            ]}
            onChange={(v) => p.onLayout({ readingPane: v })}
          />
        </Field>
        <Field label="Nachrichtenliste">
          <Seg
            label="Nachrichtenliste"
            value={l.listLayout}
            options={[
              ["compact", "Mehrzeilig"],
              ["columns", "Spalten"],
            ]}
            onChange={(v) => p.onLayout({ listLayout: v })}
          />
        </Field>
        <Field label="Dichte">
          <Seg
            label="Dichte"
            value={l.density}
            options={[
              ["roomy", "Geräumig"],
              ["medium", "Mittel"],
              ["compact", "Kompakt"],
            ]}
            onChange={(v) => p.onLayout({ density: v })}
          />
        </Field>
        <Field label="Textvorschau">
          <Seg
            label="Textvorschau"
            value={l.previewLines}
            options={[
              [0, "Aus"],
              [1, "1 Zeile"],
              [2, "2 Zeilen"],
              [3, "3 Zeilen"],
            ]}
            onChange={(v) => p.onLayout({ previewLines: v })}
          />
        </Field>
        <Field label="Textgröße">
          <Seg
            label="Textgröße"
            value={l.zoom}
            options={[
              [0.9, "90 %"],
              [1, "100 %"],
              [1.1, "110 %"],
              [1.25, "125 %"],
            ]}
            onChange={(v) => p.onLayout({ zoom: v })}
          />
        </Field>
        <div className="vp-checks">
          <Check checked={l.showAvatars} onChange={(v) => p.onLayout({ showAvatars: v })}>
            Absenderbilder (Initialen) in der Liste
          </Check>
          <Check checked={l.toolbarLabels} onChange={(v) => p.onLayout({ toolbarLabels: v })}>
            Beschriftungen in der Befehlsleiste (wenn genug Platz ist)
          </Check>
          <Check checked={l.showStatusbar} onChange={(v) => p.onLayout({ showStatusbar: v })}>
            Statusleiste
          </Check>
        </div>
      </div>

      {l.listLayout === "columns" && (
        <div className="vp-section">
          <div className="vp-title">Spalten</div>
          <div className="vp-checks cols">
            {ALL_COLUMNS.map((c) => (
              <Check key={c.id} checked={l.columns.includes(c.id)} onChange={(v) => !c.fixed && toggleColumn(c.id, v)}>
                {c.id === "folder" ? "Ordner (bei Suchergebnissen)" : c.label}
              </Check>
            ))}
          </div>
          <button className="link-btn" onClick={() => p.onLayout({ colWidths: {} })}>
            Spaltenbreiten zurücksetzen
          </button>
        </div>
      )}

      <div className="vp-section">
        <div className="vp-title">
          Nachrichten {p.folderLabel ? <span className="muted">· {p.folderLabel}</span> : null}
        </div>
        <Field label="Sortieren nach">
          <div className="vp-inline">
            <select
              value={p.view.sort === "to" ? "from" : p.view.sort}
              onChange={(e) => {
                const k = e.target.value as SortKey;
                p.onView({ sort: k, descending: DEFAULT_DESCENDING[k] });
              }}
            >
              {(["date", "from", "subject", "size", "unread", "flagged", "attachments"] as SortKey[]).map((k) => (
                <option key={k} value={k}>
                  {k === "from" ? "Von / An" : SORT_LABELS[k]}
                </option>
              ))}
            </select>
            <Seg
              label="Reihenfolge"
              value={p.view.descending ? "desc" : "asc"}
              options={[
                ["asc", "Aufsteigend"],
                ["desc", "Absteigend"],
              ]}
              onChange={(v) => p.onView({ descending: v === "desc" })}
            />
          </div>
        </Field>
        <Field label="Filter">
          <Seg
            label="Filter"
            value={p.view.filter}
            options={(["all", "unread", "flagged", "attachments"] as ListFilter[]).map((f) => [f, FILTER_LABELS[f]])}
            onChange={(v) => p.onView({ filter: v })}
          />
        </Field>
        <div className="vp-checks">
          <Check checked={p.view.showGroups} onChange={(v) => p.onView({ showGroups: v })}>
            In Gruppen anzeigen (nach dem Sortierfeld)
          </Check>
          <Check checked={p.view.conversations} onChange={(v) => p.onView({ conversations: v })}>
            Als Unterhaltungen anzeigen
          </Check>
        </div>
        <p className="vp-hint">
          Diese Einstellungen gelten {p.hasOverride ? "nur für diesen Ordner" : "für alle Ordner ohne eigene Ansicht"}. Unterhaltungen werden aus den
          lokal geladenen Nachrichten des Ordners gebildet.
        </p>
        <div className="vp-actions">
          <button className="ghost-btn" onClick={p.onApplyToAll}>
            Auf alle Ordner anwenden
          </button>
          {p.hasOverride && (
            <button className="ghost-btn" onClick={p.onResetFolder}>
              Ordneransicht zurücksetzen
            </button>
          )}
        </div>
      </div>

      <div className="vp-section">
        <div className="vp-title">Schnellaktionen</div>
        <div className="qa-config">
          {QUICK_ACTIONS.map((a) => {
            const on = p.layout.quickActions.includes(a.id);
            const full = !on && p.layout.quickActions.length >= 4;
            const key = p.layout.actionKeys[a.id] ?? "";
            const setKey = (raw: string) => {
              const k = raw.slice(-1).toLowerCase();
              const keys: Partial<Record<QuickAction, string>> = { ...p.layout.actionKeys };
              if (!k || !/^[a-z0-9]$/.test(k)) {
                delete keys[a.id];
              } else {
                // Eine Taste gehört höchstens einer Aktion
                for (const other of Object.keys(keys) as QuickAction[]) if (keys[other] === k) delete keys[other];
                keys[a.id] = k;
              }
              p.onLayout({ actionKeys: keys });
            };
            return (
              <div key={a.id} className="qa-config-row">
                <label className={`vp-check ${full ? "disabled" : ""}`}>
                  <input
                    type="checkbox"
                    checked={on}
                    disabled={full}
                    onChange={(e) =>
                      p.onLayout({
                        quickActions: e.target.checked
                          ? QUICK_ACTIONS.map((x) => x.id).filter((id) => id === a.id || p.layout.quickActions.includes(id))
                          : p.layout.quickActions.filter((x) => x !== a.id),
                      })
                    }
                  />
                  {a.label}
                </label>
                <input
                  className="key-input"
                  value={key.toUpperCase()}
                  onChange={(e) => setKey(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Backspace" || e.key === "Delete") {
                      e.preventDefault();
                      setKey("");
                    }
                  }}
                  maxLength={2}
                  placeholder="–"
                  aria-label={`Taste für ${a.label}`}
                  title="Einzeltaste (A–Z, 0–9) ohne Strg; leer lassen für keine"
                />
              </div>
            );
          })}
        </div>
        <p className="vp-hint">
          Bis zu vier Aktionen erscheinen beim Überfahren einer Nachricht. Tasten wirken auf die ausgewählte Nachricht, wenn
          kein Eingabefeld aktiv ist.
        </p>
      </div>

      <div className="vp-footer">
        <button className="link-btn" onClick={p.onResetAll}>
          Alle Ansichtseinstellungen zurücksetzen
        </button>
      </div>
    </div>
  );
}
