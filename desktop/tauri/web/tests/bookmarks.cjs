const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["columns", "revision", "bookmarks"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\nCommitBookmarks");
const sha = "a".repeat(40);
const created = 1_700_000_000_000;
const expires = created + 86_400_000;
const mark = {id: "a", repo: 7, scope: "HEAD", branch: "main", sha, created, expires, status: "saved"};
const reply = {revision: 4, observed: created + 1000, result: "listed", marks: [mark]};

function setup(send, offset = 900) {
  const ids = new Map(), calls = [], jumps = [];
  function node() {
    return {
      classList: {add() {}}, dataset: {}, children: [], value: "",
      set id(key) { ids.set(key, this); },
      set innerHTML(_) { assert.fail("Never parse a Git ref or repository name as markup"); },
      setAttribute() {}, addEventListener() {}, closest() { return null; },
      showModal() { this.open = true; }, close() { this.open = false; },
      replaceChildren(...nodes) { this.children = nodes; },
      append(...nodes) { this.children.push(...nodes); },
      contains(child) { return this.children.includes(child); },
    };
  }
  const ui = id => ids.get(id);
  for (const id of ["manager-toggle", "revision-controls", "search"]) ids.set(id, node());
  // Use an independent wall origin. Native observed timestamps are synthetic.
  let now = 0, wall = 2_000_000_000_000, timer, otherDialog = null;
  class TestDate extends Date {
    static now() { return wall; }
  }
  const document = {createElement: node, body: node(), querySelector() { return otherDialog; }};
  const window = {setTimeout(fn) { timer = fn; }, clearTimeout() { timer = null; }};
  const Controller = script.runInNewContext({document, window, ui, AbortController, Date: TestDate,
    performance: { now: () => now }});
  const log = {
    repo: {id: 7, available: true, identity: "checkout-7"}, revision: 8, scope: "HEAD", branch: "main",
    head: "3".repeat(40), snapshot: "read grant", selected: new Set([sha]), offset, active: 105, busy: false,
    rows: Array.from({length: 106}, (_, i) => ({sha: i === 105 ? sha : i.toString(16).padStart(40, "0")})),
  };
  const state = {revision: 42, viewing: 7, target: 2, tabs: [2, 7],
    entries: [{id: 7, family: 1, alias: "<script>", available: true}, {id: 2, family: 1, available: true}]};
  const controller = new Controller(log, () => state, async (request, signal) => {
    calls.push({request: JSON.parse(JSON.stringify(request)), signal});
    return send(request);
  }, index => jumps.push(index));
  const el = id => ids.get("bookmark-" + id);
  const row = () => el("rows").children[0];
  const button = name => row().children.find(child => child.className === "bookmark-" + name);
  function press(name) {
    (el(name) || button(name)).onclick();
    return controller.settled();
  }
  return {controller, log, state, calls, jumps, press, el, row, button,
    search: ui("search"), suspend() { otherDialog = node(); }, advance(ms) { now += ms; timer?.(); },
    wall(ms) { wall += ms; }};
}

test("one click sends only current page coordinates with the separate bookmark revision", async () => {
  for (const start of [0, 900, 9_800, 99_800]) {
    const p = setup(req => req.kind === "list" ? {...reply, marks: []} :
      {...reply, revision: 5, result: req.revision === 4 ? "saved" : "exists"}, start);
    await p.press("save");
    assert.deepEqual(p.calls.map(c => c.request), [
      {kind: "list"}, {kind: "save", revision: 4, row: {offset: start + 100, row: 5}},
    ]);
    assert.match(p.el("feedback").textContent, /Bookmarked/);
    await p.press("save");
    assert.equal(p.calls.length, 3);
    assert.equal(p.calls[2].request.revision, 5);
    assert.match(p.el("feedback").textContent, /Already bookmarked.*unchanged/);
    assert.equal(p.state.target, 2);
    assert.equal(p.state.revision, 42);
    assert.deepEqual(p.jumps, []);
  }
});

test("only a current single row in the active Work checkout can be saved", async () => {
  for (const change of [
    p => { p.log.selected.clear(); }, p => { p.log.selected.add(p.log.rows[0].sha); },
    p => { p.log.active--; }, p => { p.log.error = "Stale"; }, p => { p.log.snapshot = ""; },
    p => { p.log.busy = true; }, p => { p.state.viewing = 2; }, p => { p.state.tabs = [2]; },
    p => { p.state.entries[0].available = false; }, p => { p.suspend(); },
    p => { p.el("save").closest = () => ({}); },
  ]) {
    const p = setup(() => reply);
    change(p);
    p.controller.refresh();
    await p.press("save");
    assert.equal(p.calls.length, 0);
  }
});

test("reselecting the same row after changing the tab cannot use a late save preflight", async () => {
  let answer;
  const p = setup(() => new Promise(ok => { answer = ok; }));
  const done = p.press("save");
  p.state.viewing = 2;
  p.controller.refresh();
  p.state.viewing = 7;
  p.controller.refresh();
  answer(reply);
  await done;
  assert.equal(p.calls.length, 1);
  assert.ok(p.calls[0].signal.aborted);
  assert.equal(p.el("feedback").textContent, "");
});

test("empty or unavailable history still permits local listing and explicit removal", async () => {
  const p = setup(req => req.kind === "list" ? reply : {...reply, result: "removed", revision: 5, marks: []});
  p.log.rows = [];
  p.log.active = -1;
  p.log.selected.clear();
  p.log.snapshot = "";
  p.log.error = "No verified log";
  p.controller.refresh();
  assert.equal(p.el("list").disabled, false);
  await p.press("list");
  assert.ok(p.button("go").disabled);
  const old = p.button("remove");
  await p.press("remove");
  old.onclick();
  assert.deepEqual(p.calls.map(c => c.request), [{kind: "list"}, {kind: "remove", revision: 4, id: mark.id}]);
  assert.equal(p.el("rows").children.length, 0);
  assert.deepEqual(p.jumps, []);
});

test("only a native located reply can move to the exact loaded row, including after restart", async () => {
  const p = setup(req => req.kind === "visit" ? {...reply, result: "located"} : reply);
  p.log.active = 0;
  p.log.selected = new Set([p.log.rows[0].sha]);
  await p.press("list");
  assert.ok(p.el("dialog").open);
  assert.equal(p.button("go").disabled, false);
  assert.equal(p.row().children[0].children[0].textContent, "<script>");
  await p.press("go");
  assert.deepEqual(p.calls[1].request, {kind: "visit", revision: 4, id: mark.id, row: {offset: 1000, row: 5}});
  assert.deepEqual(p.jumps, [105]);
  assert.equal(p.el("dialog").open, false);
  assert.equal(p.state.viewing, 7);
  assert.equal(p.state.target, 2);
});

test("same SHA on another checkout, scope or branch never grants a jump", async () => {
  for (const item of [{repo: 2}, {scope: "refs/heads/main"}, {branch: "other"}, {branch: null},
    {sha: sha.slice(0, 9)}, {sha: "c".repeat(40)}, {status: "expired"}, {status: "clock"},
    {status: "unavailable"}, {created: reply.observed + 1, expires: expires + 1001}, {expires: expires + 1}]) {
    const p = setup(() => ({...reply, marks: [{...mark, ...item}]}));
    await p.press("list");
    assert.ok(p.button("go").disabled);
    await p.press("go");
    assert.equal(p.calls.length, 1);
    assert.deepEqual(p.jumps, []);
  }
});

test("an open list expires at the original deadline with no poll and no renewal", async () => {
  const p = setup(() => ({...reply, observed: expires - 2}));
  await p.press("list");
  p.advance(1);
  assert.equal(p.button("go").disabled, false);
  p.advance(1);
  assert.ok(p.button("go").disabled);
  assert.equal(p.row().dataset.status, "expired");
  assert.equal(p.calls.length, 1);
});

test("an available mark cannot grant access through a known unavailable checkout", async () => {
  const p = setup(() => reply);
  p.state.entries[0].available = false;
  await p.press("list");
  assert.equal(p.row().dataset.status, "unavailable");
  assert.ok(p.button("go").disabled);
  assert.equal(p.el("rows").disabled, false);
  await p.press("remove");
  assert.equal(p.calls[1].request.kind, "remove");
  assert.deepEqual(p.jumps, []);
});

test("wall-only sleep or clock reversal during List and before Go blocks dispatch", async () => {
  for (const phase of ["waiting", "displayed"]) {
    for (const [delta, expected] of [[25, "expired"], [-1, "clock"]]) {
      let answer;
      const p = setup(() => new Promise(ok => { answer = ok; }));
      const listed = p.press("list");
      if (phase === "waiting") p.wall(delta);
      answer({...reply, observed: expires - 25});
      await listed;
      if (phase === "displayed") p.wall(delta);
      await p.press("go");
      assert.equal(p.row().dataset.status, expected);
      assert.ok(p.button("go").disabled);
      assert.equal(p.calls.length, 1);
      assert.deepEqual(p.jumps, []);
    }
  }
});

test("the larger elapsed duration controls expiry without double-counting normal time", async () => {
  const p = setup(req => ({...reply, observed: expires - 20, result: req.kind === "list" ? "listed" : "located"}));
  await p.press("list");
  p.wall(15);
  p.advance(15);
  await p.press("go");
  assert.deepEqual(p.jumps, [105]);
});

test("sleep or rollback after dispatch invalidates even located replies and synchronous focus restoration", async () => {
  for (const phase of ["waiting", "closing"]) {
    for (const delta of [25, -1]) {
      for (const urgent of ["list", "visit"]) {
        let answer;
        const p = setup(req => req.kind === "list" ?
          {...reply, observed: urgent === "list" ? expires - 25 : reply.observed} :
          new Promise(ok => { answer = ok; }));
        await p.press("list");
        p.wall(15);
        p.el("dialog").close = () => {
          p.el("dialog").open = false;
          if (phase === "closing") p.wall(delta);
        };
        const done = p.press("go");
        if (phase === "waiting") p.wall(delta);
        answer({...reply, result: "located", observed: urgent === "visit" ? expires - 25 : reply.observed});
        await done;
        assert.equal(p.calls.length, 2);
        assert.deepEqual(p.jumps, []);
      }
    }
  }
});

test("late, expired or stale visits do not navigate, even if the host returned located", async () => {
  for (const change of [
    p => { p.log.revision++; }, p => { p.log.snapshot = "another"; }, p => { p.log.repo.identity = "replacement"; },
    p => { p.log.rows[105] = {sha}; }, p => { p.state.revision++; }, p => { p.log.selected.clear(); },
    p => { p.search.value = "new search"; }, p => { p.controller.close(); },
    p => { p.suspend(); }, p => { p.advance(30); },
  ]) {
    let answer;
    const p = setup(req => req.kind === "list" ? {...reply, observed: expires - 25} :
      new Promise(ok => { answer = ok; }));
    await p.press("list");
    const done = p.press("go");
    change(p);
    answer({...reply, result: "located"});
    await done;
    assert.deepEqual(p.jumps, []);
  }
});

test("a failed, mismatched or unverifiable response never redirects to a similar bookmark", async () => {
  const located = {...reply, result: "located"};
  for (const response of [{...located, revision: 5}, {...located, marks: []}, {...located, observed: expires},
    {...located, marks: [{...mark, id: "other"}]}, {...located, marks: [{...mark, status: "unavailable"}]},
    {...located, marks: [{...mark, created: created + 1, expires: expires + 1}]},
    {...reply, marks: [{...mark, status: "expired"}]}, null]) {
    const p = setup(req => {
      if (req.kind === "list") return reply;
      if (!response) throw new Error("sensitive details");
      return response;
    });
    await p.press("list");
    await p.press("go");
    assert.ok(p.el("dialog").open);
    assert.doesNotMatch(p.el("message").textContent, /sensitive details/);
    assert.deepEqual(p.jumps, []);
  }
});

test("a terminal exact key is never renewed by a similar mark with the same displayed SHA", async () => {
  for (const status of ["expired", "clock"]) {
    const p = setup(() => ({...reply, marks: [mark, {...mark, id: "older", status}]}));
    await p.press("save");
    assert.match(p.el("feedback").textContent, status === "clock" ? /system clock/ : /Expired/);
    assert.deepEqual(p.calls.map(call => call.request.kind), ["list", "save"]);
  }
});

test("restoring focus on close must not reveal a row after a synchronous tab switch", async () => {
  const p = setup(req => req.kind === "visit" ? {...reply, result: "located"} : reply);
  await p.press("list");
  p.el("dialog").close = () => {
    p.el("dialog").open = false;
    p.log.revision++;
  };
  await p.press("go");
  assert.deepEqual(p.jumps, []);
});
