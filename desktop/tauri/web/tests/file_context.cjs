// Exercise only the reviewed plain text. No browser or clipboard is present.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["history", "copy_context"].map(file =>
  readFileSync(join(__dirname, "../src", file + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { fileContext } = vm.runInNewContext(outputText + "\n({fileContext})", { TextEncoder });

function fixture() {
  const entry = { id: 3, family: 1, main: false, available: true, alias: "Atlas",
    name: "Private folder", path: "/fixture/private", branch: "private-branch" };
  const state = { revision: 7, viewing: 3, tabs: [3, 8], target: 8,
    entries: [entry, { ...entry, id: 8, family: 2, path: "/fixture/other" }] };
  const repo = { id: 3, identity: "checkout-3", available: true, name: entry.name };
  const row = { sha: "a".repeat(40), parents: ["b".repeat(40), "c".repeat(40)],
    subject: "Private subject", author: "private@example.invalid" };
  const selection = { repo, revision: 1, scope: "HEAD", snapshot: "private-proof", rows: [row] };
  const details = { ...row, parents: [...row.parents], verified: false, message: "Private body",
    patch: "Private patch", files: [
      { status: "D", path: "a/map.txt" }, { status: "A", path: "b/map.txt" },
      { status: "T", path: "docs/한글.md" }, { status: "M", path: "private.txt" },
    ] };
  const files = { details, indices: [2, 0, 1], current: () => true };
  const preview = (subject = false, label = false) => fileContext(selection, state, false, files, subject, label);
  return { entry, state, row, selection, details, files, preview };
}

test("only selected paths appear in first-parent Details order, without inferring a rename", () => {
  const { files, row, preview } = fixture();
  const text = preview();
  assert.match(text, /family #1 · Checkout #3 \(linked\)/);
  assert.ok(text.includes("Commit " + row.sha + "\nParents " + row.parents.join(" ")));
  assert.ok(text.split("\n").includes("Base " + row.parents[0]));
  assert.ok(text.endsWith('Changed paths 3\nD "a/map.txt"\nA "b/map.txt"\nT "docs/한글.md"'));
  assert.doesNotMatch(text, /private|atlas|fixture|repository label|subject /i);
  assert.deepEqual(files.indices, [2, 0, 1]);
});

test("a standalone SHA-256 root uses the empty tree and a window-local identity", () => {
  const { selection, row, details, files } = fixture();
  row.sha = details.sha = "f".repeat(64);
  row.parents = details.parents = [];
  files.indices = [1];
  const text = fileContext(selection, null, false, files, false, false);
  assert.match(text, /Checkout #3 · window-local/);
  assert.ok(text.includes("Commit " + row.sha));
  assert.match(text, /^Base empty tree$/m);
  assert.ok(text.endsWith('Changed paths 1\nA "b/map.txt"'));
});

test("subject and label are separate opt-ins, even with the same alias in another family", () => {
  const { entry, preview } = fixture();
  const subject = preview(true, false);
  assert.match(subject, /^Subject "Private subject"$/m);
  assert.doesNotMatch(subject, /Atlas|folder|patch|body|@|fixture/i);
  const alias = preview(false, true);
  assert.match(alias, /^Repository label "Atlas"$/m);
  assert.doesNotMatch(alias, /private|fixture/i);
  entry.alias = null;
  assert.match(preview(false, true), /^Repository label "Private folder"$/m);
  for (const value of ["dir/repo", "dir\\repo", "C:repo", "name@example.invalid"]) {
    entry.alias = value;
    assert.equal(preview(false, true), null, value);
    assert.ok(preview());
  }
});

test("path quoting preserves exact Unicode and prevents embedded lines or hidden controls", () => {
  const { details, files, preview } = fixture();
  const path = '한글/"test"\t\r\nD "forged"\x1b\x7f\u0085\u2028\u2029\u202e'.normalize("NFD");
  details.files[3].path = path;
  files.indices = [3];
  const text = preview();
  assert.doesNotMatch(text, /[\x00-\x09\x0b-\x1f\x7f-\x9f\u2028\u2029\u202e]|^D /m);
  assert.equal(JSON.parse(text.match(/^M (.+)$/m)[1]), path);
});

test("an expired file selection or a different checkout cannot reuse the same commit", () => {
  const { state, files, preview, selection, row } = fixture();
  let live = true;
  files.current = () => live;
  assert.ok(preview());
  live = false;
  assert.equal(preview(), null);
  live = true;
  state.viewing = 8;
  assert.equal(preview(), null);
  state.viewing = 3;
  selection.rows.push({ ...row, sha: "d".repeat(40) });
  assert.equal(preview(), null);
});

test("commit, all ordered parents and ordinary Details provenance must match", () => {
  const { row, details, files, preview } = fixture();
  for (const change of [
    { sha: "f".repeat(40) }, { parents: [row.parents[0]] }, { parents: [...row.parents].reverse() },
    { parents: [row.parents[0], "f".repeat(40)] }, { verified: true }, { verified: undefined },
    { subject: "Another title" },
  ]) {
    files.details = { ...details, ...change };
    assert.equal(preview(true), null);
  }
});

test("invalid paths, ambiguous rows and unsupported status codes reject the entire selection", () => {
  const { details, preview } = fixture();
  for (const path of ["", ".", "..", "/file", "C:file", "a\\file", "a/./file", "a/../file",
    "a//file", "a/", "a/fi\0le", "a/map.txt"]) {
    details.files[1] = { status: "A", path };
    assert.equal(preview(), null, path);
  }
  for (const status of ["R100", "C100", "U", "MM", "A\n", ""]) {
    details.files[1] = { status, path: "b/map.txt" };
    assert.equal(preview(), null, status);
  }
});

test("selection is bounded to 1–32 distinct in-range indices", () => {
  const { details, files, preview } = fixture();
  details.files = Array.from({ length: 33 }, (_, i) => ({ status: "M", path: i + ".txt" }));
  const all = details.files.map((_, i) => i);
  files.indices = all.slice(1);
  assert.match(preview(), /^Changed paths 32$/m);
  for (const indices of [[], [0, 0], [-1], [33], [0.5], ["1"], all]) {
    files.indices = indices;
    assert.equal(preview(), null);
  }
});

test("the aggregate UTF-8 limit includes quoted paths, label and subject", () => {
  const { row, details, preview } = fixture();
  const limit = 64 * 1024;
  row.subject = details.subject = "한";
  const remaining = limit - Buffer.byteLength(preview(true, true));
  row.subject = details.subject = row.subject + "x".repeat(remaining);
  assert.equal(Buffer.byteLength(preview(true, true)), limit);
  details.files[0].path += "!";
  assert.equal(preview(true, true), null);
  assert.ok(preview(true, false));
});
