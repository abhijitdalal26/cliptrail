import test from "node:test";
import assert from "node:assert/strict";
import { createHistory } from "../src/lib/history.ts";
import { createVisibility } from "../src/lib/visibility.ts";
import { pasteTarget, createPasteSession } from "../src/picker/intent.ts";
import { dateBounds, dashboardKey } from "../src/dashboard/navigation.ts";
import { copySelected, excerptFor, favoriteName, sheetShape, phoneDestination } from "../src/lib/preview.ts";
import { addToQueue, completeNext, moveInQueue } from "../src/lib/queue.ts";
import { toggleFiling, reviewFiling, filingResult, retrySelection } from "../src/lib/filing.ts";
import { syncProgress } from "../src/lib/syncProgress.ts";

// Each trial has an independent reproducible seed. Failure messages include
// the trial number so a single event sequence can be replayed in isolation.
function property(name, check, trials = 96) {
  test(name, async () => {
    for (let trial = 0; trial < trials; trial++) {
      let seed = (trial + 1) * 0x9e3779b1;
      const draw = n => {
        seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
        return Math.floor(seed * n / 2 ** 32);
      };
      try {
        await check(draw, trial);
      } catch (error) {
        error.message = "trial " + trial + ": " + error.message;
        throw error;
      }
    }
  });
}

property("history pages equal the sorted surviving IDs despite ties, inserts and removals", async (draw, trial) => {
  const trash = !!draw(2);
  const field = trash ? "deleted_at" : "last_seen_at";
  const size = [1, 2, 7, 80, 499, 500, 501][trial % 7];
  let serial = 0;
  const row = () => ({ id: String(++serial).padStart(5, "0"), last_seen_at: draw(6), deleted_at: draw(4) });
  let rows = Array.from({ length: size * 2 + draw(4) }, row);
  const history = createHistory(size, async ({ before, before_id, limit }) => {
    assert.ok(limit > 0 && limit <= 500);
    const begin = before_id == null ? 0 : rows.findIndex(r => r.id === before_id) + 1;
    if (before_id != null) assert.equal(before, rows[begin - 1][field]);
    return rows.slice(begin, begin + limit);
  }, trash);
  for (let round = 0; round < 3; round++) {
    rows.sort((a,b) => b[field] - a[field] || Number(b.id) - Number(a.id));
    await history.refresh();
    const pages = Math.ceil(rows.length / size);
    for (let i = 0; i <= pages && history.snapshot().hasMore; i++) {
      await Promise.all([history.loadMore(), history.loadMore()]);
    }
    assert.equal(history.snapshot().error, null);
    assert.equal(history.snapshot().hasMore, false);
    assert.deepEqual(history.snapshot().items, rows);
    rows = rows.filter(() => draw(3)).concat(Array.from({ length: draw(8) }, row));
  }
}, 42);

property("only the latest refresh can publish or enable a picker action", async (draw, trial) => {
  const calls = [];
  const h = createHistory(10, () => new Promise((resolve, reject) => calls.push({ resolve, reject })));
  const row = { id: "selected" };
  const first = h.refresh();
  calls[0].resolve([row]);
  await first;
  const requests = Array.from({ length: 2 + draw(8) }, () => h.refresh());
  const order = requests.map((_, i) => i);
  const latest = requests.length - 1;
  const failure = [null, "", new Error(""), "offline"][trial % 4];
  let ready = false;
  while (order.length) {
    const [i] = order.splice(draw(order.length), 1);
    const error = i === latest ? failure : draw(2) ? "obsolete" : null;
    if (error == null) calls[i + 1].resolve([i === latest ? row : { id: "obsolete" }]);
    else calls[i + 1].reject(error);
    await requests[i];
    if (i === latest) ready = failure == null;
    assert.equal(pasteTarget(h.snapshot(), " q ", "q", row.id), ready ? row : null);
    assert.equal(pasteTarget(h.snapshot(), "changed", "q", row.id, 1), null);
  }
});

property("explicit visibility wins over startup and only transitions notify", async draw => {
  let expected = !!draw(2), notifications = 0, changes = 0;
  const view = createVisibility(expected);
  view.subscribe(() => notifications++);
  const startup = view.initialize(Promise.resolve(!!draw(2)));
  const count = draw(45) + 1;
  for (let i = 0; i < count; i++) {
    const next = !!draw(2);
    if (next !== expected) changes++;
    expected = next;
    view.set(next);
  }
  await startup;
  assert.equal(view.snapshot(), expected);
  assert.equal(notifications, changes);
});

property("busy and closed picker sessions never repeat writes or publish late hints", async draw => {
  const session = createPasteSession();
  let writes = 0, hints = 0;
  const closedEarly = !!draw(2), copied = !!draw(2);
  const run = () => session.paste(async () => {
    writes++;
    return copied ? "copiedOnly" : "pasted";
  }, () => hints++, () => assert.fail("obsolete dismissal"));
  const pending = Array.from({ length: draw(12) + 2 }, run);
  if (closedEarly) session.close();
  await Promise.all(pending);
  session.close();
  await run();
  assert.equal(writes, 1);
  assert.equal(hints, Number(!closedEarly && copied));
});

property("Enter respects IME, focus, modal and repeat state", (_, bits) => {
  const flag = mask => !!(mask & bits);
  const e = { key:"Enter", repeat:flag(1), isComposing:flag(2), defaultPrevented:flag(4), keyCode:flag(8) ? 229 : 13 };
  assert.equal(dashboardKey(e, flag(16), flag(32), flag(64)), [0,32,96].includes(bits));
}, 128);

property("date filter includes exactly the selected local dates even when midnight is skipped", (draw, trial) => {
  const prev = process.env.TZ;
  try {
    const [zone, year, month, day] = [
      ["America/Sao_Paulo", 2018, 10, 4], ["America/New_York", 2026, 2, 8],
      ["America/New_York", 2026, 10, 1], ["Australia/Lord_Howe", 2025, 9, 5],
      ["Asia/Kathmandu", 2024, 1, 29],
    ][trial % 5];
    process.env.TZ = zone;
    const key = date => [date.getFullYear(), String(date.getMonth()+1).padStart(2,"0"), String(date.getDate()).padStart(2,"0")].join("-");
    const end = new Date(year, month, day + (trial < 5 ? 0 : draw(30)), 12);
    const start = new Date(year, month, day - draw(30), 12);
    const { from, to } = dateBounds(key(start), key(end));
    assert.equal(key(new Date(from)), key(start));
    assert.notEqual(key(new Date(from - 1)), key(start));
    assert.equal(key(new Date(to - 1)), key(end));
    assert.notEqual(key(new Date(to)), key(end));
  } finally {
    if (prev == null) delete process.env.TZ;
    else process.env.TZ = prev;
  }
});

property("only live unmasked favorites expose labels or alias hits", (draw, bits) => {
  const c = { alias:"label", match:{field:"alias"}, pinned:!!(bits & 1), masked:!!(bits & 2),
    kind: bits & 4 ? "sensitive" : "text", deleted_at:[undefined,0,draw(100)+1][bits >> 3] };
  assert.equal(favoriteName(c), bits === 1 ? c.alias : null);
  assert.equal(excerptFor(c), bits === 1 ? c.match : null);
}, 24);

property("image copy follows selection and requires an actual image extension", async (draw, trial) => {
  const files = ["folder.png/report", "png", ".jpg", "C:\\tmp\\PNG", "a.png.exe", "图.JPEG", "x.y.webp"];
  const index = trial % (files.length + 2) - 1;
  const success = !!draw(2), calls = [];
  const result = await copySelected(files, index, async i => { calls.push(i); return success; });
  const image = [5,6].includes(index);
  assert.deepEqual(calls, image ? [index] : []);
  assert.equal(result, image && success);
});

property("table hints respect the native byte budget and reject control and formula cells", (draw, trial) => {
  const columns = 2 + draw(63);
  const cells = Array(columns).fill("中");
  const i = draw(columns);
  assert.deepEqual(sheetShape(cells.join("\t")), { rows:1, columns });
  cells[i] = ["  =1", "+1", "-1", "@f", "a\rb", "a\u007fb", "a\u0085b", '"x"'][trial % 8];
  assert.equal(sheetShape(cells.join("\t")), null);
  assert.equal(sheetShape("🙂".repeat(16384) + "\tx"), null);
});

property("phone actions reject credentials, bidi controls and service codes", (draw, trial) => {
  const digits = String(1000000 + draw(9000000));
  const bidi = String.fromCodePoint(0x202a + trial % 5);
  for (const text of ["tel:*" + digits, digits + "#", "a@b.test?cc=" + digits,
    "https://" + digits + "@example.org", "https://example.org/" + bidi + digits]) {
    assert.equal(phoneDestination(text), null);
  }
  assert.equal(phoneDestination("+" + digits), "tel:+" + digits);
});

property("queue and filing keep only eligible explicit versions through edits and retries", draw => {
  let queue = [], selection = [];
  const expected = new Set(), clips = [];
  for (let i = 0; i < 40; i++) {
    const id = String(i);
    const clip = { id, kind:"text", preview:"body", last_seen_at:draw(20), copy_count:1, masked:!draw(4) };
    queue = addToQueue(addToQueue(queue, clip), clip);
    selection = toggleFiling(selection, clip);
    if (!clip.masked && expected.size < 20) expected.add(id);
    const change = [{}, {masked:true,preview:"hidden"}, {copy_count:2}, {pinned:true}, {expires_at:0}][draw(5)];
    clips.unshift({...clip, ...change});
  }
  assert.deepEqual(queue, [...expected]);
  assert.deepEqual(selection.map(c => c.id), queue);
  const moved = moveInQueue(queue, draw(22), draw(2) ? 1 : -1);
  assert.deepEqual(new Set(moved), expected);
  assert.deepEqual(completeNext(moved, moved[0], "copiedOnly"), moved);
  assert.deepEqual(completeNext(moved, moved[1], "pasted"), moved);
  assert.deepEqual(completeNext(moved, moved[0], "pasted"), moved.slice(1));
  const rows = reviewFiling(selection, clips);
  assert.ok(!JSON.stringify(rows).includes("hidden"));
  const eligible = clips.filter(c => expected.has(c.id) && !c.masked && !c.pinned && c.copy_count === 1 && c.expires_at == null).reverse();
  assert.deepEqual(rows.flatMap(r => r.version ? [r.version] : []), eligible.map(c => [c.id, c.last_seen_at, 1]));
  const filed = eligible.filter(() => draw(2)).map(c => c.id);
  assert.deepEqual(retrySelection(filingResult(rows, filed)), queue.filter(id => !filed.includes(id)).map(id => ({ id })));
});

property("connection changes cannot hide local pending work or a sequence gap", draw => {
  const status = { last_seq:draw(100), head_seq:draw(100), outbox:draw(2), pending_images:draw(2) };
  const {gap,pending} = syncProgress(status);
  assert.equal(gap + status.last_seq, Math.max(status.last_seq, status.head_seq));
  assert.equal(pending, !!(status.outbox || status.pending_images || status.last_seq < status.head_seq));
  assert.deepEqual(syncProgress({...status, connected:true}), {gap,pending});
});
