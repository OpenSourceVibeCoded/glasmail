import type { EmailAddr, FolderRole } from "./types";

const timeFmt = new Intl.DateTimeFormat("de-DE", { hour: "2-digit", minute: "2-digit" });
const weekdayFmt = new Intl.DateTimeFormat("de-DE", { weekday: "short" });
const dateFmt = new Intl.DateTimeFormat("de-DE", { day: "2-digit", month: "2-digit", year: "2-digit" });
const longFmt = new Intl.DateTimeFormat("de-DE", {
  weekday: "long",
  day: "numeric",
  month: "long",
  year: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});

function startOfDay(d: Date): number {
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

export function listDate(ts: number): string {
  if (!ts) return "";
  const d = new Date(ts * 1000);
  const today = startOfDay(new Date());
  const day = startOfDay(d);
  if (day === today) return timeFmt.format(d);
  if (today - day < 6 * 86400000) return `${weekdayFmt.format(d)} ${timeFmt.format(d)}`;
  return dateFmt.format(d);
}

export function longDate(ts: number): string {
  return ts ? longFmt.format(new Date(ts * 1000)) : "";
}

export function dateGroup(ts: number): string {
  const today = startOfDay(new Date());
  const day = startOfDay(new Date(ts * 1000));
  const diff = Math.round((today - day) / 86400000);
  if (diff <= 0) return "Heute";
  if (diff === 1) return "Gestern";
  if (diff < 7) return "Diese Woche";
  if (diff < 14) return "Letzte Woche";
  const d = new Date(ts * 1000);
  const now = new Date();
  if (d.getFullYear() === now.getFullYear() && d.getMonth() === now.getMonth()) return "Diesen Monat";
  return new Intl.DateTimeFormat("de-DE", { month: "long", year: "numeric" }).format(d);
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1).replace(".", ",")} MB`;
}

export function addrLabel(a: EmailAddr): string {
  return a.name || a.address;
}

export function addrFull(a: EmailAddr): string {
  return a.name ? `${a.name} <${a.address}>` : a.address;
}

export function initials(nameOrAddr: string): string {
  const clean = nameOrAddr.replace(/["'<>]/g, "").trim();
  if (!clean) return "?";
  const base = clean.includes("@") && !clean.includes(" ") ? clean.split("@")[0] : clean;
  const parts = base.split(/[\s._-]+/).filter(Boolean);
  const first = parts[0]?.[0] ?? "?";
  const second = parts.length > 1 ? parts[parts.length - 1][0] : "";
  return (first + second).toUpperCase();
}

const AVATAR_HUES = [211, 262, 330, 18, 145, 190, 38, 290];

export function avatarHue(key: string): number {
  let h = 0;
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) >>> 0;
  return AVATAR_HUES[h % AVATAR_HUES.length];
}

export const ROLE_LABELS: Record<FolderRole, string> = {
  inbox: "Posteingang",
  drafts: "Entwürfe",
  sent: "Gesendet",
  archive: "Archiv",
  all: "Alle Nachrichten",
  flagged: "Markiert",
  junk: "Spam",
  trash: "Papierkorb",
};

export const ROLE_ORDER: FolderRole[] = ["inbox", "drafts", "sent", "archive", "flagged", "all", "junk", "trash"];

export const PROVIDER_LABELS: Record<string, string> = {
  gmail: "Gmail",
  gmx: "GMX",
  gmx_com: "GMX",
  icloud: "iCloud",
  manual: "IMAP",
};
