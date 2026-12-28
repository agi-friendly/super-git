// Exercise the real window controller with delayed, synthetic page replies.
// Native grant resolution and comparison integrity are tested in Rust.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["history", "signals"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const model = new vm.Script(outputText +
  "\n({ signalRules, signalIssueKey, signalEvidence, signalTargets, signalStatus, LogSignals })");
const { signalRules, signalIssueKey, signalEvidence, signalTargets, signalStatus } =
  model.runInNewContext({ TextEncoder });

function commit(id, subject = "Patch", author = "Garden") {
  return { sha: id.toString(16).padStart(40, "0"), subject, author };
}

test("author, title, no key and literal path are independent even with normalization differences", () => {
  const folder = "한 글".normalize("NFD");
  const rules = signalRules("수정, NOVA", "제목", true, folder + "/\n한 글");
  const row = commit(100, "제목".normalize("NFD"), "Nova");
  const hit = signalEvidence(row, rules, { sha: row.sha, error: null, matches: [folder + "/one"], matched_count: 1 });
  assert.deepEqual([...hit.kinds], ["Author", "Title", "No key", "Path"]);
  assert.deepEqual([...rules.paths], [folder, "한 글"]);
  assert.ok(hit.reasons.at(-1).includes(folder));
  assert.equal(hit.unknown || hit.pending, false);
  assert.equal(signalIssueKey("[ABC_2-9] title"), true);
  assert.equal(signalIssueKey("#15 Title"), true);
  assert.equal(signalIssueKey("가ABC-9"), false);
  assert.equal(signalIssueKey("ABC-9나"), false);
});

test("unknown and pending are distinct from a negative path match; text evidence survives", () => {
  const rules = signalRules("Garden", "", false, "src");
  const row = commit(101);
  const pending = signalEvidence(row, rules);
  assert.equal(pending.pending, true);
  assert.equal(pending.unknown, false);
  for (const fields of [{ error: "Incomplete" }, { sha: commit(102).sha }, { matched_count: 1 }]) {
    const hit = signalEvidence(row, rules, { sha: row.sha, matches: [], error: null, matched_count: 0, ...fields });
    assert.equal(hit.unknown, true);
    assert.deepEqual([...hit.kinds], ["Author"]);
  }
  const miss = signalEvidence(row, rules, { sha: row.sha, matches: [], error: null, matched_count: 0 });
  assert.equal(miss.pending || miss.unknown, false);
  assert.match(signalStatus({ state: "unverified" }), /Unverified/);
});

test("reject nonliteral Git path patterns and excessive settings before any IPC", () => {
  for (const text of ["../src", "./x", "/etc", "dir//child", "foo/../bar", "*.ts", "a\\b", ":(glob)x", "한".repeat(86)]) {
    assert.throws(() => signalRules("", "", false, text));
  }
  assert.throws(() => signalRules("a,".repeat(17), "", false, ""));
  assert.throws(() => signalRules("", "가".repeat(342), false, ""));
  assert.throws(() => signalRules("", "", true, Array.from({length:17}, (_, i) => String(i)).join("\n")));
});

test("two commits with the same issue key remain separate in the original order", () => {
  const rows = [commit(3, "A-1 a"), commit(2, "docs", "Guest"), commit(1, "A-1 b")];
  const copy = JSON.stringify(rows);
  const rules = signalRules("garden", "", true, "");
  const cues = new Map(rows.map(row => [row.sha, signalEvidence(row, rules)]));
  const fresh = new Set([rows[2].sha]);
  assert.deepEqual([...signalTargets("Author", rows, cues, fresh)], [0, 2]);
  assert.deepEqual([...signalTargets("No key", rows, cues, fresh)], [1]);
  assert.deepEqual([...signalTargets("New with cues", rows, cues, fresh)], [2]);
  assert.equal(copy, JSON.stringify(rows));
});

function controller() {
  const ids = new Map();
  function node() {
    return {
      set id(id) { ids.set(id, this); this.name = id; },
      get id() { return this.name; },
      value: "", children: [],
      append(...items) { this.children.push(...items); },
      prepend(...items) { this.children.unshift(...items); },
      replaceChildren(...items) { this.children = items; },
      before() {}, setAttribute() {}, addEventListener(kind, handler) { this[kind] = handler; },
      showModal() { this.open = true; },
      close() { if (this.open) { this.open = false; this.onclose?.(); } },
    };
  }
  const grid = node();
  ids.set("history", grid);
  const document = { createElement: node, body: node(), querySelector: node, getElementById: id => ids.get(id) ?? node(),
    querySelectorAll: () => [] };
  const pending = [], cancelled = [];
  const sg = {
    signals: (id, request) => new Promise(resolve => pending.push({ id, request, resolve })),
    cancelSignals: async id => { cancelled.push(id); },
  };
  const { LogSignals } = model.runInNewContext({ TextEncoder, document, window: { sg } });
  const history = { rows: [commit(1)], active: 0, selected: new Set([commit(1).sha]),
    repo: { id: 1, name: "Garden", identity: "a" }, scope: "HEAD", snapshot: "snapshot", offset: 0 };
  const reveal = [];
  const view = new LogSignals(history, { nativeSignals: true, checkpoints: "window",
    family: id => id === 3 ? 2 : 1, reveal: i => reveal.push(i) });
  view.refresh();
  return { element: id => ids.get("signals-" + id), pending, cancelled, view, history, reveal, grid };
}

const finish = () => new Promise(resolve => setImmediate(resolve));
const paths = rows => ({ kind: "paths", rows: rows.map(row => ({
  sha: row.sha, matches: ["src/one"], matched_count: 1, error: null,
})) });

test("delayed evidence cannot move across tabs, even with the same commit, alias and scope", async () => {
  const { view, history, element, pending, cancelled } = controller();
  assert.equal(pending.length, 0);
  element("open").onclick();
  element("paths").value = "src";
  element("apply").onclick();
  const first = pending.shift();
  assert.equal(first.request.kind, "paths");
  history.repo = { id: 2, name: "Garden", identity: "b" };
  history.rows = [commit(1)];
  view.refresh();
  const linked = pending.shift();
  assert.equal(linked.request.kind, "paths");
  assert.deepEqual(cancelled, [first.id]);
  first.resolve(paths(history.rows));
  await finish();
  assert.match(element("reason").textContent, /Checking paths/);
  history.repo = { id: 3, name: "Garden", identity: "c" };
  history.rows = [commit(1)];
  view.refresh();
  linked.resolve(paths(history.rows));
  await finish();
  assert.equal(element("bar").hidden, true);
  assert.equal(pending.length, 0);
  assert.deepEqual(cancelled, [first.id, linked.id]);
});

test("use each loaded page ticket once, preserving the selected row through a partial answer", async () => {
  const { view, history, element, pending, reveal } = controller();
  history.rows = Array.from({ length: 101 }, (_, i) => commit(i + 1));
  history.offset = 200;
  view.refresh();
  element("open").onclick();
  element("paths").value = "src";
  element("apply").onclick();
  assert.equal(pending.length, 1);
  const first = pending.shift();
  assert.equal(first.request.offset, 200);
  first.resolve(paths(history.rows.slice(0, 100)));
  await finish();
  const second = pending.shift();
  assert.equal(second.request.offset, 300);
  second.resolve({ kind: "paths", rows: [] });
  await finish();
  assert.match(element("reason").textContent, /1 unverified/);
  assert.equal(history.active, 0);
  assert.deepEqual([...history.selected], [commit(1).sha]);
  assert.deepEqual(reveal, []);
  element("kind").value = "Unverified paths";
  element("kind").onchange();
  element("next").onclick();
  assert.deepEqual(reveal, [100]);
});

test("navigation and compare never mark; approval requires current roots and an explicit checkbox", async () => {
  const { view, history, element, pending } = controller();
  element("open").onclick();
  element("compare").onclick();
  const comparison = pending.shift();
  assert.equal(comparison.request.kind, "compare");
  comparison.resolve({ kind: "review", state: "unset", review: "one", new_ids: [], previous: [],
    saved: null, roots: [{ name: "HEAD", object: commit(1).sha, tip: commit(1).sha }] });
  await finish();
  view.refresh();
  assert.equal(element("mark").disabled, true);
  element("mark").onclick();
  assert.equal(pending.length, 0);
  element("acknowledge").checked = true;
  element("acknowledge").onchange();
  element("mark").onclick();
  const mark = pending.shift();
  assert.equal(mark.request.kind, "mark");
  assert.equal(mark.request.review, "one");
  assert.equal(element("dismiss").disabled, true);
  mark.resolve({ kind: "review", state: "current", new_ids: [], previous: [], saved: 100, roots: [], review: null });
  await finish();
  element("dismiss").onclick();
  history.snapshot = "new";
  view.refresh();
  assert.equal(element("bar").hidden, true);
  assert.equal(pending.length, 0);
});

test("only a focused grid moves among matches, with no interception during composition", () => {
  const { grid, element, reveal, history, view } = controller();
  history.rows = [commit(1), commit(2), commit(3)];
  view.refresh();
  element("open").onclick();
  element("authors").value = "Garden";
  element("apply").onclick();
  const event = { target: grid, ctrlKey: false, metaKey: true, key: "]", preventDefault() {} };
  for (const bad of [{ isComposing: true }, { keyCode: 229 }, { target: {} }, { ctrlKey: true }, { altKey: true }]) {
    grid.keydown({ ...event, ...bad });
  }
  assert.deepEqual(reveal, []);
  grid.keydown(event);
  grid.keydown({ ...event, key: "[", ctrlKey: true, metaKey: false });
  assert.deepEqual(reveal, [1, 2]);
});

test("escaped path labels cannot draw a second record or hide a bidi override", () => {
  const row = commit(1);
  const result = signalEvidence(row, signalRules("", "", false, "src"), {
    sha: row.sha, error: null, matches: ["src/one\n\u202eitem"], matched_count: 1,
  });
  assert.ok(result.reasons[0].includes("\\n\\u202e"));
});
