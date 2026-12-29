// Exercise the same Changes controls as the macOS build. No approval or
// filesystem access is available to this renderer test.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

function element(tag) {
  return {
    tag, children: [], dataset: {}, attrs: {}, value: "", classList: { add() {}, toggle() {} },
    addEventListener() {}, focus() {},
    querySelectorAll() { return []; },
    append(...items) { this.children.push(...items); },
    replaceChildren(...items) { this.children = items; },
    setAttribute(key, value) { this.attrs[key] = value; },
    showModal() { this.open = true; }, close() { this.open = false; this.onclose?.(); },
  };
}
function flatten(node) { return [node, ...node.children.flatMap(flatten)]; }
function text(node) { return flatten(node).map(item => item.textContent).join("\n"); }
const source = ["ime", "changes", "preview", "writer"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const script = new vm.Script(ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
}).outputText + "\nChangesPane");

const target = "/synthetic/pinned";
const head = "a".repeat(40);
const snapshot = "b".repeat(64);
const branch = "main";
const message = "  <draft>\n한글\n".normalize("NFD");
const path = "문서/a<script>".normalize("NFD");
const file = (path, index, worktree) => ({ path, index, worktree, conflict: false, original: null });
const list = { kind: "list", name: "Map 1k", branch, head, snapshot,
  rows: [file("kept", "A", " "), file(path, "M", "M"), file("new", "?", "?")] };
const ready = { kind: "ready" };
const cancellation = { kind: "cancelled" };
const stage = { kind: "preview", token: "stage-review", action: "stage", target, branch, head, paths: [path],
  overwrites: [path], remaining_staged: ["kept"], patch: "A1 → A2", excluded: [], excluded_patch: "",
  author: null, committer: null, message: null };
const commit = { ...stage, token: "commit-review", action: "commit", patch: "A0 → A1", overwrites: [],
  excluded: ["new", path], excluded_patch: "A1 → A2", author: "Author", committer: "Committer", message };
const record = { kind: "record", token: null, action: "commit", target, branch, head, paths: [path],
  outcome: "verified", commit: "c".repeat(40), tree: "d".repeat(40), index: "e".repeat(64) };
const unresolved = { ...record, outcome: "unknown", token: "recheck", commit: null };

async function open(send, data = list, mode = "workspace", trial) {
  const body = element("body");
  const ChangesPane = script.runInNewContext({
    AbortController, Option: function() {}, window: { sg: {} },
    document: { createElement: element, body, createDocumentFragment: () => element("fragment"),
      querySelector: () => body.children.find(item => item.open) },
  });
  const workspace = { revision: 5, target: 0, viewing: 1, tabs: [1],
    entries: [target, "/synthetic/viewing"].map((path, id) => ({ id, path, main: true, name: "Map 1k" })) };
  if (trial) {
    workspace.tabs = [0, 1];
    workspace.entries = ["Atlas", "Garden"].map((name, id) =>
      ({ id, path: "/synthetic/" + name, name, main: true, available: true, branch }));
  }
  const before = JSON.stringify(workspace);
  const requests = [];
  let current = data;
  const pane = new ChangesPane(element("section"),
    async query => query.kind === "list" ? current : { ...query, patch: "comparison" },
    () => {}, () => workspace, mode, send && (async query => {
      requests.push(JSON.parse(JSON.stringify(query)));
      return send(query);
    }), false, trial);
  await pane.open();
  const view = pane.writer;
  if (view) { view.button.onclick(); await pane.settled(); }
  function choose(row, value = true) {
    const box = view.boxes.get(row);
    assert.ok(box && !box.disabled);
    box.checked = value;
    box.onchange();
  }
  async function click(name) {
    const button = view[name];
    assert.ok(!button.hidden && !button.disabled, name);
    button.onclick();
    await pane.settled();
  }
  return { pane, view, workspace, requests, before, choose, click, update(next) { current = next; } };
}

test("sample and ordinary builds never provide a write entry point", async () => {
  assert.equal((await open(() => assert.fail(), list, "sample")).view, undefined);
  assert.equal((await open(undefined)).view, undefined);
});

test("whole working versions and staged choices stay independent, sending only the original row numbers", async () => {
  const { view, workspace, before, requests, choose, click } = await open(query => {
    if (query.kind === "state") return ready;
    if (query.kind === "preview") return query.action === "stage" ? stage : commit;
    return cancellation;
  });
  assert.match(view.target.textContent, /#0.*main/);
  assert.ok(view.target.textContent.includes(target));
  assert.ok(!view.boxes.has(0) && view.boxes.has(2));
  choose(1);
  await click("commit");
  assert.ok(!view.boxes.has(2) && !view.boxes.get(1).checked);
  choose(0);
  await click("stage");
  assert.ok(view.boxes.get(1).checked);
  await click("preview");
  assert.match(text(view.details), /Replaces staged versions[\s\S]*kept[\s\S]*A1 → A2/);
  assert.ok(view.boxes.get(1).disabled && view.commit.disabled);
  await click("cancel");
  await click("commit");
  assert.ok(view.boxes.get(0).checked);
  choose(0, false);
  choose(1);
  await click("preview");
  for (const expected of [message, "Author", "Committer", path, "kept", "new", commit.patch, commit.excluded_patch]) {
    assert.ok(text(view.details).includes(expected), expected);
  }
  assert.ok(!flatten(view.dialog).some(item => "innerHTML" in item));
  await click("request");
  assert.ok(view.request.hidden && view.details.children.length === 0 && view.boxes.get(1).checked);
  assert.match(view.status.textContent, /cancelled/);
  view.request.onclick();
  assert.deepEqual(requests, [{ kind: "state" }, { kind: "preview", snapshot, rows: [1], action: "stage" },
    { kind: "cancel" }, { kind: "preview", snapshot, rows: [1], action: "commit" },
    { kind: "request", token: commit.token }]);
  assert.equal(JSON.stringify(workspace), before);
});

test("rejects a mismatched preview, lost coverage, missing identity or saved draft", async () => {
  for (const change of [{ target: target + "2" }, { head: "f".repeat(40) }, { branch: "release" }, { token: "" },
    { paths: [path.normalize("NFC")] }, { paths: [path, "other"] }, { action: "stage" }, { overwrites: [path] },
    { remaining_staged: [] }, { excluded: ["new"] }, { patch: "" }, { excluded_patch: "" }, { author: null },
    { committer: null }, { message: " " }]) {
    const { view, requests, choose, click } = await open(query => query.kind === "state" ? ready : { ...commit, ...change });
    await click("commit");
    choose(1);
    await click("preview");
    assert.ok(view.request.hidden && view.preview.disabled && !view.details.children.length);
    view.request.onclick();
    assert.deepEqual(requests.map(query => query.kind), ["state", "preview", "cancel"]);
  }
});

test("ambiguous paths, missing HEAD and selections over 128 cannot start a preview", async () => {
  for (const change of [{ head: null }, { branch: null }, { rows: [...list.rows, list.rows[0]] },
    { rows: [{ ...list.rows[1], conflict: true }] }, { rows: [{ ...list.rows[1], original: "old" }] }]) {
    const { view, requests } = await open(() => ready, { ...list, ...change });
    assert.ok([...view.boxes.values()].every(box => box.disabled));
    view.preview.onclick();
    assert.equal(requests.length, 1);
  }
  const rows = Array.from({ length: 129 }, (_, i) => file("f" + i, " ", "M"));
  const { view, choose } = await open(() => ready, { ...list, rows });
  rows.forEach((_, i) => choose(i));
  assert.ok(view.preview.disabled);
  choose(0, false);
  assert.ok(!view.preview.disabled);
});

test("late preview after cancel, dismissal or target renewal never becomes a live review", async () => {
  for (const change of [({ view }) => view.cancel.onclick(), ({ view }) => view.close.onclick(),
    ({ workspace }) => workspace.revision++, ({ workspace }) => { workspace.target = 1; },
    ({ workspace }) => { workspace.entries[0] = { ...workspace.entries[0] }; }]) {
    let finish;
    const ctx = await open(query => query.kind === "state" ? ready : query.kind === "cancel" ? cancellation :
      new Promise(resolve => { finish = resolve; }));
    ctx.choose(1);
    ctx.view.preview.onclick();
    change(ctx);
    finish(stage);
    await ctx.pane.settled();
    assert.ok(!ctx.view.plan && !ctx.view.details.children.length);
    ctx.view.request.onclick();
    assert.ok(ctx.requests.every(query => query.kind !== "request"));
  }
});

test("one prompt consumes its ticket, protects keyboard focus and invalidates earlier comparisons", async () => {
  let finish;
  const { view, pane, requests, workspace, before, choose, click, update } = await open(query => {
    if (query.kind === "state") return ready;
    if (query.kind === "preview") return commit;
    return new Promise(resolve => { finish = resolve; });
  });
  await click("close");
  await pane.select(1, "staged");
  assert.equal(pane.patch.textContent, "comparison");
  await click("button");
  await click("commit");
  choose(1);
  await click("preview");
  const key = (key, isComposing = false) => {
    let prevented = false;
    view.dialog.onkeydown({ key, code: key, isComposing, target: view.request,
      stopPropagation() {}, preventDefault() { prevented = true; } });
    assert.ok(prevented);
  };
  key("Escape", true);
  key("Escape");
  key("Enter");
  assert.ok(view.dialog.open && !view.request.hidden);
  view.request.onclick();
  view.request.onclick();
  view.close.onclick();
  assert.ok(view.dialog.open && view.preview.disabled && view.state.disabled && view.close.disabled);
  update({ ...list, head: record.commit, snapshot: "8".repeat(64), rows: [] });
  finish(record);
  await pane.settled();
  assert.ok(text(view.record).includes(record.commit));
  assert.ok(view.target.textContent.includes(record.commit));
  assert.equal(pane.patch.textContent, "");
  assert.equal(view.boxes.size, 0);
  assert.equal(JSON.stringify(workspace), before);
  assert.equal(requests.filter(item => item.kind === "request").length, 1);
});

test("unknown or mismatched results stop new work until the record is explicitly checked, with no replay", async () => {
  for (const result of [{ ...record, target: "other" }, { ...record, paths: ["kept"] }, null]) {
    let saved = ready;
    const { view, requests, choose, click } = await open(query => {
      if (query.kind === "state") return saved;
      if (query.kind === "preview") return commit;
      if (query.kind === "verify") return record;
      if (!result) throw Error("private diagnostic");
      return result;
    });
    await click("commit");
    choose(1);
    await click("preview");
    await click("request");
    assert.ok(view.preview.disabled && view.request.hidden && view.verify.hidden);
    assert.match(view.status.textContent, /unknown/);
    assert.doesNotMatch(view.status.textContent, /private diagnostic/);
    saved = unresolved;
    await click("state");
    assert.ok(view.preview.disabled && !view.verify.hidden);
    await click("verify");
    assert.ok(view.verify.hidden && text(view.record).includes(record.commit));
    assert.deepEqual(requests.slice(-2), [{ kind: "state" }, { kind: "verify", token: "recheck" }]);
    assert.equal(requests.filter(query => query.kind === "request").length, 1);
  }
});

test("failed state read and a pending record for another target never grant a new preview", async () => {
  const { view } = await open(async () => { throw Error("private state"); });
  assert.ok(view.preview.disabled && view.stage.disabled && view.verify.hidden);
  assert.doesNotMatch(view.status.textContent, /private state/);
  const other = await open(() => ({ ...unresolved, target: "/elsewhere" }));
  assert.match(text(other.view.record), /Different from Work Target[\s\S]*\/elsewhere/);
  assert.ok(other.view.verify.hidden && other.view.stage.disabled);
  const done = await open(() => ({ ...record, target: "/elsewhere", outcome: "recorded" }));
  done.choose(1);
  assert.ok(!done.view.preview.disabled && done.view.verify.hidden);
  assert.match(text(done.view.record), /current state not checked/);
});

test("displaced pin, replaced list or closed panel erases an unused preview before it can request confirmation", async () => {
  for (const change of [async ({ workspace }) => { workspace.target = 1; },
    async ({ pane }) => pane.refresh(), async ({ pane }) => pane.close()]) {
    const ctx = await open(query => query.kind === "state" ? ready : query.kind === "preview" ? stage : cancellation);
    ctx.choose(1);
    await ctx.click("preview");
    await change(ctx);
    ctx.view.request.onclick();
    await ctx.pane.settled();
    assert.ok(!ctx.view.dialog.open && !ctx.view.details.children.length);
    assert.deepEqual(ctx.requests.map(query => query.kind), ["state", "preview", "cancel"]);
  }
});

test("a missing draft blocks a commit request without losing the current selection", async () => {
  const { view, click, choose, requests } = await open(query => query.kind === "state" ? ready :
    { kind: "blocked", reason: "Save a current draft first." });
  await click("commit");
  choose(1);
  await click("preview");
  assert.ok(view.request.hidden && !view.details.children.length && view.boxes.get(1).checked);
  assert.match(view.status.textContent, /Save a current draft/);
  view.request.onclick();
  assert.deepEqual(requests.map(query => query.kind), ["state", "preview"]);
});

test("an interrupted stage requires a fresh check before verify and never replays the operation", async () => {
  let interrupted = false;
  const result = { ...unresolved, action: "stage", token: null };
  const { view, click, choose, requests } = await open(query => {
    if (query.kind === "state") return interrupted ? { ...result, token: "fresh" } : ready;
    if (query.kind === "preview") return stage;
    if (query.kind === "verify") return { ...result, outcome: "notApplied" };
    interrupted = true;
    return result;
  });
  choose(1);
  await click("preview");
  await click("request");
  assert.ok(view.preview.disabled && view.verify.hidden);
  await click("state");
  assert.ok(view.preview.disabled && !view.verify.hidden);
  await click("verify");
  assert.match(text(view.record), /Not applied/);
  assert.ok(!view.boxes.get(1).checked && view.verify.hidden);
  assert.deepEqual(requests.map(query => query.kind), ["state", "preview", "request", "state", "verify"]);
});

test("a cancelled preview cannot reuse the previous record's verification ticket", async () => {
  const { view, choose, click, requests } = await open(query => {
    if (query.kind === "state") return { ...record, outcome: "recorded", token: "first" };
    return query.kind === "preview" ? stage : cancellation;
  });
  assert.ok(!view.verify.hidden);
  choose(1);
  await click("preview");
  await click("cancel");
  assert.ok(view.verify.hidden && text(view.record).includes(record.commit));
  view.verify.onclick();
  assert.deepEqual(requests.map(query => query.kind), ["state", "preview", "cancel"]);
  await click("state");
  assert.ok(!view.verify.hidden && view.boxes.get(1).checked);
});

const atlas = { kind: "list", name: "Atlas", branch, head, snapshot, rows: [
  file("guide.md", "A", " "), file("map.txt", "M", "M"), file("extra.txt", " ", "M"), file("메모.txt", "?", "?"),
] };
function trialStage(rows) {
  const paths = rows.map(row => atlas.rows[row].path);
  const patch = paths.map(name => "diff --git a/" + name + " b/" + name + "\n@@ -1 +1 @@\n" +
    (name === "map.txt" ? "-staged\n+working\n" : "-old\n+new\n")).join("");
  return { ...stage, target: "/synthetic/Atlas", paths, patch,
    overwrites: rows.includes(1) ? ["map.txt"] : [],
    remaining_staged: rows.includes(1) ? ["guide.md"] : ["guide.md", "map.txt"] };
}
const stageReceipt = { ...record, action: "stage", target: "/synthetic/Atlas", paths: ["extra.txt"],
  commit: null, tree: null };

test("both Stage Practice profiles expose only explicit tracked choices and discard a declined request", async () => {
  for (const trial of ["A", "B"]) {
    const { pane, view, workspace, before, requests, choose, click } = await open(query =>
      query.kind === "state" ? ready : query.kind === "preview" ? trialStage(query.rows) : cancellation,
      atlas, "workspace", trial);
    assert.equal(view.button.textContent, "Stage selected files…");
    assert.match(view.target.textContent, new RegExp("Stage Practice " + trial + " .*#0.*Atlas.*main"));
    assert.equal(pane.preview, undefined);
    assert.equal(pane.workingReview, undefined);
    assert.ok(!flatten(view.dialog).some(node => ["writer-commit", "writer-stage"].includes(node.id)));
    assert.deepEqual([...view.boxes.keys()], [1, 2]);
    view.commit.onclick();
    assert.equal(view.action, "stage");
    for (const rows of [[2], [1], [2, 1]]) {
      assert.ok(view.preview.disabled && [...view.boxes.values()].every(box => !box.checked));
      rows.forEach(row => choose(row));
      await click("preview");
      const ordered = rows.slice().sort();
      assert.deepEqual(requests.at(-1), { kind: "preview", action: "stage", snapshot, rows: ordered });
      assert.ok(text(view.details).includes(trialStage(ordered).patch));
      assert.equal(text(view.details).includes("Replaces staged versions"), rows.includes(1));
      assert.equal(view.status.textContent.includes("second macOS confirmation"), rows.includes(1));
      assert.match(text(view.details), /guide\.md[\s\S]*Other working paths[\s\S]*메모\.txt/);
      assert.doesNotMatch(text(view.details), /Saved Draft|Author|Committer/);
      await click("request");
      assert.deepEqual(requests.at(-1), { kind: "request", token: stage.token });
      assert.ok(!view.plan && view.request.hidden && view.preview.disabled && !view.details.children.length);
      assert.match(view.status.textContent, /cancelled/);
      view.request.onclick();
    }
    assert.equal(requests.filter(item => item.kind === "request").length, 3);
    assert.equal(JSON.stringify(workspace), before);
  }
});

test("Stage Practice rejects a different role, target, generation or working version", async () => {
  for (const [mode, trial, bridge] of [["sample", "A", () => ready], ["workspace", "C", () => ready],
    ["workspace", "B", undefined]]) {
    await assert.rejects(open(bridge, atlas, mode, trial), /Invalid stage trial/);
  }
  for (const bad of [{ name: "Garden" }, { branch: "other" }, { head: null },
    { rows: [file("extra.txt", "M", "M"), file("map.txt", " ", "M"), file("메모.txt", "?", "?")] }]) {
    const { view } = await open(() => ready, { ...atlas, ...bad }, "workspace", "A");
    assert.ok(view.preview.disabled && [...view.boxes.values()].every(box => box.disabled));
  }
  for (const drift of [s => { s.target = 1; }, s => { s.revision++; }, s => { s.entries[0].available = false; }]) {
    const { pane, view, workspace, requests, choose, click } = await open(query =>
      query.kind === "state" ? ready : query.kind === "preview" ? trialStage(query.rows) : cancellation,
      atlas, "workspace", "B");
    choose(1);
    await click("preview");
    drift(workspace);
    view.request.onclick();
    await pane.settled();
    assert.ok(!view.dialog.open && !view.plan);
    assert.deepEqual(requests.map(query => query.kind), ["state", "preview", "cancel"]);
    if (workspace.target === 1) {
      await pane.open();
      view.button.onclick();
      assert.ok(view.button.disabled && !view.dialog.open);
    }
  }
});

test("Stage Practice releases mismatched or extra patch sections without asking the owner", async () => {
  const current = trialStage([2]);
  for (const patch of [trialStage([1]).patch, current.patch + current.patch,
    current.patch + trialStage([1]).patch, current.patch.slice(0, -1)]) {
    const { view, click, choose, requests } = await open(query => query.kind === "state" ? ready :
      query.kind === "preview" ? { ...current, patch } : cancellation, atlas, "workspace", "A");
    choose(2);
    await click("preview");
    view.request.onclick();
    assert.ok(view.request.hidden && !view.plan && !view.details.children.length);
    assert.deepEqual(requests.map(query => query.kind), ["state", "preview", "cancel"]);
  }
});

test("Stage Practice binds the outcome to the selected checkout, file and verified index without replay", async () => {
  for (const drift of [null, { target: "/synthetic/Garden" }, { action: "commit" }, { paths: ["map.txt"] },
    { paths: ["메모.txt"] }, { index: null }, { index: "not-an-index" }, { commit: head }]) {
    const { view, requests, choose, click } = await open(query => query.kind === "state" ? ready :
      query.kind === "preview" ? trialStage(query.rows) : { ...stageReceipt, ...drift }, atlas, "workspace", "B");
    choose(2);
    await click("preview");
    await click("request");
    assert.ok(!view.plan && view.request.hidden);
    if (drift) {
      assert.ok(!view.record.children.length && view.blocked);
      assert.match(view.status.textContent, /Result unknown/);
    } else {
      assert.match(text(view.record), /Stage Practice B[\s\S]*Verified[\s\S]*extra\.txt/);
      assert.ok(text(view.record).includes(record.index));
    }
    view.request.onclick();
    assert.deepEqual(requests.map(query => query.kind), ["state", "preview", "request"]);
  }
});
