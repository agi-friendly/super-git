const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["history", "links"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({ LinkedWork, linkSource, linkMatches })");
const { linkSource, linkMatches } = script.runInNewContext();
const sha = "1".repeat(40);

function history() {
  return {
    repo: { id: 7, name: "<script>" }, scope: "HEAD", snapshot: "native",
    active: 105, offset: 900, rows: Array.from({length: 106}, () => ({ sha })),
    selected: new Set([sha]),
  };
}

test("send a precise native page row only for a single current selection", () => {
  const log = history();
  const selection = linkSource(log);
  assert.equal(selection.row.offset, 1000);
  assert.equal(selection.row.row, 5);
  assert.deepEqual(Object.keys(selection.row), ["offset", "row"]);
  for (const change of [{ busy: true }, { error: "unverified" }, { active: -1 }, { repo: null },
    { selected: new Set([sha, "2"]) }, { selected: new Set(["other"]) }]) {
    assert.equal(linkSource({...log, ...change}), null);
  }
});

test("name lookup normalizes the query but trusts only native membership", () => {
  const other = { name: "한글 one", members: [{sha, current: false}] };
  const current = { name: "한글 two", members: [{sha, current: true}] };
  const groups = [other, current];
  const matches = linkMatches(groups, "한글".normalize("NFD"));
  assert.equal(matches[0], current);
  assert.equal(groups[0], other);
  assert.equal(linkMatches(groups, sha).length, 0);
});

function panel(send) {
  const ids = new Map(), errors = [];
  let opened = 0;
  function node() {
    return {
      set id(key) { ids.set(key, this); },
      children: [], dataset: {},
      append(...nodes) { this.children.push(...nodes); },
      replaceChildren(...nodes) { this.children = nodes; },
      setAttribute() {}, addEventListener() {}, focus() {},
      showModal() { this.open = true; },
      close() { this.open = false; },
      querySelectorAll() { return []; },
      set innerHTML(_) { assert.fail("Never render a saved name or commit as markup"); },
    };
  }
  const document = { createElement: node, body: node(), getElementById: key => ids.get(key) };
  const { LinkedWork } = script.runInNewContext({ document, ui: node, AbortController,
    showFailure: message => errors.push(message) });
  const log = history();
  const controller = new LinkedWork(log, send, async () => { opened++; });
  return { controller, log, errors, opened: () => opened, el: id => ids.get("links-" + id) };
}

const reply = { revision: 10, pending: null, groups: [] };
const group = {
  name: "<script>", id: "group",
  members: [7, 8].map(repo => ({ id: String(repo), source: "<script>", repo,
    scope: "HEAD", sha, current: repo === 7, here: repo === 7 })),
};

test("a late list cannot mark another selection after switching to the same SHA in another repo", async () => {
  let release;
  const calls = [];
  const { controller, log, el } = panel((request, signal) => {
    calls.push({ request, signal });
    return new Promise(resolve => { release = resolve; });
  });
  controller.mark();
  log.repo.id++;
  controller.refresh();
  release(reply);
  await controller.settled();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].request.kind, "list");
  assert.ok(calls[0].signal.aborted);
  assert.equal(el("dialog").open, false);
});

test("mark uses the current native revision and does not invent success after failed save", async () => {
  const calls = [];
  const { controller, el, opened } = panel(async request => {
    calls.push(request);
    if (request.kind === "mark") throw "Save failed";
    return reply;
  });
  controller.open();
  await controller.settled();
  el("mark").onclick();
  await controller.settled();
  assert.equal(calls.length, 2);
  assert.deepEqual(JSON.parse(JSON.stringify(calls[1])), { kind: "mark", revision: 10, row: { offset: 1000, row: 5 } });
  assert.equal(el("alert").textContent, "Save failed");
  assert.equal(opened(), 0);
});

test("Open sends only stable IDs, and failed delivery cannot invent a jump", async () => {
  for (const cancel of [true, false]) {
    let resolve, reject;
    const calls = [];
    const { controller, el, opened, errors } = panel(async request => {
      calls.push(request);
      if (request.kind === "list") return {...reply,groups:[group]};
      return new Promise((accept, decline) => { resolve = accept; reject = decline; });
    });
    controller.open();
    await controller.settled();
    const card = el("members").children.find(node => node.dataset.linkRepo === "8");
    card.children.find(node => node.dataset.linkOpen).onclick();
    assert.deepEqual(JSON.parse(JSON.stringify(calls[1])), {kind:"open", revision:10, group:"group", member:"8"});
    if (cancel) {
      controller.close();
      reject("Late");
    } else resolve(reply);
    await controller.settled();
    assert.equal(opened(), Number(!cancel));
    assert.deepEqual(errors, []);
  }
});

test("Close cannot discard a committed navigation waiting on its reply", async () => {
  let finish;
  const {controller, el, opened} = panel(async request => {
    if (request.kind === "list") return {...reply, groups:[group]};
    return new Promise(ok => { finish = ok; });
  });
  controller.open();
  await controller.settled();
  const card = el("members").children.find(node => node.dataset.linkRepo === "8");
  card.children.find(node => node.dataset.linkOpen).onclick();
  assert.equal(el("close").disabled, true);
  controller.close();
  assert.equal(el("dialog").open, true);
  finish(reply);
  await controller.settled();
  assert.equal(opened(), 1);
  assert.equal(el("dialog").open, false);
});
