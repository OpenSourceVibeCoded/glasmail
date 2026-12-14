import type { ReactNode } from "react";

/** Hinweisfläche für Funktionen, die (noch) nicht verfügbar sind. Simuliert nichts. */
export function ComingSoon({ icon, title, soon, children }: { icon: ReactNode; title: string; soon?: boolean; children?: ReactNode }) {
  return (
    <div className="coming-soon">
      <div className="coming-soon-icon">{icon}</div>
      <h2>
        {title}
        {soon && <span className="soon-badge">Demnächst</span>}
      </h2>
      <div className="coming-soon-text">{children}</div>
    </div>
  );
}
