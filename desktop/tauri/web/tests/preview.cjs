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

const source = ["ime", "changes", "preview", "writer"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { ChangesPane, changesMode, PreviewDialog, previewMatches } = new vm.Script(outputText +
  "\n({ChangesPane, changesMode, PreviewDialog, previewMatches})").runInNewContext({
    AbortController, Option: function() {}, window: { sg: {} },
    // Patch parser and hunk navigation have their own tests. Keep the raw
    // element and byte labels visible for these review lifecycle checks.
    readPatch(pre, raw, {remaining}) {
      assert.ok(remaining.rows > 0);
      pre.textContent = raw;
      return {root:pre};
    },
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
function changes(read, mode = "workspace", checkCommit = false, writer) {
  const state = { revision: 8, target: 0, viewing: 1, tabs: [1],
    entries: [0, 1].map(id => ({ id, main: !id, name: "Map 1k", path: id + "/Map 1k" })) };
  return { state, pane: new ChangesPane(node("section"), read, () => {}, () => state, mode, writer, checkCommit) };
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

const candidate = {
  kind: "candidate", snapshot: observed.snapshot, row: 1, head: observed.head, branch: observed.branch, message,
  assessment: { state: "limited", reason: "boundary",
    blob: "7".repeat(40), patch: "-base\n+<staged>\n", remaining: ["docs/guide"],
    excluded: ["docs/new", "map"], excluded_patch: "-<staged>\n+working\n" },
};

async function openCheck(read, data = observed) {
  const { pane, state } = changes((query, signal) =>
    query.kind === "list" ? Promise.resolve(data) : read(query, signal), "workspace", true);
  await pane.open();
  const review = pane.preview;
  review.button.onclick();
  return { pane, state, review };
}

test("a content check requires its own workspace grant and an explicit single staged pick", async () => {
  for (const [mode, enabled, writer] of [
    ["workspace", false], ["sample", true], ["sealed", true], ["workspace", true, () => assert.fail()],
  ]) {
    const { pane } = changes(async () => observed, mode, enabled, writer);
    assert.equal(pane.preview?.check, undefined);
    assert.ok(!pane.preview || !contents(pane.preview.dialog).some(node => node.id === "staged-review-check"));
  }
  const requests = [];
  const { pane, state, review } = await openCheck(async request => {
    requests.push({ ...request });
    return request.kind === "staged" ? staged(request) : candidate;
  });
  const before = JSON.stringify(state);
  assert.equal(review.check.id, "staged-review-check");
  const note = contents(review.dialog).find(node => node.id === review.check.attrs["aria-describedby"]);
  assert.match(note.textContent, /one modified text file.*saved draft.*pinned Work Target.*No identity lookup, approval, Git writes or network/);
  assert.ok(review.check.disabled);
  review.check.onclick();
  choose(review, "All staged files");
  assert.ok(review.check.disabled && !review.review.disabled);
  review.check.onclick();
  choose(review, "docs/guide", false);
  assert.ok(!review.check.disabled && !review.review.disabled);
  assert.deepEqual(requests, []);
  review.check.onclick();
  review.review.onclick();
  review.check.onclick();
  assert.ok(review.check.disabled && review.review.disabled);
  await pane.settled();
  assert.deepEqual(requests, [{ kind: "candidate", snapshot: list.snapshot, row: 1 }]);
  assert.ok(!review.check.disabled && !review.review.disabled);
  assert.match(review.target.textContent, /Work Target #0.*main/);
  assert.match(review.status.textContent, /Limited.*Execution locked/);
  const field = name => review.result.children.find(node => node.className === "preview-" + name);
  assert.equal(field("parent").textContent, observed.head);
  assert.equal(field("blob").textContent, candidate.assessment.blob);
  assert.equal(field("message").textContent, message);
  assert.match(field("blocked").textContent, /Git identity, commit policy and the entire checkout are outside this check/);
  assert.equal(field("author").textContent, "Author · Unverified");
  assert.equal(field("committer").textContent, "Committer · Unverified");
  assert.equal(field("patch").textContent, candidate.assessment.patch);
  assert.equal(field("excluded-patch").textContent, candidate.assessment.excluded_patch);
  for (const [name, path] of [["included", "map"], ["excluded", "map"], ["kept", "docs/guide"], ["untracked", "docs/new"]]) {
    assert.deepEqual(field(name).children.slice(1).map(node => node.textContent), [path]);
  }
  assert.ok(!contents(review.result).some(node => ["input", "button", "textarea"].includes(node.tag) || "innerHTML" in node));
  review.review.onclick();
  await pane.settled();
  assert.deepEqual([...requests[1].rows], [1]);
  assert.equal(requests[1].kind, "staged");
  assert.equal(field("author"), undefined);
  assert.equal(JSON.stringify(state), before);
});

test("only a limited content check explains additional reads without requesting access", async () => {
  const requests = [];
  const { pane, review } = await openCheck(async request => {
    requests.push(request.kind);
    return request.kind === "staged" ? staged(request) : candidate;
  });
  const disclosure = () => contents(review.dialog).find(node => node.tag === "details");
  choose(review, "map");
  assert.equal(disclosure(), undefined);
  review.check.onclick();
  await pane.settled();
  const scope = disclosure();
  assert.equal(scope.children[0].tag, "summary");
  assert.equal(scope.children[0].textContent, "What remains unverified?");
  assert.ok(!scope.open);
  scope.open = true;
  const text = contents(scope).map(node => node.textContent).join(" ");
  assert.match(text, /separate permission.*grants no access/);
  assert.match(text, /author and committer names and email addresses.*settings supply them/);
  assert.match(text, /Commit policy and signing settings/);
  assert.match(text, /hook paths.*commit hook presence.*non-executable.*No hook contents or execution/);
  assert.match(text, /Other tracked files, only for a broader review/);
  assert.ok(!contents(scope).some(node => node.onclick || node.ontoggle || "innerHTML" in node));
  assert.deepEqual(requests, ["candidate"]);
  review.review.onclick();
  await pane.settled();
  assert.deepEqual(requests, ["candidate", "staged"]);
  assert.equal(disclosure(), undefined);
});

test("limited evidence never claims identity or shows a different row's working patch", async () => {
  let reply = { ...candidate, row: 0, assessment: {
    ...candidate.assessment, remaining: ["map"], excluded_patch: "",
  } };
  const addition = await openCheck(async () => reply);
  choose(addition.review, "docs/guide");
  addition.review.check.onclick();
  await addition.pane.settled();
  assert.equal(addition.review.result.children.length, 0);
  assert.match(addition.review.status.textContent, /Unknown/);
  const modified = { ...observed, rows: [file("docs/guide", "M", " "), ...observed.rows.slice(1)] };
  const { pane, review } = await openCheck(async () => reply, modified);
  choose(review, "docs/guide");
  review.check.onclick();
  await pane.settled();
  const nodes = contents(review.result);
  assert.match(review.status.textContent, /Limited.*Execution locked/);
  assert.ok(!nodes.some(item => item.className === "preview-excluded-patch"));
  assert.ok(nodes.some(item => item.textContent === candidate.assessment.blob));
  for (const invalid of [{ reason: "private" }, { reason: "draft" }, { excluded_patch: "+other-file-edit" }]) {
    reply = { ...reply, assessment: { ...reply.assessment, reason: "boundary", ...invalid } };
    review.check.onclick();
    await pane.settled();
    assert.equal(review.result.children.length, 0);
    assert.match(review.status.textContent, /Unknown/);
    assert.doesNotMatch(review.status.textContent, /private|other-file/);
  }
});

test("blocked and unknown checks use only fixed explanations and never leak worker diagnostics", async () => {
  let reply = candidate;
  const { pane, review } = await openCheck(async () => {
    if (!reply) throw Error("private diagnostic");
    return reply;
  });
  choose(review, "map");
  review.check.onclick();
  await pane.settled();
  assert.ok(review.result.children.length);
  for (const state of ["blocked", "unknown"]) {
    for (const reason of ["draft", "target", "layout", "files", "evidence", "boundary"]) {
      reply = { ...candidate, message: null, assessment: { state, reason } };
      review.check.onclick();
      await pane.settled();
      assert.match(review.status.textContent, state === "blocked" ? /Blocked/ : /Unknown/);
      assert.match(review.status.textContent, /Execution locked/);
      assert.doesNotMatch(review.status.textContent, /Cannot verify commit contents/);
      assert.equal(review.result.children.length, 0);
    }
  }
  for (reply of [null, { ...candidate, assessment: { state: "blocked", reason: "draft" } },
    ...["private diagnostic", "toString", "__proto__", 4].map(reason =>
      ({ ...candidate, message: null, assessment: { state: "unknown", reason } }))]) {
    review.check.onclick();
    await pane.settled();
    assert.match(review.status.textContent, /Unknown.*Cannot verify commit contents/);
    assert.doesNotMatch(review.status.textContent, /private|toString|__proto__/);
    assert.equal(review.result.children.length, 0);
  }
});

test("wrong origin, SHA, empty draft, unexpected identity or mismatched coverage withhold all details", async () => {
  let reply;
  const { pane, review } = await openCheck(async () => reply);
  choose(review, "map");
  for (const invalid of [
    { snapshot: "7".repeat(64) }, { head: "a".repeat(64) }, { branch: "other" }, { row: 0 },
    { kind: "staged" }, { message: null }, { message: " \n " }, { assessment: null },
    ...[{ state: "ready" }, { state: "observed" }, { author: "private" }, { committer: "private" },
      { blob: "abc" }, { blob: "7".repeat(64) }, { blob: "0".repeat(40) },
      { patch: "" }, { remaining: ["map"] }, { excluded: ["docs/new"] }, { excluded: ["map", "map"] },
      { excluded_patch: "" }].map(fields => ({ assessment: { ...candidate.assessment, ...fields } })),
  ]) {
    reply = { ...candidate, ...invalid };
    review.check.onclick();
    await pane.settled();
    assert.equal(review.result.children.length, 0);
    assert.match(review.status.textContent, /Unknown.*Execution locked/);
  }
});

test("late content checks lose publication after cancellation, filter, reselection or changed pin", async () => {
  for (const invalidate of [
    ({ review }) => review.stop.onclick(),
    ({ review }) => review.close(),
    ({ review }) => choose(review, "docs/guide"),
    ({ pane }) => pane.search.oninput(),
    ({ pane }) => pane.filter.onchange(),
    ({ pane }) => pane.refresh(),
    ({ state }) => { state.target = 1; },
    ({ state }) => { state.entries[0] = { ...state.entries[0] }; },
    ({ state }) => { state.revision++; },
  ]) {
    let finish, pending;
    const view = await openCheck((_, signal) => {
      pending = signal;
      return new Promise(resolve => { finish = () => resolve(candidate); });
    });
    choose(view.review, "map");
    view.review.check.onclick();
    invalidate(view);
    finish();
    await view.pane.settled();
    assert.ok(pending.aborted);
    assert.equal(view.review.result.children.length, 0);
  }
});

test("a late candidate cannot overwrite a new staged comparison after cancel and retry", async () => {
  let finish;
  const { pane, review } = await openCheck(request => request.kind === "candidate"
    ? new Promise(resolve => { finish = () => resolve(candidate); })
    : Promise.resolve(staged(request)));
  choose(review, "map");
  review.check.onclick();
  review.stop.onclick();
  review.review.onclick();
  finish();
  await pane.settled();
  assert.match(review.status.textContent, /Read-only review/);
  assert.ok(!contents(review.result).some(node => node.className === "preview-blob"));
  assert.equal(review.result.children.find(node => node.className === "preview-patch").textContent, "diff <script> map");
});

const editList = {
  ...observed,
  rows: [...observed.rows, file("docs/별빛 정원", " ", "M"), file("keep.txt", "M", "M")],
};

function workingResult(request, data = editList) {
  const files = request.rows.map(row => {
    const { path, index } = data.rows[row];
    const mode = row === 3 ? "100755" : "100644";
    const head = "1".repeat(data.head.length);
    const index_blob = "2".repeat(data.head.length), working_blob = "3".repeat(data.head.length);
    const tab = path.includes(" ") ? "\t" : "";
    const diff = (from, to, change) => "diff --git a/" + path + " b/" + path + "\n" +
      "index " + from + ".." + to + " " + mode + "\n--- a/" + path + tab + "\n+++ b/" + path + tab +
      "\n@@ -1 +1 @@\n" + change;
    return {path, mode, index_blob, working_blob,
      patch:diff(index_blob, working_blob, "-<staged>\n+<script>working</script>\n"),
      staged_patch:index === "M" ? diff(head, index_blob, "-head\n+<staged>\n") : null};
  });
  return {...request, files, head:data.head, branch:data.branch};
}

async function workingPane(read, data = editList, pin = {}) {
  const setup = changes((request, signal) =>
    request.kind === "list" ? Promise.resolve(data) : read(request, signal), "workspace", true);
  Object.assign(setup.state.entries[0], {available:true, branch:data.branch, tracking:"off"}, pin);
  await setup.pane.open();
  return {...setup, dialog:setup.pane.workingReview};
}

test("working comparison has no launcher on ungranted, sample, sealed or writer roles", async () => {
  for (const [mode, enabled, writer] of [
    ["workspace", false], ["sample", true], ["sealed", true], ["workspace", true, () => assert.fail()],
  ]) {
    const { pane } = changes(async () => observed, mode, enabled, writer);
    assert.equal(pane.workingReview, undefined);
    assert.ok(!contents(pane.root.children[0]).some(el => el.id === "show-working-review"));
  }
  assert.throws(() => new PreviewDialog({mode:"sample", read:async () => valid}, true));
  assert.throws(() => new PreviewDialog({mode:"workspace", read:async () => observed, checkCommit:false}, true));
});

test("explicit working versions preserve the pin, original row order, MM patch, exact modes and no draft", async () => {
  const requests = [];
  const {pane, state, dialog} = await workingPane(async request => {
    requests.push(structuredClone(request));
    return workingResult(request);
  });
  const before = JSON.stringify(state);
  assert.equal(dialog.button.id, "show-working-review");
  assert.equal(pane.preview.button.id, "show-staged-review");
  pane.search.value = "new";
  pane.search.oninput();
  dialog.button.onclick();
  assert(dialog.dialog.open && dialog.review.disabled && !dialog.check && !pane.preview.dialog.open);
  for (const value of ["Work Target #0", "Map 1k", "0/Map 1k", "main", editList.head]) {
    assert(dialog.target.textContent.includes(value), value);
  }
  const controls = contents(dialog.dialog);
  assert.equal(controls.filter(n => n.dataset.row !== undefined).length, 3);
  assert(controls.some(n => n.textContent.startsWith("Other working paths · 1 excluded.")));
  assert(!controls.some(n => /Check Commit|Preview Staging|Review Staged|Commit now/.test(n.textContent)));
  choose(dialog, "docs/별빛 정원");
  choose(dialog, "map");
  assert.deepEqual(requests, []);
  dialog.review.onclick();
  assert.equal(dialog.review.disabled, true);
  await pane.settled();
  assert.deepEqual(requests, [{kind:"working",snapshot:editList.snapshot,rows:[1,3]}]);
  assert.match(dialog.status.textContent, /Read-only review.*last check.*No staging or approval/);
  const groups = name => dialog.result.children.find(n => n.className === "preview-" + name)
    .children.slice(1).map(n => n.textContent);
  assert.deepEqual(groups("included"), ["map","docs/별빛 정원"]);
  assert.deepEqual(groups("remaining"), ["docs/guide","keep.txt"]);
  assert.deepEqual(groups("excluded"), ["docs/new","keep.txt"]);
  const cards = dialog.result.children.filter(n => n.className === "working-file");
  assert.deepEqual(cards.map(n => n.dataset.row),["1","3"]);
  const field = (idx, name) => contents(cards[idx]).find(n => n.className === name)?.textContent;
  const {files} = workingResult(requests[0]);
  assert.match(field(0,"working-warning"), /replace.*staged version.*separate confirmation/);
  assert.equal(field(1,"working-warning"), undefined);
  for (const [i, entry] of files.entries()) {
    assert.equal(field(i,"working-path"),entry.path);
    assert(field(i,"working-mode").includes(entry.mode));
    assert(field(i,"working-index-blob").includes(entry.index_blob));
    assert(field(i,"working-disk-blob").includes(entry.working_blob));
    assert.equal(field(i,"preview-patch"),entry.patch);
    assert.equal(field(i,"preview-excluded-patch"),entry.staged_patch ?? undefined);
  }
  assert(!contents(dialog.result).some(n => "innerHTML" in n || n.className === "preview-message"));
  choose(dialog, "map", false);
  assert.equal(dialog.result.children.length,0);
  dialog.close();
  dialog.button.onclick();
  assert(!dialog.picks.working.size && dialog.review.disabled);
  dialog.close();
  pane.preview.button.onclick();
  assert(pane.preview.check && pane.preview.version === "staged" && pane.preview.review.disabled);
  assert.equal(JSON.stringify(state),before);
});

test("incomplete working evidence cannot expose any patch or leaked diagnostics", async () => {
  let modify;
  const {pane, dialog} = await workingPane(async request => {
    const result = workingResult(request);
    modify(result, result.files[0], result.files[1]);
    return result;
  });
  dialog.button.onclick();
  choose(dialog, "map");
  choose(dialog, "docs/별빛 정원");
  for (modify of [
    () => { throw Error("private-message"); },
    r => r.message = "private-message", r => r.kind = "staged", r => r.snapshot = "c".repeat(64),
    r => r.branch = "elsewhere", r => r.head = "b".repeat(40), r => r.rows.reverse(),
    r => r.files.reverse(), r => r.files.pop(), r => r.files.push(r.files[1]), r => r.rows = [1,1],
    (r,file) => file.mode = "120000", (r,file) => file.patch = "",
    (r,file) => file.index_blob = "0".repeat(40), (r,file) => file.working_blob = "3".repeat(64),
    (r,file) => file.patch = file.patch.replace("a/map", "a/other"),
    (r,file) => file.patch = file.patch.replace("100644","100755"),
    (r,file) => file.patch += file.patch, (r,file) => file.staged_patch = null,
    (r,file) => file.staged_patch = file.staged_patch.replace(file.index_blob, "d".repeat(40)),
    (r,file) => file.staged_patch = file.staged_patch.replace("1".repeat(40),file.working_blob),
    (r,file) => file.working_blob = "4".repeat(40), (r,file) => file.token = "private-message",
    (r,file,last) => last.staged_patch = file.staged_patch, (r,file,last) => last.path = last.path.normalize("NFD"),
  ]) {
    dialog.review.onclick();
    await pane.settled();
    assert.equal(dialog.result.children.length,0, String(modify));
    assert.match(dialog.status.textContent, /Cannot verify these working changes/);
    assert.doesNotMatch(dialog.status.textContent, /private-message/);
  }
});

test("working review blocks linked, unavailable, detached and ambiguous lists at entry", async () => {
  const fileList = rows => ({...editList,rows});
  for (const [data, pin] of [
    [editList,{tracking:null}], [editList,{tracking:undefined}], [editList, {main:false}], [editList,{path:null}], [editList,{available:false}],
    [editList,{branch:"other"}], [{...editList,branch:null}], [{...editList,head:null}],
    [fileList([file('quoted"name'," ","M")])],
    [fileList([])], [fileList([file("new","?","?"),file("gone"," ","D"),file("added","A","M")])],
    [fileList([editList.rows[1],editList.rows[1]])], [fileList([{...editList.rows[1], conflict:true}])],
    [fileList([editList.rows[1],{...file("here","R"," "),original:"there"}])],
  ]) {
    const {dialog} = await workingPane(() => assert.fail("unexpected worker call"), data, pin);
    assert(dialog.button.disabled && dialog.button.title);
    dialog.button.onclick();
    assert(!dialog.dialog.open);
  }
});

test("tracking is optional on a directly registered main", async () => {
  for (const tracking of ["on", "off"]) {
    const {dialog} = await workingPane(() => assert.fail("unexpected read"), editList, {tracking});
    assert.equal(dialog.button.disabled, false);
    dialog.button.onclick();
    assert(dialog.dialog.open && dialog.review.disabled);
  }
});

test("eight is a hard working-review maximum, including folder picks", async () => {
  const data = {...editList,rows:Array.from({length:9},(_, i) => file("forum/"+i," ","M"))};
  let reads = 0;
  const {pane,dialog} = await workingPane(async request => { reads++; return workingResult(request, data); },data);
  dialog.button.onclick();
  choose(dialog,"forum/");
  assert(dialog.review.disabled && /8 files/.test(dialog.status.textContent));
  dialog.review.onclick();
  assert.equal(reads,0);
  choose(dialog,"forum/3",false);
  dialog.review.onclick();
  await pane.settled();
  assert.equal(reads,1);
  assert.equal(contents(dialog.result).filter(el=>el.className==="working-file").length,8);
});

test("working requests lose publication on cancellation, rescan, target, tab-independent filter or changed picks", async () => {
  for (const invalidate of [
    ({dialog}) => dialog.stop.onclick(), ({dialog}) => dialog.close(), ({dialog}) => choose(dialog,"map",false),
    ({pane}) => pane.search.oninput(), ({pane}) => pane.filter.onchange(), ({pane}) => pane.refresh(),
    ({state}) => state.target=1, ({state}) => state.revision++, ({state}) => state.entries[0]={...state.entries[0]},
    ({pane}) => pane.close(),
  ]) {
    let signal, resume;
    const setup = await workingPane((request, current) => {
      signal = current;
      return new Promise(resolve => {resume=() => resolve(workingResult(request));});
    });
    const {dialog,pane} = setup;
    dialog.button.onclick();
    choose(dialog,"map");
    dialog.review.onclick();
    invalidate(setup);
    resume();
    await pane.settled();
    assert(signal.aborted);
    assert.equal(dialog.result.children.length,0);
  }
});
