const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = fs.readFileSync(path.join(__dirname, "../src/quicklook.ts"), "utf8");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const Machine = vm.runInNewContext(outputText + "\nQuickLookMachine", {AbortController});

const key = (extra = {}) => ({
  key: " ", code: "Space", keyCode: 32, repeat: false, isComposing: false,
  ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, defaultPrevented: false,
  ...extra,
});
const esc = extra => key({key:"Escape", code:"Escape", keyCode:27, ...extra});
const flush = async () => { for (let i=0;i<5;i++) await Promise.resolve(); };

function setup(holdMs = 300) {
  let now = 0, next = 0, current = "session|repo1|HEAD|snapshot1|rowA";
  let eligible = true;
  const timers = new Map(), loads = [], events = [];
  const capture = () => current === null ? null : {key:current, anchor:{grant:current}};
  const clock = {
    now: () => now,
    after(ms, callback) {
      const id = ++next;
      timers.set(id, {at:now + ms, callback});
      return () => timers.delete(id);
    },
  };
  const advance = (ms, run = true) => {
    now += ms;
    if (run) {
      for (const [id, timer] of [...timers]) {
        if (timer.at <= now) { timers.delete(id); timer.callback(); }
      }
    }
  };
  const host = {
    capture,
    canHold: () => eligible,
    load(panel, signal) {
      return new Promise((resolve, reject) => loads.push({panel, signal, resolve, reject}));
    },
    accepts: (panel, result) => panel.capture.key === result.key,
    loading: panel => events.push(["loading", panel.mode, panel.generation, panel.origin]),
    show: (panel, result) => events.push(["show", panel.mode, panel.generation, result.key]),
    failed: panel => events.push(["failed", panel.mode, panel.generation]),
    hide: panel => events.push(["hide", panel.mode, panel.generation]),
  };
  const machine = new Machine(host, clock, holdMs);
  const down = (extra, allowed = true, composing = false) => machine.keyDown(key(extra), allowed, composing);
  const up = (extra, allowed = true, composing = false) => machine.keyUp(key(extra), allowed, composing);
  const resolve = (i, value) => loads[i].resolve({key:value ?? loads[i].panel.capture.key});
  const tap = () => { assert.equal(down(), true); advance(80); assert.equal(up(), true); };
  const modes = () => events.map(e => e.slice(0,2).join(":"));
  return {machine, timers, loads, events, advance, down, up, resolve, tap, modes, host,
    switchTo: value => {current=value; machine.selectionChanged();},
    changeSilently: value => {current=value;},
    focus: value => {eligible=value;},
  };
}

test("short Space pins only upon release; another short closes", async () => {
  const f=setup();
  assert.equal(f.down(),true);
  f.advance(299);
  assert.equal(f.machine.mode,null);
  assert.equal(f.loads.length,0);
  assert.equal(f.up(),true);
  assert.equal(f.machine.mode,"pinned");
  await flush();
  f.resolve(0); await flush();
  assert.deepEqual(f.modes(),["loading:pinned","show:pinned"]);
  f.tap();
  assert.equal(f.machine.mode,null);
  assert.equal(f.loads[0].signal.aborted,true);
  assert.deepEqual(f.modes(),["loading:pinned","show:pinned","hide:pinned"]);
});

test("exact 300ms hold opens momentary; release closes with no pin", async () => {
  const f=setup();
  f.down(); f.advance(300);
  assert.equal(f.machine.mode,"held");
  await flush(); f.resolve(0); await flush();
  assert.deepEqual(f.modes(),["loading:held","show:held"]);
  assert.equal(f.up(),true);
  assert.equal(f.machine.mode,null);
  assert.equal(f.loads[0].signal.aborted,true);
  assert.deepEqual(f.modes(),["loading:held","show:held","hide:held"]);
});

test("release before async native result revokes it; late result cannot re-open", async () => {
  const f=setup();
  f.down();f.advance(301);await flush();
  assert.equal(f.loads.length,1);
  f.up();
  assert.equal(f.loads[0].signal.aborted,true);
  f.resolve(0);await flush();
  assert.deepEqual(f.modes(),["loading:held","hide:held"]);
});

test("release before native read starts never starts a stale job", async () => {
  const f=setup();
  f.down();f.advance(300);f.up();await flush();
  assert.equal(f.loads.length,0);
  assert.deepEqual(f.modes(),["loading:held","hide:held"]);
});

test("delayed threshold callback or lost release cannot turn long gesture into pin", async () => {
  const f=setup();
  f.down();f.advance(500,false);
  assert.equal(f.up(),true);
  f.advance(0);
  await flush();
  assert.equal(f.machine.mode,null);
  assert.equal(f.timers.size,0);
  assert.equal(f.loads.length,0);
  // A fresh non-repeat press after a lost release is a fresh gesture.
  f.down();f.advance(50);f.down();f.advance(50);f.up();await flush();
  assert.equal(f.loads.length,1);
  assert.equal(f.machine.mode,"pinned");
});

test("repeated keydowns do not restart timers or toggle a pinned view", async () => {
  const f=setup();
  assert.equal(f.down({repeat:true}),false);
  f.down();f.advance(200);
  for(let i=0;i<10;i++) assert.equal(f.down({repeat:true}),true);
  assert.equal(f.timers.size,1);
  f.advance(100);await flush();
  assert.equal(f.machine.mode,"held");
  assert.equal(f.loads.length,1);
  f.up();
  f.tap();await flush();f.resolve(1);await flush();
  f.down();f.advance(400);f.down({repeat:true});f.up();
  assert.equal(f.machine.mode,"pinned");
  assert.equal(f.loads.length,2);
  f.tap();assert.equal(f.machine.mode,null);
});

test("holding while a pinned request is still loading does not cancel it", async () => {
  const f=setup();f.tap();await flush();
  f.down();f.advance(300);f.up();await flush();
  assert.equal(f.loads.length,1);
  assert.equal(f.loads[0].signal.aborted,false);
  f.resolve(0);await flush();
  assert.equal(f.machine.mode,"pinned");
});

test("Escape cancels held or pinned without stealing IME/editable Escape", async () => {
  const f=setup();f.tap();await flush();f.resolve(0);await flush();
  const input = { closest: selector => selector.includes("input") ? {} : null };
  assert.equal(f.machine.escape(esc({target:input}),true),false);
  assert.equal(f.machine.escape(esc({isComposing:true}),true),false);
  assert.equal(f.machine.escape(esc({keyCode:229}),true),false);
  assert.equal(f.machine.escape(esc({repeat:true}),true),false);
  assert.equal(f.machine.mode,"pinned");
  const button = { closest: selector => selector.includes("button") ? {} : null };
  assert.equal(f.machine.escape(esc({target:button}),true),true);
  assert.equal(f.machine.mode,null);
  f.down();f.advance(301);await flush();
  assert.equal(f.machine.escape(esc(),true),true);
  assert.equal(f.up(),false);
  f.resolve(1);await flush();
  assert.equal(f.machine.mode,null);
});

test("IME Process/229, modifiers, text input and no eligible focus do not acquire Space", async () => {
  const f=setup();
  const text = {isContentEditable:true};
  const input = {closest: selector => selector.includes("input") ? {} : null};
  const button = {closest: selector => selector.includes("button") ? {} : null};
  for (const extra of [{key:"Process"}, {keyCode:229}, {isComposing:true}, {defaultPrevented:true},
                       {ctrlKey:true},{metaKey:true},{altKey:true},{shiftKey:true},{target:text},
                       {target:input},{target:button}]) assert.equal(f.down(extra),false);
  assert.equal(f.down({},false),false);
  assert.equal(f.down({},true,true),false);
  f.focus(false);assert.equal(f.down(),false);
  f.focus(true);f.switchTo(null);assert.equal(f.down(),false);
  f.advance(500);await flush();
  assert.equal(f.loads.length,0);
  assert.equal(f.timers.size,0);
});

test("focus loss, composition and ineligible keyup release held state", async () => {
  for (const revoke of [
    f=>f.machine.focusLost(), // window blur, hidden document, focusout
    f=>f.down({key:"Process",keyCode:229}),
    f=>f.up({key:"Process",code:"Space",keyCode:229}),
    f=>f.up({},false),
    f=>f.down({key:"ArrowDown",code:"ArrowDown",keyCode:40}),
    f=>f.up({shiftKey:true}),
    f=>f.machine.escape(esc(),false),
    f=>f.machine.escape(esc({isComposing:true}),true),
  ]) {
    const f=setup();f.down();f.advance(300);await flush();
    revoke(f);assert.equal(f.machine.mode,null);assert.equal(f.loads[0].signal.aborted,true);
    f.resolve(0);await flush();
    assert.deepEqual(f.modes(),["loading:held","hide:held"]);
  }
});

test("lost focus before threshold cannot open and a ready pin stays on blur", async () => {
  const f=setup();
  f.down();f.focus(false);f.advance(300);await flush();
  assert.equal(f.loads.length,0);assert.equal(f.machine.mode,null);
  f.focus(true);f.tap();await flush();f.resolve(0);await flush();
  f.machine.focusLost();assert.equal(f.machine.mode,"pinned");
  f.machine.invalidate();assert.equal(f.machine.mode,null);
});

test("stale selection during press/read blocks preview and old completion never closes newer pin", async () => {
  const f=setup();
  f.down();f.switchTo("session|repo1|HEAD|snapshot1|rowB");f.advance(300);assert.equal(f.up(),false);
  f.down();f.advance(300);await flush();
  f.switchTo("session|repo2|HEAD|snapshot2|rowB");
  assert.equal(f.loads[0].signal.aborted,true);
  f.tap();await flush();
  f.resolve(1);await flush();
  f.resolve(0);await flush();
  assert.deepEqual(f.modes(),["loading:held","hide:held","loading:pinned","show:pinned"]);
  assert.equal(f.machine.mode,"pinned");
  assert.equal(f.loads[1].signal.aborted,false);
});

test("selection change cancels a pending pin but a ready pin remains pinned until history invalidation", async () => {
  const f=setup();
  f.tap();await flush();f.switchTo("rowB");
  f.resolve(0);await flush();
  assert.equal(f.machine.mode,null);
  f.tap();await flush();f.resolve(1);await flush();
  f.switchTo("rowC");
  assert.equal(f.machine.mode,"pinned");
  f.machine.invalidate();
  assert.equal(f.machine.mode,null);
});

test("completion independently rejects changed snapshot even without refresh", async () => {
  const f=setup();
  f.tap();await flush();f.changeSilently("other source with same SHA");
  f.resolve(0);await flush();
  assert.equal(f.machine.mode,null);
  assert.deepEqual(f.modes(),["loading:pinned","hide:pinned"]);
});

test("menu opens pinned directly, same pin is idempotent, new selection replaces it", async () => {
  const f=setup();
  assert.equal(f.machine.pin(),true);await flush();
  assert.equal(f.loads[0].panel.origin,"menu");
  f.resolve(0);await flush();assert.equal(f.machine.pin(),true);await flush();
  assert.equal(f.loads.length,1);
  f.switchTo("row2");
  assert.equal(f.machine.pin(),true);await flush();f.resolve(1);await flush();
  assert.equal(f.loads[0].signal.aborted,true);
  assert.deepEqual(f.modes(),["loading:pinned","show:pinned","hide:pinned","loading:pinned","show:pinned"]);
});

test("response witness mismatch and rejection visibly fail without publishing stale content", async () => {
  const f=setup();f.tap();await flush();f.resolve(0,"wrong witness");await flush();
  assert.deepEqual(f.modes(),["loading:pinned","failed:pinned"]);
  f.tap();assert.equal(f.machine.mode,null);
  f.down();f.advance(300);await flush();f.loads[1].reject(Error("reader unavailable"));await flush();
  assert.deepEqual(f.modes(),["loading:pinned","failed:pinned","hide:pinned","loading:held","failed:held"]);
  f.up();
  assert.equal(f.machine.mode,null);
});

test("custom threshold is honored; no panel or request mutates captured selection", async () => {
  const f=setup(450);f.down();f.advance(300);assert.equal(f.machine.mode,null);
  f.advance(150);await flush();assert.equal(f.machine.mode,"held");
  assert.equal(f.loads[0].panel.capture.anchor.grant,"session|repo1|HEAD|snapshot1|rowA");
  f.up();assert.equal(f.loads[0].signal.aborted,true);
});

test("a published pin remains closable when the new selection is ineligible", async () => {
  const f = setup();
  f.tap();
  await flush();
  f.resolve(0);
  await flush();
  f.switchTo(null);
  assert.equal(f.machine.mode, "pinned");
  assert.equal(f.down(), true);
  f.advance(350);
  f.up();
  assert.equal(f.machine.mode, "pinned");
  f.tap();
  assert.equal(f.machine.mode, null);
  assert.equal(f.down(), false);
  assert.equal(f.loads.length, 1);
});
