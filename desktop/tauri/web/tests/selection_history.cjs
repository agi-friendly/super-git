const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["blame", "selection_history"].map(name =>
  fs.readFileSync(path.join(__dirname, "../src/" + name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { selectionHistory, blameMatches, traceMatches } = new vm.Script(
  outputText + "\n({selectionHistory, blameMatches, traceMatches})"
).runInNewContext({});

const a = "a".repeat(40), b = "b".repeat(40), c = "c".repeat(40);
const similar = "a".repeat(39) + "1";
const label = "same name";
function edge(revision, parent = null, extra = {}) {
  return { revision, parent, parent_number: parent ? 1 : null, parent_count: parent ? 1 : 0,
    status: parent ? "M" : "A", subject: "Same title", label, previous_label: null, ...extra };
}

function blame(revisions, first = 1) {
  const selection = "f".repeat(revisions[0].length);
  const last = first + revisions.length - 1;
  const view = { selection, label, range: { first, last }, total_lines: last, notice: null,
    lines: revisions.map((revision, i) => ({ revision, line: first + i, origin_line: 100 + i,
      origin_label: label, author: "Someone", authored_at: 5, text: "repeated" })) };
  assert(blameMatches(view, selection, view.range));
  return view;
}

function trace(changes, boundary) {
  const view = { kind: "trace", label, changes, boundary, notice: "Bounded",
    range: { first: 4, last: 7 }, total_lines: 8 };
  assert(traceMatches(view, a, view.range, { label, total: 8 }));
  return view;
}

test("group by first selected line and preserve gaps, merge parents and native edge order", () => {
  const view = blame([a, b, a, a, c, b, b, b, a], 2);
  const edges = Object.freeze([edge(b), edge(similar), edge(a, b, { parent_count: 2 }),
    edge(c, b, { status: "R", previous_label: label, label: "renamed" }),
    edge(a, c, { parent_number: 2, parent_count: 2 })]);
  const { groups, matches } = selectionHistory(view, edges);
  assert.deepEqual(structuredClone(groups), [
    { revision: a, lines: "2, 4–5, 10", indices: [2, 4] },
    { revision: b, lines: "3, 7–9", indices: [0] },
    { revision: c, lines: "6", indices: [3] },
  ]);
  assert.deepEqual(structuredClone([...matches]), [[0, "3, 7–9"], [2, "2, 4–5, 10"], [3, "6"], [4, "2, 4–5, 10"]]);
});

test("partial history keeps unmatched origins and never falls back to a shared label or ID prefix", () => {
  const { groups, matches } = selectionHistory(blame([a, b]), [edge(similar), edge(b)]);
  assert.deepEqual(structuredClone(groups), [
    { revision: a, lines: "1", indices: [] },
    { revision: b, lines: "2", indices: [1] },
  ]);
  assert.equal(matches.size, 1);
  assert(!matches.has(0));
});

test("full SHA-256 IDs remain distinct and 2,000 repeated origins form one exact range", () => {
  const sha = "d".repeat(64);
  const { groups, matches } = selectionHistory(blame(Array(2000).fill(sha)),
    [edge("d".repeat(63) + "e"), edge(sha)]);
  assert.deepEqual(structuredClone(groups), [{ revision: sha, lines: "1–2000", indices: [1] }]);
  assert.deepEqual(structuredClone([...matches]), [[1, "1–2000"]]);
});

test("trace order survives gaps and requires the exact parent including the empty tree", () => {
  const view = trace([{ revision: a, parent: b }, { revision: b, parent: c },
    { revision: c, parent: null }], "root_commit");
  const edges = [edge(c, similar), edge(c), edge(a, similar), edge(similar, b),
    edge(a, b), edge(b)];
  const { groups, matches } = selectionHistory(view, edges);
  assert.deepEqual(structuredClone(groups), [
    { revision: a, lines: "", indices: [4] },
    { revision: b, lines: "", indices: [] },
    { revision: c, lines: "", indices: [1] },
  ]);
  assert.deepEqual(structuredClone([...matches]), [[1, ""], [4, ""]]);
});

test("an incomplete trace keeps its last verified edge without inferring an earlier one", () => {
  const view = trace([{ revision: a, parent: b }], "git_stopped_earlier");
  const { groups, matches } = selectionHistory(view, [edge(a, b), edge(b, c)]);
  assert.equal(groups.length, 1);
  assert(matches.has(0));
  assert(!matches.has(1));
});

test("no evidence leaves the comparison map empty even with file history available", () => {
  const unsupported = { ...blame([a]), range: null, lines: [], notice: "Unsupported" };
  for (const view of [unsupported, trace([], null)]) {
    const { groups, matches } = selectionHistory(view, [edge(a)]);
    assert.equal(groups.length, 0);
    assert.equal(matches.size, 0);
  }
});
