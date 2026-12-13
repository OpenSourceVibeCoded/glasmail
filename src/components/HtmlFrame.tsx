import { useEffect, useRef, useState } from "react";

interface Props {
  /** Bereits in Rust bereinigtes Dokument mit eigener CSP */
  html: string;
  onLink: (href: string) => void;
}

/**
 * Zeigt HTML-Mails in einem iframe mit `sandbox` ohne `allow-scripts`: Skripte, Formulare,
 * Pop-ups und Navigation des Hauptfensters sind gesperrt. `allow-same-origin` wird nur
 * benötigt, damit die App Links abfangen und die Höhe messen kann – Skripte im Inhalt
 * laufen trotzdem nicht.
 */
export function HtmlFrame({ html, onLink }: Props) {
  const ref = useRef<HTMLIFrameElement>(null);
  const [height, setHeight] = useState(240);
  const linkRef = useRef(onLink);
  linkRef.current = onLink;

  useEffect(() => {
    const frame = ref.current;
    if (!frame) return;
    let observer: ResizeObserver | null = null;

    const onLoad = () => {
      const doc = frame.contentDocument;
      if (!doc) return;
      const measure = () => setHeight(Math.max(120, Math.ceil(doc.documentElement.scrollHeight)));
      measure();
      observer?.disconnect();
      observer = new ResizeObserver(measure);
      observer.observe(doc.documentElement);
      doc.querySelectorAll("img").forEach((img) => img.addEventListener("load", measure));
      doc.addEventListener("click", (ev) => {
        let el = ev.target as { tagName?: string; parentElement?: unknown; getAttribute?: (n: string) => string | null } | null;
        while (el && el.tagName !== "A") el = el.parentElement as typeof el;
        if (el && el.getAttribute) {
          ev.preventDefault();
          const href = el.getAttribute("href");
          if (href) linkRef.current(href);
        }
      });
    };
    frame.addEventListener("load", onLoad);
    return () => {
      frame.removeEventListener("load", onLoad);
      observer?.disconnect();
    };
  }, [html]);

  return (
    <iframe
      ref={ref}
      className="html-frame"
      title="Nachrichteninhalt"
      sandbox="allow-same-origin"
      referrerPolicy="no-referrer"
      srcDoc={html}
      style={{ height }}
    />
  );
}
