const { test } = require("node:test");
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");

const ui = { window: { addEventListener() {} } };
vm.runInNewContext(readFileSync(join(__dirname, "dist/app.js"), "utf8"), ui);
Object.assign(ui, ui.BranchTable);
const row = {
  branch: "topic/1", upstream: null, sha: "ab".repeat(20), subject: "별빛 정원",
  committedAt: "2025-02-02T01:00:00+09:00", authoredAt: "2025-02-01T15:00:00+00:00",
  path: null, status: "none", merged: false, main: false, locked: false,
};
const main = {
  ...row, branch: "main", path: "/fixture/Primary", upstream: "refs/remotes/local/main",
  subject: "Cross midnight", main: true, merged: true, sha: "cd".repeat(20), status: "dirty",
  committedAt: "2025-02-01T11:00:00-07:00", authoredAt: "2025-02-02T01:00:00+11:00",
};
const detached = { ...row, branch: "", path: "/fixture/별빛 Bay", status: "unknown", merged: null };
const moved = { ...main, main: false, branch: "topic/2", status: "unavailable", path: "/fixture/Old" };
const rows = [row, main, detached, moved];
const order = { column: "committedAt", descending: true };

test("orders UTC instants rather than local clocks and preserves equal-time order", () => {
  const sorted = ui.visibleRows(rows, "all", "", order);
  assert.deepEqual(sorted, [main, moved, row, detached]);
  assert.deepEqual(rows, [row, main, detached, moved]);
  assert.equal(ui.utc(row.committedAt), "2025-02-01 16:00:00");
  assert.equal(ui.utc(main.committedAt), "2025-02-01 18:00:00");
});

test("authorship and commit dates can tell opposite stories", () => {
  assert.deepEqual(ui.visibleRows(rows, "all", "", { ...order, column: "authoredAt" }), [row, detached, main, moved]);
  assert.deepEqual(ui.visibleRows(rows, "all", "", { ...order, descending: false }), [row, detached, main, moved]);
});

test("missing values are never sorted as a known date or a reachability answer", () => {
  const missing = { ...row, committedAt: "" };
  for (const descending of [true, false]) {
    assert.equal(ui.visibleRows([missing, row], "all", "", { ...order, descending })[1], missing);
    assert.equal(ui.visibleRows(rows, "all", "", { column: "merged", descending })[3], detached);
  }
  assert.equal(ui.cellValue(detached, "merged"), "Unknown");
  assert.equal(ui.utc(""), "Unknown");
});

test("worktrees retain detached, unavailable and dirty checkouts", () => {
  assert.deepEqual(ui.visibleRows(rows, "worktrees", "", order), [main, moved, detached]);
  assert.deepEqual(ui.visibleRows(rows, "branches", "", order), [main, moved, row]);
  assert.equal(ui.cellValue(moved, "status"), "Unavailable");
  assert.equal(ui.cellValue(detached, "status"), "Unknown");
  assert.equal(ui.cellValue(row, "status"), "No worktree");
  assert.equal(ui.cellValue({ ...main, locked: true }, "status"), "Dirty · Locked");
});

test("full object IDs are searchable and do not conflate detached with branch", () => {
  const matches = ui.visibleRows(rows, "all", row.sha.toUpperCase(), order);
  assert.deepEqual(matches, [row, detached]);
  assert.equal(matches[0], row);
  assert.equal(matches[1], detached);
  assert.equal(ui.visibleRows(rows, "branches", "Detached HEAD", order).length, 0);
});

test("matches paths, subjects, refs and branch names literally, preserving source", () => {
  assert.deepEqual(ui.visibleRows(rows, "all", "PRIMARY", order), [main]);
  assert.deepEqual(ui.visibleRows(rows, "all", "별빛 정원".normalize("NFD"), order), [row, detached]);
  assert.deepEqual(ui.visibleRows(rows, "worktrees", "refs/remotes", order), [main, moved]);
  assert.deepEqual(ui.visibleRows(rows, "all", "topic/2", order), [moved]);
  assert.deepEqual(ui.visibleRows(rows, "all", ".*", order), []);
  assert.equal(detached.subject, "별빛 정원");
});

test("does not truncate after one hundred rows", () => {
  const many = Array.from({ length: 128 }, (_, i) => ({ ...row, branch: "branch-" + String(i).padStart(3, "0") }));
  assert.deepEqual(ui.visibleRows(many, "all", "", order), many);
  assert.deepEqual(ui.visibleRows(many, "all", "branch-127", order), [many[127]]);
});
