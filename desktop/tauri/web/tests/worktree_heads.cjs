const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["graph", "history", "worktree_heads"].map(name =>
  readFileSync(join(__dirname, "..", "src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const compiled = new vm.Script(outputText + "\n({ WorktreeHeads, LogHistory })");
const a = "a".repeat(40), b = "b".repeat(40);
const commit = {sha:a, parents:[], timestamp:123, subject:"정원", authored_at:"2001-01-01"};
const ref = {kind:"local", name:"refs/heads/topic", object:b, tip:b, symbolic:null, subject:"Sibling", timestamp:0};
const repo = {id:1, identity:"checkout-1", available:true};
const page = {repo:1, identity:repo.identity, snapshot:"known", head:a, scope:"HEAD",
  branch:"main", refs:[ref], offset:0, next:null, next_sha:null, next_parents:null, lanes:[],
  total:null, shallow:false, commits:[commit]};

function fixture(read) {
  const state = {revision:3, tabs:[1], viewing:1, target:2, entries:[1,2,3].map(id => ({
    id, name:"Garden", alias:"Shared", path:"/example/" + id, branch:id === 1 ? "main" : "topic",
    main:id !== 2, family:id === 3 ? 3 : 1, available:true, reading:{sha:a},
  }))};
  const {WorktreeHeads, LogHistory} = compiled.runInNewContext({window:{sg:{read, cancel:async () => {}}}});
  const cache = new WorktreeHeads();
  const history = new LogHistory(() => {},() => 0);
  const rows = () => cache.rows(state);
  const opening = () => cache.opening(state,1,() => state);
  const open = () => history.open(repo,"HEAD",null,opening());
  return {state,cache,history,rows,opening,open};
}

test("only exact verified HEADs, never a saved reading or cached branch label", () => {
  const {state,rows,cache} = fixture();
  const [main,linked,other] = state.entries;
  assert.ok(rows().every(r => r.state === "unchecked" && !r.sha && !r.subject));
  main.checkedHead = {sha:null,branch:"main"};
  linked.checkedHead = {sha:b,branch:null};
  other.checkedHead = {sha:b,branch:"topic"};
  other.available = false;
  cache.reconcile(state,{kind:"verify"});
  assert.equal(rows()[0].state,"unborn");
  assert.equal(rows()[1].branch,null);
  assert.equal(rows()[1].sha,b);
  assert.equal(rows()[2].state,"unavailable");
  assert.equal(rows()[2].sha,null);
  for (const sha of [a.slice(1),"0".repeat(40),a.toUpperCase()]) {
    main.checkedHead = {sha,branch:"main"};
    cache.reconcile(state,{kind:"verify"});
    assert.equal(rows()[0].state,"unchecked");
  }
});

test("a named history cannot substitute its selected commit for the checkout", () => {
  const {opening, rows} = fixture();
  const named = {...page, scope:"refs/remotes/origin/main",commits:[{...commit,sha:b}]};
  opening()(named);
  assert.equal(rows()[0].sha,a);
  assert.equal(rows()[0].timestamp,null);
  assert.equal(rows()[0].subject,null);
  opening()({...named,refs:[{...ref,name:"refs/heads/main",object:a,tip:a}]});
  assert.equal(rows()[0].timestamp,0);
  assert.equal(rows()[0].evidence,"ref");
  opening()({...page, branch:null});
  assert.equal(rows()[0].branch,null);
  assert.equal(rows()[0].subject,commit.subject);
  assert.equal(rows()[0].timestamp,123);
});

test("a sibling needs an independent HEAD with the exact local tip in the same family", () => {
  const {state,opening,rows,cache} = fixture();
  opening()(page);
  assert.equal(rows()[1].sha,null);
  state.entries[0].checkedHead = {sha:a,branch:"main"};
  for (const entry of state.entries.slice(1)) entry.checkedHead = {sha:b,branch:"topic"};
  cache.reconcile(state,{kind:"verify"});
  assert.equal(rows()[1].evidence,"ref");
  assert.equal(rows()[1].timestamp,0);
  assert.equal(rows()[1].subject,"Sibling");
  assert.equal(rows()[2].timestamp,null);
  assert.equal(rows()[2].sha,b);
  for (const bad of [{kind:"remote"},{kind:"tag"},{object:a},{symbolic:"refs/heads/other"},{tip:a},{name:"refs/heads/Topic"}]) {
    opening()({...page,refs:[{...ref,...bad}]});
    assert.equal(rows()[1].evidence,"none");
  }
});

test("refresh, supersession, failed grant, reapproval and closed tabs retire old observations", () => {
  for (const cause of ["unavailable","refresh","close","replacement","register","track"]) {
    const {state,cache,opening,rows}=fixture();
    const [entry,sibling]=state.entries;
    sibling.checkedHead={sha:b,branch:"topic"};
    cache.reconcile(state,{kind:"verify"});
    const observed=opening();
    observed(page);
    assert.equal(rows()[0].timestamp,123);
    assert.equal(rows()[1].timestamp,0);
    if (cause==="unavailable") entry.available=false;
    if (cause==="close") state.tabs=[];
    if (cause==="replacement") entry.path="/changed";
    if (cause==="refresh") entry.checkedHead={sha:b,branch:"main"};
    if (cause==="track") cache.clear();
    else cache.reconcile(state,{kind:cause === "refresh" ? "verify" : cause});
    observed(page);
    assert.ok(rows().every(row=>row.timestamp===null));
    if (cause==="refresh") assert.equal(rows()[0].sha,b);
  }
});

test("failed and canceled log reads cannot publish a title or request another page",async () => {
  let release, calls=0;
  const {history,rows,open}=fixture(async () => {
    calls++;
    if(calls===1) return page;
    if(calls===2) throw Error("synthetic failure");
    return new Promise(resolve=>{release=resolve;});
  });
  await open();
  assert.equal(rows()[0].subject,commit.subject);
  assert.equal(rows()[0].viewing,true);
  assert.equal(rows()[1].target,true);
  await open();
  assert.ok(history.error);
  assert.equal(rows()[0].subject,null);
  const stale=open();
  history.cancel();
  release(page);
  await stale;
  assert.equal(rows()[0].sha,null);
  assert.equal(calls,3);
});

test("rendering does not inspect files, guess status or mutate a workspace", () => {
  const {state,opening,rows}=fixture();
  const before=JSON.stringify(state);
  opening()({...page,commits:[{...commit,timestamp:Number.MAX_SAFE_INTEGER,subject:"x".repeat(2000)}]});
  const tip=rows()[0];
  assert.equal(tip.sha,a);
  assert.equal(tip.timestamp,null);
  assert.equal(tip.subject,null);
  assert.equal(tip.status,undefined);
  assert.equal(JSON.stringify(state),before);
});

test("reload supersedes an old Manager HEAD until the same checkout is checked again", () => {
  const {state,cache,opening,rows} = fixture();
  state.entries[0].checkedHead = {sha:b,branch:"main"};
  cache.reconcile(state,{kind:"verify"});
  assert.equal(rows()[0].sha,b);
  opening()(page);
  assert.equal(rows()[0].sha,a);
  cache.reconcile(state,{kind:"layout",action:{kind:"star",repo:1}});
  cache.reconcile(state,{kind:"layout",action:{kind:"pin",repo:2}});
  assert.equal(rows()[0].sha,a);
  assert.equal(rows()[0].timestamp,123);
  cache.reconcile(state,{kind:"layout",action:{kind:"select",repo:1}});
  assert.equal(rows()[0].sha,b);
  assert.equal(rows()[0].timestamp,null);
});

test("a failed explicit check clears its row and cannot replay an older native snapshot", () => {
  const {state,cache,opening,rows} = fixture();
  state.entries[0].checkedHead = {sha:a,branch:"main"};
  state.entries[1].checkedHead = {sha:b,branch:"topic"};
  cache.reconcile(state,{kind:"verify"});
  const observe=opening();
  observe(page);
  cache.reject({kind:"layout",action:{kind:"pin",repo:1}});
  observe(page);
  cache.reconcile(state,{kind:"layout",action:{kind:"sort",pathOrder:true}});
  assert.equal(rows()[0].state,"unchecked");
  assert.equal(rows()[1].sha,b);
  assert.equal(rows()[1].evidence,"none");
  cache.reject({kind:"verify"});
  assert.ok(rows().every(r=>r.state==="unchecked"));
});
