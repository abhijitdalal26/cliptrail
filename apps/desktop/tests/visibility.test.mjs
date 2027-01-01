import assert from "node:assert/strict";
import test from "node:test";
import { createVisibility } from "../src/lib/visibility.ts";

test("a late startup query cannot reopen a hidden dashboard", async () => {
  const visibility = createVisibility(false);
  const startup = visibility.initialize(Promise.resolve(true));
  visibility.set(false);
  await startup;
  assert.equal(visibility.snapshot(), false);
});

test("show refreshes each subscriber once, hides and repeated shows do no work", async () => {
  const visibility = createVisibility(false);
  let reads = 0;
  const unsubscribe = visibility.subscribe(() => {
    if (visibility.snapshot()) reads++;
  });
  await visibility.initialize(Promise.resolve(false));
  for (let i = 0; i < 100; i++) visibility.set(false);
  assert.equal(reads, 0);
  visibility.set(true);
  visibility.set(true);
  assert.equal(reads, 1);
  visibility.set(false);
  visibility.set(true);
  assert.equal(reads, 2);
  unsubscribe();
  visibility.set(false);
  visibility.set(true);
  assert.equal(reads, 2);
});
