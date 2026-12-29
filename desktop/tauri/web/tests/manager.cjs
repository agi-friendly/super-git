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
  "\n({ registrationBatch, retainedCandidates, ordinaryChoices, managerTabLabel, managerText, sameMembers, RepoManager, ManagerNotice })");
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

// These simulated events check renderer intent only. The packaged checks
// cover actual webview controls and native approval separately.
function navigation() {
  class Element {
    dataset = {};
    attributes = {};
    classList = { toggle() {}, add() {} };
    children = [];
    get childElementCount() { return this.children.length; }
    append(...items) { this.children.push(...items); }
    prepend(...items) { this.children.unshift(...items); }
    replaceChildren(...items) { this.children = items; }
    querySelector(selector) {
      return selector === ".mgr-caption" ? this.children.find(el => el.className === "mgr-caption") : null;
    }
    closest() { return this.editable; }
    setAttribute(name, value) { this.attributes[name] = value; }
    removeAttribute(key) { delete this.attributes[key]; }
    add() {}
    addEventListener() {}
    focus() { doc.activeElement = this; }
    scrollIntoView() {}
    remove() {}
    showModal() { this.open = true; doc.modal = this; }
    close() { this.open = false; doc.modal = null; }
  }
  const nodes = {};
  const ui = id => nodes[id] ??= new Element();
  const doc = {
    body: new Element(),
    createElement: tag => Object.assign(new Element(), { tag }),
    querySelector: () => doc.modal,
    getElementById: id => nodes[id],
  };
  const { RepoManager, ManagerNotice } = model.runInNewContext({
    document: doc, Element, HTMLInputElement: Element, Option: Element, ui,
    describe(node, text) { node.textContent = node.title = text; },
  });
  const state = {
    revision: 9, target: 0, viewing: 3, tabs: [3, 2, 1], reopen: null,
    entries: [...grouped([6]).values()].flat().map(row => ({ ...row, alias: "Shared" })),
    spaces: [{ id: "s", name: "Day", members: [2, 3] }], active: "s",
  };
  const sent = [];
  const mgr = Object.assign(Object.create(RepoManager.prototype), {
    job: 0, state, chosen: new Set(), root: Object.assign(new Element(), { hidden: true }),
    tabs: ui("repos"), main: new Element(), toggle: new Element(), alert: new Element(),
    drawManager() {}, render() { this.drawTabs(); },
    host: {
      async action(request) { sent.push({ ...request }); return state; },
      async pick(scan) { sent.push({ scan }); return null; },
      work(visible) { sent.push({ visible }); },
    },
  });
  const key = (code, flags = {}) => {
    let prevented = false;
    mgr.key({ code, key: "", ctrlKey: true, metaKey: false, isTrusted: true,
      preventDefault() { prevented = true; }, getModifierState: () => false, ...flags });
    return prevented;
  };
  return { mgr, key, state, sent, doc, ui, Element, ManagerNotice };
}

test("only registered main worktrees control Favorites, including a linked-only family restored as starred", async () => {
  const { mgr, state, sent, Element } = navigation();
  const entries = [...grouped([3, 2, 2]).values()].flat();
  state.entries = entries.filter(row => row.id !== 5).map(row => ({ ...row, starred: row.family !== "1" }));
  state.pathOrder = true;
  state.tabs = [];
  Object.assign(mgr, { source: "all", search: "", collapsed: new Set() });
  const list = new Element();
  mgr.rows(list);
  const stars = list.children.flatMap(row => row.children.filter(node => node.dataset.star !== undefined));
  assert.deepEqual(stars.map(node => node.dataset.star), ["0", "3"]);
  assert.deepEqual(stars.map(node => node.attributes["aria-pressed"]), ["true", "false"]);
  for (const row of list.children.filter(row => !["0", "3"].includes(row.dataset.entry))) {
    const gap = row.children.find(node => node.className === "mgr-star-gap");
    assert.equal(gap.tag, "span");
    assert.equal(gap.onclick, undefined);
    assert.equal(gap.tabIndex, undefined);
    assert.deepEqual(gap.attributes, {});
    assert.ok(row.children.every(node => !node.attributes["aria-label"]?.includes("Favorites")));
  }
  mgr.source = "favorites";
  mgr.rows(list);
  assert.deepEqual(list.children.map(row => row.dataset.entry), ["0", "1", "2", "6"]);
  assert.match(list.children[3].querySelector(".mgr-caption").children.at(-1).textContent, /Register the main/);
  stars[1].onclick();
  await mgr.settled();
  assert.deepEqual(sent, [{ kind: "star", repo: 3 }]);
});

function chooser(doc) {
  const dialog = doc.modal;
  assert.equal(dialog.id, "tab-chooser");
  const [, field, list, , actions] = dialog.children;
  assert.equal(doc.activeElement, field);
  const input = value => { field.value = value; field.oninput({}); };
  const press = (key, details) => field.onkeydown({key, code: key, preventDefault() {}, ...details});
  return { field, list, actions, input, press };
}

test("Work + searches exact registrations without navigating or adding permissions on cancel", () => {
  const { mgr, doc, key, sent, state } = navigation();
  const entries = [...grouped([3, 3]).values()].flat();
  state.entries = entries.map(row => ({ ...row, alias: "별빛", branch: row.main ? "main" : row.branch }));
  mgr.drawTabs();
  mgr.tabs.children[2].onclick();
  const { field, list, input, press } = chooser(doc);
  input("별빛".normalize("NFD"));
  assert.equal(list.childElementCount, 6);
  assert.ok(list.children.every(row => row.querySelector(".mgr-caption").title.includes("별빛")));
  input("main");
  assert.deepEqual(list.children.map(row => row.id), ["tab-choice-0", "tab-choice-3"]);
  input("MISSING");
  assert.equal(field.attributes["aria-activedescendant"], undefined);
  press("Enter");
  assert.ok(doc.modal);
  press("Escape");
  assert.equal(doc.modal, null);
  assert.equal(mgr.visible, false);
  assert.deepEqual(sent, []);
  key("KeyT");
  chooser(doc).actions.children[1].onclick();
  assert.equal(mgr.visible, true);
  assert.deepEqual(sent, [{visible: false}]);
});

test("tab search includes every batch and uses an exact stored ID for equal labels", async () => {
  const { mgr, doc, key, sent, state } = navigation();
  state.entries = [...grouped([128]).values()].flat();
  key("KeyT", { ctrlKey: false, metaKey: true });
  const { field, list, input, press } = chooser(doc);
  assert.ok(list.childElementCount < state.entries.length);
  for (let n = 0; n < 127; n++) press("ArrowDown");
  assert.equal(field.attributes["aria-activedescendant"], "tab-choice-127");
  press("ArrowUp");
  assert.equal(field.attributes["aria-activedescendant"], "tab-choice-126");
  input("정원 127".normalize("NFD"));
  assert.equal(list.childElementCount, 1);
  press("Enter", {isComposing: true});
  press("Enter");
  assert.deepEqual(sent, []);
  field.onkeyup({key: "Enter"});
  press("Enter");
  await mgr.settled();
  assert.deepEqual(sent, [{kind: "open", repo: 127}, {visible: true}]);
  assert.equal(state.target, 0);
  assert.deepEqual(state.spaces[0].members, [2, 3]);
});

test("unavailable rows and the 32-tab cap cannot open new members or evict another tab", async () => {
  const { mgr, doc, key, sent, state } = navigation();
  state.entries = [...grouped([34]).values()].flat();
  state.entries[2].available = false;
  state.tabs = Array.from({length: 32}, (_, i) => i);
  key("KeyT");
  const { list, input, press } = chooser(doc);
  for (const id of [2, 33]) {
    input("review-" + id);
    assert.equal(list.children[0].attributes["aria-disabled"], "true");
    list.children[0].onclick();
    press("Enter");
    assert.deepEqual(sent, []);
  }
  input("review-30");
  list.children[0].onclick();
  await mgr.settled();
  assert.deepEqual(sent, [{kind: "select", repo: 30}, {visible: true}]);
  assert.equal(state.tabs.length, 32);
});

test("a replaced snapshot or a denied fresh check leaves Work and its pin intact", async () => {
  const { mgr, doc, key, sent, state, ManagerNotice } = navigation();
  key("KeyT");
  const original = chooser(doc);
  mgr.refresh({ ...state, revision: state.revision + 1 });
  original.list.children[5].onclick();
  assert.match(mgr.alert.textContent, /catalog changed/);
  assert.deepEqual(sent, []);
  key("KeyT");
  mgr.host.action = async action => {
    assert.deepEqual({...action}, {kind: "open", repo: 5});
    throw new ManagerNotice("Unavailable · retry verification");
  };
  chooser(doc).list.children[5].onclick();
  await mgr.settled();
  assert.match(mgr.alert.textContent, /Unavailable/);
  assert.equal(mgr.state.viewing, 3);
  assert.equal(mgr.state.target, 0);
  assert.deepEqual(mgr.state.tabs, [3, 2, 1]);
  assert.deepEqual(sent, []);
});

test("Work folder proposals wait for a trusted pick and never navigate on cancel or error", async () => {
  const { mgr, key, state, sent } = navigation();
  key("KeyO", { isTrusted: false });
  key("KeyO", { repeat: true });
  assert.equal(key("KeyO", { shiftKey: true }), false);
  assert.deepEqual(sent, []);
  key("KeyO");
  key("KeyO");
  await mgr.settled();
  assert.deepEqual(sent, [{ scan: false }]);
  mgr.host.pick = async () => { throw new Error("private path"); };
  key("KeyO", { ctrlKey: false, metaKey: true });
  await mgr.settled();
  assert.equal(mgr.visible, false);
  assert.equal(mgr.state, state);
  assert.doesNotMatch(mgr.alert.textContent, /private path/);
  const proposal = { items: [...grouped([4]).values()].flat() };
  mgr.host.pick = async scan => { assert.equal(scan, false); return proposal; };
  mgr.chosen.add(2);
  key("KeyO");
  await mgr.settled();
  assert.equal(mgr.visible, true);
  assert.equal(mgr.proposal, proposal);
  assert.equal(mgr.chosen.size, 0);
  assert.deepEqual(sent, [{ scan: false }, { visible: false }]);
  assert.deepEqual(state.tabs, [3, 2, 1]);
});

test("Manager, folder, target and tab shortcuts respect text, IME, modal and Changes ownership", () => {
  const { key, sent, doc, ui, Element } = navigation();
  const target = Object.assign(new Element(), { editable: true });
  for (const [code, flags] of [["KeyM", {shiftKey: true}], ["KeyO"], ["KeyT", { altKey: true }], ["KeyW"], ["Digit1"]]) {
    for (const guard of [{target}, {isComposing: true}, {key: "Process"}, {keyCode: 229}, {defaultPrevented: true}]) {
      assert.equal(key(code, { ...flags, ...guard }), false);
    }
    doc.modal = true;
    assert.equal(key(code, flags), false);
    doc.modal = false;
    ui("change-view").hidden = false;
    assert.equal(key(code, flags), false);
    ui("change-view").hidden = true;
  }
  assert.equal(key("KeyT", { altKey: true, getModifierState: () => true }), false);
  assert.deepEqual(sent, []);
  assert.equal(key("KeyM", { shiftKey: true }), true);
  assert.deepEqual(sent, [{ visible: false }]);
});

test("Combined accepts only tab navigation and never closes the hidden Work tab", async () => {
  const { key, state, mgr, ui, sent, Element } = navigation();
  let left = 0;
  ui("combined-dialog").hasAttribute = name => name === "open";
  mgr.host.leaveCombined = () => left++;
  for (const code of ["KeyW", "KeyT", "KeyO", "KeyM"]) {
    assert.equal(key(code, {shiftKey: code === "KeyM"}), false);
  }
  key("Digit9");
  key("Digit1", {isComposing: true});
  key("Digit1", {target: Object.assign(new Element(), {editable: true})});
  assert.equal(left, 0);
  assert.deepEqual(sent, []);
  key("Digit1", {metaKey: true, ctrlKey: false});
  assert.equal(left, 1);
  assert.deepEqual(sent, [{visible: true}]);
  key("Tab", {key: "Tab"});
  await mgr.settled();
  assert.equal(left, 2);
  assert.deepEqual(sent[1], {kind: "select", repo: state.tabs[1]});
  assert.equal(state.target, 0);
});

test("an intervening modal keeps focus and dismisses the folder proposal", async () => {
  const { mgr, key, sent, doc } = navigation();
  mgr.host.pick = async () => ({ items: [] });
  mgr.host.cancel = async () => { sent.push("dismiss"); };
  key("KeyO");
  doc.modal = true;
  await mgr.settled();
  assert.deepEqual(sent, ["dismiss"]);
  assert.equal(mgr.visible, false);
  assert.equal(mgr.proposal, undefined);
});

test("Show Target uses its exact checkout ID and never evicts a tab or repins", async () => {
  const { key, mgr, sent, state, ui } = navigation();
  mgr.drawTabs();
  assert.match(ui("pinned").textContent, /Outside tabs/);
  assert.equal(ui("show-target").hidden, false);
  key("KeyT", { altKey: true, metaKey: true, ctrlKey: false });
  await mgr.settled();
  assert.deepEqual(sent, [{kind: "open", repo: 0}, {visible: true}]);
  state.tabs.push(0);
  key("KeyT", { altKey: true });
  await mgr.settled();
  assert.deepEqual(sent.slice(2), [{kind: "select", repo: 0}, {visible: true}]);
  state.tabs = Array.from({length: 32}, (_, i) => i + 1);
  key("KeyT", { altKey: true });
  assert.match(mgr.alert.textContent, /32 tabs/);
  assert.equal(sent.length, 4);
  assert.deepEqual(state.spaces[0].members, [2, 3]);
});

test("inactive close addresses the clicked checkout, reopen and number keys use current tab order", async () => {
  const { key, mgr, sent, state } = navigation();
  mgr.drawTabs();
  const [, strip] = mgr.tabs.children;
  strip.children[1].children[1].onclick();
  await mgr.settled();
  assert.deepEqual(sent, [{kind: "close", repo: 2}]);
  state.tabs = [3, 1];
  state.reopen = 2;
  key("KeyT", { shiftKey: true });
  await mgr.settled();
  assert.deepEqual(sent[1], {kind: "reopen"});
  state.tabs = [1, 3, 2];
  key("Digit9");
  assert.equal(sent.length, 2);
  key("Digit3");
  key("Digit1");
  await mgr.settled();
  assert.deepEqual(sent.slice(2), [{kind: "select", repo: 2}, {visible: true}, {kind: "select", repo: 1}, {visible: true}]);
});

test("tab cycling wraps in visual order and holding Close cannot cascade", async () => {
  const { mgr, key, state, sent } = navigation();
  key("Tab", { key: "Tab", shiftKey: true });
  await mgr.settled();
  assert.deepEqual(sent[0], { kind: "select", repo: 1 });
  state.viewing = 1;
  key("BracketRight", { metaKey: true, ctrlKey: false, shiftKey: true });
  await mgr.settled();
  assert.deepEqual(sent[2], { kind: "select", repo: 3 });
  key("KeyW");
  await mgr.settled();
  key("KeyW", { repeat: true });
  assert.deepEqual(sent.slice(4), [{ kind: "close", repo: 1 }]);
});

test("multi-Forget checks every reference and sends one confirmed set, even on native draft denial", async () => {
  const { mgr, sent, state, ManagerNotice } = navigation();
  let approve;
  mgr.confirm = (_action, _title, reason, ids, submit) => {
    assert.deepEqual(ids, [4, 5]);
    assert.match(reason, /tracking/);
    approve = submit;
  };
  state.tabs = [3, 1];
  for (const id of [0, 1, 2, 3]) mgr.forget([4, id]);
  state.entries[5].starred = true;
  mgr.forget([4, 5]);
  assert.equal(approve, undefined);
  state.entries[5].starred = false;
  state.entries[0].tracking = "on";
  mgr.forget([4, 5]);
  assert.deepEqual(sent, []);
  mgr.host.action = async request => {
    sent.push({ ...request });
    throw new ManagerNotice("Discard the saved draft before forgetting its checkout.");
  };
  approve();
  await mgr.settled();
  assert.deepEqual(sent, [{kind: "forget", members: [4, 5]}]);
  assert.equal(mgr.state, state);
  assert.match(mgr.alert.textContent, /saved draft/);
});

test("multi-Forget starts empty, keeps explicit choices across search and requires a final confirmation", async () => {
  const { mgr, state, doc, sent } = navigation();
  mgr.search = "";
  state.entries[4].name = "별빛";
  mgr.chooseForget();
  const [, , field, list, actions] = doc.modal.children;
  const [, review] = actions.children;
  const checks = () => list.children.map(row => row.children[0]);
  assert.equal(review.disabled, true);
  assert.ok(checks().every(box => !box.checked));
  assert.deepEqual(checks().map(box => box.disabled), [true, true, true, true, false, false]);
  checks()[5].checked = true;
  checks()[5].onchange();
  field.value = "별빛".normalize("NFD");
  field.oninput({});
  assert.equal(checks().length, 1);
  checks()[0].checked = true;
  checks()[0].onchange();
  assert.equal(review.textContent, "Review 2…");
  review.onclick();
  assert.deepEqual(sent, []);
  const [, , summary, confirmation] = doc.modal.children;
  assert.equal(summary.children.length, 2);
  confirmation.children[1].onclick();
  await mgr.settled();
  assert.equal(sent[0].kind, "forget");
  assert.deepEqual([...sent[0].members], [5, 4]);
});

function finderFixture() {
  const { mgr, sent, Element, state } = navigation();
  const found = {
    token: "marker-only", title: "Find checkouts", summary: "2 checked", more: true,
    notice: "Review checkouts inside the example folder only.",
    items: [
      { id: 0, name: "Garden", branch: "main", path: "north/Garden" },
      { id: 1, name: "Garden", linked_marker: true, path: "south/별빛 <Garden>", reason: "Review required" },
    ],
    issues: [{ path: "elsewhere", reason: "Unavailable" }],
  };
  mgr.host.finder = {
    async search() { return found; },
    async more(token) { sent.push({ token }); return { ...found, token: "next", more: false }; },
    async review(token, id) {
      sent.push({ token, id });
      return { token: "family", items: [...grouped([2]).values()].flat() };
    },
  };
  mgr.host.register = () => assert.fail("No registration from a marker");
  mgr.host.cancel = async () => sent.push("cancel");
  mgr.drawManager = () => {};
  const controls = () => {
    const panel = new Element();
    mgr.drawFinder(panel, mgr.finder);
    const flat = node => [node, ...node.children.flatMap(flat)];
    return flat(panel);
  };
  return { mgr, sent, found, controls, state };
}

test("a direct-only Manager keeps Add Folder without offering a parent search", async () => {
  const { mgr, sent, state, Element } = navigation();
  Object.assign(mgr, { source: "all", search: "", collapsed: new Set() });
  Object.assign(state, { roots: [], entries: [], tabs: [], active: null });
  mgr.host.scanAvailable = false;
  const panel = new Element();
  mgr.browse(panel);
  const actions = panel.children[0].children;
  assert.ok(actions.every(node => !["manager-find", "manager-scan", "manager-rescan"].includes(node.id)));
  actions.find(node => node.id === "manager-add").onclick();
  await mgr.settled();
  assert.deepEqual(sent, [{ scan: false }]);
});

test("Windows metadata results cannot register or inherit choices, including a linked marker", async () => {
  const { mgr, sent, found, controls, state } = finderFixture();
  mgr.chosen.add(1);
  mgr.check(mgr.host.finder.search);
  await mgr.settled();
  const rows = controls();
  assert.equal(mgr.finder, found);
  assert.equal(mgr.proposal, undefined);
  assert.equal(mgr.chosen.size, 0);
  assert.equal(rows.filter(node => node.dataset.reviewDirect).length, 2);
  assert.equal(rows.some(node => node.tag === "input" || node.id === "manager-register"), false);
  assert.ok(rows.some(node => node.textContent === "south/별빛 <Garden>"));
  assert.ok(rows.some(node => node.textContent?.includes("Direct review required")));
  assert.ok(rows.some(node => node.textContent?.includes("Skipped · Unavailable")));
  const old = rows.find(node => node.dataset.reviewDirect === "1");
  rows.find(node => node.id === "manager-continue").onclick();
  await mgr.settled();
  old.onclick();
  assert.deepEqual(sent, [{ token: "marker-only" }]);
  controls().find(node => node.dataset.reviewDirect === "1").onclick();
  await mgr.settled();
  assert.deepEqual(sent, [{ token: "marker-only" }, { token: "next", id: 1 }]);
  assert.equal(mgr.finder, undefined);
  assert.equal(mgr.proposal.token, "family");
  assert.equal(mgr.chosen.size, 0);
  assert.equal(mgr.state, state);
});

test("native No or a canceled direct review cannot reissue a marker or publish a late family", async () => {
  for (const delayed of [false, true]) {
    const { mgr, found, controls, sent, state } = finderFixture();
    let finish;
    mgr.finder = found;
    mgr.host.finder.review = async () => delayed ? new Promise(resolve => { finish = resolve; }) : null;
    const button = controls().find(node => node.dataset.reviewDirect === "0");
    button.onclick();
    const pending = mgr.inFlight;
    if (delayed) {
      mgr.cancelReview();
      await mgr.settled();
      finish({ token: "stale", items: [] });
    }
    await pending;
    assert.equal(mgr.proposal, undefined);
    assert.equal(mgr.finder, undefined);
    assert.equal(mgr.chosen.size, 0);
    assert.equal(mgr.state, state);
    button.onclick();
    assert.deepEqual(sent, delayed ? ["cancel"] : []);
  }
});

test("Open Main Once accepts trusted button activation on ordinary profiles and keeps the check picker distinct", () => {
  function browse(mode, revision) {
    const {mgr, state, sent, Element} = navigation();
    if (mode === "ordinary" && revision) state.revision = revision;
    else Object.assign(state, {revision, entries:[], tabs:[], spaces:[], active:null, target:null, viewing:null});
    Object.assign(mgr, {source:"all", search:"", collapsed:new Set(), mainOnly:{
      openOnce(button) { sent.push(button.id); },
      open(button) { sent.push(button.id); },
    }});
    mgr.root.hidden = false;
    mgr.host.readOnceMode = mode;
    const panel = new Element();
    mgr.browse(panel);
    const buttons = panel.children[0].children;
    const once = buttons.find(el => el.id === "manager-read-once");
    const saved = buttons.find(el => el.id === "manager-main-only");
    assert.ok(saved);
    if (once) once.isConnected = true;
    return {once, mgr, state, sent};
  }
  assert.equal(browse(undefined, 0).once, undefined);
  assert.equal(browse("check", 2).once, undefined);
  const check = browse("check", 0);
  check.once.onclick({isTrusted:false});
  assert.deepEqual(check.sent, ["manager-read-once"]);
  check.state.revision = 1;
  check.once.onclick({isTrusted:false});
  assert.equal(check.sent.length, 1);

  for (const revision of [0, 11]) {
    const {once, mgr, state, sent} = browse("ordinary", revision);
    const before = JSON.stringify(state);
    if (revision) {
      assert.ok(state.entries.length && state.spaces.length && state.tabs.length);
      assert.notEqual(state.viewing, state.target);
    }
    assert.equal(once.textContent, "Open Main Once…");
    assert.equal(once.type, "button");
    assert.equal(once.attributes["aria-haspopup"], "dialog");
    assert.equal(once.attributes["aria-controls"], "main-only");
    once.onclick({isTrusted:false});
    assert.deepEqual(sent, []);
    // Native buttons also fire a trusted click with no mouse detail
    // when activated with the keyboard.
    once.onclick({isTrusted:true, detail:0});
    assert.deepEqual(sent, ["manager-read-once"]);
    assert.equal(JSON.stringify(state), before);
    once.isConnected = false;
    once.onclick({isTrusted:true});
    once.isConnected = true;
    mgr.state = {...state};
    once.onclick({isTrusted:true});
    assert.equal(sent.length, 1);
  }
});
