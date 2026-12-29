const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const sources = ["selected_panel", "selected_files", "follow_changes", "single_follow"];
const source = sources.map(name => readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const code = ts.transpileModule(source, {compilerOptions:{target:ts.ScriptTarget.ES2021}}).outputText;
const script = new vm.Script(code + "\n({SingleFollow, selectedCapture, ordinaryUnion, selectedDiffMatches})");

function setup() {
  const nodes = new Map(), timers = [], calls = [], selections = [];
  let closes = 0, pins = 0;
  function node() {
    const element = {dataset:{}, children:[], setAttribute(){}, before(){},
      append(...items) { this.children.push(...items); },
      replaceChildren(...items) { this.children = items; },
      set id(value) { nodes.set(value, this); }};
    return element;
  }
  class FollowPaths {
    constructor(root, select, compare) { Object.assign(this, {root, select, compare}); }
    clear() { this.report = undefined; }
    render(report, mode, active, counts) { Object.assign(this, {report, mode, active, counts}); }
  }
  const send = (request, signal) => new Promise((resolve,reject) => calls.push({request,signal,resolve,reject}));
  const sg = {singleFiles:send, followFiles:send, closeFollow:async () => {closes++;}};
  const api = script.runInNewContext({
    window:{sg,setTimeout:fn=>timers.push(fn)}, document:{createElement:node}, ui:node, FollowPaths, AbortController,
    changeLabel:name => name, displayedPatchCounts:() => { throw Error("Unexpected count"); },
  });
  const sha = i => (i+1).toString(16).padStart(40,"0");
  const rows = Array.from({length:300}, (_,i) => ({sha:sha(i),parents:[sha(i+1)]}));
  const h = {repo:{id:7,identity:"catalog-1",name:"Map",available:true}, scope:"HEAD",
    snapshot:"snap",head:sha(0),branch:"main",offset:300,rows,selected:new Set()};
  const view = new api.SingleFollow(h, () => pins++, (...args) => selections.push(args),true);
  const ui = id => nodes.get("follow-" + id);
  const reply = (indices, changes = ["deleted","added"]) => ({
    kind:"files",ticket:"current",report:{
      sources:[{source:7,name:"Map",path:h.scope}],
      selected:indices.map(i => ({
        source:7, commit:rows[i].sha, parent:rows[i].parents[0]??null,
        parent_count:rows[i].parents.length, parent_number:rows[i].parents.length ? 1 : null,
      })),
      rows:[{id:0,source:7,label:"정원/file",parts:["정원","file"],
        changes:changes.map((kind,selected)=>({selected,kind,counterpart:null}))}],
    },
  });
  return {api,h,rows,ui,view,calls,selections,reply,closes:()=>closes,pins:()=>pins,
    select(...ids) {
      h.active = ids[0];
      h.selected = new Set(ids.map(i => h.rows[i].sha));
      view.refresh();
    },
    async flush() {
      for (const fn of timers.splice(0)) fn();
      await Promise.resolve();
    },
  };
}

function accumulated(report) {
  const selected = report.selected.map(c=>c.commit).reverse();
  return {kind:"accumulated",base:report.selected.at(-1).parent,revision:selected.at(-1),
    selected, no_net_changes:true,text:null};
}

function separate(report, reason) {
  return {kind:"separate",reason,edges:report.rows[0].changes.map(change => {
    const {commit,parent} = report.selected[change.selected];
    return {commit, parent, text:"patch"};
  })};
}

async function load(h) {
  h.select(100,99);
  await h.flush();
  const reply = h.reply([99,100]);
  h.calls.at(-1).resolve(reply);
  await h.view.settled();
  assert.equal(h.ui("changes").dataset.state,"ready");
  return reply.report;
}

test("ordinary ranges coalesce across a page seam and cannot request line counts", async () => {
  const h=setup();
  h.select(9);
  h.select(9,10);
  h.select(12,13,14);
  await load(h);
  assert.equal(h.calls.length,1);
  assert.deepEqual(structuredClone(h.calls[0].request), {kind:"follow", rows:[{offset:300,row:99},{offset:400,row:0}]});
  assert.equal(h.closes(),0);
  for (const mode of ["tree","list","table"]) {
    h.ui(mode).onclick();
    assert.equal(h.view.paths.mode,mode);
    assert.equal(h.view.paths.counts,null);
    assert(h.ui("count").hidden);
    h.ui("count").onclick();
  }
  assert.equal(h.calls.length,1);
  assert(h.ui("diff").hidden);
  h.ui("open").onclick();
  assert.equal(h.pins(),1);
  h.h.busy=h.h.paging=true;
  h.view.refresh();
  assert(h.ui("open").disabled);
  h.h.busy=h.h.paging=false;
  h.h.offset-=100;
  h.h.rows=[...Array(100),...h.h.rows];
  h.view.refresh();
  assert.equal(h.closes(),0);
  assert(h.view.paths.report);
  h.select(105);
  assert.equal(h.closes(),1);
  assert(!h.view.paths.report && h.ui("diff").hidden);
});

test("a reverted path remains in the union after a No changes comparison",async () => {
  const h=setup(), report=await load(h);
  h.view.paths.select(0);
  h.view.paths.compare(0);
  const job=h.calls.at(-1);
  assert.deepEqual(structuredClone(job.request),{kind:"followdiff",ticket:"current",row:0});
  job.resolve({kind:"diff",diff:accumulated(report)});
  await h.view.settled();
  assert.equal(h.ui("diff").dataset.state,"same");
  assert.equal(h.ui("diff").children[0].children[0].textContent,"No changes");
  h.ui("back").onclick();
  assert(h.ui("diff").hidden && h.view.paths.report.rows.length===1);
  assert.equal(h.view.paths.active,0);
  assert.equal(h.calls.length,2);
});

test("late replies cannot publish into another tab, scope, selection, or canceled comparison",async () => {
  for (const replace of [h=>h.h.repo.identity="other", h=>h.h.snapshot="other",
    h=>h.h.scope="ALL", h=>h.h.head=h.rows[1].sha, h=>h.select(7), h=>h.view.pause()]) {
    const h=setup(), report=await load(h);
    h.view.paths.compare(0);
    const job=h.calls.at(-1);
    replace(h);
    h.view.refresh();
    assert(job.signal.aborted);
    job.resolve({kind:"diff",diff:accumulated(report)});
    await Promise.resolve();
    assert(h.ui("diff").hidden && !h.view.paths.report);
    assert.equal(h.closes(),1);
  }
  const h=setup();
  h.select(0,1);
  await h.flush();
  const late=h.calls[0];
  await load(h);
  late.resolve(h.reply([0,1]));
  await Promise.resolve();
  assert.equal(h.view.paths.report.selected[0].commit,h.rows[99].sha);
});

test("wrong source, raw row, counterpart or duplicate events cannot populate an ordinary union",async () => {
  for(const mutate of [r=>r.sources[0].path="ALL",r=>r.rows[0].id=1,
    r=>r.selected[1].commit="wrong",r=>r.selected[0].parent_count=2,
    r=>r.rows[0].changes[0].counterpart=1,r=>r.rows[0].changes[1].selected=0,
    r=>r.rows[0].changes[0].kind="renamed_from",r=>r.rows[0].changes=[]]) {
    const h=setup();
    h.select(0,1);
    await h.flush();
    const bad=h.reply([0,1]);
    mutate(bad.report);
    h.calls[0].resolve(bad);
    await h.view.settled();
    assert.equal(h.ui("changes").dataset.state,"error");
    assert(!h.view.paths.report && h.ui("open").disabled);
  }
  const h=setup();
  h.select(...Array.from({length:33},(_,i)=>i));
  await h.flush();
  assert.equal(h.calls.length,0);
  assert.match(h.ui("status").textContent,/32/);
});

test("a merge, a gap, a move candidate or a recreated path accepts only the selected edges",async () => {
  for(const reason of ["merge","gap","move","recreated","type"]) {
    const h=setup(), r=h.reply([0,1], ["modified","modified"]).report;
    const row=r.rows[0];
    if(reason==="merge") r.selected[0].parent_count=2;
    if(reason==="gap") r.selected[0].parent=h.rows[3].sha;
    if(reason==="move") {
      row.changes[0].kind="deleted";
      r.rows.push({id:1,source:7,label:"moved",parts:["moved"],changes:[{selected:0,kind:"added",counterpart:null}]});
    }
    if(reason==="recreated") {
      row.changes[0].kind="added";
      row.changes[1].kind="deleted";
    }
    if(reason==="type") row.changes[0].kind="type_changed";
    const label=reason==="merge"?"A merge is selected. Each comparison uses parent 1.":
      reason==="gap"?"Selected commits are not one contiguous first-parent chain.":
      "Path history is ambiguous. Showing individual selected comparisons.";
    const comparison=separate(r,label);
    assert(!h.api.selectedDiffMatches(r,row,accumulated(r),true),reason);
    assert(h.api.selectedDiffMatches(r,row,comparison,true),reason);
    comparison.edges.pop();
    assert(!h.api.selectedDiffMatches(r,row,comparison,true),reason);
  }
});

test("Back rechecks the list if a comparison failed", async () => {
  const h=setup();
  await load(h);
  h.view.paths.compare(0);
  h.calls[1].reject(Error("stale"));
  await h.view.settled();
  assert.equal(h.ui("diff").dataset.state,"error");
  h.ui("back").onclick();
  assert.equal(h.closes(),1);
  assert(!h.view.paths.report && h.ui("diff").hidden);
  await h.flush();
  assert.equal(h.calls[2].request.kind,"follow");
  h.calls[2].resolve(h.reply([99,100]));
  await h.view.settled();
  assert(h.ui("retry").hidden && h.view.paths.report);
});

test("a pending automatic union yields to paging and cannot publish late", async () => {
  const h=setup();
  h.select(99,100);
  await h.flush();
  const prior=h.calls[0];
  h.h.busy=h.h.paging=true;
  h.view.refresh();
  assert(prior.signal.aborted);
  prior.resolve(h.reply([99,100]));
  await h.view.settled();
  assert(!h.view.paths.report);
  h.h.busy=h.h.paging=false;
  h.view.refresh();
  await h.flush();
  assert.equal(h.calls.length,2);
  h.calls[1].resolve(h.reply([99,100]));
  await h.view.settled();
  assert(h.view.paths.report);
});
