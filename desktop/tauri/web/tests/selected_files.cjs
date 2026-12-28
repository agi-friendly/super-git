const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

function setup() {
  const calls = [], dom = new Map(), shown = [];
  const ui = id => {
    if (!dom.has(id)) dom.set(id, {id, append(){}, after(){}, setAttribute(){}});
    return dom.get(id);
  };
  const sg = {
    selectedFiles(req, signal) {
      return new Promise(resolve => calls.push({req,signal,resolve}));
    },
    closeSelected: () => Promise.resolve(),
  };
  class SelectedPanel {
    constructor(close, compare) { this.dismiss = close; this.compare = compare; }
    show(result) { shown.push(result); this.visible = true; }
    close() { if (this.visible) { this.visible = false; this.dismiss(); } }
  }
  const source = readFileSync(join(__dirname, "../src/selected_files.ts"),"utf8");
  const result = ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2021}});
  const models = vm.runInNewContext(result.outputText + "\n({SelectedFiles, selectedCapture})", {
    window:{sg}, AbortController, SelectedPanel, ui, revisionButton: (label, click, id) =>
      Object.assign(ui(id),{onclick:click}), revisionNode:(tag,label,id) => ui(id),
  });
  const rows = Array.from({length:200}, (_,i) =>
    ({sha:(i + 1).toString(16).padStart(40,"0"), parents:["a".repeat(40)]}));
  const h = {repo:{id:3},scope:"HEAD",snapshot:"abc",rows,offset:900,selected:new Set([rows[100].sha,rows[99].sha])};
  const files = new models.SelectedFiles(h);
  const selected = [rows[99],rows[100]].map(c =>
    ({source:3,commit:c.sha,parent:c.parents[0],parent_count:1,parent_number:1}));
  const reply = {kind:"files",ticket:"one",report:{selected,sources:[{source:3}],rows:[]}};
  return {h,calls,shown,files,reply,ui,open:() => ui("selected-open").onclick()};
}

test("only page-local positions reach the web bridge, sorted by log order",async () => {
  const {h,open,calls,files,reply,shown} = setup();
  open();
  assert.deepEqual(JSON.parse(JSON.stringify(calls[0].req)), {
    kind:"inspect",rows:[{offset:900,row:99},{offset:1000,row:0}],
  });
  calls[0].resolve(reply);
  await files.pending;
  assert.equal(shown.length,1);
  h.selected = new Set([h.rows[3].sha]);
  files.refresh();
  assert(files.panel.visible);
  const comparison = files.panel.compare(4,new AbortController().signal);
  assert.deepEqual(JSON.parse(JSON.stringify(calls[1].req)),{kind:"diff",ticket:"one",row:4});
  h.scope = "ALL";
  files.refresh();
  assert(!files.panel.visible);
  calls[1].resolve({kind:"diff",diff:{}});
  await assert.rejects(comparison);
});

test("same ids in another checkout or a changed selection cannot publish a late panel",async () => {
  for (const change of [h=>{h.repo={id:4};},h=>{h.snapshot="new";},h=>{h.selected.delete(h.rows[99].sha);}]) {
    const {h,open,calls,files,reply,shown} = setup();
    open();
    change(h);
    files.refresh();
    assert(calls[0].signal.aborted);
    calls[0].resolve(reply);
    await files.pending;
    assert.equal(shown.length,0);
  }
});

test("limits, incomplete history and vanished rows refuse before inspection",() => {
  for (const mutate of [h=>{h.busy=true;},h=>{h.shallow=true;},h=>{h.error="stale";},
    h=>{h.rows=[];},h=>{h.selected=new Set(h.rows.map(c=>c.sha));}]) {
    const {h,open,calls,files} = setup();
    mutate(h);
    files.refresh();
    open();
    assert.equal(calls.length,0);
  }
});

test("wrong parent, source or selection keeps the live log and reports verification failure",async () => {
  for (const key of ["parent","source","commit","parent_count","parent_number"]) {
    const {open,calls,files,reply,shown,ui} = setup();
    open();
    reply.report.selected[0][key]="other";
    calls[0].resolve(reply);
    await files.pending;
    assert.equal(shown.length,0);
    assert(ui("selected-notice").textContent.includes("Unavailable"));
  }
});

test("bridge substitutes native tickets only and cancels with the same request generation",async () => {
  const code=readFileSync(join(__dirname, "../../src/bridge.js"),"utf8");
  const calls = [];
  let done;
  const invoke=async (name,args) => {
    calls.push({name,args});
    if (name==="catalog") return {key:"primary"};
    if (name==="history") return args.action.kind==="open" ? {page:{offset:0},ticket:"front"} : {page:{offset:100},ticket:"back"};
    if (args.request.kind==="inspect") return new Promise(resolve => { done=resolve; });
    return null;
  };
  const window={__TAURI_INTERNALS__:{invoke}};
  vm.runInNewContext(code,{window});
  const sg=window.sg;
  await sg.info();
  await sg.read(1,{repo:0,scope:"HEAD",mode:"page",offset:0});
  await sg.read(2,{repo:0,scope:"HEAD",mode:"page",offset:100,snapshot:"abc"});
  const controller=new AbortController();
  const pending=sg.selectedFiles({kind:"inspect",rows:[{offset:0,row:99,path:"ignored"},{offset:100,row:0}]},controller.signal);
  controller.abort();
  done({});
  await pending;
  assert.deepEqual(JSON.parse(JSON.stringify(calls.slice(-2).map(c => c.args))), [
    {session:"primary",generation:1,request:{kind:"inspect",rows:[{ticket:"front",row:99},{ticket:"back",row:0}]}},
    {session:"primary",generation:1,request:{kind:"cancel",dismiss:false}}
  ]);
});
