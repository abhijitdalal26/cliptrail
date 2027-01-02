import { mediaKind } from "./media.ts";
import type { ClipSummary } from "./types";

export async function copySelected(files: string[], index: number, copy: (i: number) => Promise<boolean>) {
  if (mediaKind(files[index] ?? "") !== "image") return false;
  return copy(index);
}

export function favoriteName(clip: ClipSummary) {
  return clip.pinned && clip.deleted_at == null && !clip.masked && clip.kind !== "sensitive" ? clip.alias ?? null : null;
}

export function excerptFor(clip: ClipSummary) {
  if (clip.match?.field === "alias" && !favoriteName(clip)) return null;
  return clip.masked || clip.kind === "sensitive" ? null : clip.match ?? null;
}

export function sensitiveAction(clip: ClipSummary) {
  if (!clip.masked && clip.kind !== "sensitive") return null;
  return clip.expires_at == null ? "retained" : "expires";
}

/** Allow only explicit destinations. Never pass through intent URIs or phone service codes. */
export function phoneDestination(text: string): string | null {
  if (/^\+?[0-9]{7,15}$/.test(text)) return "tel:" + text;
  if (/^[a-zA-Z0-9._+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$/.test(text)) return "mailto:" + text;
  if (!/^https?:\/\//i.test(text) || /[\s\\\u202a-\u202e\u2066-\u2069]/u.test(text)) return null;
  try {
    const url = new URL(text);
    return url.username || url.password ? null : url.href;
  } catch { return null; }
}

/** Strict local TSV preview. Quoted or ragged selections retain their plain fallback. */
export function sheetShape(text: string) {
  if (text.length > 65536 || !text.includes("\t") || text.includes('"')) return null;
  // Mirror the native table writer's UTF-8 budget and cell restrictions.
  if (new TextEncoder().encode(text).length > 65536) return null;
  const rows=text.replace(/\r?\n$/, "").split(/\r?\n/);
  if (rows.length > 500) return null;
  const width=rows[0].split("\t").length;
  if (width < 2 || width > 64) return null;
  for (const row of rows) {
    const cells = row.split("\t");
    if (cells.length !== width || cells.some(cell => /\p{Cc}/u.test(cell) || /^\p{White_Space}*[=+@-]/u.test(cell))) return null;
  }
  return {rows:rows.length, columns:width};
}
