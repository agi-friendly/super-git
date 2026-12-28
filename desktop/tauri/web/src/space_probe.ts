// Hidden SelectedPractice only. Dispatch to the actual focused DOM node so
// a preview that stole keyboard focus cannot pass by targeting the grid.
async function checkSpacePreview(app: LogApp) {
  let stage = "space source";
  function expect(ok: unknown): asserts ok {
    if (!ok) throw new Error(stage);
  }

  const files = app.selectedFiles;
  const saved = app.evidence();
  const dialog = ui<HTMLDialogElement>("revision-view");
  const panel = ui("selected-panel");
  const head = app.row(0)?.sha, second = app.row(1)?.sha;
  expect(app.info.check && app.info.selected_example && app.info.practice &&
    !app.info.secondary && !app.workspace && files && head && second);
  expect(!saved.error && saved.active === head && equalIds(saved.selected, [head]));

  function key(type: "keydown" | "keyup", code = "Space", options: KeyboardEventInit = {}) {
    const target = document.activeElement;
    expect(target);
    const event = new KeyboardEvent(type, {
      code, key: code === "Space" ? " " : code, bubbles: true, cancelable: true, ...options,
    });
    target.dispatchEvent(event);
    return event.defaultPrevented;
  }

  function tap(code = "Space") {
    expect(key("keydown", code));
    key("keyup", code);
  }

  const focused = (target = app.grid) => document.activeElement === target;
  const closed = () => !dialog.open && panel.hidden && !files.isOpen && !ui("selected-notice").textContent;
  // Only the gesture needs elapsed time. Each read has its own completion.
  const hold = () => new Promise<void>(resolve => window.setTimeout(resolve, 650));
  async function single(mode: "held" | "pinned") {
    // Quick Look defers host.load by a microtask so a released gesture
    // cannot start a native read. Wait for this request, not its predecessor.
    await Promise.resolve();
    await app.revision.settled();
    await app.quickLook?.settled();
    expect(dialog.open && dialog.dataset.space === mode && panel.hidden && focused());
    expect(!ui("revision-alert").textContent && ui("revision-source").textContent?.endsWith(saved.active!));
    checkPatchReader(ui("revision-patch"), mode === "held");
    expect(focused());
    const patch = ui("revision-patch").textContent;
    expect(patch?.includes("-High tide") && patch.includes("+North gate") &&
      !dialog.querySelector("script") && equalIds(app.evidence().selected, saved.selected));
  }

  stage = "space text and composition";
  app.search.focus();
  expect(focused(app.search));
  expect(!key("keydown") && !key("keyup"));
  const editor = document.createElement("div");
  editor.contentEditable = "true";
  document.body.append(editor);
  try {
    editor.focus();
    expect(focused(editor) && !key("keydown") && !key("keyup"));
  } finally {
    editor.remove();
  }
  app.grid.focus({preventScroll:true});
  expect(focused());
  for (const options of [{isComposing:true}, {key:"Process"}, {ctrlKey:true}, {metaKey:true}]) {
    expect(!key("keydown", "Space", options) && !key("keyup", "Space", options));
  }
  expect(closed());

  stage = "space tap";
  tap();
  await single("pinned");
  tap();
  expect(closed() && focused());

  stage = "space context pin";
  ui("row-0").dispatchEvent(new MouseEvent("contextmenu", {bubbles:true, cancelable:true}));
  const pin = ui<HTMLButtonElement>("pin-changed-files");
  expect(pin && !pin.disabled && pin.closest("dialog[open]"));
  pin.click();
  expect(focused());
  await single("pinned");
  tap("Escape");
  expect(closed() && focused());

  stage = "space pin filter";
  tap();
  await single("pinned");
  const filter = ui<HTMLInputElement>("revision-filter");
  filter.focus();
  let bounced = false;
  filter.addEventListener("blur", () => { bounced = true; }, {once:true});
  filter.dispatchEvent(new Event("compositionstart"));
  expect(!key("keydown", "Space", {isComposing:true}));
  key("keydown", "KeyF", {key:"f", metaKey:true});
  filter.dispatchEvent(new Event("compositionend"));
  expect(focused(filter) && !bounced && dialog.open);
  app.grid.focus();
  app.history.selectAll();
  expect(app.history.selected.size > 32);
  tap();
  expect(closed());
  app.history.select(0);
  expect(app.evidence().active === head);

  stage = "space hold";
  expect(key("keydown"));
  key("keydown", "Space", {repeat:true});
  await hold();
  await single("held");
  key("keydown", "Space", {repeat:true});
  expect(dialog.open && dialog.dataset.space === "held" && focused());
  key("keyup");
  expect(closed() && focused());

  stage = "space blur";
  expect(key("keydown"));
  window.dispatchEvent(new Event("blur"));
  key("keyup");
  await app.revision.settled();
  expect(closed() && focused());

  stage = "space navigation";
  expect(key("keydown"));
  tap("ArrowDown");
  key("keyup");
  await app.revision.settled();
  expect(closed() && app.evidence().active === second);
  tap("ArrowUp");
  expect(app.evidence().active === head);

  stage = "space cancel while reading";
  tap();
  await Promise.resolve();
  expect(dialog.open && ui("revision-area").inert);
  const pending = app.revision.settled();
  tap("Escape");
  await pending;
  expect(closed() && !ui("revision-source").textContent && focused());

  stage = "space selected union";
  ui("row-1").dispatchEvent(new MouseEvent("click", {ctrlKey:true, bubbles:true}));
  expect(equalIds(app.evidence().selected, [head, second]));
  tap();
  await Promise.resolve();
  await files.pending;
  await app.quickLook?.settled();
  expect(!dialog.open && !panel.hidden && !panel.inert && focused());
  const paths = [...ui("selected-list").querySelectorAll<HTMLButtonElement>("button[data-row]")];
  expect(paths.length === 2 && ["trails/coast.txt", "trails/길 안내.txt"].every(path =>
    paths.some(button => button.title === path + " · 2 commits")));
  const commits = [...ui("selected-details").querySelectorAll("code")].map(node => node.textContent ?? "");
  expect(equalIds(commits, [head, second]) && equalIds(app.evidence().selected, [head, second]));
  tap();
  expect(closed() && focused());

  stage = "space button pending search";
  const trigger = ui("selected-open");
  trigger.focus();
  trigger.click();
  // Change focus in the same turn, before even a cached response can arrive.
  app.search.focus();
  app.search.dispatchEvent(new CompositionEvent("compositionstart", {bubbles:true, data:"ㅎ"}));
  await files.pending;
  await app.quickLook?.settled();
  expect(focused(app.search) && !panel.hidden && !panel.inert);
  app.search.dispatchEvent(new CompositionEvent("compositionend", {bubbles:true, data:"한"}));
  app.grid.focus();
  tap();
  expect(closed() && focused());

  stage = "space button pin";
  trigger.focus();
  ui("selected-open").click();
  await files.pending;
  await app.quickLook?.settled();
  expect(!panel.hidden && !panel.inert);
  expect(panel.contains(document.activeElement));
  const original = ui("selected-list").firstElementChild;
  app.grid.focus();
  expect(key("keydown"));
  await hold();
  key("keyup");
  expect(!panel.hidden && ui("selected-list").firstElementChild === original);
  tap();
  expect(closed() && focused());

  stage = "space held union";
  expect(key("keydown"));
  await hold();
  await files.pending;
  await app.quickLook?.settled();
  expect(!panel.hidden && panel.inert && focused());
  window.dispatchEvent(new Event("blur"));
  expect(closed() && focused());
  key("keyup");
  expect(closed());

  stage = "space switch during union";
  const tab = (id: number) => ui("repos").querySelector<HTMLButtonElement>('button[data-repo="' + id + '"]')!;
  tap();
  await Promise.resolve();
  const reading = files.pending;
  expect(files.isOpen && ui("selected-open").textContent === "Cancel Selected Files");
  tab(1).click();
  await Promise.all([reading, app.settled()]);
  expect(closed() && !app.evidence().error && app.evidence().repo === 1);
  stage = "space stale release";
  expect(key("keydown"));
  tab(saved.repo).click();
  await app.settled();
  key("keyup");
  await app.revision.settled();
  const restored = app.evidence();
  expect(closed() && focused() && !restored.error && restored.repo === saved.repo &&
    restored.scope === saved.scope && restored.snapshot === saved.snapshot && restored.active === saved.active &&
    equalIds(restored.selected, saved.selected) && restored.first === saved.first &&
    Math.abs(restored.pixel - saved.pixel) * devicePixelRatio <= 1);
  return {pendingSearch:true, buttonPin:true, pinFilter:true, oversizedClose:true, tap:true, context:true, escape:true, hold:true, repeat:true, blur:true, navigation:true,
    cancelled:true, inputs:true, union:true, heldUnion:true, switched:true, staleRelease:true};
}
