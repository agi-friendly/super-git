const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["history", "ime", "overview"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({overviewFilter,overviewComparison,overviewTime,OverviewPane})");
const { overviewFilter, overviewComparison, overviewTime } = script.runInNewContext();
const sha = "a".repeat(40);
const recent = [{subject: "한글", sha, date: "2025-01-01", author: "Alice"}];
const comparison = {
  branch: "main", head: sha, recent, incoming: [], observedAt: 100,
  tracking: "remote", upstream: "refs/remotes/demo/main", upstreamTip: "b".repeat(40),
  ahead: 2, behind: 0, comparisonError: null, refUpdatedAt: null,
};

test("compare only proven tips, including zero and incomplete history", () => {
  assert.equal(overviewComparison(comparison), "2 ahead · 0 behind");
  assert.match(overviewComparison({...comparison, behind: 1}), /Diverged/);
  for (const key of ["behind", "ahead", "upstream", "upstreamTip"]) {
    assert.equal(overviewComparison({...comparison, [key]: null}), "Comparison unavailable");
  }
  assert.equal(overviewComparison({...comparison, comparisonError: "Shallow"}), "Shallow");
  for (const tracking of ["none", "missing", "detached", "unborn", "unknown"]) {
    assert.doesNotMatch(overviewComparison({...comparison, tracking}), /ahead|behind/);
  }
  for (const timestamp of [null, Number.MAX_SAFE_INTEGER, 1.5]) assert.equal(overviewTime(timestamp), "unknown");
});

test("filter the selected range without mutating raw metadata", () => {
  for (const query of ["한글".normalize("NFD"), sha.toUpperCase(), "aliCE"]) {
    assert.equal(overviewFilter(recent, query)[0], recent[0]);
  }
  assert.equal(overviewFilter(recent, "other").length, 0);
  assert.equal(recent[0].subject, "한글");
});

function harness(read, available = true) {
  const elements = new Map();
  const node = () => ({
    set id(key) { elements.set(key, this); },
    children: [], dataset: {}, value: "", open: false,
    add() {}, addEventListener() {}, setAttribute() {},
    append(...children) { this.children.push(...children); },
    replaceChildren(...children) { this.children = children; },
    querySelectorAll() { return this.children; },
    showModal() { this.open = true; }, close() { this.open = false; },
  });
  const { OverviewPane } = script.runInNewContext({
    document: { body: node(), createElement: node }, Option: function() {},
    window: node(), AbortController, describe: (el, text) => { el.textContent = text; },
  });
  // Pin 2 is outside Open Tabs. Row 3 was unavailable before reading.
  const state = {revision: 9, viewing: 1, target: 2, tabs: [0, 1, 3],
    entries: [0, 1, 2, 3].map(id => ({ id, name: "Garden", available: id !== 3 }))};
  const panel = new OverviewPane(() => state, read, available);
  panel.open();
  return {panel, state, el: key => elements.get("overview-" + key)};
}

test("read open tabs only, viewed first, and isolate a mismatched response", async () => {
  const calls = [];
  const {panel, el} = harness(async request => {
    calls.push({...request});
    return {...comparison, repo: 1};
  });
  await panel.settled();
  assert.deepEqual(calls, [{repo: 1, revision: 9}, {repo: 0, revision: 9}]);
  assert.equal(el("tabs").children[0].children[3].textContent, "Unavailable");
  assert.equal(el("commits").children.length, 1);
  assert.equal(el("status").textContent, "1 of 3 read locally");
  assert.equal(el("tabs").children[0].dataset.overviewRepo, "0");
});

test("refused tab, including unsupported platform, cannot provide rows", async () => {
  let reads = 0;
  const reader = async () => { reads++; throw Error("private"); };
  for (const supported of [false, true]) {
    const {panel, el} = harness(reader, supported);
    await panel.settled();
    assert.equal(reads, supported ? 2 : 0);
    assert.equal(el("refresh").disabled, !supported);
    assert.equal(el("commits").children.length, 0);
    assert.doesNotMatch(el("details").textContent, /private/);
  }
});

test("stop, close and stale revisions discard a late reply before a second read", async () => {
  for (const reason of ["stop", "close", "revision"]) {
    const calls = [];
    const {panel, state, el} = harness((request, signal) => new Promise(resolve =>
      calls.push({signal, resolve})));
    if (reason === "revision") state.revision++;
    else el(reason).onclick();
    assert.equal(calls[0].signal.aborted, reason !== "revision");
    calls[0].resolve({...comparison, repo: 1});
    await panel.settled();
    assert.equal(calls.length, 1);
    assert.equal(el("dialog").open, reason === "stop");
    assert.equal(el("commits").children.length, 0);
    if (reason === "stop") assert.match(el("details").textContent, /Stopped/);
  }
});
