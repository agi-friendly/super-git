const { test } = require("node:test");
const assert = require("node:assert/strict");
const { join } = require("node:path");
const { readFileSync, readdirSync } = require("node:fs");
const vm = require("node:vm");

const root = join(__dirname, "../..");
const source = file => readFileSync(join(root, file), "utf8");
const bridge = source("src/bridge.js");
const timing = source("src/manager_timing.js");

function setup(timed) {
  const frames = [], calls = [];
  const window = { __TAURI_INTERNALS__: { invoke(name, args) {
    if (name === "report" && args.data.startsWith("SGM1 ")) {
      frames.push(args.data);
      // Timing acknowledgements must not gate an application call.
      return new Promise(() => {});
    }
    calls.push(name);
    if (name === "catalog") return Promise.resolve({key:"PRIVATE", value:"not for timing"});
    if (name === "draft") return Promise.reject(Error("PRIVATE"));
    return Promise.resolve();
  } }};
  if (timed) vm.runInNewContext(timing, {window});
  vm.runInNewContext(bridge, {window});
  return {window, frames, calls};
}

test("ordinary bridge sends no diagnostic calls", async () => {
  const {window, frames, calls} = setup(false);
  assert.equal(window.__managerStage, undefined);
  await window.sg.info();
  await window.sg.report('{"ok":true}');
  assert.deepEqual(calls, ["catalog", "report"]);
  assert.deepEqual(frames, []);
});

test("timing uses operation names only and preserves rejection, response and final report", async () => {
  const {window, frames, calls} = setup(true);
  assert.equal(window.__managerWrap, undefined);
  window.__managerStage("first-launch");
  assert.equal((await window.sg.info()).value, "not for timing");
  await assert.rejects(window.sg.draft({message:"PRIVATE"}), /PRIVATE/);
  await window.sg.report('{"ok":false,"reason":"PRIVATE"}');
  assert.deepEqual(calls, ["catalog", "draft", "report"]);
  assert.deepEqual(frames, [
    "SGM1 stage 0 first-launch mark",
    "SGM1 invoke 1 catalog start", "SGM1 invoke 1 catalog ok",
    "SGM1 invoke 2 draft start", "SGM1 invoke 2 draft error",
  ]);
});

test("every Manager stage is a fixed literal in the shared allowlist", () => {
  const manifest = JSON.parse(source("manager_timing.json"));
  const calls = readdirSync(join(root, "web/src")).filter(f => f.endsWith("_probe.ts"))
    .flatMap(file => [...source("web/src/" + file).matchAll(/^\s*(?:if \(.+?\) )?managerStage\((.*)\);/gm)]);
  const names = calls.map(([, literal]) => {
    assert.match(literal, /^"[a-z0-9-]+"$/);
    return JSON.parse(literal);
  });
  assert.deepEqual([...new Set(names)].sort(), manifest.stage);
  assert(names.includes("ref-remote") && names.includes("revision-remote") && names.includes("draft-reopen"));
});
