const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["ime", "history", "manager", "worktree_table"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\nWorktreeTable");
const main = {
  id: 0, name: "Bay", alias: "Sky", path: "/fixture/Bay", main: true, viewing: true, target: false,
  branch: "main", sha: "a".repeat(40), subject: "별빛 <script>", timestamp: 0, state: "checked", evidence: "log",
};
const linked = {
  ...main, id: 2, path: "/fixture/지점/Bay", main: false, viewing: false, target: true,
  branch: "feature", evidence: "ref",
};
const older = {
  ...linked, id: 1, alias: "Apricot", path: "/fixture/Older", sha: "b".repeat(64), timestamp: -1,
  branch: null, subject: "",
};
const empty = {
  ...older, id: 3, alias: null, sha: null, timestamp: null, subject: null, state: "unborn", evidence: "none",
};

function harness(data) {
  const nodes = new Map();
  const sorters = {};
  function node(tag) {
    return {
      tag, children: [], attributes: {}, dataset: {}, open: false,
      set id(value) { nodes.set(value, this); }, setAttribute(k, v) { this.attributes[k] = v; },
      removeAttribute(k) { delete this.attributes[k]; },
      addEventListener(key, handler) { this["on" + key] = handler; },
      append(...items) {
        for (const item of items) {
          this.children.push(item);
          if (item.dataset.sort) sorters[item.dataset.sort] = this;
        }
      },
      replaceChildren(fragment) { this.children = fragment?.children || []; },
      get rows() { return this.children; },
      insertCell() { const cell = node("td"); this.append(cell); return cell; },
      showModal() { this.open = true; }, close() { this.open = false; },
      focus() { document.activeElement = this; }, scrollIntoView() {},
    };
  }
  const document = { body: node("body"), createElement: node, createDocumentFragment: node };
  const WorktreeTable = script.runInNewContext({ document });
  const panel = new WorktreeTable();
  const trigger = node("button");
  panel.open(data, trigger);
  const el = key => nodes.get("worktree-heads" + (key ? "-" + key : ""));
  const filter = text => { el("search").value = text; el("search").oninput({}); };
  const sort = key => sorters[key].children[0].onclick();
  const rows = () => el("rows").children;
  const ids = () => rows().map(row => Number(row.dataset.id));
  const selected = () => rows().find(row => row.attributes["aria-selected"] === "true");
  return { document, panel, trigger, el, filter, sort, sorters, rows, ids, selected };
}

test("matching aliases, subjects and SHA stay distinct by checkout through search and sort", () => {
  const h = harness([main, linked, older]);
  assert.deepEqual(h.ids(), [1, 0, 2]);
  h.filter("sky");
  assert.deepEqual(h.ids(), [0, 2]);
  assert.equal(h.rows()[0].children[0].children[0].children[1].textContent, "Viewing");
  assert.equal(h.rows()[1].children[0].children[0].children[1].textContent, "Work Target");
  h.rows()[1].onclick();
  h.filter("별빛".normalize("NFD"));
  h.sort("branch");
  assert.deepEqual(h.ids(), [2, 0]);
  assert.equal(h.el("path").textContent, linked.path);
  assert.equal(h.el("sha").textContent, linked.sha);
  assert.equal(h.el("subject").textContent, linked.subject);
  assert.equal(h.el("subject").children.length, 0);
  assert.match(h.el("evidence").textContent, /family/);
  h.filter("지점".normalize("NFD"));
  assert.deepEqual(h.ids(), [2]);
  h.filter("BAY");
  assert.deepEqual(h.ids(), [2, 0, 1]);
  h.filter(older.sha.toUpperCase());
  assert.equal(h.el("sha").textContent, older.sha);
  assert.equal(h.rows()[0].children[1].textContent, "Detached HEAD");
  h.filter("missing");
  assert.equal(h.el("detail").children.length, 0);
  assert.equal(h.el("empty").hidden, false);
  h.filter("FEATURE");
  assert.equal(h.selected().dataset.id, "2");
});

test("UTC seconds include epoch zero, missing dates always follow ties in both directions", () => {
  const h = harness([empty, main, linked, older]);
  h.sort("date");
  assert.deepEqual(h.ids(), [0, 2, 1, 3]);
  assert.equal(h.sorters.date.attributes["aria-sort"], "descending");
  assert.equal(h.rows()[0].children[4].textContent, "1970-01-01 00:00:00");
  assert.equal(h.rows()[2].children[4].textContent, "1969-12-31 23:59:59");
  h.sort("date");
  assert.deepEqual(h.ids(), [1, 0, 2, 3]);
  assert.equal(h.sorters.date.attributes["aria-sort"], "ascending");
  assert.equal(h.rows()[3].children[4].textContent, "Unknown");
});

test("unchecked, unborn, detached and unavailable do not imply a clean checkout", () => {
  const h = harness([main, empty, {...empty, id: 4, state: "unchecked"}, {...empty, id: 5, state: "unavailable"}]);
  h.sort("branch");
  assert.deepEqual(h.rows().map(row => row.children[1].textContent),
    ["main", "Unborn · no commit", "Not checked", "Unavailable"]);
  assert.deepEqual(h.rows().map(row => row.children[5].textContent),
    [...Array(3).fill("Unknown (not checked)"), "Unavailable"]);
});

test("page controls and row keys cross 100 without mounting the rest of the snapshot", () => {
  const many = Array.from({ length: 237 }, (_, id) => ({ ...main, id, alias: "Space " + id }));
  const h = harness(many);
  const press = key => h.selected().onkeydown({ key, preventDefault() {} });
  assert.equal(h.rows().length, 100);
  h.rows()[99].onclick();
  press("ArrowDown");
  assert.equal(h.selected().dataset.id, "100");
  assert.equal(h.document.activeElement, h.selected());
  press("ArrowUp");
  assert.equal(h.selected().dataset.id, "99");
  press("End");
  assert.equal(h.rows().length, 37);
  assert.equal(h.selected().dataset.id, "236");
  assert.equal(h.el("next").disabled, true);
  h.el("prev").onclick();
  assert.equal(h.selected().dataset.id, "100");
  press("Home");
  assert.equal(h.selected().dataset.id, "0");
  h.filter("Space 235");
  assert.deepEqual(h.ids(), [235]);
  assert.equal(h.el("next").hidden, true);
});

test("composition protects focus and Escape, Find stays inside the dialog and close returns to the trigger", () => {
  const h = harness([main, older]);
  const field = h.el("search");
  const enter = { key: "Enter", code: "Enter", preventDefault() {} };
  field.oncompositionstart();
  h.filter("별빛");
  assert.equal(h.rows().length, 2);
  h.el().oncancel(enter);
  assert.ok(h.panel.isOpen());
  field.oncompositionend();
  assert.equal(h.rows().length, 1);
  field.onkeydown(enter);
  assert.equal(h.document.activeElement, field);
  field.onkeyup(enter);
  field.onkeydown(enter);
  assert.equal(h.document.activeElement, h.selected());
  h.el().onkeydown({ key: "f", ctrlKey: true, metaKey: false, preventDefault() {} });
  assert.equal(h.document.activeElement, field);
  field.onkeydown({ key: "Escape", preventDefault() {} });
  assert.equal(h.panel.isOpen(), false);
  assert.equal(h.document.activeElement, h.trigger);
  assert.equal(h.rows().length, 0);
  h.panel.open([older], h.trigger);
  assert.equal(field.value, "");
  assert.equal(h.el("path").textContent, older.path);
});

test("Process-only IME and row shortcuts do not dismiss the wrong window", () => {
  const first = harness([main, linked]);
  const second = harness([older]);
  const search = first.el("search");
  const escape = { key: "Escape", code: "Escape", preventDefault() {} };
  search.onkeydown({key: "Process", keyCode: 229, code: "KeyT"});
  search.onkeydown(escape);
  assert.ok(first.panel.isOpen());
  search.onkeyup(escape);
  search.onkeydown({ key: "ArrowDown", preventDefault() {} });
  assert.equal(first.document.activeElement, first.selected());
  first.el().onkeydown({ ...escape, isComposing: true });
  assert.ok(first.panel.isOpen());
  first.el().onkeydown(escape);
  assert.equal(first.panel.isOpen(), false);
  assert.ok(second.panel.isOpen());
  assert.equal(second.el("sha").textContent, older.sha);
  assert.equal(second.document.activeElement, second.el("search"));
});

test("a verified unborn branch stays searchable without a fabricated ID or date", () => {
  const h = harness([{...empty, branch: "시작"}]);
  h.filter("시작".normalize("NFD"));
  assert.equal(h.rows()[0].children[1].textContent, "시작 · Unborn · no commit");
  assert.equal(h.rows()[0].children[2].textContent, "—");
  assert.equal(h.rows()[0].children[4].textContent, "Unknown");
});
