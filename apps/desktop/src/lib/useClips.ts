import { useEffect, useMemo, useSyncExternalStore } from "react";
import { api } from "./api";
import { createHistory } from "./history";
import type { ListQuery } from "./types";

/** Keyset-paginated list. The memoized query owns its data and requests. */
export function useClips(query: ListQuery, pageSize = 80, trash = false, enabled = true) {
  const history = useMemo(
    () => createHistory(pageSize, (cursor) => trash
      ? api.listTrash(cursor.limit!, cursor.before ?? null, cursor.before_id ?? null)
      : api.listClips({ ...query, ...cursor }), trash),
    [query, pageSize, trash],
  );
  const state = useSyncExternalStore(history.subscribe, history.snapshot);
  useEffect(() => {
    if (enabled) void history.refresh();
    return history.cancel;
  }, [history, enabled]);
  return { ...state, refresh: history.refresh, loadMore: history.loadMore, patch: history.patch };
}
