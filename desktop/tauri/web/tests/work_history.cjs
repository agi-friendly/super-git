const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["history", "ime", "changes", "work_history"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const script = new vm.Script(ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
}).outputText + "\nWorkHistory");

function element(tag) {
  return {
    tag, children: [], dataset: {}, attrs: {}, value: "",
    append(...items) { this.children.push(...items); },
    replaceChildren(...items) { this.children = items; },
    contains(node) { return this.children.includes(node); },
    setAttribute(key, value) { this.attrs[key] = value; },
    addEventListener(key, handler) { this["on" + key] = handler; },
    querySelectorAll(tag) { return this.children.filter(item => item.tag === tag); },
    querySelector(tag) { return this.querySelectorAll(tag)[0]; },
    showModal() { this.open = true; }, close() { this.open = false; },
    focus() { this.focused = true; },
    set innerHTML(_) { assert.fail("Render local evidence as text only"); },
  };
}
const flatten = node => [node, ...node.children.flatMap(flatten)];
const text = node => flatten(node).map(item => item.textContent).join("\n");

const commit = {
  id: "attempt-2", ordinal: 2, action: "commit", repository: "Atlas", branch: "main",
  head: "a".repeat(40), outcome: "committed", recovered: false,
  pathCount: 1, commit: "b".repeat(40), tree: "c".repeat(40), index: null,
};
const stage = {
  ...commit, id: "attempt-1", ordinal: 1, action: "stage", repository: "Garden", branch: "한글".normalize("NFD"),
  outcome: "staged", recovered: true, commit: null, tree: null, index: "e".repeat(64),
};
const list = (rows = [commit, stage], total = rows.length, offset = 0) =>
  ({ kind: "list", total, offset, ticket: "snapshot-" + offset, rows });
const path = "문서/<test>\n.txt".normalize("NFD");
const detail = (row = commit, verified = row.action) => ({
  kind: "detail", row: {...row}, verified, reason: "", paths: [path],
  author: "Writer <writer@example.test>", date: "2026-01-10", message: "<script>\n  한글  \n",
  patch: "diff --git\n-base\n+<img>\n",
});

async function open(read) {
  const document = { createElement: element, body: element("body"), querySelector: () => null };
  const WorkHistory = script.runInNewContext({document, AbortController});
  const calls = [], signals = [];
  const panel = new WorkHistory((query, signal) => {
    calls.push({...query});
    signals.push(signal);
    return read(query);
  });
  const el = name => flatten(document.body).find(node => node.id === "work-history-" + name);
  panel.button.onclick();
  await panel.settled();
  function filter(value) { el("filter").value = value; el("filter").oninput({}); }
  const buttons = () => el("rows").children;
  const click = async name => { el(name).onclick(); await panel.settled(); };
  return { panel, el, calls, signals, filter, buttons, click };
}

test("opening and filtering read just this page, inspection uses the original slot and full evidence", async () => {
  const {panel, el, calls, filter, buttons} = await open(query =>
    query.kind === "list" ? list() : detail(query.row ? stage : commit));
  assert.ok(el("dialog").open && el("filter").focused);
  assert.match(text(el("dialog")), /Cancellations before approval/);
  assert.doesNotMatch(text(buttons()[0]), /verified|recovered/i);
  assert.match(text(buttons()[1]), /Recovered this session/);
  const original = buttons()[0];
  el("rows").onkeydown({key: "ArrowDown", target: original, preventDefault() {}});
  assert.ok(buttons()[1].focused);
  for (const query of ["한글", "garden", "attempt-1", "staged", stage.index]) {
    filter(query);
    assert.equal(buttons().length, 1);
    assert.equal(buttons()[0].dataset.row, "1");
  }
  original.onclick();
  assert.deepEqual(calls, [{kind: "list", offset: 0}]);
  buttons()[0].onclick();
  await panel.settled();
  assert.deepEqual(calls[1], {kind: "inspect", ticket: "snapshot-0", row: 1});
  assert.equal(el("detail").dataset.verified, "stage");
  assert.ok(text(el("detail")).includes(stage.index));
  assert.ok(!el("message") && !el("patch"));
  filter(commit.commit);
  assert.ok(!el("detail").children.length);
  buttons()[0].onclick();
  await panel.settled();
  assert.equal(el("detail").dataset.verified, "commit");
  assert.match(text(el("detail")), /Author date/);
  for (const value of [commit.id, commit.head, commit.commit, commit.tree, detail().author, detail().date]) {
    assert.ok(text(el("detail")).includes(value));
  }
  assert.equal(el("paths").children[0].textContent, path.replace("\n", "\\u000a"));
  assert.equal(el("message").textContent, detail().message);
  assert.equal(el("patch").textContent, detail().patch);
  el("close").onclick();
  assert.ok(!el("dialog").open && !el("patch") && !buttons().length);
  assert.deepEqual(calls.map(q => q.kind), ["list", "inspect", "inspect"]);
});

test("uncertainty, refusal and stale evidence never turn into a verified patch or an automatic retry", async () => {
  for (const [outcome, proof] of [["pending", "recorded"], ["notApplied", "recorded"], ["committed", "unavailable"]]) {
    const row = outcome === "committed" ? commit : {...commit, outcome, commit: null, tree: null};
    const {panel, el, calls, buttons} = await open(q => q.kind === "list" ? list([row, stage]) :
      {...detail(row, proof), paths: [], reason: "Check the original receipt."});
    buttons()[0].onclick();
    await panel.settled();
    assert.equal(el("detail").dataset.verified, proof);
    assert.match(text(el("detail")), /Check the original receipt/);
    assert.ok(!el("patch") && !el("message"));
    if (outcome === "pending") assert.match(text(el("detail")), /outcome unknown/);
    if (outcome === "notApplied") assert.match(text(el("detail")), /Not applied/);
    assert.deepEqual(calls.map(q => q.kind), ["list", "inspect"]);
  }
});

test("the same SHA in another attempt or repository, missing paths and inconsistent proof fail closed", async () => {
  for (const changed of [{id: "different"}, {repository: "Garden"}, {tree: "f".repeat(40)}, {head: "e".repeat(40)},
    {ordinal: 1}, {recovered: true}, {pathCount: 2}, null, "mismatch"]) {
    const result = changed === null ? {...detail(), paths: []} :
      changed === "mismatch" ? detail(commit, "stage") : detail({...commit, ...changed});
    const {panel, buttons, el} = await open(q => q.kind === "list" ? list() : result);
    buttons()[0].onclick();
    await panel.settled();
    assert.match(text(el("status")), /unavailable or changed/);
    assert.ok(!el("detail").dataset.verified && !el("patch"));
  }
});

test("pagination rotates tickets and a detached button cannot select the same slot on another page", async () => {
  const rows = Array.from({length: 50}, (_, i) => ({...commit, ordinal: 51 - i, id: "attempt-" + (51 - i)}));
  const {panel, buttons, el, calls, click} = await open(q => q.kind === "inspect" ? detail(stage) :
    (q.offset ? list([stage], 51, 50) : list(rows, 51)));
  const first = buttons()[0];
  assert.equal(buttons().length, 50);
  assert.ok(el("newer").disabled && !el("older").disabled);
  await click("older");
  first.onclick();
  assert.equal(calls.length, 2);
  assert.ok(!el("newer").disabled && el("older").disabled);
  buttons()[0].onclick();
  await panel.settled();
  assert.deepEqual(calls.at(-1), {kind: "inspect", ticket: "snapshot-50", row: 0});
  await click("newer");
  assert.deepEqual(calls.at(-1), {kind: "list", offset: 0});
  assert.ok(!el("detail").children.length);
});

test("superseding selection, hiding the row, refreshing or closing discards late evidence", async () => {
  for (const action of ["select", "filter", "refresh", "reopen"]) {
    let release;
    const {panel, signals, el, buttons, filter, click} = await open(q => q.kind === "list" ? list() :
      q.row === 1 ? detail(stage) : new Promise(resolve => { release = resolve; }));
    buttons()[0].onclick();
    const earlier = panel.settled();
    if (action === "select") buttons()[1].onclick();
    if (action === "filter") filter("Garden");
    if (action === "refresh") await click("refresh");
    if (action === "reopen") { panel.close(); panel.open(); }
    assert.ok(signals[1].aborted);
    release(detail());
    await earlier;
    await panel.settled();
    assert.equal(el("detail").dataset.verified, action === "select" ? "stage" : undefined);
    assert.ok(!el("patch"));
  }
});

test("empty history differs from unsafe pages and private errors are not displayed", async () => {
  const empty = await open(() => list([]));
  assert.match(text(empty.el("status")), /No attempts recorded/);
  for (const bad of [list([commit, commit]), list([commit], 51), list([commit, stage], 4097),
    list([{...commit, commit: "short"}, stage]), {...list(), ticket: ""}, null]) {
    const {el, buttons} = await open(() => {
      if (!bad) throw Error("private diagnostic");
      return bad;
    });
    assert.ok(!buttons().length);
    assert.match(text(el("status")), /unavailable or changed/);
    assert.doesNotMatch(text(el("status")), /private/);
  }
});

test("IME composition and the first terminal key neither inspect a record nor dismiss the dialog", async () => {
  const {el, calls, buttons} = await open(() => list());
  const dialog = el("dialog"), filter = el("filter");
  function key(key) {
    const event = {key, code: key, target: filter, stopPropagation() {}, preventDefault() { this.prevented = true; }};
    dialog.onkeydown(event);
    assert.ok(event.prevented);
  }
  filter.oncompositionstart();
  filter.value = "한글";
  filter.oninput({isComposing: true});
  assert.equal(buttons().length, 2);
  filter.oncompositionend();
  key("Escape");
  assert.ok(dialog.open && filter.value && buttons().length === 1);
  key("Enter");
  assert.ok(buttons()[0].focused);
  key("Escape");
  assert.ok(dialog.open && !filter.value);
  key("Escape");
  assert.ok(!dialog.open && calls.length === 1);
});
