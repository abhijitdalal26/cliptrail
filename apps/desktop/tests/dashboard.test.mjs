import test from "node:test";
import assert from "node:assert/strict";
import { calendarMove, dateBounds, dashboardKey, deletionNote, restoreScroll } from "../src/dashboard/navigation.ts";

test("calendar moves by day vertically, week horizontally, stays within visible days", () => {
  assert.equal(calendarMove(5, "ArrowRight", 9), 9);
  assert.equal(calendarMove(5, "ArrowDown", 9), 6);
  assert.equal(calendarMove(7, "ArrowLeft", 9), 0);
  assert.equal(calendarMove(5, "ArrowUp", 9), 4);
  assert.equal(calendarMove(5, "Enter", 9), null);
});

test("calendar day end follows local midnight across clock changes", () => {
  const before = process.env.TZ;
  process.env.TZ = "America/New_York";
  try {
    for (const [date, hours] of [["2026-03-08", 23], ["2026-11-01", 25]]) {
      const range = dateBounds(date, date);
      assert.equal(range.to - range.from, hours * 3600000);
      assert.equal(new Date(range.from).getHours(), 0);
      assert.equal(new Date(range.to).getHours(), 0);
      assert.equal(dateBounds("",date).from, null);
    }
    assert.equal(dateBounds("2026-02-29","2026-03-01"), null);
    assert.equal(dateBounds("2026-04-01","2026-03-01"), null);
  } finally {
    if (before === undefined) delete process.env.TZ;
    else process.env.TZ = before;
  }
});

test("dashboard shortcuts respect focused buttons, dialogs and IME", () => {
  assert.equal(dashboardKey({key:"Enter"}, true, false, true), false);
  assert.equal(dashboardKey({key:"Enter"}, false, false, true), false);
  assert.equal(dashboardKey({key:"Enter",isComposing:true}, false,true,true), false);
  assert.equal(dashboardKey({key:"Enter"}, false,true,true), true);
  assert.equal(dashboardKey({key:"Enter"}, false,false,false), true);
});

test("a deletion can only be undone if it was actually trashed", () => {
  assert.equal(deletionNote("deleted").undo, false);
  assert.equal(deletionNote("missing").undo, false);
  assert.equal(deletionNote("trashed").undo, true);
});

test("keep a scrolled clip in place when its index changes, leave top alone", () => {
  assert.equal(restoreScroll(100, 124, 0), 0);
  assert.equal(restoreScroll(100, 124, 113), 137);
  assert.equal(restoreScroll(100, 0, 113), 13);
});
