import type { SyncStatus } from "./sync";

// These counters describe local work. They cannot prove delivery to a peer.
export function syncProgress(status: Pick<SyncStatus, "outbox" | "pending_images" | "head_seq" | "last_seq">) {
  const gap = Math.max(0, status.head_seq - status.last_seq);
  return { gap, pending: status.outbox > 0 || status.pending_images > 0 || gap > 0 };
}
