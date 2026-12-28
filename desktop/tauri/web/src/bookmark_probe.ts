// Only the standard Manager check exercises local bookmark storage.
// Compare the second launch with the first via the private profile oracle.
async function checkBookmark(app: LogApp, restart: boolean, elsewhere: boolean) {
  const pane = app.bookmarks;
  function expect(ok: unknown, step: string): asserts ok {
    if (!ok) throw Error("Bookmark check failed · " + step);
  }
  if (app.info.manager_branches || app.info.selected_files || app.info.workspace_writer ||
      app.info.fetch_example || app.info.sealed_changes) {
    expect(!pane && !ui("bookmark-save"), "isolated role");
    return null;
  }
  expect(app.info.check && app.info.practice && app.workspace && pane, "primary only");
  const before = app.evidence();
  const target = app.workspace.target;
  const layout = app.workspace.revision;
  const dialog = ui<HTMLDialogElement>("bookmark-dialog");
  const rows = () => dialog.querySelectorAll<HTMLElement>(".bookmark-row");
  async function act(selector: string) {
    const button = document.querySelector<HTMLButtonElement>(selector);
    expect(button && !button.matches(":disabled") && !button.closest("[hidden],[inert]"), selector);
    button.click();
    await pane!.settled();
    await app.settled();
  }
  if (elsewhere) {
    await act("#bookmark-list");
    expect(dialog.open && rows().length === 1 && dialog.querySelector<HTMLButtonElement>(".bookmark-go")?.disabled,
      "another checkout");
    await act("#bookmark-close");
    expect(JSON.stringify(before) === JSON.stringify(app.evidence()) && target === app.workspace.target, "no substitution");
    return null;
  }
  expect(before.active && before.selected.length === 1, "exact row");
  if (!restart) {
    await act("#bookmark-save");
    expect(ui("bookmark-feedback").textContent?.includes("Bookmarked"), "save");
  }
  await act("#bookmark-list");
  const id = rows()[0]?.dataset.id;
  expect(dialog.open && id && rows().length === 1 && rows()[0].dataset.status === "saved" &&
    rows()[0].querySelector("code")?.textContent === before.active, "saved row");
  await act("#bookmark-close");
  expect(before.active === app.evidence().active && before.pixel === app.evidence().pixel, "list unchanged");
  if (restart) {
    await act("#bookmark-save");
    expect(ui("bookmark-feedback").textContent?.includes("Already bookmarked"), "no renewal");
    // The other row is present on the same verified page but has no bookmark.
    const {revision} = await window.sg.bookmarks({kind:"list"}, new AbortController().signal);
    const bad = await window.sg.bookmarks({kind:"visit", revision, id,
      row:{offset:900, row:94}}, new AbortController().signal).then(() => false, () => true);
    expect(bad && app.evidence().active === before.active, "wrong row");
  }
  await act("#row-994");
  expect(app.evidence().active !== before.active, "moved independently");
  if (restart) {
    await act("#bookmark-save");
    await act("#bookmark-list");
    expect(rows().length === 2 && rows()[0].dataset.id !== id && rows()[1].dataset.id === id, "same scope, two marks");
    await act(".bookmark-remove");
    expect(rows().length === 1 && rows()[0].dataset.id === id &&
      ui("bookmark-message").textContent === "Bookmark removed.", "remove only the other mark");
  } else await act("#bookmark-list");
  await act(".bookmark-go");
  expect(!dialog.open && app.evidence().active === before.active && app.workspace.revision === layout &&
    app.workspace.target === target && app.evidence().first === before.first &&
    Math.abs(app.evidence().pixel - before.pixel) * devicePixelRatio <= 1, "verify and go");
  return { sha: before.active, id };
}
