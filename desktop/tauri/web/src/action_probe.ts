// Drive the hidden release webview with DOM events only. The Files route
// continues through the same committed-blob and line checks as a direct click.
function checkActionPalette(app: LogApp, route: "files" | "multi" | "refs" | "search" | "workspace") {
  const dialog = ui<HTMLDialogElement>("action-palette");
  const field = ui<HTMLInputElement>("action-query");
  const saved = JSON.stringify(app.evidence());
  const workspace = app.workspace;
  const target = workspace?.target;
  const revision = app.history.revision;
  const query = app.search.value;
  const row = (id: string) => document.getElementById("action-option-" + id);

  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error("Find Action " + route);
  }
  function key(node: HTMLElement, key: string, options: KeyboardEventInit = {}) {
    const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, key, ...options });
    node.dispatchEvent(event);
    return event.defaultPrevented;
  }
  function type(text: string) {
    field.value = text;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }
  function unchanged() {
    expect(JSON.stringify(app.evidence()) === saved && app.history.revision === revision &&
      app.search.value === query && app.workspace === workspace && app.workspace?.target === target);
  }

  app.grid.focus({ preventScroll: true });
  if (route === "workspace" || route === "multi") ui("find-action").click();
  else {
    const metaKey = route === "files";
    expect(key(app.grid, "A", { code: "KeyA", shiftKey: true, metaKey, ctrlKey: !metaKey }));
  }
  expect(dialog.open && document.activeElement === field && row("browse-refs"));
  expect(!!row("more") === !!query && !!row("back") === app.history.canReturn);
  expect(!!row("revision-details") === (app.history.selected.size === 1));
  expect(!!row("revision-files") === (app.history.selected.size === 1));
  expect(!row("show-draft") && !row("show-changes") && !row("reload"));
  const count = ui("action-results").childElementCount;
  expect(count > 0 && count <= 9);
  expect(key(field, "ArrowDown") && ui("action-results").children[1].getAttribute("aria-selected") === "true");
  type("fetch");
  expect(!ui("action-results").childElementCount && key(field, "Enter") && dialog.open);
  expect(key(field, "f", { ctrlKey: true, code: "KeyF" }) && document.activeElement === field);
  unchanged();

  if (route === "files") {
    field.dispatchEvent(new CompositionEvent("compositionstart"));
    expect(key(field, "f", { metaKey: true, code: "KeyF", isComposing: true }) && document.activeElement === field);
    type("파일 이력".normalize("NFD"));
    key(field, "Enter", { isComposing: true });
    field.dispatchEvent(new CompositionEvent("compositionend"));
    expect(row("revision-files") && ui("action-results").childElementCount === 1);
    expect(key(field, "Enter") && dialog.open && document.activeElement === field);
    expect(key(field, "Enter", { repeat: true }) && dialog.open);
    unchanged();
    field.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", code: "Enter" }));
    expect(key(field, "Enter") && !dialog.open && ui<HTMLDialogElement>("revision-view").open);
  } else if (route === "refs") {
    type("브랜치");
    row("browse-refs")!.click();
    expect(!dialog.open && ui<HTMLDialogElement>("ref-picker").open);
    ui("ref-close").click();
    expect(document.activeElement === app.grid);
  } else if (route === "search") {
    type("Ctrl+F");
    expect(key(field, "Enter") && !dialog.open && document.activeElement === app.search);
    expect(!key(app.search, "A", { ctrlKey: true, shiftKey: true, code: "KeyA" }) && !dialog.open);
    app.grid.focus({ preventScroll: true });
  } else {
    key(field, "Process", { shiftKey: true, code: "KeyR" });
    type("변경 파일");
    expect(!!row("revision-details") === (route !== "multi"));
    expect(key(field, "Escape") && dialog.open);
    field.dispatchEvent(new KeyboardEvent("keyup", { key: "Escape", code: "Escape" }));
    expect(key(field, "Escape") && !dialog.open && document.activeElement === app.grid);
    expect(key(app.grid, "Escape", { repeat: true }));
  }
  unchanged();
  return count;
}
