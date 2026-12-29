const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const source = ["unified_patch", "split_patch", "split_view", "patch_reader"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None },
});
const script = new vm.Script(outputText + "\nreadPatch");
const header = "diff --git a/map b/map\n--- a/map\n+++ b/map\n";
const text = header + "@@ -1 +1 @@\n-old\n+<script>\n";

// Only geometry that cannot be guaranteed by a particular monitor is
// simulated here. The hidden window separately checks actual CSS and Git.
function mount(raw, options = {}) {
  class Element {
    constructor(tag) {
      this.tag = tag;
      this.dataset = {};
      this.attrs = {};
      this.children = [];
      this.style = { setProperty() {} };
      this.clientTop = this.scrollLeft = this.top = 0;
      this.hidden = false;
      this.isConnected = true;
    }
    set innerHTML(_) { assert.fail("unsafe patch markup"); }
    set textContent(v) { this.children = [v]; }
    get textContent() { return this.children.map(v => typeof v === "string" ? v : v.textContent).join(""); }
    get firstElementChild() { return this.children.find(node => node instanceof Element); }
    append(...items) {
      for (const item of items) {
        if (item instanceof Element && item.tag === "fragment") this.append(...item.children);
        else {
          if (item instanceof Element) item.parentElement = this;
          this.children.push(item);
        }
      }
    }
    replaceChildren(...items) { this.children = []; this.append(...items); }
    setAttribute(k, v) { this.attrs[k] = v; }
    removeAttribute(k) { delete this.attrs[k]; }
    closest() { return null; }
    contains(node) { return node === this || this.children.some(c => c instanceof Element && c.contains(node)); }
    focus() { document.activeElement = this; }
    // The whole split view fits, but the original unified patch can scroll.
    set scrollTop(value) { this.top = this.className === "split-scroll" ? 0 : Math.max(0, value); }
    get scrollTop() { return this.top; }
    getBoundingClientRect() {
      const index = Number(this.dataset.index);
      const top = Number.isFinite(index) ? index * (this.className === "split-wide" ? 10 : 20)
        - (this.className === "patch-line" ? pre.scrollTop : 0) : 0;
      return { top, height:20, bottom:top + 20 };
    }
    scrollIntoView() {}
    querySelector() { return this.children.find(child => child.dataset?.kind === "hunk"); }
  }
  const pre = new Element("pre");
  const document = {createElement: tag => new Element(tag), createDocumentFragment: () => new Element("fragment")};
  const read = script.runInNewContext({document, HTMLElement:Element, getComputedStyle: () => ({paddingTop:"0px"})});
  const {root, jump} = read(pre, raw, options);
  const button = name => root.firstElementChild.children.find(child => child.className === "patch-" + name);
  return {pre, root, jump, button, document};
}

test("only a complete opted-in comparison can offer Split", () => {
  for (const [raw, options, mode] of [
    [text, {}, "unified"], [text, {split:true,held:true}, "unified"],
    [text, {split:true,partial:true}, "raw"], [text, {split:true,remaining:{rows:2}}, "raw"],
    [text.slice(0,-1), {split:true}, "raw"],
    [header + "@@ -1 +1 @@\n-old\n+last\r\n\\ No newline at end of file\n", {split:true}, "raw"],
    ["diff --git a/b b/b\nBinary files a/b and b/b differ\n", {split:true}, "unified"],
    ["diff --git a/m b/n\nsimilarity index 100%\nrename from m\nrename to n\n", {split:true}, "unified"],
  ]) {
    const {pre,root,button} = mount(raw, options);
    assert.equal(root.dataset.mode, mode);
    assert.equal(pre.textContent, raw);
    assert.equal(button("split"), undefined);
  }
});

test("toggle stays local to its own connected reader and retains the raw text and original line", () => {
  const a = mount(text, {split:true}), b = mount(text, {split:true});
  a.pre.scrollTop = 100;
  a.pre.scrollLeft = 17;
  a.pre.focus();
  a.button("split").onclick();
  assert.equal(a.root.dataset.mode, "split");
  assert.equal(a.document.activeElement.className, "split-scroll");
  assert.equal(b.root.dataset.mode, "unified");
  a.button("toggle").onclick();
  assert.equal(a.pre.textContent, text);
  assert.equal(a.root.dataset.mode, "raw");
  a.button("toggle").onclick();
  assert.equal(a.root.dataset.mode, "split");
  a.button("unified").onclick();
  assert.equal(a.pre.scrollTop, 100);
  assert.equal(a.pre.scrollLeft, 17);
  a.root.isConnected = false;
  a.button("split").onclick();
  assert.equal(a.root.dataset.mode, "unified");
});

test("a file jump at a clamped scroll limit supersedes an earlier round-trip anchor", () => {
  const {pre, jump, button} = mount(text + text, {split:true, starts:[0,text.length]});
  pre.scrollTop = 20;
  button("split").onclick();
  jump(1);
  button("unified").onclick();
  // Header at original index 6 was shown 60 px from the origin in Split.
  assert.equal(pre.scrollTop, 60);
  assert.equal(pre.textContent, text + text);
});
