// A fresh Manager Practice profile contains an independent reference with
// real small edits, duplicate names, an exact move and two different parents.
async function checkFileStatistics(app: LogApp) {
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
  ui("row-1").dispatchEvent(new MouseEvent("click", {ctrlKey:true, bubbles:true}));
  expect(app.history.selected.size === 2 && ui<HTMLButtonElement>("revision-details").disabled, "single only");
  await click("row-0");
  await click("revision-details");
  expect(document.querySelectorAll("#revision-list details").length === 2 && !busy(), "default Tree");
  const ticket = app.revision["ticket"];
  await click("revision-list-mode");
  const names = [...document.querySelectorAll<HTMLButtonElement>("#revision-list [data-revision-entry]")];
  const guides = names.filter(row => row.querySelector("bdi")?.textContent === "guide.txt");
  expect(guides.length === 2 && guides[0].title.includes("docs/guide.txt") &&
    guides[1].title.includes("src/guide.txt") && guides.every(row => row.querySelector("small")), "List names");
  const old = names.find(row => row.title.endsWith("old.txt"));
  expect(old, "old path");
  old.click();
  const localReads = calls() - initial;
  expect(localReads === 0 && !busy(), "Tree or List dispatched statistics");
  await click("revision-table-mode");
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
  const beforeMerge = calls();
  await click("revision-table-mode");
  const choose = ui<HTMLSelectElement>("statistics-parent");
  expect(choose && !choose.hidden && !choose.value && calls() === beforeMerge, "no default parent");
  const rawPatch = ui("revision-patch").textContent;
  for (const [ordinal, file] of [["1","east.txt"],["2","west.txt"]]) {
    choose.value = ordinal;
    choose.dispatchEvent(new Event("change"));
    await app.revision.settled();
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
  await scope(start.scope);
  expect(app.evidence().active === start.active && app.workspace?.target === pinned, "return");
  return {commit, observed, localReads, tableReads, sortReads, parentReads, cancelled:pending.aborted, staleDenied:rejected};
}
