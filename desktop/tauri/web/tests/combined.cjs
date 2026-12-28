// Pure page and selection checks. The hidden organizer probe covers native
// grants and the real modal separately. No Git or clipboard in this suite.
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["ime", "graph", "history", "combined"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
// Keep the real event handlers, filter, selection and request lifecycle.
// The native probe covers virtual row layout in the packaged webview.
function element() {
  return {
    style: {}, classList: { toggle() {} }, scrollTop: 0, value: "",
    append() {}, replaceChildren() {}, setAttribute() {}, removeAttribute() {},
    addEventListener(type, handler) { this["on" + type] = handler; },
    closest() { return this.hidden ? this : null; },
    showModal() { this.open = true; },
    close() { this.open = false; },
    focus() {
      document.activeElement?.onblur?.();
      document.activeElement = this;
    },
  };
}
const document = { body: element(), createElement: element, hidden: false };
const { combinedLog, combinedRows, combinedFilter, CombinedPane } =
  new vm.Script(outputText + "\n({combinedLog,combinedRows,combinedFilter,CombinedPane})").runInNewContext({
    document, window: element(), AbortController, describe(node, text) { node.textContent = text; },
  });

const sha = n => n.toString(16).padStart(40, "0");
function commit(n, timestamp = 10000 - n) {
  return { sha: sha(n), timestamp, parents: [], author: "Jin", committer: "Mira", subject: "Item " + n };
}
function chain(length, start) {
  return Array.from({ length }, (_, index) => ({
    ...commit(start + index), parents: index + 1 < length ? [sha(start + index + 1)] : [],
  }));
}
function page(repo, rows, offset) {
  if (offset && offset >= rows.length) return null;
  const next = rows[offset + 100];
  return {
    repo, offset, commits: rows.slice(offset, offset + 100), head: rows[0]?.sha ?? null,
    snapshot: "snapshot-" + repo, identity: "identity-" + repo, branch: "main-" + repo,
    shallow: false, scope: "HEAD", total: null, lanes: offset ? null : [], refs: [],
    next: next ? offset + 100 : null, next_sha: next?.sha ?? null, next_parents: next?.parents ?? null,
  };
}
function fixture(viewer, target, sameFamily = false) {
  return {
    state: {
      viewing: 1, target: 2, entries: [
        { id: 1, name: "Garden", alias: "별빛", path: "/one/Garden", available: true, family: 1 },
        { id: 2, name: "Garden", alias: "별빛", path: "/two/Garden", available: true, family: sameFamily ? 1 : 2 },
      ],
    },
    get(offset = 0) {
      return {
        viewer: page(1, viewer, offset), target: page(2, target, offset), sameFamily,
        viewerName: "Morning", targetName: "Evening", next: Math.max(viewer.length, target.length) > offset + 100,
      };
    },
  };
}

test("clock skew cannot reorder either source and equal frontier times prefer Viewing", () => {
  const rows = combinedRows([commit(1, 10), commit(2, 25)], [commit(3, 15), commit(4, 10)], false);
  assert.deepEqual(Array.from(rows, r => r.commit.sha), [3, 1, 2, 4].map(sha));
});

test("shared parent waits for both children despite an older child timestamp", () => {
  const rows = combinedRows([commit(1, 5), commit(3, 40)], [commit(2, 6), commit(3, 40)], true);
  assert.deepEqual(Array.from(rows, r => r.source), ["target", "viewer", "both"]);
  assert.throws(() => combinedRows([commit(1), commit(2)], [commit(2), commit(1)], true), /different Git orders/);
  assert.throws(() => combinedRows([commit(1)], [{ ...commit(1), parents: [sha(42)] }], true));
});

test("same full SHA and alias in two families still yields two independently searchable rows", () => {
  const f = fixture([commit(1)], [commit(1)]);
  const log = combinedLog(f.state, f.get());
  assert.equal(new Set(log.rows.map(row => row.key)).size, 2);
  for (const text of [sha(1), "Garden", "별빛".normalize("NFD"), "jIN", "Mira", "HEAD"]) {
    assert.equal(combinedFilter(log, text).length, 2);
  }
  for (const text of ["EVENING", "/two/", "main-2", "WORK TARGET"]) {
    assert.deepEqual(Array.from(combinedFilter(log, text), r => r.source), ["target"]);
  }
});

test("NFC text matches across row 100 while keeping both linked labels and original subject bytes", () => {
  const text = "이력".normalize("NFD") + " <script>";
  const viewer = chain(101, 0);
  viewer[100].subject = text;
  const f = fixture(viewer, [viewer[100]], true);
  const reply = f.get();
  reply.target.refs = [{name: "refs/tags/garden", tip: sha(100)}];
  const start = combinedLog(f.state, reply);
  const lastKey = combinedFilter(start, "refs/tags/")[0].key;
  const log = combinedLog(f.state, f.get(100), start);
  assert.equal(log.rows.length, 101);
  assert.equal(log.rows[100].source, "both");
  for (const term of ["이력", "refs/tags/", "/two/", "Evening"]) {
    const [match] = combinedFilter(log, term);
    assert.equal(match.key, lastKey);
    assert.equal(match.commit.subject, text);
  }
  assert.equal(combinedFilter(log, "/one/").length, 101);
  assert.equal(log.next, false);
  assert.throws(() => combinedLog(f.state, f.get(200), log));
});

test("one exhausted source stays bound while the other continues and inserts earlier rows", () => {
  const f = fixture([commit(1000)], chain(201, 0));
  let log = combinedLog(f.state, f.get());
  const first = log.rows[100].key;
  for (const offset of [100, 200]) {
    assert.equal(log.next, true);
    const count = log.rows.length;
    const invalid = f.get(offset);
    invalid.viewer = f.get().viewer;
    assert.throws(() => combinedLog(f.state, invalid, log));
    log = combinedLog(f.state, f.get(offset), log);
    assert.equal(log.rows[log.rows.length - 1].key, first);
    assert.equal(log.rows.length, count + (offset === 100 ? 100 : 1));
  }
  assert.equal(log.next, false);
  assert.equal(log.target.commits.length, 201);
});

test("failure of either continuation rejects the pair without mutating even the first side", () => {
  const f = fixture(chain(205, 0), chain(204, 1000));
  const start = combinedLog(f.state, f.get());
  const serialized = JSON.stringify(start);
  for (const name of ["viewer", "target"]) {
    for (const mutation of [
      p => p.offset++, p => p.identity = "replacement", p => p.scope = "ALL",
      p => p.repo++, p => p.snapshot = "other", p => p.head = sha(99),
      p => p.branch = "moved", p => p.shallow = true, p => p.commits.pop(),
      p => p.commits[0] = commit(502), p => p.commits[0] = { ...p.commits[0], parents: [] },
      p => p.commits[12] = p.commits[11], p => p.next_sha = p.commits[99].sha,
      p => p.lanes = [sha(9)], p => p.next_parents = null,
    ]) {
      const reply = f.get(100);
      mutation(reply[name]);
      assert.throws(() => combinedLog(f.state, reply, start), String(mutation));
      assert.equal(JSON.stringify(start), serialized);
    }
  }
  for (const change of [{ sameFamily: true }, { next: false }, { viewer: null }, { target: null }]) {
    assert.throws(() => combinedLog(f.state, { ...f.get(100), ...change }, start));
  }
  const next = combinedLog(f.state, f.get(100), start);
  assert.equal(next.rows.length, 400);
  assert.throws(() => combinedLog(f.state, f.get(100), next));
  assert.equal(combinedLog(f.state, f.get(200), next).rows.length, 409);
});

test("unborn heads and a SHA-256 root are distinct from a missing grant", () => {
  const long = { ...commit(3), sha: "c".repeat(64) };
  const f = fixture([], [long]);
  assert.equal(combinedLog(f.state, f.get()).rows[0].commit.sha, long.sha);
  const empty = fixture([], []);
  assert.equal(combinedLog(empty.state, empty.get()).rows.length, 0);
  for (const change of [{ target: null }, { viewing: 2 }, { target: 1 }]) {
    assert.throws(() => combinedLog({ ...f.state, ...change }, f.get()));
  }
  assert.throws(() => combinedLog(null, f.get()));
  f.state.entries[1].available = false;
  assert.throws(() => combinedLog(f.state, f.get()));
});

test("a late reply after close or another request never consults the new workspace", async () => {
  for (const late of [() => Promise.resolve(null), () => Promise.reject("private detail")]) {
    const operation = {};
    const pane = Object.assign(Object.create(CombinedPane.prototype), {
      pending: operation, read: late, workspace() { assert.fail("stale workspace accessed"); },
      controls() { assert.fail("stale failure shown"); },
    });
    const result = pane.receive("open", operation);
    pane.pending = {};
    await result;
    assert.equal(pane.log, undefined);
    assert.equal(pane.failed, undefined);
  }
});

test("a changed exhausted path, family or display grant invalidates the entire next pair", () => {
  const f = fixture([commit(7)], chain(200, 100));
  const start = combinedLog(f.state, f.get());
  for (const patch of [{path: "/renamed/Garden"}, {family: 2}, {available: false}]) {
    const state = { ...f.state, entries: [{ ...f.state.entries[0], ...patch }, f.state.entries[1]] };
    assert.throws(() => combinedLog(state, f.get(100), start));
  }
  assert.throws(() => combinedLog(f.state, { ...f.get(100), viewerName: "Unknown" }, start));
  assert.throws(() => combinedLog(f.state, { ...f.get(100), target: null }, start));
  assert.equal(start.rows.length, 101);
});

test("a native refusal keeps the verified pair and never forwards diagnostics", async () => {
  const f = fixture(chain(210, 0), chain(200, 900));
  const start = combinedLog(f.state, f.get());
  const operation = {};
  let notice;
  const pane = Object.assign(Object.create(CombinedPane.prototype), {
    pending: operation, log: start, read() { throw Error("private detail"); },
    controls(text) { notice = text; },
  });
  await pane.receive("next", operation);
  assert.equal(pane.log, start);
  assert.equal(pane.failed, true);
  assert.equal(pane.pending, undefined);
  assert.match(notice, /Reload both/);
  assert.doesNotMatch(notice, /private/);
});

test("inserting 100 earlier rows preserves the viewport pixel and selected exact source", () => {
  const f = fixture(chain(200, 500), chain(250, 0));
  const first = combinedLog(f.state, f.get());
  const pane = Object.assign(Object.create(CombinedPane.prototype), {
    height: 30, log: first, rows: first.rows, active: 151, space: {style: {}},
    query: "", list: {scrollTop: 4206}, controls() {},
    select(index, reveal) {
      assert.equal(reveal, false);
      this.active = index;
    },
  });
  const anchor = pane.position();
  pane.log = combinedLog(f.state, f.get(100), first);
  pane.display(anchor);
  assert.equal(pane.active, 251);
  assert.equal(pane.rows[pane.active].source, "viewer");
  assert.equal(pane.list.scrollTop, 7206);
  assert.deepEqual(pane.position(), anchor);
});

test("while composing text, arrows, Find and Continue never select, read or transfer focus", () => {
  const pane = Object.assign(Object.create(CombinedPane.prototype), {
    composing: true, rows: [commit(1)], list: {}, ime: {pending: false},
    search: {focus() { assert.fail("transferred focus"); }},
    load() { assert.fail("requested page"); },
    select() { assert.fail("moved selection"); },
  });
  const event = {target: pane.list, preventDefault() {}};
  pane.key({ ...event, key: "ArrowDown" });
  pane.key({ ...event, ctrlKey: true, code: "KeyL" });
  pane.key({ ...event, metaKey: true, code: "KeyF" });
  pane.composing = false;
  pane.ime.pending = true;
  pane.key({ ...event, key: "ArrowDown" });
  pane.key({ ...event, ctrlKey: true, code: "KeyL" });
  pane.key({ ...event, ctrlKey: true, code: "KeyF" });
  pane.key({ ...event, target: pane.search, key: "ArrowDown" });
  pane.key({ ...event, target: pane.search, metaKey: true, code: "KeyL" });
});

async function openPair(f) {
  const calls = [];
  const pane = new CombinedPane(() => f.state, ({ kind }, signal) =>
    new Promise(resolve => calls.push({ kind, signal, resolve })));
  pane.paint = () => {};
  pane.list.clientHeight = 300;
  function press(key) {
    pane.dialog.onkeydown({ key, target: pane.list, isTrusted: true, preventDefault() {} });
  }
  function scroll(top) {
    pane.list.scrollTop = top;
    pane.list.onscroll({ isTrusted: true });
  }
  async function deliver(offset) {
    const call = calls.at(-1);
    assert.equal(call.kind, offset ? "next" : "open");
    call.resolve(f.get(offset));
    await pane.settled();
    assert.equal(pane.failed, false, pane.status.textContent);
  }
  pane.open();
  await deliver(0);
  return { pane, calls, press, scroll, deliver };
}

test("downward scroll reads one pair and restoration after earlier insertions never reads again", async () => {
  const { pane, calls, scroll, deliver } = await openPair(fixture([commit(900)], chain(301, 0)));
  pane.search.focus();
  scroll(0);
  scroll(1500);
  assert.equal(calls.length, 1);
  scroll(2573.5);
  scroll(2581.5);
  scroll(2581.5);
  assert.equal(calls.length, 2);
  const position = pane.position();
  await deliver(100);
  assert.deepEqual(pane.position(), position);
  assert.equal(document.activeElement, pane.search);
  assert.equal(pane.rows.length, 201);
  scroll(5729);
  const anchor = pane.position();
  await deliver(200);
  assert.deepEqual(pane.position(), anchor);
  assert.equal(calls.length, 3);
});

test("one in-flight keyboard move crosses exactly 100 to 101 and later arrows supersede it", async () => {
  const { pane, calls, press, scroll, deliver } = await openPair(fixture([], chain(301, 0)));
  press("End");
  assert.equal(pane.active, 99);
  press("ArrowDown");
  scroll(pane.list.scrollTop);
  assert.equal(calls.length, 2);
  await deliver(100);
  assert.equal(pane.active, 100);
  assert.equal(pane.rows[100].key, "target:" + sha(100));
  press("End");
  press("PageDown");
  press("ArrowUp");
  await deliver(200);
  assert.equal(pane.active, 198);
  press("End");
  press("ArrowDown");
  pane.search.focus();
  await deliver(300);
  assert.equal(pane.active, 299);
  assert.equal(document.activeElement, pane.search);
  assert.equal(pane.next.disabled, true);
});

test("a filtered tail and a viewport moved by an insertion need a fresh user gesture", async () => {
  const { pane, calls, scroll, deliver } = await openPair(fixture(chain(250, 500), chain(250, 0)));
  scroll(5700);
  const before = pane.position();
  await deliver(100);
  assert.equal(pane.list.scrollTop, 8700);
  assert.deepEqual(pane.position(), before);
  scroll(pane.list.scrollTop);
  pane.search.value = "item 509";
  pane.filter();
  scroll(0);
  assert.equal(pane.rows.length, 1);
  assert.equal(calls.length, 2);
  pane.next.onclick();
  await deliver(200);
  assert.equal(calls.length, 3);
  assert.equal(pane.rows.length, 1);
  pane.search.value = "";
  pane.filter();
  assert.deepEqual(pane.position(), before);
});

test("idle, hidden, composing and closed lists cannot continue, including at a stationary bottom", async () => {
  const { pane, calls, scroll, deliver } = await openPair(fixture([], chain(300, 0)));
  pane.list.hidden = true;
  scroll(2523);
  pane.list.hidden = false;
  document.hidden = true;
  scroll(2560);
  document.hidden = false;
  pane.composing = true;
  scroll(2700);
  pane.composing = false;
  scroll(2700);
  pane.list.onwheel({ deltaY: -1 });
  pane.list.onwheel({ deltaY: 1, ctrlKey: true });
  assert.equal(calls.length, 1);
  pane.list.onwheel({ deltaY: 1 });
  await deliver(100);
  pane.close();
  scroll(5700);
  pane.list.onwheel({ deltaY: 1 });
  assert.equal(calls.length, 2);
});

test("stop and close retire silent continuations, and a failed seam needs explicit reload", async () => {
  const f = fixture([], chain(210, 0));
  const { pane, calls, press, scroll, deliver } = await openPair(f);
  press("End");
  press("ArrowDown");
  const stopped = pane.settled();
  pane.stop.onclick();
  assert.equal(calls[1].signal.aborted, true);
  assert.match(pane.status.textContent, /Reload both/);
  scroll(2650);
  scroll(2700);
  assert.equal(calls.length, 2);
  pane.reload.onclick();
  await deliver(0);
  calls[1].resolve(f.get(100));
  await stopped;
  assert.equal(pane.active, 0);
  assert.equal(pane.rows.length, 100);
  scroll(2700);
  const prior = pane.position();
  const damaged = f.get(100);
  damaged.target.commits[0] = commit(1000);
  calls[3].resolve(damaged);
  await pane.settled();
  assert.equal(pane.failed, true);
  assert.match(pane.status.textContent, /Reload both/);
  assert.deepEqual(pane.position(), prior);
  pane.list.onwheel({ deltaY: 1 });
  assert.equal(calls.length, 4);
  pane.reload.onclick();
  await deliver(0);
  press("End");
  const closed = pane.settled();
  pane.close();
  assert.equal(calls[5].signal.aborted, true);
  pane.open();
  await deliver(0);
  calls[5].resolve(f.get(100));
  await closed;
  assert.equal(pane.rows.length, 100);
  assert.equal(pane.active, 0);
  assert.equal(calls.length, 7);
});

test("a late pair respects a changed filter and never applies an unfinished IME query", async () => {
  const { pane, calls, press, deliver } = await openPair(fixture([], chain(301, 0)));
  press("End");
  press("ArrowDown");
  pane.search.focus();
  pane.search.value = "item 1";
  pane.search.oninput({});
  pane.search.oncompositionstart();
  pane.search.value = "검색";
  pane.search.oninput({isComposing: true});
  await deliver(100);
  assert.equal(pane.rows.length, 111);
  assert.equal(pane.rows[pane.active].key, "target:" + sha(1));
  assert.equal(document.activeElement, pane.search);
  pane.search.oncompositionend();
  assert.equal(pane.rows.length, 0);
  assert.equal(calls.length, 2);
});

test("the actual 10,000 per-source cap disables keyboard, scroll and explicit continuations", async () => {
  const { pane, calls, press, scroll, deliver } = await openPair(fixture([], chain(10001, 0)));
  for (let offset = 100; offset < 10000; offset += 100) {
    press("End");
    await deliver(offset);
  }
  assert.equal(pane.rows.length, 10000);
  assert.match(pane.status.textContent, /10,000 per source limit/);
  press("End");
  press("ArrowDown");
  scroll(299600);
  scroll(299700);
  pane.next.onclick();
  assert.equal(calls.length, 100);
});

test("Process-only input defers automatic pages until the IME transition ends", async () => {
  const { pane, calls, scroll, deliver } = await openPair(fixture([], chain(210, 0)));
  pane.search.focus();
  pane.search.onkeydown({ key: "Process", keyCode: 229, code: "" });
  pane.search.value = "Item";
  pane.search.oninput({ isComposing: false });
  assert.equal(pane.ime.pending, true);
  scroll(2700);
  pane.list.onwheel({ deltaY: 1 });
  assert.equal(calls.length, 1);
  pane.search.onkeyup({ key: "Process", code: "Enter" });
  assert.equal(calls.length, 1);
  pane.list.onwheel({ deltaY: 1 });
  assert.equal(calls.length, 2);
  await deliver(100);
  assert.equal(document.activeElement, pane.search);
  assert.equal(pane.rows.length, 200);
});
