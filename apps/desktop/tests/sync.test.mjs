import test from "node:test";
import assert from "node:assert/strict";
import { syncProgress } from "../src/lib/syncProgress.ts";

test("connection alone does not clear outstanding work", () => {
  const idle = { connected: true, last_seq: 20, head_seq: 20, outbox: 0, pending_images: 0 };
  assert.deepEqual(syncProgress(idle), { gap: 0, pending: false });
  for (const work of [{ outbox: 1 }, { pending_images: 1 }, { head_seq: 21 }]) {
    assert.equal(syncProgress({ ...idle, ...work }).pending, true);
  }
  assert.deepEqual(syncProgress({ ...idle, head_seq: 0 }), { gap: 0, pending: false });
});
