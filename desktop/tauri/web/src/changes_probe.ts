// Both hidden checks use the same Map fixture and visible controls. Only
// Manager Practice can open a file review, even for identical Git contents.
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
  expect(app.info.check && !app.info.secondary && app.changes && state, "primary organizer window");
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

// The ordinary Organizer check has its own empty synthetic profile and a
// broker that answers folder requests in a fixed order. Never emit paths,
// patches, draft contents or raw IPC errors in the check report.
async function runWorkspaceChangesCheck(app: LogApp): Promise<void> {
  let stage = "workspace launch";

  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error();
  }

  function state() {
    expect(app.workspace);
    return app.workspace;
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const node = document.querySelector<T>(selector);
    expect(node && !node.matches(":disabled") && !node.closest("[hidden],[inert]"));
    return node;
  }

  async function click(selector: string) {
    control(selector).click();
    await app.changes?.settled();
    await app.draft?.settled();
    await app.settled();
    expect(!app.evidence().error && ui("failure").hidden);
  }

  async function register(count: number) {
    const before = state().entries.length;
    await click("#manager-add");
    const choices = [...document.querySelectorAll<HTMLInputElement>("input[data-candidate]:enabled")];
    expect(choices.length === count && choices.every(choice => !choice.checked));
    await click("#manager-select-all");
    await click("#manager-register");
    expect(state().entries.length === before + count && !state().tabs.length && state().target === null);
  }

  async function pin(id: number) {
    const before = state().viewing;
    await click("#manager-toggle");
    await click('button[data-browse="tabs"]');
    await click(`button[data-pin="${id}"]`);
    await click("#manager-toggle");
    expect(state().viewing === before && state().target === id);
  }

  async function exercise() {
    expect(app.info.check && !app.info.practice && !app.info.secondary && app.info.workspace_changes &&
      !app.info.sample_changes && app.manager?.visible && app.changes && app.draft && !state().entries.length);
    stage = "direct family registration";
    await register(1);
    await register(3);
    await register(2);
    const entries = state().entries;
    const map = entries.find(entry => entry.main && entry.name === "Map 1k");
    const [linked, clean, filtered] = [1, 2, 3].map(n => entries.find(entry => entry.branch === "review-" + n));
    expect(map && linked && clean && filtered && entries.every(entry => entry.available) &&
      linked.family === clean.family && filtered.family !== linked.family);
    stage = "open workspace tabs";
    const tabs = [map.id, linked.id, clean.id, filtered.id];
    for (const id of tabs) {
      if (!app.manager.visible) await click("#manager-toggle");
      await click(`button[data-open="${id}"]`);
      expect(!app.manager.visible && state().viewing === id && state().target === map.id);
    }
    await click(`button[data-repo="${map.id}"]`);
    await click("#oldest");
    await click("#row-995");
    const reading = app.evidence();
    expect(reading.active && reading.active === app.row(995)?.sha && reading.first >= 900);
    stage = "save pinned draft";
    const message = "  Local draft\n기록 하나\n";
    await click("#show-draft");
    const field = control<HTMLTextAreaElement>("#draft-message");
    expect(!field.readOnly && !field.value);
    field.value = message;
    field.dispatchEvent(new Event("input", { bubbles: true }));
    await click("#draft-save");
    expect(ui("draft-status").textContent === "Saved locally");
    await click("#draft-close");

    stage = "main staged, unstaged and cancellation";
    await checkChanges(app);
    stage = "ignored path and review refusal";
    expect(!document.querySelector("#show-preview, #preview-dialog"));
    // Use an otherwise valid request so bad row data cannot mask an
    // accidentally enabled preview command in a normal workspace.
    const signal = new AbortController().signal;
    const list = await window.sg.changes({ kind: "list" }, signal);
    expect(list.kind === "list" && list.rows.length === 3 &&
      !list.rows.some(file => file.path === "ghost.ignore"));
    const row = list.rows.findIndex(file => file.path === "map.txt" && file.index === "M");
    expect(row >= 0);
    const denied = await window.sg.preview({ snapshot: list.snapshot, version: "staged", rows: [row] }, signal)
      .then(() => false, reason => reason === "This request is unavailable.");
    expect(denied);

    stage = "linked checkout comparison";
    await pin(linked.id);
    stage = "linked draft";
    await click("#show-draft");
    expect(!control<HTMLTextAreaElement>("#draft-message").value && ui("draft-status").textContent === "No saved message");
    await click("#draft-close");
    const shortcut = { code: "KeyD", key: "D", metaKey: true, shiftKey: true, bubbles: true, cancelable: true };
    app.grid.dispatchEvent(new KeyboardEvent("keydown", { ...shortcut, isComposing: true }));
    expect(ui("change-view").hidden);
    app.grid.dispatchEvent(new KeyboardEvent("keydown", shortcut));
    await app.changes.settled();
    stage = "linked status";
    const target = control(".changes-target").textContent;
    expect(target?.includes("review-1") && target.normalize("NFC").includes("기록 하나") &&
      control(".changes-count").textContent === "1 / 1");
    stage = "linked mixed row";
    await click('.changes-file[title^="garden.txt · Both"]');
    stage = "linked staged bytes";
    const patch = () => control(".changes-patch").textContent ?? "";
    expect(control("#changes-staged").getAttribute("aria-pressed") === "true" &&
      patch().includes("-north\n+Linked index\n") && !patch().includes("Linked disk"));
    stage = "linked working bytes";
    await click("#changes-unstaged");
    expect(control("#changes-unstaged").getAttribute("aria-pressed") === "true" &&
      patch().includes("-Linked index\n+Linked disk\n") && !patch().includes("-north"));
    await click("#hide-changes");

    stage = "verified clean sibling";
    await pin(clean.id);
    await click("#show-changes");
    expect(control(".changes-target").textContent?.includes("review-2") && !patch() &&
      control(".changes-count").textContent === "0 / 0" &&
      control(".changes-notice:not(.warning)").textContent === "No changes in the verified work target.");
    await click("#hide-changes");
    stage = "active filter must stay unknown";
    await pin(filtered.id);
    await click("#show-changes");
    expect(control(".changes-notice.warning").textContent?.includes("Working status unknown") &&
      !control(".changes-count").textContent && !patch() && !document.querySelector(".changes-file"));
    await click("#hide-changes");

    stage = "return to pinned draft and reading";
    await pin(map.id);
    await click("#show-draft");
    expect(control<HTMLTextAreaElement>("#draft-message").value === message);
    await click("#draft-close");
    const after = app.evidence();
    expect(state().viewing === map.id && state().target === map.id && sameMembers(state().tabs, tabs) &&
      after.active === reading.active && after.snapshot === reading.snapshot && after.first === reading.first &&
      Math.abs(after.pixel - reading.pixel) * devicePixelRatio <= 1 &&
      JSON.stringify(after.selected) === JSON.stringify(reading.selected));
    return { ok: true, observations: {
      checkouts: entries.length, main: true, linked: true, ignored: true, clean: true, unknown: true,
      cancelled: true, previewDenied: denied, draft: true, reading: true,
    } };
  }

  const report = await exercise().catch(error => ({
    ok: false, reason: error instanceof Error && error.message.startsWith("Changes check failed · ") ?
      error.message : stage,
  }));
  await window.sg.report(JSON.stringify(report));
}
