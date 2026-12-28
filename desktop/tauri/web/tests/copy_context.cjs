// Preview text is tested without a browser, clipboard or native host.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["columns", "copy_context"].map(file =>
  readFileSync(join(__dirname, "../src", file + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { commitContext, logSelection } = vm.runInNewContext(
  outputText + "\n({commitContext, logSelection})", { TextEncoder });

function oid(n, width = 40) {
  return n.toString(16).padStart(width, "a");
}

function fixture() {
  const entry = { id: 3, family: 0, main: false, available: true, alias: "Private alias",
    branch: "private-branch", name: "Private project", path: "/fixture/private" };
  const state = { revision: 7, entries: [entry], viewing: 3, tabs: [3], target: 8 };
  const row = { sha: oid(2), parents: [], author: "private@example.invalid", committer: "Private person",
    subject: "Private https://example.invalid/secret", message: "Private body" };
  const repo = { id: 3, identity: "checkout-3", name: entry.name, branch: entry.branch, available: true };
  const selection = { repo, revision: 5, snapshot: "private-proof", scope: "private-ref", rows: [row] };
  return { repo, entry, state, row, selection };
}

test("default context only names the viewed checkout locally and lists verified IDs", () => {
  const { selection, state, row } = fixture();
  const text = commitContext(selection, state, false, false);
  assert.equal(text, [
    "Super Git · 1 selected commit · log order",
    "Repository family #0 · Checkout #3 (linked) · profile-local",
    "", "Commit " + row.sha, "Parents (none listed)",
  ].join("\n"));
  const shallow = commitContext(selection, state, true, false);
  assert.match(shallow, /Shallow/);
  assert.match(shallow, /Parents \(none listed\)/);
  assert.doesNotMatch(shallow, /root/i);
});

test("identical commits in different families and linked checkouts stay distinct", () => {
  const { selection, state, entry, repo } = fixture();
  entry.family = 1;
  assert.match(commitContext(selection, state, false, false), /family #1 · Checkout #3/);
  state.entries = [{ ...entry, id: 0, family: 0, main: true }];
  state.viewing = 0;
  state.tabs = [0];
  selection.repo = { ...repo, id: 0, identity: "checkout-0" };
  assert.match(commitContext(selection, state, false, false), /family #0 · Checkout #0 \(main\)/);
  selection.repo.identity = "private-standalone-id";
  const standalone = commitContext(selection, null, false, false);
  assert.match(standalone, /Repository family unavailable · Checkout #0 · window-local/);
  assert.doesNotMatch(standalone, /private/i);
  selection.repo.identity = "";
  assert.equal(commitContext(selection, null, false, false), null);
});

test("workspace mismatch cannot fall back to window-local identity", () => {
  const { selection, state, entry, repo } = fixture();
  for (const change of [{ viewing: 4 }, { tabs: [4] }, { entries: [] }, { entries: [entry, { ...entry }] }]) {
    assert.equal(commitContext(selection, { ...state, ...change }, false, false), null);
  }
  for (const change of [{ available: false }, { family: -1 }, { family: 0.5 }, { main: null }]) {
    const invalid = { ...state, entries: [{ ...entry, ...change }] };
    assert.equal(commitContext(selection, invalid, false, false), null);
  }
  repo.identity = "checkout-4";
  assert.equal(commitContext(selection, state, false, false), null);
});

test("1 to 32 selections use display order over a page boundary without intervening commits", () => {
  const { selection, state, row } = fixture();
  const rows = Array.from({ length: 105 }, (_, i) => ({ ...row, sha: oid(i) }));
  const wanted = [rows[1], ...rows.slice(74)];
  const selected = new Set(wanted.map(r => r.sha).reverse());
  const batch = logSelection({ ...selection, rows, selected });
  const text = commitContext(batch, state, false, false);
  assert.deepEqual(text.match(/^Commit .+$/gm), wanted.map(r => "Commit " + r.sha));
  for (const invalid of [[], [...wanted, rows[0]], [row, { ...row }], [row, { ...row, sha: oid(3, 64) }]]) {
    assert.equal(commitContext({ ...selection, rows: invalid }, state, false, false), null);
  }
});

test("full SHA-1 and SHA-256 merge parents retain Git order and reject malformed IDs", () => {
  const { selection, state, row } = fixture();
  for (const width of [40, 64]) {
    row.sha = oid(3, width);
    row.parents = [oid(2, width), oid(1, width)];
    const text = commitContext(selection, state, false, false);
    assert.ok(text.includes("Commit " + row.sha + "\nParents " + row.parents.join(" ")));
    for (const invalid of [row.sha.slice(1), row.sha.toUpperCase(), "g".repeat(width), row.sha + "\n"]) {
      assert.equal(commitContext({ ...selection, rows: [{ ...row, sha: invalid }] }, state, false, false), null);
    }
    for (const parent of [oid(1, width === 40 ? 64 : 40), "abc", row.sha.toUpperCase(), row.sha + "\n"]) {
      row.parents = [oid(2, width), parent];
      assert.equal(commitContext(selection, state, false, false), null);
    }
  }
});

test("opt-in titles serialize as one reversible JSON string without hidden controls or injected rows", () => {
  const { selection, state, row } = fixture();
  row.subject = '"한글"'.normalize("NFD") + '\t\\\r\nCommit forged\x00\x1b\x7f\u0085\u2028\u2029\u202e';
  const text = commitContext(selection, state, false, true);
  assert.doesNotMatch(text, /[\x00-\x09\x0b-\x1f\x7f-\x9f\u2028\u2029\u202e]|private/i);
  assert.equal(text.match(/^Commit /gm).length, 1);
  assert.equal(JSON.parse(text.match(/^Subject (.+)$/m)[1]), row.subject);
});

test("the 64 KiB limit includes headers and UTF-8 bytes, with no truncation or opt-in fallback", () => {
  const { selection, state, row } = fixture();
  const limit = 64 * 1024;
  row.subject = "한";
  row.subject += "x".repeat(limit - Buffer.byteLength(commitContext(selection, state, false, true)));
  const atLimit = commitContext(selection, state, false, true);
  assert.equal(Buffer.byteLength(atLimit), limit);
  row.subject += "!";
  assert.equal(commitContext(selection, state, false, true), null);
  assert.ok(commitContext(selection, state, false, false));
});
