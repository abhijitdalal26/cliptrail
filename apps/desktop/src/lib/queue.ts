import type { ClipSummary } from "./types";

export const QUEUE_LIMIT = 20;
export function canQueue(clip: ClipSummary) {
  return !clip.masked && clip.deleted_at == null && clip.expires_at == null &&
    ["text", "link", "code", "color", "contact"].includes(clip.kind);
}

export function addToQueue(ids: string[], clip: ClipSummary) {
  return ids.length < QUEUE_LIMIT && canQueue(clip) && !ids.includes(clip.id) ? [...ids, clip.id] : ids;
}

export function moveInQueue(ids: string[], index: number, change: -1 | 1) {
  const dest = index + change;
  if (!ids[index] || !ids[dest]) return ids;
  const next = [...ids];
  [next[index], next[dest]] = [next[dest], next[index]];
  return next;
}

export function completeNext(ids: string[], id: string, result: "pasted" | "copiedOnly") {
  return result === "pasted" && ids[0] === id ? ids.slice(1) : ids;
}
