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
const { blameMatches, blameRange, renderBlame, blameControls, blameLineCount, RevisionPanel, matchesOrigin, originMatches } = new vm.Script(
  outputText + "\n({blameMatches, blameRange, renderBlame, blameControls, blameLineCount, RevisionPanel, matchesOrigin, originMatches})"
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
    ticket: "blob-ticket", generation: 12, selected: 1, fileVersion: 0,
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

function investigation() {
  const panel = viewer();
  panel.items = [{}, {kind: "blob", name: "notes", mode: "100644", oid: "c".repeat(40)}];
  panel.body.scrollTop = 110;
  panel.body.scrollLeft = 15;
  const origin = {
    entry: panel.items[1], index: 1, label: payload.label, total: 1,
    range: payload.range, line: 1, revision: payload.lines[0].revision, top: 110, left: 15,
  };
  return { panel, origin };
}

test("find a full origin in this file only, retaining every matching parent in native order", () => {
  const samePrefix = "b".repeat(39) + "d";
  const merge = "b".repeat(40);
  const rows = [samePrefix, merge, merge, sha].map((revision, i) => ({
    revision, parent: String(i).repeat(40), label: "same display path",
  }));
  assert.deepEqual(Array.from(originMatches(rows, merge)), [1, 2]);
  assert.deepEqual(Array.from(originMatches(rows, merge.slice(0, 12))), []);
  assert.deepEqual(Array.from(originMatches(rows, "f".repeat(40))), []);
  assert.deepEqual(Array.from(originMatches([], merge)), []);
});

test("a blame line asks for history by ticket and index only; detached controls cannot redirect it", () => {
  const {panel, origin} = investigation(), requests = [];
  panel.request = (request, selected) => requests.push([request, selected]);
  const click = panel.fromBlame(payload);
  click({...payload.lines[0]});
  panel.area.inert = true;
  click(payload.lines[0]);
  panel.area.inert = false;
  panel.ticket = "rotated";
  click(payload.lines[0]);
  panel.ticket = "blob-ticket";
  click(payload.lines[0]);
  panel.selected = 0;
  click(payload.lines[0]);
  assert.equal(requests.length, 1);
  assert.deepEqual(JSON.parse(JSON.stringify(requests[0])), [{kind:"history", ticket:"blob-ticket", index:1}, origin]);
});

test("restoring the line requires fresh file, range and full revision evidence", () => {
  const {origin} = investigation();
  assert(matchesOrigin(payload, origin));
  for (const changed of [{total_lines:2}, {label:"other"}, {range:null}, {lines:[]},
    {lines:[{...payload.lines[0],revision:"b".repeat(39)+"f"}]}]) {
    assert(!matchesOrigin({...payload, ...changed}, origin));
  }
});

const blob = {kind:"files", action:"blob", ticket:"new-blob", selection:sha, scope:"HEAD",
  repo:1, source:"demo", text:"literal\n", label:payload.label, notice:null,
  partial:false, blame_available:true, trace_available:false};

test("a failed Back read cannot show old attribution or use an unrelated grant", async () => {
  for (const bad of [{repo:3}, {selection:"d".repeat(40)}, {scope:"ALL"},
    {label:"other"}, {notice:"busy"}, {ticket:"blob-ticket"}, {blame_available:false},
    {text:"line\nextra\n"}, {partial:true}]) {
    const {panel, origin} = investigation(), calls = [];
    sg.revision = async (_, request) => { calls.push(request); return {...blob, ...bad}; };
    panel.request({kind:"browse", ticket:panel.ticket, index:1}, origin);
    await panel.settled();
    assert.equal(calls.length, 1);
    assert(!panel.ticket && !panel.body.children.length && panel.alert.textContent);
  }
});

test("Back rotates tickets and closing cancels the second read without publishing a late result", async () => {
  const {panel, origin} = investigation(), calls = [], cancelled = [];
  let complete, ready;
  const second = new Promise(resolve => { ready = resolve; });
  sg.cancelRevision = async generation => cancelled.push(generation);
  sg.revision = async (generation, request) => {
    calls.push([generation, request]);
    if (calls.length === 1) return blob;
    ready();
    return new Promise(resolve => { complete = resolve; });
  };
  panel.request({kind:"browse", ticket:panel.ticket, index:1}, origin);
  await second;
  assert(panel.area.inert);
  assert.deepEqual(JSON.parse(JSON.stringify(calls)), [
    [13, {kind:"browse", ticket:"blob-ticket", index:1}],
    [14, {kind:"blame", ticket:"new-blob", range:payload.range}],
  ]);
  panel.close();
  complete(reply);
  await panel.settled();
  assert.deepEqual(cancelled, [14]);
  assert(!panel.ticket && !panel.body.children.length && !panel.alert.textContent);
});

test("changing A to B and back cannot revive detached actions on the same ticket", () => {
  const {panel} = investigation(), sent = [];
  panel.request = request => sent.push(request.kind);
  const previous = panel.fromBlame(payload), previousRange = panel.chooseBlame();
  for (const index of [0, 1]) {
    panel.selected = index;
    panel.clearFile();
  }
  previous(payload.lines[0]);
  previousRange(null);
  assert.deepEqual(sent, []);
  panel.fromBlame(payload)(payload.lines[0]);
  panel.chooseBlame()(null);
  assert.deepEqual(sent, ["history", "blame"]);
});

function review() {
  const {panel, origin} = investigation();
  const focus = {index:origin.index, entry:origin.entry, label:payload.label, total:1, range:payload.range, view:null};
  const calls = [];
  const request = {kind:"blame", ticket:panel.ticket, range:payload.range};
  const history = {kind:"files", repo:1, scope:"HEAD", selection:sha, source:"demo",
    ticket:"history-ticket", action:"history", label:payload.label, history:[], notice:null, partial:true};
  return {panel, focus, calls, request, history};
}

test("last edits uses the rotated attribution ticket and the selected index, never IDs or labels", async () => {
  const {panel, focus, calls, request, history} = review();
  let shown;
  panel.showEdges = (files, single, investigation) => { shown = {files, single, investigation}; };
  sg.revision = async (generation, body) => {
    calls.push([generation, body]);
    return body.kind === "blame" ? reply : history;
  };
  panel.request(request, focus);
  await panel.settled();
  assert.deepEqual(JSON.parse(JSON.stringify(calls)), [[13, request],
    [14, {kind:"history", ticket:"new-ticket", index:1}]]);
  assert.equal(shown.files, history);
  assert.equal(shown.single, undefined);
  assert.equal(shown.investigation.view, payload);
  assert.equal(panel.ticket, history.ticket);
});

test("a stop notice or mismatched range never starts a file-history read", async () => {
  for (const change of [{range:null, lines:[], notice:"Shallow history"}, {total_lines:2},
    {label:"different"}, {selection:"f".repeat(40)}, {range:{first:1,last:2}}]) {
    const {panel, focus, calls, request} = review();
    sg.revision = async (_, body) => {
      calls.push(body.kind);
      return {...reply, blame:{...payload,...change}};
    };
    panel.request(request, focus);
    await panel.settled();
    assert.deepEqual(calls, ["blame"]);
    if (change.notice) {
      assert.match(JSON.stringify(panel.body), /Shallow history/);
      assert.equal(panel.ticket, "new-ticket");
    } else assert.equal(panel.ticket, "");
  }
});

test("an incomplete history or changed file cannot attach a comparison to another selection", async () => {
  for (const wrong of [{action:"tree"}, {label:"different"}, {ticket:"new-ticket"}, {scope:"ALL"},
    {repo:7}, {selection:"e".repeat(40)}]) {
    const {panel, focus, request, history} = review();
    let published = false;
    panel.showEdges = () => { published = true; };
    sg.revision = async (_, body) => body.kind === "blame" ? reply : {...history, ...wrong};
    panel.request(request, focus);
    await panel.settled();
    assert(!published && !panel.ticket && !panel.body.children.length);
  }
});

test("two windows keep independent range results when one closes during the second read", async () => {
  const a = review(), b = review(), canceled = [];
  const visible = [];
  a.panel.showEdges = () => visible.push("a");
  b.panel.showEdges = () => visible.push("b");
  let pending, resume;
  const reachedHistory = new Promise(resolve => {pending = resolve;});
  sg.revision = async (_, body) => {
    if (body.kind === "blame") return body === a.request ? reply : {...reply, ticket:"b-1"};
    if (body.ticket === "b-1") return {...b.history, ticket:"b-2"};
    pending();
    return new Promise(resolve => {resume = resolve;});
  };
  sg.cancelRevision = async generation => canceled.push(generation);
  a.panel.request(a.request, a.focus);
  await reachedHistory;
  a.panel.close();
  b.panel.request(b.request, b.focus);
  await b.panel.settled();
  resume(a.history);
  await a.panel.settled();
  assert.deepEqual(visible, ["b"]);
  assert.deepEqual(canceled, [14]);
  assert.equal(b.panel.ticket, "b-2");
  assert.equal(a.panel.ticket, "");
});

test("changing the highlighted file before the first reply revokes the pending review", async () => {
  const {panel, focus, calls, request} = review();
  sg.revision = async (_, body) => { calls.push(body.kind); return reply; };
  panel.request(request, focus);
  panel.clearFile();
  await panel.settled();
  assert.deepEqual(calls, ["blame"]);
  assert.equal(panel.ticket, "");
});
