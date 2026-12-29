const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");

async function setup() {
  const calls = [];
  let id = 0;
  const invoke = async (name, args) => {
    if (name === "catalog") return {key:"primary-" + ++id, multi_files:true, selected_files:false};
    if (name === "history") {
      const next = args.action.kind === "next";
      return {ticket: next ? "second" : "first", page:{offset:next ? 100 : 0, commits:Array(next ? 1 : 100)}};
    }
    assert.equal(name, "inspect_revision");
    assert.equal(args.request.kind, "union");
    const job = {session:args.session, generation:args.generation, request:structuredClone(args.request.selection)};
    calls.push(job);
    if (job.request.kind.endsWith("cancel")) return null;
    return new Promise(resolve => { job.resolve = resolve; });
  };
  const window = {__TAURI_INTERNALS__:{invoke}};
  vm.runInNewContext(readFileSync(join(__dirname,"../../src/bridge.js"),"utf8"),{window});
  const sg = window.sg;
  await sg.info();
  await sg.read(1,{mode:"page",offset:0});
  await sg.read(2,{mode:"page",offset:100,snapshot:"snapshot"});
  return {sg,calls};
}

const edge = [{offset:0,row:99},{offset:100,row:0}];
const signal = () => new AbortController().signal;

test("only a complete ordinary pair of page positions crosses the bridge", async () => {
  const {sg,calls}=await setup();
  for (const rows of [[],[edge[0]],Array(33).fill(edge[0]),[edge[0],edge[0]],
    [edge[1],{offset:0,row:0,sha:"unknown"}],[edge[0],{offset:100,row:1}],
    [edge[0],{offset:200,row:0}],[edge[0],{offset:0,row:-1}]]) {
    await assert.rejects(sg.selectedFiles({kind:"inspect",rows},signal()));
    await assert.rejects(sg.followFiles({kind:"follow",rows},signal()));
  }
  assert.equal(calls.length,0);
  const a=sg.selectedFiles({kind:"inspect",rows:edge},signal());
  const b=sg.followFiles({kind:"follow",rows:edge},signal());
  for (const job of calls) {
    assert.deepEqual(job.request.rows,[{ticket:"first",row:99},{ticket:"second",row:0}]);
    job.resolve({kind:"files",ticket:job.request.kind+"-ticket"});
  }
  await Promise.all([a,b]);
  await assert.rejects(sg.followFiles({kind:"followstats",ticket:"follow-ticket",parent:1},signal()));
  await assert.rejects(sg.followFiles({kind:"followdiff",ticket:"inspect-ticket",row:0},signal()));
  await assert.rejects(sg.selectedFiles({kind:"diff",ticket:"follow-ticket",row:0},signal()));
  assert.equal(calls.length,2);
  assert.equal(sg.followStatsRequests(),0);
  assert.equal(sg.singleCounts(),0);
  assert.equal(sg.followComparisons(),0);
});

test("a canceled lower comparison cannot spend the independent pin or survive a restart", async () => {
  const {sg,calls}=await setup();
  const a=sg.selectedFiles({kind:"inspect",rows:edge},signal());
  const b=sg.followFiles({kind:"follow",rows:edge},signal());
  calls[0].resolve({kind:"files",ticket:"pinned"});
  calls[1].resolve({kind:"files",ticket:"live"});
  await Promise.all([a,b]);
  const c=new AbortController();
  const late=sg.followFiles({kind:"followdiff",ticket:"live",row:0},c.signal);
  const pinned=sg.selectedFiles({kind:"diff",ticket:"pinned",row:1},signal());
  c.abort();
  assert.deepEqual(calls[4].request,{kind:"followcancel",dismiss:false});
  assert.equal(calls[4].generation,calls[2].generation);
  calls[3].resolve("snapshot");
  calls[2].resolve("obsolete");
  assert.equal(await pinned,"snapshot");
  await assert.rejects(late);
  assert.equal(sg.followComparisons(),1);
  const after=sg.selectedFiles({kind:"diff",ticket:"pinned",row:0},signal());
  await sg.info();
  calls[5].resolve("other owner");
  await assert.rejects(after);
  await assert.rejects(sg.selectedFiles({kind:"diff",ticket:"pinned",row:0},signal()));
  await assert.rejects(sg.followFiles({kind:"followdiff",ticket:"live",row:0},signal()));
});
