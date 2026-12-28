// Hidden ManagerPractice only. The first run saves a local message. The
// next process must read exactly those bytes while another tab is active.
async function checkDraft(app: LogApp, restart: boolean) {
  function expect(ok: unknown, step: string): asserts ok {
    if (!ok) throw new Error("Draft check failed · " + step);
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const el = document.querySelector<T>(selector);
    expect(el && !el.matches(":disabled") && !el.closest("[hidden],[inert]"), selector);
    return el;
  }

  async function click(selector: string) {
    control(selector).click();
    await app.draft?.settled();
    await app.settled();
    expect(!app.evidence().error && ui("failure").hidden, "workspace saved");
  }

  async function space(id: string) {
    const menu = control<HTMLSelectElement>("#tab-space");
    menu.value = id;
    menu.dispatchEvent(new Event("change", { bubbles: true }));
    await app.settled();
    expect(app.workspace?.active === id && !app.evidence().error, "switch space");
  }

  async function pin(id: number) {
    await click("#manager-toggle");
    await click('[data-browse="tabs"]');
    await click('button[data-pin="' + id + '"]');
    await click("#manager-toggle");
    expect(app.workspace?.target === id, "explicit target");
  }

  function message() { return control<HTMLTextAreaElement>("#draft-message"); }
  function edit(text: string) {
    const field = message();
    expect(!field.readOnly, "editable");
    field.value = text;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }

  const state = app.workspace;
  const map = state?.entries.find(row => row.name === "Map 1k");
  const linked = state?.entries.find(row => row.branch === "review-1");
  const original = app.evidence();
  const head = app.history.head;
  expect(app.info.check && app.info.practice && !app.info.secondary && app.draft && state &&
    map && linked && head && state.target === map.id && state.viewing === map.id &&
    app.history.offset + app.history.active === 995, "source");
  const [pair, day] = state.spaces;
  const sample = "  길 안내\n<draft> · " + "한글".normalize("NFD") + "\n";
  managerStage("draft-switch");
  await space(pair.id);
  expect(app.workspace?.target === map.id && !app.workspace.tabs.includes(map.id) &&
    app.workspace.viewing === linked.id, "outside target");
  managerStage("draft-open");
  await click("#show-draft");
  const field = message();
  const label = control(".draft-target").textContent;
  expect(label?.includes("Map 1k") && label.includes("Outside tabs") &&
    control(".draft-head:not(:empty)").textContent?.includes(head), "target HEAD");
  expect(field.value === (restart ? sample : ""), "persisted message");
  if (!restart) {
    // Replay IME and shortcut guards without injecting any system input.
    field.dispatchEvent(new Event("compositionstart"));
    edit(sample);
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", isComposing: true, bubbles: true }));
    expect(app.draft.isOpen && ui<HTMLButtonElement>("draft-save").disabled, "composition");
    field.dispatchEvent(new Event("compositionend"));
    const enter = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
    field.dispatchEvent(enter);
    expect(enter.defaultPrevented && !field.readOnly && app.draft.isOpen, "IME confirmation");
    field.dispatchEvent(new KeyboardEvent("keydown", { ctrlKey: true, code: "Digit1", bubbles: true }));
    managerStage("draft-save");
    await click("#draft-save");
    expect(ui("draft-status").textContent === "Saved locally" && message().value === sample, "saved locally");
  }
  edit("Unsaved edit");
  await click("#draft-close");
  await click("#draft-back");
  expect(message().value === "Unsaved edit", "keep editing");
  await click("#draft-close");
  await click("#draft-confirm");
  expect(!app.draft.isOpen && app.workspace?.viewing === linked.id, "drop edits only");
  managerStage("draft-return");
  await space(day.id);
  managerStage("draft-linked");
  await pin(linked.id);
  await click("#show-draft");
  expect(message() !== field && !message().value &&
    control(".draft-target").textContent?.includes("Different from Viewing"), "separate editor");
  if (!restart) {
    edit("Temporary linked message");
    await click("#draft-save");
    await click("#draft-discard");
    await click("#draft-back");
    expect(message().value === "Temporary linked message", "discard cancelled");
    await click("#draft-discard");
    await click("#draft-confirm");
    expect(!message().value && ui("draft-status").textContent === "No saved message", "discard linked only");
  }
  await click("#draft-close");
  managerStage("draft-repin");
  await pin(map.id);
  managerStage("draft-reopen");
  await click("#show-draft");
  expect(message().value === sample && !document.querySelector("#draft-editor draft"), "exact pinned text");
  await click("#draft-close");
  const after = app.evidence();
  expect(!app.draft.isOpen && app.workspace?.viewing === map.id && app.workspace.target === map.id &&
    app.workspace.active === day.id && sameMembers(app.workspace.tabs, state.tabs) &&
    JSON.stringify(app.workspace.spaces) === JSON.stringify(state.spaces), "tabs and spaces");
  expect(after.active === original.active && after.first === original.first &&
    Math.abs(after.pixel - original.pixel) * devicePixelRatio <= 1 &&
    JSON.stringify(after.selected) === JSON.stringify(original.selected), "reading point");
}
