import test from "node:test";
import assert from "node:assert/strict";
import { filingResult, retrySelection, reviewFiling, toggleFiling } from "../src/lib/filing.ts";

const clip = (id, extra) => ({
  id, preview: "example", kind: "text", last_seen_at: 100, copy_count: 1, ...extra,
});

test("filing holds only explicit IDs and versions across filters and incoming clips", () => {
  let selection = toggleFiling([], clip("a"));
  selection = toggleFiling(selection, clip("b"));
  assert.deepEqual(selection[0], { id: "a", seen: 100, count: 1 });
  assert.deepEqual(toggleFiling(selection, clip("a")), [selection[1]]);
  const rows = reviewFiling(selection, [clip("new"), clip("b"), clip("a", { copy_count: 2 })]);
  assert.deepEqual(rows.map(row => row.id), ["a", "b"]);
  assert.equal(rows[0].reason, "Changed");
  assert.deepEqual(rows[1].version, ["b", 100, 1]);
  for (let n = 2; n < 20; ++n) selection = toggleFiling(selection, clip(String(n)));
  assert.equal(toggleFiling(selection, clip("extra")), selection);
});

test("report exceptions without exposing protected previews and retry only skipped IDs", () => {
  const selection = ["a", "b", "c", "d", "e", "f"].map(id => ({ id }));
  const rows = reviewFiling(selection, [
    clip("a"), clip("b"), clip("c", { pinned: true }),
    clip("d", { collection_id: "work" }), clip("e", { masked: true, preview: "secret" }),
  ]);
  assert.deepEqual(rows.flatMap(row => row.version ? [row.version] : []), [["a", 100, 1], ["b", 100, 1]]);
  assert.equal(JSON.stringify(rows).includes("secret"), false);
  const result = filingResult(rows, ["a"]);
  assert.deepEqual(result.map(row => row.reason), ["Filed", "Changed or protected", "Favorite", "Already filed", "Skipped", "Skipped"]);
  assert.ok(result.every(row => !row.version));
  const pending = retrySelection(result);
  assert.deepEqual(pending, selection.slice(1));
  const retry = reviewFiling(pending, [clip("a"), clip("b", { last_seen_at: 500 })]);
  assert.deepEqual(retry[0].version, ["b", 500, 1]);
  assert.equal(retry.length, 5);
});
