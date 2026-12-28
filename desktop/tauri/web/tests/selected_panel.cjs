const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["columns", "revision", "selected_panel"].map(name =>
  fs.readFileSync(path.join(__dirname, "../src/" + name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({Panel: SelectedPanel, matches: selectedDiffMatches, RevisionPanel})");

function setup(readDiff, sg, ChangedFiles) {
  class Element {
    constructor(tag) {
      this.tag = tag;
      this.children = [];
      this.attrs = {};
      this.dataset = {};
      this.style = {setProperty(key, value) { this[key] = value; }};
    }
    addEventListener() {}
    prepend(...children) { this.children.unshift(...children); }
    append(...children) { this.children.push(...children); }
    replaceChildren(...children) { this.children = children; }
    setAttribute(key, value) { this.attrs[key] = value; }
    removeAttribute(key) { delete this.attrs[key]; }
    focus() { document.activeElement = this; }
    contains(node) { return this === node || this.children.some(child => child.contains(node)); }
    click() { this.onclick(); }
    scrollIntoView() {}
    getClientRects() { return this.hidden ? [] : [{}]; }
    all() { return [this, ...this.children.flatMap(item => item.all())]; }
    querySelectorAll(tags) { return this.all().filter(item => tags.split(",").includes(item.tag)); }
  }
  class Button extends Element {}
  const main = new Element("main"), history = new Element("section");
  const document = {
    body: new Element("body"),
    createElement: tag => tag === "button" ? new Button(tag) : new Element(tag),
    createDocumentFragment: () => new Element("fragment"),
    querySelector: () => main, getElementById: id => id === "history" ? history : null,
  };
  const {Panel, matches, RevisionPanel} = script.runInNewContext({
    document, HTMLButtonElement: Button, AbortController,
    ChangedFiles, SearchImeGuard: class {}, window: {sg, addEventListener() {}},
    ui: id => id === "history" ? history : new Element(id),
  });
  const closed = [];
  const panel = new Panel(() => closed.push(true), readDiff);
  const get = id => main.all().find(item => item.id === "selected-" + id);
  const rows = () => get("list").querySelectorAll("button");
  const text = () => get("details").all().map(el => el.textContent).join("\n");
  return { panel, main, document, history, closed, get, rows, text, matches, RevisionPanel };
}

function fixture() {
  const change = (selected, kind = "modified", counterpart = null) => ({ selected, kind, counterpart });
  const row = (source, id, label, ...changes) => ({source, id, label, parts: label.split("/"), changes});
  const commit = "a".repeat(40);
  return {
    sources: [
      {source: 4, name: "demo", path: "/one/<script>"},
      {source: 9, name: "demo", path: "/two/demo"},
    ],
    selected: [
      {source: 4, commit, parent: "b".repeat(40), parent_number: 1, parent_count: 2},
      {source: 4, commit: "b".repeat(40), parent: null, parent_number: null, parent_count: 0},
      {source: 9, commit, parent: "d".repeat(40), parent_number: 1, parent_count: 1},
    ],
    rows: [
      row(4, 0, "src/별 빛", change(0, "renamed_to", 1), change(1, "added")),
      row(4, 1, "src/<img onerror>", change(0, "renamed_from", 0)),
      row(9, 2, "src/별 빛", change(2)),
      row(9, 3, "src/별 빛".normalize("NFD"), change(2, "deleted")),
    ],
  };
}

test("same SHA and labels in separate checkouts retain independent raw rows, grouped by source", () => {
  const {panel, main, get, rows, text} = setup();
  panel.show(fixture());
  assert.deepEqual(rows().map(button => button.dataset.row), ["0", "1", "2", "3"]);
  assert.deepEqual(rows().map(button => button.children[1].textContent), ["2 commits", "1 commit", "1 commit", "1 commit"]);
  assert.match(get("status").textContent, /Pinned snapshot · 3 commits · 4 paths · Merges use parent 1/);
  assert.match(rows()[2].title, /#3/);
  assert.match(rows()[3].title, /#4/);
  assert.match(text(), /Renamed from src\/<img onerror>/);
  assert.match(text(), /first parent of 2 · b{40}/);
  assert.match(text(), /Root commit · compared with the empty tree/);
  assert.equal(main.querySelectorAll("img,script,a").length, 0);
  rows()[1].click();
  assert.match(text(), /Renamed to src\/별 빛/);
  rows()[2].click();
  assert.match(text(), /a{40}\nParent · d{40}/);
  assert.doesNotMatch(text(), /b{40}/);
});

test("Tree, List and Table preserve the native row and the complete path in a tooltip", () => {
  const {panel, get, rows, text} = setup();
  const report = fixture();
  const parts = Array(512).fill("x");
  report.rows[3] = {...report.rows[3], parts, label: parts.join("/")};
  panel.show(report);
  assert.equal(get("list").querySelectorAll("summary").length, 10);
  assert.equal(rows()[3].children[0].textContent, parts.slice(8).join("/"));
  rows()[3].click();
  get("list-mode").click();
  assert.equal(get("list").querySelectorAll("summary").length, 0);
  assert.equal(rows()[3].children[0].textContent, "x");
  assert(rows()[3].title.startsWith(parts.join("/") + " · "));
  get("table").click();
  assert.equal(rows()[3].children[0].textContent, parts.join("/"));
  get("tree").click();
  assert.equal(rows()[3].attrs["aria-current"], "true");
  assert.match(text(), /Deleted/);
});

test("keyboard navigation skips hidden rows and composition, Escape closes once and restores focus", () => {
  const {panel, get, rows, history, document, closed} = setup();
  panel.show(fixture());
  const key = {key: "ArrowDown", target: rows()[0], preventDefault() {}};
  rows()[1].hidden = true;
  get("list").onkeydown({...key, isComposing: true});
  assert.equal(document.activeElement, rows()[0]);
  get("list").onkeydown(key);
  assert.equal(document.activeElement.tag, "summary");
  get("list").onkeydown({...key, target: document.activeElement});
  assert.equal(document.activeElement, rows()[2]);
  get("panel").onkeydown({...key, key: "Escape", keyCode: 229});
  assert.equal(closed.length, 0);
  get("panel").onkeydown({...key, key: "Escape"});
  panel.close();
  assert.equal(closed.length, 1);
  assert.equal(document.activeElement, history);
  assert.equal(rows().length, 0);
});

test("replacement and empty reports clear previous details and discard stale selection handlers", () => {
  const {panel, rows, get, text} = setup();
  const report = fixture();
  panel.show(report);
  const stale = rows()[1];
  panel.show({...report, rows: []});
  stale.click();
  assert.match(text(), /No paths changed/);
  assert.doesNotMatch(text(), /a{40}/);
});

test("moving or resizing the modeless viewer preserves the pin, selected path and log focus", () => {
  const {panel, document, get, history, rows, text} = setup();
  history.focus();
  panel.show(fixture(), "pinned");
  const root = get("panel"), handle = get("resize");
  assert.equal(root.attrs.role, "dialog");
  assert.equal(root.attrs["aria-modal"], "false");
  assert.equal(root.attrs["aria-describedby"], "selected-status");
  assert.equal(root.dataset.dock, "right");
  rows()[2].click();
  const pinned = text();
  get("dock").click();
  assert.equal(root.dataset.dock, "left");
  assert.equal(get("dock").textContent, "Move right");
  get("dock").click();
  assert.equal(root.dataset.dock, "right");
  const key = {key: "ArrowDown", preventDefault() {}};
  handle.onkeydown({...key, isComposing: true});
  assert.equal(handle.attrs["aria-valuenow"], "53");
  for (let i = 0; i < 20; ++i) handle.onkeydown(key);
  assert.equal(handle.attrs["aria-valuenow"], "82");
  for (let i = 0; i < 20; ++i) handle.onkeydown({...key, key: "ArrowUp"});
  assert.equal(root.style["--viewer-height"], "35vh");
  assert.equal(rows()[2].attrs["aria-current"], "true");
  assert.equal(text(), pinned);
  assert.equal(document.activeElement, history);
});

function linear() {
  const report = fixture();
  report.sources.length = 1;
  report.selected.length = 2;
  report.rows.length = 1;
  report.rows[0].changes[0] = {selected: 0, kind: "modified", counterpart: null};
  return report;
}

const [tip, root] = linear().selected.map(c => c.commit);
const accumulated = {kind: "accumulated", base: null, revision: tip, selected: [root, tip],
  no_net_changes: false, text: "+<script>diff</script>\n-old\n"};
const separate = {kind: "separate", reason: "Renamed path: individual selected comparisons.",
  edges: [{commit: tip, parent: root, text: "+new"}, {commit: root, parent: null, text: null}]};
const tick = () => new Promise(resolve => setImmediate(resolve));

test("a single commit pin stays valid across row selection while lazy counts are pending", async () => {
  const log = {repo: {id: 4, name: "demo", available: true}, scope: "HEAD", snapshot: "initial", offset:0,
    rows: [{sha:tip}, {sha:root}], active:0, selected:new Set([tip])};
  let finish;
  const counts = new Promise(resolve => { finish = resolve; });
  const sg = {
    revision: async () => ({kind:"details", repo:4, source:"demo", scope:"HEAD", ticket:"pin", selection:tip,
      details: {sha:tip, parents:[root, "d".repeat(40)], files:[], patch:"", message:"Pinned subject"}}),
    cancelRevision: async () => {},
  };
  class Counts {
    constructor(context) { this.current = context.current; this.pending = counts; }
    close() {}
  }
  const {history, document, RevisionPanel} = setup(undefined, sg, Counts);
  history.focus();
  const view = new RevisionPanel(log, () => assert.fail("Unexpected copy"), false, true);
  view.openFromLog("pinned");
  let ready = false, settled = false;
  view.previewReady().then(() => { ready = true; });
  view.settled().then(() => { settled = true; });
  await tick();
  assert(ready && !settled);
  assert.equal(view.dialog.attrs["aria-modal"], "false");
  assert.equal(document.activeElement, history);
  log.active = 1;
  log.selected = new Set([root]);
  view.refresh();
  assert.match(view.source.textContent, /Pinned commit .*a{40}$/);
  assert.match(view.path.textContent, /Merge · First parent/);
  assert(view.changed.current());
  log.snapshot = "other";
  assert(!view.changed.current());
  finish();
  await tick();
  assert(settled);
  view.closePreview();
  assert(!view.dialog.open && !view.dialog.attrs["aria-modal"]);
  assert.equal(document.activeElement, history);
});

test("the follow view can verify a single edge, the selected viewer still requires the full multi-selection", () => {
  const {panel, get, matches} = setup();
  const report = linear();
  const single = {...accumulated, base:root, selected:[tip]};
  assert(!matches(report, report.rows[0], single));
  report.selected.length = 1;
  report.rows[0].changes.length = 1;
  assert(matches(report, report.rows[0], single));
  assert(!matches(report, report.rows[0], {...single, base:null}));
  assert(!matches(report, report.rows[0], {...single, revision:root}));
  panel.show(report);
  assert(get("panel").hidden);
});

test("double-click shows only verified accumulated endpoints and distinguishes reverted from unavailable", async () => {
  for (const [reply, expected] of [
    [accumulated, /<script>diff<\/script>/],
    [{...accumulated, text: null, no_net_changes: true}, /No changes between endpoints/],
    [{...accumulated, text: null}, /Patch text unavailable/],
  ]) {
    const calls = [];
    const { panel, get, rows, text } = setup(async (id, signal) => { calls.push(id); return reply; });
    panel.show(linear());
    rows()[0].ondblclick();
    assert.equal(get("diff").dataset.state, "loading");
    await tick();
    assert.equal(get("diff").dataset.state, "accumulated");
    assert.match(text(), /Accumulated Diff/);
    assert.match(text(), /Base · empty tree/);
    assert.match(text(), /Newest commit · a{40}/);
    assert.match(text(), expected);
    assert.equal(get("diff").querySelectorAll("script").length, 0);
    assert.deepEqual(calls, [0]);
    get("list-mode").click();
    get("table").click();
    assert.equal(get("diff").dataset.state, "accumulated");
    get("diff-back").click();
    assert(!get("diff"));
    assert(get("show-diff"));
  }
});

test("Enter on a rename and Show Diff on sparse history keep each comparison's actual parent", async () => {
  const { panel, get, rows, text } = setup(async () => separate);
  panel.show(fixture());
  get("list").onkeydown({key: "Enter", target: rows()[0], preventDefault() {}});
  await tick();
  assert.equal(get("diff").dataset.state, "separate");
  assert.match(text(), /By Commit/);
  assert.match(text(), /first parent of 2/);
  assert.match(text(), /Patch text unavailable/);
  assert.doesNotMatch(text(), /Accumulated/);
  get("panel").onkeydown({key: "Escape", preventDefault() {}});
  assert(!get("diff"));
  assert.equal(get("panel").hidden, true);

  const missing = "f".repeat(40);
  const report = linear();
  report.selected[0].parent = missing;
  const reason = "Selected commits are not one contiguous first-parent chain.";
  const sparse = setup(async () => ({...separate, reason, edges: [{...separate.edges[0], parent: missing}, separate.edges[1]]}));
  sparse.panel.show(report);
  sparse.get("show-diff").click();
  await tick();
  assert.equal(sparse.get("diff").dataset.state, "separate");
  assert.match(sparse.text(), /first parent of 2 · f{40}/);
  assert.match(sparse.text(), /not one contiguous/);
});

test("a gap, renamed path, mixed source, or mismatched edge cannot masquerade as a verified comparison", async () => {
  const gap = linear();
  gap.selected[0].parent = "f".repeat(40);
  for (const [report, reply] of [
    [gap, accumulated],
    [fixture(), accumulated],
    [linear(), {...accumulated, selected: [tip, root]}],
    [linear(), {...accumulated, base: tip}],
    [linear(), {...accumulated, revision: root}],
    [linear(), {...accumulated, no_net_changes: true}],
    [fixture(), {...separate, edges: separate.edges.slice(1)}],
    [fixture(), {...separate, edges: separate.edges.slice().reverse()}],
    [fixture(), {...separate, edges: [{...separate.edges[0], parent: null}, separate.edges[1]]}],
  ]) {
    const {panel, get, text} = setup(async () => reply);
    panel.show(report);
    get("show-diff").click();
    await tick();
    assert.equal(get("diff").dataset.state, "error");
    assert.doesNotMatch(text(), /<script>|\+new|No changes between endpoints/);
  }
});

test("outstanding comparisons are aborted and ignored after navigation, replacement, Escape or close", async () => {
  for (const operation of ["row", "replace", "escape", "close"]) {
    let signal, finish;
    const {panel, get, rows, text} = setup((_row, cancel) => {
      signal = cancel;
      return new Promise(resolve => { finish = resolve; });
    });
    panel.show(fixture());
    get("show-diff").click();
    if (operation === "row") rows()[1].click();
    if (operation === "replace") panel.show(linear());
    if (operation === "escape") get("panel").onkeydown({key: "Escape", preventDefault() {}});
    if (operation === "close") panel.close();
    assert(signal.aborted);
    const prior = text();
    finish(separate);
    await tick();
    assert.equal(text(), prior);
    assert(!get("diff"));
  }
});

test("List shows basename first, disambiguates siblings and preserves the mode on replacement", () => {
  const {panel, get, rows} = setup();
  const report = fixture();
  report.rows[1].label = "docs/별 빛";
  report.rows[1].parts = ["docs", "별 빛"];
  panel.show(report);
  get("list-mode").click();
  assert.deepEqual(rows().slice(0, 2).map(row => row.children[0].textContent), ["별 빛", "별 빛"]);
  assert.deepEqual(rows().slice(0, 2).map(row => row.children[1].textContent), ["src", "docs"]);
  assert.equal(rows()[2].children[0].textContent, "별 빛 · #3");
  assert.equal(rows()[3].children[0].textContent.normalize("NFC"), "별 빛 · #4");
  rows()[1].click();
  get("list-mode").click();
  assert.equal(rows()[1].attrs["aria-current"], "true");
  panel.close();
  panel.show(linear());
  assert.equal(get("list").dataset.mode, "list");
  assert.equal(rows()[0].children[0].textContent, "별 빛");
  assert.equal(rows()[0].title, "src/별 빛 · 2 commits");
});

test("Table shows real statuses for every path, never infers the latest state or line counts", async () => {
  const {panel, get, rows} = setup(async () => separate);
  panel.show(fixture());
  get("table").click();
  assert.equal(get("list").dataset.mode, "table");
  assert.equal(get("table").attrs["aria-pressed"], "true");
  const groups = get("list").querySelectorAll("table");
  assert.equal(groups.length, 2);
  assert.deepEqual(groups[0].querySelectorAll("th").map(cell => cell.textContent), ["Path", "Status"]);
  const cells = groups[0].querySelectorAll("td");
  assert.equal(cells[1].textContent, "Rename destination, Added");
  assert.equal(cells[3].textContent, "Rename source");
  assert.equal(rows()[0].children[0].textContent, "src/별 빛");
  cells[3].onclick();
  assert.equal(rows()[1].attrs["aria-current"], "true");
  cells[1].onclick();
  cells[1].ondblclick();
  await tick();
  assert.equal(get("diff").dataset.state, "separate");
  panel.show(linear());
  assert.equal(get("list").dataset.mode, "table");
  assert.equal(get("list").querySelectorAll("td")[1].textContent, "Modified, Added");
});

test("Space leaves focus in the log for a populated or empty pane; a button still focuses the result", () => {
  for (const report of [linear(), {...linear(), rows:[]}]) {
    for (const mode of ["momentary", "pinned"]) {
      const {panel, document, get, history, rows} = setup();
      history.focus();
      panel.show(report, mode);
      assert.equal(document.activeElement, history);
      assert.equal(get("panel").inert, mode === "momentary");
      assert.match(get("status").textContent, mode === "momentary" ? /release Space/ : /Pinned snapshot/);
      panel.close();
      assert.equal(document.activeElement, history);
      assert(!get("panel").inert);
      panel.show(report);
      assert.equal(document.activeElement, rows()[0] ?? get("close"));
    }
  }
});

test("a held preview cannot start comparisons or display a cancelled pinned comparison", async () => {
  const requests = [];
  const {panel, history, document, get, rows} = setup((row, signal) =>
    new Promise((resolve, reject) => requests.push({signal, resolve, reject})));
  history.focus();
  panel.show(linear(), "pinned");
  rows()[0].ondblclick();
  assert.equal(requests.length, 1);
  panel.close();
  assert(requests[0].signal.aborted);
  panel.show(linear(), "momentary");
  requests[0].reject(Error("late comparison failure"));
  get("dock").click();
  get("resize").onkeydown({key:"ArrowDown", preventDefault() {}});
  rows()[0].ondblclick();
  get("show-diff").click();
  await tick();
  assert.equal(requests.length, 1);
  assert.equal(get("panel").dataset.dock, "right");
  assert.equal(get("resize").attrs["aria-valuenow"], "53");
  assert(!get("diff"));
  assert.equal(document.activeElement, history);
});
