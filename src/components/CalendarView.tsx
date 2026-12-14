// Kalender (Exchange über EWS oder CalDAV). Termine werden bei jedem Anzeigen live vom Server
// geholt; es gibt keinen Offline-Zwischenspeicher. IMAP-Konten verbinden ihren Kalender per CalDAV.
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { ask } from "@tauri-apps/plugin-dialog";
import {
  CalendarDays,
  ChevronLeft,
  ChevronRight,
  Clock,
  LoaderCircle,
  MapPin,
  Pencil,
  Plus,
  Repeat,
  RefreshCw,
  Trash2,
  User,
  Users,
  X,
} from "lucide-react";
import { api, errorMessage } from "../api";
import type { Account, CalendarEvent, CalendarEventDetail, CalendarInfo, EventInput, FreeBusy } from "../types";
import { ComingSoon } from "./ComingSoon";
import { DavConnect } from "./DavConnect";

type CalView = "day" | "workweek" | "week" | "month";

const VIEW_LABELS: Record<CalView, string> = { day: "Tag", workweek: "Arbeitswoche", week: "Woche", month: "Monat" };
const HOUR_PX = 44;
const DAY_MS = 86_400_000;

const FREE_BUSY_LABELS: Record<string, string> = {
  Free: "Frei",
  Tentative: "Mit Vorbehalt",
  Busy: "Gebucht",
  OOF: "Abwesend",
  WorkingElsewhere: "An anderem Ort tätig",
};

const RESPONSE_LABELS: Record<string, string> = {
  Organizer: "Sie sind Organisator",
  Accept: "Zugesagt",
  Tentative: "Mit Vorbehalt zugesagt",
  Decline: "Abgesagt",
  NoResponseReceived: "Noch nicht beantwortet",
  Unknown: "Noch nicht beantwortet",
};

const REMINDERS: [number | null, string][] = [
  [null, "Keine"],
  [0, "Zum Beginn"],
  [5, "5 Minuten vorher"],
  [15, "15 Minuten vorher"],
  [30, "30 Minuten vorher"],
  [60, "1 Stunde vorher"],
  [120, "2 Stunden vorher"],
  [1440, "1 Tag vorher"],
  [10080, "1 Woche vorher"],
];

// ---------------------------------------------------------------- Datumshilfen
const startOfDay = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
const addDays = (d: Date, n: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);
const startOfWeek = (d: Date) => addDays(startOfDay(d), -((d.getDay() + 6) % 7)); // Montag
const sameDay = (a: Date, b: Date) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
const toSec = (d: Date) => Math.floor(d.getTime() / 1000);
const fromSec = (s: number) => new Date(s * 1000);
const pad = (n: number) => String(n).padStart(2, "0");
const dateInput = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const timeInput = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`;
function parseLocal(date: string, time: string): Date | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  const t = /^(\d{2}):(\d{2})$/.exec(time || "00:00");
  if (!m || !t) return null;
  return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), Number(t[1]), Number(t[2]));
}
const fmtTime = (d: Date) => d.toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit" });
const fmtDay = (d: Date) => d.toLocaleDateString("de-DE", { weekday: "long", day: "numeric", month: "long", year: "numeric" });

function range(view: CalView, anchor: Date): [Date, Date] {
  switch (view) {
    case "day":
      return [startOfDay(anchor), addDays(startOfDay(anchor), 1)];
    case "workweek":
      return [startOfWeek(anchor), addDays(startOfWeek(anchor), 5)];
    case "week":
      return [startOfWeek(anchor), addDays(startOfWeek(anchor), 7)];
    case "month": {
      const first = new Date(anchor.getFullYear(), anchor.getMonth(), 1);
      const start = startOfWeek(first);
      return [start, addDays(start, 42)];
    }
  }
}

function title(view: CalView, anchor: Date): string {
  if (view === "day") return fmtDay(anchor);
  if (view === "month") return anchor.toLocaleDateString("de-DE", { month: "long", year: "numeric" });
  const [s, e] = range(view, anchor);
  const last = addDays(e, -1);
  const sameMonth = s.getMonth() === last.getMonth();
  return `${s.toLocaleDateString("de-DE", { day: "numeric", ...(sameMonth ? {} : { month: "long" }) })}. – ${last.toLocaleDateString("de-DE", { day: "numeric", month: "long", year: "numeric" })}`;
}

/** Ganztägige Termine: belegte Tage von Beginn bis (Ende − 1 s). */
function coversDay(e: CalendarEvent, day: Date): boolean {
  const s = fromSec(e.start);
  const end = fromSec(e.end - 1);
  return startOfDay(s) <= day && day <= startOfDay(end);
}

interface Placed {
  ev: CalendarEvent;
  top: number;
  height: number;
  col: number;
  cols: number;
}

/** Überlappende Termine eines Tages nebeneinander anordnen. */
function placeDay(events: CalendarEvent[], day: Date): Placed[] {
  const d0 = day.getTime() / 1000;
  const d1 = d0 + 86_400;
  const items = events
    .filter((e) => !e.allDay && e.end > d0 && e.start < d1)
    .map((ev) => ({ ev, s: Math.max(ev.start, d0), e: Math.min(Math.max(ev.end, ev.start + 900), d1) }))
    .sort((a, b) => a.s - b.s || b.e - a.e);
  const out: Placed[] = [];
  let cluster: { item: (typeof items)[number]; col: number }[] = [];
  let clusterEnd = -1;
  const flush = () => {
    const cols = Math.max(1, ...cluster.map((c) => c.col + 1));
    for (const c of cluster) {
      out.push({
        ev: c.item.ev,
        top: ((c.item.s - d0) / 3600) * HOUR_PX,
        height: Math.max(18, ((c.item.e - c.item.s) / 3600) * HOUR_PX - 2),
        col: c.col,
        cols,
      });
    }
    cluster = [];
  };
  for (const it of items) {
    if (it.s >= clusterEnd && cluster.length) flush();
    const colEnds: number[] = [];
    for (const c of cluster) colEnds[c.col] = Math.max(colEnds[c.col] ?? 0, c.item.e);
    let col = colEnds.findIndex((end) => end <= it.s);
    if (col < 0) col = colEnds.length;
    cluster.push({ item: it, col });
    clusterEnd = Math.max(clusterEnd, it.e);
  }
  if (cluster.length) flush();
  return out;
}

/** Kalenderfarbe als CSS-Variable (nur geprüfte #rrggbb-Werte vom Rust-Kern). */
const evStyle = (e: CalendarEvent): CSSProperties =>
  e.color && /^#[0-9a-f]{6}$/.test(e.color) ? ({ ["--ev" as string]: e.color } as CSSProperties) : {};

function eventClass(e: CalendarEvent): string {
  const c = ["cal-event"];
  if (e.isCancelled) c.push("cancelled");
  if (e.freeBusy === "Free") c.push("free");
  if (e.freeBusy === "Tentative" || e.myResponse === "Tentative" || e.myResponse === "NoResponseReceived") c.push("tentative");
  if (e.freeBusy === "OOF") c.push("oof");
  return c.join(" ");
}

interface Props {
  accounts: Account[];
  onToast: (text: string, kind?: "info" | "error") => void;
  onAddAccount: () => void;
  onAccountsChanged: () => void;
}

export function CalendarView({ accounts, onToast, onAddAccount, onAccountsChanged }: Props) {
  const withCalendar = accounts.filter((a) => a.hasCalendar);
  const [accountId, setAccountId] = useState<number | null>(() => withCalendar[0]?.id ?? accounts[0]?.id ?? null);
  const account = accounts.find((a) => a.id === accountId) ?? null;
  const [view, setView] = useState<CalView>(() => (localStorage.getItem("calendar.view") as CalView) || "workweek");
  const [anchor, setAnchor] = useState(() => startOfDay(new Date()));
  const [events, setEvents] = useState<CalendarEvent[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [editor, setEditor] = useState<{ id: string | null; initial: EditorState; isMeeting: boolean } | null>(null);
  const [reload, setReload] = useState(0);
  const req = useRef(0);

  useEffect(() => localStorage.setItem("calendar.view", view), [view]);
  useEffect(() => {
    if (accountId == null || !accounts.some((a) => a.id === accountId)) setAccountId(withCalendar[0]?.id ?? accounts[0]?.id ?? null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [accounts]);

  const [rStart, rEnd] = useMemo(() => range(view, anchor), [view, anchor]);
  const days = useMemo(() => {
    const n = Math.round((rEnd.getTime() - rStart.getTime()) / DAY_MS);
    return Array.from({ length: n }, (_, i) => addDays(rStart, i));
  }, [rStart, rEnd]);

  const [calendars, setCalendars] = useState<CalendarInfo[]>([]);
  useEffect(() => {
    setCalendars([]);
    if (!account?.hasCalendar) return;
    let alive = true;
    api.listCalendars(account.id).then((c) => alive && setCalendars(c)).catch(() => undefined);
    return () => { alive = false; };
  }, [account?.id, account?.hasCalendar, reload]);

  const load = useCallback(async () => {
    if (!account || !account.hasCalendar) return;
    const id = ++req.current;
    setLoading(true);
    setError(null);
    try {
      const list = await api.listCalendarEvents(account.id, toSec(rStart), toSec(rEnd));
      if (id === req.current) setEvents(list);
    } catch (e) {
      if (id === req.current) {
        setEvents([]);
        setError(errorMessage(e));
      }
    } finally {
      if (id === req.current) setLoading(false);
    }
  }, [account, rStart, rEnd]);

  useEffect(() => {
    void load();
  }, [load, reload]);

  const step = (dir: number) => {
    if (view === "month") setAnchor(new Date(anchor.getFullYear(), anchor.getMonth() + dir, 1));
    else setAnchor(addDays(anchor, dir * (view === "day" ? 1 : 7)));
  };

  const newEvent = (start?: Date, allDay = false) => {
    const s = start ?? (() => {
      const now = new Date();
      const d = sameDay(anchor, now) || view !== "day" ? now : anchor;
      const r = new Date(d.getFullYear(), d.getMonth(), d.getDate(), Math.min(22, now.getHours() + 1), 0);
      return r;
    })();
    const e = allDay ? s : new Date(s.getTime() + 30 * 60_000);
    setEditor({
      id: null,
      isMeeting: false,
      initial: {
        subject: "",
        location: "",
        allDay,
        startDate: dateInput(s),
        startTime: timeInput(s),
        endDate: dateInput(e),
        endTime: timeInput(e),
        attendees: "",
        reminder: 15,
        freeBusy: allDay ? "Free" : "Busy",
        body: "",
        calendarId: calendars.find((c) => !c.readOnly)?.id ?? null,
        version: null,
      },
    });
  };

  if (!account) {
    return (
      <ComingSoon icon={<CalendarDays size={28} />} title="Kein Konto eingerichtet">
        <p>Fügen Sie ein Exchange-Konto hinzu, um Ihren Kalender zu sehen.</p>
        <button className="primary-btn" onClick={onAddAccount}>Konto hinzufügen</button>
      </ComingSoon>
    );
  }

  const header = (
    <header className="commandbar cal-bar">
      <button className="cmd-new" onClick={() => newEvent()} disabled={!account.hasCalendar || !calendars.some((c) => !c.readOnly)} title="Neuer Termin">
        <Plus size={16} /> Neuer Termin
      </button>
      <div className="toolbar-sep" />
      <button className="ghost-btn" onClick={() => setAnchor(startOfDay(new Date()))}>Heute</button>
      <button className="icon-btn" onClick={() => step(-1)} aria-label="Zurück"><ChevronLeft size={17} /></button>
      <button className="icon-btn" onClick={() => step(1)} aria-label="Weiter"><ChevronRight size={17} /></button>
      <h2 className="cal-title">{title(view, anchor)}</h2>
      {loading && <LoaderCircle size={15} className="spin muted" />}
      <div className="commandbar-spacer" />
      <div className="segmented" role="radiogroup" aria-label="Ansicht">
        {(Object.keys(VIEW_LABELS) as CalView[]).map((v) => (
          <button key={v} className={view === v ? "on" : ""} onClick={() => setView(v)}>{VIEW_LABELS[v]}</button>
        ))}
      </div>
      <button className="icon-btn" onClick={() => setReload((n) => n + 1)} title="Aktualisieren" disabled={!account.hasCalendar}>
        <RefreshCw size={15} className={loading ? "spin" : ""} />
      </button>
      {accounts.length > 1 && (
        <select className="cal-account" value={account.id} onChange={(e) => { setAccountId(Number(e.target.value)); setSelected(null); }} aria-label="Konto">
          {accounts.map((a) => (
            <option key={a.id} value={a.id}>{a.email}{a.hasCalendar ? "" : " (nicht verbunden)"}</option>
          ))}
        </select>
      )}
    </header>
  );

  if (!account.hasCalendar) {
    return (
      <div className="module">
        {header}
        <DavConnect account={account} icon={<CalendarDays size={28} />} onConnected={onAccountsChanged} />
      </div>
    );
  }

  const disconnect = async () => {
    const ok = await ask(
      `Kalender und Kontakte von ${account.email} trennen? Auf dem Server wird nichts gelöscht; Sie können sie später wieder verbinden.`,
      { title: "Verbindung trennen", kind: "warning", okLabel: "Trennen", cancelLabel: "Abbrechen" },
    );
    if (!ok) return;
    try {
      await api.disconnectDav(account.id);
      setSelected(null);
      onAccountsChanged();
    } catch (e) {
      onToast(errorMessage(e), "error");
    }
  };

  return (
    <div className="module">
      {header}
      {error && (
        <div className="banner error" role="alert">
          <span>{error}</span>
          <button className="link-btn" onClick={() => setReload((n) => n + 1)}>Erneut versuchen</button>
        </div>
      )}
      {account.kind !== "ews" && (
        <div className="cal-legend">
          {calendars.map((c) => (
            <span key={c.id} className="cal-legend-item" style={c.color ? ({ ["--ev" as string]: c.color } as CSSProperties) : undefined}>
              <span className="cal-legend-dot" /> {c.name}{c.readOnly ? " (nur lesen)" : ""}
            </span>
          ))}
          <span className="commandbar-spacer" />
          <button className="link-btn small" onClick={disconnect}>Verbindung trennen</button>
        </div>
      )}
      <div className="cal-body">
        {view === "month" ? (
          <MonthGrid days={days} month={anchor.getMonth()} events={events} selected={selected} onSelect={setSelected}
            onNew={(d) => newEvent(new Date(d.getFullYear(), d.getMonth(), d.getDate(), 9, 0))}
            onDay={(d) => { setAnchor(d); setView("day"); }} />
        ) : (
          <TimeGrid days={days} events={events} selected={selected} onSelect={setSelected} onNew={newEvent} />
        )}
        {selected && (
          <EventDetail
            key={selected}
            accountId={account.id}
            eventId={selected}
            onClose={() => setSelected(null)}
            onChanged={() => setReload((n) => n + 1)}
            onDeleted={() => { setSelected(null); setReload((n) => n + 1); }}
            onEdit={(d) => setEditor({
              id: d.id,
              isMeeting: d.isMeeting,
              initial: {
                subject: d.subject,
                location: d.location,
                allDay: d.allDay,
                startDate: dateInput(fromSec(d.start)),
                startTime: timeInput(fromSec(d.start)),
                endDate: dateInput(d.allDay ? fromSec(d.end - 1) : fromSec(d.end)),
                endTime: timeInput(fromSec(d.end)),
                attendees: d.required.map((a) => a.address).filter(Boolean).join("; "),
                reminder: d.reminderSet ? d.reminderMinutes : null,
                freeBusy: d.freeBusy,
                body: d.body,
                calendarId: d.calendarId,
                version: d.version,
              },
            })}
            onToast={onToast}
          />
        )}
      </div>
      {editor && (
        <EventEditor
          accountId={account.id}
          eventId={editor.id}
          initial={editor.initial}
          wasMeeting={editor.isMeeting}
          canInvite={account.kind === "ews"}
          calendars={calendars.filter((c) => !c.readOnly)}
          onClose={() => setEditor(null)}
          onSaved={(id) => {
            setEditor(null);
            setSelected(id);
            setReload((n) => n + 1);
            onToast(editor.id ? "Termin gespeichert." : "Termin angelegt.");
          }}
        />
      )}
    </div>
  );
}

// ---------------------------------------------------------------- Tages-/Wochenraster
function TimeGrid({ days, events, selected, onSelect, onNew }: {
  days: Date[];
  events: CalendarEvent[];
  selected: string | null;
  onSelect: (id: string) => void;
  onNew: (start: Date, allDay?: boolean) => void;
}) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const t = window.setInterval(() => setNow(new Date()), 60_000);
    return () => window.clearInterval(t);
  }, []);
  useLayoutEffect(() => {
    if (scrollRef.current) scrollRef.current.scrollTop = 7 * HOUR_PX;
  }, []);
  const allDay = events.filter((e) => e.allDay || e.end - e.start >= 86_400);
  const cols = { gridTemplateColumns: `56px repeat(${days.length}, minmax(0, 1fr))` };

  return (
    <div className="cal-grid-wrap">
      <div className="cal-head" style={cols}>
        <div />
        {days.map((d) => (
          <div key={d.getTime()} className={`cal-dayhead ${sameDay(d, now) ? "today" : ""}`}>
            <span className="cal-wd">{d.toLocaleDateString("de-DE", { weekday: "short" })}</span>
            <span className="cal-dn">{d.getDate()}</span>
          </div>
        ))}
      </div>
      <div className="cal-allday" style={cols}>
        <div className="cal-allday-label">Ganztägig</div>
        {days.map((d) => (
          <div key={d.getTime()} className="cal-allday-cell" onDoubleClick={() => onNew(d, true)}>
            {allDay.filter((e) => coversDay(e, d)).map((e) => (
              <button key={e.id} className={`${eventClass(e)} chip ${selected === e.id ? "sel" : ""}`} style={evStyle(e)} onClick={() => onSelect(e.id)} title={e.subject}>
                {e.subject || "(Ohne Titel)"}
              </button>
            ))}
          </div>
        ))}
      </div>
      <div className="cal-scroll" ref={scrollRef}>
        <div className="cal-grid" style={{ ...cols, height: 24 * HOUR_PX }}>
          <div className="cal-hours">
            {Array.from({ length: 24 }, (_, h) => (
              <div key={h} className="cal-hour-label" style={{ top: h * HOUR_PX }}>{h > 0 ? `${pad(h)}:00` : ""}</div>
            ))}
          </div>
          {days.map((d) => (
            <div
              key={d.getTime()}
              className={`cal-col ${d.getDay() === 0 || d.getDay() === 6 ? "weekend" : ""}`}
              onDoubleClick={(ev) => {
                const rect = (ev.currentTarget as HTMLElement).getBoundingClientRect();
                const minutes = Math.floor(((ev.clientY - rect.top) / HOUR_PX) * 2) * 30;
                onNew(new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, minutes));
              }}
            >
              {Array.from({ length: 24 }, (_, h) => <div key={h} className="cal-slot" style={{ top: h * HOUR_PX }} />)}
              {placeDay(events.filter((e) => !(e.allDay || e.end - e.start >= 86_400)), d).map((p) => (
                <button
                  key={p.ev.id}
                  className={`${eventClass(p.ev)} ${selected === p.ev.id ? "sel" : ""}`}
                  style={{ ...evStyle(p.ev), top: p.top, height: p.height, left: `calc(${(p.col / p.cols) * 100}% + 2px)`, width: `calc(${100 / p.cols}% - 4px)` }}
                  onClick={(ev) => { ev.stopPropagation(); onSelect(p.ev.id); }}
                  onDoubleClick={(ev) => ev.stopPropagation()}
                  title={`${p.ev.subject}\n${fmtTime(fromSec(p.ev.start))}–${fmtTime(fromSec(p.ev.end))}${p.ev.location ? `\n${p.ev.location}` : ""}`}
                >
                  <span className="cal-ev-title">{p.ev.isRecurring && <Repeat size={11} />} {p.ev.subject || "(Ohne Titel)"}</span>
                  {p.height > 34 && <span className="cal-ev-meta">{fmtTime(fromSec(p.ev.start))}{p.ev.location ? ` · ${p.ev.location}` : ""}</span>}
                </button>
              ))}
              {sameDay(d, now) && (
                <div className="cal-now" style={{ top: ((now.getHours() * 60 + now.getMinutes()) / 60) * HOUR_PX }} />
              )}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- Monat
function MonthGrid({ days, month, events, selected, onSelect, onNew, onDay }: {
  days: Date[];
  month: number;
  events: CalendarEvent[];
  selected: string | null;
  onSelect: (id: string) => void;
  onNew: (d: Date) => void;
  onDay: (d: Date) => void;
}) {
  const today = new Date();
  return (
    <div className="cal-month">
      {days.slice(0, 7).map((d) => (
        <div key={`h${d.getDay()}`} className="cal-month-wd">{d.toLocaleDateString("de-DE", { weekday: "short" })}</div>
      ))}
      {days.map((d) => {
        const list = events
          .filter((e) => (e.allDay || e.end - e.start >= 86_400 ? coversDay(e, d) : sameDay(fromSec(e.start), d)))
          .sort((a, b) => Number(b.allDay) - Number(a.allDay) || a.start - b.start);
        return (
          <div key={d.getTime()} className={`cal-month-cell ${d.getMonth() !== month ? "other" : ""} ${sameDay(d, today) ? "today" : ""}`} onDoubleClick={() => onNew(d)}>
            <button className="cal-month-dn" onClick={() => onDay(d)}>{d.getDate()}</button>
            {list.slice(0, 3).map((e) => (
              <button key={e.id} className={`${eventClass(e)} chip ${selected === e.id ? "sel" : ""}`} style={evStyle(e)} onClick={() => onSelect(e.id)} title={e.subject}>
                {!e.allDay && <span className="cal-chip-time">{fmtTime(fromSec(e.start))}</span>} {e.subject || "(Ohne Titel)"}
              </button>
            ))}
            {list.length > 3 && <button className="cal-more" onClick={() => onDay(d)}>+{list.length - 3} weitere</button>}
          </div>
        );
      })}
    </div>
  );
}

// ---------------------------------------------------------------- Detail
function EventDetail({ accountId, eventId, onClose, onChanged, onDeleted, onEdit, onToast }: {
  accountId: number;
  eventId: string;
  onClose: () => void;
  onChanged: () => void;
  onDeleted: () => void;
  onEdit: (d: CalendarEventDetail) => void;
  onToast: (text: string, kind?: "info" | "error") => void;
}) {
  const [d, setD] = useState<CalendarEventDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    api.getCalendarEvent(accountId, eventId)
      .then((x) => alive && setD(x))
      .catch((e) => alive && setError(errorMessage(e)));
    return () => { alive = false; };
  }, [accountId, eventId]);

  const respond = async (r: "accept" | "tentative" | "decline") => {
    setBusy(true);
    try {
      await api.respondCalendarEvent(accountId, eventId, r);
      onToast(r === "decline" ? "Absage gesendet." : r === "tentative" ? "Vorbehaltliche Zusage gesendet." : "Zusage gesendet.");
      if (r === "decline") onDeleted(); else onChanged();
      if (r !== "decline") setD(await api.getCalendarEvent(accountId, eventId));
    } catch (e) {
      onToast(errorMessage(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!d) return;
    const notify = d.canInvite && d.isMeeting && d.isOrganizer && d.required.length + d.optional.length > 0;
    const ok = await ask(
      notify
        ? `„${d.subject}“ löschen? Die Teilnehmer erhalten eine Absage.`
        : d.deleteSeries
          ? `„${d.subject}“ ist ein Serientermin. Gelöscht wird die ganze Serie, nicht nur dieses Vorkommen. Fortfahren?`
          : d.canInvite
            ? `„${d.subject}“ löschen? Der Termin wird in „Gelöschte Elemente“ verschoben.`
            : `„${d.subject}“ endgültig löschen?`,
      { title: "Termin löschen", kind: "warning", okLabel: "Löschen", cancelLabel: "Abbrechen" },
    );
    if (!ok) return;
    setBusy(true);
    try {
      await api.deleteCalendarEvent(accountId, eventId, notify);
      onToast("Termin gelöscht.");
      onDeleted();
    } catch (e) {
      onToast(errorMessage(e), "error");
      setBusy(false);
    }
  };

  const s = d ? fromSec(d.start) : null;
  const e = d ? fromSec(d.allDay ? d.end - 1 : d.end) : null;
  const when = d && s && e
    ? d.allDay
      ? sameDay(s, e) ? `${fmtDay(s)}, ganztägig` : `${fmtDay(s)} – ${fmtDay(e)}`
      : sameDay(s, e) ? `${fmtDay(s)}, ${fmtTime(s)}–${fmtTime(e)}` : `${fmtDay(s)} ${fmtTime(s)} – ${fmtDay(e)} ${fmtTime(e)}`
    : "";
  const canEdit = d != null && d.canEdit;
  const canRespond = d != null && d.canRespond;

  return (
    <aside className="cal-detail">
      <div className="cal-detail-head">
        <span className="muted small">Termin</span>
        <div className="commandbar-spacer" />
        {canEdit && (
          <button className="icon-btn" onClick={() => d && onEdit(d)} title="Bearbeiten" disabled={busy}><Pencil size={15} /></button>
        )}
        {d && <button className="icon-btn" onClick={remove} title="Löschen" disabled={busy}><Trash2 size={15} /></button>}
        <button className="icon-btn" onClick={onClose} aria-label="Schließen"><X size={16} /></button>
      </div>
      {error && <div className="inline-error" role="alert">{error}</div>}
      {!d && !error && <div className="cal-detail-loading"><LoaderCircle className="spin" /></div>}
      {d && (
        <div className="cal-detail-body">
          <h3>{d.isCancelled && <span className="cal-cancel-tag">Abgesagt</span>} {d.subject || "(Ohne Titel)"}</h3>
          <div className="cal-line"><Clock size={14} /> <span>{when}</span></div>
          {d.isRecurring && (
            <div className="cal-line"><Repeat size={14} /> <span>{d.canInvite ? "Teil einer Serie – Änderungen betreffen nur diesen Termin." : "Teil einer Serie – Serien können in Glasmail noch nicht bearbeitet werden."}</span></div>
          )}
          {!d.canInvite && d.calendarName && <div className="cal-line muted small"><span className="cal-dot" style={evStyle(d)} /> {d.calendarName}</div>}
          {d.location && <div className="cal-line"><MapPin size={14} /> <span>{d.location}</span></div>}
          {d.isMeeting && <div className="cal-line"><User size={14} /> <span>Organisator: {d.organizer || "unbekannt"}</span></div>}
          {d.isMeeting && <div className="cal-line muted"><span className="cal-dot" /> {RESPONSE_LABELS[d.myResponse] ?? d.myResponse}</div>}
          <div className="cal-line muted small">Anzeigen als: {FREE_BUSY_LABELS[d.freeBusy] ?? d.freeBusy}{d.reminderSet ? ` · Erinnerung ${d.reminderMinutes} Min. vorher` : ""}</div>

          {canRespond && (
            <div className="cal-respond">
              <button className="primary-btn" onClick={() => respond("accept")} disabled={busy}>Zusagen</button>
              <button className="ghost-btn" onClick={() => respond("tentative")} disabled={busy}>Mit Vorbehalt</button>
              <button className="ghost-btn danger" onClick={() => respond("decline")} disabled={busy}>Absagen</button>
            </div>
          )}

          {d.required.length + d.optional.length > 0 && (
            <div className="cal-attendees">
              <div className="cal-line"><Users size={14} /> <span>Teilnehmer</span></div>
              <ul>
                {d.required.map((a, i) => <li key={`r${i}`}>{a.name || a.address}{a.name && a.address ? <span className="muted"> · {a.address}</span> : null}</li>)}
                {d.optional.map((a, i) => <li key={`o${i}`}>{a.name || a.address} <span className="muted">(optional)</span></li>)}
              </ul>
            </div>
          )}
          {d.body.trim() && <pre className="cal-notes">{d.body.trim()}</pre>}
        </div>
      )}
    </aside>
  );
}

// ---------------------------------------------------------------- Editor
interface EditorState {
  subject: string;
  location: string;
  allDay: boolean;
  startDate: string;
  startTime: string;
  endDate: string;
  endTime: string;
  attendees: string;
  reminder: number | null;
  freeBusy: FreeBusy;
  body: string;
  calendarId: string | null;
  version: string | null;
}

function EventEditor({ accountId, eventId, initial, wasMeeting, canInvite, calendars, onClose, onSaved }: {
  accountId: number;
  eventId: string | null;
  initial: EditorState;
  wasMeeting: boolean;
  canInvite: boolean;
  calendars: CalendarInfo[];
  onClose: () => void;
  onSaved: (id: string) => void;
}) {
  const [s, setS] = useState<EditorState>(initial);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const set = (p: Partial<EditorState>) => setS((x) => ({ ...x, ...p }));
  const attendees = canInvite ? s.attendees.split(/[;,\s]+/).map((a) => a.trim()).filter(Boolean) : [];

  const save = async () => {
    setError(null);
    const start = parseLocal(s.startDate, s.allDay ? "00:00" : s.startTime);
    let end = parseLocal(s.endDate, s.allDay ? "00:00" : s.endTime);
    if (!start || !end) return setError("Bitte geben Sie Beginn und Ende vollständig an.");
    if (s.allDay) end = addDays(end, 1);
    if (end <= start) return setError("Das Ende muss nach dem Beginn liegen.");
    const input: EventInput = {
      subject: s.subject.trim(),
      location: s.location.trim(),
      start: toSec(start),
      end: toSec(end),
      allDay: s.allDay,
      // Beschreibung nur senden, wenn geändert (sonst bliebe eine HTML-Beschreibung nicht erhalten)
      body: eventId && s.body === initial.body ? null : s.body,
      attendees,
      reminderMinutes: s.reminder,
      freeBusy: s.freeBusy,
      calendarId: eventId ? null : canInvite ? null : s.calendarId,
      version: s.version,
    };
    setBusy(true);
    try {
      onSaved(await api.saveCalendarEvent(accountId, eventId, input));
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
    }
  };

  const sends = attendees.length > 0 || wasMeeting;

  return (
    <div className="sheet-backdrop">
      <form
        className="wizard glass-float cal-editor"
        role="dialog"
        aria-modal
        aria-label={eventId ? "Termin bearbeiten" : "Neuer Termin"}
        onSubmit={(e) => { e.preventDefault(); void save(); }}
      >
        <header className="wizard-head">
          <h2>{eventId ? "Termin bearbeiten" : "Neuer Termin"}</h2>
          {!busy && <button type="button" className="icon-btn" onClick={onClose} aria-label="Schließen"><X size={18} /></button>}
        </header>
        <div className="wizard-body">
          <label className="block-label">
            <span>Titel</span>
            <input value={s.subject} onChange={(e) => set({ subject: e.target.value })} autoFocus maxLength={255} required />
          </label>
          <label className="block-label">
            <span>Ort</span>
            <input value={s.location} onChange={(e) => set({ location: e.target.value })} maxLength={255} />
          </label>
          <label className="check">
            <input type="checkbox" checked={s.allDay} onChange={(e) => set({ allDay: e.target.checked, freeBusy: e.target.checked && !eventId ? "Free" : s.freeBusy })} />
            Ganztägig
          </label>
          <div className="form-grid">
            <label>
              <span>Beginn</span>
              <div className="row2">
                <input type="date" value={s.startDate} onChange={(e) => set({ startDate: e.target.value, endDate: s.endDate < e.target.value ? e.target.value : s.endDate })} required />
                {!s.allDay && <input type="time" value={s.startTime} onChange={(e) => set({ startTime: e.target.value })} required />}
              </div>
            </label>
            <label>
              <span>Ende</span>
              <div className="row2">
                <input type="date" value={s.endDate} onChange={(e) => set({ endDate: e.target.value })} required />
                {!s.allDay && <input type="time" value={s.endTime} onChange={(e) => set({ endTime: e.target.value })} required />}
              </div>
            </label>
            <label>
              <span>Erinnerung</span>
              <select value={s.reminder ?? ""} onChange={(e) => set({ reminder: e.target.value === "" ? null : Number(e.target.value) })}>
                {REMINDERS.map(([v, l]) => <option key={l} value={v ?? ""}>{l}</option>)}
                {s.reminder != null && !REMINDERS.some(([v]) => v === s.reminder) && <option value={s.reminder}>{s.reminder} Minuten vorher</option>}
              </select>
            </label>
            <label>
              <span>Anzeigen als</span>
              <select value={s.freeBusy} onChange={(e) => set({ freeBusy: e.target.value })}>
                {Object.entries(FREE_BUSY_LABELS)
                  .filter(([v]) => canInvite || v === "Free" || v === "Busy" || v === "Tentative" || v === s.freeBusy)
                  .map(([v, l]) => <option key={v} value={v}>{l}</option>)}
              </select>
            </label>
          </div>
          {!eventId && !canInvite && calendars.length > 1 && (
            <label className="block-label">
              <span>Kalender</span>
              <select value={s.calendarId ?? ""} onChange={(e) => set({ calendarId: e.target.value })}>
                {calendars.map((c) => <option key={c.id} value={c.id}>{c.name}</option>)}
              </select>
            </label>
          )}
          {canInvite ? (
            <label className="block-label">
              <span>Teilnehmer (E-Mail-Adressen, getrennt durch Semikolon)</span>
              <input value={s.attendees} onChange={(e) => set({ attendees: e.target.value })} spellCheck={false} placeholder="kollegin@firma.de; kollege@firma.de" />
            </label>
          ) : (
            <p className="fineprint">Teilnehmer einladen ist für diesen Kalender noch nicht verfügbar (Demnächst).</p>
          )}
          <label className="block-label">
            <span>Beschreibung</span>
            <textarea value={s.body} onChange={(e) => set({ body: e.target.value })} rows={5} />
          </label>
          {sends && (
            <p className="fineprint">
              {eventId ? "Beim Speichern erhalten die Teilnehmer eine aktualisierte Besprechungsanfrage." : "Beim Speichern wird eine Besprechungsanfrage an die Teilnehmer gesendet."}
            </p>
          )}
          {error && <div className="inline-error" role="alert">{error}</div>}
          <div className="wizard-actions">
            <button type="button" className="ghost-btn" onClick={onClose} disabled={busy}>Abbrechen</button>
            <button type="submit" className="primary-btn" disabled={busy}>
              {busy && <LoaderCircle size={15} className="spin" />} {sends ? "Speichern und senden" : "Speichern"}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
}
