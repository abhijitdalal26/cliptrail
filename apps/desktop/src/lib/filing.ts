import type { ClipSummary } from "./types";
import { canQueue, QUEUE_LIMIT } from "./queue.ts";

export type Selection = { id: string; seen?: number; count?: number };
export type FilingRow = {
  id: string;
  label: string;
  reason: string;
  version?: [string, number, number];
};

// Keep the original revision across searches and page changes. Never retain bodies.
export function toggleFiling(current: Selection[], clip: ClipSummary): Selection[] {
  if (current.some(item => item.id === clip.id)) return current.filter(item => item.id !== clip.id);
  if (current.length >= QUEUE_LIMIT || !canQueue(clip)) return current;
  return [...current, { id: clip.id, seen: clip.last_seen_at, count: clip.copy_count }];
}

export function reviewFiling(selection: Selection[], clips: ClipSummary[]): FilingRow[] {
  return selection.map(({ id, seen, count }) => {
    const c = clips.find(item => item.id === id);
    if (!c || !canQueue(c)) return { id, label: "Unavailable or protected", reason: "Skipped" };
    const label = c.preview.slice(0, 80);
    if (c.collection_id) return { id, label, reason: "Already filed" };
    if (c.pinned) return { id, label, reason: "Favorite" };
    if (seen != null && (seen !== c.last_seen_at || count !== c.copy_count)) return { id, label, reason: "Changed" };
    return { id, label, reason: "Ready", version: [id, c.last_seen_at, c.copy_count] };
  });
}

export function filingResult(rows: FilingRow[], filed: string[]): FilingRow[] {
  return rows.map(({ id, label, reason, version }) => ({
    id, label, reason: !version ? reason : filed.includes(id) ? "Filed" : "Changed or protected",
  }));
}

export function retrySelection(rows: FilingRow[]): Selection[] {
  return rows.filter(row => !row.version && row.reason !== "Filed").map(({ id }) => ({ id }));
}
