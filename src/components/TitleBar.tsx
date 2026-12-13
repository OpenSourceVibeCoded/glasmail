import { ReactNode, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

/**
 * Eigene Titelleiste für das rahmenlose Fenster. Flächen mit `data-tauri-drag-region`
 * verschieben das Fenster, ein Doppelklick maximiert. Die Fensterknöpfe nutzen die
 * Windows-Symbolschrift (Segoe Fluent Icons bzw. Segoe MDL2 Assets unter Windows 10).
 */
export function TitleBar({ children, customControls }: { children: ReactNode; customControls: boolean }) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    const update = () => win.isMaximized().then(setMaximized).catch(() => undefined);
    update();
    const un = win.onResized(update);
    return () => {
      un.then((f) => f());
    };
  }, []);

  const win = getCurrentWindow();
  return (
    <header className="titlebar" data-tauri-drag-region>
      {children}
      {/* Nur Windows: rahmenloses Fenster. macOS nutzt die nativen Ampelknöpfe, Linux den Fensterrahmen. */}
      {customControls && (
      <div className="window-controls">
        <button className="wc-btn" onClick={() => win.minimize()} aria-label="Minimieren" title="Minimieren">
          {""}
        </button>
        <button
          className="wc-btn"
          onClick={() => win.toggleMaximize()}
          aria-label={maximized ? "Wiederherstellen" : "Maximieren"}
          title={maximized ? "Wiederherstellen" : "Maximieren"}
        >
          {maximized ? "" : ""}
        </button>
        <button className="wc-btn close" onClick={() => win.close()} aria-label="Schließen" title="Schließen">
          {""}
        </button>
      </div>
      )}
    </header>
  );
}
