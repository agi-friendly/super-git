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
    await app.draftPins?.settled();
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

  // Review the linked commit while the destination is outside this space.
  // Preserve its original card through both target switches and restart.
  const dialog = ui<HTMLDialogElement>("draft-pin-dialog");
  let reference: string | undefined;
  let referenceSha: string | undefined;
  if (app.info.manager_branches || app.info.selected_files) {
    expect(!app.info.bookmarks && !app.draftPins && !dialog &&
      !ui("draft-pin-save") && !ui("draft-pin-list"), "isolated role");
  } else {
    const source = app.evidence();
    const layout = app.workspace.revision;
    expect(app.info.bookmarks && app.draftPins && source.repo === linked.id &&
      linked.family !== map.family && source.scope === "HEAD" && source.active &&
      source.active === app.history.head && source.selected.length === 1, "reference source");
    if (!restart) {
      await click("#draft-pin-save");
      const preview = dialog.textContent ?? "";
      expect(dialog.open && preview.includes(source.active) && preview.includes("review-1") &&
        preview.includes("Map 1k") && preview.includes(head) && preview.includes("Outside tabs") &&
        preview.includes("<draft>") && !dialog.querySelector("draft"),
        "preview exact source and saved draft");
      await click("#draft-pin-close");
      await click("#draft-pin-list");
      expect(dialog.open && !dialog.querySelector(".draft-pin-row") &&
        ui("draft-pin-message").textContent === "No draft pins.", "preview did not attach");
      await click("#draft-pin-close");
      await click("#draft-pin-save");
      await click("#draft-pin-confirm");
    } else {
      await click("#draft-pin-list");
    }
    const cards = dialog.querySelectorAll<HTMLElement>(".draft-pin-row[data-id]");
    const card = cards[0];
    expect(dialog.open && cards.length === 1 && card.dataset.id && card.textContent?.includes(source.active) &&
      card.textContent.includes("review-1") && card.textContent.includes("Map 1k") &&
      card.querySelector(".draft-pin-go:enabled"), "reference on original draft");
    reference = card.dataset.id;
    referenceSha = source.active;
    await click(restart ? ".draft-pin-go" : "#draft-pin-close");
    expect(!dialog.open && JSON.stringify(app.evidence()) === JSON.stringify(source) &&
      app.workspace.target === map.id && app.workspace.revision === layout, "reference kept source and target");
  }
  managerStage("draft-return");
  await space(day.id);
  managerStage("draft-linked");
  await pin(linked.id);
  if (reference) {
    await click("#draft-pin-list");
    const card = control(".draft-pin-row");
    expect(dialog.open && card.dataset.id === reference && card.querySelector(".draft-pin-go:disabled") &&
      card.textContent?.includes("Other target") && card.textContent.includes("Map 1k"), "reference did not follow target");
    await click("#draft-pin-close");
  }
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
  if (reference && restart) {
    await click("#draft-pin-list");
    const card = control(".draft-pin-row");
    expect(dialog.open && card.dataset.id === reference &&
      card.querySelector(".draft-pin-go:disabled"), "different viewing checkout");
    await click(".draft-pin-remove");
    expect(!dialog.querySelector(".draft-pin-row") &&
      ui("draft-pin-message").textContent?.includes("Pin removed"), "remove only reference");
    await click("#draft-pin-close");
  }
  managerStage("draft-reopen");
  await click("#show-draft");
  expect(message().value === sample && !document.querySelector("#draft-editor draft"), "exact pinned text");
  if (referenceSha) {
    // Display references while editing without changing a byte of unsaved
    // text or moving the caret. Removal must also be visible in this view.
    const local = "  임시 수정\n" + sample;
    edit(local);
    message().setSelectionRange(3, 5);
    await click("#draft-show-pins");
    const refs = control("#draft-references");
    expect(restart ? refs.textContent === "No active references for this saved draft." :
      refs.querySelector(".draft-reference code")?.textContent === referenceSha &&
      refs.textContent?.includes("review-1"), "references inside draft");
    expect(message().value === local && message().selectionStart === 3 && message().selectionEnd === 5,
      "draft caret and unsaved text");
    edit(sample);
    expect(refs.hidden && !refs.textContent, "invalidate draft references");
  }
  await click("#draft-close");
  const after = app.evidence();
  expect(!app.draft.isOpen && app.workspace?.viewing === map.id && app.workspace.target === map.id &&
    app.workspace.active === day.id && sameMembers(app.workspace.tabs, state.tabs) &&
    JSON.stringify(app.workspace.spaces) === JSON.stringify(state.spaces), "tabs and spaces");
  expect(after.active === original.active && after.first === original.first &&
    Math.abs(after.pixel - original.pixel) * devicePixelRatio <= 1 &&
    JSON.stringify(after.selected) === JSON.stringify(original.selected), "reading point");
}
