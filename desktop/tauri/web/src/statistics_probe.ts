// A fresh Manager Practice profile contains an independent reference with
// real small edits, duplicate names, an exact move and two different parents.
async function checkFileStatistics(app: LogApp, contexts: CheckedFileContext[]) {
  const start = app.evidence();
  const pinned = app.workspace?.target;
  const calls = window.sg.statisticsRequests;
  const initial = calls();
  function expect(ok: unknown, stage: string): asserts ok {
    if (!ok) throw Error("Statistics " + stage);
  }
  async function click(id: string) {
    const button = ui<HTMLButtonElement>(id);
    expect(button && !button.disabled && !button.closest("[hidden],[inert]"), id);
    button.click();
    await app.revision.settled();
    await app.settled();
    expect(!ui("revision-alert").textContent, "Details reader");
  }
  async function scope(name: string) {
    app.scope.value = name;
    app.scope.dispatchEvent(new Event("change", { bubbles: true }));
    await app.settled();
    expect(app.history.scope === name && !app.evidence().error, "switch reference");
  }
  const rows = () => [...document.querySelectorAll<HTMLTableRowElement>("#statistics-table tbody tr")];
  const values = (column: number) => rows().map(row => row.cells[column].textContent);
  const selected = () => document.querySelector<HTMLButtonElement>('#revision-list [aria-pressed="true"]');
  const busy = () => !!document.querySelector("#statistics-table, #statistics-retry:not([hidden])");

  await scope("refs/heads/file-statistics");
  const commit = app.evidence().active;
  expect(commit && app.row(0)?.sha === commit && app.row(1)?.parents.length === 2, "reference");
  if (!app.following && !app.info.manager_branches) await checkHistoryFilter(app);
  const following = app.following ? await checkLowerStatistics(app) : null;
  ui("row-1").dispatchEvent(new MouseEvent("click", {ctrlKey:true, bubbles:true}));
  expect(app.history.selected.size === 2 && ui<HTMLButtonElement>("revision-details").disabled, "single only");
  await click("row-0");
  await click("revision-details");
  expect(document.querySelectorAll("#revision-list details").length === 2 && !busy(), "default Tree");
  const ticket = app.revision["ticket"];
  checkPatchReader(ui("revision-patch"), false, supportsActionPalette(app.info) && !app.info.secondary);
  expect(ui("revision-patch").querySelectorAll('[data-kind="add"]').length >= 4096 &&
    app.revision["ticket"] === ticket, "large patch and ticket");
  await click("revision-list-mode");
  const names = [...document.querySelectorAll<HTMLButtonElement>("#revision-list [data-revision-entry]")];
  const guides = names.filter(row => row.querySelector("bdi")?.textContent === "guide.txt");
  expect(guides.length === 2 && guides[0].title.includes("docs/guide.txt") &&
    guides[1].title.includes("src/guide.txt") && guides.every(row => row.querySelector("small")), "List names");
  checkFileContext(app, ["docs/guide.txt", "src/guide.txt", "안내.txt"], contexts);
  const old = names.find(row => row.title.endsWith("old.txt"));
  expect(old, "old path");
  if (supportsActionPalette(app.info)) {
    const pre = ui("revision-patch");
    const reader = pre.parentElement!;
    const raw = pre.textContent;
    const split = reader.querySelector<HTMLButtonElement>(".patch-split")!;
    const unified = reader.querySelector<HTMLButtonElement>(".patch-unified")!;
    pre.scrollTop = 1234;
    const original = pre.scrollTop;
    split.click();
    const pane = reader.querySelector<HTMLElement>(".split-scroll")!;
    expect(original > 0 && pane.scrollTop > 0, "split scroll");
    unified.click();
    expect(Math.abs(pre.scrollTop - original) <= 1, "return to exact line");
    split.click();
    old.click();
    const inView = (view: HTMLElement, selector: string) => {
      const row = [...view.querySelectorAll<HTMLElement>(selector)].find(el => el.textContent?.includes("old.txt"));
      if (!row) return false;
      const r = row.getBoundingClientRect(), bounds = view.getBoundingClientRect();
      return r.top < bounds.bottom && r.bottom > bounds.top;
    };
    expect(inView(pane, '.split-wide[data-kind="file"]'), "jump in split");
    unified.click();
    expect(inView(pre, '.patch-line[data-kind="file"]') && pre.textContent === raw &&
      app.revision["ticket"] === ticket, "jump survives toggle");
  } else old.click();
  const localReads = calls() - initial;
  expect(localReads === 0 && !busy(), "Tree or List dispatched statistics");
  await click("revision-table-mode");
  expect(!document.getElementById("file-context-review"), "no folded rename context");
  const tableReads = calls() - initial;
  const observed = rows().map(row => [...row.cells].map(cell => cell.textContent));
  expect(observed.length === 7 && selected()?.title.includes("old.txt") && selected()?.title.includes("new.txt"),
    "rename and selection");
  expect(ui("statistics-table").getBoundingClientRect().width > 300, "visible columns");
  for (const [label, status, plus, minus] of [
    ["empty","A","0","0"], ["image.bin","A","—","—"], ["src/guide.txt","M","1","1"],
    ["generated.txt","A","4096","0"], ["docs/guide.txt","M","1","2"],
    ["old.txt → new.txt","R100","0","0"], ["안내.txt","A","1","0"],
  ]) {
    expect(observed.some(line => line.join("|") === [label,status,plus,minus].join("|")), "line counts");
  }
  for (const [id, col, highest] of [["statistics-added", 2, "4096"], ["statistics-removed", 3, "2"]] as const) {
    await click(id);
    expect(values(col)[0] === "0" && values(col)[6] === "—", "ascending");
    await click(id);
    expect(values(col)[0] === highest && values(col)[6] === "—", "descending");
  }
  const sortReads = calls() - initial - tableReads;
  expect(tableReads === 1 && sortReads === 0 && selected()?.title.includes("old.txt"), "sort request or selection");
  await click("revision-tree-mode");
  expect(selected()?.title.endsWith("old.txt"), "selection on Tree return");
  ui("revision-table-mode").click();
  const pending = app.revision["changed"]?.["request"]?.signal;
  expect(pending && !pending.aborted, "live request");
  await click("revision-list-mode");
  expect(pending.aborted && !busy(), "discard late replies");
  await click("revision-close");
  expect(app.evidence().active === commit, "preserve selection");
  await click("row-1");
  await click("revision-details");
  expect(ui("revision-list-mode").getAttribute("aria-pressed") === "true", "mode preference");
  checkFileContext(app, ["east.txt"], contexts);
  const beforeMerge = calls();
  await click("revision-table-mode");
  const choose = ui<HTMLSelectElement>("statistics-parent");
  expect(choose && !choose.hidden && !choose.value && calls() === beforeMerge, "no default parent");
  const rawPatch = ui("revision-patch").textContent;
  for (const [ordinal, file] of [["1","east.txt"],["2","west.txt"]]) {
    choose.value = ordinal;
    choose.dispatchEvent(new Event("change"));
    await app.revision.settled();
    expect(!document.getElementById("file-context-review"), "no table parent context");
    expect(rows().length === 1 && values(0)[0] === file && values(2)[0] === "1", "merge parent " + ordinal);
    expect(!!rows()[0].querySelector("button") === (ordinal === "1") &&
      ui("revision-patch").textContent === rawPatch, "first-parent patch only");
  }
  const parentReads = calls() - beforeMerge;
  expect(parentReads === 2, "one read per explicit parent");
  const rejected = await window.sg.statistics({ticket, parent:null}, new AbortController().signal)
    .then(() => false, () => true);
  expect(rejected, "spent Details ticket");
  await click("revision-tree-mode");
  await click("revision-close");
  if (app.following) {
    // Try the same example a person can open for both a fully reverted
    // comparison and real counts, without changing the checked-out branch.
    await scope("refs/heads/viewer-tour");
    const follow = app.following;
    await follow.settled();
    const selected = [app.row(0)?.sha, app.row(1)?.sha];
    ui("row-1").dispatchEvent(new MouseEvent("click", {ctrlKey:true, bubbles:true}));
    await follow.settled();
    const path = ui("follow-paths").querySelector<HTMLButtonElement>("[data-follow-row]");
    expect(path && path.title.startsWith("src/guide.txt · "), "tour selection");
    path.dispatchEvent(new MouseEvent("dblclick", {bubbles:true}));
    await follow.settled();
    expect(ui("follow-diff").dataset.state === "same", "tour no changes");
    ui("follow-open").click();
    await app.quickLook?.settled();
    await click("row-2");
    await follow.settled();
    ui("follow-table").click();
    await follow.settled();
    const snapshot = [...ui("selected-details").querySelectorAll("code")].map(el => el.textContent);
    expect(!ui("selected-panel").hidden && snapshot.join() === selected.join() &&
      app.evidence().active === commit && app.workspace?.target === pinned &&
      [...ui("follow-paths").querySelectorAll("td")].some(cell => cell.textContent === "4096"),
      "tour independent pinned selection");
    ui("selected-close").click();
    ui("follow-tree").click();
  }
  await scope(start.scope);
  expect(app.evidence().active === start.active && app.workspace?.target === pinned, "return");
  return {commit, observed, following, tour:!!app.following, localReads, tableReads, sortReads, parentReads, cancelled:pending.aborted, staleDenied:rejected};
}

// Keep a separate call counter so opening Details cannot satisfy this test.
async function checkLowerStatistics(app: LogApp) {
  const follow = app.following!;
  const start = app.evidence();
  const target = app.workspace?.target;
  const count = window.sg.followStatsRequests;
  const initial = count();
  function expect(ok: unknown, stage: string): asserts ok {
    if (!ok) throw Error("Statistics lower " + stage);
  }
  const paths = ui("follow-paths");
  const rows = () => [...paths.querySelectorAll<HTMLTableRowElement>("tbody tr")];
  const sort = (column: string) => {
    const button = paths.querySelector<HTMLButtonElement>('[data-follow-sort="' + column + '"]');
    expect(button && !button.disabled, "sortable " + column);
    button.click();
  };
  const open = async (id: string) => {
    const button = ui<HTMLButtonElement>(id);
    expect(!button.disabled && !button.hidden, "open " + id);
    button.click();
    await follow.settled();
  };
  await follow.settled();
  await open("follow-list");
  await open("follow-tree");
  expect(count() === initial, "no eager counts");
  await open("follow-table");
  const observed = rows().map(row => [...row.cells].map(cell => cell.textContent));
  expect(count() === initial + 1 && observed.length === 8, "one table");
  for (const [column, maximum, index] of [["added", "4096", 2], ["removed", "2", 3]] as const) {
    sort(column);
    expect(rows()[0].cells[index].textContent === "0", "ascending");
    sort(column);
    const all = rows();
    expect(all[0].cells[index].textContent === maximum &&
      all[all.length - 1].cells[index].textContent === "—", "descending");
  }
  const reads = count() - initial;
  expect(reads === 1, "local sort");
  ui("row-1").dispatchEvent(new MouseEvent("click", {ctrlKey:true, bubbles:true}));
  await follow.settled();
  expect(count() === initial + 1 && paths.querySelectorAll("th").length === 2, "multi without counts");
  await open("row-1");
  expect(count() === initial + 1 && !ui("follow-parent").hidden, "explicit merge parent");
  await open("follow-parent");
  expect(count() === initial + 2 && rows().length === 1 &&
    rows()[0].cells[0].textContent === "east.txt" && rows()[0].cells[2].textContent === "1", "first parent");
  await open("follow-tree");
  await open("row-0");
  expect(count() === initial + 2 && app.evidence().active === start.active &&
    target === app.workspace?.target, "stable target");
  return {observed, reads, explicitMerge:true, noMulti:true};
}
