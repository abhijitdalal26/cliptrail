import test from "node:test";
import assert from "node:assert/strict";
import { pasteTarget, pickerCommand, shouldHandleKey, nearEnd, createPasteSession, pickerQuery } from "../src/picker/intent.ts";

test("picker combines last device, collection, current kind and search with no per-row fetch", () => {
  const rows = Array.from({length:10000}, (_,i) => ({
    id: i, collection_id: i % 2 ? "work" : "personal", device_id: i % 5 ? "pc" : "phone",
    kind: i % 11 ? "code" : "link", text: i === 9955 ? "needle" : "other",
  }));
  const scope = { collection: "work", device: "phone" };
  const query = pickerQuery({kind:"link"}, "needle", scope);
  const results = rows.filter(c => c.collection_id === query.collection_id && c.device_id === query.device_id &&
    c.kind === query.kind && c.text === query.search);
  assert.deepEqual(results.map(x => x.id), [9955]);
  assert.equal(pickerQuery({}, "", scope).collection_id, "work", "missing folder must not silently broaden scope");
  assert.equal(pickerQuery({}, "", {collection:"", device:""}).device_id, null);
});

const a = {id:"a"}, b = {id:"b"};
const ready = { items:[a,b], loading:false, error:null };
test("one write at a time, copied-only hint and no delayed dismissal after close", async () => {
  let writes = 0, hints = 0, hides = 0;
  const session = createPasteSession();
  const run = () => session.paste(async () => { writes++; return "copiedOnly"; }, () => hints++, () => hides++, 1);
  await Promise.all([run(), run()]);
  session.close();
  await new Promise(r => setTimeout(r, 10));
  assert.deepEqual([writes, hints, hides], [1, 1, 0]);
});
test("paste failures surface once without copy fallback, a closed session suppresses late results", async () => {
  let writes = 0;
  const session = createPasteSession();
  const unexpected = () => assert.fail("unexpected success");
  await assert.rejects(session.paste(async () => { writes++; throw new Error("busy"); }, unexpected, unexpected), /busy/);
  const pending = session.paste(async () => { writes++; return "copiedOnly"; }, unexpected, unexpected);
  session.close();
  await pending;
  assert.equal(writes, 2);
});
test("no stale actions during debounce, loading, or failure", () => {
  assert.equal(pasteTarget(ready, "new", "old", "a"), null);
  assert.equal(pasteTarget({...ready, loading:true}, "new", "new", "a"), null);
  assert.equal(pasteTarget({...ready, error:"failed"}, "new", "new", "a"), null);
});

test("live inserts retain the chosen ID, removal invalidates it, numbers use current order", () => {
  const inserted = { ...ready, items:[b, a] };
  assert.equal(pasteTarget(inserted, "", "", "a"), a);
  assert.equal(pasteTarget(inserted, "", "", "removed"), null);
  assert.equal(pasteTarget(inserted, "", "", "a", 1), b);
  assert.equal(pasteTarget(inserted, "", "", "a", 9), null);
});

test("ignore composition, consumed keys, and repeating Enter", () => {
  assert.equal(shouldHandleKey({key:"Enter", isComposing:true}), false);
  assert.equal(shouldHandleKey({key:"Enter", keyCode:229}), false);
  assert.equal(shouldHandleKey({key:"Enter", defaultPrevented:true}), false);
  assert.equal(shouldHandleKey({key:"Enter", repeat:true}), false);
  assert.equal(shouldHandleKey({key:"ArrowDown", repeat:true}), true);
});

test("pointer scrolling within five rows of the picker end requests another page", () => {
  assert.equal(nearEnd(60, 54), false);
  assert.equal(nearEnd(60, 55), true);
  assert.equal(nearEnd(0, -1), false);
});

const ctrl = { ctrlKey: true };
const shift = { shiftKey: true };
const alt = { altKey: true };
const command = (key, modifiers = {}, menu = "closed", end = true) =>
  pickerCommand({ key, ...modifiers }, menu, end);

test("cycle kinds in both directions, with or without Ctrl, even from actions", () => {
  for (const mod of [{}, ctrl, { metaKey: true }]) {
    assert.equal(command("Tab", mod), "nextKind");
    assert.equal(command("Tab", { ...mod, ...shift }, "open"), "previousKind");
  }
  assert.equal(command("Tab", alt), null);
  assert.equal(command("Tab", { ...ctrl, repeat: true }), null);
});

test("only deliberate paste chords trigger writes", () => {
  assert.equal(command("Enter"), "paste");
  assert.equal(command("Enter", shift), "plain");
  assert.equal(command("Enter", alt), "original");
  assert.equal(command("Enter", ctrl), "actions");
  assert.equal(command("Enter", { ...ctrl, ...shift }), "queue");
  assert.equal(command("9", ctrl), 9);
  assert.equal(command("!", { ...ctrl, ...shift, code: "Digit1" }), 1);
  for (const mod of [{ ...alt, ...ctrl }, { ...alt, ...shift }, { ...ctrl, metaKey: true },
    { ...ctrl, getModifierState: k => k === "AltGraph" }]) {
    for (const key of ["Enter", "1", "p", "f", "d", "Tab"]) assert.equal(command(key, mod), null);
  }
});

test("action list never passes through paste keys while loading or open", () => {
  for (const state of ["loading", "open"]) {
    assert.equal(command("Enter", {}, state), state === "open" ? "apply" : null);
    for (const mod of [ctrl, shift, alt, { ...ctrl, ...shift }]) assert.equal(command("Enter", mod, state), null);
    assert.equal(command("1", ctrl, state), null);
    assert.equal(command("Escape", {}, state), "back");
    assert.equal(command("ArrowLeft", {}, state), "back");
  }
  assert.equal(command("ArrowDown", {}, "open"), "nextAction");
  assert.equal(command("ArrowUp", {}, "open"), "previousAction");
});

test("editing search preserves caret movement and selection", () => {
  assert.equal(command("ArrowRight", {}, "closed", false), null);
  assert.equal(command("ArrowRight"), "actions");
  for (const key of ["ArrowRight", "ArrowUp", "PageDown"]) {
    assert.equal(command(key, shift), null);
    assert.equal(command(key, ctrl), null);
  }
  assert.equal(command("F", ctrl), "filters");
  assert.equal(command("p", ctrl), "pin");
  assert.equal(command("d", ctrl), "dashboard");
  assert.equal(command("Escape"), "escape");
});
