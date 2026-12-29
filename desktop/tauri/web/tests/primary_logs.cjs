// Delayed replies and detached UI controls are easier to exercise here
// than in the packaged check, which compares the visible page to Git.
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["manager", "app", "bookmarks", "primary_logs", "main_only"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\n({ PrimaryLogs, launchPrimaryLogs, MainOnly, canReadMain, mainReply, LogApp })");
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
      showModal() { this.open = true; }, close() { this.open = false; },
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
    body: root, createElement: node, querySelector: query => root.querySelector(query) || (query === "dialog[open]" ? null : node()), addEventListener,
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
  const { PrimaryLogs, launchPrimaryLogs, MainOnly, canReadMain, mainReply, LogApp } = script.runInNewContext({
    document, window, Date: { now: () => wall }, performance: { now: () => tick },
  });
  const find = selector => root.querySelector(selector);
  const reply = (primary = {}, revision = 1) => responses.push(() => ({
    workspace: { revision }, proposal: null, primary: { saved: [], review: null, log: null, ...primary },
  }));
  function direct(dismiss = sg.dismiss, allowOnce = false) {
    return new MainOnly(action => {
      calls.push(JSON.parse(JSON.stringify(action)));
      return Promise.resolve().then(responses.shift());
    }, dismiss, allowOnce);
  }
  const host = state => LogApp.prototype.managerHost.call(state);
  return { calls, responses, document, root, find, reply, advance, events, timers, direct, MainOnly, canReadMain, mainReply, host,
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

// The normal Organizer must start from native selection, even after
// restarting. It cannot spend a synthetic grant or a saved path as a request.
const emptyMain = { saved: null, review: null, offer: null, log: null };
const mainRecord = { ...emptyMain, saved: item };
const initialMain = { ...mainRecord, log: { ...page, total: 1, more: false } };

async function mainDialog(first = emptyMain, dismiss) {
  const h = harness();
  const app = h.direct(dismiss);
  const trigger = h.document.createElement("button");
  trigger.isConnected = true;
  h.responses.push(() => first);
  app.open(trigger);
  await app.settled;
  return {h, app, trigger};
}

test("only the ordinary primary Organizer with a native grant may show Read Main Only", () => {
  const {canReadMain} = harness();
  const ordinary = {workspace: {}, direct_main: true};
  assert.equal(canReadMain(ordinary), true);
  for (const flag of ["secondary", "practice", "primary_logs", "sealed_changes", "manager_branches",
      "selected_example", "fetch_example", "workspace_writer"]) {
    assert.equal(canReadMain({...ordinary, [flag]:true}), false);
  }
  assert.equal(canReadMain({workspace:{}}), false);
  assert.equal(canReadMain({direct_main:true}), false);
});

test("native cancellation stays local, registration submits only the review token and does not race Close", async () => {
  const {h, app, trigger} = await mainDialog();
  h.responses.push(() => emptyMain, () => ({...emptyMain, review:{item, token:"review", remainingMs:300_000}}), () => initialMain);
  const stale = h.find("#main-only-pick");
  stale.click();
  await app.settled;
  assert.equal(h.find(".primary-summary"), undefined);
  stale.click();
  h.find("#main-only-pick").click();
  await app.settled;
  assert.equal(h.find(".mgr-path").textContent, item.path);
  const register = h.find("#main-only-register");
  register.click();
  register.click();
  app.close();
  assert.equal(app.active, true);
  await app.settled;
  assert.equal(h.find(".primary-list"), h.document.activeElement);
  assert.equal(h.find("#main-only-next").disabled, true);
  assert.deepEqual(h.calls, [{kind:"list"}, {kind:"pick"}, {kind:"pick"}, {kind:"register", token:"review"}]);
  app.close();
  await app.settled;
  assert.equal(app.active, false);
  assert.equal(h.document.activeElement, trigger);
  assert.equal(h.find(".primary-list"), undefined);
});

test("saved entry does not grant a page or an arbitrary path, and forgetting sends no Git request", async () => {
  const {h, app} = await mainDialog(mainRecord);
  assert.equal(h.find("#main-only-pick").textContent, "Reopen Main Folder…");
  assert.equal(h.find(".primary-list"), undefined);
  h.responses.push(() => emptyMain);
  h.find("#main-only-forget").click();
  app.close();
  await app.settled;
  assert.equal(h.find(".primary-summary"), undefined);
  assert.deepEqual(h.calls, [{kind:"list"}, {kind:"forget"}]);
});

test("ordinary close invalidates a pending pick and a later reply cannot overwrite a new registration", async () => {
  const {h, app, trigger} = await mainDialog(mainRecord);
  let finish;
  h.responses.push(() => new Promise(resolve => {finish = resolve;}));
  h.find("#main-only-pick").click();
  await Promise.resolve();
  const late = app.settled;
  app.close();
  await Promise.resolve();
  assert.equal(app.active, true); // wait for the native picker to retire
  app.open(trigger);
  assert.deepEqual(h.calls, [{kind:"list"}, {kind:"pick"}, "dismiss"]);
  finish(initialMain);
  await late;
  await app.settled;
  assert.equal(app.active, false);
  assert.equal(h.find(".primary-list"), undefined);
  h.responses.push(() => emptyMain);
  app.open(trigger);
  await app.settled;
  assert.deepEqual(h.calls, [{kind:"list"}, {kind:"pick"}, "dismiss", {kind:"list"}]);
  assert.equal(h.find(".primary-list"), undefined);
  assert.equal(h.find(".primary-summary"), undefined);
});

test("a failed dismissal cannot free the dialog while its native choice is still pending", async () => {
  let attempts = 0, finish;
  const {h, app, trigger} = await mainDialog(mainRecord, async () => {
    if (++attempts === 1) throw Error("dismiss failed");
  });
  h.responses.push(() => new Promise(resolve => { finish = resolve; }));
  h.find("#main-only-pick").click();
  await Promise.resolve();
  app.close();
  // Let the rejected cancellation reach the view before the picker returns.
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(h.find("#main-only-close").disabled, true);
  app.close();
  app.open(trigger);
  assert.equal(attempts, 1);
  assert.equal(app.active, true);
  finish(initialMain);
  await app.settled;
  assert.match(h.find(".mgr-alert").textContent, /Could not confirm cancellation/);
  assert.equal(h.find(".primary-list"), undefined);
  app.close();
  await app.settled;
  assert.equal(attempts, 2);
  assert.equal(app.active, false);
  h.responses.push(() => mainRecord);
  app.open(trigger);
  await app.settled;
  assert.deepEqual(h.calls, [{kind:"list"}, {kind:"pick"}, {kind:"list"}]);
  assert.equal(h.find("#main-only-pick").textContent, "Reopen Main Folder…");
});

test("ordinary 10,001 rows require explicit paging and oldest contains the one real final row", async () => {
  const {h, app} = await mainDialog(mainRecord);
  const total = 10_001;
  const paged = {...mainRecord, log:{...page, mode:"paged", commits:Array(100).fill(commit), total}};
  h.responses.push(() => ({...mainRecord, offer:{item, token:"offer", total, remainingMs:250}}),
    () => paged, () => ({...mainRecord, log:{...paged.log, ticket:"tail", offset:10000, more:false, commits:[commit]}}));
  h.find("#main-only-pick").click();
  await app.settled;
  assert.equal(h.find(".primary-list"), undefined);
  h.advance(50);
  h.find("#main-only-paged").click();
  await app.settled;
  const list = h.find(".primary-list");
  for (const guard of [{isComposing:true}, {keyCode:229}, {repeat:true}]) {
    list.onkeydown({key:"End", preventDefault(){}, ...guard});
  }
  assert.equal(h.calls.length, 3);
  list.onkeydown({key:"End", preventDefault(){}});
  await app.settled;
  assert.equal(h.find(".primary-list").children[0].children[1].children.length, 1);
  assert.deepEqual(h.calls.slice(2), [{kind:"paged", token:"offer"}, {kind:"page", ticket:"one", direction:"oldest"}]);
  h.sleep(200);
  h.find("#main-only-previous").click();
  await app.settled;
  assert.equal(app.active, false);
  assert.equal(h.calls.at(-1), "dismiss");
});

test("ordinary page mode, identity, total, offset and complete page length must match the current choice", () => {
  const {mainReply} = harness();
  const small = { ...initialMain, log:{...initialMain.log, commits:Array(100).fill(commit), total:10_000, more:true} };
  assert.equal(mainReply({kind:"pick"}, mainRecord, small), true);
  for (const wrong of [{mode:"paged"}, {total:10_001}, {commits:[commit]}, {offset:100}, {more:false}, {ticket:""},
    {item:{...item, path:"/other"}}, {item:{...item, branch:"moved"}}, {item:{...item, head:"b".repeat(40)}}]) {
    assert.equal(mainReply({kind:"pick"}, mainRecord, {...small, log:{...small.log, ...wrong}}), false);
  }
  assert.equal(mainReply({kind:"page", direction:"oldest"}, small, small), false);
  assert.equal(mainReply({kind:"list"}, undefined, small), false);
  assert.equal(mainReply({kind:"pick"}, mainRecord, {...mainRecord, offer:{...offer, item, total:10_000}}), false);
  assert.equal(mainReply({kind:"pick"}, mainRecord, {...mainRecord, offer, log:small.log}), false);
});

test("ordinary main-only bookkeeping advances only the revision and cannot replace mounted work state", async () => {
  const h = harness();
  const workspace = {revision:7, viewing:2, target:3, tabs:[2,3], entries:[{reading:{first:4, pixel:1}}]};
  const app = {workspace, manager:{visible:true}, managerJob:0,
    info:{direct_main:true, workspace}, saving:Promise.resolve()};
  const host = h.host(app);
  h.responses.push(() => ({workspace:{revision:8, tabs:[], target:null}, direct:initialMain}),
    () => ({workspace:{revision:9}, direct:emptyMain}));
  await host.mainOnly({kind:"register",token:"R"});
  assert.equal(app.workspace, workspace);
  assert.deepEqual(workspace, {revision:8, viewing:2, target:3, tabs:[2,3], entries:[{reading:{first:4, pixel:1}}]});
  await host.mainOnly({kind:"forget"});
  assert.deepEqual(h.calls, [
    {revision:7, kind:"mainOnly", action:{kind:"register", token:"R"}},
    {revision:8, kind:"mainOnly", action:{kind:"forget"}},
  ]);
  assert.equal(workspace.revision, 9);
});

test("a canceled, stale or mixed Manager response cannot advance the primary profile revision", async () => {
  const h = harness();
  const workspace = {revision:5};
  const app = {workspace, manager:{visible:true}, managerJob:0,
    info:{direct_main:true, workspace}, saving:Promise.resolve()};
  const host = h.host(app);
  const submit = () => host.mainOnly({kind:"register", token:"a"});
  for (const extra of [{proposal:{}}, {finder:{}}, {primary:{}}, {workspace:{revision:7}}, {direct:null}]) {
    h.responses.push(() => ({workspace:{revision:6}, direct:initialMain, ...extra}));
    await assert.rejects(submit());
    assert.equal(workspace.revision, 5);
  }
  let finish, sent;
  const started = new Promise(resolve => { sent = resolve; });
  h.responses.push(() => new Promise(resolve => { finish = resolve; sent(); }));
  const pending = submit();
  await started;
  await host.cancel();
  finish({workspace:{revision:6}, direct:initialMain});
  await assert.rejects(pending);
  assert.equal(workspace.revision, 5);
});

test("time spent in the OS picker is outside the first native deadline for both review and reopen", async () => {
  for (const saved of [false, true]) {
    const {h, app} = await mainDialog(saved ? mainRecord : emptyMain);
    h.responses.push(() => {
      h.advance(480_000);
      return saved ? {...mainRecord, offer:{...offer, item, remainingMs:50}}
        : {...emptyMain, review:{item, token:"review", remainingMs:50}};
    });
    h.find("#main-only-pick").click();
    await app.settled;
    h.advance(49);
    assert.ok(h.find(saved ? "#main-only-paged" : "#main-only-register"));
    h.advance(1);
    await app.settled;
    assert.equal(app.active, false);
    assert.equal(h.calls.at(-1), "dismiss");
  }
});

test("expiry during a save keeps its receipt and only explicit native reselection can reopen a page", async () => {
  for (const nativeExpiry of [true, false]) {
    const {h, app} = await mainDialog();
    h.responses.push(() => ({...emptyMain, review:{item, token:"saved", remainingMs:50}}), () => {
      if (!nativeExpiry) h.sleep(50); // suspended renderer receives a delayed success
      return nativeExpiry ? {...mainRecord, expired:true} : initialMain;
    }, () => initialMain);
    h.find("#main-only-pick").click();
    await app.settled;
    h.find("#main-only-register").click();
    await app.settled;
    assert.equal(app.active, true);
    assert.match(h.find(".mgr-review").textContent, /Registration saved.*expired.*Reopen Main Folder/);
    assert.equal(h.find("#main-only-register"), undefined);
    assert.equal(h.find("#main-only-paged"), undefined);
    assert.equal(h.find(".primary-list"), undefined);
    assert.equal(h.timers.size, 0);
    assert.equal(h.find("#main-only-pick").textContent, "Reopen Main Folder…");
    h.find("#main-only-pick").click();
    await app.settled;
    assert.deepEqual(h.calls.at(-1), {kind:"pick"});
    assert.ok(h.find(".primary-list"));
  }
});

test("a post-save expiry cannot carry rows, a fresh offer, a different identity or a review", () => {
  const {mainReply} = harness();
  const prior = {...emptyMain, review:{item, token:"saved", remainingMs:50}};
  const expired = {...mainRecord, expired:true};
  assert.equal(mainReply({kind:"register"}, prior, expired), true);
  for (const wrong of [{saved:null}, {saved:{...item, head:"a-new-tip"}}, {log:page}, {offer}, {review:prior.review}]) {
    assert.equal(mainReply({kind:"register"}, prior, {...expired, ...wrong}), false);
  }
  assert.equal(mainReply({kind:"pick"}, mainRecord, expired), false);
});

const readOnce = {kind:"readOnce"};
const onceLog = {...emptyMain, temporary:true, log:initialMain.log};
const onceOffer = {...emptyMain, temporary:true, offer:{...offer, item, total:10_001, remainingMs:100}};
const firstHundred = Array.from({length:100}, (_, i) =>
  i ? {...commit, sha:i.toString(16).padStart(40, "0")} : commit);
const oncePage = {...onceLog, log:{...page, commits:firstHundred, total:101}};
const onceTail = {...onceLog, log:{...page, commits:[{...commit, sha:"d".repeat(40)}], total:101,
  offset:100, more:false, ticket:"tail"}};

test("read once requires an explicit capability and never falls through to registration after cancel", async () => {
  const h = harness();
  const trigger = h.document.createElement("button");
  trigger.isConnected = true;
  const ordinary = harness();
  ordinary.direct().openOnce(trigger);
  assert.deepEqual(ordinary.calls, []);
  const app = h.direct(undefined, true);
  h.responses.push(() => emptyMain, () => onceLog, () => mainRecord);
  app.openOnce(trigger);
  await app.settled;
  assert.match(h.find("#main-only-cancelled").textContent, /Cancelled/);
  assert.equal(h.find("#main-only-pick, #main-only-register, #main-only-forget, .primary-list"), undefined);
  app.openOnce(trigger);
  app.open(trigger);
  assert.deepEqual(h.calls, [readOnce]);
  h.find("#main-only").onkeydown({key:"Escape", preventDefault(){}});
  await app.settled;
  assert.equal(h.document.activeElement, trigger);
  app.openOnce(trigger);
  await app.settled;
  assert.equal(h.find("#main-only").attributes["aria-label"], "Read once · Not saved");
  assert.ok(h.find(".primary-list"));
  assert.equal(h.find("#main-only-pick, #main-only-register, #main-only-forget"), undefined);
  assert.equal(h.find(".primary-warning").onclick, undefined);
  h.find("#main-only-close").click();
  await app.settled;
  app.open(trigger);
  await app.settled;
  assert.equal(h.find("#main-only").attributes["aria-label"], "Read Main Only");
  assert.equal(h.find("#main-only-pick").textContent, "Reopen Main Folder…");
  assert.equal(h.find(".primary-list"), undefined);
  assert.deepEqual(h.calls, [readOnce, "dismiss", readOnce, "dismiss", {kind:"list"}]);
});

test("temporary and saved observations cannot be interchanged, including offers, receipts and canceled reads", () => {
  const {mainReply} = harness();
  for (const valid of [emptyMain, onceLog, onceOffer]) {
    assert.equal(mainReply(readOnce, undefined, valid), true);
    for (const old of [emptyMain, mainRecord, onceLog, onceOffer]) {
      assert.equal(mainReply(readOnce, old, valid), false);
    }
  }
  for (const invalid of [initialMain, mainRecord, {...emptyMain, temporary:true},
    {...emptyMain, review:{item, token:"save"}}, {...onceOffer, saved:item}, {...onceOffer, log:page},
    {...onceLog, temporary:false}, {...onceLog, temporary:1}, {...onceLog, expired:true},
    {...onceLog, review:{item, token:"save"}}, {...onceLog, saved:item},
    {...onceLog, log:{...onceLog.log, item:{...item, slots:[{name:"/other",locked:false}]}}},
    {...onceLog, log:{...onceLog.log, item:{...item, head:"f".repeat(40)}}}]) {
    assert.equal(mainReply(readOnce, undefined, invalid), false);
  }
  for (const action of [{kind:"list"}, {kind:"pick"}, {kind:"register",token:"save"}, {kind:"forget"}]) {
    assert.equal(mainReply(action, onceLog, mainRecord), false);
    assert.equal(mainReply(action, mainRecord, onceLog), false);
  }
});

test("paging a temporary read retains its own ticket, snapshot and exact warning labels", () => {
  const {mainReply} = harness();
  const next = {kind:"page", direction:"next", ticket:oncePage.log.ticket};
  assert.equal(mainReply(next, oncePage, onceTail), true);
  assert.equal(mainReply({...next,ticket:"stale"}, oncePage, onceTail), false);
  assert.equal(mainReply(next, oncePage, {...onceTail, temporary:false, saved:item}), false);
  assert.equal(mainReply(next, {...oncePage, temporary:false, saved:item}, onceTail), false);
  assert.equal(mainReply(next, {...oncePage, saved:item}, onceTail), false);
  for (const drift of [{id:0}, {name:"other"}, {branch:"other"}, {path:"/other"}, {head:"b".repeat(40)},
      {slots:[]}, {slots:item.slots.slice().reverse()}, {slots:[item.slots[0], {...item.slots[1],locked:false}]}]) {
    assert.equal(mainReply(next, oncePage, {...onceTail, log:{...onceTail.log, item:{...item, ...drift}}}), false);
  }
  for (const drift of [{offset:0}, {ticket:"one"}, {ticket:""}, {mode:"paged"}, {total:102}, {more:true}]) {
    assert.equal(mainReply(next, oncePage, {...onceTail, log:{...onceTail.log, ...drift}}), false);
  }
});

test("the temporary size offer and subsequent pages share the first deadline without extending it", async () => {
  const h = harness();
  const app = h.direct(undefined, true);
  const offered = {...oncePage, log:{...oncePage.log, total:10_001, mode:"paged"}};
  const last = {...onceTail, log:{...onceTail.log, total:10_001, offset:10_000, mode:"paged"}};
  assert.equal(h.mainReply({kind:"paged", token:"old"}, onceOffer, offered), false);
  assert.equal(h.mainReply({kind:"paged", token:offer.token}, onceOffer, {...offered, temporary:false}), false);
  h.responses.push(() => onceOffer, () => offered, () => last);
  app.openOnce(h.document.createElement("button"));
  await app.settled;
  assert.equal(h.find(".primary-list, #main-only-register, #main-only-pick"), undefined);
  h.advance(50);
  h.find("#main-only-paged").click();
  await app.settled;
  const detached = h.find("#main-only-oldest");
  h.advance(49);
  detached.click();
  await app.settled;
  assert.equal(h.find("#main-only-next").disabled, true);
  detached.click();
  h.advance(1);
  await app.settled;
  assert.equal(app.active, false);
  assert.equal(h.find(".primary-list"), undefined);
  assert.deepEqual(h.calls, [readOnce, {kind:"paged", token:offer.token},
    {kind:"page", ticket:"one", direction:"oldest"}, "dismiss"]);
});

test("a retired temporary picker cannot publish or race a new dialog and errors stay local", async () => {
  const h = harness();
  const app = h.direct(undefined, true);
  const trigger = h.document.createElement("button");
  let finish;
  h.responses.push(() => new Promise(resolve => { finish = resolve; }),
    () => Promise.reject("private diagnostic"));
  app.openOnce(trigger);
  await Promise.resolve();
  app.close();
  app.open(trigger);
  app.openOnce(trigger);
  finish(oncePage);
  await app.settled;
  assert.equal(app.active, false);
  assert.equal(h.find(".primary-list"), undefined);
  app.openOnce(trigger);
  await app.settled;
  assert.doesNotMatch(h.find(".mgr-alert").textContent, /private diagnostic/);
  assert.equal(h.find("#main-only-pick, #main-only-register, #main-only-forget, .primary-list"), undefined);
  assert.deepEqual(h.calls, [readOnce, "dismiss", readOnce]);
});

test("the Organizer refuses mixed roles and keeps the hidden picker limited to its first revision", async () => {
  for (const [check, direct_check, revision] of [[true,false,0], [false,true,0], [true,true,1],
    [false,undefined,0], [undefined,false,0], [false,false,-1], [false,false,1.5]]) {
    const h = harness();
    const workspace = {revision, entries:[], tabs:[], spaces:[], target:null, viewing:null};
    const app = {workspace, manager:{visible:true}, managerJob:0, saving:Promise.resolve(),
      info:{direct_main:true, check, direct_check, workspace}};
    const host = h.host(app);
    await assert.rejects(host.mainOnly(readOnce));
    assert.deepEqual(h.calls, []);
    assert.equal(workspace.revision, revision);
  }

  const h = harness();
  const workspace = {revision:0, entries:[], tabs:[], spaces:[], target:null, viewing:null};
  const app = {workspace, manager:{visible:true}, managerJob:0, saving:Promise.resolve(),
    info:{direct_main:true, check:true, direct_check:true, workspace}};
  const host = h.host(app);
  h.responses.push(() => ({workspace:{revision:0}, direct:onceLog}));
  await assert.rejects(host.mainOnly({kind:"openOnce"}));
  assert.equal(await host.mainOnly(readOnce), onceLog);
  assert.equal(workspace.revision, 0);
  workspace.revision = 1;
  await assert.rejects(host.mainOnly(readOnce));
  assert.deepEqual(h.calls, [{revision:0, kind:"mainOnly", action:readOnce}]);
});

function ordinaryMain(revision, overrides = {}) {
  const h = harness();
  const workspace = {
    revision, entries:[{id:1, reading:{scope:"HEAD", first:9}}], tabs:[1], target:1, viewing:1,
    spaces:[{name:"Review", members:[1]}],
  };
  const app = {workspace, manager:{visible:true}, managerJob:0, saving:Promise.resolve(),
    info:{direct_main:true, check:false, direct_check:false, workspace, ...overrides}};
  return {h, app, workspace, host:h.host(app)};
}

test("ordinary one-time reads dispatch openOnce with no inputs and require an explicit native role", async () => {
  for (const flag of ["secondary", "practice", "primary_logs", "sealed_changes", "manager_branches",
    "selected_example", "fetch_example", "workspace_writer", "stage_trial", "sample_changes",
    "direct_finder", "file_statistics", "patch_export", "selected_files"]) {
    assert.equal(ordinaryMain(0, {[flag]:true}).host.readOnceMode, undefined);
  }
  assert.equal(ordinaryMain(0, {direct_main:undefined}).host.mainOnly, undefined);
  for (const revision of [0, 7]) {
    const {h, host, workspace} = ordinaryMain(revision);
    assert.equal(host.readOnceMode, "ordinary");
    Object.freeze(workspace);
    for (const action of [{kind:"openOnce"}, {...readOnce, path:"/fixture"}, {...readOnce, approved:true}]) {
      await assert.rejects(host.mainOnly(action));
    }
    h.responses.push(() => ({workspace:{revision}, direct:emptyMain}));
    assert.equal(await host.mainOnly(readOnce), emptyMain);
    assert.deepEqual(h.calls, [{revision, kind:"mainOnly", action:{kind:"openOnce"}}]);
  }
});

test("choosing a different main once preserves the saved receipt, tabs, pin, space and reading position", async () => {
  const {h, host, workspace} = ordinaryMain(9);
  const before = JSON.stringify(workspace);
  Object.freeze(workspace);
  const saved = {...mainRecord, saved:{...item, path:"/fixture/Previous", head:"e".repeat(40)}};
  for (const direct of [saved, oncePage, onceTail, saved]) {
    h.responses.push(() => ({workspace:{revision:9}, direct}));
  }
  const dialog = new h.MainOnly(host.mainOnly, host.cancel, true);
  const trigger = h.document.createElement("button");
  trigger.isConnected = true;
  dialog.open(trigger);
  await dialog.settled;
  assert.equal(h.find(".mgr-path").textContent, saved.saved.path);
  dialog.close();
  await dialog.settled;
  dialog.openOnce(trigger);
  dialog.open(trigger);
  await dialog.settled;
  assert.equal(h.find(".mgr-path").textContent, item.path);
  assert.equal(h.find("#main-only-ready").attributes.role, "status");
  assert.equal(h.document.activeElement, h.find(".primary-list"));
  assert.equal(h.find("#main-only-register, #main-only-pick, #main-only-forget"), undefined);
  h.find(".primary-list").onkeydown({key:"ArrowRight", preventDefault(){}});
  await dialog.settled;
  assert.equal(h.find("#main-only-next").disabled, true);
  h.find("#main-only").onkeydown({key:"Escape", preventDefault(){}});
  await dialog.settled;
  assert.equal(h.document.activeElement, trigger);
  dialog.open(trigger);
  await dialog.settled;
  assert.equal(h.find(".mgr-path").textContent, saved.saved.path);
  assert.equal(h.find(".primary-list"), undefined);
  assert.equal(JSON.stringify(workspace), before);
  assert.deepEqual(h.calls.map(request => request.action ?? request),
    [{kind:"list"}, "dismiss", {kind:"openOnce"}, {kind:"page",ticket:"one",direction:"next"},
      "dismiss", {kind:"list"}]);
});

test("ordinary one-time reads reject profile drift before dispatch and before publication", async () => {
  for (const early of [true, false]) {
    const {h, app, host, workspace} = ordinaryMain(5);
    h.responses.push(() => {
      if (!early) workspace.revision++;
      return {workspace:{revision:5}, direct:onceLog};
    });
    if (early) app.saving = Promise.resolve().then(() => { workspace.revision++; });
    await assert.rejects(host.mainOnly(readOnce));
    assert.equal(workspace.revision, 6);
    assert.equal(h.calls.length, Number(!early));
  }

  const {h, host, workspace} = ordinaryMain(7);
  for (const direct of [mainRecord, initialMain, {...oncePage, saved:item}, {...oncePage, review:{item}}]) {
    h.responses.push(() => ({workspace:{revision:7}, direct}));
    await assert.rejects(host.mainOnly(readOnce));
    assert.equal(workspace.revision, 7);
  }
  h.responses.push(() => ({workspace:{revision:7}, direct:{...onceTail, saved:item}}));
  await assert.rejects(host.mainOnly({kind:"page", direction:"next", ticket:"one"}));
});

test("registering a receipt on an ordinary profile leaves the one-time picker independent", async () => {
  const {h, host, workspace} = ordinaryMain(3);
  h.responses.push(() => ({workspace:{revision:4}, direct:initialMain}),
    () => ({workspace:{revision:4}, direct:onceLog}));
  await host.mainOnly({kind:"register", token:"registration"});
  assert.equal(workspace.revision, 4);
  assert.equal(await host.mainOnly(readOnce), onceLog);
  assert.deepEqual(h.calls.at(-1), {revision:4, kind:"mainOnly", action:{kind:"openOnce"}});
  assert.equal(workspace.revision, 4);
});

test("one-time notices allow exact public guidance but never native error details", async () => {
  const limit = "Cannot verify this HEAD history within the isolated reader limits (128 MiB stored, 200,000 objects).";
  const changed = "The selected checkout, refs or object store changed. Select the main again. " +
    "If the saved entry is outdated, forget only that entry before registering again.";
  const unsupported = "Cannot verify the main checkout and its local refs.";
  for (const message of [limit, changed, unsupported, limit + " /private/suffix"]) {
    const {h, host} = ordinaryMain(4);
    const dialog = new h.MainOnly(host.mainOnly, host.cancel, true);
    h.responses.push(() => Promise.reject(message));
    dialog.openOnce(h.document.createElement("button"));
    await dialog.settled;
    const alert = h.find(".mgr-alert");
    assert.equal(alert.attributes.role, "alert");
    if (message === limit) assert.equal(alert.textContent, limit);
    else if (message === changed) assert.equal(alert.textContent, "The selected checkout changed. Choose the main folder again.");
    else if (message === unsupported) assert.match(alert.textContent, /1–99/);
    else assert.doesNotMatch(alert.textContent, /private|200,000/);
    assert.equal(h.find(".primary-list, #main-only-pick, #main-only-register, #main-only-forget"), undefined);
    assert.equal(h.calls.length, 1);
  }
});
