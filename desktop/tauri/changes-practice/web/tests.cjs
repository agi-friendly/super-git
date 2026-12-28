const { test } = require("node:test");
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("../../web/node_modules/typescript");

const source = readFileSync(join(__dirname, "model.ts"), "utf8");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { validStatus, hasSide, matches, stateLabel, fileTitle, Comparisons } = vm.runInNewContext(
  outputText + "\n({ validStatus, hasSide, matches, stateLabel, fileTitle, Comparisons })"
);

function row(xy, path, original = null) {
  return { path, original, index: xy[0], worktree: xy[1], conflict: false };
}
const changes = ["MM", "M ", " M", " M", " M", " D", "??"].map((xy, i) => row(xy, "file" + i));
const rename = row("R ", "after.txt", "before.txt");
const list = { branch: "main", check: false, snapshot: "one", head: "a".repeat(40), rows: [...changes, rename] };
const request = { snapshot: list.snapshot, row: 0, side: "staged" };

test("unknown or incomplete status never produces a clean checkout", () => {
  assert.equal(validStatus(list), true);
  for (const bad of [null, { ...list, rows: [] }, { ...list, head: "abc" }, { ...list, snapshot: "" },
    { ...list, rows: [...changes, changes[0]] }, { ...list, rows: [...changes, row("R ", "after.txt")] },
    { ...list, rows: [...changes, row("U ", "other")] }, { ...list, rows: [...changes, { ...rename, conflict: true }] }]) {
    assert.equal(validStatus(bad), false);
  }
});

test("MM keeps both comparisons and untracked paths have no staged side", () => {
  assert.equal(stateLabel(changes[0]), "MM · Staged + unstaged");
  assert.equal(list.rows.filter(file => hasSide(file, "staged")).length, 3);
  assert.equal(list.rows.filter(file => hasSide(file, "unstaged")).length, 6);
  assert.equal(matches(changes[6], "staged", ""), false);
  assert.equal(matches(changes[6], "unstaged", ""), true);
});

test("path lookup includes a rename origin and matches NFC/NFD without rewriting display bytes", () => {
  const path = "문서/한글 파일.txt".normalize("NFD");
  assert.equal(matches(row("??", path), "all", "한글"), true);
  assert.equal(fileTitle(row("??", path)), path);
  assert.equal(matches(rename, "staged", "BEFORE"), true);
  assert.equal(fileTitle(rename), "before.txt → after.txt");
  assert.equal(fileTitle(row(" M", "a\n\u202e<script>")), "a\\u000a\\u202e<script>");
});

test("mismatched responses, missing patches and rejected requests publish only unknown", async () => {
  const state = new Comparisons();
  const seen = [];
  for (const change of [{ snapshot: "old" }, { row: 1 }, { side: "unstaged" }, { patch: "" }]) {
    await state.read(request, async () => ({ ...request, patch: "wrong", ...change }), value => seen.push(value));
  }
  await state.read(request, async () => { throw Error("private"); }, value => seen.push(value));
  assert.deepEqual(seen, [null, null, null, null, null]);
});

test("late successes and failures cannot overwrite a newer identical selection", async () => {
  const state = new Comparisons();
  const seen = [];
  const publish = value => seen.push(value);
  let done, fail;
  const old = state.read({ ...request }, () => new Promise(resolve => { done = resolve; }), publish);
  const late = state.read({ ...request }, () => new Promise((_, reject) => { fail = reject; }), publish);
  await state.read({ ...request }, async () => ({ ...request, patch: "latest" }), publish);
  done({ ...request, patch: "stale" });
  fail(new Error("late failure"));
  await Promise.all([old, late]);
  assert.deepEqual(seen, ["latest"]);
});

test("a hidden selection or refresh invalidates in-flight work even if native completed", async () => {
  const state = new Comparisons();
  const pending = state.read(request, async () => ({ ...request, patch: "old" }), () => assert.fail("published"));
  state.clear();
  await pending;
});

test("the bundled webview uses fixed IPC names and only text rendering", () => {
  const js = readFileSync(join(__dirname, "dist/app.js"), "utf8");
  assert.deepEqual([...js.matchAll(/\.invoke\("(\w+)"/g)].map(match => match[1]).sort(),
    ["compare", "report", "status"]);
  assert.doesNotMatch(js, /innerHTML|outerHTML|insertAdjacentHTML|document\.write|eval\(|fetch\(|\.location/);
});
