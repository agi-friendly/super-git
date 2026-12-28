// Replay the log model with bounded native replies. Checkout grants and disk
// persistence have their own tests outside the renderer.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["graph", "history"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const model = new vm.Script(outputText + "\nLogHistory");
const sha = i => (i + 1).toString(16).padStart(40, "0");
const repo = id => ({ id, identity: String(id + 1).repeat(64), name: "Map", available: true });
const scope = "refs/heads/별빛";
const saved = (offset, first) => ({ offset, first, pixel: 4.5, sha: sha(offset), scope });

function page({ repo: id, scope, offset, mode }) {
  const total = 1001;
  const next = offset + 100 < total ? offset + 100 : null;
  const parents = i => i + 1 === total ? [] : [sha(i + 1)];
  return {
    repo: id, identity: repo(id).identity, scope, snapshot: "a".repeat(64),
    head: sha(0), branch: "main", shallow: false, offset,
    total: mode === "page" ? null : total,
    lanes: !offset ? [] : mode === "page" ? null : [sha(offset)],
    commits: Array.from({ length: Math.min(100, total - offset) }, (_, i) => ({
      sha: sha(offset + i), parents: parents(offset + i),
      author: "Riley", committer: "Rob", subject: "Subject " + (offset + i),
    })),
    next, next_sha: next === null ? null : sha(next),
    next_parents: next === null ? null : parents(next),
    refs: offset ? [] : [{ name: scope, tip: sha(995) }],
  };
}

function fixture(reply = value => value) {
  const calls = [], cancelled = [], published = [];
  const sg = {
    async read(generation, request) {
      calls.push({ generation, ...request });
      return reply(page(request), request);
    },
    async cancel(generation) { cancelled.push(generation); },
  };
  const LogHistory = model.runInNewContext({ window: { sg } });
  let scroll = 0;
  const h = new LogHistory(top => {
    if (top !== undefined) scroll = top;
    if (h.active >= 0) published.push(h.rows[h.active].sha);
  }, () => scroll, () => 300);
  return {
    h, calls, cancelled, published,
    top: () => h.offset * 30 + scroll,
    scrollTo: top => { scroll = top; },
    requests: () => calls.map(c => [c.mode, c.offset]),
  };
}

test("restore a moved SHA on the first page without ever selecting its old row number", async () => {
  const { h, requests, top, published } = fixture();
  await h.open(repo(0), scope, { ...saved(17, 15), sha: sha(19) });
  assert.deepEqual(requests(), [["page", 0]]);
  assert.deepEqual(published, [sha(19)]);
  assert.equal(top(), 17 * 30 + 4.5);
});

test("a witnessed SHA shifted over a page seam is selected only after the full row arrives", async () => {
  const { h, requests, top, published } = fixture();
  await h.open(repo(0), scope, { ...saved(599, 593), sha: sha(600) });
  assert.deepEqual(requests(), [["page", 0], ["restore", 500], ["page", 600]]);
  assert.deepEqual(published, [sha(600)]);
  assert.equal(top(), 594 * 30 + 4.5);
});

test("restore the verified window directly, retain ref search, range anchor and jump return", async () => {
  const { h, calls, top, requests, published } = fixture();
  await h.open(repo(0), scope, saved(995, 989));
  assert.deepEqual(requests(), [["page", 0], ["restore", 900]]);
  assert.equal(calls[1].snapshot, h.snapshot);
  assert.equal(calls[1].scope, scope);
  assert.deepEqual(published, [sha(995)]);
  assert.equal(h.matches(h.active, scope), true);
  assert.equal(h.total, 1001);
  assert.equal(top(), 989 * 30 + 4.5);
  h.select(h.active + 1, true);
  await h.newest();
  await h.back();
  assert.equal(top(), 989 * 30 + 4.5);
  assert.deepEqual([...h.selected], [sha(995), sha(996)]);
});

for (const [offset, first, expected] of [
  [100, 96, [["page", 0], ["restore", 100]]],
  [101, 98, [["page", 0], ["restore", 100]]],
  [1000, 990, [["page", 0], ["restore", 1000], ["window", 900]]],
  [995, 990, [["page", 0], ["restore", 900], ["page", 1000]]],
  [599, 594, [["page", 0], ["restore", 500], ["page", 600]]],
  [98, 97, [["page", 0], ["page", 100]]],
]) {
  test("restore rows across a viewport boundary at " + offset, async () => {
    const { h, requests, top, published } = fixture();
    await h.open(repo(0), scope, saved(offset, first));
    assert.deepEqual(requests(), expected);
    assert.deepEqual(published, [sha(offset)]);
    assert.equal(top(), first * 30 + 4.5);
    assert.equal(h.graph[h.active].incoming, 1);
    assert.equal(h.offset + h.active, offset);
  });
}

test("a distant viewport cannot trigger a scan of unrelated pages", async () => {
  const { h, calls } = fixture();
  await h.open(repo(0), scope, saved(995, 15));
  assert.deepEqual([...h.selected], [sha(995)]);
  assert.equal(calls.length, 2);
  assert.match(h.message, /outside the loaded pages/);
});

test("missing SHA or invalid hint leaves no selection and never falls back to HEAD", async () => {
  for (const values of [{ sha: sha(1100) }, { sha: "abc" }, { scope: "ALL" },
    { offset: -1 }, { offset: 200000 }, { first: 5.5 }, { pixel: NaN }, { pixel: 30 }]) {
    const { h, calls, published } = fixture();
    await h.open(repo(0), scope, { ...saved(995, 990), ...values });
    assert.equal(calls.length, values.sha === sha(1100) ? 2 : 1);
    assert.deepEqual(published, []);
    assert.equal(h.scope, scope);
    assert.equal(h.active, -1);
    assert.equal(h.selected.size, 0);
    assert.match(h.message, /Choose a commit/);
  }
});

test("refuse drift, native denial and broken graph seams without publishing a placeholder", async () => {
  for (const change of [
    p => { p.identity = repo(1).identity; },
    p => { p.scope = "HEAD"; },
    p => { p.snapshot = "b".repeat(64); },
    p => { p.offset = 100; },
    p => { p.lanes = null; },
    (p, request) => { if (request.mode === "window") p.next_sha = sha(0); },
    () => { throw "Checkout unavailable."; },
  ]) {
    const { h, published } = fixture((p, request) => {
      if (request.snapshot) change(p, request);
      return p;
    });
    await h.open(repo(0), scope, saved(1000, 990));
    assert.ok(h.error);
    assert.deepEqual(published, []);
    assert.equal(h.selected.size, 0);
    assert.equal(h.offset, 0);
    assert.equal(h.busy, false);
  }
});

for (const action of ["cancel", "select", "switch", "search", "scroll"]) {
  test("late restore cannot overwrite " + action, async () => {
    let release, started;
    const waiting = new Promise(resolve => { started = resolve; });
    const { h, calls, cancelled, published, scrollTo, top } = fixture((p, request) => {
      if (request.mode !== "restore") return p;
      return new Promise((resolve, reject) => {
        release = () => action === "switch" ? reject("late error") : resolve(p);
        started();
      });
    });
    const opening = h.open(repo(0), scope, saved(995, 990));
    await waiting;
    assert.deepEqual(published, []);
    if (action === "cancel") h.cancel();
    if (action === "select") h.select(17);
    if (action === "switch") await h.open(repo(1));
    if (action === "search") h.clearSearch();
    if (action === "scroll") scrollTo(275);
    release();
    await opening;
    assert.equal(h.error, "");
    assert.equal(h.busy, false);
    assert.equal(h.repo.id, action === "switch" ? 1 : 0);
    assert.deepEqual(cancelled, action === "scroll" ? [] : [calls[1].generation]);
    assert.equal(top(), action === "scroll" ? 275 : 0);
    assert.deepEqual(published, action === "select" ? [sha(17)] : action === "switch" ? [sha(0)] : []);
  });
}
