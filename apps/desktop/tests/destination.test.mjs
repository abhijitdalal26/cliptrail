import test from "node:test";
import assert from "node:assert/strict";
import { sheetShape, phoneDestination } from "../src/lib/preview.ts";
test("phone actions require explicit safe destinations", () => {
  for (const bad of ["intent://test", "javascript:alert(1)", "tel:*123#", "https://good.example@evil.example", "a@b.com?bcc=test", "1234", "file:///secret"]) {
    assert.equal(phoneDestination(bad), null);
  }
  assert.equal(phoneDestination("+12345678901"), "tel:+12345678901");
  assert.equal(phoneDestination("a@b.example"), "mailto:a@b.example");
  assert.equal(phoneDestination("https://example.org"), "https://example.org/");
});

test("only bounded rectangular selections get tabular hints", () => {
  assert.deepEqual(sheetShape("हिंदी\t中文\r\nمرحبا\tworld\r\n"),{rows:2,columns:2});
  for (const text of ["text","a\tb\nc",'"a\tb"\tc',"a\tb\n".repeat(501)]) assert.equal(sheetShape(text),null);
});
