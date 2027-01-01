import type { ClipSummary, Kind, ListQuery } from "../lib/types";

export type Scope = { collection: string; device: string };

export function pickerQuery(tab: { kind?: Kind; pinned?: boolean }, search: string, scope: Scope): ListQuery {
  return {
    kind: tab.kind ?? null,
    pinned_only: !!tab.pinned,
    search: search || null,
    collection_id: scope.collection || null,
    device_id: scope.device || null,
  };
}

type Results = { items: ClipSummary[]; loading: boolean; error: string | null };

/** A stable selection follows its clip through a live insert. If it
 * disappears, require another explicit selection before sending anything. */
export function pasteTarget(
  results: Results, search: string, resolved: string, id: string | null, number?: number,
): ClipSummary | null {
  if (results.loading || results.error || search.trim() !== resolved) return null;
  if (number != null) return results.items[number - 1] ?? null;
  return results.items.find((c) => c.id === id) ?? null;
}

export function shouldHandleKey(e: KeyboardEvent): boolean {
  if (e.defaultPrevented || e.isComposing || e.keyCode === 229) return false;
  return !e.repeat || ["ArrowDown", "ArrowUp", "PageDown", "PageUp"].includes(e.key);
}

export function nearEnd(count: number, lastVisible: number): boolean {
  return count > 0 && lastVisible >= count - 5;
}

/** A hidden picker must never dismiss its successor or retry a clipboard write. */
export function createPasteSession() {
  let closed = false;
  let busy = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  return {
    close() {
      closed = true;
      clearTimeout(timer);
    },
    async paste(
      write: () => Promise<"pasted" | "copiedOnly">,
      copied: () => void,
      hide: () => void,
      delay = 1600,
    ) {
      if (busy || closed) return;
      busy = true;
      try {
        const result = await write();
        if (!closed && result === "copiedOnly") {
          copied();
          timer = setTimeout(hide, delay);
        }
      } catch (e) {
        busy = false;
        if (!closed) throw e;
      }
    },
  };
}
