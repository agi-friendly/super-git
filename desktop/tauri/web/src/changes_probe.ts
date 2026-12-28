// Manager Practice only. Exercise the same controls and native reads as the
// visible window. The launcher independently checks the fixture fingerprint.
async function checkChanges(app: LogApp): Promise<void> {
  function expect(value: unknown, step: string): asserts value {
    if (!value) throw Error("Changes check failed · " + step);
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string): T {
    const element = document.querySelector<T>(selector);
    expect(element && !element.matches(":disabled") && !element.closest("[hidden],[inert]"), selector);
    return element;
  }

  const state = app.workspace;
  expect(app.info.check && !app.info.secondary && app.changes && state, "primary practice window");
  const pane = app.changes;
  const map = state.entries.find(entry => entry.name === "Map 1k");
  const other = state.entries.find(entry => !entry.main && state.tabs.includes(entry.id));
  const head = app.history.head;
  expect(map && other && head && state.target === map.id && state.viewing === map.id, "pinned Map");
  const root = ui("change-view");
  const saved = app.evidence();
  const layout = () => JSON.stringify([
    app.workspace?.target, app.workspace?.tabs, app.workspace?.active,
    app.workspace?.spaces.map(space => [space.id, space.members]),
  ]);
  const original = layout();

  function sameLog(before: ReturnType<LogApp["evidence"]>) {
    const after = app.evidence();
    expect(!after.error && !app.history.busy && layout() === original, "work target and spaces");
    expect(after.repo === before.repo && app.workspace?.viewing === before.repo &&
      after.scope === before.scope && after.snapshot === before.snapshot, "log identity");
    expect(after.active === before.active && JSON.stringify(after.selected) === JSON.stringify(before.selected),
      "log selection");
    expect(after.first === before.first && Math.abs(after.pixel - before.pixel) * devicePixelRatio <= 1,
      "log viewport");
    const active = control("#row-" + (app.history.offset + app.history.active));
    expect(active.dataset.sha === before.active && active.getAttribute("aria-selected") === "true",
      "selected row in the grid");
  }

  async function click(button: string | HTMLButtonElement) {
    (typeof button === "string" ? control(button) : button).click();
    await pane.settled();
  }

  async function tab(id: number) {
    control('button[data-repo="' + id + '"]').click();
    await app.settled();
    expect(app.workspace?.viewing === id && app.history.repo?.id === id && !app.evidence().error,
      "tab navigation");
  }

  function files() {
    return [...root.querySelectorAll<HTMLButtonElement>("button.changes-file[data-row]")];
  }

  function file(name: string): HTMLButtonElement {
    const matches = files().filter(button =>
      button.querySelector(".changes-name")?.textContent?.normalize("NFC") === name);
    expect(matches.length === 1 && !matches[0].disabled, "unique file " + name);
    return matches[0];
  }

  function filter(value: string) {
    const select = control<HTMLSelectElement>("#changes-filter");
    select.value = value;
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(select.value === value && !patch(), "filter " + value);
  }

  function search(text: string) {
    const field = control<HTMLInputElement>("#changes-search");
    field.value = text;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function patch() {
    return control(".changes-patch").textContent ?? "";
  }

  function version(path: string, side: ChangeSide) {
    expect(control(".changes-path").textContent?.normalize("NFC") === path, "selected path");
    expect(control("#changes-" + side).getAttribute("aria-pressed") === "true", side);
    expect(!control(".changes-notice").classList.contains("warning"), "verified version");
  }

  // Close a live comparison before its worker can finish. The log must keep
  // its distant viewport and the hidden pane must stay empty after settlement.
  await click("#show-changes");
  file("map.txt").click();
  control("#cancel-changes");
  await click("#hide-changes");
  await app.settled();
  expect(root.hidden && !root.querySelector(".changes-patch")?.textContent, "late reply after close");
  sameLog(saved);

  await tab(other.id);
  const linked = app.evidence();
  expect(app.history.head !== head && app.workspace?.target === map.id, "different checkout");
  await click("#show-changes");
  const target = control(".changes-target").textContent;
  expect(target?.includes("Map 1k") && target.includes(head) && files().length === 3, "pinned changes");
  expect(file("길 안내.txt").closest("details")?.open, "file tree");
  await click("#changes-layout");
  expect(!file("notes/길 안내.txt").closest("details"), "flat paths");
  await click("#changes-layout");
  await click(file("map.txt"));
  version("map.txt", "staged");
  expect(patch().includes("-journey\n+Staged trail\n") && !patch().includes("Working trail"), "HEAD to index");
  await click("#changes-unstaged");
  version("map.txt", "unstaged");
  expect(patch().includes("-Staged trail\n+Working trail\n") && !patch().includes("journey"), "index to disk");
  const working = patch();
  await click("#refresh-changes");
  version("map.txt", "unstaged");
  expect(patch() === working, "refresh selected comparison");

  filter("staged");
  expect(files().length === 2, "two staged records");
  file("map.txt").click();
  await click(file("guide.md"));
  version("guide.md", "staged");
  expect(ui<HTMLButtonElement>("changes-unstaged").disabled &&
    patch().includes("+Landmarks\n") && !patch().includes("Staged trail"), "latest staged-only selection");

  filter("unstaged");
  expect(files().length === 2, "two unstaged records");
  file("map.txt").click();
  await click("#cancel-changes");
  expect(!patch() && control(".changes-notice").textContent?.includes("cancelled"), "cancel comparison");
  search("길 안내".normalize("NFD"));
  expect(files().length === 1, "normalized search only");
  await click(file("길 안내.txt"));
  version("notes/길 안내.txt", "unstaged");
  expect(ui<HTMLButtonElement>("changes-staged").disabled &&
    patch() === "Untracked file • raw working copy\n+A note\n", "untracked bytes");
  await click("#hide-changes");
  await app.settled();
  sameLog(linked);
  await tab(map.id);
  sameLog(saved);
}
