const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const {test} = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const sha = "b".repeat(40), parent = "a".repeat(40), other = "c".repeat(40);
const details = {sha, parents: [parent]};
const ready = {kind:"ready", ticket:"one-shot", commit:sha, parent, format:"raw",
  size:19, sha256:"0".repeat(64), preview:"<script>bad</script>", truncated:false};

function node(tag) {
  return {tag, children:[], textContent:"", setAttribute(){}, append(...items){this.children.push(...items);},
    showModal(){this.open = true;}, close(){this.open = false;}, remove(){},
    querySelectorAll(){return this.children.filter(n => n.tag === "button");}};
}

function setup(patch) {
  const source = ["revision", "patch"].map(name =>
    fs.readFileSync(path.join(__dirname, "../src/" + name + ".ts"), "utf8")).join("\n");
  const compiled = ts.transpileModule(source, {
    compilerOptions:{target:ts.ScriptTarget.ES2021, module:ts.ModuleKind.None},
  });
  return vm.runInNewContext(compiled.outputText + "\n({PatchDialog, patchMatches})", {
    document:{createElement:node, body:node("body")}, window:{sg:{patch}}
  });
}

test("commit, parent ordinal, format and bounded native digest all belong to one preview", () => {
  const {patchMatches} = setup();
  assert(patchMatches(details, "raw", null, ready));
  assert(patchMatches({sha,parents:[]}, "raw", null, {...ready,parent:null}));
  for (const change of [{commit:parent},{ticket:""},{parent:other},{format:"email"},
                         {size:0},{size:1024*1024+1},{sha256:"bad"}]) {
    assert(!patchMatches(details, "raw", null, {...ready,...change}));
  }
  const merge = {sha, parents:[parent, other]};
  assert(patchMatches(merge, "raw", 2, {...ready,parent:other}));
  for (const pick of [0, 1, 1.5, 3, null]) assert(!patchMatches(merge, "raw", pick, {...ready,parent:other}));
  assert(!patchMatches(merge, "email", 1, {...ready,format:"email"}));
});

test("preview is text, only a fresh trusted gesture spends its ticket, no grant or path in IPC", async () => {
  const calls = [];
  const {PatchDialog} = setup(async input => {
    calls.push(JSON.parse(JSON.stringify(input)));
    return input.kind === "preview" ? {kind:"preview",value:ready} : {kind:"cancelled"};
  });
  const dialog = new PatchDialog("details", details, () => true);
  const buttons = dialog.controls.children;
  buttons.find(b => b.id === "patch-raw").onclick();
  await dialog.pending;
  assert.equal(dialog.text.textContent, ready.preview);
  assert.equal(dialog.text.children.length, 0);
  dialog.save.onclick({isTrusted:false});
  assert.equal(calls.length, 1);
  dialog.save.onclick({isTrusted:true});
  dialog.save.onclick({isTrusted:true});
  await dialog.pending;
  assert(dialog.save.hidden);
  assert.match(dialog.status.textContent, /cancelled/);
  dialog.close();
  assert.deepEqual(calls, [
    {kind:"preview",ticket:"details",format:"raw",parent:null},
    {kind:"save",ticket:"one-shot"},{kind:"cancel"}
  ]);
});

test("a merge offers only actual parents and a late response cannot restore a dismissed dialog", async () => {
  let finish;
  const calls = [];
  const {PatchDialog} = setup(request => {
    calls.push(request);
    if (request.kind !== "preview") return Promise.resolve({kind:"cancelled"});
    return new Promise(resolve => { finish = resolve; });
  });
  const dialog = new PatchDialog("merge", {sha, parents:[parent, other]}, () => true);
  const controls = dialog.controls.children;
  assert(!controls.some(item => item.id === "patch-email"));
  controls[1].onclick();
  assert.equal(calls[0].parent, 2);
  assert.equal(calls[0].format, "raw");
  assert(!JSON.stringify(calls).includes(other));
  dialog.close();
  finish({kind:"preview",value:{...ready,parent:other}});
  await dialog.pending;
  assert.equal(dialog.ready, undefined);
  assert.equal(dialog.text.textContent, "");
  assert.equal(calls[1].kind, "cancel");
});
