const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["manager", "tracking"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\nTrackingPane");

function node() {
  return {
    children: [], dataset: {}, textContent: "",
    append(...items) { this.children.push(...items); },
    replaceChildren(...items) { this.children = items; },
    setAttribute() {}, showModal() { this.open = true; }, close() { this.open = false; },
    remove() {}, click() { if (!this.disabled) this.onclick(); },
  };
}

const main = { id: 8, path: "/demo/garden", name: "Garden", main: true, available: true, tracking: "off" };
const row = { path: main.path, branch: "main", main: true, status: "ready", available: true };
function review(extra = {}) {
  return {repo: main.id, parents: ["/demo"], entries: [row], token: "first", excluded: 0, workspace: null, ...extra};
}

function harness(reply, anchor = main) {
  const state = { revision: 3, entries: [{ ...anchor }], tabs: [8, 10], target: 10 };
  const calls = [], saves = [];
  const body = node();
  const dialog = () => body.children.find(el => el.open);
  const TrackingPane = script.runInNewContext({
    AbortController, document: { body, querySelector: selector => selector === "dialog[open]" && dialog(), createElement: node },
  });
  const panel = new TrackingPane(() => state, async (request, signal) => {
    calls.push({request: {...request}, signal});
    return reply(request, state, signal);
  }, snapshot => { saves.push(snapshot); Object.assign(state, snapshot); });
  const all = el => [el, ...el.children.flatMap(all)];
  const button = () => panel.button(state.entries[0]);
  return {
    panel, calls, saves, state, button, dialog,
    el: name => all(dialog()).find(node => node.id === "tracking-" + name),
    text: () => all(dialog()).map(node => node.textContent).join(" "),
    async click(name) { (name ? this.el(name) : button()).click(); await panel.settled(); },
  };
}

test("only an eligible registered main can grant tracking, and an unavailable main can still stop", () => {
  const {panel} = harness();
  for (const update of [{main: false}, {tracking: null}, {tracking: undefined}, {available: false}]) {
    assert.equal(panel.button({...main, ...update}), undefined);
  }
  assert.ok(panel.button({...main, available: false, tracking: "on"}));
});

test("preview is read-only, cancel revokes a completed ticket, confirm uses only the newest token", async () => {
  const h = harness((request, state) => {
    if (request.kind === "preview") return review({token: "ticket" + h.calls.length});
    return review({workspace: {...state, revision: 4, entries: [{...main, tracking: "on"}]}, token: null});
  });
  await h.click();
  assert.equal(h.saves.length, 0);
  assert.deepEqual(h.calls[0].request, {repo: 8, kind: "preview", revision: 3});
  assert.doesNotMatch(h.text(), /ticket1/);
  await h.click("close");
  assert.equal(h.calls[0].signal.aborted, true);
  await h.click();
  await h.click("check");
  assert.equal(h.calls[1].signal.aborted, true);
  await h.click("save");
  assert.equal(h.calls[2].signal.aborted, false);
  assert.deepEqual(h.calls[3].request, {repo: 8, kind: "confirm", revision: 3, token: "ticket3"});
  assert.equal(h.saves.length, 1);
  assert.equal(h.state.entries.length, 1);
  assert.equal(h.state.target, 10);
  assert.equal(h.dialog(), undefined);
});

test("manual refresh shows only reported paths, availability and exclusions, then stop revokes just the rule", async () => {
  const entries = [row, ...["missing", "changed", "blocked", "prunable", "new"].map(status => ({
    main: false, status, available: status === "new", path: "/demo/<script>별빛 " + status,
    prunable: status === "prunable", detached: status === "new", locked: status === "new",
  }))];
  const h = harness((request, state) => request.kind === "refresh" ? review({token: null, entries, excluded: 2}) :
    review({workspace: {...state, revision: 4, entries: [main]}, token: null}), {...main, tracking: "on"});
  await h.click();
  assert.equal(h.calls.length, 0);
  await h.click("check");
  assert.equal(h.saves.length, 0);
  for (const text of ["6 in scope · 2 excluded", "Identity changed", "Missing", "Blocked", "Prunable", "New",
      "Detached", "Locked", "/demo/<script>별빛 new"]) assert.ok(h.text().includes(text));
  await h.click("save");
  assert.deepEqual(h.calls.map(call => call.request), [
    {repo: 8, revision: 3, kind: "refresh"}, {repo: 8, revision: 3, kind: "stop"},
  ]);
  assert.equal(h.state.entries[0].tracking, "off");
  assert.equal(h.saves.length, 1);
});

test("a dismissed or superseded review cannot render another anchor or enable confirmation", async () => {
  let resolve;
  const h = harness(() => new Promise(done => { resolve = done; }));
  h.button().click();
  const late = h.panel.settled();
  const finish = resolve;
  h.el("close").click();
  h.button().click();
  finish(review({parents: ["/stale"]}));
  await late;
  assert.equal(h.calls[0].signal.aborted, true);
  assert.doesNotMatch(h.text(), /stale/);
  h.state.revision++;
  resolve(review({parents: ["/stale"]}));
  await h.panel.settled();
  assert.doesNotMatch(h.text(), /stale/);
  assert.equal(h.el("save").disabled, true);
  assert.equal(h.saves.length, 0);
});

test("a changed catalog, a mismatched proof or a failed save cannot reuse an approval", async () => {
  for (const extra of [{repo: 4}, {token: null}, {entries: []}, {parents: []}, {entries: [{...row, path: "/other"}]}]) {
    const h = harness(() => review(extra));
    await h.click();
    assert.equal(h.el("save").disabled, true);
    assert.equal(h.calls[0].signal.aborted, true);
  }
  const h = harness(request => {
    if (request.kind === "confirm") throw Error("PRIVATE OUTPUT");
    return review();
  });
  await h.click();
  await h.click("save");
  assert.doesNotMatch(h.text(), /PRIVATE/);
  assert.equal(h.el("save").disabled, true);
  await h.click("check");
  h.state.revision++;
  await h.click("save");
  assert.equal(h.calls.length, 3);
  assert.equal(h.saves.length, 0);
});

test("a pending explicit save cannot be double-submitted or interrupted by closing the panel", async () => {
  let finish;
  const h = harness(request => request.kind === "preview" ? review() : new Promise(resolve => { finish = resolve; }));
  await h.click();
  h.el("save").click();
  h.dialog().oncancel({preventDefault() {}});
  h.el("save").click();
  assert.ok(h.dialog());
  assert.equal(h.calls.length, 2);
  assert.equal(h.calls[1].signal.aborted, false);
  finish(review({workspace: {...h.state, revision: 4, entries: [{...main, tracking: "on"}]}}));
  await h.panel.settled();
  assert.equal(h.saves.length, 1);
  assert.equal(h.dialog(), undefined);
});

test("the packaged bridge revokes a closed preview by its own generation even after delivery", async () => {
  const records = [];
  const window = { __TAURI_INTERNALS__: { invoke: async (name, args = {}) => {
    records.push([name, args.session, args.generation, args.panel]);
    return name === "catalog" ? {key: "primary"} : review();
  }}};
  vm.runInNewContext(readFileSync(join(__dirname, "../../src/bridge.js"), "utf8"), { window });
  await window.sg.info();
  const h = harness((request, state, signal) => window.sg.track(request, signal));
  await h.click();
  await h.click("check");
  await h.click("close");
  assert.deepEqual(records.slice(1), [
    ["track_family", "primary", 1, undefined], ["stop_review", "primary", 1, "tracking"],
    ["track_family", "primary", 2, undefined], ["stop_review", "primary", 2, "tracking"],
  ]);
});
