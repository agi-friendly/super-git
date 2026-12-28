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
    setAttribute() {} };
}
const source = fs.readFileSync(path.join(__dirname, "../src/blame.ts"), "utf8");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { blameMatches, blameRange, renderBlame } = new vm.Script(
  outputText + "\n({blameMatches, blameRange, renderBlame})"
).runInNewContext({ document: { createElement: node } });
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
