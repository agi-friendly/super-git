// Only ManagerPractice --check runs this. Use the same local selectors and
// real history reader as the user. IME events here are scripted, not OS input.
async function checkRefPicker(app: LogApp, restart: boolean) {
  const h = app.history;
  const saved = app.evidence();
  const target = app.workspace?.target;
  const initial = h.revision;
  const head = h.head;
  const remote = h.refs.find(ref => ref.name === "refs/remotes/origin/main");
  const tag = h.refs.find(ref => ref.name === "refs/tags/review-v1");
  const dialog = ui<HTMLDialogElement>("ref-picker");
  const search = ui<HTMLInputElement>("ref-search");
  const kind = ui<HTMLSelectElement>("ref-kind");
  const detail = () => ui("ref-evidence").textContent ?? "";
  let stage = "refs initial";

  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error(stage);
  }

  function key(node: HTMLElement, key: string, options: KeyboardEventInit = {}) {
    node.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options }));
  }

  function filter(text: string, type: string) {
    kind.value = type;
    kind.dispatchEvent(new Event("change"));
    search.value = text;
    search.dispatchEvent(new Event("input"));
  }

  function shortcut(node: HTMLElement) {
    key(node, "B", { ctrlKey: true, shiftKey: true, code: "KeyB" });
  }

  expect(app.info.practice && app.info.check && !app.manager?.visible && target === saved.repo);
  expect(h.repo?.name === "Map 1k" && h.active + h.offset === 995 && saved.active && saved.scope === "HEAD");
  expect(head && remote?.tip && remote.tip !== head && tag?.tip === head && tag.object !== head);

  stage = "refs shortcut and local evidence";
  app.search.focus();
  shortcut(app.search);
  expect(!dialog.open);
  app.grid.focus();
  shortcut(app.grid);
  expect(dialog.open && document.activeElement === search && detail().includes("refs/heads/main"));
  expect(ui("ref-quick").title.includes(remote.name));
  filter(tag.object, "tag");
  expect(detail().includes(tag.name) && detail().includes(tag.object) && detail().includes(head));
  filter("remote preview", "local");
  expect(ui<HTMLButtonElement>("ref-open").disabled);
  key(search, "Enter");
  expect(dialog.open);
  key(search, "Escape");
  expect(!dialog.open && h.revision === initial && document.activeElement === app.grid);
  expect(JSON.stringify(app.evidence()) === JSON.stringify(saved));

  managerStage("ref-remote");
  stage = "refs composition and named view";
  ui("browse-refs").click();
  expect(dialog.open);
  search.dispatchEvent(new CompositionEvent("compositionstart"));
  filter("REMOTE PREVIEW", "remote");
  key(search, "Enter", { isComposing: true });
  search.dispatchEvent(new CompositionEvent("compositionend"));
  key(search, "Enter");
  expect(dialog.open && h.revision === initial && detail().includes(remote.name) && detail().includes(remote.tip));
  search.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", code: "Enter" }));
  key(search, "Enter");
  await app.settled();
  expect(!dialog.open && h.scope === remote.name && app.scope.value === remote.name);
  if (restart) {
    expect(h.rows[h.active].subject.includes("<script>"));
    ui("newest").click();
    await app.settled();
  }
  expect(!app.evidence().error && h.head === head && app.evidence().active === remote.tip &&
    h.rows[0].parents[0] === head && app.workspace?.target === target);

  stage = "refs current commit and restore";
  ui("browse-refs").click();
  ui("ref-at").click();
  expect(dialog.open && detail().includes(remote.name) && !detail().includes(tag.name));
  ui("ref-open").click();
  expect(!dialog.open && h.scope === remote.name && !h.busy);
  managerStage("ref-return");
  app.scope.value = saved.scope;
  app.scope.dispatchEvent(new Event("change", { bubbles: true }));
  await app.settled();
  expect(app.evidence().active === saved.active && app.evidence().first === saved.first &&
    Math.abs(app.evidence().pixel - saved.pixel) * devicePixelRatio <= 1);
  managerStage("ref-oldest");
  ui("oldest").click();
  await app.settled();
  app.scroll.scrollTop = (saved.first - h.offset) * 30 + saved.pixel;
  app.scroll.dispatchEvent(new Event("scroll"));
  ui("row-995").click();
  await app.settled();
  const end = app.evidence();
  expect(!end.error && end.repo === saved.repo && end.snapshot === saved.snapshot && end.scope === saved.scope);
  expect(end.active === saved.active && equalIds(end.selected, saved.selected) && end.first === saved.first &&
    Math.abs(end.pixel - saved.pixel) * devicePixelRatio <= 1 && app.workspace?.target === target);
}
