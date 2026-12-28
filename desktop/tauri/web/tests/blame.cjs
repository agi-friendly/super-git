const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");
function node(tag) {
  return { tag, children: [], textContent: "", style: {},
    append(...a) { this.children.push(...a); },
    replaceChildren(...a) { this.children = a; },
    setAttribute() {}, focus() {} };
}
const sg = {};
const source = ["blame", "revision"].map(name =>
  fs.readFileSync(path.join(__dirname, "../src/" + name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { blameMatches, blameRange, renderBlame, blameControls, blameLineCount, RevisionPanel } = new vm.Script(
  outputText + "\n({blameMatches, blameRange, renderBlame, blameControls, blameLineCount, RevisionPanel})"
).runInNewContext({ document: { createElement: node }, window: { sg } });
const sha = "a".repeat(40);
const payload = {
  selection: sha, label: "<script>", range: { first: 1, last: 1 },
  total_lines: 1, notice: null, lines: [{
    line: 1, origin_line: 2, revision: "b".repeat(40),
    author: "<img onerror>", authored_at: 1, origin_label: "old", text: "<b>actual code</b>",
  }],
};
test("range is inclusive and stale or malformed replies are refused", () => {
  assert(blameMatches(payload, sha, null));
  assert(!blameMatches(payload, "c".repeat(40), null));
  assert(!blameMatches({ ...payload, lines: [{ ...payload.lines[0], line: 2 }] }, sha, null));
  assert(!blameMatches(payload, sha, { first: 2, last: 2 }));
  assert(!blameMatches({ ...payload, total_lines: 2001 }, sha, { first: 1, last: 1 }));
  assert(!blameMatches({ ...payload, lines: [{ ...payload.lines[0], revision: "0".repeat(40) }] }, sha, null));
  assert(!blameRange(0, 1, 1));
  assert(!blameRange(1, 2, 1));
  assert(blameRange(1, 1, 1));
  assert(blameMatches({ ...payload, range: null, lines: [], notice: "Unsupported" }, sha, null));
});
test("untrusted commit labels, authors and code remain text; no origin grant", () => {
  const container = node("container");
  renderBlame(container, payload, () => { throw Error("unexpected callback"); });
  const output = JSON.stringify(container);
  assert(output.includes("<b>actual code</b>"));
  assert(output.includes("<img onerror>"));
  assert(!output.includes('"tag":"script"'));
  assert(!output.includes('"tag":"img"'));
  assert(!output.includes('"tag":"a"'));
});
test("only committed regular text previews have LF-based line bounds", () => {
  const regular = { kind: "blob", mode: "100644" };
  const file = { blame_available: true, action: "blob", partial: false, notice: null, text: "첫 줄\r\n\n끝\n" };
  assert.equal(blameLineCount(regular, file), 3);
  assert.equal(blameLineCount({ ...regular, mode: "100755" }, { ...file, text: "a\u2028b" }), 1);
  assert.equal(blameLineCount(regular, { ...file, text: "" }), 0);
  assert.equal(blameLineCount(regular, { ...file, text: "\n" }), 1);
  for (const item of [undefined, { ...regular, mode: "120000" }, { ...regular, kind: "symlink" }]) {
    assert.equal(blameLineCount(item, file), null);
  }
  for (const change of [{ blame_available: false }, { notice: "Unavailable" }, { partial: true }, { action: "diff" }, { text: null }]) {
    assert.equal(blameLineCount(regular, { ...file, ...change }), null);
  }
});
test("initial range can bypass full attribution, invalid bounds keep the preview", () => {
  const requests = [];
  const controls = blameControls(4, null, bounds => requests.push(bounds));
  const field = id => controls.children.find(item => item.id === id);
  const send = (first, last) => {
    field("blame-first").valueAsNumber = first;
    field("blame-last").valueAsNumber = last;
    field("blame-range").onclick();
  };
  for (const bounds of [[0, 1], [2, 1], [2.5, 4], [1, 5], [NaN, 1]]) send(...bounds);
  assert.equal(requests.length, 0);
  assert.match(field("blame-error").textContent, /1 to 4/);
  send(2, 4);
  field("revision-blame").onclick();
  assert.deepEqual(JSON.parse(JSON.stringify(requests)), [{ first: 2, last: 4 }, null]);
});

// Exercise the same request/response and close handlers as the modal,
// without installing browser, clipboard or native command capabilities.
function viewer() {
  return Object.assign(Object.create(RevisionPanel.prototype), {
    dialog: { open: true, close() { this.open = false; } },
    source: node("div"), status: node("div"), alert: node("div"), body: node("div"),
    path: node("div"), area: node("div"), filter: node("input"), list: node("div"),
    ticket: "blob-ticket", generation: 12, selected: 1,
    anchor: { repo: 1, scope: "HEAD", sha },
  });
}
const reply = { kind: "blame", repo: 1, scope: "HEAD", selection: sha, source: "demo",
  ticket: "new-ticket", blame: payload };
test("only the current ticket and requested bounds cross the bridge, prior callbacks expire", async () => {
  const panel = viewer(), calls = [];
  sg.revision = async (generation, request) => { calls.push([generation, request]); return reply; };
  const choose = panel.chooseBlame();
  panel.selected = 2;
  choose(null);
  panel.selected = 1;
  choose({ first: 1, last: 1 });
  choose(null);
  await panel.settled();
  choose(null);
  assert.equal(panel.ticket, "new-ticket");
  assert.equal(panel.body.children[0].id, "revision-attribution");
  assert.deepEqual(JSON.parse(JSON.stringify(calls)),
    [[13, { kind: "blame", ticket: "blob-ticket", range: { first: 1, last: 1 } }]]);
});
test("closing the viewer cancels the in-flight generation and discards late replies", async () => {
  const panel = viewer(), cancelled = [];
  sg.revision = async () => reply;
  sg.cancelRevision = async generation => cancelled.push(generation);
  panel.chooseBlame()(null);
  assert(panel.area.inert);
  panel.close();
  await panel.settled();
  assert.deepEqual(cancelled, [13]);
  assert.equal(panel.ticket, "");
  assert.equal(panel.body.children.length, 0);
  assert.equal(panel.alert.textContent, "");
});
test("verification failure or wrong checkout cannot keep prior attribution on screen", async () => {
  for (const invalid of [null, { ...reply, repo: 2 }, { ...reply, kind: "files" },
    { ...reply, blame: { ...payload, selection: "c".repeat(40) } }]) {
    const panel = viewer();
    panel.body.append(node("table"));
    sg.revision = async () => {
      if (!invalid) throw Error("private diagnostics");
      return invalid;
    };
    panel.chooseBlame()(null);
    await panel.settled();
    assert.equal(panel.ticket, "");
    assert.equal(panel.body.children.length, 0);
    assert.match(panel.alert.textContent, /Linked worktrees/);
    assert.doesNotMatch(panel.alert.textContent, /private diagnostics/);
  }
});

const trace = { kind: "trace", repo: 1, scope: "HEAD", selection: sha, source: "demo",
  ticket: "trace-ticket", label: "<script>", range: { first: 2, last: 3 }, total_lines: 4,
  changes: [{ revision: sha, parent: "c".repeat(40) }], notice: "Repeated lines may be ambiguous.",
  boundary: "path_introduction" };

function tracePanel() {
  const panel = viewer();
  panel.log = { repo: { id: 1 }, rows: [{sha, subject: "<img onerror>"}] };
  panel.traceSource = { label: trace.label, total: trace.total_lines };
  return panel;
}

test("trace is opt-in, accepts only inclusive bounds, and displays read-only text", async () => {
  const panel = tracePanel(), calls = [];
  sg.revision = async (generation, request) => { calls.push([generation, request]); return trace; };
  const controls = blameControls(4, null, panel.chooseBlame(), panel.chooseBlame("trace"));
  const field = id => controls.children.find(item => item.id === id);
  assert(!blameControls(4, null, () => {}).children.some(item => item.id === "trace-range"));
  field("blame-first").valueAsNumber = 2;
  field("blame-last").valueAsNumber = 5;
  field("trace-range").onclick();
  assert.equal(calls.length, 0);
  field("blame-last").valueAsNumber = 3;
  field("trace-range").onclick();
  await panel.settled();
  field("trace-range").onclick();
  assert.deepEqual(JSON.parse(JSON.stringify(calls)),
    [[13, {kind: "trace", range: trace.range, ticket: "blob-ticket"}]]);
  const output = JSON.stringify(panel.body);
  assert(output.includes("<script>") && output.includes("<img onerror>"));
  assert(!output.includes('"tag":"script"') && !output.includes('"tag":"img"') && !output.includes('"tag":"a"'));
  assert.match(output, /parent lacks this exact path/);
  assert.match(output, /may be ambiguous/);
});

test("missing trace proof clears the selection while a real stop never implies a root", async () => {
  for (const invalid of [{repo: 2}, {ticket: "blob-ticket"}, {label: "foreign"}, {total_lines: 5},
    {range: {first: 1, last: 3}}, {changes: []}, {changes: trace.changes.concat(trace.changes)},
    {boundary: null}, {boundary: "root_commit"}, {boundary: "__proto__"},
    {changes: [{revision: "0".repeat(40), parent: sha}]}]) {
    const panel = tracePanel();
    sg.revision = async () => ({...trace, ...invalid});
    panel.chooseBlame("trace")(trace.range);
    await panel.settled();
    assert.equal(panel.ticket, "");
    assert.match(panel.alert.textContent, /Cannot verify this range/);
  }
  for (const [boundary, expected] of [["git_stopped_earlier", /Git stopped/], ["type_change", /different file type/]]) {
    const panel = tracePanel();
    sg.revision = async () => ({...trace, boundary});
    panel.chooseBlame("trace")(trace.range);
    await panel.settled();
    assert.match(JSON.stringify(panel.body), expected);
  }
  const panel = tracePanel();
  sg.revision = async () => ({...trace, boundary: null, changes: [], notice: "Cannot follow a merge."});
  panel.chooseBlame("trace")(trace.range);
  await panel.settled();
  assert.match(JSON.stringify(panel.body), /Cannot follow a merge/);
  assert.doesNotMatch(JSON.stringify(panel.body), /trace-results|trace-boundary/);
});

test("a superseded trace cannot update a new selection or a closed viewer", async () => {
  const panel = tracePanel(), cancelled = [];
  sg.revision = async () => trace;
  sg.cancelRevision = async generation => cancelled.push(generation);
  const choose = panel.chooseBlame("trace");
  panel.selected++;
  choose(trace.range);
  assert.equal(panel.generation, 12);
  panel.selected--;
  choose(trace.range);
  panel.close();
  await panel.settled();
  assert.deepEqual(cancelled, [13]);
  assert.equal(panel.ticket, "");
  assert.equal(panel.body.children.length, 0);
});
