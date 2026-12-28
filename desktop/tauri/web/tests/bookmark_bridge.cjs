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
const retention = {...visit, kind:"retention", duration:"24h", setDefault:false};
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

test("retention sends only an allowed choice and a native ticket for the selected row", async () => {
  const {calls, send} = await setup();
  for (const duration of ["24h", "3d", "7d", "30d", "forever"]) {
    for (const setDefault of [false, true]) {
      const reply = send({...retention, duration, setDefault});
      const call = calls.at(-1);
      assert.equal(call.name, "commit_bookmarks");
      assert.deepEqual(call.args, {session:"primary", generation:calls.length, request:{
        kind:"retention", revision:1, id, duration, setDefault, row:{ticket:"tail", row:0}
      }});
      call.resolve({revision:2});
      assert.deepEqual(await reply, {revision:2});
    }
  }
});

test("retention rejects client clocks, implicit defaults, invalid choices and stale rows before IPC", async () => {
  const {calls, send} = await setup();
  for (const duration of ["", "1d", "3D", "7d ", "forever\n", 24, null, undefined, ["24h"], {}]) {
    await assert.rejects(send({...retention, duration}));
  }
  for (const setDefault of ["false", 0, 1, null, undefined, [], {}]) {
    await assert.rejects(send({...retention, setDefault}));
  }
  for (const request of [
    {...visit, kind:"retention", duration:"3d"}, {...visit, kind:"retention", setDefault:true},
    {...retention, now:10}, {...retention, savedAt:10}, {...retention, expiresAt:null},
    {...retention, modifiedAt:1}, {...retention, clockFloor:0}, {...retention, revision:null},
    {...retention, revision:2 ** 53}, {...retention, id:null}, {...retention, id:[id]},
    {...retention, id:id.toUpperCase()}, {...retention, id:id.replace("-4", "-1")},
    {...retention, row:null}, {...retention, row:{...visit.row, ticket:"first"}},
    {...retention, row:{offset:100, row:1}}, {...retention, row:{offset:200, row:0}},
    {...save, duration:"7d"}, {...visit, setDefault:true}
  ]) await assert.rejects(send(request));
  assert.equal(calls.length, 0);
});

test("ungranted roles and malformed or oversized bookmark requests never dispatch", async () => {
  const disabled = await setup(false);
  for (const request of [list, save, visit, retention, remove]) await assert.rejects(disabled.send(request), /unavailable/);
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

test("retention replies cannot outlive their signal, log, generation or window", async () => {
  const {calls, send, catalog, sg} = await setup();
  const controller = new AbortController();
  const cancelled = send(retention, controller);
  controller.abort();
  assert.deepEqual(calls[1], {name:"stop_review", args:{session:"primary", generation:1, panel:"bookmarks"}});
  calls[0].resolve("too late");
  await assert.rejects(cancelled, /Cancelled/);
  await assert.rejects(send(retention, controller), /Cancelled/);

  const old = send(retention), current = send(list);
  calls[3].resolve("newer");
  assert.equal(await current, "newer");
  calls[2].resolve("older");
  await assert.rejects(old, /Cancelled/);

  const previous = send(retention);
  await sg.read(3, {mode:"page", offset:0});
  calls[4].resolve("old page");
  await assert.rejects(previous, /Cancelled/);
  await assert.rejects(send(retention), /Reopen/);

  const waiting = send({...retention, row:save.row});
  catalog.key = "replacement";
  await sg.info();
  calls[5].resolve("old session");
  await assert.rejects(waiting, /Cancelled/);
  assert.equal(calls.length, 6);
});
