// Replay the production model in memory. Native Git reads and physical IME
// behavior have separate acceptance checks and cannot be proven by this test.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["ime", "graph", "history"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const model = new vm.Script(outputText + "\n({ LogHistory, graphFrontier, SearchImeGuard, bindSearch })");

const sha = i => (i + 1).toString(16).padStart(40, "0");
const total = 1250;
const korean = "한글 검색";
const ref = "refs/tags/" + "한글".normalize("NFD");
const repo = id => ({ id, name: "Map", identity: String(id + 1).repeat(64), available: true });

// Two parents cross the 100/101 seam. The second parent occurs first in
// traversal order, and both sides meet at the same ancestor.
function commit(i) {
  let parents = i + 1 < total ? [sha(i + 1)] : [];
  if (i === 99) parents = [sha(101), sha(100)];
  if (i === 100) parents = [sha(102)];
  return {
    sha: sha(i), parents, author: "Riley", committer: "Robin",
    subject: i === 237 ? korean : "Commit " + i,
  };
}

function page(request) {
  const offset = request.mode === "oldest" ? 1200 : request.offset;
  const next = offset + 100 < total ? offset + 100 : null;
  const lanes = offset === 100 ? [sha(101), sha(100)] : offset ? [sha(offset)] : [];
  return {
    repo: request.repo, identity: repo(request.repo).identity, scope: request.scope,
    snapshot: request.scope === "HEAD" ? "a".repeat(64) : "b".repeat(64),
    branch: "main", head: sha(0), shallow: false, offset,
    total: request.mode === "page" ? null : total,
    lanes: request.mode === "page" && offset ? null : lanes,
    commits: Array.from({ length: Math.min(100, total - offset) }, (_, i) => commit(offset + i)),
    next, next_sha: next === null ? null : sha(next),
    next_parents: next === null ? null : commit(next).parents,
    refs: [{ name: ref, tip: sha(237) }],
  };
}

function fixture() {
  const calls = [], cancelled = [];
  const sg = {
    async read(generation, request) {
      calls.push({ generation, ...request });
      return sg.reply(page(request));
    },
    async cancel(generation) { cancelled.push(generation); },
    reply: result => result,
  };
  const { LogHistory } = model.runInNewContext({ window: { sg } });
  const viewport = { top: 0 };
  const h = new LogHistory(top => {
    if (top !== undefined) viewport.top = top;
  }, () => viewport.top, () => 300);
  function position() {
    return { top: viewport.top, active: h.rows[h.active]?.sha, selected: [...h.selected], offset: h.offset };
  }
  // Resolve or reject deliberately after cancellation. A cooperative mock
  // that always stopped on cancel would miss a renderer-side stale reply.
  function delay() {
    const pending = {};
    sg.reply = result => new Promise((resolve, reject) => {
      sg.reply = value => value;
      pending.finish = () => resolve(result);
      pending.fail = () => reject("Late read failed");
    });
    return pending;
  }
  return { h, calls, cancelled, sg, viewport, position, delay };
}

test("merge lanes, range and toggle selection, two-way scrolling and exact jump return", async () => {
  const { h, calls, viewport, position } = fixture();
  await h.open(repo(0));
  h.select(98);
  h.select(99, true);
  viewport.top = 2697;
  const initial = position();
  await h.next();
  assert.deepEqual(position(), initial);
  assert.deepEqual([...h.graph[99].parents], [0, 1]);
  assert.equal(h.graph[100].node, 1);
  assert.equal(h.graph[101].outgoing, 1);
  h.select(100, true);
  h.select(98, false, true);
  const saved = position();
  assert.deepEqual(saved.selected, [sha(99), sha(100)]);
  await h.oldest();
  assert.equal(position().active, sha(total - 1));
  assert.equal(h.total, total);
  viewport.top = 31;
  await h.previous();
  assert.equal(h.offset, 1100);
  assert.equal(viewport.top, 3031);
  assert.equal(position().active, sha(total - 1));
  await h.newest();
  assert.equal(position().active, sha(0));
  await h.back();
  assert.deepEqual(position(), saved);
  assert.deepEqual(calls.map(c => [c.mode, c.offset]), [
    ["page", 0], ["page", 100], ["oldest", 0], ["window", 1100], ["window", 0],
  ]);
  assert.equal(calls[0].snapshot, null);
  assert.ok(calls.slice(1).every(c => c.snapshot === h.snapshot));
});

test("late success from a different repository and late failure from a different scope", async () => {
  const { h, calls, cancelled, delay } = fixture();
  const late = delay();
  const first = h.open(repo(0));
  await h.open(repo(1));
  h.select(3);
  late.finish();
  await first;
  assert.equal(h.repo.id, 1);
  assert.deepEqual([...h.selected], [sha(3)]);
  const stale = delay();
  const next = h.next();
  await h.next();
  await h.open(repo(1), "ALL");
  stale.fail();
  await next;
  assert.equal(h.error, "");
  assert.equal(h.scope, "ALL");
  assert.equal(h.rows.length, 100);
  assert.deepEqual([...h.selected], [sha(0)]);
  assert.equal(calls.length, 4);
  assert.deepEqual(cancelled, [calls[0].generation, calls[2].generation]);
  assert.ok(calls.every((c, i) => !i || c.generation > calls[i - 1].generation));
});

test("cancelled find and user selection during a jump defeat late publication", async () => {
  const { h, calls, cancelled, delay, position } = fixture();
  await h.open(repo(0));
  const before = position();
  const first = delay();
  const find = h.search(korean);
  h.cancel();
  first.finish();
  await find;
  assert.deepEqual(position(), before);
  assert.equal(calls.length, 2);
  const second = delay();
  const jump = h.oldest();
  h.select(13);
  second.finish();
  await jump;
  assert.equal(position().active, sha(13));
  assert.equal(h.canReturn, false);
  assert.equal(h.busy, false);
  assert.equal(cancelled.length, 2);
});

for (const [label, change] of Object.entries({
  identity: p => { p.identity = repo(1).identity; },
  snapshot: p => { p.snapshot = "c".repeat(64); },
  branch: p => { p.branch = "other"; },
  head: p => { p.head = sha(1); },
  shallow: p => { p.shallow = true; },
  scope: p => { p.scope = "ALL"; },
  offset: p => { p.offset = 200; },
  witness: p => { p.next_parents = null; },
  sha: p => { p.commits[0].sha = sha(999); },
  parents: p => { p.commits[0].parents = []; },
  duplicate: p => { p.commits[25].sha = sha(0); },
})) {
  test("refuse a changed " + label + " without losing the previous page, then retry", async () => {
    const { h, sg, position } = fixture();
    await h.open(repo(0));
    h.select(99);
    const before = position();
    sg.reply = result => { change(result); return result; };
    await h.next();
    assert.match(h.error, /Reload the log/);
    assert.deepEqual(position(), before);
    assert.equal(h.rows.length, 100);
    sg.reply = result => result;
    await h.next();
    assert.equal(h.error, "");
    assert.equal(h.rows[100].sha, sha(100));
  });
}

test("mismatched graph lanes across the reverse seam cannot splice the prior window", async () => {
  const { h, sg, position } = fixture();
  await h.open(repo(0));
  await h.oldest();
  const before = position();
  // This extra lane is still unresolved at the start of the cached page.
  sg.reply = result => ({ ...result, lanes: [sha(1100), sha(1099)] });
  await h.previous();
  assert.match(h.error, /boundary changed/);
  assert.deepEqual(position(), before);
});

test("graph lane limit fails without partially advancing the caller's frontier", () => {
  const { graphFrontier } = model.runInNewContext();
  const lanes = [sha(0)];
  const parents = Array.from({ length: 257 }, (_, i) => sha(i + 1));
  assert.throws(() => graphFrontier([{ sha: sha(0), parents }], lanes), /256 lanes/);
  assert.deepEqual(lanes, [sha(0)]);
});

for (const form of ["NFD", "NFC"]) {
  test("find " + form + " across two pages without changing the original text", async () => {
    const { h, calls, sg, position } = fixture();
    const raw = korean.normalize(form === "NFD" ? "NFC" : "NFD");
    sg.reply = result => {
      if (result.offset === 200) result.commits[37].subject = raw;
      return result;
    };
    await h.open(repo(0));
    await h.search(korean.normalize(form));
    assert.equal(position().active, sha(237));
    assert.deepEqual(calls.map(c => c.offset), [0, 100, 200]);
    assert.ok(calls.slice(1).every(c => c.snapshot === h.snapshot));
    assert.equal(h.rows[237].subject, raw);
    assert.equal(h.refs[0].name, ref);
    for (const key of [sha(237), "RILEY", "robin", "refs/tags/한글"]) {
      assert.equal(h.matches(237, key), true);
    }
  });
}

test("bounded search can resume after 1,000 new rows without skipping the first unseen row", async () => {
  const { h, calls, position } = fixture();
  await h.open(repo(0));
  h.select(12);
  const before = position();
  await h.search("Commit 1100");
  assert.equal(calls.length, 11);
  assert.match(h.message, /1100.*continue/);
  assert.deepEqual(position(), before);
  await h.search("Commit 1100");
  assert.equal(calls.length, 12);
  assert.equal(position().active, sha(1100));
});

test("rolling window respects a user who scrolled away while a page was loading", async () => {
  const { h, viewport, delay } = fixture();
  await h.open(repo(0));
  for (let i = 1; i < 10; i++) await h.next();
  h.select(999);
  viewport.top = 29691;
  const pending = delay();
  const next = h.next();
  viewport.top = 12;
  pending.finish();
  await next;
  assert.equal(h.offset, 0);
  assert.equal(viewport.top, 12);
  viewport.top = 29691;
  await h.next();
  assert.equal(h.offset, 100);
  assert.equal(h.rows.length, 1000);
  assert.equal(h.active, 899);
  assert.equal(viewport.top, 26691);
});

// Use the actual input bindings, including the document's capture handler.
// These synthetic event orders never access the OS keyboard or clipboard.
function events() {
  const handlers = new Map();
  return {
    focuses: 0,
    focus() { this.focuses++; },
    addEventListener(type, callback) {
      if (!handlers.has(type)) handlers.set(type, []);
      handlers.get(type).push(callback);
    },
    fire(type, event = {}) {
      event.preventDefault = () => { event.defaultPrevented = true; };
      for (const handler of handlers.get(type) ?? []) handler(event);
      return event;
    },
  };
}

function searchBox() {
  const input = events(), grid = events(), window = events(), document = events();
  const { bindSearch } = model.runInNewContext({ window, document });
  const filters = [];
  const composing = bindSearch(input, grid, () => filters.push(input.value));
  function key(key, overrides = {}) {
    const e = document.fire("keydown", { key, code: key, ...overrides });
    input.fire("keydown", e);
    return !!e.defaultPrevented;
  }
  return { input, grid, window, composing, filters, key };
}

test("composition end before Enter consumes only the terminal key and its repeats", () => {
  const { input, grid, key, filters } = searchBox();
  input.fire("compositionstart");
  input.value = korean;
  input.fire("input", { isComposing: true });
  assert.deepEqual(filters, []);
  input.fire("compositionend");
  assert.deepEqual(filters, [korean]);
  assert.equal(key("Enter"), true);
  assert.equal(key("Enter", { repeat: true }), true);
  assert.equal(grid.focuses, 0);
  input.fire("keyup", { key: "Enter", code: "Enter" });
  assert.equal(key("Enter"), true);
  assert.equal(grid.focuses, 1);
});

test("native Enter before composition end and a Process keyup allow the next Enter", () => {
  const { input, grid, key } = searchBox();
  input.fire("compositionstart");
  assert.equal(key("Enter", { isComposing: true }), false);
  input.fire("compositionend");
  input.fire("keyup", { key: "Process", code: "Enter", isComposing: true });
  key("Enter");
  assert.equal(grid.focuses, 1);
});

for (const modifier of ["ctrlKey", "metaKey"]) {
  test(modifier + " Find capture cannot release a pending Process transition", () => {
    const { input, grid, key } = searchBox();
    assert.equal(key("f", { code: "KeyF", [modifier]: true }), true);
    assert.equal(input.focuses, 1);
    key("Process", { keyCode: 229, code: "KeyF" });
    input.value = korean;
    input.fire("input");
    assert.equal(key("f", { code: "KeyF", [modifier]: true }), true);
    assert.equal(input.focuses, 1);
    key("Enter");
    assert.equal(grid.focuses, 0);
    key("Enter");
    assert.equal(grid.focuses, 1);
  });
}

test("code-less Process needs input, and repeated Escape never clears committed text", () => {
  const { input, grid, key } = searchBox();
  key("Process", { keyCode: 229, code: "" });
  key("Enter");
  assert.equal(grid.focuses, 1);
  key("Process", { keyCode: 229, code: "" });
  input.value = korean;
  input.fire("input");
  key("Escape");
  key("Escape", { repeat: true });
  assert.equal(input.value, korean);
  assert.equal(grid.focuses, 1);
  key("Escape");
  assert.equal(input.value, "");
  assert.equal(grid.focuses, 2);
});

for (const target of ["input", "window"]) {
  test(target + " blur reconciles missing compositionend without changing another window", () => {
    const a = searchBox(), b = searchBox();
    for (const box of [a, b]) {
      box.input.fire("compositionstart");
      box.input.value = korean;
    }
    a[target].fire("blur");
    assert.equal(a.composing(), false);
    assert.deepEqual(a.filters, [korean]);
    a.key("Enter");
    assert.equal(a.grid.focuses, 1);
    assert.equal(b.composing(), true);
    assert.deepEqual(b.filters, []);
    for (const key of ["ArrowLeft", "Backspace", "Escape", "Enter"]) {
      assert.equal(b.key(key), false);
    }
    assert.equal(b.grid.focuses, 0);
  });
}
