const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["unified_patch", "revision", "patch_counts"].map(file =>
  readFileSync(join(__dirname, "../src", file + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const counts = vm.runInNewContext(outputText + "\ndisplayedPatchCounts");
const old = "a".repeat(40), next = "b".repeat(40), missing = "0".repeat(40);
const note = "\\ No newline at end of file\n";
const header = path => "diff --git a/" + path + " b/" + path + "\n";
const index = "index " + old + ".." + next + " 100644\n";
const markers = path => "--- a/" + path + "\n+++ b/" + path + "\n";
const modified = path => header(path) + index + markers(path) + "@@ -1 +1 @@\n-old\n+new\n";
const added = path => header(path) + "new file mode 100755\nindex " + missing + ".." + next +
  "\n--- /dev/null\n+++ b/" + path + "\n@@ -0,0 +1,2 @@\n+one\n+two\n";
const removed = path => header(path) + "deleted file mode 100644\nindex " + old + ".." + missing +
  "\n--- a/" + path + "\n+++ /dev/null\n@@ -1 +0,0 @@\n-one\n";
const unknown = [null, null];

function read(patch, ...rows) {
  const files = rows.map(([status, path]) => Object.freeze({status, path}));
  const details = Object.freeze({patch, files: Object.freeze(files)});
  return Array.from(counts(details), row => [row.added, row.removed]);
}

test("sum exact changed lines across files, preserving zeroes and ignoring context and EOF notes", () => {
  const path = "별빛 정원/map.txt";
  const body = "@@ -1,2 +1,3 @@\n common\r\n--- a/fake\r\n+++ b/fake\n+diff --git a/x b/x\n" +
    "@@ -8 +9 @@\n-older\n" + note + "+newer\n" + note;
  const patch = header(path) + index + "--- a/" + path + "\t\n+++ b/" + path + "\t\n" + body +
    added("B/map.txt") + removed("C/<script>") + modified("empty");
  assert.deepEqual(read(patch, ["M", path], ["A", "B/map.txt"], ["D", "C/<script>"], ["M", "empty"]),
    [[3, 2], [2, 0], [0, 1], [1, 1]]);
  assert.deepEqual(read(""), []);
});

test("bounded text changes with 64-character IDs, mode changes and CRLF are countable", () => {
  const patch = modified("map").replace(old, "1".repeat(64)).replace(next, "2".repeat(64));
  assert.deepEqual(read(patch.replaceAll("\n", "\r\n"), ["M", "map"]), [[1, 1]]);
  const modes = "old mode 100644\nnew mode 100755\nindex " + old + ".." + next + "\n";
  assert.deepEqual(read(modified("map").replace(index, modes), ["M", "map"]), [[1, 1]]);
  assert.deepEqual(read(modified("map").replace("+new\n", "+new\r\n" + note), ["M", "map"]), [unknown]);
});

test("type changes consume two sections without shifting unrelated rows", () => {
  const patch = removed("link") + added("link").replace("100755", "120000") + modified("normal");
  assert.deepEqual(read(patch, ["T", "link"], ["M", "normal"]), [unknown, [1, 1]]);
  assert.deepEqual(read(patch, ["M", "link"], ["M", "normal"]), [unknown, unknown]);
  assert.deepEqual(read(modified("link"), ["T", "link"]), [unknown]);
});

test("never borrow a neighbor's header or infer paths from quoted or normalized names", () => {
  for (const patch of [
    modified("map").replace("a/map b/map", "a/map b/other"),
    modified("map").replace("--- a/map", "--- a/x"),
    modified("map").replace("+++ b/map", "+++ b/map2"),
    modified("map").replace("a/map b/map", '"a/map" "b/map"'),
    modified("map") + added("other"),
  ]) assert.deepEqual(read(patch, ["M", "map"]), [unknown]);
  assert.deepEqual(read(modified("가"), ["M", "가"]), [unknown]);
  for (const path of ['a"b', 'a\\b', "a\tb", "/absolute"]) {
    assert.deepEqual(read(modified(path), ["M", path]), [unknown]);
  }
  assert.deepEqual(read(modified("m") + modified("m"), ["M", "m"], ["M", "m"]), [unknown, unknown]);
  assert.deepEqual(read(modified("m") + modified("z"), ["M", "z"], ["M", "m"]), [unknown, unknown]);
});

test("special files and metadata-only changes stay unknown, even next to countable changes", () => {
  const patch = header("binary") + index + "Binary files a/binary and b/binary differ\n" +
    modified("module").replace("100644", "160000") +
    added("link").replace("100755", "120000") +
    header("mode") + "old mode 100644\nnew mode 100755\n" +
    header("empty") + "new file mode 100644\nindex " + missing + ".." + next + "\n" +
    added("regular");
  assert.deepEqual(read(patch, ["M", "binary"], ["M", "module"], ["A", "link"], ["M", "mode"],
    ["A", "empty"], ["A", "regular"]), [unknown, unknown, unknown, unknown, unknown, [2, 0]]);
  assert.deepEqual(read(header("old") + "similarity index 100%\nrename from old\nrename to new\n",
    ["R100", "old"]), [unknown]);
});

test("missing, malformed or contradictory mode, status or complete object ID is unknown", () => {
  const good = modified("map");
  for (const patch of [
    good.replace(index, ""), good.replace(" 100644", ""),
    good.replace("100644", "100664"), good.replace(old, missing), good.replace(next, old),
    good.replace(old, "a".repeat(7)), good.replace(old, "a".repeat(64)),
    good.replace(old, "a".repeat(41)), good.replace(next, missing),
  ]) assert.deepEqual(read(patch, ["M", "map"]), [unknown]);
  for (const status of ["A", "D", "?", "M100"]) assert.deepEqual(read(good, [status, "map"]), [unknown]);
  assert.deepEqual(read(removed("gone").replace(missing, next), ["D", "gone"]), [unknown]);
  assert.deepEqual(read(added("new").replace(missing, old), ["A", "new"]), [unknown]);
});

test("truncated, malformed or oversized patch does not publish a partial count", () => {
  const good = modified("map");
  for (const broken of [
    good.slice(0, -1), good.replace("@@ -1 +1", "@@ -1 +1,2"),
    good.replace("+new", "+" + "x".repeat(16384)),
    good.replace("+new", "+" + "x".repeat(1024 * 1024)),
    good.replace("@@ -1 +1 @@\n-old\n+new\n", "@@ -0,0 +1,8000 @@\n" + "+x\n".repeat(8000)),
    "diff --cc map\n", "",
  ]) assert.deepEqual(read(added("first") + broken, ["A", "first"], ["M", "map"]), [unknown, unknown]);
});
