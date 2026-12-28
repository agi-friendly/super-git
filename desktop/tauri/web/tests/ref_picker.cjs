// In-memory selection, search and key routing only. ManagerPractice checks
// the bundled DOM and native scope reader with the same picker separately.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");
const ts = require("typescript");

const code = ["ime", "history", "ref_picker"].map(name =>
  readFileSync(join(__dirname, "../src", name + ".ts"), "utf8")).join("\n");
const { outputText } = ts.transpileModule(code, {
  compilerOptions: {target: ts.ScriptTarget.ES2021, module: ts.ModuleKind.None},
});
const { SearchImeGuard, RefPicker, refCatalog, refCommitTime, referenceEvidence, matchingRefs, referenceBadges, cachedOrigin } =
  new vm.Script(outputText + "\n({SearchImeGuard, RefPicker, refCatalog, refCommitTime, referenceEvidence, matchingRefs, referenceBadges, cachedOrigin})")
    .runInNewContext({Event, refLabel: ref => ref.name});

const head = "a".repeat(40);
const other = "b".repeat(40);
function ref(name, extra = {}) {
  const kind = name.startsWith("refs/heads/") ? "local" : name.startsWith("refs/remotes/") ? "remote" : "tag";
  return {name, kind, object: head, tip: head, symbolic: null, timestamp: 50, subject: "Road", ...extra};
}
const local = ref("refs/heads/main");
const remote = ref("refs/remotes/origin/main", {object: other, tip: other, timestamp: 100});
const tagged = ref("refs/tags/main", {object: "c".repeat(40), subject: "태그".normalize("NFD")});
const alias = ref("refs/remotes/origin/HEAD", {symbolic: remote.name, object: other, tip: other});
const unsupported = ref("refs/tags/blob", {tip: null, timestamp: null});

test("local, remote, symbolic, annotated and unsupported refs retain distinct evidence", () => {
  const refs = [unsupported, tagged, alias, remote, local];
  const catalog = refCatalog(refs);
  assert.deepEqual(Array.from(catalog, r => r.ref), [remote, local, tagged, alias, unsupported]);
  assert.equal(refs[0], unsupported);
  const find = (text, kind = "", tip = null) => matchingRefs(catalog, text, kind, tip).map(r => r.ref);
  assert.equal(find("태그")[0], tagged);
  assert.equal(find("main", "local")[0], local);
  assert.equal(find("MAIN", "tag")[0], tagged);
  assert.equal(find("main", "remote").length, 2);
  assert.equal(find(tagged.object.toUpperCase())[0], tagged);
  assert.equal(find(head, "tag", head)[0], tagged);
  assert.equal(find("blob", "", head).length, 0);
  assert.equal(find("blob")[0], unsupported);
  assert.equal(find("태그", "remote").length, 0);
  assert.equal(find("origin/main", "remote", other).length, 2);
});

test("Unicode normalization never combines distinct ref spelling, case or full IDs", () => {
  const first = ref("refs/heads/한글");
  const second = ref(first.name.normalize("NFD"));
  const caps = ref("refs/heads/MAIN", {object: "c".repeat(64), tip: "c".repeat(64)});
  const catalog = refCatalog([first, second, caps, local]);
  assert.deepEqual(Array.from(matchingRefs(catalog, "한글", "", null), r => r.ref), [second, first]);
  assert.deepEqual(Array.from(matchingRefs(catalog, "main", "", null), r => r.ref), [caps, local]);
  assert.equal(matchingRefs(catalog, caps.object, "", null)[0].ref, caps);
  const high = ref("refs/tags/🌳"), low = ref("refs/tags/\ue001");
  assert.deepEqual(Array.from(refCatalog([high, low]), r => r.ref), [low, high]);
});

test("the picker treats markup as text and omits embedded URLs from the search index", () => {
  const input = ref("refs/heads/example", {subject: "See <script> https://example.invalid/private end"});
  const [item] = refCatalog([input]);
  assert.equal(item.subject, "See <script> [URL] end");
  assert.ok(!item.key.includes("private"));
  assert.equal(item.ref.subject, input.subject);
});

test("only the local origin mapping or exact cached main can be a shortcut", () => {
  const actual = ref("refs/remotes/origin/trunk");
  const mapping = {...alias, symbolic: actual.name};
  assert.equal(cachedOrigin([remote, actual, mapping]), actual);
  assert.equal(cachedOrigin([remote, actual]), remote);
  assert.equal(cachedOrigin([mapping, {...actual, tip: null}]), undefined);
  assert.equal(cachedOrigin([actual, local, ref("refs/remotes/other/main")]), undefined);
  assert.equal(cachedOrigin([local, {...alias, symbolic: local.name}]), undefined);
});

test("row badges rank the exact view before checkout, then local, tracking, tag and alias", () => {
  const otherLocal = ref("refs/heads/a");
  const sharedRemote = {...remote, object: head, tip: head};
  const sharedAlias = {...alias, object: head, tip: head};
  const refs = [sharedAlias, local, otherLocal, sharedRemote, tagged];
  const badges = referenceBadges(head, head, refs, tagged.name, "main");
  assert.deepEqual(Array.from(badges, b => b.kind), ["tag", "head", "local", "remote", "remote"]);
  assert.equal(badges[1].label, "HEAD → main");
  assert.equal(badges[4].label, sharedAlias.name + " → " + remote.name);
  assert.equal(referenceBadges(head, head, refs, local.name, "main").length, 5);
  assert.equal(referenceBadges(other, head, [remote], remote.name, "main")[0].kind, "remote");
  assert.equal(referenceBadges(head, head, [], "HEAD", null)[0].label, "HEAD");
});

function picker() {
  const changes = [];
  const log = {repo: {available: true}, refs: [remote, local, unsupported], scope: "HEAD",
    snapshot: "checked", busy: false, error: "", revision: 9};
  const scope = {value: log.scope, closest: () => null, selectedIndex: 0,
    options: ["HEAD", local.name, remote.name, unsupported.name].map((value, index) =>
      ({value, index, disabled: value === unsupported.name})),
    dispatchEvent(event) { changes.push([event.type, this.options[this.selectedIndex].value]); }};
  const dialog = {open: true};
  const pane = Object.assign(Object.create(RefPicker.prototype), {
    log, scope, dialog, revision: 9, close() { dialog.open = false; },
    search: {}, list: {}, active: 0, matches: [{ref: remote}, {ref: local}], ime: new SearchImeGuard(),
  });
  return {pane, log, scope, changes};
}

test("navigation dispatches exactly once through an existing enabled option", () => {
  const {pane, changes} = picker();
  pane.navigate(remote);
  pane.navigate(remote);
  assert.deepEqual(changes, [["change", remote.name]]);
});

test("stale generations, unsupported tags, scope drift and nonmember objects cannot navigate", () => {
  for (const mutation of [
    f => f.log.revision++, f => f.log.busy = true, f => f.log.error = "stale",
    f => f.log.snapshot = "", f => f.log.repo.available = false, f => f.scope.value = "ALL",
    f => f.scope.disabled = true, f => f.scope.options[2].disabled = true,
    f => f.scope.options[2].value = "refs/heads/main", f => f.scope.closest = () => ({}),
    f => f.log.refs = [{...remote}], f => f.pane.close = () => f.log.revision++,
    f => f.pane.close = () => f.scope.options.reverse(),
  ]) {
    const f = picker();
    mutation(f);
    f.pane.navigate(remote);
    assert.deepEqual(f.changes, []);
  }
  const {pane, changes} = picker();
  pane.navigate(unsupported);
  pane.navigate({...local});
  assert.deepEqual(changes, []);
});

test("keyboard composition, Process-only Enter and auto-repeat do not change scope", () => {
  for (const process of [false, true]) {
    const {pane, changes} = picker();
    const key = (key, more = {}) => pane.key({key, target: pane.search, preventDefault() {}, ...more});
    if (process) key("Process", {keyCode: 229, code: "KeyR"});
    else { pane.composing = true; pane.ime.start(); key("Enter", {isComposing: true}); pane.composing = false; }
    key("ArrowDown");
    key("Enter");
    key("Enter", {repeat: true});
    assert.deepEqual(changes, []);
    pane.ime.keyUp({key: "Enter", code: "Enter"}, false);
    key("Enter");
    assert.deepEqual(changes, [["change", remote.name]]);
  }
});

test("committer seconds in UTC sort both ways; invalid values stay last", () => {
  const earlier = ref("refs/heads/one", { timestamp: 0 });
  const later = ref("refs/heads/two", { timestamp: 1 });
  const missing = ref("refs/tags/z", { timestamp: 9e20 });
  const input = [later, unsupported, missing, earlier];
  const sort = descending => refCatalog(input, undefined, {column: "committed", descending});
  assert.deepEqual(Array.from(sort(false), item => item.ref), [earlier, later, unsupported, missing]);
  assert.deepEqual(Array.from(sort(true), item => item.ref), [later, earlier, unsupported, missing]);
  assert.equal(refCommitTime(-1), "1969-12-31 23:59:59");
  assert.equal(sort(true)[0].stamp, "1970-01-01 00:00:01");
  assert.equal(sort(true)[2].stamp, "—");
  assert.equal(matchingRefs(sort(true), "00:00:00", "", null)[0].ref, earlier);
  assert.equal(input[0], later);
});

test("name and subject sorting preserve full identities when normalized labels collide", () => {
  const a = ref("refs/heads/한글", { subject: "A" });
  const b = ref("refs/heads/한글".normalize("NFD"), { subject: "B" });
  const z = ref("refs/tags/z", { subject: "" });
  const input = [a, z, b];
  for (const descending of [false, true]) {
    const sort = column => Array.from(refCatalog(input, undefined, {column, descending}), item => item.ref);
    assert.deepEqual(sort("name"), descending ? [b, a, z] : [z, b, a]);
    assert.deepEqual(sort("subject"), descending ? [b, a, z] : [a, b, z]);
  }
});

test("prove both parents at a seam but never exclude unseen history", () => {
  const right = "c".repeat(40);
  const separate = "d".repeat(40);
  const rows = [{sha:head, parents:[other, right]}, {sha:other, parents:[]}];
  const truncated = referenceEvidence(rows, head, false);
  assert.equal(truncated(right), "Ancestor");
  assert.equal(truncated(head), "Same tip");
  assert.equal(truncated(null), "No commit");
  assert.equal(truncated(separate), "Unknown");
  rows.push({sha:right, parents:[]});
  assert.equal(referenceEvidence(rows, head, true)(separate), "Unknown");
  assert.equal(referenceEvidence(rows, separate, false)(head), "Unknown");
  assert.equal(referenceEvidence(rows, null, false)(head), "Unknown");
  const complete = referenceEvidence(rows, head, false);
  assert.equal(complete(separate), "Outside");
  const refs = [unsupported, ref("refs/heads/diverged", {tip:separate}), remote, local];
  const items = refCatalog(refs, complete, {column:"relation", descending:false});
  assert.deepEqual(Array.from(items, item => item.status), ["Same tip", "Ancestor", "Outside", "No commit"]);
});

test("the ref cap stays searchable with a non-recursive walk and full SHA-256 identity", () => {
  const id = n => "f".repeat(40) + n.toString(16).padStart(24,"0");
  const commits = Array.from({length:1000}, (_, i) => ({sha:id(i), parents:[id(i + 1)]}));
  const evidence = referenceEvidence(commits, id(0), false);
  const input = Array.from({length:4096}, (_, i) => ref("refs/heads/topic/"+i, {object:id(i), tip:id(i)}));
  const catalog = refCatalog(input, evidence, {column:"relation", descending:false});
  assert.equal(catalog.filter(row => row.status === "Ancestor").length, 1000);
  assert.equal(catalog.filter(row => row.status === "Unknown").length, 3095);
  assert.equal(matchingRefs(catalog, id(4095), "", null)[0].ref, input[4095]);
  assert.equal(evidence(id(0).slice(0,40)), "Unknown");
});

test("composition and stale rows cannot change the local comparison or log", () => {
  const {pane, log, changes} = picker();
  pane.baseRef = null;
  pane.rebuild = () => assert.fail("unexpected ref comparison");
  pane.ime.start();
  pane.compare(remote);
  pane.navigate(remote);
  pane.ime.reset();
  pane.compare({...remote});
  log.revision++;
  pane.compare(local);
  assert.equal(pane.baseRef, null);
  assert.deepEqual(changes, []);
});
