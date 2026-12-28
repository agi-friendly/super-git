// Manager Practice has a linked one-commit Garden and a 1,000-commit Map
// target outside Open Tabs. Merging must leave the original Work log mounted.
async function checkCombined(app: LogApp): Promise<void> {
  function expect(ok: unknown, message: string): asserts ok {
    if (!ok) throw Error("Combined check failed · " + message);
  }

  function control<T extends HTMLElement = HTMLElement>(id: string) {
    const element = document.getElementById(id) as T;
    expect(element && !element.matches(":disabled") && !element.closest("[hidden],[inert]"), id);
    return element;
  }

  const state = app.workspace;
  const map = state?.entries.find(e => e.name === "Map 1k");
  const garden = state?.entries.find(e => e.id === state.viewing);
  expect(app.info.check && state && map?.path && garden?.path && map.id === state.target &&
    !state.tabs.includes(map.id) && !garden.main && garden.family !== map.family, "distinct grants");
  const pane = app.combined;
  expect(pane, "combined controller");
  const before = app.evidence();
  const scope = () => JSON.stringify([
    app.workspace?.viewing, app.workspace?.target, app.workspace?.tabs, app.workspace?.spaces,
  ]);
  const original = scope();

  function selected() {
    const row = document.querySelector<HTMLElement>('#combined-list [aria-selected="true"]');
    expect(row?.dataset.sha, "one active row");
    expect(control("combined-details").textContent?.includes(row.dataset.sha), "full object ID");
    return row;
  }

  function filter(text: string) {
    const field = control<HTMLInputElement>("combined-search");
    field.value = text;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function press(key: string) {
    control("combined-list").dispatchEvent(new KeyboardEvent("keydown", {
      key, code: key, bubbles: true, cancelable: true,
    }));
  }

  function count(n: number) {
    expect(!control("combined-status").classList.contains("warning") &&
      control("combined-status").textContent?.startsWith(n + " shown ·"), "loaded rows " + n);
  }

  managerStage("combined-open");
  control("show-combined").click();
  await pane.settled();
  expect(control<HTMLDialogElement>("combined-dialog").open, "opened");
  count(101);
  const paths = control("combined-sources").textContent ?? "";
  expect(paths.includes(garden.path) && paths.includes(map.path), "both exact paths");
  filter(garden.path.normalize("NFD"));
  count(1);
  expect(selected().dataset.source === "viewer" && selected().dataset.sha === before.active, "linked HEAD");
  filter(map.path);
  count(100);
  managerStage("combined-key");
  press("End");
  const anchor = selected();
  expect(anchor.dataset.source === "target" && anchor.dataset.combinedRow === "99", "keyboard to Map 100");
  const list = control("combined-list");
  const top = list.scrollTop;
  expect(!ui("combined-stop").hidden, "keyboard requested the next pair");
  await pane.settled();
  count(200);
  expect(selected().dataset.key === anchor.dataset.key &&
    Math.abs(list.scrollTop - top) * devicePixelRatio <= 1, "selection and scroll anchor");
  press("ArrowDown");
  expect(selected().dataset.combinedRow === "100" && selected().dataset.sha !== anchor.dataset.sha,
    "Map 100 to 101");

  const search = control<HTMLInputElement>("combined-search");
  search.focus({ preventScroll: true });
  const key = selected().dataset.key;
  managerStage("combined-scroll");
  list.scrollTop = list.scrollHeight - list.clientHeight - 73;
  // Hidden webviews may not deliver the native event. Exercise the same
  // handler twice while the real paired reader has a request outstanding.
  list.dispatchEvent(new Event("scroll"));
  const viewport = list.scrollTop;
  const first = "combined-row-" + Math.floor(viewport / 30);
  const firstKey = control(first).dataset.key;
  expect(firstKey && !ui("combined-stop").hidden, "scroll requested the next pair");
  list.dispatchEvent(new Event("scroll"));
  await pane.settled();
  count(300);
  expect(document.activeElement === search && selected().dataset.key === key &&
    control(first).dataset.key === firstKey &&
    Math.abs(list.scrollTop - viewport) * devicePixelRatio <= 1, "scroll kept focus, source, SHA and pixel");
  filter("");
  count(301);

  managerStage("combined-cancel");
  control("combined-next").click();
  control("combined-close").click();
  await pane.settled();
  await app.settled();
  expect(!ui<HTMLDialogElement>("combined-dialog").open && !ui("combined-space").childElementCount,
    "closed before late response");
  const after = app.evidence();
  expect(scope() === original && !after.error && before.active === after.active &&
    before.snapshot === after.snapshot && before.scope === after.scope &&
    before.first === after.first && Math.abs(before.pixel - after.pixel) * devicePixelRatio <= 1 &&
    JSON.stringify(before.selected) === JSON.stringify(after.selected), "Work unchanged");
}
