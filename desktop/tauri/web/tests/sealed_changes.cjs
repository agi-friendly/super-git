// The native check verifies Git contents. Here the same pane runs with no
// preview or writer code loaded, including when a write bridge is supplied.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = readFileSync(join(__dirname, "../src/changes.ts"), "utf8");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({ ChangesPane, changesMode })");

function change(path, xy, original = null) {
  return { path, index: xy[0], worktree: xy[1], original, conflict: false };
}

function list(id = 0) {
  return {
    kind: "list", name: id ? "Meadow" : "Harbor", branch: "main", head: "a".repeat(40),
    snapshot: (id ? "e" : "b").repeat(64),
    rows: [
      change("after.txt", "R ", "before.txt"), change("binary.bin", " M"),
      change("crlf.txt", " M"), change("delete.txt", " D"), change("mixed.txt", "MM"),
      change("notes/한글 문서.txt", "??"), change("staged.txt", "M "), change("unstaged.txt", " M"),
    ],
  };
}

function setup(read) {
  class Node {
    children = [];
    dataset = {};
    attrs = {};
    listeners = {};
    classList = { add() {}, toggle: (key, value) => { this[key] = value; } };
    addEventListener(key, fn) { this.listeners[key] = fn; }
    querySelectorAll(selector) {
      assert.equal(selector, ".changes-file");
      return this.children.flatMap(node => node.className === "changes-file" ? node : node.querySelectorAll(selector));
    }
    append(...nodes) { this.children.push(...nodes); }
    replaceChildren(...nodes) { this.children = nodes; }
    setAttribute(key, value) { this.attrs[key] = value; }
  }
  class Button extends Node {
    closest() { return this.collapsed; }
    focus() { document.activeElement = this; }
    click() { if (!this.disabled) this.onclick(); }
  }
  const document = {
    createElement: tag => tag === "button" ? new Button() : new Node(),
    createDocumentFragment: () => new Node(),
  };
  const closed = [];
  const { ChangesPane, changesMode } = script.runInNewContext({
    AbortController, document, HTMLButtonElement: Button, Option: class {},
    window: { sg: { closeSealedChanges: async () => { closed.push(true); } } },
  });
  const state = {
    revision: 2, entries: [0, 1].map(id => ({ id, name: list(id).name, main: true, available: false })),
    target: 0, viewing: 1, tabs: [1], draft: "keep", spaces: [{ members: [1, 0] }],
  };
  const info = { practice: true, workspace: state, sealed_changes: true, secondary: false };
  const calls = [];
  const pane = new ChangesPane(new Node(), async (request, signal) => {
    calls.push({ ...request });
    if (read) return read(request, signal);
    return request.kind === "list" ? list(state.target) : { ...request, patch: "patch " + request.side };
  }, () => {}, () => state, changesMode(info), {});
  const rows = () => pane.files.querySelectorAll(".changes-file");
  const row = n => rows().find(button => button.dataset.row === String(n));
  return { pane, rows, row, state, changesMode, info, calls, closed, document };
}

test("only a primary sealed practice grants the read pane, with neither preview nor writer", async () => {
  const { pane, state, changesMode, info, closed } = setup();
  for (const override of [{ practice: false }, { secondary: true }, { workspace: null }, { sealed_changes: false }]) {
    assert.equal(changesMode({ ...info, ...override }), null);
  }
  assert.equal(changesMode({ ...info, sample_changes: true }), "sealed");
  assert.equal(pane.preview, undefined);
  assert.equal(pane.writer, undefined);
  for (const target of [0, 1]) {
    state.target = target;
    const before = JSON.stringify(state);
    await pane.open();
    assert.equal(pane.target.textContent,
      ["Work Target #" + target, list(target).name, "main", list(target).head].join(" · "));
    assert.equal(pane.count.textContent, "8 / 8");
    pane.close();
    pane.close();
    assert.equal(closed.length, target + 1);
    assert.equal(JSON.stringify(state), before);
  }
});

test("mixed sides share the pinned ticket across tree and flat view, without an implied staged pick", async () => {
  const { pane, calls, row, rows } = setup();
  await pane.open();
  assert.match(row(4).title, /MM/);
  row(4).click();
  await pane.settled();
  assert.equal(pane.patch.textContent, "patch staged");
  pane.working.click();
  await pane.settled();
  pane.layout.click();
  assert.equal(pane.patch.textContent, "patch unstaged");
  assert.equal(row(4).attrs["aria-current"], "true");
  assert.deepEqual(calls, [{ kind: "list" }, ...["staged", "unstaged"].map(side =>
    ({ kind: "diff", snapshot: list().snapshot, row: 4, side }))]);
  for (const [filter, count] of [["staged", 3], ["unstaged", 6], ["all", 8]]) {
    pane.filter.value = filter;
    pane.filter.onchange();
    assert.equal(rows().length, count);
    assert.equal(pane.patch.textContent, "");
    row(4).click();
    await pane.settled();
    assert.equal(calls.at(-1).side, filter === "unstaged" ? "unstaged" : "staged");
  }
});

test("search waits for composition, matches normalized and original paths, and retains the native row", async () => {
  const { pane, row, rows, calls } = setup();
  await pane.open();
  pane.search.value = "한글".normalize("NFD");
  pane.search.oninput({ isComposing: true });
  assert.equal(rows().length, 8);
  pane.search.listeners.compositionend();
  assert.equal(rows().length, 1);
  row(5).click();
  await pane.settled();
  assert.ok(pane.staged.disabled);
  assert.equal(calls.at(-1).row, 5);
  assert.equal(calls.at(-1).side, "unstaged");
  pane.search.value = "before.txt";
  pane.search.oninput({});
  assert.equal(pane.patch.textContent, "");
  row(0).click();
  await pane.settled();
  assert.equal(pane.path.textContent, "before.txt → after.txt");
  assert.ok(pane.working.disabled);
});

test("arrows skip collapsed rows and leave modified and IME keys alone", async () => {
  const { pane, row, calls, document } = setup();
  await pane.open();
  row(5).collapsed = true;
  const key = { key: "ArrowDown", target: row(4), preventDefault() {} };
  for (const extra of [{ isComposing: true }, { keyCode: 229 }, { ctrlKey: true }, { metaKey: true },
    { shiftKey: true }, { altKey: true }, { target: pane.search }]) {
    pane.files.onkeydown({ ...key, ...extra, preventDefault: () => assert.fail() });
  }
  assert.equal(calls.length, 1);
  pane.files.onkeydown(key);
  await pane.settled();
  assert.equal(document.activeElement, row(6));
  assert.equal(calls.at(-1).row, 6);
  pane.files.onkeydown({ ...key, target: row(6), key: "ArrowUp" });
  await pane.settled();
  assert.equal(document.activeElement, row(4));
  assert.equal(calls.at(-1).row, 4);
});

test("incomplete status and failed or mismatched comparisons invalidate the entire observation", async () => {
  let badList, badDiff;
  const { pane, row, rows } = setup(request => {
    if (request.kind === "list") return badList ?? list();
    if (badDiff === null) throw Error("private diagnostic");
    return { ...request, patch: "verified", ...badDiff };
  });
  function unknown() {
    assert.ok(pane.status.warning && pane.staged.disabled && pane.working.disabled);
    assert.match(pane.status.textContent, /Working status unknown/);
    assert.doesNotMatch(pane.status.textContent, /private/);
    assert.equal(rows().length, 0);
    for (const item of [pane.path, pane.patch, pane.target, pane.count]) assert.equal(item.textContent, "");
  }
  for (const wrong of [null, { patch: "" }, { side: "staged" }, { snapshot: list(1).snapshot }, { row: 1 }]) {
    badDiff = undefined;
    await pane.open();
    row(4).click();
    await pane.settled();
    assert.equal(pane.patch.textContent, "verified");
    badDiff = wrong;
    pane.working.click();
    await pane.settled();
    unknown();
  }
  for (const wrong of [{ rows: [] }, { rows: Array(8).fill(list().rows[0]) }, { snapshot: "bad" },
    { name: list(1).name }, { head: null }, { branch: "other" }]) {
    badList = { ...list(), ...wrong };
    await pane.refresh();
    unknown();
  }
});

test("late responses cannot repaint after cancel, close, repin, revision or grant replacement", async () => {
  for (const phase of ["list", "diff"]) for (const action of ["cancel", "close", "repin", "revision", "renew"]) {
    let finish, pending;
    const { pane, row, state, closed } = setup((request, signal) => {
      if (request.kind !== phase) return list();
      pending = signal;
      return new Promise(resolve => {
        finish = () => resolve(phase === "list" ? list() : { ...request, patch: "stale" });
      });
    });
    const opened = pane.open();
    if (phase === "diff") { await opened; row(4).click(); }
    if (action === "cancel") pane.cancel.click();
    if (action === "close") pane.close();
    if (action === "repin") state.target = 1;
    if (action === "revision") state.revision++;
    if (action === "renew") state.entries[0] = { ...state.entries[0] };
    finish();
    await pane.settled();
    assert.ok(pending.aborted);
    assert.equal(pane.patch.textContent, "");
    if (action === "cancel") assert.match(pane.status.textContent, /cancelled/);
    else assert.ok(pane.root.hidden && closed.length === 1);
  }
});

test("a late refusal for a previous row cannot clear a newer verified comparison", async () => {
  let fail;
  const { pane, row } = setup(request => {
    if (request.kind === "list") return list();
    if (request.row === 0) return new Promise((_, reject) => { fail = reject; });
    return { ...request, patch: "latest" };
  });
  await pane.open();
  row(0).click();
  row(4).click();
  fail(Error("private diagnostic"));
  await pane.settled();
  assert.equal(pane.patch.textContent, "latest");
  assert.equal(pane.path.textContent, "mixed.txt");
  assert.equal(pane.status.warning, false);
});
