const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["history", "changes", "statistics", "revision"].map(file =>
  readFileSync(join(__dirname, "../src", file + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({ ChangedFiles, statisticOrder, statisticsMatch, RevisionPanel })");
const sha = "b".repeat(40), parent = "a".repeat(40), other = "c".repeat(40);
const details = { sha, parents: [parent], files: [
  { status: "D", path: "A/old.txt" }, { status: "A", path: "A/map.txt" },
  { status: "M", path: "B/map.txt" }, { status: "M", path: "한글/<script>" },
] };
const sample = { commit: sha, parent, parent_count: 1, rows: [
  { status: "M", label: "한글/<script>", index: 3, original_label: null, original_index: null, added: null, removed: null },
  { status: "M", label: "B/map.txt", index: 2, original_label: null, original_index: null, added: 10, removed: 1 },
  { status: "R100", label: "A/map.txt", index: 1, original_label: "A/old.txt", original_index: 0, added: 0, removed: 0 },
] };

function node(tag) {
  return {
    tag, children: [], dataset: {}, attributes: {}, value: "", textContent: "",
    set innerHTML(_) { assert.fail("Labels must never be interpreted as markup"); },
    append(...children) { this.children.push(...children); },
    replaceChildren(...children) { this.children = children; },
    setAttribute(key, value) { this.attributes[key] = value; },
    removeAttribute() {}, remove() {}, before() {}, after() {}, focus() { this.focused = true; },
    closest() { return this.collapsed; }, scrollIntoView() {},
    click() { this.onclick(); },
    querySelectorAll(query) {
      return this.children.flatMap(c => [
        ...(c.tag === "button" && (query === "button" || c.dataset.revisionEntry !== undefined) ? [c] : []),
        ...c.querySelectorAll(query),
      ]);
    },
    add(child) { const item = node(child); this.append(item); return item; },
    createTHead() { return this.add("thead"); }, createTBody() { return this.add("tbody"); },
    insertRow() { return this.add("tr"); }, insertCell() { return this.add("td"); },
  };
}
function fixture(statistics = () => assert.fail("unexpected IPC"), commit = details) {
  const context = {
    ticket: "native-ticket", details: commit, available: true, preference: { mode: "tree" },
    current: () => true, jump() {}, count: node("span"), list: node("div"), filter: node("input"),
  };
  const api = script.runInNewContext({
    window: { sg: { statistics } }, AbortController, Option: function() {},
    document: { createElement: node, createDocumentFragment: () => node("fragment") }, ui: () => node("button"),
  });
  return { ...api, context, start: () => new api.ChangedFiles(context) };
}

test("numeric sorts preserve order of ties, true zeros and unavailable values", () => {
  const { statisticOrder } = fixture();
  const rows = [...sample.rows, { ...sample.rows[1], added: 2, removed: 5 }];
  const ids = (...args) => [...statisticOrder(rows, ...args)];
  assert.deepEqual(ids("", "added"), [2, 3, 1, 0]);
  assert.deepEqual(ids("", "added", true), [1, 3, 2, 0]);
  assert.deepEqual(ids("", "removed"), [2, 1, 3, 0]);
  assert.deepEqual(ids("", "removed", true), [3, 1, 2, 0]);
  assert.deepEqual(ids("old"), [2]);
  assert.deepEqual(ids("map"), [1, 2, 3]);
});

test("require exact commit, parent, complete Details mapping, paired counts and explicit merge selection", () => {
  const { statisticsMatch } = fixture();
  assert(statisticsMatch(details, null, sample));
  assert(statisticsMatch({ ...details, parents: [] }, null, { ...sample, parent: null, parent_count: 0 }));
  const bad = fields => [...sample.rows.slice(0, 2), { ...sample.rows[2], ...fields }];
  for (const change of [
    {commit: other}, {parent: other}, {parent_count: 3}, {rows: []},
    {rows: bad({index: 2})}, {rows: bad({index: null})}, {rows: bad({original_index: null})},
    {rows: bad({original_label: null})}, {rows: bad({removed: null})}, {rows: bad({added: -1})},
  ]) assert(!statisticsMatch(details, null, {...sample, ...change}));
  const merge = { ...details, parents: [parent, other] };
  const payload = {...sample, parent_count: 2};
  for (const pick of [null, 0, 2, 3]) assert(!statisticsMatch(merge, pick, payload));
  assert(statisticsMatch(merge, 1, payload));
  assert(!statisticsMatch(merge, 2, {...payload, parent: other}));
  assert(statisticsMatch(merge, 2, {...payload, parent: other, rows: [{...sample.rows[0], index: null}]}));
});

test("Tree/List stay local. A renamed selection survives lazy Table, filtering, sorting and return", async () => {
  const calls = [], jumps = [];
  const { context, start } = fixture(async req => { calls.push({...req}); return sample; });
  context.jump = index => jumps.push(index);
  const view = start();
  const entries = () => context.list.querySelectorAll("button[data-revision-entry]");
  entries()[0].click();
  view.show("list");
  assert.equal(entries()[1].children[1].textContent, "map.txt");
  assert.equal(entries()[2].children[1].textContent, "map.txt");
  assert.equal(entries()[1].children[2].textContent, "A/");
  assert.equal(entries()[2].children[2].textContent, "B/");
  assert(entries()[1].title.includes("A/map.txt"));
  assert.equal(entries()[3].children[1].textContent, "<script>");
  assert.equal(calls.length, 0);
  view.show("table");
  await view.pending;
  assert.equal(entries()[2].attributes["aria-pressed"], "true");
  const table = () => context.list.children[0].children[1].children;
  assert.equal(table()[0].children[2].textContent, "—");
  assert.equal(table()[2].children[3].textContent, "0");
  context.list.querySelectorAll("button").find(b => b.id === "statistics-added").click();
  assert.equal(entries()[0].attributes["aria-pressed"], "true");
  context.filter.value = "한글".normalize("NFD");
  view.render();
  assert.equal(entries().length, 1);
  context.filter.value = "";
  view.show("tree");
  assert.equal(entries()[0].attributes["aria-pressed"], "true");
  assert.deepEqual(calls, [{ticket:"native-ticket", parent:null}]);
  assert.deepEqual(jumps, [0]);
});

test("parent switches, mode switches and close cancel requests and discard late replies", async () => {
  const calls = [];
  const { context, start } = fixture((request, signal) => new Promise(finish =>
    calls.push({request, signal, finish})), {...details, parents: [parent, other]});
  context.preference.mode = "table";
  const view = start();
  assert.equal(calls.length, 0);
  function choose(which) {
    view.parent.value = String(which);
    view.parent.onchange();
    assert.equal(calls.at(-1).request.parent, which);
    return view.pending;
  }
  const first = choose(1);
  const second = choose(2);
  const result = { commit:sha, parent:other, parent_count:2, rows:[{...sample.rows[1],index:null}] };
  calls[1].finish(result);
  await second;
  calls[0].finish({...sample,parent_count:2});
  await first;
  assert.equal(view.stats, result);
  assert.equal(context.list.querySelectorAll("button[data-revision-entry]").length, 0);
  const stale = choose(1);
  view.show("list");
  calls[2].finish({...sample,parent_count:2});
  await stale;
  assert.equal(view.stats, undefined);
  view.show("table");
  view.close();
  calls[3].finish({...sample,parent_count:2});
  await view.pending;
  assert.equal(view.stats, undefined);
  assert.deepEqual(calls.map(c => c.signal.aborted), [true, true, true, true]);
});

test("unsupported host, stale selection and invalid replies cannot show counts", async () => {
  let calls = 0;
  const { context, start } = fixture(async () => { calls++; return {...sample,commit:other}; });
  context.available = false;
  const view = start();
  view.show("table");
  assert.equal(calls, 0);
  context.available = true;
  context.current = () => false;
  view.show("table");
  await view.pending;
  assert.equal(calls, 0);
  context.current = () => true;
  view.retry.click();
  await view.pending;
  assert.equal(calls, 1);
  assert(!view.stats && !view.retry.hidden);
});

test("arrow navigation skips collapsed folders and leaves IME composition alone", () => {
  const {context, start} = fixture();
  const jumps = [];
  context.jump = i => jumps.push(i);
  const view = start();
  const [first, second, third] = context.list.querySelectorAll("button[data-revision-entry]");
  second.collapsed = true;
  const event = { key:"ArrowDown", preventDefault() { this.prevented = true; } };
  first.onkeydown({...event, isComposing:true});
  first.onkeydown({...event, keyCode:229});
  assert.deepEqual(jumps, []);
  first.onkeydown(event);
  assert(event.prevented && third.focused);
  assert.deepEqual(jumps, [2]);
  third.collapsed = true;
  view.focus();
  assert(first.focused);
  third.onkeydown({...event, key:"ArrowUp"});
  assert.deepEqual(jumps, [2, 0]);
  assert.equal(first.tabIndex, 0);
  assert.equal(third.tabIndex, -1);
});

test("a remembered Table preference never starts a read for Copy Full Message", () => {
  let calls = 0;
  const {RevisionPanel, context} = fixture(() => { calls++; });
  const panel = Object.assign(Object.create(RevisionPanel.prototype), {
    ...context, commit: details, filePreference: { mode: "table" }, canReadStatistics: true,
    anchor: { forCopy: true, selection: {} }, up: node("button"), preview: node("button"), history: node("button"),
  });
  panel.listSetup("Filter changed files");
  assert.equal(context.list.dataset.mode, "tree");
  assert.equal(panel.filePreference.mode, "table");
  assert.equal(calls, 0);
});

test("standalone selection viewers have a path table without using the Manager count grant", () => {
  let calls = 0;
  const { context, start } = fixture(() => { calls++; });
  context.available = false;
  context.plainTable = true;
  const view = start();
  view.show("table");
  assert.equal(context.list.dataset.mode, "table");
  const table = context.list.children[0];
  const body = table.children[1];
  assert.equal(body.children.length, details.files.length);
  for (const row of body.children) {
    assert.equal(row.children[2].textContent, "—");
    assert.equal(row.children[3].textContent, "—");
  }
  assert.equal(calls, 0);
});
