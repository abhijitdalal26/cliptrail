import { useLayoutEffect, useRef } from "react";
import type { Virtualizer } from "@tanstack/react-virtual";
import { restoreScroll } from "../dashboard/navigation";

/** On live inserts/removals keep the first visible clip at the same offset.
 * At the top the user wants to see the newest content instead. */
export function useScrollAnchor<T>(v: Virtualizer<HTMLDivElement, Element>, rows: T[], clipId: (row: T) => string | null) {
  const anchor = useRef<{ rows: T[]; id: string; start: number; offset: number } | null>(null);
  useLayoutEffect(() => {
    const offset = v.scrollElement?.scrollTop ?? 0;
    const prev = anchor.current;
    if (prev && prev.rows !== rows && offset > 0) {
      const index = rows.findIndex((row) => clipId(row) === prev.id);
      const start = v.measurementsCache[index]?.start;
      if (start != null && start !== prev.start) {
        const next = restoreScroll(prev.start, start, prev.offset);
        v.scrollToOffset(next);
        anchor.current = { rows, id: prev.id, start, offset: next };
        return;
      }
    }
    const row = offset > 0 && v.getVirtualItems().find((item) => item.end > offset && clipId(rows[item.index]));
    anchor.current = row ? { rows, id: clipId(rows[row.index])!, start: row.start, offset } : null;
  });
}
