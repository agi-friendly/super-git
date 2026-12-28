const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["ime", "manager", "branch_table", "branches"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({ BranchPane, branchCell })");
const main = {
  branch: "main", path: "/fixture/Main", main: true, sha: "a".repeat(40),
  committedAt: "2025-02-01T11:00:00-07:00", authoredAt: "2025-02-02T01:00:00+11:00",
  subject: "First", upstream: "refs/remotes/local/main", status: "dirty", merged: true, locked: false,
};
const topic = {
  ...main, branch: "topic", path: "/fixture/별빛 Bay", main: false, sha: "b".repeat(40),
  committedAt: "2025-02-02T01:00:00+09:00", authoredAt: "2025-02-01T15:00:00+00:00",
  subject: "<script>literal</script>", upstream: null, status: "clean", merged: false, locked: true,
};
const detached = { ...topic, branch: "", path: "/fixture/Bay", status: "unknown", merged: null };
const missing = { ...topic, branch: "old", path: "/fixture/Old", status: "unavailable" };
const idle = { ...topic, branch: "idle", path: null, status: "none", locked: false };
const report = {
  ticket: "first", repo: 77, revision: 12, base: main.branch, baseSha: main.sha, current: 2,
  rows: [detached, topic, main, missing, idle],
};

function harness(read = async () => report) {
  const ids = new Map();
  const revoked = [];
  function node(tag) {
    return {
      tag, children: [], dataset: {}, attributes: {}, value: "", open: false,
      set id(key) { ids.set(key, this); },
      setAttribute(key, value) { this.attributes[key] = value; },
      removeAttribute(key) { delete this.attributes[key]; },
      addEventListener(type, handler) { this["on" + type] = handler; },
      append(...items) { this.children.push(...items); },
      replaceChildren(fragment) { this.children = fragment?.children || []; },
      get rows() { return this.children; },
      get sectionRowIndex() { return ids.get("branches-rows").rows.indexOf(this); },
      insertCell() { const cell = node("td"); this.append(cell); return cell; },
      add(item) { this.append(item); },
      showModal() { this.open = true; }, close() { this.open = false; },
      focus() { document.activeElement = this; }, scrollIntoView() {},
    };
  }
  const document = { body: node("body"), createElement: node, createDocumentFragment: node };
  const window = { sg: { closeBranches: async () => revoked.push(1) } };
  const { BranchPane } = script.runInNewContext({
    document, window, AbortController, Option: function(text, value) { Object.assign(this, {text, value}); },
  });
  const panel = new BranchPane(read);
  const trigger = node("button");
  panel.open(report.repo, report.revision, trigger);
  const el = name => ids.get("branches-" + name);
  const filter = value => { el("search").value = value; el("search").oninput({}); };
  const sort = column => el(column).children[0].onclick();
  const rows = () => el("rows").children;
  const selected = () => rows().find(tr => tr.attributes["aria-selected"] === "true");
  const compare = row => { el("base").value = String(row); el("base").onchange(); el("compare").onclick(); };
  return {panel, trigger, document, revoked, el, rows, selected, filter, sort, compare};
}

test("current checkout is independent of sort and selection, dates use UTC with original offsets in details", async () => {
  const {panel, el, rows, selected, sort, filter} = harness();
  await panel.settled();
  assert.equal(el("count").textContent, "5 of 5");
  assert.equal(rows()[0].dataset.current, "true");
  assert.equal(rows()[0].children[2].textContent, "2025-02-01 18:00:00");
  assert.ok(el("details").children.some(cell => cell.textContent === main.committedAt));
  rows()[2].onclick();
  assert.equal(selected().dataset.row, "1");
  sort("authoredAt");
  assert.equal(rows()[4].dataset.row, "2");
  assert.equal(selected().dataset.row, "1");
  sort("authoredAt");
  assert.equal(rows()[0].dataset.current, "true");
  filter("별빛".normalize("NFD"));
  assert.equal(rows().length, 1);
  assert.equal(selected().children[1].textContent, topic.subject);
  assert.equal(selected().children[1].children.length, 0);
  filter("No result");
  assert.equal(el("details").children.length, 0);
  assert.equal(el("empty").hidden, false);
  filter("");
  assert.equal(selected().dataset.row, "1");
});

test("detached, missing, unknown, locked, no checkout and dirty remain distinguishable", async () => {
  const {panel, el, rows, filter} = harness();
  await panel.settled();
  el("worktrees").onclick();
  assert.equal(rows().length, 4);
  const cells = rows().map(tr => tr.children[4]);
  assert.deepEqual(cells.map(cell => cell.dataset.state), ["dirty", "unknown", "clean", "unavailable"]);
  assert.equal(cells[2].textContent, "Clean · Locked");
  assert.equal(rows()[1].children[5].textContent, "Unknown");
  el("branches").onclick();
  assert.equal(rows().length, 4);
  assert.equal(rows().at(-1).children[4].textContent, "No worktree");
  filter("refs/remotes/local/main");
  assert.equal(rows()[0].dataset.current, "true");
  filter(topic.sha.toUpperCase());
  assert.equal(rows().length, 3);
});

test("base choices use a ticket and original local row only, even when filtered or sorted", async () => {
  const calls = [];
  const {panel, el, rows, sort, filter, compare, selected} = harness(async request => {
    calls.push(JSON.parse(JSON.stringify(request)));
    if (!request.choice) return report;
    return { ...report, ticket: "second", base: "topic", baseSha: topic.sha,
      rows: report.rows.map(row => ({ ...row, merged: row.branch ? row.sha === topic.sha : null })) };
  });
  await panel.settled();
  assert.deepEqual(el("base").children.map(option => option.value), ["1", "2", "3", "4"]);
  assert.equal(el("base").value, "2");
  for (const denied of [0, 2, 99]) compare(denied);
  sort("branch");
  filter("main");
  rows()[0].onclick();
  assert.equal(calls.length, 1);
  compare(1);
  assert.equal(rows().length, 0);
  await panel.settled();
  assert.deepEqual(calls, [
    {repo: 77, revision: 12, choice: null},
    {repo: 77, revision: 12, choice: {ticket: "first", row: 1}},
  ]);
  assert.equal(el("summary").textContent, "Base · refs/heads/topic · " + topic.sha);
  assert.equal(selected().dataset.row, "2");
  assert.equal(selected().children[5].textContent, "No");
});

test("a mismatched checkout, revision or chosen base never publishes old or substituted rows", async () => {
  const changed = [
    {repo: 2}, {revision: 3}, {current: 4}, {current: 1}, {ticket: ""}, {ticket: "first"},
    {baseSha: main.sha}, {base: "old"},
    {rows: report.rows.map(row => row === topic ? {...row, path: "/fixture/Other"} : row)},
  ];
  for (const patch of changed) {
    const {panel, compare, rows, el} = harness(async request => request.choice ?
      { ...report, ticket: "second", base: topic.branch, baseSha: topic.sha, ...patch } : report);
    await panel.settled();
    compare(1);
    await panel.settled();
    assert.equal(rows().length, 0);
    assert.equal(el("summary").textContent, "");
    assert.match(el("message").textContent, /Unavailable/);
  }
});

test("close revokes pending and idle tickets, restores focus and prevents late replies across reopen", async () => {
  const calls = [];
  const {panel, trigger, document, revoked, el, rows} = harness((request, signal) =>
    new Promise(resolve => calls.push({resolve, signal})));
  const old = panel.settled();
  panel.close();
  assert.equal(calls[0].signal.aborted, true);
  assert.equal(document.activeElement, trigger);
  panel.open(78, 13, trigger);
  calls[1].resolve({ ...report, repo: 78, revision: 13, current: 1 });
  await panel.settled();
  calls[0].resolve(report);
  await old;
  assert.equal(rows().find(tr => tr.dataset.current).dataset.row, "1");
  assert.equal(document.activeElement, el("search"));
  panel.close();
  panel.close();
  assert.equal(revoked.length, 2);
  assert.equal(rows().length, 0);
});

test("IME confirmation stays in search, subsequent Enter moves into a keyboard-only local inspection", async () => {
  const {panel, el, document, selected, filter} = harness();
  await panel.settled();
  const search = el("search");
  const enter = {key: "Enter", code: "Enter", preventDefault() {}};
  search.oncompositionstart();
  filter("별빛");
  assert.equal(el("count").textContent, "5 of 5");
  search.oncompositionend();
  search.onkeydown(enter);
  assert.equal(document.activeElement, search);
  assert.equal(el("count").textContent, "1 of 5");
  search.onkeyup(enter);
  search.onkeydown(enter);
  assert.equal(document.activeElement, selected());
  filter("");
  selected().onkeydown({key: "End", preventDefault() {}});
  assert.equal(selected().dataset.row, "4");
  selected().onkeydown({key: "Home", preventDefault() {}});
  assert.equal(selected().dataset.current, "true");
});

test("partial registration shows the fixed full-family instruction, never interpolated paths", async () => {
  const instruction = "Unavailable. Register the main folder and all linked worktrees in this example first.";
  for (const error of [instruction, instruction + " /private-location"]) {
    const {panel, rows, el} = harness(async () => { throw error; });
    await panel.settled();
    assert.equal(rows().length, 0);
    assert.equal(el("message").textContent === instruction, error === instruction);
    assert.doesNotMatch(el("message").textContent, /private-location/);
  }
});

test("a failed worker stays unavailable without renderer diagnostics", async () => {
  const {panel, el, rows} = harness(async () => { throw Error("private diagnostic"); });
  await panel.settled();
  assert.match(el("message").textContent, /Unavailable/);
  assert.doesNotMatch(el("message").textContent, /private/);
  assert.equal(rows().length, 0);
  assert.equal(el("compare").disabled, true);
});

test("search past 100 rows can compare a hidden base without substituting the filtered index", async () => {
  const many = Array.from({length: 125}, (_, index) => ({ ...idle, branch: "route/" + index }));
  const snapshot = { ...report, rows: [main, ...many], current: 0 };
  const calls = [];
  const {panel, rows, filter, el, compare} = harness(async request => {
    calls.push(request);
    if (!request.choice) return snapshot;
    return { ...snapshot, ticket: "new", base: "route/124", baseSha: idle.sha };
  });
  await panel.settled();
  assert.equal(rows().length, 126);
  filter("route/124");
  assert.equal(rows()[0].dataset.row, "125");
  filter("main");
  compare(125);
  await panel.settled();
  assert.equal(calls[1].choice.row, 125);
  assert.equal(el("summary").textContent, "Base · refs/heads/route/124 · " + idle.sha);
  assert.equal(el("count").textContent, "1 of 126");
});
