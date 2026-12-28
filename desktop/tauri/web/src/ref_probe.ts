// Exercise the actual picker and its virtual rows without opening another
// log. The secondary window and the primary use separate comparison state.
function checkLoadedRefs(app: LogApp) {
  const h = app.history;
  const saved = JSON.stringify(app.evidence());
  const revision = h.revision;
  const snapshot = app.workspace;
  const head = h.head;
  const remote = h.refs.find(ref => ref.name === "refs/remotes/origin/main");
  const dialog = ui<HTMLDialogElement>("ref-picker");
  const active = () => ui("ref-evidence").textContent?.split("\n")[0];
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error("Local ref comparison");
  }
  function row(name: string) {
    const match = Array.from(ui("ref-space").children).find(node => (node as HTMLElement).title.startsWith(name + " ·"));
    expect(match && match.children.length === 6);
    return match;
  }
  expect(head && remote?.tip);
  app.grid.focus();
  ui("browse-refs").click();
  expect(dialog.open && ui("ref-base").textContent?.includes(head));
  const selected = active();
  for (const column of ["committed", "name", "subject", "relation"]) {
    const button = ui("ref-sort-" + column);
    button.click();
    const direction = button.dataset.direction;
    button.click();
    expect(active() === selected && direction && button.dataset.direction !== direction);
  }
  const local = "refs/heads/main";
  const tag = "refs/tags/review-v1";
  expect(row(local).children[4].textContent === "Same tip");
  expect(row(tag).children[3].textContent === row(local).children[3].textContent);
  const when = row(remote.name).children[3].textContent;
  expect(when && when === refCommitTime(remote.timestamp) && when.length === 19);
  const previousWidth = dialog.style.width;
  dialog.style.width = "750px";
  const list = ui("ref-list");
  list.dispatchEvent(new Event("scroll"));
  expect(dialog.scrollWidth <= dialog.clientWidth + 1 && ui("ref-space").scrollWidth <= list.clientWidth + 1);
  for (const cell of [3, 4]) {
    const data = row(local).children[cell];
    const bounds = data.getBoundingClientRect();
    const header = ui("ref-headers").children[cell].getBoundingClientRect();
    expect(bounds.width > 0 && data.scrollWidth <= data.clientWidth + 1 &&
      Math.abs(bounds.left - header.left) <= 1 && Math.abs(bounds.right - header.right) <= 1);
  }
  expect(ui("ref-open").getBoundingClientRect().bottom <= dialog.getBoundingClientRect().bottom);
  dialog.style.width = previousWidth;
  (row(remote.name) as HTMLElement).click();
  ui("ref-use-base").click();
  expect(document.activeElement === list && active() === remote.name && ui("ref-base").textContent?.includes(remote.tip));
  expect(row(remote.name).children[4].textContent === "Same tip");
  const loaded = h.rows.some(commit => commit.sha === remote.tip);
  expect(row(local).children[4].textContent === (loaded ? "Ancestor" : "Unknown"));
  ui("ref-reset-base").click();
  expect(ui("ref-base").textContent?.includes(head) && row(local).children[4].textContent === "Same tip");
  expect(document.activeElement === list);
  list.dispatchEvent(new KeyboardEvent("keydown", { key: "Home", bubbles: true, cancelable: true }));
  expect(ui("ref-list").getAttribute("aria-activedescendant") === "ref-row-0");
  list.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  expect(!dialog.open && document.activeElement === app.grid && app.workspace === snapshot &&
    revision === h.revision && saved === JSON.stringify(app.evidence()));
}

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
  ui("ref-sort-committed").click();
  expect(ui("ref-sort-committed").dataset.direction === "ascending" && detail().includes("refs/heads/main"));
  ui("ref-sort-committed").click();
  filter(tag.object, "tag");
  expect(detail().includes(tag.name) && detail().includes(tag.object) && detail().includes(head));
  ui("ref-use-base").click();
  expect(ui("ref-base").textContent?.includes(tag.name) && ui("ref-base").textContent?.includes(head));
  expect(app.workspace?.target === target && h.revision === initial);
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
