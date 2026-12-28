const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

class Element {
  children = [];
  dataset = {};
  attributes = {};
  append(...items) { this.children.push(...items); }
  setAttribute(key, value) { this.attributes[key] = value; }
  getAttribute(key) { return this.attributes[key] ?? null; }
  set textContent(value) { this.text = value; }
  get textContent() { return this.text + this.children.map(item => item.textContent).join(""); }
  querySelectorAll(selector) {
    assert.equal(selector, "[data-file-line]");
    return this.children.filter(item => item.dataset.fileLine);
  }
}
class Button extends Element {
  tabIndex = 0;
  focus() { this.focused = true; }
}
const source = ["blame", "revision", "file_lines"].map(name =>
  fs.readFileSync(path.join(__dirname, "../src/" + name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const { fileLines, markFileLines } = new vm.Script(outputText + "\n({fileLines, markFileLines})")
  .runInNewContext({
    HTMLButtonElement: Button,
    document: { createElement: tag => tag === "button" ? new Button() : new Element() },
  });

function fixture(text, initial = null) {
  const changes = [];
  const pre = fileLines(text, initial, ({ first, last }) => changes.push([first, last]));
  const buttons = pre.querySelectorAll("[data-file-line]");
  const click = (n, extra = {}) => pre.onclick({ target: buttons[n - 1], button: 0, ...extra });
  const key = (key, extra = {}) => {
    let handled = false;
    pre.onkeydown({ key, target: buttons.find(item => !item.tabIndex),
      preventDefault() { handled = true; }, ...extra });
    return handled;
  };
  function expect(first, last, cursor) {
    buttons.forEach((button, i) => {
      assert.equal(button.getAttribute("aria-pressed"), String(i + 1 >= first && i + 1 <= last));
      assert.equal(button.tabIndex, i + 1 === cursor ? 0 : -1);
    });
  }
  return { pre, changes, click, key, expect, buttons };
}

test("committed text is literal and exact, with only LF contributing line numbers", () => {
  for (const [text, count] of [["\n", 1], ["\r\n\n", 2], ["<img onerror>\n한글\u2028끝\r", 2],
      ["\talpha\r\n\n<svg>\n", 3], ["x\n".repeat(2000), 2000]]) {
    const { pre, buttons } = fixture(text);
    assert.equal(pre.id, "file-lines");
    assert.equal(pre.textContent, text);
    assert.equal(buttons.length, count);
    assert.equal(buttons.at(-1).dataset.fileLine, String(count));
    assert.equal(buttons[0].getAttribute("aria-label"), "Select line 1");
  }
});

test("gutter clicks and Shift extension keep one keyboard stop and a stable anchor", () => {
  const { click, key, buttons, changes, expect } = fixture("1\n2\n3\n4");
  click(3);
  click(1, { shiftKey: true });
  expect(1, 3, 1);
  assert(buttons[0].focused);
  assert(key("ArrowDown", { shiftKey: true }));
  expect(2, 3, 2);
  assert(key("End", { shiftKey: true }));
  expect(3, 4, 4);
  assert(key("ArrowUp"));
  expect(3, 3, 3);
  assert(key("Home"));
  expect(1, 1, 1);
  assert.deepEqual(changes, [[3, 3], [1, 3], [2, 3], [3, 4], [3, 3], [1, 1]]);
});

test("restoring and editing bounds never moves focus or issues new requests", () => {
  const { pre, expect, key, changes, buttons } = fixture("a\nb\nc", { first: 2, last: 3 });
  expect(2, 3, 3);
  markFileLines(pre, null);
  expect(0, 0, 1);
  markFileLines(pre, { first: 1, last: 4 });
  expect(0, 0, 1);
  markFileLines(pre, { first: 1, last: 2 });
  expect(1, 2, 2);
  assert(!buttons.some(button => button.focused));
  assert.deepEqual(changes, []);
  key("ArrowDown", { shiftKey: true });
  assert.deepEqual(changes, [[1, 3]]);
});

test("different viewers keep independent keyboard anchors and text", () => {
  const a = fixture("first\nsecond\nthird");
  const b = fixture("same\nlength\nhere");
  a.click(3);
  b.click(1);
  a.key("ArrowUp", { shiftKey: true });
  b.key("ArrowDown", { shiftKey: true });
  a.expect(2, 3, 2);
  b.expect(1, 2, 2);
  assert.equal(a.pre.textContent, "first\nsecond\nthird");
  assert.equal(b.pre.textContent, "same\nlength\nhere");
});

test("native text selection, IME, shortcuts and non-primary clicks are left alone", () => {
  const { pre, changes, click, key } = fixture("one\ntwo");
  for (const extra of [{ target: pre.children[1] }, { defaultPrevented: true },
      { metaKey: true }, { ctrlKey: true }, { altKey: true }]) {
    click(2, extra);
    assert(!key("ArrowDown", extra));
  }
  click(2, { button: 2 });
  assert(!key("ArrowDown", { isComposing: true }));
  assert(!key("ArrowDown", { keyCode: 229 }));
  for (const name of ["Process", "Escape", "Tab", " ", "ArrowLeft"]) assert(!key(name));
  assert.deepEqual(changes, []);
});
