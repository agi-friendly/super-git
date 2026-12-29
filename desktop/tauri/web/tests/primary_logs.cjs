// Delayed replies and detached UI controls are easier to exercise here
// than in the packaged check, which compares the visible page to Git.
const assert = require("node:assert/strict");
const { test } = require("node:test");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["manager", "app", "primary_logs"].map(name =>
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
const page = { item, ticket: "one", offset: 0, total: null, commits: [commit], more: true };

function harness() {
  const calls = [];
  const responses = [];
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
    createElement: node, querySelector: node,
    getElementById: id => id === "manager" ? root : node(),
  };
  const { PrimaryLogs, launchPrimaryLogs } = script.runInNewContext({ document, window: { sg } });
  const find = selector => root.querySelector(selector);
  const reply = (primary = {}, revision = 1) => responses.push(() => ({
    workspace: { revision }, proposal: null, primary: { saved: [], review: null, log: null, ...primary },
  }));
  return { calls, responses, document, find, reply, start: () => new PrimaryLogs(1), launchPrimaryLogs };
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
});
