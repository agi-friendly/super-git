const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = fs.readFileSync(path.join(__dirname, "../src/unified_patch.ts"), "utf8");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const parse = vm.runInNewContext(outputText + "\nparseUnifiedPatch");

const file = "diff --git a/별빛 정원 b/별빛 정원\n";
const index = "index 12a3456..ab4ef67 100644\n";
const header = file + index + "--- a/별빛 정원\t\n+++ b/별빛 정원\t\n";
const simple = header + "@@ -1 +1 @@\n-before\n+after\n";
const note = "\\ No newline at end of file\n";

function structured(text) {
  const result = parse(text);
  assert.equal(result.fallback, null);
  assert.equal(result.lines.map(line => line.text).join(""), text);
  return result;
}

function raw(text) {
  const result = parse(text);
  assert.ok(result.fallback);
  assert.equal(result.lines.length, 0);
  assert.equal(result.hunks.length, 0);
  assert.equal(result.files.length, 0);
}

function numbers(lines) {
  return Array.from(lines, line => [line.kind, line.old, line.next]);
}

test("number only the old and new source rows, preserving CRLF and header-like content", () => {
  const result = structured(header + "@@ -9,4 +9,4 @@ hello <script>\n" +
    " original\r\n--- a/lookalike\n+++ b/lookalike\r\n \n-@@ -6 +6 @@\n+diff --git a/f b/f\n");
  assert.deepEqual([...result.files], [0]);
  assert.deepEqual([...result.hunks], [4]);
  assert.deepEqual(numbers(result.lines), [
    ["file", null, null], ["meta", null, null], ["meta", null, null], ["meta", null, null],
    ["hunk", null, null], ["context", 9, 9], ["remove", 10, null], ["add", null, 10],
    ["context", 11, 11], ["remove", 12, null], ["add", null, 12],
  ]);
  structured(simple.replaceAll("\n", "\r\n"));
});

test("omitted counts, zero-context insert/delete boundaries and offsets reset per file", () => {
  const result = structured(header +
    "@@ -0,0 +1 @@\n+a\n@@ -0,0 +2 @@\n+b\n@@ -3,2 +4,0 @@\n-c\n-d\n" + simple);
  assert.deepEqual([...result.files], [0, 11]);
  assert.deepEqual([...result.hunks], [4, 6, 8, 15]);
  assert.deepEqual(numbers(result.lines.slice(4, 11)), [
    ["hunk", null, null], ["add", null, 1], ["hunk", null, null], ["add", null, 2],
    ["hunk", null, null], ["remove", 3, null], ["remove", 4, null],
  ]);
  assert.deepEqual(numbers(result.lines.slice(-2)), [["remove", 1, null], ["add", null, 1]]);
});

test("note belongs to the preceding side and never consumes a source line", () => {
  const result = structured(header + "@@ -1 +1,2 @@\n-A\n" + note + "+B\n+C\n" + note);
  assert.deepEqual(numbers(result.lines.slice(-5)), [
    ["remove", 1, null], ["note", null, null], ["add", null, 1],
    ["add", null, 2], ["note", null, null],
  ]);
  structured(header + "@@ -1,2 +1,2 @@\n-A\n+B\n shared\n" + note);
  raw(header + "@@ -1,2 +1 @@\n-A\n" + note + "-B\n+C\n");
  raw(simple + note + note);
  raw(simple + note + "@@ -5 +5 @@\n-c\n+d\n");
});

test("new and deleted files, quoted paths, and rename with edits stay distinct", () => {
  const create = file + "new file mode 100644\nindex 0000000..123abcd\n" +
    "--- /dev/null\n+++ b/별빛 정원\t\n@@ -0,0 +1 @@\n+new\n";
  const remove = file + "deleted file mode 100644\nindex 123abcd..0000000\n" +
    "--- a/별빛 정원\t\n+++ /dev/null\n@@ -1 +0,0 @@\n-old\n";
  const rename = 'diff --git "a/path\\t1" b/path2\nsimilarity index 66%\n' +
    'rename from "path\\t1"\nrename to path2\n' + index +
    '--- "a/path\\t1"\n+++ b/path2\n@@ -1,3 +1,3 @@\n keep\n-a\n+b\n keep\n';
  const result = structured(create + remove + rename);
  assert.equal(result.files.length, 3);
  assert.equal(result.hunks.length, 3);
  raw(create.replace("-0,0 +1", "-1 +1").replace("+new\n", "-old\n+new\n"));
  raw(remove.replace("-1 +0,0", "-1 +1").replace("-old\n", "-old\n+new\n"));
  raw(create.replace("--- /dev/null", "--- a/old"));
  raw(remove.replace("+++ /dev/null", "+++ b/new"));
});

test("binary notices, mode changes, empty files and exact renames have no source numbers", () => {
  const result = structured(file + index + "Binary files a/별빛 정원 and b/별빛 정원 differ\n" +
    file + "old mode 100644\nnew mode 100755\n" +
    file + "new file mode 100644\nindex 0000000..e69de29\n" +
    "diff --git a/a b/b\nsimilarity index 100%\nrename from a\nrename to b\n");
  assert.equal(result.files.length, 4);
  assert.equal(result.hunks.length, 0);
  assert.ok(result.lines.every(line => line.old === null && line.next === null));
});

test("truncated or unsupported sections disable numbering for the entire patch", () => {
  for (const incomplete of [
    file, file + index, file + "old mode 100644\n", file + "rename from a\n",
    file + "similarity index 80%\nrename from a\nrename to b\n", file + "unsupported\n",
    header, simple.slice(0, -1), simple + "truncated here\n", simple + "+extra\n",
    simple + "diff --combined something\n", file + index + "GIT binary patch\nliteral 8\n",
    header + "@@@ -1 -1 +1 @@@\n--a\n++b\n",
  ]) raw(simple + incomplete);
  for (const text of ["", "Untracked file • raw working copy\n+body\n", "diff --cc f\n",
    "From: sender\n\n" + simple, simple + "\0", simple.replace("after", "a\rb"),
    simple.replace("after", "a\u2028b")]) raw(text);
});

test("inconsistent counts, invalid coordinates and omitted ranges are never guessed", () => {
  for (const hunk of [
    "@@ -1,2 +1 @@\n-a\n+b\n", "@@ -0 +1 @@\n-a\n+b\n", "@@ -1 +0 @@\n-a\n+b\n",
    "@@ -1,0 +1,0 @@\n", "@@ -1 +1 @@\n same\n", "@@ -1 +1 @@\nno prefix\n",
    "@@ -1 +1 @@\n-a\n" + note, "@@ -1 +2 @@\n-a\n+b\n",
    "@@ -9999999999999 +9999999999999 @@\n-a\n+b\n",
    "@@ -2147483648 +2147483648 @@\n-a\n+b\n",
  ]) raw(header + hunk);
  raw(simple + "@@ -1 +1 @@\n-a\n+b\n");
  raw(simple + "@@ -7 +8 @@\n-a\n+b\n");
});

test("row, line-width and total character budgets bound display work", () => {
  function rows(n, width) {
    return header + "@@ -0,0 +1," + n + " @@\n" + ("+" + "x".repeat(width) + "\n").repeat(n);
  }
  structured(rows(7995, 0));
  raw(rows(7996, 0));
  structured(rows(1, 16382));
  raw(rows(1, 16383));
  raw(rows(64, 16382));
});
