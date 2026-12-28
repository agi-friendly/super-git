// Isolated renderer tests. ManagerPractice also checks the real worker
// response, profile, modal controls and Git fingerprints.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

function node(tag) {
  return {
    tag, children: [], dataset: {}, attrs: {}, classList: { toggle() {} },
    append(...items) { this.children.push(...items); },
    replaceChildren(...items) { this.children = items; },
    setAttribute(name, value) { this.attrs[name] = value; },
    showModal() { this.open = true; }, close() { this.open = false; }, focus() {},
  };
}

const source = ["changes", "preview"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { PreviewDialog, previewMatches } = new vm.Script(outputText + "\n({PreviewDialog, previewMatches})")
  .runInNewContext({ AbortController, document: { createElement: node, body: node("body") } });

function file(path, index, worktree) {
  return { path, index, worktree, conflict: false, original: null };
}
const message = "  <draft>\n" + "한글".normalize("NFD") + "\n";
const list = {
  name: "Map", branch: "main", head: "a".repeat(40), snapshot: "b".repeat(64),
  rows: [file("docs/guide", "A", " "), file("map", "M", "M"), file("docs/new", "?", "?")],
};
const request = { snapshot: list.snapshot, version: "staged", rows: [1] };
const valid = {
  ...request, head: list.head, branch: list.branch, message, author: "A", committer: "B",
  paths: ["map"], remaining_staged: ["docs/guide"], excluded: ["docs/new", "map"],
  patch: "staged", excluded_patch: "working", overwrites: [], blockers: [],
};

function create(read, data = list) {
  const pane = new PreviewDialog(read);
  pane.setList(data);
  pane.button.onclick();
  return pane;
}

function choose(pane, title, checked = true) {
  const box = [...pane.boxes.keys()].find(item => item.attrs["aria-label"].split(" · ")[0] === title);
  assert.ok(box && !box.disabled);
  box.checked = checked;
  box.onchange();
  return box;
}

test("no implicit selection or execution, exact sorted row indices and independent whole-file versions", async () => {
  const requests = [];
  const pane = create(async intent => {
    requests.push(JSON.parse(JSON.stringify(intent)));
    return valid;
  });
  pane.review.onclick();
  assert.equal(requests.length, 0);
  const mixed = choose(pane, "map");
  assert.ok([...pane.boxes.keys()][0].indeterminate);
  pane.review.onclick();
  pane.review.onclick();
  await pane.settled();
  assert.deepEqual(requests, [request]);
  assert.equal(pane.result.children.find(item => item.className === "preview-message").textContent, message);
  assert.equal(pane.result.children.find(item => item.className === "preview-patch").textContent, "staged");
  pane.working.onclick();
  assert.equal(pane.result.children.length, 0);
  assert.ok(pane.review.disabled);
  choose(pane, "docs/");
  choose(pane, "map");
  pane.review.onclick();
  await pane.settled();
  assert.deepEqual(requests[1], { snapshot: request.snapshot, rows: [1, 2], version: "working" });
  assert.equal(pane.result.children.length, 0, "cannot reuse a staged reply");
  pane.staged.onclick();
  assert.ok([...pane.boxes.keys()].some(item => item.checked && item.attrs["aria-label"] === mixed.attrs["aria-label"]));
  pane.close();
  pane.button.onclick();
  assert.ok([...pane.boxes.keys()].every(item => !item.checked));
});

test("replaced target, cancellation and changed selection discard stale responses", async () => {
  for (const action of [
    pane => pane.setList({ ...list, head: "c".repeat(40) }),
    pane => pane.stop.onclick(),
    pane => choose(pane, "docs/"),
    pane => pane.working.onclick(),
    pane => pane.close(),
  ]) {
    let resolve, signal;
    const pane = create((_, s) => {
      signal = s;
      return new Promise(done => { resolve = done; });
    });
    choose(pane, "map");
    pane.review.onclick();
    action(pane);
    assert.ok(signal.aborted);
    resolve(valid);
    await pane.settled();
    assert.equal(pane.result.children.length, 0);
  }
});

test("raw path mismatches, stale identity and incorrect inclusion or replacement evidence fail closed", () => {
  assert.ok(previewMatches(list, request, valid));
  for (const invalid of [
    { head: "b".repeat(40) }, { snapshot: "a".repeat(64) }, { branch: "other" },
    { rows: [0] }, { version: "working" }, { paths: ["docs/guide"] },
    { paths: ["map", "map"] }, { patch: "" }, { message: null },
    { remaining_staged: [] }, { excluded: ["map"] }, { overwrites: ["map"] },
  ]) assert.equal(previewMatches(list, request, { ...valid, ...invalid }), false);
  const working = { ...request, version: "working" };
  const proposed = { ...valid, ...working, overwrites: ["map"], author: null, committer: null,
    excluded: [], excluded_patch: "", message: null };
  assert.ok(previewMatches(list, working, proposed));
  assert.equal(previewMatches(list, working, { ...proposed, overwrites: [] }), false);
  assert.equal(previewMatches(list, working, { ...proposed, message }), false);
});

test("nested folders match exact Git names, including canonical Unicode collisions", () => {
  const nfc = "길";
  const nfd = nfc.normalize("NFD");
  const pane = create(null, { ...list, rows: [
    file(nfc + "/two/a", "A", " "), file(nfd + "/b", "M", " "), file(nfc + "/c", "M", " "),
  ] });
  choose(pane, nfc + "/");
  assert.deepEqual([...pane.picks.staged], [0, 2]);
  choose(pane, nfc + "/two/", false);
  assert.deepEqual([...pane.picks.staged], [2]);
  choose(pane, nfd + "/");
  assert.deepEqual([...pane.picks.staged], [2, 1]);
});

test("over-limit batches are never truncated, unresolved paths and missing HEAD block review", () => {
  const rows = Array.from({ length: 129 }, (_, i) => file("items/" + i, "A", " "));
  const pane = create(null, { ...list, rows });
  choose(pane, "items/");
  assert.ok(pane.review.disabled);
  assert.match(pane.status.textContent, /128/);
  choose(pane, "items/99", false);
  assert.ok(!pane.review.disabled);
  for (const invalid of [
    { rows: [rows[0], rows[0]] }, { rows: [{ ...rows[0], conflict: true }] },
    { rows: [{ ...rows[0], original: "before" }] },
    { head: null }, { branch: null },
  ]) assert.ok(create(null, { ...list, ...invalid }).review.disabled);
});

test("blocked draft is distinguished from a failed read and raw diagnostics stay private", async () => {
  let tries = 0;
  const pane = create(async () => {
    if (tries++ === 0) throw Error("private diagnostic");
    return { ...valid, message: null, blockers: ["No current message"] };
  });
  choose(pane, "map");
  pane.review.onclick();
  await pane.settled();
  assert.doesNotMatch(pane.status.textContent, /private/);
  assert.equal(pane.result.children.length, 0);
  pane.review.onclick();
  await pane.settled();
  assert.match(pane.status.textContent, /Blocked/);
  assert.ok(pane.result.children.some(item => item.className === "preview-blocked"));
});
