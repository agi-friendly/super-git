const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");

const code = readFileSync(join(__dirname, "../../src/bridge.js"), "utf8");
const first = {offset:0, row:99}, next = {offset:100, row:0};
const follow = (...rows) => ({kind:"follow", rows});
const diff = (ticket, row = 0) => ({kind:"followdiff", ticket, row});
const stats = (ticket, parent) => ({kind:"followstats", ticket, parent});

async function setup() {
  const calls = [];
  const invoke = async (name, args) => {
    if (name === "catalog") return {key:"primary"};
    if (name === "history") return args.action.kind === "open"
      ? {page:{offset:0}, ticket:"page-1"} : {page:{offset:100}, ticket:"page-2"};
    assert.equal(name, "selected_files");
    assert.equal(args.session, "primary");
    const call = structuredClone(args);
    calls.push(call);
    if (call.request.kind.endsWith("cancel")) return null;
    return new Promise(resolve => { call.resolve = resolve; });
  };
  const window = {__TAURI_INTERNALS__:{invoke}};
  vm.runInNewContext(code, {window});
  const sg = window.sg;
  await sg.info();
  await sg.read(1, {mode:"page", offset:0});
  await sg.read(2, {mode:"page", offset:100, snapshot:"log"});
  const read = (request, controller = new AbortController()) => sg.followFiles(request, controller.signal);
  return {sg, calls, read};
}

test("live rows cross page boundaries with native tickets only and no multi-selection statistics", async () => {
  const {sg, calls, read} = await setup();
  const pending = read(follow({...first, ticket:"fake", path:"ignored"}, {...next, sha:"ignored"}));
  assert.deepEqual(calls[0].request, {kind:"follow", rows:[{ticket:"page-1", row:99}, {ticket:"page-2", row:0}]});
  calls[0].resolve({kind:"files", ticket:"union"});
  await pending;
  await assert.rejects(read(stats("union", null)));
  const patch = read({...diff("union", 4095), source:"ignored", path:"ignored"});
  assert.deepEqual(calls[1].request, diff("union", 4095));
  calls[1].resolve({kind:"diff"});
  await patch;
  assert.equal(sg.followRequests(), 1);
  assert.equal(sg.followStatsRequests(), 0);
});

test("one live row permits only explicit root or first parent statistics on its own ticket", async () => {
  const {sg, calls, read} = await setup();
  const initial = read(follow(first));
  calls[0].resolve({kind:"files", ticket:"single"});
  await initial;
  for (const parent of [null, 1]) {
    const pending = read({...stats("single", parent), commit:"ignored", args:[]});
    assert.deepEqual(calls.at(-1).request, stats("single", parent));
    calls.at(-1).resolve({kind:"stats", rows:[]});
    await pending;
  }
  for (const parent of [0, 2, "1", false, undefined]) await assert.rejects(read(stats("single", parent)));
  for (const row of [-1, 1.5, "0", 4096, NaN]) await assert.rejects(read(diff("single", row)));
  await assert.rejects(read(diff("floating")));
  assert.equal(calls.length, 3);
  assert.equal(sg.followRequests(), 1);
  assert.equal(sg.followStatsRequests(), 2);
  assert.equal(sg.statisticsRequests(), 0);
});

test("bad positions, missing pages and inspector switches do not dispatch", async () => {
  const {sg, calls, read} = await setup();
  const rows = Array.from({length:32}, (_, row) => ({offset:0, row}));
  for (const request of [null, {}, {kind:"follow"}, follow(), follow(null), follow(first, first),
    follow(...rows, next), follow({ticket:"page-1", row:0}), follow({offset:200, row:0}),
    follow({offset:0, row:100}), follow({offset:0, row:-1}), follow({offset:0, row:"0"}),
    {kind:"inspect", rows:[first, next]}, {kind:"cancel", dismiss:true}, {kind:"followcancel", dismiss:true}]) {
    await assert.rejects(read(request));
  }
  const controller = new AbortController();
  await assert.rejects(sg.selectedFiles(follow(first), controller.signal));
  controller.abort();
  await assert.rejects(read(follow(first), controller));
  assert.equal(calls.length, 0);
  const pending = read(follow(...rows));
  assert.equal(calls[0].request.rows.length, 32);
  assert.equal(calls[0].generation, 1);
  calls[0].resolve({kind:"files", ticket:"maximum"});
  await pending;
});

test("abort and dismiss retain independent generations while a pinned response remains valid", async () => {
  const {sg, calls, read} = await setup();
  const controller = new AbortController(), pin = new AbortController();
  const pinned = sg.selectedFiles({kind:"inspect", rows:[first, next]}, pin.signal);
  const loading = read(follow(first), controller);
  controller.abort();
  calls[1].resolve({kind:"files", ticket:"cancelled"});
  await assert.rejects(loading, /Cancelled/);
  await assert.rejects(read(diff("cancelled")));
  const waiting = read(follow(next));
  await sg.closeFollow();
  calls[3].resolve({kind:"files", ticket:"closed"});
  await assert.rejects(waiting, /Cancelled/);
  await assert.rejects(read(diff("closed")));
  calls[0].resolve({kind:"files", ticket:"pin"});
  assert.equal((await pinned).ticket, "pin");
  await sg.closeSelected();
  assert.deepEqual(calls.map(({generation, request:r}) => [generation, r.kind, r.dismiss]), [
    [1, "inspect", undefined], [1, "follow", undefined], [1, "followcancel", false],
    [2, "follow", undefined], [3, "followcancel", true], [2, "cancel", true]
  ]);
});

test("an older reply cannot replace a new live ticket and settled jobs ignore late abort", async () => {
  const {sg, calls, read} = await setup();
  const old = new AbortController(), current = new AbortController();
  const a = read(follow(first), old), b = read(follow(next), current);
  calls[1].resolve({kind:"files", ticket:"current"});
  await b;
  calls[0].resolve({kind:"files", ticket:"stale"});
  await assert.rejects(a, /Cancelled/);
  old.abort();
  current.abort();
  await assert.rejects(read(diff("stale")));
  const patch = read(diff("current"));
  assert.equal(calls.length, 3);
  calls[2].resolve({kind:"diff"});
  await patch;
  await sg.closeFollow();
  await assert.rejects(read(diff("current")));
});

test("leaving Table cancels only its stats job, keeping the same files available for a diff", async () => {
  const {calls, read} = await setup();
  const initial = read(follow(first));
  calls[0].resolve({kind:"files", ticket:"current"});
  await initial;
  const table = new AbortController();
  const counts = read(stats("current", 1), table);
  const patch = read(diff("current"));
  table.abort();
  assert.deepEqual(calls[3], {session:"primary", generation:2, request:{kind:"followcancel", dismiss:false}});
  calls[2].resolve({kind:"diff"});
  assert.equal((await patch).kind, "diff");
  calls[1].resolve({kind:"stats"});
  await assert.rejects(counts, /Cancelled/);
});
