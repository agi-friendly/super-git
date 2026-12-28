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
    tag, children: [], dataset: {}, attrs: {}, value: "", classList: { add() {}, toggle() {} },
    addEventListener() {},
    querySelectorAll(selector) {
      assert.equal(selector, ".changes-file");
      return this.children.flatMap(item => item.className === "changes-file" ? item : item.querySelectorAll(selector));
    },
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
const { ChangesPane, changesMode, PreviewDialog, previewMatches } = new vm.Script(outputText +
  "\n({ChangesPane, changesMode, PreviewDialog, previewMatches})").runInNewContext({
    AbortController, Option: function() {}, window: { sg: {} },
    document: { createElement: node, createDocumentFragment: () => node("fragment"), body: node("body") },
  });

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
  const pane = new PreviewDialog({ mode: "sample", read });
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

// A real user's checkout can have the sample name. The pin can also be
// outside Open Tabs while another checkout with the same name is visible.
function changes(read, mode = "workspace") {
  const state = { revision: 8, target: 0, viewing: 1, tabs: [1],
    entries: [0, 1].map(id => ({ id, main: !id, name: "Map 1k", path: id + "/Map 1k" })) };
  return { state, pane: new ChangesPane(node("section"), read, () => {}, () => state, mode) };
}

const observed = { ...list, kind: "list", name: "Map 1k" };

function staged(request, data = observed) {
  return { ...request, head: data.head, branch: data.branch, message,
    patches: request.rows.map(row => "diff <script> " + data.rows[row].path) };
}

function contents(root) {
  return [root, ...root.children.flatMap(contents)];
}

test("working inspection needs an explicit primary Organizer capability and sample review stays separate", async () => {
  const info = { workspace: {}, practice: false, secondary: false, sample_changes: false, workspace_changes: true };
  assert.equal(changesMode(info), "workspace");
  for (const overrides of [{ workspace: null }, { secondary: true }, { practice: true },
    { sample_changes: true, workspace_changes: false }]) {
    assert.equal(changesMode({ ...info, ...overrides }), null);
  }
  const mode = changesMode({ ...info, practice: true, sample_changes: true, workspace_changes: false });
  assert.equal(mode, "sample");
  let reads = 0;
  const { pane, state } = changes(async () => { reads++; return observed; }, mode);
  assert.ok(pane.preview);
  state.target = 1;
  await pane.open();
  assert.ok(pane.root.hidden);
  state.target = 0;
  state.entries[0].name = "Another";
  await pane.open();
  assert.equal(reads, 0);
  state.entries[0].name = observed.name;
  await pane.open();
  assert.equal(reads, 1);
  assert.equal(pane.preview.button.disabled, false);
});

test("workspace inspection reads on demand, with no sample controls, and compares exact mixed-file sides", async () => {
  const requests = [];
  const { pane, state } = changes(async request => {
    requests.push({ ...request });
    return request.kind === "list" ? observed : { ...request, patch: request.side };
  });
  assert.equal(pane.preview.button.id, "show-staged-review");
  assert.equal(pane.preview.dialog.id, "staged-review-dialog");
  assert.equal(pane.preview.dialog.open, undefined);
  assert.equal(pane.pinned.id, 0);
  await pane.refresh();
  assert.equal(requests.length, 0);
  const before = JSON.stringify(state);
  await pane.open();
  assert.match(pane.target.textContent, /Work Target #0/);
  assert.match(pane.target.title, /0\/Map 1k/);
  pane.search.value = "map";
  pane.search.oninput();
  pane.layout.onclick();
  assert.deepEqual(requests, [{ kind: "list" }]);
  pane.files.querySelectorAll(".changes-file")[0].onclick();
  await pane.settled();
  assert.equal(pane.patch.textContent, "staged");
  pane.working.onclick();
  await pane.settled();
  assert.equal(pane.patch.textContent, "unstaged");
  assert.deepEqual(requests.slice(1), ["staged", "unstaged"].map(side =>
    ({ kind: "diff", snapshot: observed.snapshot, row: 1, side })));
  assert.equal(JSON.stringify(state), before);
});

test("replaced or renewed pins discard late lists and patches, even for identical checkout names", async () => {
  for (const phase of ["list", "diff"]) for (const update of [
    state => { state.target = 1; },
    state => { state.entries[0] = { ...state.entries[0] }; },
    state => { state.revision++; },
  ]) {
    let finish;
    const { pane, state } = changes(request => request.kind !== phase ? Promise.resolve(observed) :
      new Promise(resolve => { finish = () => resolve(phase === "list" ? observed : { ...request, patch: "stale" }); }));
    const opened = pane.open();
    if (phase === "diff") {
      await opened;
      pane.files.querySelectorAll(".changes-file")[0].onclick();
    }
    update(state);
    finish();
    await pane.settled();
    assert.ok(pane.root.hidden);
    assert.equal(pane.files.children.length, 0);
    assert.equal(pane.patch.textContent, "");
  }
});

test("a verified empty list differs from a failed or malformed status read", async () => {
  let reply = { ...observed, rows: [] };
  const { pane } = changes(async () => {
    if (!reply) throw Error("private diagnostic");
    return reply;
  });
  await pane.open();
  assert.match(pane.status.textContent, /No changes/);
  for (reply of [{ ...observed, name: "Other" }, { ...observed, rows: null }, null]) {
    await pane.refresh();
    assert.match(pane.status.textContent, /status unknown/);
    assert.doesNotMatch(pane.status.textContent, /private/);
    assert.equal(pane.target.textContent, "");
    assert.equal(pane.count.textContent, "");
  }
});

test("an empty staged-only result leaves Working unknown and invalidates the old review", async () => {
  const info = { workspace: {}, secondary: false, sample_changes: false, workspace_changes: false };
  for (const practice of [false, true]) {
    assert.equal(changesMode({ ...info, practice }), null);
  }
  let data = observed;
  const { pane } = changes(async () => data);
  await pane.open();
  assert.equal(pane.preview.button.disabled, false);
  // An empty HEAD-to-index delta says nothing about on-disk edits.
  data = { generation: "sha256:" + "a".repeat(64), staged: [], working: "unavailable",
    semantics: "HEAD-to-index objects; fixed rename similarity 50%; staged attributes; no Working status." };
  await pane.refresh();
  assert.match(pane.status.textContent, /Working status unknown/);
  assert.equal(pane.files.querySelectorAll(".changes-file").length, 0);
  assert.ok(pane.preview.button.disabled && pane.working.disabled && pane.staged.disabled);
});

test("a wrong side, row or snapshot and an empty patch cannot display as a verified comparison", async () => {
  let override;
  const { pane } = changes(async request => request.kind === "list" ? observed :
    { ...request, patch: "staged", ...override });
  await pane.open();
  pane.files.querySelectorAll(".changes-file").find(button => button.dataset.row === "1").onclick();
  await pane.settled();
  assert.equal(pane.patch.textContent, "staged");
  assert.equal(pane.working.disabled, false);
  for (override of [{ side: "staged" }, { row: 0 }, { snapshot: "c".repeat(64) }, { patch: "" }]) {
    pane.working.onclick();
    await pane.settled();
    assert.equal(pane.patch.textContent, "");
    assert.match(pane.status.textContent, /Cannot verify/);
  }
});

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

test("workspace review uses only staged indices from the pinned list and shows exact draft, patches and exclusions", async () => {
  const requests = [];
  const { pane, state } = changes(async query => {
    requests.push(JSON.parse(JSON.stringify(query)));
    return query.kind === "list" ? observed : staged(query);
  });
  const before = JSON.stringify(state);
  await pane.open();
  pane.search.value = "docs/new";
  pane.search.oninput();
  const review = pane.preview;
  review.button.onclick();
  assert.ok(review.dialog.open);
  const controls = contents(review.dialog);
  assert.ok(!controls.some(node => node.id?.startsWith("preview-") || node.tag === "input" && node.dataset.row === "2"));
  assert.ok(!controls.includes(review.working) && !controls.includes(review.staged));
  for (const value of ["#0", "0/Map 1k", observed.branch, observed.head]) assert.ok(review.target.textContent.includes(value));
  assert.ok(review.review.disabled);
  choose(review, "map");
  review.review.onclick();
  await pane.settled();
  assert.deepEqual(requests, [{ kind: "list" }, { kind: "staged", snapshot: list.snapshot, rows: [1] }]);
  function texts(group) {
    const section = review.result.children.find(item => item.className === "preview-" + group);
    return section.children.slice(1).map(child => child.textContent);
  }
  assert.deepEqual(texts("included"), ["map"]);
  assert.deepEqual(texts("kept"), ["docs/guide"]);
  assert.deepEqual(texts("excluded"), ["map"]);
  assert.deepEqual(texts("untracked"), ["docs/new"]);
  assert.equal(review.result.children.find(item => item.className === "preview-message").textContent, message);
  choose(review, "docs/");
  assert.equal(review.result.children.length, 0);
  review.review.onclick();
  await pane.settled();
  assert.deepEqual(requests[2], { kind: "staged", snapshot: list.snapshot, rows: [0, 1] });
  assert.deepEqual(review.result.children.filter(item => item.className === "preview-patch").map(item => item.textContent),
    ["diff <script> docs/guide", "diff <script> map"]);
  assert.ok(!contents(review.dialog).some(node => "innerHTML" in node));
  review.close();
  review.button.onclick();
  assert.ok(review.review.disabled && !review.result.children.length);
  assert.equal(JSON.stringify(state), before);
});

test("workspace review refuses a mismatched snapshot, branch, HEAD, order or incomplete patch list", async () => {
  let override;
  const { pane } = changes(async query => {
    if (query.kind === "list") return observed;
    if (!override) throw Error("private diagnostic");
    return { ...staged(query), ...override };
  });
  await pane.open();
  const review = pane.preview;
  review.button.onclick();
  choose(review, "All staged files");
  for (override of [null, { kind: "diff" }, { snapshot: "c".repeat(64) }, { branch: "other" },
    { head: "f".repeat(40) }, { rows: [1, 0] }, { rows: [0] }, { patches: ["missing"] },
    { patches: ["one", ""] }, { message: undefined }]) {
    review.review.onclick();
    await pane.settled();
    assert.equal(review.result.children.length, 0);
    assert.match(review.status.textContent, /Cannot verify staged/);
    assert.doesNotMatch(review.status.textContent, /private/);
  }
});

test("cancellation, close, reselection, changed target and renewed grants drop late workspace patches", async () => {
  for (const action of [
    review => review.stop.onclick(),
    review => review.close(),
    review => choose(review, "docs/"),
    (_, state) => { state.target = 1; },
    (_, state) => { state.entries[0] = { ...state.entries[0] }; },
    (_, state) => { state.revision++; },
  ]) {
    let finish, pending;
    const { pane, state } = changes((query, signal) => {
      if (query.kind === "list") return Promise.resolve(observed);
      pending = signal;
      return new Promise(resolve => { finish = () => resolve(staged(query)); });
    });
    await pane.open();
    const review = pane.preview;
    const pin = pane.pinned;
    review.button.onclick();
    choose(review, "map");
    review.review.onclick();
    action(review, state);
    finish();
    await pane.settled();
    assert.ok(pending.aborted);
    assert.equal(review.result.children.length, 0);
    if (state.revision !== 8 || pane.pinned !== pin) assert.ok(!review.dialog.open && pane.root.hidden);
  }
});

test("workspace cap never truncates a folder, and no staged rows or ambiguous status cannot start a review", async () => {
  const rows = Array.from({ length: 9 }, (_, i) => file("items/" + i, "A", " "));
  let data = { ...observed, rows };
  const requests = [];
  const { pane } = changes(async query => {
    if (query.kind === "list") return data;
    requests.push(query);
    return staged(query, data);
  });
  await pane.open();
  const review = pane.preview;
  review.button.onclick();
  choose(review, "items/");
  assert.ok(review.review.disabled);
  assert.match(review.status.textContent, /8 files/);
  review.review.onclick();
  assert.equal(requests.length, 0);
  choose(review, "items/1", false);
  review.review.onclick();
  await pane.settled();
  assert.deepEqual([...requests[0].rows], [0, 2, 3, 4, 5, 6, 7, 8]);
  for (const invalid of [[rows[0], rows[0]], [rows[0], { ...rows[1], conflict: true }]]) {
    data = { ...observed, rows: invalid };
    await pane.refresh();
    review.button.onclick();
    assert.ok(review.review.disabled && !review.boxes.size);
  }
  for (const empty of [[], [file("working", " ", "M"), file("new", "?", "?")]]) {
    data = { ...observed, rows: empty };
    await pane.refresh();
    assert.ok(review.button.disabled && !review.dialog.open);
  }
  assert.equal(requests.length, 1);
});

test("a detached or unborn pin and absent draft are observations, not an approval", async () => {
  for (const status of [{ branch: null }, { head: null }]) {
    const data = { ...observed, ...status, rows: [{ ...file("한글", "R", " "), original: "before" }] };
    const { pane } = changes(async query => query.kind === "list" ? data : { ...staged(query, data), message: null });
    await pane.open();
    const review = pane.preview;
    review.button.onclick();
    choose(review, "before → 한글");
    review.review.onclick();
    await pane.settled();
    assert.equal(review.result.children.find(item => item.className === "preview-message").textContent, "No saved draft.");
    assert.ok(review.target.textContent.includes(data.head ? "Detached HEAD" : "Unborn"));
    assert.ok(review.result.children.some(item => item.textContent.includes(data.head ? "HEAD → Index" : "Empty tree → Index")));
    assert.ok(!contents(review.dialog).some(item => /Preview Commit|Preview Staging|Selected for commit/.test(item.textContent)));
  }
});

test("a pending single diff cannot be superseded by clicking Review Staged", async () => {
  for (const cancel of [true, false]) {
    let finish;
    const { pane } = changes(request => request.kind === "list" ? Promise.resolve(observed) :
      new Promise(resolve => { finish = () => resolve({ ...request, patch: "checked" }); }));
    await pane.open();
    pane.files.querySelectorAll(".changes-file")[0].onclick();
    assert.equal(pane.preview.button.disabled, true);
    pane.preview.button.onclick();
    assert.ok(!pane.preview.dialog.open);
    if (cancel) pane.cancel.onclick();
    finish();
    await pane.settled();
    assert.equal(pane.preview.button.disabled, false);
    assert.equal(pane.patch.textContent, cancel ? "" : "checked");
    assert.doesNotMatch(pane.status.textContent, /Cannot verify/);
  }
});
