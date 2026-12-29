const { test } = require("node:test");
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const vm = require("node:vm");

const Reader = vm.runInNewContext(readFileSync(join(__dirname, "dist/app.js"), "utf8") + "\nExampleReader",
  { window: { addEventListener() {} } });
const oid = n => n.toString(16).padStart(40, "0");

function page(choice, generation, offset = 0) {
  const commits = Array.from({ length: offset ? 1 : 100 }, (_, i) => ({
    sha: oid(101 - offset - i), subject: "한글 <b>text</b>", parents: offset ? [] : [oid(100 - i)],
  }));
  return { choice, generation, offset, branch: choice === "main" ? "main" : "topic",
    warnings: [{ name: "offline", locked: true }], head: oid(101), commits, total: 101, next: offset ? null : 100 };
}

test("only explicit choices open a history and the final short page consumes its offset", async () => {
  const calls = [];
  const reader = new Reader({
    async invoke(command, args) {
      calls.push([command, args.generation, args.offset]);
      if (args.generation === 1) throw "cancelled";
      if (command !== "clear_example") return page("main", args.generation, args.offset);
    },
  }, () => {});
  await reader.read();
  await reader.read("main");
  assert.equal(reader.state, "cancelled");
  assert.equal(reader.page, undefined);
  await reader.read("main");
  await reader.read();
  assert.equal(reader.page.commits.length, 1);
  await reader.read();
  await reader.clear();
  assert.equal(reader.page, undefined);
  assert.deepEqual(calls, [["select_example", 1, undefined], ["select_example", 2, undefined],
    ["next_page", 2, 100], ["clear_example", 3, undefined]]);
});

test("late success or error cannot replace a new checkout after cancellation", async () => {
  for (const fail of [false, true]) {
    let finish;
    const calls = [];
    const reader = new Reader({
      async invoke(command, args) {
        calls.push([command, args.generation]);
        if (command === "next_page") return new Promise((resolve, reject) => {
          finish = () => fail ? reject("unavailable") : resolve(page("main", 1, 100));
        });
        if (command === "select_example") return page(args.choice, args.generation);
      },
    }, () => {});
    await reader.read("main");
    const late = reader.read();
    await reader.read();
    await reader.clear();
    await reader.read("linked");
    finish();
    await late;
    assert.equal(reader.page.choice, "linked");
    assert.equal(reader.state, "ready");
    assert.deepEqual(calls, [["select_example", 1], ["next_page", 1], ["clear_example", 2], ["select_example", 3]]);
  }
});

test("mismatched identity, opaque record drift, repeated or incomplete rows clear the display", async () => {
  for (const drift of [{ generation: 3 }, { choice: "linked" }, { branch: "topic" }, { offset: 0 }, { head: oid(5) },
    { warnings: [{ name: "offline", locked: false }] }, { warnings: [{ name: "/private/path", locked: true }] },
    { commits: [page("main", 1).commits[99]] }, { commits: [] }, { next: 100 }, { total: 102 }]) {
    const reader = new Reader({
      async invoke(command) {
        return command === "select_example" ? page("main", 1) : { ...page("main", 1, 100), ...drift };
      },
    }, () => {});
    await reader.read("main");
    await reader.read();
    assert.equal(reader.state, "error");
    assert.equal(reader.page, undefined);
  }
});

test("busy and unavailable require another choice and never disclose native diagnostics", async () => {
  const replies = ["busy", "unavailable", "private data"];
  const reader = new Reader({
    async invoke(_, args) {
      if (replies.length) throw replies.shift();
      return page(args.choice, args.generation);
    },
  }, () => {});
  for (let i = 0; i < 3; i++) {
    await reader.read("main");
    assert.equal(reader.state, "error");
    assert.equal(reader.page, undefined);
    assert.doesNotMatch(reader.status, /private data/);
  }
  await reader.read("linked");
  assert.equal(reader.page.generation, 4);
});
