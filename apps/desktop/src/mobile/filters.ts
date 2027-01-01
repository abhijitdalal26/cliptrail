import type { Kind } from "../lib/types";

export type Filter = "all" | "pinned" | Kind | `dev:${string}` | `col:${string}`;
export interface Filters {
  kind: Kind | null;
  pinned_only: boolean;
  collection_id: string | null;
  device_id: string | null;
}

export const emptyFilters: Filters = { kind: null, pinned_only: false, collection_id: null, device_id: null };

export function toggleFilter(current: Filters, value: Filter): Filters {
  if (value === "all") return emptyFilters;
  if (value === "pinned") return { ...current, pinned_only: !current.pinned_only };
  if (value.startsWith("dev:")) {
    const id = value.slice(4);
    return { ...current, device_id: current.device_id === id ? null : id };
  }
  if (value.startsWith("col:")) {
    const id = value.slice(4);
    return { ...current, collection_id: current.collection_id === id ? null : id };
  }
  return { ...current, kind: current.kind === value ? null : value as Kind };
}

export function isActive(current: Filters, value: Filter) {
  if (value === "all") return !Object.values(current).some(Boolean);
  if (value === "pinned") return current.pinned_only;
  return value === current.kind || value === `dev:${current.device_id ?? ""}` || value === `col:${current.collection_id ?? ""}`;
}
