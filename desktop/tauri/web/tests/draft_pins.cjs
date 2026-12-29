const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["ime", "columns", "revision", "bookmarks", "draft", "draft_pins"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")
).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\nDraftPins");
const sha = "a".repeat(40);
const created = 1_700_000_000_000;
const pin = {id: "a", repo: 7, scope: "HEAD", branch: "review", sha, created, duration: "24h",
  expires: created + 86_400_000, status: "saved", target: 2, attached: true};
const listed = {revision: 4, observed: created + 1000, result: "listed", pins: [pin]};
const basis = {branch: "main", head: sha};
const draft = {target: 2, basis, current: basis, message: "<draft>\n한글", mode: "editable", token: "proof", saved: true};
const binding = {revision: 4, layout: 42, target: 2, token: "proof", row: {offset: 99800, row: 5}};

function setup(send = () => listed, open = () => draft) {
  const ids = new Map(), calls = [], reads = [], jumps = [];
  function node() {
    return {
      dataset: {}, children: [], value: "",
      set id(key) { this.key = key; ids.set(key, this); }, get id() { return this.key; },
      set innerHTML(_) { assert.fail("Draft text and Git metadata must remain plain text"); },
      setAttribute() {}, addEventListener(name, callback) { this[name] = callback; }, closest() { return null; },
      showModal() { this.open = true; }, close() { this.open = false; this.onclose?.(); },
      replaceChildren(...nodes) { this.children = nodes; },
      append(...nodes) { this.children.push(...nodes); },
      contains(child) { return this.children.includes(child); },
    };
  }
  const ui = id => ids.get(id);
  for (const id of ["manager-toggle", "revision-controls", "search"]) ids.set(id, node());
  let now = 0, wall = 2_000_000_000_000, timer, other = null;
  class TestDate extends Date { static now() { return wall; } }
  const document = {createElement: node, body: node(), querySelector() { return other; }};
  const window = {setTimeout(fn) { timer = fn; }, clearTimeout() { timer = null; }};
  const Controller = script.runInNewContext({document, window, ui, AbortController, Date: TestDate,
    performance: { now: () => now }});
  const log = {
    repo: {id: 7, available: true, identity: "checkout-7"}, revision: 8, scope: "HEAD", branch: "review",
    head: sha, snapshot: "read grant", selected: new Set([sha]), offset: 99700, active: 105, busy: false,
    rows: Array.from({length: 106}, (_, i) => ({sha: i === 105 ? sha : i.toString(16).padStart(40, "0")})),
  };
  const state = {revision: 42, viewing: 7, target: 2, tabs: [7], entries: [
    {id: 7, alias: "<script>", name: "Map", available: true, path: "/north/한글"},
    {id: 2, alias: "<script>", name: "Map", available: true, path: "/south/한글"},
  ]};
  const controller = new Controller(log, () => state, async (request, signal) => {
    calls.push({request: JSON.parse(JSON.stringify(request)), signal});
    return send(request);
  }, async request => {
    reads.push(request.kind);
    assert.equal(request.kind, "open");
    return open();
  }, index => jumps.push(index));
  const el = id => ids.get("draft-pin-" + id);
  const row = () => el("rows").children[0];
  const button = name => row().children.find(child => child.className === "draft-pin-" + name);
  function press(name) {
    (el(name) || button(name)).onclick();
    return controller.settled();
  }
  function leaveSelection() {
    log.active = 0;
    log.selected = new Set([log.rows[0].sha]);
  }
  return {controller, log, state, calls, reads, jumps, press, el, row, button, leaveSelection,
    suspend() { other = node(); }, advance(ms) { now += ms; timer?.(); }, wall(ms) { wall += ms; }};
}

test("preview names both same-SHA checkouts and requires a deliberate confirmation", async () => {
  const p = setup(req => req.kind === "pins" ? {...listed, pins: []} : {...listed, result: "saved", revision: 5});
  await p.press("save");
  assert.deepEqual(p.reads, ["open"]);
  assert.deepEqual(p.calls.map(c => c.request), [{kind: "pins"}]);
  const [source, target] = p.el("rows").children;
  assert.match(source.children[0].textContent, /<script>.*#7/);
  assert.equal(source.children[1].textContent, "/north/한글");
  assert.match(source.children[2].textContent, /review/);
  assert.equal(source.children[3].textContent, sha);
  assert.match(target.children[0].textContent, /Outside tabs.*#2/);
  assert.equal(target.children[1].textContent, "/south/한글");
  assert.match(target.children[2].textContent, /main/);
  assert.match(target.children[3].textContent, /<draft>.*한글/);
  await p.press("confirm");
  assert.deepEqual(p.calls[1].request, {kind: "attach", ...binding});
  assert.match(p.el("message").textContent, /24 hours/);
  assert.equal(p.row().dataset.id, "a");
  assert.deepEqual([p.state.target, p.state.viewing, p.state.tabs], [2, 7, [7]]);
  assert.deepEqual(p.jumps, []);
});

test("repeated attachment leaves expiry unchanged and no action retries itself", async () => {
  const p = setup(req => req.kind === "pins" ? listed : {...listed, result: "exists"});
  await p.press("save");
  const old = p.el("confirm");
  await p.press("confirm");
  old.onclick();
  assert.equal(p.calls.length, 2);
  assert.match(p.el("message").textContent, /expiry unchanged/);
});

test("empty, moved, stale, unavailable or unsaved drafts cannot receive a reference", async () => {
  for (const edit of [{target: 7}, {mode: "review"}, {mode: "unavailable"}, {token: ""}, {saved: false},
    {current: null}, {message: "  \n "}, {basis: null}, {current: {...basis, branch: "other"}}]) {
    const p = setup(undefined, () => ({...draft, ...edit}));
    await p.press("save");
    assert.equal(p.el("confirm"), undefined);
    assert.equal(p.calls.length, 1);
  }
});

test("only one verified selection can start a preview in the current Work tab", async () => {
  for (const edit of [p => p.log.selected.clear(), p => p.log.selected.add(p.log.rows[0].sha),
    p => { p.state.viewing = 2; }, p => { p.state.target = null; }, p => { p.log.busy = true; },
    p => { p.state.entries[1].available = false; }, p => { p.log.snapshot = ""; }, p => p.suspend()]) {
    const p = setup();
    edit(p);
    await p.press("save");
    assert.equal(p.calls.length + p.reads.length, 0);
  }
});

test("stale preview, changed layout and a cancelled request cannot attach or replace a new modal", async () => {
  for (const edit of [p => p.leaveSelection(), p => p.log.revision++, p => p.state.revision++,
    p => { p.log.repo.identity = "different"; }, p => { p.state.target = 7; }, p => p.suspend()]) {
    const p = setup();
    await p.press("save");
    edit(p);
    await p.press("confirm");
    assert.equal(p.calls.length, 1);
  }
  let answer;
  const p = setup(undefined, () => new Promise(ok => { answer = ok; }));
  const old = p.press("save");
  await new Promise(resolve => setImmediate(resolve));
  p.press("close");
  await p.press("list");
  answer(draft);
  await old;
  assert.ok(p.calls[0].signal.aborted);
  assert.equal(p.el("confirm"), undefined);
});

test("a different target, unloaded or ambiguous source, stale generation or invalid duration blocks Go", async () => {
  for (const edit of [{repo: 2}, {target: 7}, {scope: "refs/heads/main"}, {branch: null},
    {sha: sha.slice(0, 12)}, {attached: false}, {status: "unavailable"}, {status: "clock"},
    {status: "expired"}, {duration: "forever", expires: null}, {expires: pin.expires + 1}]) {
    const p = setup(() => ({...listed, pins: [{...pin, ...edit}]}));
    await p.press("list");
    assert.ok(p.button("go").disabled);
    await p.press("go");
    assert.equal(p.calls.length, 1);
    assert.deepEqual(p.reads, []);
  }
});

test("even a detached pin can be removed explicitly without opening or writing a draft", async () => {
  const p = setup(req => req.kind === "pins" ? {...listed, pins: [{...pin, attached: false}]} :
    {...listed, revision: 5, result: "removed", pins: []});
  p.state.target = null;
  p.log.error = "unavailable";
  await p.press("list");
  const old = p.button("remove");
  await p.press("remove");
  old.onclick();
  assert.deepEqual(p.calls.map(c => c.request), [{kind: "pins"}, {kind: "removePin", revision: 4, id: "a"}]);
  assert.deepEqual(p.reads, []);
});

test("Go obtains a fresh draft token only on demand and requires an exact native located response", async () => {
  for (const edit of [{}, {revision: 5}, {observed: created}, {result: "listed"}, {pins: []},
    {pins: [{...pin, target: 7}]}, {pins: [{...pin, attached: false}]}]) {
    const p = setup(req => req.kind === "pins" ? listed : {...listed, result: "located", ...edit});
    p.leaveSelection();
    await p.press("list");
    assert.deepEqual(p.reads, []);
    await p.press("go");
    assert.deepEqual(p.reads, ["open"]);
    assert.deepEqual(p.calls[1].request, {kind: "visitPin", id: "a", ...binding});
    assert.deepEqual(p.jumps, Object.keys(edit).length ? [] : [105]);
  }
});

test("clock rollback, exact expiry and suspension while waiting for native verification all deny a jump", async () => {
  for (const transition of ["clock", "deadline", "pending", "changed", "focus"]) {
    let answer;
    const p = setup(req => req.kind === "pins" ? {...listed, observed: pin.expires - 5} :
      new Promise(ok => { answer = ok; }));
    await p.press("list");
    p.advance(4);
    assert.equal(p.button("go").disabled, false);
    if (transition === "clock") p.wall(-1);
    if (transition === "deadline") p.advance(1);
    const go = p.press("go");
    await new Promise(resolve => setImmediate(resolve));
    if (transition === "clock" || transition === "deadline") assert.equal(p.calls.length, 1);
    else {
      if (transition === "pending") p.wall(5);
      if (transition === "changed") p.state.target = 7;
      if (transition === "focus") p.el("dialog").onclose = () => { p.log.revision++; };
      answer({...listed, result: "located", observed: pin.expires - 5});
    }
    await go;
    assert.deepEqual(p.jumps, []);
  }
});

test("IME Escape and Enter never dismiss or confirm the preview", async () => {
  const p = setup();
  await p.press("save");
  const event = {isComposing: true, stopPropagation() {}, preventDefault() { this.defaultPrevented = true; }};
  for (const key of ["Escape", "Enter"]) {
    const press = {...event, key};
    p.el("dialog").onkeydown(press);
    assert.ok(press.defaultPrevented);
    assert.ok(p.el("dialog").open);
  }
  assert.equal(p.calls.length, 1);
});

test("terminal results or rejected writes never claim persistence or renew stale references", async () => {
  for (const reply of [listed, {...listed, revision: 5, pins: [{...pin, status: "expired"}]},
    {...listed, result: "saved"}, {...listed, result: "exists", revision: 5}, null]) {
    const p = setup(req => {
      if (req.kind === "pins") return listed;
      if (!reply) throw Error("no confirmation");
      return reply;
    });
    await p.press("save");
    await p.press("confirm");
    assert.match(p.el("message").textContent, /unconfirmed/);
    assert.equal(p.calls.length, 2);
    assert.deepEqual(p.jumps, []);
  }
});

test("rechecking a draft after a target change cannot dispatch a visit", async () => {
  let answer;
  const p = setup(undefined, () => new Promise(ok => { answer = ok; }));
  await p.press("list");
  const request = p.press("go");
  p.state.target = 7;
  p.controller.refresh();
  answer(draft);
  await request;
  assert.equal(p.calls.length, 1);
  assert.deepEqual(p.jumps, []);
});

test("after compositionend the first Escape belongs to the IME and a fresh Escape cancels", async () => {
  const p = setup();
  await p.press("save");
  const dialog = p.el("dialog");
  dialog.compositionstart();
  dialog.compositionend();
  const event = {key: "Escape", stopPropagation() {}, preventDefault() { this.defaultPrevented = true; }};
  dialog.onkeydown({...event});
  assert.ok(dialog.open);
  dialog.onkeyup(event);
  dialog.onkeydown({...event});
  assert.equal(dialog.open, false);
  assert.equal(p.calls.length, 1);
});

test("editor references check the draft token on both sides and expose only active matching source metadata", async () => {
  const order = [];
  const other = {id: "b", scope: "hidden", sha: "f".repeat(40)};
  const p = setup(req => {
    order.push(req.kind);
    return {...listed, pins: [pin, ...[{target: 7}, {attached: false}, {status: "unavailable"},
      {status: "expired"}, {status: "clock"}, {repo: 9}].map(item => ({...pin, ...other, ...item}))]};
  }, () => { order.push("open"); return draft; });
  const request = new AbortController();
  const shown = await p.controller.references(draft, request.signal, () => request.abort());
  assert.deepEqual(order, ["open", "pins", "open"]);
  assert.equal(shown.rows.length, 1);
  const [label, hash] = shown.rows[0].children;
  assert.match(label.textContent, /Map.*#7.*HEAD.*review/);
  assert.doesNotMatch(label.textContent, /draft|hidden|\/north|\/south/);
  assert.equal(hash.textContent, sha);
  assert.deepEqual(p.jumps, []);
  assert.equal(shown.remaining(), pin.expires - listed.observed);
  p.state.revision++;
  p.controller.refresh();
  assert.equal(request.signal.aborted, true);
  assert.equal(shown.remaining(), 0);
});

test("a changed saved token before or after the pin list cannot publish editor references", async () => {
  for (const failAt of [1, 2]) {
    let reads = 0;
    const p = setup(undefined, () => ++reads === failAt ? {...draft, token: "another draft"} : draft);
    const request = new AbortController();
    await assert.rejects(p.controller.references(draft, request.signal, () => request.abort()));
    assert.equal(p.calls.length, failAt - 1);
    assert.equal(reads, failAt);
    request.abort();
  }
});

test("cancelling between editor checks prevents a second draft read and any late publication", async () => {
  let finish;
  const p = setup(() => new Promise(resolve => { finish = resolve; }));
  const request = new AbortController();
  const pending = p.controller.references(draft, request.signal, () => request.abort());
  await new Promise(resolve => setImmediate(resolve));
  request.abort();
  finish(listed);
  await assert.rejects(pending);
  assert.deepEqual(p.reads, ["open"]);
  assert.equal(p.calls[0].signal.aborted, true);
});
