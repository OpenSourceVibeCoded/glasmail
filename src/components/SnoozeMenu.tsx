import { useState } from "react";
import { CalendarClock, Clock, Coffee, Moon, Sun } from "lucide-react";

/** Vorschläge für „Später erinnern“ ab jetzt (lokale Zeit). */
export function snoozeChoices(now = new Date()): { label: string; until: Date; icon: typeof Clock }[] {
  const at = (days: number, h: number, m = 0) => {
    const d = new Date(now);
    d.setDate(d.getDate() + days);
    d.setHours(h, m, 0, 0);
    return d;
  };
  const out: { label: string; until: Date; icon: typeof Clock }[] = [];
  const later = new Date(now.getTime() + 3 * 3600_000);
  later.setMinutes(0, 0, 0);
  later.setHours(later.getHours() + 1);
  if (later.getDate() === now.getDate() && later.getHours() <= 21) out.push({ label: "Später heute", until: later, icon: Clock });
  if (now.getHours() < 17) out.push({ label: "Heute Abend", until: at(0, 18), icon: Moon });
  out.push({ label: "Morgen", until: at(1, 8), icon: Sun });
  const dow = now.getDay(); // 0 = So
  if (dow >= 1 && dow <= 4) out.push({ label: "Am Wochenende", until: at(6 - dow, 9), icon: Coffee });
  out.push({ label: "Nächste Woche", until: at(((8 - dow) % 7) || 7, 8), icon: CalendarClock });
  return out;
}

export function formatWhen(d: Date): string {
  return d.toLocaleString("de-DE", { weekday: "short", day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" });
}

function localInput(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** Inhalt eines Popovers: Zeitpunkt wählen. */
export function SnoozeMenu({ onPick }: { onPick: (until: Date) => void }) {
  const [custom, setCustom] = useState(() => localInput(new Date(Date.now() + 24 * 3600_000)));
  const customDate = new Date(custom);
  const valid = !Number.isNaN(customDate.getTime()) && customDate.getTime() > Date.now();
  return (
    <div className="snooze-menu">
      <div className="menu-caption">Später erinnern</div>
      {snoozeChoices().map((c) => (
        <button key={c.label} className="menu-item" onClick={() => onPick(c.until)}>
          <c.icon size={15} />
          <span className="grow">{c.label}</span>
          <span className="muted small">{formatWhen(c.until)}</span>
        </button>
      ))}
      <div className="menu-caption small">Eigener Zeitpunkt</div>
      <div className="snooze-custom">
        <input type="datetime-local" value={custom} onChange={(e) => setCustom(e.target.value)} />
        <button className="primary-btn small" disabled={!valid} onClick={() => onPick(customDate)}>
          OK
        </button>
      </div>
      <div className="menu-caption small">
        Die Nachricht wird nur in Glasmail ausgeblendet und erscheint zum gewählten Zeitpunkt wieder als ungelesen (ist
        Glasmail dann geschlossen, beim nächsten Start). Auf dem Server bleibt sie unverändert.
      </div>
    </div>
  );
}
