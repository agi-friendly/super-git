// Two linked checkouts start at the same object. The role and verified
// checkout must follow the selected occurrence, not the shared SHA.
async function checkLinkedHeads(app: LogApp, viewing: number, pinned: number) {
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error("Combined check failed · linked HEADs");
  }
  const state = app.workspace;
  const pane = app.combined;
  expect(app.info.check && pane && state?.viewing === viewing && state.target === pinned);
  const viewer = state.entries.find(e => e.id === viewing);
  const target = state.entries.find(e => e.id === pinned);
  expect(viewer?.path && target?.path && viewer.family === target.family && viewer.path !== target.path);
  const before = JSON.stringify(app.evidence());
  ui("show-combined").click();
  await pane.settled();
  const list = ui("combined-list");
  const rows = list.querySelectorAll<HTMLElement>("[data-combined-row]");
  expect(pane.visible && rows.length === 2 && rows[0].dataset.key !== rows[1].dataset.key);
  const result = [];
  for (const [index, role] of (["viewer", "target"] as const).entries()) {
    const row = rows[index];
    const entry = index ? target : viewer;
    expect(row.dataset.source === role && Number(row.dataset.checkout) === entry.id &&
      row.dataset.sha === app.history.head);
    result.push({ checkout: entry.id, sha: row.dataset.sha });
  }
  rows[1].click();
  const details = () => ui("combined-details").textContent ?? "";
  expect(details().includes(target.path) && !details().includes(viewer.path));
  ui("combined-filter-viewer").click();
  expect(list.querySelectorAll("[data-combined-row]").length === 1 &&
    details().includes(viewer.path) && !details().includes(target.path));
  ui("combined-filter-all").click();
  expect(details().includes(target.path) && !details().includes(viewer.path));
  ui("combined-close").click();
  expect(!pane.visible && before === JSON.stringify(app.evidence()) && app.workspace === state);
  return result;
}

// Manager Practice has a linked one-commit Garden and a 1,000-commit Map
// target outside Open Tabs. Merging must leave the original Work log mounted.
async function checkCombined(app: LogApp) {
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
  expect(document.querySelector("main")?.inert && ui("show-draft").hidden &&
    ui("show-changes").hidden && ui("show-overview").hidden &&
    ui("show-combined").getAttribute("aria-pressed") === "true", "dedicated view");
  expect(control("combined-list").clientHeight > 0 && ui("combined-sources").textContent?.includes("partial"),
    "visible local coverage");
  control("combined-filter-viewer").click();
  count(1);
  const viewerHead = selected().dataset.sha;
  expect(viewerHead === before.active, "viewing HEAD");
  control("combined-filter-all").click();
  const paths = control("combined-sources").textContent ?? "";
  expect(paths.includes(garden.path) && paths.includes(map.path), "both exact paths");
  filter(garden.path.normalize("NFD"));
  count(1);
  expect(selected().dataset.source === "viewer" && selected().dataset.sha === before.active, "linked HEAD");
  filter(map.path);
  control("combined-filter-target").click();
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

  const nextSha = selected().dataset.sha;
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
  // Returning through the active repository tab must re-use the verified
  // in-memory pair without resetting either list to the first row.
  const savedTop = list.scrollTop;
  const tab = ui("repos").querySelector<HTMLButtonElement>('button[data-repo="' + garden.id + '"]');
  expect(tab, "active work tab");
  tab.click();
  await app.settled();
  expect(!pane.visible && !document.querySelector("main")?.inert && scope() === original &&
    app.evidence().active === before.active, "return to Work tab");
  control("show-combined").click();
  await pane.settled();
  count(300);
  expect(pane.visible && search.value === map.path && selected().dataset.key === key &&
    control("combined-filter-target").getAttribute("aria-pressed") === "true" &&
    Math.abs(list.scrollTop - savedTop) * devicePixelRatio <= 1, "resume combined tab");
  const number = state.tabs.indexOf(garden.id) + 1;
  expect(number > 0 && number <= 9, "numbered work tab");
  const switchTab = (digit: number) => list.dispatchEvent(new KeyboardEvent("keydown", {
    code: "Digit" + digit, key: String(digit), ctrlKey: true, bubbles: true, cancelable: true,
  }));
  switchTab(9);
  expect(pane.visible, "missing tab leaves Combined untouched");
  switchTab(number);
  await app.settled();
  expect(!pane.visible && app.evidence().active === before.active, "keyboard return");
  control("show-combined").click();
  await pane.settled();
  expect(selected().dataset.key === key && search.value === map.path, "second resume");
  filter("");
  count(300);
  control("combined-filter-all").click();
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
  return { viewer: garden.id, viewerHead, target: map.id, boundary: [anchor.dataset.sha, nextSha] };
}
