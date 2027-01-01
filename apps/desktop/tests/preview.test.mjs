import test from "node:test";
import assert from "node:assert/strict";
import { copySelected, excerptFor, favoriteName, sensitiveAction } from "../src/lib/preview.ts";

test("preview tap and toolbar target the same selected remote image and await success", async () => {
  const files = ["document.pdf", "second.jpg", "third.png"];
  let finish;
  const waiting = new Promise((resolve) => {finish = resolve;});
  let done = false;
  const action = copySelected(files, 1, async index => {
    assert.equal(index, 1);
    await waiting;
    return true;
  }).then(ok => {done = ok;});
  assert.equal(done, false);
  finish();
  await action;
  assert.equal(done, true);
  assert.equal(await copySelected(files, 0, () => assert.fail()), false);
  assert.equal(await copySelected(files, 2, async () => false), false);
});

test("masked data stays out of search excerpts and permanent retention affordances", () => {
  const match = { field:"text", before:"🙂", hit:"<tag>", after:" ok", line:80 };
  assert.equal(excerptFor({masked:true, match}), null);
  assert.deepEqual(excerptFor({masked:false, match}), match);
  assert.equal(sensitiveAction({masked:true, expires_at:null, pinned:true}), "retained");
  assert.equal(sensitiveAction({masked:true, expires_at:50, pinned:false}), "expires");
  assert.equal(sensitiveAction({masked:false, expires_at:null, pinned:false}), null);
});

test("favorite names and their search matches disappear on unpin, trash or masking", () => {
  const favorite = { pinned: true, alias: "Weekly update", match: { field: "alias", hit: "update" } };
  assert.equal(favoriteName(favorite), "Weekly update");
  assert.equal(excerptFor(favorite).hit, "update");
  for (const change of [{ pinned: false }, { masked: true }, { kind: "sensitive" }, { deleted_at: 50 }]) {
    assert.equal(favoriteName({ ...favorite, ...change }), null);
    assert.equal(excerptFor({ ...favorite, ...change }), null);
  }
});
