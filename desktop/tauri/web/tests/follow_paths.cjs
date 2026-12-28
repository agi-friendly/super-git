const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["selected_panel", "follow_paths"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\nFollowPaths");

function setup() {
  class Element {
    constructor(tag) {
      this.tag = tag;
      this.children = [];
      this.attrs = {};
      this.dataset = {};
    }
    set innerHTML(_) { assert.fail("Checkout labels must never become markup"); }
    append(...nodes) { this.children.push(...nodes); }
    replaceChildren(...nodes) { this.children = nodes; }
    setAttribute(key, value) { this.attrs[key] = value; }
    removeAttribute(key) { delete this.attrs[key]; }
    contains(item) { return this === item || this.children.some(node => node.contains(item)); }
    focus() { document.activeElement = this; }
    click() { if (!this.disabled) this.onclick(); }
    scrollIntoView() {}
    getClientRects() { return this.hidden ? [] : [{}]; }
    all() { return [this, ...this.children.flatMap(node => node.all())]; }
    querySelectorAll(query) {
      return this.all().filter(node => query.split(",").some(selector =>
        selector === "[data-follow-row]" ? node.dataset.followRow !== undefined : selector === node.tag));
    }
  }
  class Button extends Element {}
  const search = new Element("input");
  const document = {
    activeElement: search,
    createElement: tag => tag === "button" ? new Button(tag) : new Element(tag),
    createDocumentFragment: () => new Element("fragment"),
  };
  const Paths = script.runInNewContext({ document, HTMLButtonElement: Button });
  const root = new Element("div"), selected = [], compared = [];
  const paths = new Paths(root, id => selected.push(id), id => compared.push(id));
  const rows = () => root.querySelectorAll("[data-follow-row]");
  const ids = () => rows().map(row => Number(row.dataset.followRow));
  const sort = name => root.all().find(node => node.dataset.followSort === name);
  const key = (key, target, extra = {}) => {
    let handled = false;
    root.onkeydown({ key, target, ...extra, preventDefault() { handled = true; } });
    return handled;
  };
  return { root, paths, search, document, rows, ids, selected, compared, sort, key };
}

function file(id, label, source = 7, selected = 0) {
  return { id, source, label, parts: label.split("/"), changes: [{ selected, kind: "modified", counterpart: null }] };
}

function report() {
  return {
    selected: [{ source: 7, commit: "a".repeat(40) }],
    sources: [{ source: 7, name: "demo", path: "/demo/<script>" }],
    rows: [file(0, "one/별 빛"), file(1, "two/별 빛"), file(2, "one/별 빛".normalize("NFD")),
      file(3, "src/<img onerror>")],
  };
}

const counts = new Map([
  [0, {added: null, removed: null}], [1, {added: 10, removed: 0}],
  [2, {added: 2, removed: 1}], [3, {added: 0, removed: 1}],
]);

test("preserve raw rows across modes, disambiguate identical names and never steal search focus", () => {
  const { paths, root, document, search, rows, selected, compared } = setup();
  const files = report();
  paths.render(files, "tree", null, null);
  assert.equal(root.querySelectorAll("summary").length, 3);
  assert.equal(root.querySelectorAll("span,script,img").length, 0);
  assert.equal(rows()[0].tabIndex, 0);
  const chosen = rows()[1];
  chosen.click();
  assert.equal(chosen, rows()[1]);
  assert.equal(chosen.attrs["aria-current"], "true");
  assert.deepEqual(selected, [2]);
  paths.render(files, "list", null, null);
  assert.equal(root.querySelectorAll("summary").length, 0);
  assert.equal(rows()[2].attrs["aria-current"], "true");
  assert.deepEqual(rows().slice(0, 3).map(b => b.children[1].textContent), ["one", "two", "one"]);
  assert.equal(rows()[1].children[0].textContent, "별 빛");
  assert.match(rows()[0].title, /one\/별 빛 · #1/);
  assert.match(rows()[2].title, /#3/);
  assert.match(rows()[3].title, /src\/<img onerror> · Modified · demo · \/demo\/<script>/);
  paths.render(files, "table", 2, counts);
  assert.equal(document.activeElement, search);
  assert.equal(rows()[2].attrs["aria-current"], "true");
  assert.deepEqual(selected, [2]);
  assert.deepEqual(compared, []);
});

test("single Table waits for data without rebuilding clicked rows or mistaking unknown for zero", () => {
  const { paths, root, rows, sort, compared, selected } = setup();
  const files = report();
  paths.render(files, "table", null, null);
  const cells = () => root.querySelectorAll("td").map(cell => cell.textContent);
  assert.deepEqual(cells().slice(2, 4), ["—", "—"]);
  assert(sort("added").disabled && sort("removed").disabled);
  const button = rows()[1];
  button.click();
  paths.render(files, "table", 1, counts);
  assert.equal(rows()[1], button);
  assert(!sort("added").disabled && !sort("removed").disabled);
  assert.deepEqual(cells().slice(2, 4), ["—", "—"]);
  assert.deepEqual(cells().slice(6, 8), ["10", "0"]);
  button.ondblclick();
  root.querySelectorAll("td")[11].ondblclick();
  assert.deepEqual(selected, [1, 2]);
  assert.deepEqual(compared, [1, 2]);
});

test("numeric sort is stable, unknown last both ways, selection and order survive a mode round trip", () => {
  const { paths, root, rows, sort, ids, compared } = setup();
  const files = report();
  paths.render(files, "table", 2, counts);
  sort("added").click();
  assert.deepEqual(ids(), [3, 2, 1, 0]);
  sort("added").click();
  assert.deepEqual(ids(), [1, 2, 3, 0]);
  assert.equal(root.querySelectorAll("th")[2].attrs["aria-sort"], "descending");
  sort("removed").click();
  assert.deepEqual(ids(), [1, 2, 3, 0]);
  sort("removed").click();
  assert.deepEqual(ids(), [2, 3, 1, 0]);
  paths.render(files, "tree", 2, null);
  assert.equal(sort("removed"), undefined);
  paths.render(files, "table", 2, counts);
  assert.deepEqual(ids(), [2, 3, 1, 0]);
  assert.equal(rows()[0].attrs["aria-current"], "true");
  rows()[0].ondblclick();
  assert.deepEqual(compared, [2]);
  paths.render(report(), "table", null, counts);
  assert.deepEqual(ids(), [0, 1, 2, 3]);
  assert(!rows().some(row => row.attrs["aria-current"]));
});

test("multiple sources and reverted paths retain every status and never get count cells or badges", () => {
  const { paths, root, rows, ids, sort } = setup();
  const files = report();
  files.sources.push({ source: 9, name: "demo", path: "/two/demo" });
  files.selected.push({ source: 7, commit: "b".repeat(40) }, { ...files.selected[0], source: 9 });
  files.rows[0].changes.push({ selected: 1, kind: "deleted", counterpart: null });
  files.rows.push(file(4, "one/별 빛", 9, 2));
  for (const mode of ["tree", "list", "table"]) {
    paths.render(files, mode, 4, counts);
    assert.equal(rows().length, 5);
    assert.equal(root.querySelectorAll("span").length, 0);
    assert.equal(sort("added"), undefined);
    assert.equal(sort("removed"), undefined);
    assert.match(rows()[4].title, /\/two\/demo/);
  }
  assert.deepEqual(ids(), [0, 1, 2, 3, 4]);
  assert.deepEqual(root.querySelectorAll("th").map(cell => cell.textContent), ["Path", "Status", "Path", "Status"]);
  assert.equal(root.querySelectorAll("td").length, 10);
  assert.equal(root.querySelectorAll("td")[1].textContent, "Modified, Deleted");
});

test("single to 32 selections and back resets count cells and never carries the previous native row", () => {
  const { paths, root, rows, sort } = setup();
  const single = report(), many = report();
  many.selected = Array.from({ length: 32 }, (_, i) => ({ source: 7, commit: i.toString(16).padStart(40, "0") }));
  many.rows[0] = file(0, "folder/".repeat(120) + "map.txt", 7, 31);
  paths.render(single, "table", 1, counts);
  paths.render(many, "table", null, null);
  assert.equal(root.querySelectorAll("th").length, 2);
  assert(!rows().some(row => row.attrs["aria-current"]));
  paths.render(many, "tree", 0, null);
  assert.equal(root.querySelectorAll("details").length, 11);
  assert.equal(rows()[0].children[0].textContent, "folder/".repeat(112) + "map.txt");
  paths.render(single, "table", null, null);
  assert.equal(root.querySelectorAll("th").length, 4);
  assert(sort("added").disabled);
  assert.equal(root.querySelectorAll("td")[6].textContent, "—");
  assert(!rows().some(row => row.attrs["aria-current"]));
});

test("keyboard follows visible rows without hijacking IME, modified keys, repeated Enter or text input", () => {
  const { paths, rows, selected, compared, key, search, document } = setup();
  paths.render(report(), "list", 0, null);
  rows()[1].hidden = true;
  for (const guard of [{isComposing: true}, {keyCode: 229}, {ctrlKey: true}, {metaKey: true},
                        {altKey: true}, {shiftKey: true}, {defaultPrevented: true}]) {
    assert(!key("ArrowDown", rows()[0], guard));
    assert(!key("Enter", rows()[0], guard));
  }
  assert(!key("Enter", search));
  assert(!key("ArrowDown", search));
  assert(!key(" ", rows()[0]));
  assert(key("ArrowDown", rows()[0]));
  assert.equal(document.activeElement, rows()[2]);
  assert(key("Enter", rows()[2]));
  assert(key("Enter", rows()[2], { repeat: true }));
  assert(key("ArrowUp", rows()[2]));
  assert(key("End", rows()[0]));
  assert(key("Home", rows()[3]));
  assert.deepEqual(selected, [2, 0, 3, 0]);
  assert.deepEqual(compared, [2]);
});

test("same row IDs in a later report never reactivate old comparison, selection or sorting handlers", () => {
  const { paths, root, rows, sort, ids, selected, compared } = setup();
  paths.render(report(), "table", 0, counts);
  const stale = rows()[0], staleSort = sort("added");
  paths.render(report(), "table", 2, counts);
  stale.click();
  stale.ondblclick();
  staleSort.click();
  assert.deepEqual(ids(), [0, 1, 2, 3]);
  const current = rows()[1];
  paths.clear();
  current.click();
  current.ondblclick();
  assert.equal(root.children.length, 0);
  assert.deepEqual(selected, []);
  assert.deepEqual(compared, []);
  paths.render({ ...report(), rows: [] }, "tree", null, null);
  assert.equal(root.querySelectorAll("p")[0].textContent, "No changed paths.");
});
