const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");

const code = readFileSync(join(__dirname, "../../src/bridge.js"), "utf8");
const id = "12345678-abcd-4234-9234-123456789abc";
const list = {kind:"list"};
const save = {kind:"save", revision:0, row:{offset:0, row:99}};
const visit = {kind:"visit", revision:1, id, row:{offset:100, row:0}};
const remove = {kind:"remove", revision:1, id};

async function setup(bookmarks = true) {
  const catalog = {key:"primary", bookmarks};
  const calls = [];
  const invoke = async (name, args) => {
    if (name === "catalog") return catalog;
    if (name === "history") {
      if (args.action.kind === "open") return {page:{offset:0, commits:Array(100)}, ticket:"first"};
      assert.equal(args.action.ticket, "first");
      return {page:{offset:100, commits:[{}]}, ticket:"tail"};
    }
    const call = {name, args:structuredClone(args)};
    calls.push(call);
    if (name === "commit_bookmarks") return new Promise(resolve => { call.resolve = resolve; });
  };
  const window = {__TAURI_INTERNALS__:{invoke}};
  vm.runInNewContext(code, {window});
  const sg = window.sg;
  await sg.info();
  await sg.read(1, {mode:"page", offset:0});
  await sg.read(2, {mode:"page", offset:100, snapshot:"original"});
  const send = (request, controller = new AbortController()) => sg.bookmarks(request, controller.signal);
  return {sg, catalog, calls, send};
}

test("only native row tickets cross the bookmark bridge, including a one-row final page", async () => {
  const {calls, send} = await setup();
  for (const [request, mapped] of [
    [list, list],
    [save, {kind:"save", revision:0, row:{ticket:"first", row:99}}],
    [visit, {kind:"visit", revision:1, id, row:{ticket:"tail", row:0}}],
    [remove, remove]
  ]) {
    const reply = send(request);
    const call = calls.at(-1);
    assert.equal(call.name, "commit_bookmarks");
    assert.deepEqual(call.args, {session:"primary", generation:calls.length, request:mapped});
    call.resolve({revision:1});
    assert.deepEqual(await reply, {revision:1});
  }
});

test("ungranted roles and malformed or oversized bookmark requests never dispatch", async () => {
  const disabled = await setup(false);
  for (const request of [list, save, visit, remove]) await assert.rejects(disabled.send(request), /unavailable/);
  assert.equal(disabled.calls.length, 0);
  const {calls, send} = await setup();
  for (const request of [
    null, {}, [], {kind:"open"}, {kind:"list", path:"ignored"}, {...save, sha:"abc"},
    {...save, id}, {...save, revision:-1}, {...save, revision:0.5}, {...save, revision:2 ** 53},
    {...save, revision:"0"}, {...visit, id:id.toUpperCase()}, {...visit, id:"../../file"},
    {...remove, id:123}, {...remove, row:save.row}, {...remove, id:id + "x"}, {...visit, scope:"HEAD"},
    {...save, row:{...save.row, ticket:"forged"}}, {...save, row:{ticket:"first", row:0}},
    {...save, row:null}, {...save, row:{offset:0, row:100}}, {...save, row:{offset:0, row:-1}},
    {...visit, row:{offset:100, row:1}}, {...visit, row:{offset:100, row:"0"}},
    {...visit, row:{offset:100, row:0.5}}, {...save, row:{offset:1, row:0}},
    {...save, row:{offset:200, row:0}}, {...save, row:{offset:0, row:NaN}}
  ]) await assert.rejects(send(request));
  assert.equal(calls.length, 0);
});

test("a newer bookmark request suppresses late results without canceling another panel", async () => {
  const {calls, send, sg} = await setup();
  const controller = new AbortController();
  const old = send(list), current = send(visit, controller);
  await sg.links({kind:"list", row:save.row}, new AbortController().signal);
  assert.deepEqual(calls[2].args, {session:"primary", generation:1,
    request:{kind:"list", row:{ticket:"first", row:99}}});
  calls[1].resolve("current");
  assert.equal(await current, "current");
  controller.abort();
  calls[0].resolve("stale");
  await assert.rejects(old, /Cancelled/);
  assert.equal(calls.length, 3);
});

test("reading position, revision and signals still receive opaque tickets without page metadata", async () => {
  const {calls, sg} = await setup();
  await sg.remember(100, 96, 7);
  await sg.revision(3, {kind:"open", mode:"files", offset:0, row:99});
  await sg.signals(4, {offset:100, kind:"compare"});
  assert.deepEqual(calls, [
    {name:"remember", args:{session:"primary", ticket:"tail", row:0, first:96, pixel:7}},
    {name:"inspect_revision", args:{session:"primary", generation:3,
      request:{kind:"open", mode:"files", ticket:"first", row:99}}},
    {name:"log_signals", args:{session:"primary", generation:4, request:{kind:"compare", ticket:"tail"}}}
  ]);
});

test("aborting a pending bookmark stops only its original owner and generation", async () => {
  const {calls, send, catalog, sg} = await setup();
  const controller = new AbortController();
  const waiting = send(save, controller);
  catalog.key = "replacement";
  await sg.info();
  controller.abort();
  assert.deepEqual(calls[1], {name:"stop_review", args:{session:"primary", generation:1, panel:"bookmarks"}});
  calls[0].resolve("too late");
  await assert.rejects(waiting, /Cancelled/);
  await assert.rejects(send(list, controller), /Cancelled/);
  await assert.rejects(send(save), /Reopen/);
  assert.equal(calls.length, 2);
});

test("reopening the same offsets or changing windows invalidates pending bookmark replies", async () => {
  const {calls, send, catalog, sg} = await setup();
  const old = send(visit);
  await sg.read(3, {mode:"page", offset:0});
  calls[0].resolve("old log");
  await assert.rejects(old, /Cancelled/);
  await assert.rejects(send(visit), /Reopen/);
  const waiting = send(save);
  catalog.key = "replacement";
  await sg.info();
  calls[1].resolve("old session");
  await assert.rejects(waiting, /Cancelled/);
});
