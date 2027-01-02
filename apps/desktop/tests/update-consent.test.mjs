import assert from "node:assert/strict";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const src = fileURLToPath(new URL("../src/", import.meta.url));

// Follow the UI entry point and IPC command separately. Reject passing the
// installer around as a callback (e.g. .then(installUpdate) on startup).
function inspect(file) {
  const clicks = [];
  const violations = [];
  function visit(node) {
    if (ts.isIdentifier(node) && node.text === "installUpdate") {
      const parent = node.parent;
      if (ts.isImportSpecifier(parent) && !parent.propertyName) return;
      if (ts.isFunctionDeclaration(parent) && parent.name === node) return;
      const handler = ts.findAncestor(parent, ts.isFunctionLike);
      if (
        ts.isCallExpression(parent) && parent.expression === node &&
        handler && ts.isArrowFunction(handler) &&
        ts.isJsxExpression(handler.parent) &&
        ts.isJsxAttribute(handler.parent.parent) &&
        handler.parent.parent.name.getText() === "onClick"
      ) {
        clicks.push(node);
      } else {
        violations.push("installUpdate must be called from an explicit click handler");
      }
    }
    if (ts.isStringLiteralLike(node) && node.text === "update_install" && !ts.isCaseClause(node.parent)) {
      const fn = ts.findAncestor(node, ts.isFunctionLike);
      if (!fn || !ts.isFunctionDeclaration(fn) || fn.name?.text !== "installUpdate") {
        violations.push("update_install must only be sent by installUpdate");
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(file);
  return { clicks, violations };
}

function parse(path, source) {
  return ts.createSourceFile(path, source, ts.ScriptTarget.Latest, true);
}

test("desktop update installation requires a click", () => {
  let clicks = 0;
  for (const path of ts.sys.readDirectory(src, [".tsx", ".ts"])) {
    const result = inspect(parse(path, ts.sys.readFile(path)));
    assert.deepEqual(result.violations, [], path);
    clicks += result.clicks.length;
  }
  assert.ok(clicks > 0, "missing install button");
});

test("reject automatic installs, callback escapes, and direct IPC bypasses", () => {
  for (const source of [
    "useEffect(() => installUpdate(), []);",
    "checkForUpdates().then(installUpdate);",
    'invoke("update_install");',
    "<Button onClick={installUpdate()} />",
    'import { installUpdate as run } from "./updates"; run();',
  ]) {
    assert.ok(inspect(parse("example.tsx", source)).violations.length, source);
  }
});
