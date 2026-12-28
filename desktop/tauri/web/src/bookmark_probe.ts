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
  const list = () => window.sg.bookmarks({kind: "list"}, new AbortController().signal);
  const card = (id: string) => '.bookmark-row[data-id="' + id + '"]';
  if (elsewhere) {
    await act("#bookmark-list");
    expect(dialog.open && rows().length === 2 &&
      !dialog.querySelector(".bookmark-go:enabled, .bookmark-edit:enabled"), "another checkout");
    await act("#bookmark-close");
    expect(JSON.stringify(before) === JSON.stringify(app.evidence()) && target === app.workspace.target, "no substitution");
    return null;
  }
  expect(before.active && before.selected.length === 1, "exact row");
  if (!restart) {
    await act("#bookmark-save");
    expect(ui("bookmark-feedback").textContent === "Bookmarked for 24 hours", "initial default");
  }
  await act("#bookmark-list");
  const start = await list();
  const first = start.marks.find(item => item.sha === before.active);
  expect(first && first.duration === "24h" && first.expires === first.created + 86_400_000, "original 24 hours");
  const id = first.id;
  expect(dialog.open && rows().length === (restart ? 2 : 1) &&
    document.querySelector(card(id) + " code")?.textContent === before.active, "saved row");
  await act("#bookmark-close");
  expect(before.active === app.evidence().active && before.pixel === app.evidence().pixel, "list unchanged");
  if (restart) {
    await act("#bookmark-save");
    expect(ui("bookmark-feedback").textContent?.includes("Already bookmarked"), "no renewal");
    const bad = await window.sg.bookmarks({kind:"visit", revision:start.revision, id,
      row:{offset:900, row:94}}, new AbortController().signal).then(() => false, () => true);
    expect(bad && app.evidence().active === before.active, "wrong row");
  }

  await act("#row-994");
  const secondSha = app.evidence().active;
  expect(secondSha && secondSha !== before.active, "moved independently");
  if (!restart) await act("#bookmark-save");
  await act("#bookmark-list");
  const second = (await list()).marks.find(item => item.sha === secondSha);
  expect(second && second.id !== id && rows().length === 2, "same scope, two marks");
  async function edit(mark: BookmarkItem, period: BookmarkDuration, setDefault: boolean, cancel = false) {
    await act(card(mark.id) + " .bookmark-edit");
    const input = ui<HTMLSelectElement>("bookmark-duration");
    const check = ui<HTMLInputElement>("bookmark-set-default");
    expect(!check.checked && input.options.length === 5, "fresh opt-in");
    input.value = period;
    input.dispatchEvent(new Event("change"));
    if (setDefault) check.click();
    const end = bookmarkDeadline(mark.created, period);
    expect(ui("bookmark-deadline").textContent?.includes(end === null ? "No expiry" : bookmarkUTC(end)),
      "preview from creation");
    await act(cancel ? "#bookmark-cancel" : "#bookmark-apply");
    expect(!ui("bookmark-editor") && app.evidence().active === secondSha, "edit did not navigate");
    return list();
  }
  if (!restart) {
    const unchanged = await edit(second, "forever", true, true);
    expect(unchanged.defaultDuration === "24h" && unchanged.revision === 2 &&
      unchanged.marks[0].expires === second.expires, "cancel leaves storage unchanged");
    for (const [duration, preference] of [
      ["3d", "24h"], ["7d", "7d"], ["30d", "7d"], ["forever", "7d"],
    ] as const) {
      const saved = await edit(second, duration, duration === "7d");
      const mark = saved.marks[0];
      expect(mark.id === second.id && mark.duration === duration && mark.created === second.created &&
        mark.expires === bookmarkDeadline(second.created, duration) &&
        saved.defaultDuration === preference && ui("bookmark-default").textContent?.includes(bookmarkPeriods[preference].label) &&
        JSON.stringify(saved.marks[1]) === JSON.stringify(first), "only edited mark and chosen default");
    }
    const stale = await window.sg.bookmarks({kind:"retention", revision:2, id:second.id,
      duration:"24h", setDefault:true, row:{offset:900, row:94}}, new AbortController().signal)
      .then(() => false, () => true);
    expect(stale, "stale preference denied");
  } else {
    expect(start.defaultDuration === "7d" && second.duration === "forever" &&
      second.expires === null && ui("bookmark-default").textContent?.includes("7 days"), "periods after restart");
    await act(card(second.id) + " .bookmark-go");
    expect(!dialog.open && app.evidence().active === secondSha, "permanent entry still verified");
    await act("#row-993");
    await act("#bookmark-save");
    expect(ui("bookmark-feedback").textContent === "Bookmarked for 7 days", "new mark inherits default");
    await act("#bookmark-list");
    const saved = await list();
    const added = saved.marks[0];
    expect(saved.marks.length === 3 && added.sha === app.evidence().active &&
      added.expires === added.created + 7 * 86_400_000 && added.duration === "7d", "future mark only");
    await act(card(added.id) + " .bookmark-remove");
    expect(rows().length === 2 && ui("bookmark-message").textContent === "Bookmark removed." &&
      JSON.stringify((await list()).marks) === JSON.stringify(start.marks), "other marks preserved");
  }
  await act(card(id) + " .bookmark-go");
  expect(!dialog.open && app.evidence().active === before.active && app.workspace.revision === layout &&
    app.workspace.target === target && app.evidence().first === before.first &&
    Math.abs(app.evidence().pixel - before.pixel) * devicePixelRatio <= 1, "verify and go");
  return {sha: before.active, id, permanent: second.id};
}
