const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["selected_files", "follow_changes"].map(name =>
  readFileSync(join(__dirname, "../src/" + name + ".ts"), "utf8")).join("\n");
const script = new vm.Script(ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021 },
}).outputText + "\n({FollowChanges, followCounts, sameFollow})");

function setup(canCount = false) {
  const calls = [], timers = [], controls = new Map();
  let pins = 0;
  class FollowPaths {
    clear() { this.report = undefined; }
    render(report, mode, current, counts) { Object.assign(this, {report, mode, current, counts}); }
  }
  function node(tag, text = "", id = "") {
    const n = { dataset:{}, textContent:text, append(){}, prepend(){}, before(){}, replaceChildren(){}, setAttribute(){} };
    controls.set(id, n);
    return n;
  }
  const window = {
    setTimeout: cb => timers.push(cb),
    sg: {
      followFiles: (req, signal) => new Promise((resolve,reject) => calls.push({req,signal,resolve,reject})),
      closeFollow: async () => {},
    },
  };
  const api = script.runInNewContext({ window, selectedNode:node, FollowPaths, AbortController,
    ui:node, selectedAction: (text, id, click) => Object.assign(node("button",text,id), { click }) });
  const rows = Array.from({length:35}, (_,i) => ({sha:(i+1).toString(16).padStart(40,"0"), parents:[]}));
  const log = {repo:{id:1}, scope:"HEAD", snapshot:"current", offset:0, rows, selected:new Set()};
  const view = new api.FollowChanges(log, canCount, () => { pins++; });
  return { api, log, view, calls, ui:id => controls.get("follow-" + id), pins:() => pins,
    choose(...ids) {
      log.selected = new Set(ids.map(i => rows[i].sha));
      view.refresh();
    },
    async flush() {
      timers.splice(0).forEach(f => f());
      await Promise.resolve();
    },
    reply(...ids) {
      const selected = ids.map(i => ({source:1,commit:rows[i].sha,parent:null,parent_number:null,parent_count:0}));
      return {kind:"files",ticket:"grant",report:{selected,sources:[{source:1}],
        rows:[{id:0,source:1,label:"one.txt",changes:[{selected:0,kind:"added"}]}]}};
    },
  };
}

test("arrow repeats coalesce before any read and a late reply cannot replace the active file list",async () => {
  const {choose,flush,view,reply,calls,ui} = setup();
  choose(1);
  choose(2);
  choose(3,4);
  await flush();
  assert.equal(calls.length,1);
  const first = calls[0];
  assert.deepEqual(Array.from(first.req.rows,x=>x.row),[3,4]);
  choose(5);
  assert(first.signal.aborted);
  assert.equal(ui("changes").dataset.state,"loading");
  await flush();
  const expected = reply(5);
  calls[1].resolve(expected);
  await view.settled();
  first.resolve(reply(3,4));
  await Promise.resolve();
  assert.equal(view.paths.report,expected.report);
  assert.equal(ui("changes").dataset.state,"ready");
  choose(5);
  await flush();
  assert.equal(calls.length,2);
});

test("a different checkout, even at the same SHA, cannot inherit this ticket or a pending diff",async () => {
  const {choose,flush,view,reply,calls,log,ui,pins} = setup();
  choose(2);
  await flush();
  calls[0].resolve(reply(2));
  await view.settled();
  ui("open").click();
  assert.equal(pins(),1);
  view.compare(0);
  assert.equal(calls[1].req.kind,"followdiff");
  log.repo = {id:1};
  ui("open").click();
  assert.equal(pins(),1);
  view.refresh();
  assert(calls[1].signal.aborted);
  calls[1].reject(Error("late"));
  await flush();
  assert(!view.paths.report && ui("diff").hidden);
  view.pause();
  assert(calls[2].signal.aborted);
  calls[2].resolve(reply(2));
  await view.settled();
  assert(!view.paths.report);
});

test("manager-only counts start on single Table, cancel on mode change and reject the wrong commit",async () => {
  const {choose,flush,view,reply,calls,ui,log} = setup(true);
  choose(1);
  await flush();
  calls[0].resolve(reply(1));
  await view.settled();
  ui("list").click();
  assert.equal(calls.length,1);
  ui("table").click();
  assert.equal(calls[1].req.kind,"followstats");
  assert.equal(calls[1].req.parent,null);
  ui("tree").click();
  const result = {kind:"stats",commit:log.rows[1].sha,parent:null,rows:[{id:0,added:0,removed:2}]};
  calls[1].resolve(result);
  await view.settled();
  assert(calls[1].signal.aborted && !view.paths.counts);
  ui("table").click();
  calls[2].resolve({...result,commit:log.rows[2].sha});
  await view.settled();
  assert(!ui("retry").hidden && !view.paths.counts);
  choose(1,2);
  await flush();
  calls[3].resolve(reply(1,2));
  await view.settled();
  assert.equal(calls.length,4);
  assert.equal(view.paths.mode,"table");
  assert(!view.paths.counts);
});

test("unavailable, shallow, oversized and empty selections do not start reads", async () => {
  const {choose,flush,view,calls,log,ui} = setup();
  choose();
  choose(...Array.from({length:33},(_,i)=>i));
  log.shallow = true;
  choose(1);
  log.shallow = false;
  log.error = "History changed";
  choose(2);
  await flush();
  assert.equal(calls.length,0);
  assert(ui("open").disabled && !view.paths.report);
});

test("a statistics response must cover exactly the issued path IDs, including unknown counts", () => {
  const {api,reply} = setup();
  const {report} = reply(2);
  const row = {id:0,added:null,removed:null};
  const result = {commit:report.selected[0].commit,parent:null,rows:[row]};
  assert.equal(api.followCounts(report,result).get(0).added,null);
  for (const bad of [{id:2},{added:0},{added:-1,removed:1},{added:2**54,removed:0}]) {
    assert.throws(()=>api.followCounts(report,{...result,rows:[{...row,...bad}]}));
  }
  report.rows.push({id:1});
  assert.throws(()=>api.followCounts(report,result));
  assert.throws(()=>api.followCounts(report,{...result,rows:[row,row]}));
});

test("an adjacent page preserves the same file list and counts, but eviction revokes them",async () => {
  const {choose,flush,view,calls,reply,log,ui} = setup(true);
  choose(1);
  await flush();
  calls[0].resolve(reply(1));
  await view.settled();
  ui("table").click();
  const report = view.paths.report;
  log.busy = log.paging = true;
  view.refresh();
  assert(ui("open").disabled);
  calls[1].resolve({kind:"stats",commit:log.rows[1].sha,parent:null,rows:[{id:0,added:0,removed:2}]});
  await view.settled();
  log.busy = log.paging = false;
  log.rows = [...log.rows, {sha:"f".repeat(40),parents:[]}];
  view.refresh();
  await flush();
  assert.equal(view.paths.report,report);
  assert.equal(view.paths.counts.get(0).removed,2);
  assert(!ui("open").disabled);
  assert.equal(calls.length,2);
  log.rows = log.rows.slice(2);
  view.refresh();
  assert(!view.paths.report);
  assert(ui("open").disabled);
});
