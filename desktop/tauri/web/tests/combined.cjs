// Pure page and selection checks. The hidden organizer probe covers native
// grants and the real tab separately. No Git or clipboard in this suite.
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
    style: {}, classList: { toggle() {} }, dataset: {}, scrollTop: 0, value: "",
    append() {}, setAttribute() {}, removeAttribute() {},
    replaceChildren(...children) { this.textContent = children.map(child => child.textContent).join(""); },
    addEventListener(type, handler) { this["on" + type] = handler; },
    closest() { return this.hidden ? this : null; },
    show() { this.open = true; },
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
    snapshot: "snapshot-" + repo, identity: "checkout-" + repo, branch: "main-" + repo,
    shallow: false, scope: "HEAD", total: null, lanes: offset ? null : [], refs: [],
    next: next ? offset + 100 : null, next_sha: next?.sha ?? null, next_parents: next?.parents ?? null,
  };
}
function fixture(viewer, target, sameFamily = false) {
  return {
    state: {
      revision: 7, tabs: [1], viewing: 1, target: 2, entries: [
        { id: 1, name: "Garden", alias: "별빛", path: "/one/Garden", available: true, family: 1, main: true },
        { id: 2, name: "Garden", alias: "별빛", path: "/two/Garden", available: true, family: sameFamily ? 1 : 2, main: !sameFamily },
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
  const rows = combinedRows([commit(1, 10), commit(2, 25)], [commit(3, 15), commit(4, 10)], false, 1, 2);
  assert.deepEqual(Array.from(rows, r => r.commit.sha), [3, 1, 2, 4].map(sha));
});

test("shared parent waits for both children and retains a distinct row for each linked checkout", () => {
  const rows = combinedRows([{ ...commit(1, 5), parents: [sha(3)] }, commit(3, 40)],
    [{ ...commit(2, 6), parents: [sha(3)] }, commit(3, 40)], true, 1, 2);
  assert.deepEqual(Array.from(rows, r => [r.source, r.commit.sha]), [
    ["target", sha(2)], ["viewer", sha(1)], ["viewer", sha(3)], ["target", sha(3)],
  ]);
  assert.equal(new Set(rows.map(r => r.key)).size, 4);
  assert.throws(() => combinedRows([commit(1), commit(2)], [commit(2), commit(1)], true, 1, 2), /different Git orders/);
  assert.throws(() => combinedRows([commit(1)], [{ ...commit(1), parents: [sha(42)] }], true, 1, 2));
  assert.throws(() => combinedRows([commit(1)], [commit(1, 42)], true, 1, 2));
});

test("row keys follow the checkout and full SHA when the other side also ends on the same object", () => {
  for (const sameFamily of [true, false]) {
    const f = fixture(chain(101, 0), chain(101, 0), sameFamily);
    const start = combinedLog(f.state, f.get());
    const log = combinedLog(f.state, f.get(100), start);
    assert.equal(log.next, false);
    assert.equal(log.rows.length, 202);
    assert.equal(new Set(log.rows.map(row => row.key)).size, 202);
    for (const side of ["viewer", "target"]) {
      const rows = combinedFilter(log, "", side);
      const prior = combinedFilter(start, "", side);
      assert.deepEqual(rows.slice(0, 100).map(r => r.key), prior.map(r => r.key));
      assert.equal(rows[100].commit.sha, sha(100));
      assert.equal(rows[100].source, side);
    }
    const moved = combinedRows([commit(100)], [commit(100)], sameFamily, 3, 2);
    assert.notEqual(moved[0].key, log.rows[200].key);
    assert.equal(moved[1].key, log.rows[201].key);
  }
});

test("same full SHA and alias in two families still yields two independently searchable rows", () => {
  const f = fixture([commit(1)], [commit(1)]);
  const log = combinedLog(f.state, f.get());
  assert.equal(new Set(log.rows.map(row => row.key)).size, 2);
  for (const text of ["", sha(1), "Garden", "별빛".normalize("NFD"), "jIN", "Mira", "HEAD"]) {
    assert.equal(combinedFilter(log, text).length, 2);
    assert.deepEqual(Array.from(combinedFilter(log, text, "all")), Array.from(log.rows));
    for (const mode of ["viewer", "target"]) {
      assert.deepEqual(Array.from(combinedFilter(log, text, mode), r => r.source), [mode]);
    }
  }
  for (const text of ["EVENING", "/two/", "main-2", "WORK TARGET"]) {
    assert.deepEqual(Array.from(combinedFilter(log, text), r => r.source), ["target"]);
    assert.equal(combinedFilter(log, text, "viewer").length, 0);
  }
});

test("NFC text matches across row 100 while keeping the two linked refs and row keys independent", () => {
  const text = "이력".normalize("NFD") + " <script>";
  const viewer = chain(101, 0);
  viewer[100].subject = text;
  const f = fixture(viewer, [viewer[100]], true);
  f.state.entries[0].alias = "달빛".normalize("NFD");
  const reply = f.get();
  reply.viewer.refs = [{name: "refs/remotes/정원".normalize("NFD"), tip: sha(100)}];
  reply.target.refs = [{name: "refs/tags/garden", tip: sha(100)}];
  const start = combinedLog(f.state, reply);
  const lastKey = combinedFilter(start, "refs/tags/")[0].key;
  const log = combinedLog(f.state, f.get(100), start);
  assert.equal(log.rows.length, 102);
  const [left, right] = log.rows.slice(100);
  assert.equal(left.source, "viewer");
  assert.equal(right.source, "target");
  assert.notEqual(left.key, right.key);
  assert.equal(right.key, lastKey);
  assert.deepEqual(Array.from(combinedFilter(log, "이력")), [left, right]);
  for (const row of [left, right]) {
    assert.equal(row.commit.sha, sha(100));
    assert.equal(row.commit.subject, text);
  }
  for (const term of ["refs/tags/", "/two/", "Evening", "별빛"]) {
    assert.deepEqual(Array.from(combinedFilter(log, term)), [right]);
  }
  assert.deepEqual(Array.from(combinedFilter(log, "HEAD")), [log.rows[0], right]);
  assert.deepEqual(Array.from(combinedFilter(log, "refs/remotes/정원")), [left]);
  assert.equal(combinedFilter(log, "refs/remotes/정원", "target").length, 0);
  assert.equal(combinedFilter(log, "달빛", "viewer").length, 101);
  assert.equal(combinedFilter(log, "달빛", "target").length, 0);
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
  const swapped = f.get();
  swapped.viewer.identity = swapped.target.identity;
  assert.throws(() => combinedLog(f.state, swapped));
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

async function openPair(f, visibility) {
  const calls = [];
  const pane = new CombinedPane(() => f.state, ({ kind }, signal) =>
    new Promise(resolve => calls.push({ kind, signal, resolve })), open => {
      // Work reads pane.visible while updating the other tab controls.
      assert.equal(pane.visible, open);
      visibility?.(open);
    });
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

test("either linked copy of a shared commit shows only the selected checkout's details", async () => {
  const f = fixture(chain(2, 0), chain(2, 0), true);
  const { pane, calls, press } = await openPair(f);
  for (const [index, entry] of f.state.entries.entries()) {
    const row = pane.item(pane.active);
    assert.equal(row.dataset.checkout, String(entry.id));
    assert.equal(row.dataset.sha, sha(0));
    assert.equal(row.dataset.key, pane.position().active);
    assert.ok(pane.details.textContent.includes(entry.path));
    assert.ok(!pane.details.textContent.includes(f.state.entries[1 - index].path));
    assert.ok(pane.details.textContent.includes(sha(1)));
    press("ArrowDown");
  }
  assert.equal(calls.length, 1);
});

test("the same pair resumes a filtered tab at its checkout, SHA and pixel without re-reading", async () => {
  const f = fixture(chain(251, 0), chain(251, 0), true);
  const original = JSON.stringify(f.state);
  const visible = [];
  const { pane, calls, press, scroll, deliver } = await openPair(f, open => visible.push(open));
  pane.next.onclick();
  await deliver(100);
  pane.select(29);
  scroll(623.5);
  const unfiltered = pane.position();
  pane.setSource("target");
  pane.search.value = "item 1";
  pane.search.oninput({});
  pane.select(57);
  scroll(1512.5);
  const filtered = pane.position();
  press("Escape");
  assert.equal(pane.visible, false);
  pane.open();
  assert.equal(calls.length, 2);
  assert.deepEqual(visible, [true, false, true]);
  assert.equal(pane.mode, "target");
  assert.equal(pane.search.value, "item 1");
  assert.equal(pane.rows.length, 111);
  assert.ok(pane.rows.every(r => r.source === "target"));
  assert.deepEqual(pane.position(), filtered);
  pane.search.value = "";
  pane.search.oninput({});
  pane.setSource("all");
  assert.deepEqual(pane.position(), unfiltered);
  assert.equal(JSON.stringify(f.state), original);
  pane.close();
  assert.equal(pane.rows.length, 0);
  pane.open();
  await deliver(0);
  assert.equal(calls.length, 3);
  assert.equal(pane.active, 0);
});

test("a suspended tab forgets a changed layout even when both checkout IDs still match", async () => {
  const f = fixture(chain(2, 0), chain(2, 0), true);
  const { pane, calls, deliver } = await openPair(f);
  pane.setSource("viewer");
  pane.suspend();
  f.state.revision++;
  pane.open();
  assert.equal(pane.rows.length, 0);
  await deliver(0);
  assert.equal(calls.length, 2);
  assert.equal(pane.mode, "all");
  pane.suspend();
  f.state.tabs = [2];
  pane.open();
  assert.equal(pane.visible, false);
  assert.equal(pane.rows.length, 0);
  assert.equal(calls.length, 2);
});

test("layout drift before dispatch or before publication retires the entire pair", async () => {
  for (const inFlight of [false, true]) {
    const f = fixture(chain(201, 0), chain(201, 0), true);
    const { pane, calls } = await openPair(f);
    if (inFlight) pane.next.onclick();
    f.state.revision++;
    if (inFlight) {
      calls[1].resolve(f.get(100));
      await pane.settled();
    } else pane.next.onclick();
    assert.equal(calls.length, inFlight ? 2 : 1);
    assert.equal(pane.visible, false);
    assert.equal(pane.rows.length, 0);
    assert.equal(pane.details.textContent, "");
  }
});

test("suspending a pending continuation aborts it and a late result cannot displace the new tab", async () => {
  const f = fixture(chain(201, 0), chain(201, 0), true);
  const { pane, calls, deliver } = await openPair(f);
  pane.next.onclick();
  const stopped = pane.settled();
  pane.suspend();
  assert.equal(calls[1].signal.aborted, true);
  assert.equal(pane.visible, false);
  pane.open();
  await deliver(0);
  pane.setSource("target");
  pane.select(27);
  const after = pane.position();
  calls[1].resolve(f.get(100));
  await stopped;
  assert.equal(calls.length, 3);
  assert.equal(pane.rows.length, 100);
  assert.deepEqual(pane.position(), after);
});

test("a failed continuation is never parked for later use", async () => {
  const f = fixture(chain(101, 0), chain(101, 0), true);
  const { pane, calls, deliver } = await openPair(f);
  pane.setSource("target");
  pane.next.onclick();
  const inconsistent = f.get(100);
  inconsistent.viewer.snapshot = "unrelated";
  calls[1].resolve(inconsistent);
  await pane.settled();
  assert.equal(pane.failed, true);
  pane.suspend();
  assert.equal(pane.visible, false);
  pane.open();
  assert.equal(pane.rows.length, 0);
  await deliver(0);
  assert.equal(calls.length, 3);
  assert.equal(pane.mode, "all");
});

test("separate panes never share a filter or a parked reading position", async () => {
  const f = fixture(chain(80, 0), chain(80, 0), true);
  const first = await openPair(f);
  first.pane.setSource("viewer");
  first.pane.select(28);
  const position = first.pane.position();
  first.pane.suspend();
  const second = await openPair(f);
  second.pane.setSource("target");
  second.pane.select(44);
  first.pane.open();
  assert.equal(first.calls.length, 1);
  assert.deepEqual(first.pane.position(), position);
  assert.equal(first.pane.mode, "viewer");
  assert.equal(second.pane.mode, "target");
  assert.equal(second.pane.active, 44);
});

test("scroll and keys on an exhausted source cannot drain the other HEAD in the background", async () => {
  for (const side of ["viewer", "target"]) {
    const f = fixture(chain(side === "viewer" ? 100 : 211, 0), chain(side === "target" ? 100 : 211, 500));
    const { pane, calls, scroll, press, deliver } = await openPair(f);
    assert.match(pane.sources.textContent, /partial/);
    assert.match(pane.sources.textContent, /local end/);
    pane.setSource(side);
    scroll(2700);
    pane.list.onwheel({ deltaY: 1 });
    press("End");
    press("ArrowDown");
    assert.equal(calls.length, 1);
    assert.equal(pane.active, 99);
    pane.setSource(side === "viewer" ? "target" : "viewer");
    press("End");
    assert.equal(calls.length, 2);
    pane.setSource(side);
    await deliver(100);
    assert.equal(pane.rows.length, 100);
    assert.ok(pane.rows.every(row => row.source === side));
  }
});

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
  assert.equal(pane.rows[100].source, "target");
  assert.equal(pane.rows[100].commit.sha, sha(100));
  assert.notEqual(pane.rows[99].key, pane.rows[100].key);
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
  assert.equal(pane.rows[pane.active].source, "target");
  assert.equal(pane.rows[pane.active].commit.sha, sha(1));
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
