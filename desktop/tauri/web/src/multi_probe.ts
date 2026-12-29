// Hidden standard-app checks use the same rendered rows and requests as
// Work. Only generated commit IDs, timings and counters leave the webview.
function multiRow(app: LogApp, index: number, options: MouseEventInit = {}) {
  const node = ui("row-" + index);
  if (!node || node.dataset.sha !== app.row(index)?.sha) throw Error();
  node.dispatchEvent(new MouseEvent("click", {bubbles:true, ...options}));
  if (document.activeElement !== app.grid) throw Error();
}

async function checkMultiBoundary(app: LogApp, stage: (name: string) => void) {
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error();
  }
  stage("multi cross-page dispatch");
  const follow = app.singleFollow;
  const saved = app.evidence();
  const top = app.scroll.scrollTop;
  const lower = ui("follow-changes");
  const reads = window.sg.followRequests();
  const patches = window.sg.followComparisons();
  const counts = window.sg.singleCounts();
  expect(app.info.check && app.info.multi_files && !app.info.secondary && follow && app.ordinarySelected &&
    saved.repo === 2 && saved.loaded === 200 && saved.scope === "HEAD");

  // Replace two transient ranges in the same turn. The final pair spans
  // page tickets 0 and 100, including the merge at the end of page one.
  const start = performance.now();
  for (const i of [97, 98, 99]) {
    multiRow(app, i);
    multiRow(app, i + 1, {shiftKey:true});
  }
  const gestureMs = Math.round(performance.now() - start);
  const selected = [app.row(99)!.sha, app.row(100)!.sha];
  expect(equalIds(app.evidence().selected, selected) && lower.getAttribute("data-state") === "loading");
  await follow.settled();
  const readyMs = Math.round(performance.now() - start);
  stage("multi cross-page checked empty list");
  const requests = window.sg.followRequests() - reads;
  const comparisons = window.sg.followComparisons() - patches;
  const paths = ui("follow-paths").querySelectorAll("[data-follow-row]").length;
  expect(lower.dataset.state === "ready" && lower.dataset.commits === selected.join(",") &&
    paths === 0 && ui("follow-paths").textContent?.includes("No changed paths") &&
    requests === 1 && comparisons === 0 && window.sg.singleCounts() === counts &&
    !window.sg.followStatsRequests() && ui("follow-count").hidden &&
    app.scroll.scrollTop === top && document.activeElement === app.grid);

  stage("restore selection after multi seam");
  // Return the same selection, order and viewport to the pre-existing
  // Oldest / Back checks without using off-screen virtual rows.
  for (const position of [0, top]) {
    app.scroll.scrollTop = position;
    app.scroll.dispatchEvent(new Event("scroll"));
    multiRow(app, position ? 99 : 0, {ctrlKey:!!position});
  }
  const restored = app.evidence();
  expect(restored.first === saved.first && restored.pixel === saved.pixel && restored.active === saved.active &&
    restored.snapshot === saved.snapshot && equalIds(restored.selected, saved.selected) && !app.history.busy);
  return {selected, requests, comparisons, paths, gestureMs, readyMs, restored:true};
}

// The linked checkout's HEAD is separate from the test branch. The
// caller keeps the Map target and saved draft pinned throughout.
async function checkMultiWorkspace(app: LogApp, stage: (name: string) => void) {
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error();
  }
  const saved = app.evidence();
  const follow = app.singleFollow;
  const viewer = app.ordinarySelected;
  const preview = app.quickLook;
  const target = app.workspace?.target;
  expect(app.info.check && app.info.multi_files && follow && viewer && preview &&
    app.workspace && target !== null && target !== saved.repo && saved.scope === "HEAD");
  const paths = ui("follow-paths");
  const diff = ui("follow-diff");
  const panel = ui("selected-panel");
  const sha = (i: number) => app.row(i)!.sha;
  const guide = "src/guide.txt";
  const counts = window.sg.singleCounts();
  const patches = window.sg.followComparisons();

  async function scope(name: string) {
    app.scope.value = name;
    expect(!app.scope.disabled && app.scope.value === name);
    app.scope.dispatchEvent(new Event("change"));
    await app.settled();
    expect(!app.evidence().error && app.history.scope === name && app.workspace?.target === target);
  }

  async function pair(first: number, second: number) {
    multiRow(app, first);
    multiRow(app, second, {ctrlKey:true});
    await follow!.settled();
    const lower = ui("follow-changes");
    const selected = [sha(first), sha(second)];
    expect(equalIds(app.evidence().selected, selected) && lower.dataset.state === "ready" &&
      lower.dataset.commits === selected.join(",") && diff.hidden && ui("follow-count").hidden &&
      window.sg.singleCounts() === counts && !window.sg.followStatsRequests());
  }

  function compare(name: string) {
    const file = [...paths.querySelectorAll<HTMLButtonElement>("[data-follow-row]")]
      .find(node => node.title.startsWith(name + " · "));
    expect(file && !file.disabled);
    file.click();
    file.dispatchEvent(new MouseEvent("dblclick", {bubbles:true}));
    expect(!diff.hidden && diff.dataset.state === "loading");
    return follow!.settled();
  }

  function key(type: string, code: string, composing = false) {
    expect(document.activeElement === app.grid);
    const event = new KeyboardEvent(type, {code, key:code === "Space" ? " " : code,
      bubbles:true, cancelable:true, isComposing:composing});
    app.grid.dispatchEvent(event);
    return event.defaultPrevented;
  }

  stage("multi ordinary union with an exact revert");
  await scope("refs/heads/viewer-tour");
  expect(app.row(0)?.parents[0] === sha(1) && app.row(1)?.parents[0] === sha(2) &&
    app.row(2)?.parents[0] === sha(3) && app.row(3)?.parents.length === 2);
  await pair(0, 1);
  expect(paths.querySelectorAll("[data-follow-row]").length === 1);
  ui("follow-table").click();
  expect(paths.querySelectorAll("th").length === 2 && !paths.querySelector("[data-follow-sort]") &&
    !window.sg.followStatsRequests() && window.sg.singleCounts() === counts &&
    window.sg.followComparisons() === patches);
  await compare(guide);
  expect(diff.getAttribute("data-state") === "same" && diff.textContent?.includes("No changes") && !diff.querySelector("pre"));
  ui("follow-back").click();
  ui("follow-tree").click();

  stage("ordinary multi pin and independent following list");
  app.grid.focus({preventScroll:true});
  expect(!key("keydown", "Space", true) && !key("keyup", "Space", true) && panel.hidden);
  expect(key("keydown", "Space") && key("keyup", "Space"));
  await preview.settled();
  const original = [sha(0), sha(1)];
  const pinned = () => viewer.isOpen && !panel.hidden && !panel.inert &&
    equalIds([...ui("selected-details").querySelectorAll("code")].map(node => node.textContent ?? ""), original);
  expect(pinned() && document.activeElement === app.grid);
  await pair(1, 2);
  expect(pinned() && paths.querySelectorAll("[data-follow-row]").length > 1);
  // The selection has already changed. The pinned comparison must still
  // prove the original revert and never read the new pair's endpoint.
  ui("selected-show-diff").click();
  const snapshot = ui("selected-diff");
  await viewer.comparisonReady;
  expect(snapshot.dataset.state === "accumulated" && snapshot.textContent?.includes("No changes") &&
    snapshot.textContent.includes(original[0]) && !snapshot.querySelector("pre"));
  app.grid.focus({preventScroll:true});
  expect(key("keydown", "Escape") && panel.hidden && !viewer.isOpen);

  stage("ordinary contiguous accumulated comparison");
  await compare(guide);
  expect(diff.getAttribute("data-state") === "accumulated" && diff.textContent?.includes("-old") &&
    diff.textContent.includes("+detour"));
  stage("ordinary gapped comparison");
  await pair(0, 2);
  await compare(guide);
  expect(diff.getAttribute("data-state") === "separate" && diff.textContent?.includes("By Commit") &&
    diff.textContent.includes(sha(0)) && diff.textContent.includes(sha(2)) &&
    !diff.textContent.includes("+detour"));
  stage("ordinary merge only by first-parent edge");
  await pair(2, 3);
  await compare("east.txt");
  expect(diff.getAttribute("data-state") === "separate" && diff.textContent?.includes("parent 1") &&
    diff.textContent.includes(sha(3)) && diff.textContent.includes("+east"));
  ui("follow-back").click();

  stage("ordinary stale comparison cannot cross a ref switch");
  const pending = compare("east.txt");
  await Promise.all([pending, scope("HEAD")]);
  await follow.settled();
  const returned = app.evidence();
  expect(diff.hidden && !diff.textContent && !viewer.isOpen && panel.hidden &&
    ui("follow-changes").dataset.commits === saved.active &&
    returned.repo === saved.repo && returned.active === saved.active && returned.snapshot === saved.snapshot &&
    app.workspace.target === target && window.sg.singleCounts() === counts && !window.sg.followStatsRequests());
}
