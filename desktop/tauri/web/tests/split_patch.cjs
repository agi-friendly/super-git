const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["unified_patch", "split_patch"]
  .map(name => fs.readFileSync(path.join(__dirname, "../src", name + ".ts"), "utf8"))
  .join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { parseUnifiedPatch: parse, splitPatch: split } = vm.runInNewContext(
  outputText + "\n({ parseUnifiedPatch, splitPatch })"
);

const header = "diff --git a/별빛 공원 b/별빛 공원\n--- a/별빛 공원\t\n+++ b/별빛 공원\t\n";
const note = "\\ No newline at end of file\n";
const binary = "diff --git a/image b/image\nBinary files a/image and b/image differ\n";
const rename = "diff --git a/a b/b\nsimilarity index 100%\nrename from a\nrename to b\n";

function project(text) {
  const patch = parse(text);
  assert.equal(patch.fallback, null);
  const lines = patch.lines;
  lines.forEach(Object.freeze);
  Object.freeze(lines);
  const rows = split(patch);
  assert.ok(rows && rows.length <= lines.length);
  assert.equal(lines.map(line => line.text).join(""), text);

  // Independently account for every index on each side, including shared
  // context and notes, regardless of the alignment between columns.
  const wide = [], before = [], after = [];
  lines.forEach((line, index) => {
    const source = line.kind === "note" ? lines[index - 1] : line;
    if (source.old !== null) before.push(index);
    if (source.next !== null) after.push(index);
    if (source.old === null && source.next === null) wide.push(index);
  });
  assert.deepEqual(Array.from(rows, row => row.wide).filter(i => i !== null), wide);
  assert.deepEqual(Array.from(rows, row => row.before).filter(i => i !== null), before);
  assert.deepEqual(Array.from(rows, row => row.after).filter(i => i !== null), after);
  const pairs = [];
  for (const row of rows) {
    if (row.wide === null) {
      assert.ok(row.before !== null || row.after !== null);
      pairs.push([row.before, row.after]);
    } else {
      assert.equal(row.before, null);
      assert.equal(row.after, null);
    }
  }
  return { lines, rows, pairs };
}

test("unequal runs realign at context and preserve hunk offsets, CRLF and header-like text", () => {
  const { lines, pairs } = project(header +
    "@@ -9,5 +9,6 @@ <title>\n keep\r\n--- a/name\n-@@\n+++ b/name\r\n \n-end\n+A\n+B\n+C\n" +
    "@@ -20 +21 @@\n-original\n+diff --git a/x b/x\n");
  assert.deepEqual(pairs, [
    [4, 4], [5, 7], [6, null], [8, 8], [9, 10], [null, 11], [null, 12], [14, 15],
  ]);
  assert.deepEqual(pairs.map(([l, r]) => [lines[l]?.old ?? null, lines[r]?.next ?? null]), [
    [9, 9], [10, 10], [11, null], [12, 11], [13, 12], [null, 13], [null, 14], [20, 21],
  ]);
  assert.equal(lines[7].text, "+++ b/name\r\n");
});

test("an addition never pairs backwards or across the next hunk or file", () => {
  const { rows, pairs } = project(header + "@@ -1,2 +1,2 @@\n+first\n-a\n+b\n-c\n" +
    "@@ -6,0 +7 @@\n+new\n" + header + "@@ -1 +0,0 @@\n-removed\n");
  assert.deepEqual(pairs, [[null, 4], [5, 6], [7, null], [null, 9], [14, null]]);
  assert.deepEqual(Array.from(rows, row => row.wide), [
    0, 1, 2, 3, null, null, null, 8, null, 10, 11, 12, 13, null,
  ]);
});

test("no-LF notes remain unnumbered and immediately below their own side", () => {
  const old = "-before\n" + note, next = "+after\n" + note;
  assert.deepEqual(project(header + "@@ -1 +1 @@\n" + old + next).pairs, [[4, 6], [5, 7]]);
  assert.deepEqual(project(header + "@@ -1 +1,2 @@\n" + old + "+extra\n" + next).pairs,
    [[4, 6], [5, null], [null, 7], [null, 8]]);
  assert.deepEqual(project(header + "@@ -1,2 +1 @@\n-extra\n" + old + next).pairs,
    [[4, 7], [null, 8], [5, null], [6, null]]);
  assert.deepEqual(project(header + "@@ -1,2 +1,2 @@\n-a\n+b\n common\n" + note).pairs,
    [[4, 5], [6, 6], [7, 7]]);
});

test("root and deleted file rows never align with each other or binary and rename metadata", () => {
  const created = "diff --git a/f b/f\nnew file mode 100644\n--- /dev/null\n+++ b/f\n@@ -0,0 +1 @@\n+x\n";
  const deleted = "diff --git a/g b/g\ndeleted file mode 100644\n--- a/g\n+++ /dev/null\n@@ -1 +0,0 @@\n-y\n";
  assert.deepEqual(project(created + binary + rename + deleted).pairs, [[null, 5], [17, null]]);
  for (const text of [binary, rename, binary + rename]) assert.equal(split(parse(text)), null);
});

test("an incomplete range, ambiguous note or unsupported section disables the whole split", () => {
  const valid = header + "@@ -1 +1 @@\n-old\n+new\n";
  for (const text of [valid.slice(0, -1), valid + note + note, valid + "truncated\n",
    valid + header + "@@ -1 +1,2 @@\n-A\n+B\n", valid + "diff --cc mixed\n",
    valid + header + "@@ -1 +1 @@\n" + note + "-A\n+B\n"]) {
    assert.equal(split(parse(text)), null);
  }
  const orphan = parse(valid);
  orphan.lines[4].kind = "note";
  assert.equal(split(orphan), null);
});

test("the numbered reader's row, width and patch budgets apply before alignment", () => {
  function additions(count, width = 0) {
    return header + "@@ -0,0 +1," + count + " @@\n" + ("+" + "x".repeat(width) + "\n").repeat(count);
  }
  assert.equal(project(additions(7996)).rows.length, 8000);
  assert.equal(project(additions(1, 16382)).pairs.length, 1);
  assert.equal(split(parse(additions(7997))), null);
  assert.equal(split(parse(additions(1, 16383))), null);
  assert.equal(split(parse(additions(64, 16382))), null);
});

test("Git's synthetic LF must not conceal a source file's trailing CR", () => {
  assert.equal(split(parse(header + "@@ -1,2 +1,2 @@\n-a\n+b\n common\r\n" + note)), null);
  for (const body of ["-last\r\n" + note + "+new\n", "-old\n+last\r\n" + note]) {
    const original = header + "@@ -1 +1 @@\n" + body;
    const parsed = parse(original);
    assert.equal(parsed.fallback, null);
    assert.equal(split(parsed), null);
    assert.equal(parsed.lines.map(line => line.text).join(""), original);
  }
});
