// Renderer state only. Native profile writes and checkout proofs have their
// own tests. The hidden ManagerPractice probe drives the actual dialog.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

function node() {
  return {
    classList: { toggle() {}, add() {} }, events: {}, value: "", children: [],
    addEventListener(name, callback) { this.events[name] = callback; },
    append(...items) { this.children.push(...items); }, replaceWith() {}, setAttribute() {}, focus() {},
    replaceChildren(...nodes) { this.children = nodes; this.textContent = ""; },
    showModal() { this.open = true; }, close() { this.open = false; },
  };
}

const source = ["ime", "manager", "draft"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const window = {addEventListener() {}, clearTimeout() { this.expire = null; }, setTimeout(fn) { this.expire = fn; }};
const { DraftEditor, draftIssue } = new vm.Script(outputText + "\n({DraftEditor, draftIssue})")
  .runInNewContext({ TextEncoder, AbortController, window, document: { createElement: node, querySelector: () => null } });

const current = { head: "f".repeat(40), branch: "review" };
const blank = { target: 0, message: "", saved: false, current, basis: null, mode: "editable", token: "initial" };
const message = "  길\n<draft> " + "한글".normalize("NFD") + "\n";
const saved = { ...blank, message, saved: true, basis: current, token: "next" };

function setup(...replies) {
  const requests = [];
  const pins = replies[0]?.references ? replies.shift() : undefined;
  const state = {
    target: 0, viewing: 1, tabs: [1],
    entries: [0, 1].map(id => ({ id, name: "Same", path: "Folder " + id })),
  };
  const editor = new DraftEditor(node(), () => state, async intent => {
    requests.push({ ...intent });
    const reply = replies.shift();
    if (reply instanceof Error) throw reply;
    return reply;
  }, pins);
  editor.open();
  return { editor, requests, state };
}

function edit(editor, text) {
  editor.message.value = text;
  editor.message.oninput();
}

test("draft limits count UTF-8 without splitting text or normalizing Hangul", () => {
  const exact = "한".repeat(21844) + "📝";
  assert.equal(draftIssue(exact), "");
  assert.match(draftIssue(exact + "a"), /UTF-8/);
  assert.ok(draftIssue("\0"));
  assert.ok(draftIssue("\ud800"));
});

test("failed save retains exact text, retry uses the original token, and duplicate presses do nothing", async () => {
  const { editor, requests } = setup(blank, new Error("private diagnostic"), saved);
  await editor.settled();
  assert.match(editor.target.textContent, /Outside tabs/);
  edit(editor, message);
  editor.save.onclick();
  editor.save.onclick();
  editor.cancel.onclick();
  assert.ok(editor.isOpen && editor.message.readOnly);
  await editor.settled();
  assert.doesNotMatch(editor.status.textContent, /private/);
  assert.equal(editor.message.value, message);
  assert.equal(editor.save.textContent, "Retry Save");
  editor.save.onclick();
  await editor.settled();
  const save = { kind: "save", token: blank.token, message };
  assert.deepEqual(requests, [{ kind: "open" }, save, save]);
  assert.ok(editor.save.disabled);
  assert.equal(editor.status.textContent, "Saved locally");
});

test("a late read cannot restore another pinned editor or its undo history", async () => {
  let resolve;
  const delayed = new Promise(finish => { resolve = finish; });
  const { editor, state } = setup(delayed, { ...blank, target: 1 });
  const first = editor.settled();
  const field = editor.message;
  editor.cancel.onclick();
  state.target = 1;
  editor.open();
  await editor.settled();
  assert.notEqual(field, editor.message);
  edit(editor, "new");
  resolve(saved);
  await first;
  assert.equal(editor.message.value, "new");
  assert.equal(editor.view.target, 1);
});

test("moved HEAD displays both bases and requires explicit message-only confirmation", async () => {
  const now = { head: "a".repeat(40), branch: null };
  const { editor, requests } = setup({ ...saved, current: now, mode: "review" },
    { ...saved, basis: now, current: now, token: "reviewed" });
  await editor.settled();
  assert.ok(editor.message.readOnly && editor.save.hidden);
  assert.ok(editor.basis.textContent.includes(current.head));
  assert.ok(editor.current.textContent.includes(now.head));
  editor.restore.onclick();
  editor.back.onclick();
  assert.equal(requests.length, 1);
  editor.restore.onclick();
  editor.confirm.onclick();
  await editor.settled();
  assert.deepEqual(requests[1], { kind: "restore", token: saved.token });
  assert.equal(editor.message.value, message);
  assert.ok(!editor.message.readOnly);
});

test("unavailable pinned checkout stays read-only and discard requires confirmation", async () => {
  const { editor, requests } = setup({ ...saved, current: null, mode: "unavailable" },
    { ...blank, current: null, mode: "unavailable", token: "cleared" });
  await editor.settled();
  assert.ok(editor.message.readOnly && editor.save.hidden && editor.restore.hidden);
  editor.discard.onclick();
  editor.back.onclick();
  assert.equal(requests.length, 1);
  assert.equal(editor.message.value, message);
  editor.discard.onclick();
  editor.confirm.onclick();
  await editor.settled();
  assert.deepEqual(requests[1], { kind: "discard", token: saved.token });
  assert.ok(editor.message.readOnly && !editor.message.value);
});

test("empty text is not an implicit discard and a replacement pin never gets an old save", async () => {
  const { editor, requests, state } = setup(saved);
  await editor.settled();
  edit(editor, "");
  editor.save.onclick();
  assert.ok(editor.save.disabled);
  edit(editor, "  ");
  assert.ok(!editor.save.disabled);
  state.target = 1;
  editor.save.onclick();
  assert.ok(editor.message.readOnly);
  assert.deepEqual(requests, [{ kind: "open" }]);
});

test("Process-only IME confirmation protects the first Enter and keeps subsequent multiline input native", async () => {
  const { editor, requests } = setup(blank);
  await editor.settled();
  editor.message.onkeydown({ key: "Process", keyCode: 229, code: "KeyG" });
  edit(editor, "한글");
  let prevented = 0;
  const enter = { key: "Enter", code: "Enter", preventDefault() { prevented++; } };
  editor.message.onkeydown(enter);
  assert.equal(prevented, 1);
  editor.message.onkeyup(enter);
  editor.message.onkeydown(enter);
  assert.equal(prevented, 1);
  assert.equal(requests.length, 1);
});

test("Show pins is explicit and preserves local edits, caret and the saved token", async () => {
  const requests = [];
  const pins = {async references(view, signal) {
    requests.push({view, signal});
    return {rows: ["reference"], remaining: () => 200};
  }};
  const {editor} = setup(pins, saved);
  await editor.settled();
  const field = editor.message;
  edit(editor, "Unsaved 한글");
  field.selectionStart = 3;
  field.focus = () => assert.fail("Do not focus the editor after reading pins");
  assert.equal(requests.length, 0);
  assert.equal(editor.showPins.hidden, false);
  let prevented = false;
  editor.showPins.onmousedown({preventDefault() { prevented = true; }});
  assert.ok(prevented);
  editor.showPins.onclick();
  await editor.settled();
  assert.deepEqual(editor.references.children, ["reference"]);
  assert.equal(editor.showPins.textContent, "Hide pins");
  assert.equal(requests[0].view.token, saved.token);
  assert.equal(editor.message, field);
  assert.equal(field.value, "Unsaved 한글");
  assert.equal(field.selectionStart, 3);
  assert.equal(field.readOnly, false);
  assert.equal(editor.save.disabled, false);
  window.expire();
  assert.equal(editor.references.hidden, true);
  assert.equal(editor.showPins.textContent, "Show pins");
  assert.ok(requests[0].signal.aborted);
});

test("editor pin reads are cancelled on hide, edit, discard, close, save, IME or target change", async () => {
  for (const action of ["hide", "edit", "discard", "close", "save", "IME", "Process", "move"]) {
    let finish, signal;
    const pins = {references(view, controller) {
      signal = controller;
      return new Promise(resolve => { finish = resolve; });
    }};
    const {editor, state} = setup(pins, saved, {...saved, message: "new"});
    await editor.settled();
    if (action === "save") edit(editor, "new");
    editor.showPins.onclick();
    const pending = editor.settled();
    if (action === "hide") editor.showPins.onclick();
    if (action === "edit") edit(editor, "unsaved");
    if (action === "discard") editor.discard.onclick();
    if (action === "close") editor.cancel.onclick();
    if (action === "save") editor.save.onclick();
    if (action === "IME") editor.message.events.compositionstart();
    if (action === "Process") editor.message.onkeydown({key: "Process", keyCode: 229, code: "KeyG"});
    if (action === "move") { state.target = 1; editor.message.onblur(); }
    assert.equal(signal.aborted, true, action);
    finish({rows: ["late"], remaining: () => Infinity});
    await pending;
    assert.equal(editor.references.hidden, true);
    assert.deepEqual(editor.references.children, []);
  }
});

test("the editor does not query pins for blank, unsaved, unavailable or moved drafts", async () => {
  for (const item of [blank, {...saved, message: "  "}, {...saved, mode: "unavailable"}, {...saved, mode: "review"}]) {
    const pins = {references() { assert.fail("No pin read permitted"); }};
    const {editor} = setup(pins, item);
    await editor.settled();
    assert.equal(editor.showPins.hidden, true);
    editor.showPins.onclick();
  }
});
