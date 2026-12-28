// Exercise the renderer's choice and cancellation rules without a webview.
// Catalog authorization and filesystem identity stay in the native tests.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["ime", "history", "manager"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const model = new vm.Script(outputText +
  "\n({ registrationBatch, retainedCandidates, ordinaryChoices, managerTabLabel, managerText, sameMembers, RepoManager })");
const { registrationBatch, retainedCandidates, ordinaryChoices, managerTabLabel, managerText, sameMembers, RepoManager } =
  model.runInNewContext();

function grouped(sizes) {
  const groups = new Map();
  let id = 0;
  for (const [n, size] of sizes.entries()) {
    const family = String(n);
    groups.set(family, Array.from({ length: size }, (_, row) => ({
      id: id++, family, main: row === 0, branch: "review-" + row, name: "Garden",
      path: ["source", family, "정원 " + row].join("/"), available: true, registered: false,
    })));
  }
  return groups;
}

for (const [sizes, expected] of [
  [[100], [100]],
  [[99, 4], [99, 4]],
  [[100, 1], [100, 1]],
  [[125], [100, 25]],
  [[25, 25, 25, 25, 25], [100, 25]],
  [[18, 36, 54, 19], [54, 73]],
]) {
  test("register exact chosen IDs in bounded family batches · " + sizes.join("+"), () => {
    const groups = grouped(sizes);
    const items = [...groups.values()].flat();
    assert.equal(registrationBatch(groups, new Set()).length, 0);
    let chosen = new Set(items.map(item => item.id));
    const processed = [];
    let before = { items };
    for (const size of expected) {
      const batch = registrationBatch(groups, chosen);
      assert.equal(batch.length, size);
      processed.push(...batch);
      const next = { items: items.map(row => ({ ...row, registered: processed.includes(row.id) })) };
      chosen = retainedCandidates(before, next, chosen);
      before = next;
    }
    assert.equal(chosen.size, 0);
    assert.deepEqual(processed, items.map(item => item.id));
  });
}

test("a continuation never selects new, changed, replaced or previously unchecked candidates", () => {
  const groups = grouped([12]);
  const items = [...groups.values()].flat();
  const old = { items };
  const chosen = new Set(items.slice(0, 11).map(row => row.id));
  const after = items.map(item => ({ ...item }));
  after[1].available = false;
  after[2].registered = true;
  after[3].branch += "-moved";
  after[4].family = "9";
  after[5].main = true;
  after[6].path = after[6].path.normalize("NFD");
  after[7].id = 70;
  after.splice(8, 1);
  after.push({ ...items[2], id: 71 });
  const next = { items: after.reverse() };
  assert.deepEqual([...retainedCandidates(old, next, chosen)], [10, 9, 0]);
  assert.equal(retainedCandidates(undefined, next, chosen).size, 0);
  assert.equal(retainedCandidates(old, null, chosen).size, 0);
  assert.deepEqual([...registrationBatch(groups, new Set([2, 5]))], [2, 5]);
});

test("alias collisions retain branch and distinct checkout labels while tab order remains by ID", () => {
  const tabs = [
    { id: 2, alias: "별빛", branch: "main" },
    { id: 0, alias: "별빛".normalize("NFD"), branch: "main" },
    { id: 91, name: "별빛", branch: "review" },
    { id: 24, alias: "Only", branch: "main" },
  ];
  const labels = tabs.map(e => managerTabLabel(e, tabs));
  assert.equal(new Set(labels.map(t => t.normalize("NFC"))).size, tabs.length);
  assert.match(labels[0], /main #2/);
  assert.match(labels[2], /review/);
  assert.equal(labels[3], "Only");
  assert.equal(sameMembers([2, 0], [0, 2]), false);
  assert.equal(sameMembers([0, 2], [0]), false);
  assert.equal(sameMembers([2, 0], [2, 0]), true);
});

test("manager name fields do not save when Enter is confirming a Korean syllable", () => {
  const events = {};
  const field = { addEventListener(type, callback) { events[type] = callback; } };
  let submissions = 0;
  let changes = 0;
  const enter = { key: "Enter", code: "Enter", preventDefault() {} };
  managerText(field, () => changes++, () => submissions++);
  events.compositionstart();
  field.oninput({ isComposing: true });
  assert.equal(changes, 0);
  events.compositionend();
  assert.equal(changes, 1);
  field.onkeydown(enter);
  assert.equal(submissions, 0);
  field.onkeyup(enter);
  field.onkeydown(enter);
  assert.equal(submissions, 1);
  field.onkeydown({ key: "Process", keyCode: 229, code: "KeyG" });
  field.oninput({});
  field.onkeydown(enter);
  assert.equal(submissions, 1);
  field.onkeyup(enter);
  field.onkeydown(enter);
  assert.equal(submissions, 2);
});

test("a delayed catalog check cannot replace an explicit layout change, even if cancellation is ignored", async () => {
  const events = [];
  const original = { revision: 10, target: 0, viewing: 2, tabs: [2, 0] };
  const latest = { ...original, revision: 11, tabs: [0, 2] };
  let finish;
  const delayed = new Promise(resolve => { finish = resolve; });
  const mgr = Object.assign(Object.create(RepoManager.prototype), {
    job: 0, state: original, root: { hidden: false, setAttribute() {} }, toggle: {},
    message() {}, drawManager() {}, render() { events.push("render"); },
    host: {
      verify: () => delayed,
      async cancel() { events.push("cancel"); },
      async action(request) { events.push(request.kind); return latest; },
    },
  });
  mgr.verify();
  const pending = mgr.inFlight;
  mgr.apply({ kind: "moveTab", repo: 0, index: 0 });
  await mgr.settled();
  finish({ ...original, revision: 11, target: 2 });
  await pending;
  assert.deepEqual(events, ["cancel", "moveTab", "render"]);
  assert.equal(mgr.state, latest);
  assert.equal(mgr.root.inert, false);
  assert.equal(mgr.toggle.disabled, false);
});

test("a canceled folder picker cannot resurrect the review or its choices", async () => {
  let finish;
  const pending = new Promise(resolve => { finish = resolve; });
  const mgr = Object.assign(Object.create(RepoManager.prototype), {
    job: 0, root: { hidden: false, setAttribute() {} }, toggle: {},
    message() {}, drawManager() {}, chosen: new Set([3]),
    host: { pick: () => pending, async cancel() {} },
  });
  mgr.pick(false);
  const original = mgr.inFlight;
  mgr.cancelReview();
  await mgr.settled();
  finish({ items: [...grouped([5]).values()].flat() });
  await original;
  assert.equal(mgr.proposal, undefined);
  assert.equal(mgr.chosen.size, 0);
  assert.equal(mgr.reviewing, false);
  assert.equal(mgr.root.inert, false);
});

test("a failed change preserves unsaved edits without displaying raw bridge errors", async () => {
  const original = { revision: 5, tabs: [0], active: null, target: 0, viewing: 0 };
  const edit = { name: "My changes", members: [0, 2] };
  let message;
  const mgr = Object.assign(Object.create(RepoManager.prototype), {
    job: 0, state: original, edit, root: { hidden: false, setAttribute() {} }, toggle: {},
    message(text) { message = text; }, render() {},
    host: { async action() { throw new Error("Unexpected bridge detail"); } },
  });
  mgr.apply({ kind: "createSpace", ...edit }, () => { mgr.edit = undefined; });
  await mgr.settled();
  assert.match(message, /Could not complete/);
  assert.doesNotMatch(message, /bridge detail/);
  assert.equal(mgr.state, original);
  assert.equal(mgr.edit, edit);
  assert.equal(mgr.root.inert, false);
});

test("renewal of a saved proof needs an explicit choice even when its ID and branch are unchanged", () => {
  const items = [...grouped([4]).values()].flat();
  const renewed = {
    ...items[0], reason: "Review again: confirm the same checkout using its current settings.",
  };
  const next = { items: [renewed, items[1], { ...items[2], registered: true }, { ...items[3], available: false }] };
  assert.deepEqual([...ordinaryChoices(next.items)].map(row => row.id), [1]);
  assert.deepEqual([...retainedCandidates({ items }, next, new Set([0, 1, 2, 3]))], [1]);
  assert.deepEqual([...retainedCandidates(next, next, new Set([0]))], [0]);
  assert.deepEqual([...retainedCandidates(next, { items }, new Set([0]))], []);
});
