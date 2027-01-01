import test from "node:test";
import assert from "node:assert/strict";
import { addToQueue, canQueue, completeNext, moveInQueue } from "../src/lib/queue.ts";

const clip = (id) => ({ id, kind: "text", masked: false });
test("ordinary text only, no persistent bodies or repeated selections", () => {
  const first = addToQueue([], { ...clip("one"), text: "private body" });
  assert.deepEqual(first, ["one"]);
  assert.equal(addToQueue(first, clip("one")), first);
  for (const properties of [{ masked: true }, { kind: "sensitive" }, { kind: "image" }, { kind: "file" }, { expires_at: 123 }, { deleted_at: 2 }]) {
    assert.equal(canQueue({ ...clip("x"), ...properties }), false);
  }
  const full = Array.from({ length: 20 }, (_, i) => String(i));
  assert.equal(addToQueue(full, clip("21")), full);
});

test("queue order is independent of timeline movement and only advances after a confirmed paste", () => {
  const original = ["a","b","c","d","e"];
  const sorted = moveInQueue(original, 2, -1);
  assert.deepEqual(sorted, ["a","c","b","d","e"]);
  assert.equal(moveInQueue(sorted, 0, -1), sorted);
  assert.equal(completeNext(sorted,"a","copiedOnly"), sorted);
  assert.equal(completeNext(sorted,"c","pasted"), sorted);
  let current = sorted;
  for (const id of sorted) {
    const next = completeNext(current, id, "pasted");
    assert.equal(next.length, current.length - 1);
    assert.equal(completeNext(next, id, "pasted"), next);
    current = next;
  }
  assert.deepEqual(current, []);
});
