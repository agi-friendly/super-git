// All copy events and destinations here are plain objects in an isolated VM.
// This exercises the copy contract without using a keyboard or system clipboard.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["history", "ref_picker", "columns", "copy_context", "revision"].map(file =>
  readFileSync(join(__dirname, "../src", file + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + `
  ({logLayout, logSelection, logSource, logWidth, sameLogSelection, logCopyText, LogColumns, LogHistory, RevisionPanel, CopyContextPreview})`);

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
    document, window, TextEncoder, ui: id => document.getElementById(id),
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
  const text = (action, message) => model.logCopyText(action, model.logSelection(h), controls.layout, host, message);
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
  for (const change of [{repo: {...h.repo, identity: "B"}}, {scope: "ALL"}, {snapshot: "new"}, {branch:"other"},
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
  const { h, text, logSelection } = fixture();
  const selection = logSelection(h);
  const checked = value => text("message", {selection, text: value});
  assert.equal(text("message"), null);
  assert.equal(checked(""), null);
  assert.equal(checked("subject\n\nbody\n"), "subject\n\nbody\n");
  const limit = 8 * 1024 * 1024;
  const bytes = "한".repeat(Math.floor(limit / 3));
  assert.equal(checked(bytes + "ab"), bytes + "ab");
  assert.equal(checked(bytes + "abc"), null);
  h.select(1);
  assert.equal(checked("old"), null);
  h.select(0, true);
  assert.equal(checked("old"), null);
});

function messagePanel() {
  const { h, controls, sink, document, window, RevisionPanel } = fixture();
  const node = () => ({
    children: [], append(...children) { this.children.push(...children); },
    replaceChildren(...children) { this.children = children; },
    set innerHTML(_) { assert.fail("Never interpret a commit as markup"); },
  });
  document.createElement = node;
  const panel = Object.assign(Object.create(RevisionPanel.prototype), {
    log: h, generation: 0, copyMessage: controls.copyMessage.bind(controls),
    dialog: {showModal() { this.open = true; }, close() { this.open = false; }},
    source: node(), status: node(), alert: node(), area: node(), filter: node(),
    path: node(), body: node(), list: node(), listSetup() {},
  });
  h.select(100);
  h.scope = "refs/remotes/origin/main";
  const sha = h.rows[100].sha;
  const message = "Title\n\n<script>\t" + "한글".normalize("NFD") + "\n";
  const reply = {
    kind: "details", repo: h.repo.id, ticket: "native", selection: sha, scope: h.scope, source: "Sample",
    details: {sha, message, verified: false, parents: [], files: [], patch: ""},
  };
  let finish;
  window.sg = {
    revision: (_, request) => new Promise(resolve => {
      assert.deepEqual({...request}, { kind:"open", mode:"details", offset:100, row:0 });
      finish = resolve;
    }),
    cancelRevision: async () => {},
  };
  panel.openDetails(true);
  return {h, sink, panel, reply, finish: () => finish(reply), button: () => panel.path.children[0]};
}

test("a checked full message requires a fresh gesture and copies exactly the reviewed text", async () => {
  const { panel, sink, reply, finish, button } = messagePanel();
  sink.push("later copy");
  finish();
  await panel.settled();
  assert.equal(panel.body.children[1].textContent, reply.details.message);
  const copy = button();
  copy.onclick({isTrusted: false});
  assert.deepEqual(sink, ["later copy"]);
  copy.onclick({isTrusted: true});
  copy.onclick({isTrusted: true});
  assert.deepEqual(sink, ["later copy", reply.details.message]);
  assert.equal(panel.dialog.open, false);
});

test("closed panels, late replies and stale selections cannot publish a full message", async () => {
  for (const change of [
    ({panel}) => panel.close(),
    ({reply}) => { reply.details.sha = "f".repeat(40); },
    ({reply}) => { reply.details.verified = true; },
    ({reply}) => { reply.scope = "HEAD"; },
    ({h}) => { h.repo = { ...h.repo, identity: "another checkout" }; },
    ({h}) => { h.snapshot = "replacement"; },
    ({h}) => h.select(99),
  ]) {
    const run = messagePanel();
    change(run);
    run.finish();
    await run.panel.settled();
    assert.equal(run.button(), undefined);
    assert.deepEqual(run.sink, []);
  }
  const {h, panel, sink, finish, button} = messagePanel();
  finish();
  await panel.settled();
  h.select(99);
  button().onclick({isTrusted:true});
  assert.match(panel.alert.textContent, /Selection changed/);
  assert.deepEqual(sink, []);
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

// The modal and the final copy event use the real production path. All
// events, the DOM and the text/plain destination below are in-memory fakes.
function previewFixture() {
  const run = fixture();
  const { controls, state, host, h, document, window, grid, status, CopyContextPreview, logSelection } = run;
  const dom = new Map([["history", grid], ["log-copy-status", status]]);
  function node() {
    return {
      children: [], dataset: {}, setAttribute() {},
      append(child) { this.children.push(child); },
      contains(child) { return this.children.includes(child); },
      focus() { document.activeElement = this; },
      close() { this.open = false; },
      showModal() { this.open = true; },
    };
  }
  for (const id of ["context-cancel", "context-subjects", "context-preview", "context-copy",
      "context-text", "context-label", "context-label-option", "context-scope", "revision-status",
      "scope", "search", "manager-toggle"]) dom.set(id, node());
  document.getElementById = id => dom.get(id);
  document.createElement = node;
  document.hasFocus = () => true;
  document.addEventListener = window.addEventListener = function(type, fn) { this["on" + type] = fn; };
  grid.focus = () => { document.activeElement = grid; };
  Object.assign(h.repo, {identity: "checkout-3"});
  h.rows.forEach((row, i) => { row.parents = [sample(i + 1).sha]; });
  h.rows[0].subject = "Confidential: example@example.invalid";
  h.shallow = false;
  Object.assign(state, {revision: 1, tabs: [3, 4], target: 4});
  Object.assign(state.entries[0], {family: 5, main: false});
  dom.get("scope").value = h.scope;
  dom.get("search").value = "";
  host.contextPreview = true;
  const preview = new CopyContextPreview(h, host, (e, request) => controls.request(e, request));
  const copy = dom.get("context-copy");
  const dialog = dom.get("context-preview");
  const text = dom.get("context-text");
  const subjects = dom.get("context-subjects");
  function offer() {
    const menu = node();
    menu.showModal();
    preview.offer(menu, logSelection(h));
    return menu.children[0];
  }
  function open() {
    const item = offer();
    assert.ok(!item.disabled);
    item.onclick();
    assert.ok(dialog.open && !subjects.checked && !copy.disabled);
    return text.textContent;
  }
  return {...run, dom, dialog, copy, text, subjects, offer, open, preview,
    confirm: () => copy.onclick({isTrusted: true})};
}

test("explicit context confirmation publishes exactly the reviewed plain text once", () => {
  const f = previewFixture();
  const minimal = f.open();
  assert.ok(!minimal.includes("Confidential") && minimal.includes("family #5 · Checkout #3"));
  f.copy.onclick({isTrusted: false});
  assert.equal(f.dialog.open, true);
  f.host.check = true;
  f.confirm();
  assert.deepEqual(f.sink, []);
  f.host.check = false;
  f.document.execCommand = name => {
    assert.equal(name, "copy");
    f.controls.write(f.copyEvent());
    f.controls.write(f.copyEvent());
    return true;
  };
  const old = f.copy.onclick;
  f.confirm();
  old({isTrusted: true});
  assert.deepEqual(f.sink, [minimal]);
  assert.ok(!f.dialog.open && !f.text.textContent && f.copy.disabled);
  f.open();
  f.subjects.checked = true;
  f.subjects.onchange();
  const withTitles = f.text.textContent;
  assert.match(withTitles, /Confidential/);
  f.confirm();
  assert.deepEqual(f.sink, [minimal, withTitles]);
  assert.equal(f.open(), minimal);
  f.dom.get("context-cancel").onclick();
  assert.deepEqual(f.sink, [minimal, withTitles]);
});

test("context cannot outlive a selection, owner, IME, workspace or payload change", () => {
  for (const change of [
    f => f.h.select(1), f => f.h.repo = {...f.h.repo}, f => f.h.snapshot = "moved",
    f => f.h.scope = "ALL", f => f.dom.get("scope").value = "ALL",
    f => f.host.composing = () => true, f => f.document.hasFocus = () => false,
    f => f.state.revision++, f => f.state.viewing = 4, f => f.state.entries[0].family++,
    f => f.state.entries[0].available = false, f => f.h.rows[0].parents = [sample(80).sha],
    f => f.h.error = "unavailable", f => f.dom.get("search").value = "new search",
    f => f.document.oncompositionstart(), f => f.document.onkeydown({keyCode: 229}),
    f => f.window.onblur(), f => f.dom.get("manager-toggle").disabled = true,
  ]) {
    for (const phase of ["review", "event"]) {
      const f = previewFixture();
      f.open();
      const confirm = f.copy.onclick;
      if (phase === "review") change(f);
      else f.document.execCommand = () => {
        change(f);
        f.controls.write(f.copyEvent());
        return true;
      };
      confirm({isTrusted: true});
      assert.deepEqual(f.sink, [], phase + " " + change);
      assert.equal(f.controls.pending, undefined);
    }
  }
});

test("a refreshed selection or focus loss on close cannot reuse a previous approval", () => {
  const f = previewFixture();
  f.open();
  const confirm = f.copy.onclick;
  f.h.select(1);
  f.preview.invalidate();
  f.h.select(0);
  confirm({isTrusted: true});
  assert.deepEqual(f.sink, []);
  f.open();
  f.status.textContent = "Copied from 1 commit";
  f.grid.focus = () => { f.document.activeElement = null; };
  f.confirm();
  assert.match(f.status.textContent, /not copied/);
  assert.deepEqual(f.sink, []);
});

test("review text, title consent, menu lifetime and selection cap are checked explicitly", () => {
  const f = previewFixture();
  const item = f.offer();
  f.window.onblur();
  item.onclick();
  assert.ok(!f.dialog.open);
  f.open();
  f.text.textContent += "modified";
  f.confirm();
  f.open();
  f.subjects.checked = true;
  f.confirm();
  f.open();
  f.subjects.checked = true;
  f.subjects.onchange();
  f.h.rows[0].subject = "Changed";
  f.confirm();
  f.h.select(31, true);
  assert.ok(!f.offer().disabled);
  f.h.select(32, true);
  assert.ok(f.offer().disabled);
  assert.deepEqual(f.sink, []);
});

// Reuse the real context presenter and request/write handshake. The
// Details modal stays mounted throughout. No OS input or clipboard exists.
function fileReviewFixture() {
  const f = previewFixture();
  f.controls.preview = f.preview;
  const selection = f.logSelection(f.h);
  const row = selection.rows[0];
  const details = { sha: row.sha, subject: row.subject, parents: [...row.parents],
    verified: false, message: "unrelated body", patch: "unrelated diff", files: [
      {status: "A", path: "docs/한글.txt"}, {status: "D", path: "old.txt"},
      {status: "M", path: "src/한글.txt"},
    ] };
  let live = true;
  const files = {details, indices: [2, 0], current: () => live};
  f.document.querySelector = () => ({id: "revision-view"});
  f.controls.reviewFiles(selection, files);
  assert.ok(f.dialog.open && !f.copy.disabled);
  return {...f, details, files, expire() { live = false; }};
}

test("only reviewed relative paths reach the in-memory sink from the live Details modal", () => {
  const f = fileReviewFixture();
  const exact = f.text.textContent;
  assert.ok(exact.endsWith('Changed paths 2\nA "docs/한글.txt"\nM "src/한글.txt"'));
  assert.doesNotMatch(exact, /Subject|Repository label|old.txt|unrelated|Confidential|@|Map/);
  f.controls.write(f.copyEvent());
  f.controls.request({isTrusted: true}, "rows");
  f.copy.onclick({isTrusted: false});
  f.host.check = true;
  f.confirm();
  assert.deepEqual(f.sink, []);
  f.host.check = false;
  f.document.execCommand = name => {
    assert.equal(name, "copy");
    assert.ok(f.dialog.open && f.document.activeElement === f.copy);
    f.controls.write(f.copyEvent());
    const duplicate = f.copyEvent();
    f.controls.write(duplicate);
    assert.equal(duplicate.defaultPrevented, true);
    return true;
  };
  f.confirm();
  assert.deepEqual(f.sink, [exact]);
  assert.equal(f.dialog.open, false);
  assert.equal(f.controls.pending, undefined);
  assert.match(f.dom.get("revision-status").textContent, /Copied/);
});

test("the approved subject and label belong to this file preview only", () => {
  const f = fileReviewFixture();
  const label = f.dom.get("context-label");
  label.checked = true;
  label.onchange();
  f.subjects.checked = true;
  f.subjects.onchange();
  const approved = f.text.textContent;
  assert.ok(approved.includes('Repository label "Map"') && approved.includes('Subject "Confidential'));
  f.confirm();
  assert.deepEqual(f.sink, [approved]);
  f.controls.reviewFiles(f.logSelection(f.h), f.files);
  assert.ok(!label.checked && !f.subjects.checked);
  assert.doesNotMatch(f.text.textContent, /Map|Confidential/);
});

test("a lost ticket, changed path or different owner cannot deliver from the file review", () => {
  for (const change of [
    f => f.expire(), f => f.files.indices.pop(), f => f.details.files[0].path = "changed",
    f => f.details.parents = [], f => f.h.repo = {...f.h.repo, id: 4},
    f => f.h.select(1), f => f.document.oncompositionstart(), f => f.window.onblur(),
    f => f.host.composing = () => true, f => f.document.hasFocus = () => false,
    f => f.state.revision++, f => f.dom.get("scope").value = "ALL",
  ]) {
    for (const phase of ["confirm", "event"]) {
      const f = fileReviewFixture();
      const confirm = f.copy.onclick;
      let attempted;
      if (phase === "confirm") change(f);
      else f.document.execCommand = () => {
        change(f);
        attempted = f.copyEvent();
        f.controls.write(attempted);
        return true;
      };
      confirm({isTrusted: true});
      if (phase === "event") assert.equal(attempted?.defaultPrevented, true, String(change));
      assert.deepEqual(f.sink, [], phase + " " + change);
      assert.equal(f.controls.pending, undefined);
    }
  }
});

test("moving native copy focus away from the exact confirm button refuses the handoff", () => {
  const f = fileReviewFixture();
  f.document.execCommand = () => {
    f.document.activeElement = f.grid;
    f.controls.write(f.copyEvent());
    return true;
  };
  f.confirm();
  assert.deepEqual(f.sink, []);
});
