// All copy events and destinations here are plain objects in an isolated VM.
// This exercises the copy contract without using a keyboard or system clipboard.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["history", "ref_picker", "columns"].map(file =>
  readFileSync(join(__dirname, "../src", file + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + `
  ({logLayout, logSelection, logSource, logWidth, sameLogSelection, logCopyText, LogColumns, LogHistory})`);

function sample(index) {
  return {
    sha: index.toString(16).padStart(40, "a"),
    author: "Mira", committer: "Sam", subject: "Row " + index, date: "2026-01-04",
    authored_at: "2026-01-03T22:02:00-05:00", committed_at: "2026-01-04T15:08:20+09:00",
  };
}

function fixture() {
  const sink = [];
  const grid = { closest: () => null, focus() {} };
  const document = { activeElement: grid, querySelector: () => null };
  const window = { getSelection: () => "" };
  const model = script.runInNewContext({
    document, window, TextEncoder,
    refLabel: ref => ref.name, refDescription: ref => ref.name,
    renderGraph: () => ({ tag: "svg" }), describe(el, text) { el.textContent = text; },
  });
  const h = new model.LogHistory(() => {}, () => 0);
  h.repo = { id: 3, identity: "A", name: "Sample", available: true };
  h.rows = Array.from({ length: 102 }, (_, i) => sample(i));
  h.snapshot = "checked";
  h.head = h.rows[0].sha;
  h.select(0);
  const state = { viewing: 3, entries: [
    { id: 3, name: "Sample", alias: "Map", available: true, path: "/fixture/한글 저장소" },
    { id: 4, name: "Sample", alias: "Map", available: true, path: "/fixture/second/Sample" },
  ] };
  const host = {
    check: false, composing: () => false, workspace: () => state,
    refs: sha => sha === h.head ? [{name: "main"}, {name: "v1"}] : [],
  };
  const status = {};
  const controls = Object.assign(Object.create(model.LogColumns.prototype), {
    grid, host, history: h, layout: model.logLayout(), status, records: new WeakMap(),
  });
  function copyEvent() {
    return {
      isTrusted: true, preventDefault() { this.defaultPrevented = true; },
      clipboardData: { setData(type, value) { assert.equal(type, "text/plain"); sink.push(value); } },
    };
  }
  document.execCommand = name => {
    assert.equal(name, "copy");
    controls.write(copyEvent());
    return true;
  };
  const text = action => model.logCopyText(action, model.logSelection(h), controls.layout, host);
  return { ...model, grid, h, state, host, controls, status, sink, document, window, copyEvent, text };
}

test("damaged preferences cannot hide all useful fields or create unbounded column sizes", () => {
  const { logLayout, logWidth } = fixture();
  const layout = logLayout();
  assert.deepEqual([...layout.visible], ["Graph", "Subject", "Author", "Commit", "Date"]);
  for (const invalid of [null, {}, {version: 2}, {order: ["Subject"]},
    {visible: ["Graph", "Source"]}, {visible: ["Subject", "Subject"]},
    {visible: ["Author", "Unknown"]}, {visible: Array(5000).fill("Source")}]) {
    assert.deepEqual(logLayout({ ...layout, ...invalid }), layout);
  }
  const saved = { ...layout, widths: {
    Author: 127, Graph: 87, FullSha: Infinity, Commit: NaN, Source: 1700,
    Subject: 4000, Date: 103, Committer: 96.25, unused: 200,
  }};
  assert.deepEqual({ ...logLayout(saved).widths }, { Author: 127, Subject: 4000 });
  assert.equal(logWidth("Author", -1), 75);
  assert.equal(logWidth("Subject", 9000), 4000);
  assert.equal(logWidth("FullSha", 2000), 1600);
});

test("reordered and hidden fields follow the display. Timestamps retain their distinct sources and offsets", () => {
  const { h, controls, text, logLayout } = fixture();
  const row = h.rows[0];
  assert.equal(text("rows"), ["HEAD main +1 Row 0", row.author, row.sha.slice(0, 10), row.date].join("\t"));
  controls.redraw = () => {};
  controls.host.repaint = () => {};
  let saved;
  controls.host.save = value => { saved = value; };
  controls.move("Commit", 0);
  assert.equal(text("rows"), [row.sha.slice(0, 10), "HEAD main +1 Row 0", row.author, row.date].join("\t"));
  controls.apply({ ...controls.layout, visible: ["Refs", "Subject", "Graph", "Committer", "AuthorTime",
    "CommitTime", "FullSha", "Source"], widths: { Subject: 718 } });
  controls.layout = logLayout(JSON.parse(JSON.stringify(saved)));
  assert.equal(controls.layout.widths.Subject, 718);
  assert.equal(text("rows"), ["Row 0", "Sam", row.authored_at, row.committed_at, "Map · Sample (#3)",
    "HEAD main +1", row.sha].join("\t"));
  controls.apply(null);
  assert.equal(saved, null);
  assert.equal(controls.layout.widths.Subject, undefined);
  assert.equal(h.selected.size, 1);
});

test("nonadjacent picks spanning commits 100 and 101 copy in display order and preserve exact subjects", () => {
  const { h, text } = fixture();
  h.select(100);
  h.select(99, true);
  h.select(6, false, true);
  const selected = [h.rows[6], h.rows[99], h.rows[100]];
  selected[1].subject = "<script>\tA\r\n" + "한글".normalize("NFD");
  assert.equal(text("sha"), selected.map(row => row.sha).join("\n"));
  assert.equal(text("subject"), selected.map(row => row.subject).join("\n"));
  assert.equal(text("rows").split("\n").length, 3);
  assert.equal(text("rows").split("\n")[1].split("\t")[0], "<script> A  " + "한글".normalize("NFD"));
  assert.equal(text("rows").split("\n")[1].split("\t").length, 4);
  assert.equal(text("message"), null);
});

test("paths are opt-in, exact, and only available for the active verified checkout", () => {
  const { h, state, host, text } = fixture();
  const path = "/fixture/한글 저장소".normalize("NFD");
  const first = state.entries[0];
  first.path = path;
  assert.equal(text("paths"), path + "\t" + h.head);
  assert.ok(!text("rows").includes(path));
  for (const invalid of [null, "", "/tab\t", "/line\n", "/return\r", "/line\u2028", "/line\u0085"]) {
    first.path = invalid;
    assert.equal(text("paths"), null);
  }
  first.path = path;
  state.viewing = 4;
  assert.equal(text("paths"), null);
  state.viewing = 3;
  first.available = false;
  assert.equal(text("paths"), null);
  host.workspace = () => null;
  assert.equal(text("paths"), null);
});

test("stale selection guards compare checkout, scope, snapshot, generation and exact row objects", () => {
  const { h, logSelection, sameLogSelection } = fixture();
  const selected = logSelection(h);
  assert.ok(sameLogSelection(selected, logSelection(h)));
  for (const change of [{repo: {...h.repo, identity: "B"}}, {scope: "ALL"}, {snapshot: "new"},
    {revision: h.revision + 1}, {rows: [{...h.rows[0]}]}, {rows: [h.rows[0], h.rows[1]]}]) {
    assert.ok(!sameLogSelection(selected, {...selected, ...change}));
  }
  h.selected.add(sample(999).sha);
  assert.equal(logSelection(h), undefined);
  h.select(0);
  h.error = "Unavailable";
  assert.equal(logSelection(h), undefined);
  h.error = "";
  h.action = "open";
  assert.equal(logSelection(h), undefined);
  h.action = null;
  h.rows[0].sha = "abc";
  h.select(0);
  assert.equal(logSelection(h), undefined);
});

test("a single verified message retains newlines and respects the 8 MiB UTF-8 limit", () => {
  const { host, text } = fixture();
  assert.equal(text("message"), null);
  host.message = () => "subject\n\nbody\n";
  assert.equal(text("message"), "subject\n\nbody\n");
  const limit = 8 * 1024 * 1024;
  const bytes = "한".repeat(Math.floor(limit / 3));
  host.message = () => bytes + "ab";
  assert.equal(text("message"), bytes + "ab");
  host.message = () => bytes + "abc";
  assert.equal(text("message"), null);
});

test("native-like shortcuts and copy events publish to the in-memory destination only under grid focus", () => {
  const { h, controls, document, grid, window, host, sink, copyEvent, text } = fixture();
  const key = { isTrusted: true, code: "KeyC", ctrlKey: true, metaKey: false, preventDefault() {} };
  controls.key(key);
  controls.key({ ...key, ctrlKey: false, metaKey: true });
  controls.request({ isTrusted: true }, "sha");
  controls.write(copyEvent());
  assert.deepEqual(sink, [text("rows"), text("rows"), h.head, text("rows")]);
  sink.length = 0;
  for (const flags of [{isTrusted:false}, {repeat:true}, {defaultPrevented:true},
    {key:"Process"}, {isComposing:true}, {altKey:true}, {keyCode:229}, {shiftKey:true}, {metaKey:true}, {ctrlKey:false}]) {
    controls.key({ ...key, ...flags });
  }
  controls.write({ ...copyEvent(), isTrusted: false });
  controls.request({ isTrusted: false }, "sha");
  const attempt = () => { controls.key(key); controls.write(copyEvent()); controls.request(key, "sha"); };
  document.activeElement = { tagName: "INPUT" }; attempt();
  document.activeElement = grid;
  document.querySelector = () => ({}); attempt();
  document.querySelector = () => null;
  host.composing = () => true; attempt();
  host.composing = () => false;
  window.getSelection = () => "native selection"; attempt();
  window.getSelection = () => "";
  host.check = true; attempt();
  assert.deepEqual(sink, []);
});

test("a rejected command or selection change never publishes a stale pending payload", () => {
  const { h, controls, status, sink, copyEvent, document, text } = fixture();
  document.execCommand = () => { throw Error("Unavailable"); };
  controls.request({ isTrusted: true }, "sha");
  assert.match(status.textContent, /unavailable/);
  assert.equal(controls.pending, undefined);
  document.execCommand = () => {
    h.select(5);
    controls.write(copyEvent());
    return true;
  };
  controls.request({ isTrusted: true }, "sha");
  assert.deepEqual(sink, []);
  controls.write(copyEvent());
  assert.deepEqual(sink, [text("rows")]);
});

test("a context click keeps selected rows and refuses a recycled slot in another checkout at the same SHA", () => {
  const { controls, h, document } = fixture();
  document.createElement = tag => ({
    tag, dataset: {}, children: [], setAttribute() {}, append(...parts) { this.children.push(...parts); },
  });
  const row = document.createElement("div");
  row.dataset = { index: "0", sha: h.head };
  h.rows[0].subject = "<script>literal</script>";
  controls.cells(row, h.rows[0], {});
  assert.deepEqual(row.children.map(cell => cell.dataset.column), ["Graph","Subject","Author","Commit","Date"]);
  const subject = row.children[1];
  assert.equal(subject.children[0].className, "ref head");
  assert.equal(subject.children.at(-1).textContent, h.rows[0].subject);
  assert.equal(subject.children.at(-1).children.length, 0);
  assert.equal(row.children[3].textContent, h.head.slice(0, 10));
  const actions = [];
  controls.openCopy = () => actions.push([...h.selected]);
  const event = { target: { closest: () => row }, preventDefault() {} };
  h.select(5);
  controls.context(event);
  assert.deepEqual(actions[0], [h.head]);
  h.select(4, false, true);
  controls.context(event);
  assert.deepEqual(actions[1], [h.head, h.rows[4].sha]);
  h.repo = { ...h.repo, id: 4, identity: "B" };
  h.rows = h.rows.map(row => ({ ...row }));
  h.select(7);
  controls.context(event);
  assert.equal(actions.length, 2);
  assert.equal(h.active, 7);
});

test("divider drag applies bounded widths once and lost capture rolls the edit back", () => {
  const { controls } = fixture();
  const saved = [];
  controls.sizes = controls.redraw = controls.host.repaint = () => {};
  controls.host.save = layout => saved.push(layout);
  const node = { getBoundingClientRect: () => ({ width: 410 }), setPointerCapture() {} };
  const event = { isPrimary: true, button: 0, pointerId: 1, clientX: 50 };
  controls.drag(event, node, "Subject", true);
  node.onpointermove({ ...event, clientX: 9000 });
  node.onlostpointercapture({ ...event, type: "lostpointercapture" });
  assert.equal(controls.layout.widths.Subject, undefined);
  assert.equal(saved.length, 0);
  controls.drag(event, node, "Subject", true);
  node.onpointermove({ ...event, clientX: 9000 });
  node.onpointerup({ ...event, type: "pointerup" });
  assert.equal(saved.length, 1);
  assert.equal(saved[0].widths.Subject, 4000);
});
