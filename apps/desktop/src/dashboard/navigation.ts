import { shouldHandleKey } from "../picker/intent.ts";

export function dashboardKey(e: KeyboardEvent, modal: boolean, inSearch: boolean, control: boolean) {
  return !modal && shouldHandleKey(e) && (!control || inSearch);
}

export function calendarMove(day: number, key: string, last: number) {
  const delta: Record<string, number> = { ArrowRight: 7, ArrowLeft: -7, ArrowDown: 1, ArrowUp: -1 };
  if (!(key in delta)) return null;
  return Math.max(0, Math.min(last, day + delta[key]));
}

function localDay(key: string) {
  const d = new Date(key + "T00:00");
  const [year, month, day] = key.split("-").map(Number);
  return d.getFullYear() === year && d.getMonth() + 1 === month && d.getDate() === day ? d : null;
}

/** Date inputs use an inclusive end day. The store takes an exclusive local
 * boundary. Construct tomorrow in calendar time, even on a 23/25 hour day. */
export function dateBounds(start: string, end: string) {
  const from = start ? localDay(start) : null;
  const to = localDay(end);
  if (!to || (start && !from) || (from && from > to)) return null;
  // setDate would carry 01:00 into tomorrow when the selected day
  // started with a midnight clock change.
  to.setHours(24, 0, 0, 0);
  return { from: from?.getTime() ?? null, to: to.getTime() };
}

export function deletionNote(outcome: "trashed" | "deleted" | "missing") {
  switch (outcome) {
    case "trashed": return { message: "Moved to Trash", undo: true };
    case "deleted": return { message: "Deleted permanently", undo: false };
    case "missing": return { message: "Clip was already removed", undo: false };
  }
}

export function restoreScroll(previousStart: number, newStart: number, scrollTop: number) {
  return scrollTop === 0 ? 0 : Math.max(0, scrollTop + newStart - previousStart);
}
