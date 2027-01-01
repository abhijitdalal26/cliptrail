import { mediaKind } from "./media.ts";
import type { ClipSummary } from "./types";

export async function copySelected(files: string[], index: number, copy: (i: number) => Promise<boolean>) {
  if (mediaKind(files[index] ?? "") !== "image") return false;
  return copy(index);
}

export function favoriteName(clip: ClipSummary) {
  return clip.pinned && !clip.deleted_at && !clip.masked && clip.kind !== "sensitive" ? clip.alias ?? null : null;
}

export function excerptFor(clip: ClipSummary) {
  if (clip.match?.field === "alias" && !favoriteName(clip)) return null;
  return clip.masked || clip.kind === "sensitive" ? null : clip.match ?? null;
}

export function sensitiveAction(clip: ClipSummary) {
  if (!clip.masked && clip.kind !== "sensitive") return null;
  return clip.expires_at == null ? "retained" : "expires";
}
