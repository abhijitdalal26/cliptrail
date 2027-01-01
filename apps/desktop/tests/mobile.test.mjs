import { test } from "node:test";
import assert from "node:assert/strict";
import { emptyFilters, toggleFilter, isActive } from "../src/mobile/filters.ts";

test("toggle one filter at a time, combine device, kind, favorite and collection", () => {
  const result = ["dev:phone", "link", "col:work", "pinned"].reduce(toggleFilter, emptyFilters);
  assert.deepEqual(result, { device_id: "phone", kind: "link", pinned_only: true, collection_id: "work" });
  assert.equal(isActive(result, "all"), false);
  const other = toggleFilter(result, "dev:tablet");
  assert.equal(isActive(other, "dev:phone"), false);
  assert.equal(isActive(other, "dev:tablet"), true);
  assert.equal(isActive(other, "col:work"), true);
  assert.equal(toggleFilter(other, "col:work").collection_id, null);
  assert.equal(toggleFilter(other, "all"), emptyFilters);
});
