// Renderer-only checks. No Git worker, remote, credentials or native dialog.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["ime", "history", "changes", "overview", "fetch_review"]
  .map(name => readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\nFetchReview");

const head = "a".repeat(40);
const tip = "b".repeat(40);
const upstream = "refs/remotes/origin/main";
const update = { upstream, before: tip, after: head, count: 1 };
const receipt = { time: 1000, state: "updated", bytes: 345, objects: 3, updates: [update] };
const result = { kind: "result", group: 17, receipt };
const cancelled = { kind: "cancelled" };

function scope() {
  const member = { branch: "main", head, upstream, tip };
  const family = {
    id: 17, transport: "https", host: "fixture.invalid", incremental: true,
    blocked: null, previous: null, members: [{ ...member, repo: 2 }, { ...member, branch: "review", repo: 0 }],
  };
  const other = { ...family, id: 25, members: [{ ...member, repo: 1 }], blocked: "Unsupported settings" };
  return { kind: "review", revision: 9, token: "opaque-test-review", groups: [family, other] };
}

function all(node) { return [node, ...node.children.flatMap(all)]; }

function harness({ experiment = true, review = scope, request = () => result, cancel = () => cancelled } = {}) {
  const calls = [];
  const state = { revision: 9, viewing: 1, target: 3, tabs: [2, 1, 0],
    entries: [0, 1, 2, 3].map(id => ({
      id, family: id % 2, name: ["한글", "Cliffs", "<script>\u202e", "Outside pin"][id],
      alias: "Map", path: "/never-return-to-host/" + id,
    })) };
  function node(tag) {
    return {
      tag, children: [], dataset: {}, events: {}, value: "", open: false, checked: false, text: "",
      get textContent() { return this.text + this.children.map(c => c.textContent).join(""); },
      set textContent(text) { this.children = []; this.text = text; },
      addEventListener(key, handler) { this.events[key] = handler; }, setAttribute() {},
      append(...items) { this.children.push(...items); },
      replaceChildren(...items) { this.children = items; },
      showModal() { this.open = true; }, close() { this.open = false; },
      focus() { document.activeElement = this; },
    };
  }
  const document = { body: node("body"), createElement: node,
    querySelector: () => all(document.body).find(n => n.open) };
  let expire;
  const window = { addEventListener() {},
    setTimeout(fn, ms) { assert.equal(ms, 300000); expire = fn; return 1; },
    clearTimeout() { expire = undefined; } };
  const FetchReview = script.runInNewContext({ document, window });
  const panel = new FetchReview(() => state, async action => {
    calls.push({ ...action });
    return { review, request, cancel }[action.kind]();
  }, experiment);
  const nodes = () => all(document.body);
  const el = key => nodes().find(item => item.id === "fetch-" + key);
  const boxes = () => nodes().filter(item => item.type === "radio");
  function choose(group = 17) {
    const box = boxes().find(item => item.dataset.fetchSelect === String(group));
    assert.ok(box && !box.disabled);
    for (const item of boxes()) item.checked = item === box;
    box.onchange();
  }
  panel.button.onclick();
  return { panel, calls, state, document, nodes, el, boxes, choose, expire: () => expire() };
}

test("offline readiness renders every Open Tab literally, with no execution or login control", async () => {
  const reply = scope();
  reply.groups[0].previous = receipt;
  const { panel, calls, state, el, boxes, nodes } = harness({ experiment: false, review: () => reply });
  const before = JSON.stringify(state);
  await panel.settled();
  assert.deepEqual(calls, [{ kind: "review", revision: 9 }]);
  assert.equal(el("request"), undefined);
  assert.deepEqual(boxes(), []);
  assert.deepEqual(nodes().filter(n => n.tag === "input").map(n => n.type), ["search"]);
  const text = el("dialog").textContent;
  for (const value of ["Offline HTTPS", "한글", "<script>\\u202e", "Cliffs", upstream, head, tip,
    "fixture.invalid", "Unsupported settings", "Last attempt", "345 pack bytes", "1 of 1"]) {
    assert.ok(text.includes(value), value);
  }
  assert.doesNotMatch(text, /opaque-test-review|never-return-to-host|Outside pin/);
  el("close").onclick();
  await panel.settled();
  assert.deepEqual(calls[1], { kind: "cancel" });
  assert.equal(JSON.stringify(state), before);
});

test("one whole linked group stays visible through filtering and can only request native consent once", async () => {
  let finish;
  const { panel, calls, el, boxes, choose } = harness({ request: () => new Promise(done => finish = done) });
  await panel.settled();
  assert.equal(boxes().length, 1);
  assert.ok(!boxes()[0].checked && el("request").disabled);
  el("request").onclick();
  assert.equal(calls.length, 1);
  choose();
  el("search").value = "cliffs";
  el("search").oninput({});
  assert.ok(!el("groups").children[0].hidden);
  assert.match(el("count").textContent, /selected group/);
  el("request").onclick();
  assert.ok(el("close").disabled && el("request").disabled && el("refresh").disabled);
  panel.close();
  el("request").onclick();
  el("refresh").onclick();
  assert.ok(el("dialog").open);
  assert.deepEqual(calls.slice(1), [{ kind: "request", token: "opaque-test-review", group: 17 }]);
  finish(result);
  await panel.settled();
  assert.match(el("result").textContent, /updated.*1 newly reachable commit/);
  assert.ok(el("request").disabled && !el("close").disabled);
  el("request").onclick();
  assert.equal(calls.length, 2);
  el("refresh").onclick();
  await panel.settled();
  assert.ok(el("request").disabled && !boxes()[0].checked);
  assert.equal(el("result").textContent, "");
});

test("a second choice replaces the first by native group ID, independent of duplicate aliases", async () => {
  const reply = scope();
  reply.groups[1].blocked = null;
  const { panel, choose, calls, el } = harness({ review: () => reply, request: () => cancelled });
  await panel.settled();
  choose();
  choose(25);
  el("request").onclick();
  await panel.settled();
  assert.deepEqual(calls.slice(1), [{ kind: "request", token: "opaque-test-review", group: 25 }]);
});

test("a full URL is never a host label and cannot become a selectable destination", async () => {
  const reply = scope();
  reply.groups[0].host = "https://fixture.invalid/internal";
  const { panel, boxes, el } = harness({ review: () => reply });
  await panel.settled();
  assert.equal(boxes().length, 0);
  assert.doesNotMatch(el("dialog").textContent, /https:|internal/);
  assert.match(el("dialog").textContent, /Host unavailable/);
});

test("new tracking refs, local bare and unchanged observations are distinct from unconfirmed results", async () => {
  for (const fresh of [true, false]) {
    const reply = scope();
    Object.assign(reply.groups[0], { transport: "local", host: null, incremental: false });
    if (fresh) for (const member of reply.groups[0].members) member.tip = null;
    const next = { ...receipt, bytes: 0, objects: 0, state: fresh ? "updated" : "unchanged",
      updates: [fresh ? { ...update, before: null } : { ...update, after: tip, count: 0 }] };
    const { panel, el, choose } = harness({ review: () => reply, request: () => ({ ...result, receipt: next }) });
    await panel.settled();
    assert.match(el("groups").textContent, /Local bare/);
    choose();
    el("request").onclick();
    await panel.settled();
    assert.match(el("result").textContent, fresh ? /New ref/ : /unchanged.*0 of 1/);
  }
});

test("lost, misbound or unknown results require checking refs; cancel and failure are terminal too", async () => {
  const attempt = state => ({ ...result, receipt: { ...receipt, state, updates: [] } });
  for (const [request, message] of [
    [() => { throw Error("private worker details"); }, /unknown/],
    [() => ({ ...result, group: 25 }), /unknown/],
    [() => ({ ...result, receipt: { ...receipt, updates: [{ ...update, before: null }] } }), /unknown/],
    [() => ({ ...result, receipt: { ...receipt, updates: [{ ...update, after: "" }] } }), /unknown/],
    [() => attempt("unknown"), /unknown/],
    [() => attempt("failed"), /failed/],
    [() => cancelled, /Cancelled/],
  ]) {
    const { panel, el, choose, calls } = harness({ request });
    await panel.settled();
    choose();
    el("request").onclick();
    await panel.settled();
    const output = el("result").textContent + el("status").textContent;
    assert.match(output, message);
    assert.doesNotMatch(output, /private worker|updated/);
    if (message.test("unknown")) assert.match(output, /Check local refs.*No automatic retry/);
    el("request").onclick();
    assert.ok(el("request").disabled);
    assert.equal(calls.length, 2);
  }
});

test("expired or stale reviews never submit, including clicks on detached choices", async () => {
  for (const reason of ["timer", "revision", "stop"]) {
    const { panel, el, choose, state, expire, calls, boxes } = harness();
    await panel.settled();
    choose();
    const old = boxes()[0];
    if (reason === "timer") expire();
    else if (reason === "revision") state.revision++;
    else el("stop").onclick();
    old.onchange();
    el("request").onclick();
    await panel.settled();
    assert.match(el("status").textContent, /expired|Stopped/);
    assert.deepEqual(calls.map(c => c.kind), ["review", "cancel"]);
    assert.equal(boxes().length, 0);
  }
});

test("wrong revision, missing, repeated or cross-family members cannot create a ticket", async () => {
  for (const change of [
    reply => reply.revision++,
    reply => reply.groups.pop(),
    reply => reply.groups[1].id = 17,
    reply => reply.groups[0].members[0].repo = 0,
    reply => reply.groups[0].members.push(...reply.groups.pop().members),
    reply => reply.token = "",
  ]) {
    const reply = scope();
    change(reply);
    const { panel, el, boxes } = harness({ review: () => reply });
    await panel.settled();
    assert.match(el("status").textContent, /Could not verify/);
    assert.equal(boxes().length, 0);
  }
});

test("a group larger than four is blocked intact, with no subset option", async () => {
  const reply = scope();
  const { panel, el, state, boxes } = harness({ review: () => reply });
  for (const id of [4, 5, 6]) {
    state.tabs.push(id);
    state.entries.push({ id, family: 0, name: "Linked " + id });
    reply.groups[0].members.push({ ...reply.groups[0].members[0], repo: id });
  }
  await panel.settled();
  assert.match(el("groups").textContent, /More than four.*Linked 6/);
  assert.equal(boxes().length, 0);
});

test("cancelling a pending review orders reopen after revoke and discards the delayed old reply", async () => {
  let first, revoke, reads = 0;
  const { panel, el, calls } = harness({
    review: () => reads++ === 0 ? new Promise(done => first = done) : scope(),
    cancel: () => new Promise(done => revoke = done),
  });
  panel.close();
  panel.open();
  assert.deepEqual(calls.map(c => c.kind), ["review", "cancel"]);
  revoke(cancelled);
  await panel.settled();
  const old = scope();
  old.groups[0].host = "stale.invalid";
  first(old);
  await new Promise(done => setImmediate(done));
  assert.equal(reads, 2);
  assert.doesNotMatch(el("dialog").textContent, /stale.invalid/);
  assert.match(el("dialog").textContent, /fixture.invalid/);
});

test("Korean composition and Enter only filter groups; Escape and Find stay local to the dialog", async () => {
  const { panel, el, calls, document } = harness();
  await panel.settled();
  const input = el("search");
  const enter = { key: "Enter", code: "Enter", preventDefault() {} };
  const find = { code: "KeyF", ctrlKey: true, preventDefault() {} };
  el("dialog").events.keydown(find);
  assert.equal(document.activeElement, input);
  input.events.compositionstart();
  input.value = "한글".normalize("NFD");
  input.oninput({ isComposing: true });
  assert.match(el("count").textContent, /2 of 2/);
  el("dialog").oncancel({ preventDefault() {} });
  input.events.compositionend();
  input.onkeydown(enter);
  assert.equal(document.activeElement, input);
  assert.match(el("count").textContent, /1 of 2/);
  input.onkeyup(enter);
  input.onkeydown({ ...enter, key: "Escape" });
  assert.equal(document.activeElement, el("groups"));
  assert.equal(input.value, "");
  assert.equal(calls.length, 1);
});
