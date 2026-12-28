// Exercise the production key and scroll handlers against the real page model.
// Keep the bridge delayed even after cancellation so stale replies can race.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["ime", "graph", "history", "app"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const program = new vm.Script(outputText + "\n({ LogHistory, LogApp })");

const sha = i => (i + 1).toString(16).padStart(40, "0");
const repo = id => ({ id, identity: String(id + 1).repeat(64), name: "Map", available: true });
const total = 1001;

function page({ repo: id, scope, offset, mode }) {
  if (mode === "oldest") offset = 1000;
  const next = offset + 100 < total ? offset + 100 : null;
  const parents = i => i + 1 < total ? [sha(i + 1)] : [];
  return {
    repo: id, identity: repo(id).identity, scope, snapshot: "a".repeat(64),
    head: sha(0), branch: "main", shallow: false, offset, refs: [],
    total: mode === "page" ? null : total,
    lanes: !offset ? [] : mode === "page" ? null : [sha(offset)],
    commits: Array.from({ length: Math.min(100, total - offset) }, (_, i) => ({
      sha: sha(offset + i), parents: parents(offset + i),
      subject: "Commit " + (offset + i), author: "Riley", committer: "Robin",
    })),
    next, next_sha: next === null ? null : sha(next),
    next_parents: next === null ? null : parents(next),
  };
}

async function fixture(first = 0) {
  const calls = [], cancelled = [];
  let delay;
  const sg = {
    async read(generation, request) {
      calls.push({ generation, ...request });
      const gate = delay;
      delay = undefined;
      return gate ? { ...page(request), ...(await gate) } : page(request);
    },
    async cancel(generation) { cancelled.push(generation); },
  };
  function pause() {
    let release;
    delay = new Promise(resolve => { release = resolve; });
    return release;
  }
  const grid = { focus() { document.activeElement = grid; } };
  const document = { activeElement: grid, getElementById: () => ({ hidden: true }) };
  const { LogApp, LogHistory } = program.runInNewContext({ window: { sg }, document });
  const app = Object.create(LogApp.prototype);
  const scroll = { scrollTop: 0, clientHeight: 300, scrollHeight: 0 };
  const h = new LogHistory(top => app.render(top), () => scroll.scrollTop, () => scroll.clientHeight);
  Object.assign(app, {
    grid, scroll, history: h, height: 30, lastScroll: 0, info: {}, search: { value: "" },
    composing: () => false, query: "", matches: new Set(), paint() {},
    render(top) {
      scroll.scrollHeight = h.rows.length * this.height;
      if (top !== undefined) {
        scroll.scrollTop = Math.min(top, Math.max(0, scroll.scrollHeight - scroll.clientHeight));
        this.lastScroll = scroll.scrollTop;
      }
    },
  });
  function key(key, options = {}) {
    const event = { target: grid, key, shiftKey: false, ...options,
      preventDefault() { this.defaultPrevented = true; } };
    app.key(event);
    return !!event.defaultPrevented;
  }
  function scrollTo(top) {
    scroll.scrollTop = top;
    app.onScroll();
  }
  function expectSelection(active, ...others) {
    assert.equal(h.error, "");
    assert.equal(h.rows[h.active]?.sha, sha(active));
    assert.deepEqual([...h.selected].sort(), [active, ...others].map(sha).sort());
  }
  await h.open(repo(0), "HEAD", first ? {
    scope: "HEAD", sha: sha(first), offset: first, first, pixel: 0,
  } : null);
  return { app, h, key, scrollTo, scroll, expectSelection, pause, calls, cancelled, document, sg };
}

test("Oldest with a single row joins one pending prepend, even with repeated Shift+Up", async () => {
  const { app, h, pause, calls, key, expectSelection } = await fixture();
  await h.oldest();
  assert.equal(h.offset, 1000);
  const release = pause();
  app.run(h.previous());
  for (const repeat of [false, true, true]) assert.ok(key("ArrowUp", { shiftKey: true, repeat }));
  expectSelection(1000);
  release();
  await app.action;
  expectSelection(999, 1000);
  assert.deepEqual(calls.map(c => [c.mode, c.offset]), [["page", 0], ["oldest", 0], ["window", 900]]);
});

for (const [keyName, row, step] of [["PageUp", 500, -1], ["PageDown", 599, 1]]) {
  test("Shift+" + keyName + " crosses the pending scroll page with the original anchor", async () => {
    const { app, h, key, scrollTo, expectSelection, pause, calls } = await fixture(500);
    h.select(row - h.offset);
    if (step < 0) scrollTo(380);
    const release = pause();
    scrollTo(step < 0 ? 17.5 : 2667.5);
    assert.equal(h.paging, true);
    key(keyName, { shiftKey: true });
    release();
    await app.action;
    expectSelection(row + step * 9, ...Array.from({ length: 9 }, (_, i) => row + step * i));
    assert.deepEqual(calls.map(c => c.offset), [0, 500, 500 + step * 100]);
  });
}

for (const reason of ["reselect", "edit search", "Escape", "tab", "ref", "focus"]) {
  test("a delayed ArrowDown does not override " + reason, async () => {
    const { app, h, key, pause, calls, cancelled, expectSelection, document } = await fixture();
    h.select(99);
    const release = pause();
    key("ArrowDown");
    const pending = app.action;
    assert.equal(h.paging, true);
    if (reason === "reselect") { h.select(98); h.select(99); }
    if (reason === "edit search") { app.search.value = "no match"; app.findLocal(); }
    if (reason === "focus") document.activeElement = app.search;
    if (reason === "Escape") assert.ok(key("Escape"));
    if (reason === "tab" || reason === "ref") {
      // Both logs contain the same SHAs. Selection identity alone is insufficient.
      app.open(reason === "tab" ? repo(1) : h.repo, reason === "ref" ? "ALL" : "HEAD");
      await app.action;
      h.select(99);
    }
    release();
    await pending;
    expectSelection(99);
    if (["Escape", "tab", "ref"].includes(reason)) {
      assert.deepEqual(cancelled, [calls[1].generation]);
      assert.equal(h.rows.length, 100);
    }
  });
}

test("only the settled single selection is remembered for Viewing, independent of the target", async () => {
  const { app, h, pause, key, sg, expectSelection } = await fixture(500);
  const calls = [];
  const entry = { id: 0, reading: null, other_scopes: [] };
  const target = Object.freeze({ id: 1, reading: { sha: sha(3) } });
  const draft = Object.freeze({ target: 1, message: "Unfinished" });
  app.workspace = Object.freeze({ viewing: 0, target: 1, entries: [entry, target], drafts: [draft] });
  app.saving = Promise.resolve();
  sg.remember = async (offset, first, pixel) => {
    calls.push([offset, first, pixel]);
    return { scope: "HEAD", sha: sha(offset), offset, first, pixel };
  };
  const render = app.render.bind(app);
  app.render = top => { render(top); app.record(); };

  const release = pause();
  app.run(h.previous());
  key("ArrowUp");
  assert.equal(calls.length, 0);
  release();
  await app.settled();
  expectSelection(499);
  assert.deepEqual(calls, [[499, 499, 0]]);
  assert.equal(entry.reading.sha, sha(499));
  assert.equal(target.reading.sha, sha(3));
  assert.equal(app.workspace.drafts[0].message, "Unfinished");
});

test("an Up key cannot ride a pending append in the opposite direction", async () => {
  const { app, h, key, pause, scrollTo, scroll, expectSelection, calls } = await fixture(500);
  const release = pause();
  scrollTo(2667.5);
  key("ArrowUp");
  release();
  await app.action;
  expectSelection(500);
  assert.equal(scroll.scrollTop, 2667.5);
  assert.deepEqual(calls.map(c => c.offset), [0, 500, 600]);
  assert.equal(h.rows.length, 200);
});

test("scrolling away while the prepend still fits cancels only the key step", async () => {
  const { app, h, key, pause, scrollTo, scroll, expectSelection } = await fixture(500);
  scrollTo(380);
  const release = pause();
  scrollTo(17.5);
  key("ArrowUp");
  scrollTo(650.5);
  release();
  await app.action;
  expectSelection(500);
  assert.equal(h.offset, 400);
  assert.equal(scroll.scrollTop, 3650.5);
});

test("cancelling and retrying the same seam discards the first range intent", async () => {
  const { app, h, pause, key, calls, cancelled, expectSelection } = await fixture();
  h.select(99);
  const release = pause();
  key("ArrowDown", { shiftKey: true });
  const stale = app.action;
  key("Escape");
  const retry = pause();
  key("ArrowDown");
  release();
  await stale;
  assert.deepEqual(cancelled, [calls[1].generation]);
  assert.equal(h.paging, true);
  expectSelection(99);
  retry();
  await app.action;
  expectSelection(100);
  assert.deepEqual(calls.map(c => c.offset), [0, 100, 100]);
});

test("IME keystrokes cannot join a pending scroll page", async () => {
  const { app, h, key, pause, scrollTo, expectSelection } = await fixture();
  h.select(99);
  const release = pause();
  scrollTo(2667.5);
  assert.equal(key("ArrowDown", { isComposing: true }), false);
  assert.equal(key("ArrowDown", { keyCode: 229 }), false);
  release();
  await app.action;
  expectSelection(99);
  assert.equal(h.rows.length, 200);
});

test("a bad reverse seam discards the queued range before retry", async () => {
  const { app, h, key, pause, expectSelection } = await fixture();
  await h.oldest();
  const release = pause();
  app.run(h.previous());
  key("ArrowUp", { shiftKey: true });
  release({ next_sha: sha(41) });
  await app.action;
  assert.match(h.error, /boundary changed/);
  assert.equal(h.offset, 1000);
  assert.deepEqual([...h.selected], [sha(1000)]);
  key("ArrowUp");
  await app.action;
  expectSelection(999);
});

test("rolling the ten-page window honors a newer viewport and only moves on a fresh retry", async () => {
  const { app, h, key, pause, scrollTo, scroll, expectSelection } = await fixture();
  for (let i = 1; i < 10; i++) await h.next();
  h.select(999);
  const release = pause();
  scroll.scrollTop = 29699;
  key("ArrowDown");
  scrollTo(12.5);
  release();
  await app.action;
  expectSelection(999);
  assert.equal(h.offset, 0);
  assert.equal(scroll.scrollTop, 12.5);
  const retry = pause();
  scrollTo(29699);
  key("ArrowDown", { shiftKey: true });
  retry();
  await app.action;
  expectSelection(1000, 999);
  assert.equal(h.offset, 100);
});
