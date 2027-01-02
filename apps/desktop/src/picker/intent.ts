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
  // AltGr commonly arrives as Ctrl+Alt. Leave it and OS chords to the host.
  if (e.getModifierState?.("AltGraph") || (e.ctrlKey && e.metaKey)) return false;
  if (e.altKey) return !e.repeat && !e.ctrlKey && !e.metaKey && !e.shiftKey && e.key === "Enter";
  return !e.repeat || ["ArrowDown", "ArrowUp", "PageDown", "PageUp"].includes(e.key);
}

export function pickerCommand(e: KeyboardEvent, menu: "closed" | "loading" | "open", caretAtEnd: boolean) {
  if (!shouldHandleKey(e)) return null;
  const mod = e.ctrlKey || e.metaKey;
  const plain = !mod && !e.shiftKey && !e.altKey;
  if (mod && !e.shiftKey && e.key.toLowerCase() === "f") return "filters";
  if (e.key === "Tab") return e.shiftKey ? "previousKind" : "nextKind";
  if (menu !== "closed") {
    if (plain && (e.key === "Escape" || e.key === "ArrowLeft")) return "back";
    if (!plain || menu === "loading") return null;
    if (e.key === "ArrowUp") return "previousAction";
    if (e.key === "ArrowDown") return "nextAction";
    return e.key === "Enter" ? "apply" : null;
  }
  if (e.key === "Enter") {
    if (mod) return e.shiftKey ? "queue" : "actions";
    return e.altKey ? "original" : e.shiftKey ? "plain" : "paste";
  }
  if (mod) {
    if (/^[1-9]$/.test(e.key)) return Number(e.key);
    // Shift+1 produces "!" on US keyboards.
    if (e.shiftKey && /^Digit[1-9]$/.test(e.code)) return Number(e.code.slice(-1));
    if (!e.shiftKey && e.key.toLowerCase() === "p") return "pin";
    if (!e.shiftKey && e.key.toLowerCase() === "d") return "dashboard";
  }
  if (!plain) return null;
  if (e.key === "ArrowRight" && caretAtEnd) return "actions";
  if (e.key === "Escape") return "escape";
  if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "PageDown" || e.key === "PageUp") return e.key;
  return null;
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
