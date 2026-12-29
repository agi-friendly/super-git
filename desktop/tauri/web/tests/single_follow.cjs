const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = readFileSync(join(__dirname, "../src/single_follow.ts"), "utf8");
const script = new vm.Script(ts.transpileModule(source, {
  compilerOptions: {target: ts.ScriptTarget.ES2021},
}).outputText + "\nSingleFollow");

function setup() {
  const controls = new Map(), timers = [], calls = [], counts = [], opens = [];
  let pins = 0;
  function node(_, text = "", id = "") {
    const n = {textContent:text, dataset:{}, setAttribute(){}, append(){}, before(){}};
    controls.set(id, n);
    return n;
  }
  class FollowPaths {
    constructor(root, select, compare) { Object.assign(this, {root, select, compare}); }
    clear() { this.report = undefined; }
    render(report, mode, active, counts) { Object.assign(this, {report, mode, active, counts}); }
  }
  const sg = {
    singleFiles: (request, signal) => new Promise((resolve, reject) => calls.push({request,signal,resolve,reject})),
  };
  const SingleFollow = script.runInNewContext({
    window:{sg, setTimeout:(fn, delay) => timers.push({fn, delay})}, AbortController, FollowPaths,
    ui:node, selectedNode:node, changeLabel:s => s.replaceAll("\n", "\\u000a"),
    selectedAction:(text,id,click) => Object.assign(node("button",text,id), {click}),
    displayedPatchCounts: details => {
      counts.push(details);
      return details.files.map((_, i) => ({added:i ? null : 0, removed:i ? null : 3}));
    },
  });
  const rows = Array.from({length:105}, (_,i) => ({sha:(i+1).toString(16).padStart(40,"0"), parents:[]}));
  rows[102].parents = [rows[103].sha, rows[104].sha];
  const log = {
    repo:{id:7, identity:"member", name:"Atlas", available:true}, snapshot:"one", scope:"HEAD",
    head:rows[0].sha, branch:"trunk", active:-1, offset:100, rows, selected:new Set(),
  };
  const view = new SingleFollow(log, () => pins++, (...args) => opens.push(args));
  return {
    log, calls, counts, opens, pins:() => pins, view, ui:id => controls.get("follow-" + id),
    choose(...indices) {
      log.active = indices[0] ?? -1;
      log.selected = new Set(indices.map(i => log.rows[i].sha));
      view.refresh();
    },
    async flush() {
      for (const {fn, delay} of timers.splice(0)) {
        assert(delay >= 150 && delay <= 200);
        fn();
      }
      await Promise.resolve();
    },
    result(i, patch = null) {
      return {...rows[i], files:[{path:"경로/줄\n바꿈",status:"M"}, {path:"src/a",status:"A"}], patch};
    },
  };
}

async function load(h, index) {
  h.choose(index);
  await h.flush();
  h.calls.at(-1).resolve(h.result(index));
  await h.view.settled();
  assert.equal(h.ui("changes").dataset.state, "ready");
}

test("held arrows request just the active page row and never prefetch a patch", async () => {
  const h = setup();
  h.choose(0);
  h.choose(101);
  h.choose(102);
  await h.flush();
  assert.equal(h.calls.length, 1);
  assert.deepEqual({...h.calls[0].request}, {offset:200, row:2, counts:false});
  const late = h.result(102);
  await load(h, 103);
  assert(h.calls[0].signal.aborted);
  h.calls[0].resolve(late);
  await Promise.resolve();
  assert.equal(h.view.paths.report.selected[0].commit, h.log.rows[103].sha);
  h.choose(103);
  h.ui("list").click();
  h.ui("tree").click();
  await h.flush();
  assert.equal(h.calls.length, 2);
  assert(!h.counts.length);
});

test("a pin and a file jump require a current single row and keep raw path, status and index", async () => {
  const h = setup();
  await load(h, 102);
  assert.equal(h.view.paths.report.rows[0].label, "경로/줄\\u000a바꿈");
  h.ui("open").click();
  h.view.paths.compare(0);
  assert.deepEqual(h.opens, [[h.log.rows[102].sha,0,"경로/줄\n바꿈","M"]]);
  assert.equal(h.pins(), 1);
  h.log.repo = {...h.log.repo, identity:"other"};
  h.view.paths.compare(0);
  h.ui("open").click();
  assert.equal(h.opens.length, 1);
  assert.equal(h.pins(), 1);
  h.view.refresh();
  assert(!h.view.paths.report);
  h.view.pause();
  await h.flush();
  assert.equal(h.calls.length, 1);
});

test("Table reads once on demand. A new row keeps Table but needs a new explicit count request", async () => {
  const h = setup();
  await load(h, 102);
  h.view.paths.select(1);
  h.ui("table").click();
  h.ui("table").click();
  assert.equal(h.calls.length, 2);
  assert.deepEqual({...h.calls[1].request}, {offset:200,row:2,counts:true});
  h.calls[1].resolve(h.result(102, "verified"));
  await h.view.settled();
  assert.equal(h.view.paths.active, 1);
  assert.equal(h.view.paths.counts.get(0).added, 0);
  assert.equal(h.view.paths.counts.get(1).added, null);
  assert.match(h.ui("status").textContent, /Patch lines.*Parent 1/);
  await load(h, 104);
  assert.equal(h.view.paths.mode, "table");
  assert.equal(h.view.paths.counts, null);
  assert.equal(h.calls.length, 3);
  assert(!h.calls[2].request.counts && !h.ui("count").hidden);
  h.ui("count").click();
  h.calls[3].resolve(h.result(104, "other"));
  await h.view.settled();
  assert.match(h.ui("status").textContent, /Patch lines.*Empty tree/);
  assert.deepEqual(h.counts.map(c => c.patch), ["verified", "other"]);
});

test("canceling counts or pausing suppresses late results", async () => {
  const h = setup();
  await load(h, 0);
  h.ui("table").click();
  h.ui("list").click();
  assert(h.calls[1].signal.aborted);
  h.calls[1].resolve(h.result(0,"late"));
  await h.view.settled();
  assert.equal(h.view.paths.mode, "list");
  assert(!h.view.paths.counts && !h.counts.length);
  h.ui("table").click();
  h.view.pause();
  assert(h.calls[2].signal.aborted);
  h.calls[2].resolve(h.result(0,"later"));
  await h.view.settled();
  assert(!h.view.paths.report && !h.counts.length);
  h.view.resume();
  await h.flush();
  assert(!h.calls[3].request.counts);
});

test("a changed parent, SHA, file order, exact spelling or status revokes the report and retries paths only", async () => {
  for (const mutate of [r => r.parents = [...r.parents].reverse(), r => r.sha = "another",
    r => r.files.reverse(), r => r.files[0].path = r.files[0].path.normalize("NFD"),
    r => r.files[0].status = "T", r => r.files.pop(), r => r.patch = null]) {
    const h = setup();
    await load(h, 102);
    h.ui("table").click();
    const wrong = h.result(102,"wrong");
    mutate(wrong);
    h.calls[1].resolve(wrong);
    await h.view.settled();
    assert(!h.view.paths.report && !h.counts.length);
    assert(!h.ui("retry").hidden && h.ui("open").disabled);
    h.view.refresh();
    await h.flush();
    assert.equal(h.calls.length, 2);
    h.ui("retry").click();
    await h.flush();
    assert.equal(h.calls.length, 3);
    assert(!h.calls[2].request.counts);
  }
});

test("unavailable, partial, multi-selection and absent rows clear all actions", async () => {
  const h = setup();
  h.choose();
  h.choose(1,2);
  h.log.shallow = true;
  h.choose(2);
  h.log.shallow = false;
  h.log.repo.available = false;
  h.choose(2);
  h.log.repo.available = true;
  h.log.error = "stale";
  h.choose(2);
  await h.flush();
  assert(!h.calls.length && h.ui("open").disabled && !h.view.paths.report);
});

test("an adjacent page retains the exact same active row. Eviction and scope changes discard it", async () => {
  const h = setup();
  await load(h, 102);
  const report = h.view.paths.report;
  h.log.busy = h.log.paging = true;
  h.view.refresh();
  assert(h.ui("open").disabled);
  h.log.busy = h.log.paging = false;
  h.log.rows = h.log.rows.slice(100);
  h.log.offset += 100;
  h.log.active -= 100;
  h.view.refresh();
  assert.equal(h.view.paths.report, report);
  assert(!h.ui("open").disabled);
  h.log.scope = "refs/heads/topic";
  h.view.refresh();
  assert(!h.view.paths.report);
  h.choose();
  await h.flush();
  assert.equal(h.calls.length, 1);
});

test("empty commits have no count request and malformed reports cannot open a file", async () => {
  for (const kind of ["empty","duplicate","unsupported","unexpected patch"]) {
    const h = setup();
    h.choose(0);
    await h.flush();
    const result = h.result(0);
    if (kind === "empty") result.files = [];
    if (kind === "duplicate") result.files.push(result.files[0]);
    if (kind === "unsupported") result.files[0].status = "R100";
    if (kind === "unexpected patch") result.patch = "unexpected";
    h.calls[0].resolve(result);
    await h.view.settled();
    if (kind === "empty") {
      assert.match(h.ui("status").textContent, /0 paths/);
      h.ui("table").click();
      assert(h.ui("count").hidden && h.calls.length === 1);
    } else assert(!h.view.paths.report && h.ui("open").disabled);
  }
});
