import test from "node:test";
import assert from "node:assert/strict";
import { createHistory } from "../src/lib/history.ts";

const row = n => ({ id: String(n).padStart(4, "0"), last_seen_at: 100, deleted_at: 80 });
const rows = n => Array.from({ length: n }, (_, i) => row(n - i));

function fixture(n, trash = false) {
  let current = rows(n);
  const history = createHistory(80, async ({ before, before_id, limit }) => {
    const date = (c) => trash ? c.deleted_at : c.last_seen_at;
    return current.filter(c => before == null || date(c) < before ||
      (date(c) === before && c.id < before_id)).slice(0, limit);
  }, trash);
  return { history, set: values => { current = values; } };
}

test("a slow reply or rejected request cannot replace a newer result", async () => {
  const pending = [];
  const h = createHistory(80, () => new Promise((resolve, reject) => pending.push({ resolve, reject })));
  const old = h.refresh();
  const failed = h.refresh();
  const wanted = h.refresh();
  pending[2].resolve([row(3)]);
  await wanted;
  pending[1].reject(new Error("old"));
  pending[0].resolve([row(1)]);
  await Promise.all([old, failed]);
  assert.deepEqual(h.snapshot().items, [row(3)]);
  assert.equal(h.snapshot().error, null);
});

test("failed refresh blocks actions and can be retried", async () => {
  let failed = false;
  const h = createHistory(80, async () => {
    if (failed) throw new Error("offline");
    return rows(1);
  });
  await h.refresh();
  failed = true;
  await h.refresh();
  assert.equal(h.snapshot().error, "offline");
  failed = false;
  await h.refresh();
  assert.equal(h.snapshot().error, null);
});

test("reconcile deleted or moved clips beyond page one, with tied timestamps and remote clear", async () => {
  const { history: h, set } = fixture(160);
  await h.refresh();
  await h.loadMore();
  await h.refresh();
  assert.deepEqual(h.snapshot().items, rows(160));
  const remainder = rows(160).filter(c => c.id !== row(51).id);
  set(remainder);
  await h.refresh();
  assert.deepEqual(h.snapshot().items, remainder);
  set([]);
  await h.refresh();
  assert.deepEqual(h.snapshot().items, []);
  assert.equal(h.snapshot().hasMore, false);
});

test("a burst beyond a formerly short page re-enables paging", async () => {
  const { history: h, set } = fixture(79);
  await h.refresh();
  assert.equal(h.snapshot().hasMore, false);
  set(rows(161));
  await h.refresh();
  assert.equal(h.snapshot().hasMore, true);
  await Promise.all([h.loadMore(), h.loadMore()]);
  await h.loadMore();
  assert.deepEqual(h.snapshot().items, rows(161));
  assert.equal(h.snapshot().hasMore, false);
});

test("trash cursor uses deletion timestamp and id", async () => {
  const { history: h } = fixture(81, true);
  await h.refresh();
  await h.loadMore();
  assert.deepEqual(h.snapshot().items, rows(81));
});

test("a change during pagination discards the obsolete page", async () => {
  const { history: h, set } = fixture(160);
  await h.refresh();
  const more = h.loadMore();
  set(rows(3));
  await Promise.all([more, h.refresh()]);
  assert.deepEqual(h.snapshot().items, rows(3));
});
