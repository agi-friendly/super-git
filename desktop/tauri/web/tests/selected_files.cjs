const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const {join} = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

function setup() {
  const calls = [], dom = new Map(), shown = [];
  const document = {activeElement:null};
  const ui = id => {
    if (!dom.has(id)) dom.set(id, {id, append(){}, after(){}, setAttribute(){}});
    return dom.get(id);
  };
  const sg = {
    selectedFiles(req, signal) {
      return new Promise((resolve,reject) => calls.push({req,signal,resolve,reject}));
    },
    closeSelected: () => Promise.resolve(),
  };
  class SelectedPanel {
    constructor(close, compare) { this.dismiss = close; this.compare = compare; }
    show(result, opening) { shown.push(result); this.visible = true; this.opening = opening; }
    close() { if (this.visible) { this.visible = false; this.dismiss(); } }
  }
  const source = readFileSync(join(__dirname, "../src/selected_files.ts"),"utf8");
  const result = ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2021}});
  const models = vm.runInNewContext(result.outputText + "\n({SelectedFiles, selectedCapture})", {
    window:{sg}, document, AbortController, SelectedPanel, ui, revisionButton: (label, click, id) =>
      Object.assign(ui(id),{onclick:click}), revisionNode:(tag,label,id) => ui(id),
  });
  const rows = Array.from({length:200}, (_,i) =>
    ({sha:(i + 1).toString(16).padStart(40,"0"), parents:["a".repeat(40)]}));
  const h = {repo:{id:3},scope:"HEAD",snapshot:"abc",rows,offset:900,selected:new Set([rows[100].sha,rows[99].sha])};
  const files = new models.SelectedFiles(h);
  const selected = [rows[99],rows[100]].map(c =>
    ({source:3,commit:c.sha,parent:c.parents[0],parent_count:1,parent_number:1}));
  const reply = {kind:"files",ticket:"one",report:{selected,sources:[{source:3}],rows:[]}};
  return {h,calls,shown,files,reply,ui,document,open:() => {
    document.activeElement = ui("selected-open");
    document.activeElement.onclick();
  }};
}

test("a delayed button result keeps the pin but leaves the next input in control",async () => {
  const {open,document,ui,calls,reply,files} = setup();
  open();
  document.activeElement = ui("find");
  calls[0].resolve(reply);
  await files.pending;
  assert.equal(files.panel.opening, "pinned");
  assert.equal(files.panel.visible, true);
  assert.equal(document.activeElement, ui("find"));
});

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

test("Space is open while pending, and releasing it discards late success and failure without replacing a pin", async () => {
  for (const reject of [false, true]) {
    const {files, calls, reply, shown, ui} = setup();
    assert(!files.isOpen);
    files.openFromLog(true);
    assert(files.isOpen);
    const held = files.pending;
    files.openFromLog(true);
    assert.equal(calls.length, 1);
    files.close();
    assert(!files.isOpen && calls[0].signal.aborted);
    files.openFromLog(false);
    calls[1].resolve({...reply, ticket:"new"});
    await files.pending;
    if (reject) calls[0].reject(Error("late"));
    else calls[0].resolve(reply);
    await held;
    assert(files.isOpen && files.panel.visible);
    assert.equal(files.panel.opening, "pinned");
    assert.equal(files.ticket, "new");
    assert.equal(shown.length, 1);
    assert.equal(ui("selected-notice").textContent, "");
    files.close();
    assert(!files.isOpen && !files.panel.visible);
  }
});

test("momentary preview is read-only and follows selection only while held", async () => {
  const {files,h,calls,reply} = setup();
  files.openFromLog(true);
  calls[0].resolve(reply);
  await files.pending;
  assert.equal(files.panel.opening, "momentary");
  assert(files.isOpen);
  await assert.rejects(files.panel.compare(0,new AbortController().signal));
  assert.equal(calls.length,1);
  h.selected = new Set([h.rows[3].sha, h.rows[4].sha]);
  files.refresh();
  assert(!files.isOpen && !files.panel.visible);
});

test("pending Space selection drift drops grants even if delivery arrives before repaint", async () => {
  for (const held of [true, false]) {
    for (const reject of [true, false]) {
      const {files,h,calls,reply,shown,ui} = setup();
      files.openFromLog(held);
      h.selected.delete(h.rows[99].sha);
      if (reject) calls[0].reject(Error("stale"));
      else calls[0].resolve(reply);
      await files.pending;
      assert(!files.isOpen && !shown.length);
      assert.equal(ui("selected-notice").textContent, "");
    }
  }
});

test("pinned keyboard snapshot keeps its ticket while browsing, and the original button remains an explicit replacement", async () => {
  const {files,h,calls,reply,open} = setup();
  files.openFromLog(false);
  calls[0].resolve(reply);
  await files.pending;
  h.selected = new Set([h.rows[4].sha]);
  files.refresh();
  assert(files.isOpen);
  const diff = files.panel.compare(0,new AbortController().signal);
  assert.equal(calls[1].req.ticket, reply.ticket);
  files.close();
  calls[1].resolve({kind:"diff",diff:{}});
  await assert.rejects(diff);
  h.selected = new Set([h.rows[100].sha, h.rows[99].sha]);
  open();
  calls[2].resolve(reply);
  await files.pending;
  assert.equal(files.panel.opening, "button");
});
