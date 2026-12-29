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
const day = 86_400_000;
const expires = created + day;
const mark = {id: "a", repo: 7, scope: "HEAD", branch: "main", sha, created, duration: "24h", expires, status: "saved"};
const reply = {revision: 4, observed: created + 1000, defaultDuration: "24h", result: "listed", marks: [mark]};

function setup(send, offset = 900) {
  const ids = new Map(), calls = [], jumps = [];
  function node() {
    return {
      classList: {add() {}}, dataset: {}, children: [], value: "",
      set id(key) { ids.set(key, this); },
      set innerHTML(_) { assert.fail("Never parse a Git ref or repository name as markup"); },
      setAttribute() {}, addEventListener() {}, closest() { return null; }, focus() {},
      showModal() { this.open = true; }, close() { this.open = false; },
      replaceChildren(...nodes) { this.children = nodes; },
      append(...nodes) {
        for (const n of nodes) n.remove = () => { this.children = this.children.filter(child => child !== n); };
        this.children.push(...nodes);
      },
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
  const window = {setTimeout(fn, delay) { timer = {fn, delay}; }, clearTimeout() { timer = null; }};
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
  function change(duration, setDefault = false) {
    el("duration").value = duration;
    el("duration").onchange();
    el("set-default").checked = setDefault;
    el("set-default").onchange();
  }
  return {controller, log, state, calls, jumps, press, el, row, button,
    change, delay() { return timer?.delay; },
    search: ui("search"), suspend() { otherDialog = node(); }, advance(ms) { now += ms; timer?.fn(); },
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
    assert.ok(p.button("edit").disabled);
    await p.press("edit");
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

const week = {...mark, duration: "7d", expires: created + 7 * day};
const forever = {...mark, duration: "forever", expires: null};
const updated = {...reply, revision: 5, result: "updated", marks: [week]};

async function edit(p) {
  await p.press("list");
  assert.equal(p.button("edit").disabled, false);
  await p.press("edit");
  assert.equal(p.el("set-default").checked, false);
  assert.equal(p.el("apply").disabled, true);
}

test("retention uses the bookmarked row even when a different row is selected and never navigates", async () => {
  for (const setDefault of [false, true]) {
    const other = {...mark, id: "other", sha: "0".repeat(40)};
    const p = setup(req => req.kind === "list" ? {...reply, marks: [mark, other]} :
      {...updated, defaultDuration: setDefault ? "7d" : "24h", marks: [week, other]});
    p.log.active = 0;
    p.log.selected = new Set([other.sha]);
    await edit(p);
    assert.deepEqual(p.el("duration").children.map(option => option.value), ["24h", "3d", "7d", "30d", "forever"]);
    p.change("7d", setDefault);
    assert.equal(p.el("apply").disabled, false);
    assert.equal(p.el("deadline").textContent, "Expires 2023-11-21 22:13:20.000 UTC");
    assert.equal(p.calls.length, 1);
    const old = p.el("apply");
    await p.press("apply");
    old.onclick();
    assert.deepEqual(p.calls.map(call => call.request), [
      {kind: "list"}, {kind: "retention", revision: 4, id: "a", row: {offset: 1000, row: 5}, duration: "7d", setDefault},
    ]);
    assert.match(p.el("default").textContent, setDefault ? /7 days/ : /24 hours/);
    assert.match(p.el("message").textContent, /saved/i);
    assert.equal(p.el("rows").children[1].dataset.status, "saved");
    assert.match(p.el("rows").children[1].children[0].children.at(-1).textContent, /2023-11-15 22:13:20.000 UTC/);
    assert.equal(p.log.active, 0);
    assert.equal(p.state.target, 2);
    assert.equal(p.state.revision, 42);
    assert.deepEqual(p.jumps, []);
  }
});

test("cancel discards the choice and default checkbox, detached controls cannot change a reopened editor", async () => {
  const p = setup(() => reply);
  await edit(p);
  p.change("3d", true);
  const old = p.el("apply");
  await p.press("cancel");
  assert.equal(p.button("go").disabled, false);
  await p.press("edit");
  assert.equal(p.el("duration").value, "24h");
  assert.equal(p.el("set-default").checked, false);
  old.onclick();
  const another = p.el("apply");
  p.change("forever", true);
  await p.press("close");
  await edit(p);
  another.onclick();
  assert.deepEqual(p.calls.map(c => c.request.kind), ["list", "list"]);
});

test("a changed preference can keep the original expiry and repeating Save never requests an extension", async () => {
  const existing = {...reply, marks: [week]};
  const p = setup(req => req.kind === "list" ? existing :
    {...updated, defaultDuration: "7d", result: req.kind === "retention" ? "updated" : "exists"});
  await edit(p);
  p.change("7d", true);
  assert.equal(p.el("apply").disabled, false);
  await p.press("apply");
  assert.match(p.el("default").textContent, /7 days/);
  await p.press("close");
  await p.press("save");
  assert.match(p.el("feedback").textContent, /Already bookmarked.*unchanged/);
  assert.deepEqual(p.calls[2].request, {kind: "save", revision: 5, row: {offset: 1000, row: 5}});
  const restart = setup(req => ({...existing, defaultDuration: "7d", result: req.kind === "list" ? "listed" : "saved"}));
  await restart.press("save");
  assert.equal(restart.el("feedback").textContent, "Bookmarked for 7 days");
});

test("an invalid destination or elapsed shortening is disabled at the exact UTC boundary", async () => {
  const p = setup(() => ({...reply, marks: [week], observed: expires - 1}));
  await edit(p);
  p.change("24h", true);
  assert.equal(p.el("apply").disabled, false);
  assert.equal(p.delay(), 1);
  p.advance(1);
  assert.equal(p.el("duration").children[0].disabled, true);
  assert.match(p.el("deadline").textContent, /Already passed/);
  assert.equal(p.el("apply").disabled, true);
  await p.press("apply");
  p.change("constructor", true);
  await p.press("apply");
  p.change("3d");
  assert.equal(p.el("apply").disabled, false);
  p.wall(2 * day + 1);
  await p.press("apply");
  assert.equal(p.el("apply").disabled, true);
  assert.equal(p.calls.length, 1);
});

test("editing cannot revive an expiring mark or escape an observed wall clock rollback", async () => {
  for (const delta of [1, -1]) {
    const p = setup(() => ({...reply, observed: expires - 1}));
    await edit(p);
    p.change("forever", true);
    p.wall(delta);
    await p.press("apply");
    assert.equal(p.row().dataset.status, delta < 0 ? "clock" : "expired");
    assert.equal(p.el("apply").disabled, true);
    assert.equal(p.calls.length, 1);
  }
});

test("a 30-day deadline re-arms within the webview timer limit without a native poll", async () => {
  const p = setup(() => ({...reply, marks: [{...mark, duration: "30d", expires: created + 30 * day}]}));
  await p.press("list");
  const limit = 2_147_483_647;
  assert.equal(p.delay(), limit);
  p.advance(limit);
  assert.equal(p.row().dataset.status, "saved");
  assert.equal(p.delay(), 30 * day - limit - 1000);
  p.advance(p.delay());
  assert.equal(p.row().dataset.status, "expired");
  assert.equal(p.delay(), undefined);
  assert.equal(p.calls.length, 1);
});

test("Keep forever schedules no expiry on the list, but still requires clock evidence", async () => {
  const p = setup(() => ({...reply, marks: [forever], defaultDuration: "forever"}));
  await p.press("list");
  assert.equal(p.delay(), undefined);
  assert.match(p.el("default").textContent, /Keep forever/);
  assert.match(p.row().children[0].children.at(-1).textContent, /No expiry/);
  p.wall(-1);
  await p.press("edit");
  await p.press("go");
  assert.equal(p.calls.length, 1);
  assert.equal(p.row().dataset.status, "clock");
  assert.equal(p.el("editor"), undefined);
  for (const bad of [{...mark, expires: null}, {...forever, expires}, {...mark, duration: "other"}]) {
    const q = setup(() => ({...reply, marks: [bad]}));
    await q.press("list");
    assert.ok(q.button("edit").disabled);
    assert.ok(q.button("go").disabled);
  }
});

test("other bookmarks expiring leave the pending period choice local and untouched", async () => {
  const p = setup(() => ({...reply, marks: [forever, {...mark, id: "other"}], observed: expires - 1}));
  await edit(p);
  p.change("3d", true);
  p.advance(1);
  assert.equal(p.el("rows").children[1].dataset.status, "expired");
  assert.equal(p.el("duration").value, "3d");
  assert.equal(p.el("set-default").checked, true);
  assert.equal(p.el("apply").disabled, false);
  assert.equal(p.calls.length, 1);
});

test("editing a stale row never sends a request, including while a different row is selected", async () => {
  for (const invalidate of [
    p => { p.log.rows[105] = {sha}; }, p => { p.log.rows[105].sha = "b".repeat(40); },
    p => { p.log.branch = "other"; }, p => { p.log.scope = "refs/heads/main"; },
    p => { p.state.entries[0].available = false; }, p => { p.state.viewing = 2; },
    p => { p.log.revision++; }, p => { p.state.revision++; }, p => { p.log.offset += 100; },
    p => { p.log.repo.identity = "another"; }, p => { p.log.selected.clear(); },
    p => { p.search.value = "other"; }, p => { p.suspend(); },
  ]) {
    const p = setup(() => reply);
    p.log.active = 0;
    p.log.selected = new Set([p.log.rows[0].sha]);
    await edit(p);
    p.change("7d");
    invalidate(p);
    await p.press("apply");
    assert.equal(p.calls.length, 1);
    assert.deepEqual(p.jumps, []);
  }
});

test("lost, rejected, expired or mismatched updates are never presented as success or automatically retried", async () => {
  for (const result of [null, {...reply, marks: [{...mark, status: "clock"}]},
    {...updated, revision: 4}, {...updated, revision: 6}, {...updated, observed: reply.observed - 1},
    {...updated, defaultDuration: "7d"}, {...updated, marks: []}, {...updated, marks: [{...week, repo: 2}]},
    {...updated, marks: [{...week, sha: "b".repeat(40)}]}, {...updated, marks: [forever]},
    {...updated, marks: [{...week, created: created + 1, expires: week.expires + 1}]},
    {...updated, marks: [{...week, expires: week.expires + 1}]}, {...updated, observed: week.expires}]) {
    const p = setup(req => {
      if (req.kind === "list") return reply;
      if (!result) throw Error("private write error");
      return result;
    });
    await edit(p);
    p.change("7d");
    await p.press("apply");
    assert.match(p.el("message").textContent, /unavailable/i);
    assert.doesNotMatch(p.el("message").textContent, /private/);
    assert.equal(p.calls.length, 2);
    assert.deepEqual(p.jumps, []);
  }
});

test("an edit decided before expiry can return after the old deadline without a second attempt", async () => {
  let answer;
  const p = setup(req => req.kind === "list" ? {...reply, observed: expires - 20} :
    new Promise(resolve => { answer = resolve; }));
  await edit(p);
  p.change("7d", true);
  const sent = p.press("apply");
  p.advance(25);
  answer({...updated, observed: expires - 1, defaultDuration: "7d"});
  await sent;
  assert.match(p.el("message").textContent, /Review the current period/);
  assert.match(p.el("default").textContent, /7 days/);
  assert.match(p.row().children[0].children.at(-1).textContent, /7 days/);
  assert.equal(p.calls.length, 2);
  assert.deepEqual(p.jumps, []);
});

test("a listed response after storage delay displays the current record without claiming success or retrying", async () => {
  const p = setup(req => req.kind === "list" ? reply : {...updated, result: "listed", defaultDuration: "7d"});
  await edit(p);
  p.change("7d", true);
  await p.press("apply");
  assert.match(p.el("message").textContent, /Review the current period and default/);
  assert.match(p.el("default").textContent, /7 days/);
  assert.match(p.row().children[0].children.at(-1).textContent, /7 days/);
  assert.equal(p.calls.length, 2);
  assert.deepEqual(p.jumps, []);
});

test("an in-flight update is one-shot, a tab switch discards its eventual reply", async () => {
  let answer;
  const p = setup(req => req.kind === "list" ? reply : new Promise(ok => { answer = ok; }));
  await edit(p);
  p.change("7d", true);
  const done = p.press("apply");
  p.el("apply").onclick();
  p.controller.close();
  assert.equal(p.el("dialog").open, true);
  p.state.viewing = 2;
  p.controller.refresh();
  assert.ok(p.calls[1].signal.aborted);
  p.state.viewing = 7;
  await p.press("list");
  answer({...updated, defaultDuration: "7d"});
  await done;
  assert.match(p.el("default").textContent, /24 hours/);
  assert.deepEqual(p.calls.map(c => c.request.kind), ["list", "retention", "list"]);
  assert.deepEqual(p.jumps, []);
});
