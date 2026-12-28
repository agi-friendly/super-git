// Exercise the renderer without any native bridge. The packaged checks
// cover the actual modal, role-specific controls and webview focus.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["ime", "action_palette"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({ActionPalette, logActions, matchActions, supportsActionPalette})");
const logSearchKey = text => text.normalize("NFC").toLowerCase();
const { logActions, matchActions, supportsActionPalette } = script.runInNewContext({ logSearchKey });
const ids = items => Array.from(items, item => item.id);

test("standard log windows can use Find Action, special roles stay isolated", () => {
  for (const practice of [true, false]) {
    assert.equal(supportsActionPalette({practice}), true);
    for (const role of ["workspace_writer", "fetch_example", "sealed_changes", "manager_branches",
        "selected_example", "selected_files"]) {
      assert.equal(supportsActionPalette({practice, [role]: true}), false, role);
    }
  }
});

test("only reviewed log controls are searchable, in stable order for an empty query", () => {
  const expected = ["search", "more", "browse-refs", "newest", "oldest", "back",
    "revision-files", "revision-head", "revision-details"];
  assert.deepEqual(ids(logActions).sort(), expected.sort());
  assert.deepEqual(ids(matchActions(logActions, "  ")), ids(logActions));
  for (const query of ["fetch", "push", "stage", "commit --amend", "<script>"]) {
    assert.equal(matchActions(logActions, query).length, 0);
  }
});

test("titles, shortcuts and composed or decomposed Korean aliases resolve to the original actions", () => {
  for (const [query, id] of [["검색", "search"], ["브랜치", "browse-refs"], ["변경 파일", "revision-details"],
      ["파일 이력", "revision-files"], ["최초", "oldest"]]) {
    const action = logActions.find(item => item.id === id);
    for (const text of [query, query.normalize("NFD"), action.title.toUpperCase()]) {
      assert.ok(matchActions(logActions, "  " + text + "  ").includes(action), text);
    }
  }
  assert.ok(ids(matchActions(logActions, "f3")).includes("more"));
  assert.deepEqual(ids(matchActions(logActions, "Ctrl+F")), ["search"]);
  assert.deepEqual(ids(matchActions(logActions, "Cmd+Shift+B")), ["browse-refs"]);
  assert.deepEqual(ids(matchActions(logActions, "ctrl+shift+b")), ["browse-refs"]);
  assert.deepEqual(ids(matchActions(logActions.filter(item => item.id !== "more"), "f3")), []);
});

function setup() {
  class Element {
    dataset = {};
    attributes = {};
    children = [];
    isConnected = true;
    value = "";
    open = false;
    addEventListener(type, fn) { this["on" + type] = fn; }
    setAttribute(key, value) { this.attributes[key] = value; }
    removeAttribute(key) { delete this.attributes[key]; }
    replaceChildren(...items) { this.children = items; }
    append(...items) { this.children.push(...items); }
    contains(item) { return this.children.includes(item); }
    closest(selector) { return this.editor && selector.includes("input") ? this : null; }
    focus() { document.activeElement = this; }
    click() { this.onclick?.(); }
    scrollIntoView() {}
    showModal() { this.open = true; }
    close() { this.open = false; }
  }
  const nodes = new Map();
  function ui(id) {
    if (!nodes.has(id)) nodes.set(id, Object.assign(new Element(), { id }));
    return nodes.get(id);
  }
  const document = Object.assign(new Element(), {
    activeElement: ui("history"), createElement: () => new Element(),
    getElementById: id => nodes.get(id), querySelector: () => null,
  });
  const { ActionPalette } = script.runInNewContext({
    ui, logSearchKey, document, Element, HTMLElement: Element, window: new Element(),
  });
  const calls = [];
  for (const {id} of logActions) ui(id).onclick = () => calls.push(id);
  const log = {repo: {id: 1, available: true}, revision: 2, snapshot: "checked", scope: "HEAD",
    busy: false, error: "", rows: [{sha: "a"}], selected: new Set(["a"]), active: 0};
  ui("scope").value = log.scope;
  const palette = new ActionPalette(log, () => false);
  palette.refresh();
  const dialog = ui("action-palette"), input = ui("action-query");
  const rows = () => ui("action-results").children.filter(row => row.dataset.action);
  const key = (key, extra = {}) => dialog.onkeydown({key, target: input, preventDefault() {}, ...extra});
  function search(text) {
    input.value = text;
    input.oninput({});
  }
  return {ui, log, document, dialog, input, rows, key, calls, search, open: () => ui("find-action").click()};
}

test("typing and navigating do not run anything, Escape restores the log and Enter invokes one button", () => {
  const f = setup();
  f.open();
  assert.equal(f.document.activeElement, f.input);
  f.key("ArrowDown");
  assert.equal(f.input.attributes["aria-activedescendant"], f.rows()[1].id);
  f.search("브랜치");
  f.key("Escape");
  assert.equal(f.dialog.open, false);
  assert.equal(f.document.activeElement, f.ui("history"));
  assert.deepEqual(f.calls, []);
  f.open();
  f.search("브랜치");
  f.key("Enter");
  assert.deepEqual(f.calls, ["browse-refs"]);
  assert.equal(f.dialog.open, false);
});

test("Find in History only focuses the existing search, preserving the current log query", () => {
  const f = setup();
  const search = f.ui("search");
  search.value = "Original query";
  f.open();
  f.search("검색");
  f.key("Enter");
  assert.equal(f.document.activeElement, search);
  assert.equal(search.value, "Original query");
  assert.deepEqual(f.calls, []);
});

test("a visible option click routes to the existing control, never a hidden or disabled command", () => {
  const f = setup();
  f.ui("more").disabled = true;
  f.ui("revision-head").hidden = true;
  f.open();
  assert.ok(!f.rows().some(row => ["more", "revision-head"].includes(row.dataset.action)));
  f.rows().find(row => row.dataset.action === "oldest").click();
  assert.deepEqual(f.calls, ["oldest"]);
});

test("no action can run without an available, idle log snapshot", () => {
  for (const invalid of [f => f.log.repo.available = false, f => f.log.busy = true,
      f => f.log.snapshot = "", f => f.log.error = "unavailable"]) {
    const f = setup();
    invalid(f);
    f.open();
    assert.equal(f.dialog.open, false);
    assert.deepEqual(f.calls, []);
  }
});

test("changes while the palette is open cannot retarget a stale result", () => {
  for (const drift of [f => f.log.revision++, f => f.log.busy = true,
      f => f.log.selected.clear(), f => f.ui("scope").value = "ALL",
      f => f.ui("search").value = "new query", f => f.ui("manager-toggle").disabled = true,
      f => f.ui("oldest").disabled = true, f => f.ui("oldest").hidden = true]) {
    const f = setup();
    f.open();
    const row = f.rows().find(row => row.dataset.action === "oldest");
    drift(f);
    row.click();
    assert.deepEqual(f.calls, []);
  }
});

test("filtering detaches the old option even when the same action still matches", () => {
  const f = setup();
  f.open();
  const old = f.rows().find(row => row.dataset.action === "oldest");
  f.search("최초");
  old.click();
  assert.deepEqual(f.calls, []);
  assert.equal(f.dialog.open, true);
  f.key("Enter");
  assert.deepEqual(f.calls, ["oldest"]);
});

test("a focus handler changing the snapshot during close invalidates the chosen action", () => {
  const f = setup();
  f.open();
  f.search("브랜치");
  f.ui("history").focus = () => { f.log.snapshot = "different"; };
  f.key("Enter");
  assert.equal(f.log.snapshot, "different");
  assert.deepEqual(f.calls, []);
});

test("Process-only Korean input consumes the first Enter and repeats, then accepts a fresh press", () => {
  const f = setup();
  f.open();
  f.key("Process", {code: "KeyR", keyCode: 229});
  f.search("최초");
  f.key("Enter");
  f.key("Enter", {repeat: true});
  assert.equal(f.dialog.open, true);
  assert.deepEqual(f.calls, []);
  f.input.onkeyup({key: "Enter"});
  f.key("Enter");
  assert.deepEqual(f.calls, ["oldest"]);
});

test("a shifted Process or 229 still protects the first Korean confirmation", () => {
  for (const flags of [{key: "Process", code: "KeyR"}, {key: "R", keyCode: 229, code: "KeyR"}]) {
    const f = setup();
    f.open();
    f.key(flags.key, {...flags, shiftKey: true});
    f.search("최초");
    f.key("Enter");
    assert.equal(f.dialog.open, true);
    assert.deepEqual(f.calls, []);
    f.input.onkeyup({key: "Enter"});
    f.key("Enter");
    assert.deepEqual(f.calls, ["oldest"]);
  }
});

test("Escape during preedit and its native cancel event do not dismiss the picker", () => {
  const f = setup();
  f.open();
  f.input.oncompositionstart();
  f.key("Escape", {isComposing: true});
  const cancel = {preventDefault() { this.defaultPrevented = true; }};
  f.dialog.oncancel(cancel);
  assert.equal(cancel.defaultPrevented, true);
  f.input.oncompositionend();
  assert.equal(f.dialog.open, true);
  f.input.onkeyup({key: "Escape"});
  f.key("Escape");
  assert.equal(f.dialog.open, false);
  assert.deepEqual(f.calls, []);
});

test("the shortcut leaves editors and composition alone", () => {
  const f = setup();
  const shortcut = {key: "A", code: "KeyA", shiftKey: true, metaKey: false, ctrlKey: true,
    target: f.ui("history"), preventDefault() { this.defaultPrevented = true; }};
  for (const flags of [{target: Object.assign(f.ui("search"), {editor: true})},
      {isComposing: true}, {keyCode: 229}, {repeat: true}]) {
    const event = {...shortcut, ...flags};
    f.document.onkeydown(event);
    assert.ok(!event.defaultPrevented && !f.dialog.open);
  }
  f.document.onkeydown(shortcut);
  assert.ok(shortcut.defaultPrevented && f.dialog.open);
});
