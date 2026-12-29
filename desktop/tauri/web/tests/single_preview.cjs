const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["columns", "quicklook", "log_preview", "statistics", "revision"]
  .map(name => fs.readFileSync(path.join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({LogPreview, LogColumns, ChangedFiles, RevisionPanel})");
const sha = "a".repeat(40), other = "b".repeat(40);

function setup() {
  const handlers = {};
  const listen = (name, callback) => { handlers[name] = callback; };
  const grid = {addEventListener: listen, closest: () => null, focus() {}};
  const log = {
    repo: {id: 0, identity:"first-checkout", available:true}, active:0, selected:new Set([sha]),
    rows: [{sha}, {sha:other}], snapshot:"snapshot", scope:"HEAD", revision:2, branch:"main", head:sha,
  };
  const window = {addEventListener:listen, setTimeout, clearTimeout, sg:{}};
  const document = {activeElement:grid, addEventListener:listen, querySelector:() => null,
    createElement: () => ({dataset:{}})};
  const context = {AbortController, window, document, performance, reads:0};
  const api = script.runInNewContext(context);
  function press(name, values = {}) {
    let stopped = false;
    handlers[name]({key:" ", code:"Space", target:grid, preventDefault() { stopped = true; }, ...values});
    return stopped;
  }
  return {api, context, log, grid, press};
}

test("single Space uses Details without multi authority and preserves keyboard focus", async () => {
  const {api, context, log, grid, press} = setup();
  const calls = [];
  const revision = {openFromLog: mode => calls.push(mode), previewReady: async () => {},
    matchesPreview: () => true, closePreview: () => calls.push("closed")};
  const viewer = new api.LogPreview(log, grid, revision, null, () => false, false);
  for (const options of [{isComposing:true}, {keyCode:229}, {target:{}}, {ctrlKey:true}]) {
    assert.equal(press("keydown", options), false);
  }
  log.selected.add(other);
  assert.equal(press("keydown"), false);
  viewer.pin();
  await viewer.settled();
  assert.deepEqual(calls, []);
  log.selected.delete(other);
  assert(press("keydown") && press("keyup"));
  await viewer.settled();
  log.selected = new Set([other]);
  log.active = 1;
  viewer.refresh();
  assert.deepEqual(calls, ["pinned"]);
  assert.equal(context.document.activeElement, grid);
  assert(press("keydown", {key:"Escape", code:"Escape"}));
  assert.deepEqual(calls, ["pinned", "closed"]);
  viewer.pin();
  await viewer.settled();
  log.repo = {...log.repo, identity:"different-checkout"};
  viewer.refresh();
  assert.deepEqual(calls, ["pinned", "closed", "pinned", "closed"]);
});

test("ordinary context menu offers one current commit, never a stale or multi selection", () => {
  const {api, log, grid} = setup();
  let pins = 0;
  const actions = {rows: [], replaceChildren() { this.rows = []; },
    append(button) { this.rows.push(button); }, close() {}};
  const columns = Object.assign(Object.create(api.LogColumns.prototype), {
    history: log, actions, grid, status:{}, popup() {},
    host: {workspace:() => null, composing:() => false, pinSingleOnly:true, pinChangedFiles() { pins++; }},
  });
  const menu = () => {
    columns.openCopy({type:"contextmenu"});
    return actions.rows.find(r => r.id === "pin-changed-files");
  };
  menu().onclick();
  const old = menu();
  log.selected.add(other);
  old.onclick();
  assert.equal(pins, 1);
  assert.equal(menu(), undefined);
  columns.host.pinSingleOnly = false;
  assert(menu(), "the trial keeps its multi-commit action");
});

test("ordinary Table counts are local, lazy and stay indexed to the original first-parent list", () => {
  const {api, context} = setup();
  context.changeLabel = path => path.replaceAll("\n", "\\u000a");
  const details = {sha, parents:[other, "c".repeat(40)],
    files:[{path:"경로/one.txt",status:"A"}, {path:"image\npath",status:"M"}]};
  let calls = 0;
  context.displayedPatchCounts = data => {
    assert.equal(data, details);
    calls++;
    return [{added:3,removed:0}, {added:null,removed:null}];
  };
  const view = Object.assign(Object.create(api.ChangedFiles.prototype), {
    context: {available:false, displayedCounts:true, preference:{}, details, list:{dataset:{}}},
    status:{}, controls:{querySelectorAll:() => []}, parent:{}, retry:{}, render() {},
  });
  view.show("tree");
  view.show("list");
  assert.equal(calls, 0);
  view.show("table");
  assert.equal(calls, 1);
  assert.match(view.status.textContent, /Patch lines.*parent 1/);
  assert.equal(view.parent.hidden, true);
  assert.equal(view.patchRows[0].removed, 0);
  assert.equal(view.patchRows[1].added, null);
  assert.equal(view.patchRows[1].index, 1);
  assert.equal(view.patchRows[1].label, "image\\u000apath");
  view.show("tree");
  view.show("table");
  assert.equal(calls, 1);
});

test("the lower path is a display witness only, verified against the same Details row before jumping", async () => {
  for (const scenario of ["match", "wrong status", "wrong path", "wrong index", "same SHA other source"]) {
    const {api, context, log} = setup();
    const jumps = [], requests = [];
    const name = "folder/별빛.txt";
    context.window.sg.revision = async (_, request) => {
      requests.push({...request});
      if (scenario === "same SHA other source") log.repo = {...log.repo, identity:"other"};
      return {kind:"details",ticket:"issued",repo:0,selection:sha,scope:"HEAD",
        details:{sha,verified:false,files:[{path:name,status:"M"}]}};
    };
    log.offset = 100;
    const panel = Object.assign(Object.create(api.RevisionPanel.prototype), {
      log, displayedCounts:true, generation:0, dialog:{showModal() { this.open=true; }},
      area:{}, path:{}, alert:{}, source:{}, status:{}, reset() {},
      showDetails() { this.changed = {reveal:i => jumps.push(i)}; },
    });
    panel.openChangedFile(other, 0, name, "M");
    assert.equal(requests.length, 0);
    panel.openChangedFile(sha, scenario === "wrong index" ? 1 : 0,
      scenario === "wrong path" ? "different.txt" : name, scenario === "wrong status" ? "D" : "M");
    await panel.pending;
    assert.deepEqual(requests, [{kind:"open", mode:"details", offset:100, row:0}]);
    assert.deepEqual(jumps, scenario === "match" ? [0] : [], scenario);
  }
});
