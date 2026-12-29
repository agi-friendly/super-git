// Delayed replies and detached UI controls are easier to exercise here
// than in the packaged check, which compares the visible page to Git.
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["manager", "app", "bookmarks", "primary_logs"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({ PrimaryLogs, launchPrimaryLogs })");
const item = {
  id: 4, name: "Example", path: "/fixture/별빛 정원", head: "a".repeat(40),
  branch: "main", slots: [
    { name: "<garden>", locked: false },
    { name: "offline", locked: true },
  ],
};
const commit = { subject: "<script>", author: "Sky", sha: item.head, date: "2026-01-01", committed_at: "UTC" };
const page = { item, mode: "indexed", ticket: "one", remainingMs: 300_000, offset: 0, total: null, commits: [commit], more: true };
const large = { ...item, id: 0 };
const offer = { item: large, total: 10_100, token: "full-check", remainingMs: 300_000 };
const paged = { ...page, item: large, mode: "paged" };

function harness() {
  const calls = [];
  const responses = [];
  let tick = 0, wall = 0, serial = 0;
  const timers = new Map();
  const events = {};
  const addEventListener = (type, handler) => { events[type] = handler; };
  const sg = {
    organize(revision, request) {
      calls.push(JSON.parse(JSON.stringify({ revision, ...request })));
      return responses.shift()();
    },
    async dismiss() { calls.push("dismiss"); },
  };
  function node() {
    return {
      children: [], classList: {add() {}}, attributes: {},
      setAttribute(name, value) { this.attributes[name] = value; },
      append(...items) { this.children.push(...items); },
      replaceChildren(...items) { this.children = items; },
      contains(target) { return this === target || this.children.some(child => child.contains(target)); },
      focus() { document.activeElement = this; },
      click() { if (!this.disabled) this.onclick(); },
      insertCell() { const cell = node(); this.children.push(cell); return cell; },
      get cells() { return this.children; },
      createTHead() { return this.insertCell(); }, createTBody() { return this.insertCell(); },
      insertRow() { return this.insertCell(); },
      querySelector(query) {
        if (query.split(", ").some(x => x === "#" + this.id ||
            (x.startsWith(".") && this.className?.split(" ").includes(x.slice(1))))) return this;
        for (const child of this.children) {
          const match = child.querySelector(query);
          if (match) return match;
        }
      },
    };
  }
  const root = node();
  const document = {
    createElement: node, querySelector: node, addEventListener,
    getElementById: id => id === "manager" ? root : node(),
  };
  const window = {
    sg, addEventListener,
    setTimeout(fn, ms) { timers.set(++serial, { fn, at: tick + ms }); return serial; },
    clearTimeout(id) { timers.delete(id); },
  };
  function advance(ms, runTimers = true) {
    tick += ms;
    wall += ms;
    if (runTimers) for (const [id, {fn, at}] of [...timers]) {
      if (at <= tick && timers.delete(id)) fn();
    }
  }
  const { PrimaryLogs, launchPrimaryLogs } = script.runInNewContext({
    document, window, Date: { now: () => wall }, performance: { now: () => tick },
  });
  const find = selector => root.querySelector(selector);
  const reply = (primary = {}, revision = 1) => responses.push(() => ({
    workspace: { revision }, proposal: null, primary: { saved: [], review: null, log: null, ...primary },
  }));
  return { calls, responses, document, root, find, reply, advance, events, timers,
    sleep: ms => { wall += ms; }, start: large => new PrimaryLogs(1, large), launchPrimaryLogs };
}

test("the main-only controls need their own primary practice workspace", async () => {
  const h = harness();
  const info = { practice: true, primary_logs: true, workspace: { revision: 1 } };
  for (const invalid of [{ practice: false }, { secondary: true }, { primary_logs: false }, { workspace: null }]) {
    await assert.rejects(h.launchPrimaryLogs({ ...info, ...invalid }));
  }
  for (const flag of ["sample_changes", "workspace_changes", "workspace_candidate", "workspace_writer",
      "sealed_changes", "sealed_restart", "bookmarks", "native_signals", "fetch_review", "fetch_example",
      "patch_export", "selected_files", "selected_example", "file_statistics", "scan_available",
      "direct_finder", "worktree_heads", "manager_branches"]) {
    await assert.rejects(h.launchPrimaryLogs({ ...info, [flag]: true }));
  }
  assert.deepEqual(h.calls, []);
});

test("review and restart show only unverified admin names and the lock marker", async () => {
  const h = harness();
  const privateData = {
    ...item, slots: [
      { name: "<garden>", locked: false, path: "/other/opaque" },
      { name: "offline", locked: true, reason: "Offline storage" },
    ],
  };
  h.reply();
  const app = h.start();
  await app.settled;
  h.reply({ review: { item: privateData, token: "review" } });
  h.find("#primary-pick").click();
  await app.settled;
  const checkCard = card => {
    const rows = card.children.filter(node => node.className?.includes("primary-warning"));
    assert.deepEqual(rows.map(row => row.textContent), ["<garden> · Unverified", "offline · Unverified · Lock marker"]);
    assert.ok(rows.every(row => !row.children.length && !row.onclick && !row.innerHTML && !row.title));
    assert.doesNotMatch(JSON.stringify(card), /other\/opaque|Offline storage/);
  };
  checkCard(h.find(".primary-summary"));
  assert.equal(h.find("#primary-register").textContent, "Register Main Only");
  h.reply({ saved: [privateData] });
  await h.start().settled;
  checkCard(h.find(".primary-summary"));
  assert.equal(h.find("#primary-register"), undefined);
  assert.equal(h.find("#primary-open-4").attributes["aria-current"], undefined);
  assert.deepEqual(h.calls.map(call => call.action.kind), ["list", "pick", "list"]);
});

test("cancel discards the prior token and only the reviewed registration updates the revision", async () => {
  const h = harness();
  h.reply();
  const app = h.start();
  await app.settled;
  h.reply({ review: { item, token: "first" } });
  h.find("#primary-pick").click();
  await app.settled;
  const stale = h.find("#primary-register");
  h.find("#primary-cancel").click();
  await app.settled;
  h.reply({ review: { item, token: "fresh" } });
  h.find("#primary-pick").click();
  await app.settled;
  stale.click();
  h.reply({ saved: [item] }, 2);
  h.find("#primary-register").click();
  assert.equal(h.find("#primary-cancel"), undefined);
  await app.settled;
  h.reply({ saved: [item], log: page }, 2);
  h.find("#primary-open-4").click();
  await app.settled;
  const primary = (action, revision = 1) => ({ revision, kind: "primary", action });
  assert.deepEqual(h.calls, [
    primary({ kind: "list" }), primary({ kind: "pick" }), "dismiss", primary({ kind: "pick" }),
    primary({ kind: "register", token: "fresh" }), primary({ kind: "open", id: 4 }, 2),
  ]);
  const list = h.find(".primary-list");
  assert.equal(h.find("#primary-open-4").attributes["aria-current"], "true");
  assert.equal(h.document.activeElement, list);
  assert.equal(list.children[0].children[1].children[0].cells[0].textContent, "<script>");
});

test("a late read after dismissal cannot replace a newer HEAD or issue stale page actions", async () => {
  const h = harness();
  h.reply({ saved: [item] });
  const app = h.start();
  await app.settled;
  let finish;
  h.responses.push(() => new Promise(resolve => { finish = resolve; }));
  h.find("#primary-open-4").click();
  const pending = app.settled;
  h.find("#primary-cancel").click();
  await app.settled;
  h.reply({ saved: [item], log: { ...page, ticket: "second", more: false } });
  h.find("#primary-open-4").click();
  await app.settled;
  finish({ workspace: { revision: 99 }, primary: { saved: [item], log: page } });
  await pending;
  assert.ok(h.find("#primary-next").disabled);
  assert.equal(h.find("#primary-pick"), undefined);
  assert.equal(h.calls.length, 4);
});

test("only current tickets can page, stale failures leave no visible log or retry authority", async () => {
  const h = harness();
  h.reply({ saved: [item] });
  const app = h.start();
  await app.settled;
  h.reply({ saved: [item], log: page });
  h.find("#primary-open-4").click();
  await app.settled;
  const list = h.find(".primary-list");
  const right = { key: "ArrowRight", preventDefault() {} };
  for (const guard of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }, { ctrlKey: true }]) {
    list.onkeydown({ ...right, ...guard });
  }
  assert.equal(h.calls.length, 2);
  h.reply({ saved: [item], log: { ...page, ticket: "two", offset: 100, total: 101, more: false } });
  list.onkeydown(right);
  await app.settled;
  assert.ok(h.find("#primary-next").disabled);
  list.onkeydown(right);
  h.responses.push(() => { throw "HEAD changed."; });
  h.find("#primary-first").click();
  await app.settled;
  assert.deepEqual(h.calls.slice(2).map(call => call.action), [
    { kind: "page", ticket: "one", direction: "next" },
    { kind: "page", ticket: "two", direction: "first" },
  ]);
  assert.equal(h.find(".mgr-alert").textContent, "HEAD changed.");
  assert.equal(h.find(".primary-list"), undefined);
  assert.equal(h.find("#primary-first"), undefined);
  assert.ok(h.find("#primary-open-4"));
  assert.equal(h.find("#primary-open-4").attributes["aria-current"], undefined);
  assert.equal(h.timers.size, 0);
});

async function openHistory(remainingMs = 300_000) {
  const h = harness();
  h.reply({ saved: [item] });
  const app = h.start();
  await app.settled;
  h.reply({ saved: [item], log: { ...page, remainingMs } });
  h.find("#primary-open-4").click();
  await app.settled;
  return { h, app };
}

test("Close History and Escape revoke only this opening and require explicit Open HEAD", async () => {
  const { h, app } = await openHistory(100);
  const stale = h.find("#primary-next");
  const close = h.find("#primary-close");
  assert.equal(close.textContent, "Close History");
  for (const guard of [{ isComposing: true }, { keyCode: 229 }, { repeat: true }]) {
    h.root.onkeydown({ key: "Escape", ...guard });
  }
  assert.equal(h.calls.length, 2);
  close.click();
  assert.equal(h.find(".primary-list"), undefined);
  await app.settled;
  assert.equal(h.calls.at(-1), "dismiss");
  assert.equal(app.remainingMs, 0);
  assert.equal(h.timers.size, 0);
  assert.equal(h.find(".primary-summary").children[0].textContent, item.name);
  assert.equal(h.find("#primary-open-4").attributes["aria-current"], undefined);
  h.reply({ saved: [item], log: { ...page, ticket: "new" } });
  h.find("#primary-open-4").click();
  await app.settled;
  stale.click();
  close.click();
  h.advance(100);
  assert.ok(h.find(".primary-list"));
  assert.equal(h.calls.length, 4);
  h.root.onkeydown({ key: "Escape" });
  await app.settled;
  assert.equal(h.calls.at(-1), "dismiss");
  assert.equal(h.find(".primary-list"), undefined);
});

test("paging never renews the deadline, while a shorter host deadline takes precedence", async () => {
  for (const [remainingMs, expected] of [[300_000, 90], [5, 5]]) {
    const { h, app } = await openHistory(100);
    h.advance(10);
    h.reply({ saved: [item], log: { ...page, ticket: "two", remainingMs, offset: 100 } });
    h.find("#primary-next").click();
    await app.settled;
    assert.equal(app.remainingMs, expected);
    h.advance(expected - 1);
    assert.ok(h.find(".primary-list"));
    h.advance(1);
    assert.equal(h.find(".primary-list"), undefined);
    await app.settled;
    assert.match(h.find(".mgr-alert").textContent, /expired.*Open HEAD/);
    assert.equal(h.calls.at(-1), "dismiss");
    assert.equal(h.timers.size, 0);
  }
});

test("wake and delayed timers cannot expose expired pages, spend tickets or steal focus", async () => {
  for (const trigger of ["visibilitychange", "pageshow", "click"]) {
    const { h, app } = await openHistory(100);
    const outside = h.document.createElement("input");
    outside.focus();
    const old = h.find("#primary-next");
    h.sleep(100);
    if (trigger === "click") old.click();
    else h.events[trigger]();
    await app.settled;
    old.click();
    assert.equal(h.document.activeElement, outside);
    assert.equal(h.find(".primary-list"), undefined);
    assert.ok(h.find("#primary-open-4"));
    assert.equal(h.calls.length, 3);
    assert.equal(h.calls.at(-1), "dismiss");
  }
});

test("expiry in flight drops even a successful page arriving before a suspended timer", async () => {
  for (const runTimers of [true, false]) {
    const { h, app } = await openHistory(100);
    let finish;
    h.responses.push(() => new Promise(resolve => { finish = resolve; }));
    h.find("#primary-next").click();
    const pending = app.settled;
    h.advance(100, runTimers);
    finish({ workspace: { revision: 99 }, primary: { saved: [item], log: { ...page, ticket: "late" } } });
    await pending;
    await app.settled;
    assert.equal(h.calls.at(-1), "dismiss");
    assert.equal(h.find(".primary-list"), undefined);
    assert.equal(h.timers.size, 0);
    h.reply({ saved: [item], log: { ...page, ticket: "fresh" } });
    h.find("#primary-open-4").click();
    await app.settled;
    assert.equal(h.calls.at(-1).revision, 1);
    assert.ok(h.find(".primary-list"));
  }
});

test("invalid host lifetime never displays commits or creates a local fallback lease", async () => {
  for (const ms of [0, -1, 300_001, 0.5, null, "100", NaN]) {
    const { h, app } = await openHistory(ms);
    assert.equal(h.find(".primary-list"), undefined);
    assert.equal(h.calls.at(-1), "dismiss");
    assert.equal(app.remainingMs, 0);
    assert.equal(h.timers.size, 0);
    assert.match(h.find(".mgr-alert").textContent, /lifetime/);
  }
});

async function openLarge(result = { offer }, largeRole = true) {
  const h = harness();
  h.reply({ saved: [large] });
  const app = h.start(largeRole);
  await app.settled;
  h.reply({ saved: [large], ...result });
  h.find("#primary-open-0").click();
  await app.settled;
  return { h, app };
}

test("larger verified history needs a fresh explicit choice each time, even after cancel or close", async () => {
  const { h, app } = await openLarge();
  const oldChoice = h.find("#primary-paged");
  assert.equal(oldChoice.textContent, "Read 100 at a time");
  assert.match(JSON.stringify(h.find(".mgr-panel")), /Over 10,000 commits.*10,100 commits.*128 MiB/);
  assert.equal(h.find("#primary-open-0").disabled, true);
  assert.equal(h.find(".primary-list"), undefined);
  assert.equal(app.remainingMs, 300_000);
  h.root.onkeydown({ key: "Escape", isComposing: true });
  assert.equal(h.calls.length, 2);
  h.root.onkeydown({ key: "Escape" });
  await app.settled;
  assert.equal(app.remainingMs, 0);
  assert.equal(h.timers.size, 0);
  h.reply({ saved: [large], offer: { ...offer, token: "fresh" } });
  h.find("#primary-open-0").click();
  await app.settled;
  oldChoice.click();
  const read = h.find("#primary-paged");
  h.reply({ saved: [large], log: paged });
  read.click();
  read.click();
  await app.settled;
  assert.equal(h.document.activeElement, h.find(".primary-list"));
  assert.match(h.find(".primary-read-mode").textContent, /Full verification on every page/);
  h.advance(12);
  h.reply({ saved: [large], log: { ...paged, offset: 100, ticket: "two" } });
  h.find("#primary-next").click();
  await app.settled;
  assert.equal(app.remainingMs, 300_000 - 12);
  h.find("#primary-close").click();
  await app.settled;
  h.reply({ saved: [large], offer });
  h.find("#primary-open-0").click();
  await app.settled;
  read.click();
  assert.ok(h.find("#primary-paged"));
  assert.equal(h.find(".primary-list"), undefined);
  assert.deepEqual(h.calls.map(call => call.action ?? call), [
    { kind: "list" }, { kind: "open", id: 0 }, "dismiss", { kind: "open", id: 0 },
    { kind: "paged", token: "fresh" }, { kind: "page", ticket: "one", direction: "next" },
    "dismiss", { kind: "open", id: 0 },
  ]);
});

test("neither a failure nor a malformed or out-of-scope response can offer or start a slower read", async () => {
  for (const [result, role] of [
    [{}, true], [{ offer }, false], [{ log: paged }, true], [{ log: paged }, false],
    [{ offer, log: paged }, true], [{ offer, review: { item, token: "wrong" } }, true],
    ...[{ total: 10_000 }, { total: 10_000.5 }, { token: "" }, { item },
      { item: { ...large, path: "/other" } }, { item: { ...large, head: "b".repeat(40) } },
      { item: { ...large, branch: "other" } }].map(changes => [{ offer: { ...offer, ...changes } }, true]),
  ]) {
    const { h } = await openLarge(result, role);
    assert.ok(h.find(".mgr-alert"));
    assert.match(JSON.stringify(h.find(".mgr-panel")), /128 MiB.*Open HEAD/);
    assert.equal(h.find("#primary-paged, .primary-list, #primary-register"), undefined);
    assert.equal(h.calls.length, 2);
  }
});

test("a revoked slow read cannot publish late rows or replace a newer offer", async () => {
  const { h, app } = await openLarge();
  let finish;
  h.responses.push(() => new Promise(resolve => { finish = resolve; }));
  h.find("#primary-paged").click();
  const pending = app.settled;
  h.find("#primary-cancel").click();
  await app.settled;
  h.reply({ saved: [large], offer: { ...offer, token: "second" } });
  h.find("#primary-open-0").click();
  await app.settled;
  finish({ workspace: { revision: 99 }, primary: { saved: [large], log: paged } });
  await pending;
  assert.equal(app.remainingMs, 300_000);
  assert.equal(h.timers.size, 1);
  assert.equal(h.find(".primary-list"), undefined);
  h.responses.push(() => { throw "Object store exceeds 128 MiB."; });
  h.find("#primary-paged").click();
  await app.settled;
  assert.deepEqual(h.calls.at(-1), { revision: 1, kind: "primary", action: { kind: "paged", token: "second" } });
  assert.equal(h.find(".mgr-alert").textContent, "Object store exceeds 128 MiB.");
  assert.equal(h.find("#primary-paged, .primary-list"), undefined);
  assert.equal(h.find("#primary-open-0").disabled, false);
});

test("paged reads never accept an offer in place of a page or switch modes mid-session", async () => {
  for (const result of [{ offer }, { log: { ...paged, mode: "indexed" } }]) {
    const { h, app } = await openLarge();
    h.reply({ saved: [large], log: paged });
    h.find("#primary-paged").click();
    await app.settled;
    h.reply({ saved: [large], ...result });
    h.find("#primary-next").click();
    await app.settled;
    assert.ok(h.find(".mgr-alert"));
    assert.equal(h.find("#primary-paged, .primary-list"), undefined);
    assert.equal(app.remainingMs, 0);
    assert.equal(h.timers.size, 0);
  }
});

test("inactive offers expire on the native deadline, including wake and clicks before deferred timers", async () => {
  for (const trigger of ["timer", "pageshow", "visibilitychange", "click"]) {
    const { h, app } = await openLarge({ offer: { ...offer, remainingMs: 25 } });
    const choice = h.find("#primary-paged");
    h.advance(24);
    assert.equal(app.remainingMs, 1);
    assert.equal(h.find("#primary-paged"), choice);
    if (trigger === "timer") h.advance(1);
    else {
      h.sleep(1);
      if (trigger === "click") choice.click();
      else h.events[trigger]();
    }
    await app.settled;
    choice.click();
    assert.equal(h.find("#primary-paged, .primary-list"), undefined);
    assert.match(h.find(".mgr-alert").textContent, /expired.*Open HEAD/);
    assert.deepEqual(h.calls.map(call => call.action?.kind ?? call), ["list", "open", "dismiss"]);
    assert.equal(app.remainingMs, 0);
    assert.equal(h.timers.size, 0);
  }
});

test("an invalid offer lifetime never exposes the slower read", async () => {
  for (const remainingMs of [undefined, null, -1, 0, 0.5, "100", 300_001]) {
    const { h, app } = await openLarge({ offer: { ...offer, remainingMs } });
    assert.equal(h.find("#primary-paged"), undefined);
    assert.equal(h.calls.at(-1), "dismiss");
    assert.equal(app.remainingMs, 0);
    assert.match(h.find(".mgr-alert").textContent, /lifetime/);
  }
});

test("accepting a paged offer cannot restart its timer or publish a late first page", async () => {
  for (const late of [false, true]) {
    const { h, app } = await openLarge({ offer: { ...offer, remainingMs: 100 } });
    h.advance(90);
    let finish;
    h.responses.push(() => new Promise(resolve => { finish = resolve; }));
    h.find("#primary-paged").click();
    const pending = app.settled;
    h.advance(late ? 10 : 9, false);
    finish({ workspace: { revision: 1 }, primary: { saved: [large], log: paged } });
    await pending;
    if (!late) {
      assert.ok(h.find(".primary-list"));
      assert.equal(app.remainingMs, 1);
      h.advance(1);
    }
    await app.settled;
    assert.equal(h.find(".primary-list, #primary-paged"), undefined);
    assert.equal(h.calls.at(-1), "dismiss");
    assert.equal(h.timers.size, 0);
  }
});
