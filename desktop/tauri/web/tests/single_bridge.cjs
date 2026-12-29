const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");

async function setup() {
  let id = 0;
  const calls = [];
  const invoke = async (name, args) => {
    if (name === "catalog") return { key: "viewer-" + ++id };
    if (name === "history") return {ticket: "page-" + id, page:{offset:0, commits:[{},{}]}};
    assert.equal(name, "inspect_revision");
    const call = structuredClone(args);
    calls.push(call);
    if (args.request.kind === "cancelsingle") return null;
    return new Promise(resolve => { call.resolve = resolve; });
  };
  const window = {__TAURI_INTERNALS__:{invoke}};
  vm.runInNewContext(readFileSync(join(__dirname, "../../src/bridge.js"), "utf8"), {window});
  const sg = window.sg;
  await sg.info();
  await sg.read(1, {mode:"page",offset:0});
  const read = (request, controller = new AbortController()) => sg.singleFiles(request, controller.signal);
  return {sg, calls, read};
}
const row = {offset:0, row:1, counts:false};

test("the lower panel accepts only an existing row and path or table intent", async () => {
  const {sg,calls,read} = await setup();
  for (const bad of [null,{}, {...row, row:2}, {...row,row:-1}, {...row,row:0.1},
    {...row,offset:100}, {...row,counts:1}, {...row,offset:-100}, {...row,ticket:'x'},
    {...row,path:'untrusted'}, {...row,sha:'x'}, {...row,parent:1}]) await assert.rejects(read(bad));
  assert.equal(calls.length,0);
  for (const counts of [false,true]) {
    const pending = read({...row,counts});
    const call=calls.at(-1);
    assert.deepEqual(call.request,{kind:"single",ticket:"page-1",row:1,counts});
    call.resolve({sha:"id"});
    assert.equal((await pending).sha, "id");
  }
  assert.equal(sg.singleReads(),1);
  assert.equal(sg.singleCounts(),1);
  assert.equal(sg.statisticsRequests(),0);
  assert.equal(sg.followRequests(),0);
});

test("a delayed panel cannot replace a newer result or another session", async () => {
  const {sg,calls,read} = await setup();
  const old=read(row), fresh=read({...row,row:0});
  calls[1].resolve("fresh");
  assert.equal(await fresh,"fresh");
  calls[0].resolve("prior");
  await assert.rejects(old);
  const other=read(row);
  await sg.info();
  calls[2].resolve("stale");
  await assert.rejects(other);
  await assert.rejects(read(row));
  assert.equal(calls.length,3);
});

test("a lower-panel abort cannot dismiss a Space snapshot", async () => {
  const {sg,calls,read} = await setup();
  const c=new AbortController();
  const live=read(row,c);
  const viewer=sg.revision(7,{kind:"open",mode:"details",offset:0,row:1});
  c.abort();
  assert.equal(calls.length,3);
  assert.deepEqual(calls[2],{session:"viewer-1",generation:calls[0].generation,request:{kind:"cancelsingle"}});
  calls[0].resolve("late");
  await assert.rejects(live);
  calls[1].resolve("pinned");
  assert.equal(await viewer,"pinned");
});
