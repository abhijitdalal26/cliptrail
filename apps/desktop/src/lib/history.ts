import type { ClipSummary, ListQuery } from "./types";

type ReadPage = (cursor: ListQuery) => Promise<ClipSummary[]>;

interface Snapshot {
  items: ClipSummary[];
  loading: boolean;
  loadingMore: boolean;
  hasMore: boolean;
  error: string | null;
}

/** One store per query. Retiring it on a filter or picker session change makes
 * a late reply incapable of publishing results for a different query. */
export function createHistory(pageSize: number, read: ReadPage, trash = false) {
  let state: Snapshot = { items: [], loading: true, loadingMore: false, hasMore: false, error: null };
  let generation = 0;
  const listeners = new Set<() => void>();
  const update = (change: Partial<Snapshot>) => {
    state = { ...state, ...change };
    listeners.forEach((fn) => fn());
  };

  // Change events include remote removals without IDs. Re-read the loaded
  // window in bounded batches and publish it atomically, including a new
  // hasMore. A new first page alone cannot tell which older rows survived.
  const fetch = async (append: boolean) => {
    if (append && (state.loading || state.loadingMore || !state.hasMore || state.error)) return;
    const gen = ++generation;
    const target = append ? pageSize : Math.max(pageSize, state.items.length);
    const items = append ? [...state.items] : [];
    const ids = new Set(items.map((x) => x.id));
    const start = items.length;
    update({ loading: !append, loadingMore: append, error: null });
    try {
      let hasMore = true;
      while (items.length - start < target) {
        const last = items.at(-1);
        const limit = Math.min(500, target - (items.length - start));
        const cursor = last ? { before: trash ? last.deleted_at : last.last_seen_at, before_id: last.id } : {};
        const rows = await read({ ...cursor, limit });
        if (gen !== generation) return;
        const previous = items.length;
        for (const row of rows) {
          if (ids.has(row.id)) continue;
          ids.add(row.id);
          items.push(row);
        }
        if (rows.length < limit) {
          hasMore = false;
          break;
        }
        if (previous === items.length) throw new Error("Couldn’t continue this list. Please retry.");
      }
      update({ items, hasMore, loading: false, loadingMore: false });
    } catch (e) {
      if (gen !== generation) return;
      const error = typeof e === "string" ? e : e instanceof Error ? e.message : "Couldn’t load clips.";
      update({ loading: false, loadingMore: false, error: error || "Couldn’t load clips." });
    }
  };
  return {
    snapshot: () => state,
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    cancel: () => { generation++; },
    refresh: () => fetch(false),
    loadMore: () => fetch(true),
    patch: (id: string, p: Partial<ClipSummary>) =>
      update({ items: state.items.map((x) => (x.id === id ? { ...x, ...p } : x)) }),
  };
}
