// Both synthetic Map histories add map.txt in the root and leave it alone
// thereafter. A dirty working file in Organizer must give the same answer.
async function checkSingleRoot(app: LogApp) {
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error();
  }
  const before = app.evidence();
  const target = app.workspace?.target;
  const follow = app.singleFollow;
  expect(app.info.check && app.info.single_files && !app.info.secondary &&
    !app.info.file_statistics && !app.info.selected_files && !app.selectedFiles && follow &&
    before.active && before.scope === "HEAD" && before.total === 1000 &&
    app.row(999)?.sha === before.active && !app.row(999)?.parents.length);
  await follow.settled();
  const pane = ui("follow-changes"), list = ui("follow-paths");
  const file = () => list.querySelector<HTMLButtonElement>('[data-follow-row="0"]');
  const reads = window.sg.singleReads(), counts = window.sg.singleCounts();
  expect(reads > 0 && counts === 0 && pane.dataset.state === "ready" &&
    pane.dataset.commits === before.active && list.querySelectorAll("[data-follow-row]").length === 1);
  for (const mode of ["tree", "list"]) {
    ui("follow-" + mode).click();
    expect(list.dataset.mode === mode && file()?.textContent === "map.txt" &&
      !list.querySelector("table") && window.sg.singleCounts() === counts);
  }
  file()!.click();
  ui("follow-table").click();
  await follow.settled();
  const row = list.querySelector<HTMLTableRowElement>("tbody tr");
  expect(list.dataset.mode === "table" && row?.cells.length === 4 &&
    row.cells[0].textContent === "map.txt" && row.cells[1].textContent === "Added" &&
    ui("follow-status").textContent?.includes("Patch lines · Empty tree"));
  const added = row.cells[2].textContent, removed = row.cells[3].textContent;
  expect(added === "1" && removed === "0");
  for (const field of ["removed", "added"]) {
    const sort = list.querySelector<HTMLButtonElement>(`[data-follow-sort="${field}"]`);
    expect(sort && !sort.disabled);
    sort.click();
    expect(sort.closest("th")?.getAttribute("aria-sort") === "ascending" &&
      file()?.getAttribute("aria-current") === "true");
  }
  expect(window.sg.singleReads() === reads && window.sg.singleCounts() === counts + 1);

  file()!.dispatchEvent(new MouseEvent("dblclick", {bubbles: true}));
  await app.revision.settled();
  const dialog = ui<HTMLDialogElement>("revision-view");
  expect(dialog.open && !dialog.dataset.space && !ui("revision-alert").textContent &&
    ui("revision-source").textContent?.endsWith(before.active) &&
    ui("revision-patch").textContent?.includes("+journey") &&
    dialog.querySelector('[data-revision-entry="0"][aria-pressed="true"] bdi')?.textContent === "map.txt");
  ui("revision-close").click();
  ui("follow-tree").click();
  expect(!dialog.open && JSON.stringify(app.evidence()) === JSON.stringify(before) && app.workspace?.target === target);
  return {root:before.active, added:Number(added), removed:Number(removed)};
}

// Exercise the real primary webview after the regular Practice checks.
// No user keystrokes, text, paths or patch content enter the report.
async function checkSingleSelection(app: LogApp, stage: (name:string) => void) {
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error();
  }
  function key(type: "keydown" | "keyup", code = "Space", options: KeyboardEventInit = {}) {
    const target = document.activeElement;
    expect(target);
    const event = new KeyboardEvent(type, {
      key:code === "Space" ? " " : code, code, bubbles:true, cancelable:true, ...options,
    });
    target.dispatchEvent(event);
    return event.defaultPrevented;
  }
  const before = app.evidence();
  const follow = app.singleFollow, preview = app.quickLook;
  expect(app.info.check && app.info.practice && !app.workspace && follow && preview);
  ui("oldest").click();
  await app.settled();
  const root = await checkSingleRoot(app);
  const dialog = ui<HTMLDialogElement>("revision-view");
  const pinned = () => dialog.open && !dialog.inert && dialog.dataset.space === "pinned" &&
    ui("revision-source").textContent?.endsWith(root.root) && !ui("revision-alert").textContent;
  const grid = app.grid;
  const lower = ui("follow-changes");
  stage("single Space input and IME");
  app.search.focus();
  expect(document.activeElement === app.search && !key("keydown") && !key("keyup"));
  grid.focus({preventScroll:true});
  expect(document.activeElement === grid && !key("keydown", "Space", {isComposing:true}) &&
    !key("keyup", "Space", {isComposing:true}) && !dialog.open);

  stage("single Space pinned Table");
  expect(key("keydown") && key("keyup"));
  await preview.settled();
  expect(pinned() && document.activeElement === grid);
  ui("revision-table-mode").click();
  const path = dialog.querySelector<HTMLTableRowElement>("#statistics-table tbody tr");
  expect(path?.cells.length === 4 && path.cells[0].textContent === "map.txt" &&
    path.cells[2].textContent === "1" && path.cells[3].textContent === "0" &&
    ui("statistics-status").textContent?.includes("Patch lines"));

  stage("single pinned and following independence");
  // Three changes in one turn must produce a single current-row read.
  const reads = window.sg.singleReads(), counts = window.sg.singleCounts();
  const adjacent = app.row(998)?.sha;
  expect(adjacent && adjacent !== root.root);
  for (const code of ["ArrowUp", "ArrowDown", "ArrowUp"]) expect(key("keydown", code));
  await follow.settled();
  expect(app.evidence().active === adjacent && lower.dataset.state === "ready" &&
    lower.dataset.commits === adjacent && !lower.querySelector("[data-follow-row]") &&
    ui("follow-status").textContent?.includes("0 paths") && pinned() &&
    window.sg.singleReads() === reads + 1 && window.sg.singleCounts() === counts);
  expect(key("keydown", "Escape") && !dialog.open && document.activeElement === grid);

  stage("single hold and release");
  expect(key("keydown", "ArrowDown"));
  await follow.settled();
  expect(lower.dataset.commits === root.root && key("keydown"));
  // Only the hold threshold needs a clock. Wait on the native read itself.
  await new Promise<void>(resolve => window.setTimeout(resolve, QUICK_LOOK_HOLD_MS + 200));
  await preview.settled();
  expect(dialog.open && dialog.inert && dialog.dataset.space === "held" &&
    ui("revision-source").textContent?.endsWith(root.root) && !ui("revision-alert").textContent &&
    document.activeElement === grid);
  key("keyup");
  expect(!dialog.open && document.activeElement === grid);

  stage("single selection boundary and return");
  ui("row-998").dispatchEvent(new MouseEvent("click", {ctrlKey:true, bubbles:true}));
  expect(app.history.selected.size === 2 && !lower.querySelector("[data-follow-row]") && !dialog.open);
  if (app.info.multi_files) {
    stage("selected root and adjacent commit");
    expect(!key("keydown", "Space", {isComposing:true}) && !key("keyup", "Space", {isComposing:true}));
    await follow.settled();
    expect(lower.dataset.state === "ready" && lower.querySelectorAll("[data-follow-row]").length === 1 &&
      !lower.querySelector("[data-follow-sort]") && !window.sg.followStatsRequests());
    expect(key("keydown") && key("keyup"));
    await preview.settled();
    expect(app.ordinarySelected?.isOpen && !dialog.open && document.activeElement === grid);
    expect(key("keydown", "Escape") && !app.ordinarySelected?.isOpen);
  } else expect(!key("keydown") && !key("keyup"));
  ui("back").click();
  await app.settled();
  // Oldest may teach us a total that the initial page did not know.
  const restored = app.evidence();
  expect(!restored.error && restored.repo === before.repo && restored.scope === before.scope &&
    restored.snapshot === before.snapshot && restored.active === before.active &&
    equalIds(restored.selected, before.selected) && restored.first === before.first &&
    restored.pixel === before.pixel && restored.offset === before.offset);
  return {...root, adjacent};
}
