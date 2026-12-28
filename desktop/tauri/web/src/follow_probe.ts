// Hidden SelectedPractice only. The first two Map commits undo each other.
// Check the log, lower panel and floating snapshot separately so that one
// presenter cannot satisfy the assertions for another.
async function checkFollowing(app: LogApp) {
  let stage = "follow source";
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error(stage);
  }
  const follow = app.following!;
  const saved = app.evidence();
  const lower = ui("follow-changes");
  const list = ui("follow-paths");
  const diff = ui("follow-diff");
  const dialog = ui<HTMLDialogElement>("revision-view");
  const panel = ui("selected-panel");
  const focused = () => document.activeElement === app.grid;
  const closed = () => !dialog.open && panel.hidden && !app.selectedFiles?.isOpen;
  const sha = (i: number) => app.row(i)!.sha;
  const coast = "trails/coast.txt", note = "trails/길 안내.txt";
  expect(app.info.check && app.info.selected_example && app.info.practice && !app.workspace &&
    !app.info.secondary && follow && app.quickLook && closed() && focused());
  expect(!saved.error && saved.active === sha(0) && equalIds(saved.selected, [sha(0)]));

  function click(id: string) {
    const button = ui<HTMLButtonElement>(id);
    expect(button && !button.disabled && !button.closest("[hidden],[inert]"));
    button.click();
  }
  function row(i: number, toggle = false) {
    const item = ui("row-" + i);
    expect(item && item.dataset.sha === sha(i));
    item.dispatchEvent(new MouseEvent("click", {bubbles:true, ctrlKey:toggle}));
    expect(focused());
  }
  const paths = () => [...list.querySelectorAll<HTMLButtonElement>("button[data-follow-row]")];
  function path(name: string) {
    const item = paths().find(button => button.title.startsWith(name + " · "));
    expect(item);
    return item;
  }
  async function ready(...indices: number[]) {
    await follow.settled();
    const commits = indices.map(sha);
    expect(focused() && !lower.hidden && lower.dataset.state === "ready" &&
      lower.dataset.commits === commits.join(",") && equalIds(app.evidence().selected, commits));
    expect(!lower.querySelector("script"));
  }
  function compare(name: string) {
    const item = path(name);
    item.click();
    item.dispatchEvent(new MouseEvent("dblclick", {bubbles:true}));
    return follow.settled();
  }
  async function pin(kind: "revision" | "selected") {
    const viewer = kind === "revision" ? dialog : panel;
    const before = lower.getBoundingClientRect();
    const top = list.scrollTop;
    const open = ui("follow-open");
    expect(open.textContent?.includes("Open in separate viewer"));
    open.focus({preventScroll:true});
    click("follow-open");
    await app.quickLook!.settled();
    expect(focused() && !viewer.inert && getComputedStyle(viewer).position === "fixed");
    const right = viewer.getBoundingClientRect();
    expect(viewer.dataset.dock === "right" && right.width > innerWidth / 2 && right.height > innerHeight / 2);
    expect(right.bottom <= before.top && right.top >= 40);
    click(kind + "-dock");
    expect(viewer.getAttribute("data-dock") === "left" && viewer.getBoundingClientRect().left < right.left);
    click(kind + "-dock");
    const after = lower.getBoundingClientRect();
    expect(after.top === before.top && after.height === before.height && list.scrollTop === top);
  }
  function close(kind: "revision" | "selected") {
    ui(kind + "-close").focus({preventScroll:true});
    click(kind + "-close");
    expect(closed() && focused() && !lower.hidden && lower.dataset.state === "ready");
  }

  stage = "follow single modes";
  await ready(0);
  click("follow-tree");
  expect(list.querySelector("details summary") && paths().length === 2);
  path(note).click();
  click("follow-list");
  expect(!list.querySelector("details") && path(note).querySelector("bdi")?.textContent === "길 안내.txt");
  click("follow-table");
  await follow.settled();
  expect(path(note).getAttribute("aria-current") === "true" && list.querySelectorAll("th").length === 4);
  const counts = [...list.querySelectorAll("td:nth-child(n+3)")];
  expect(counts.length === 4 && counts.every(cell => cell.textContent === "—") && !window.sg.followStatsRequests());

  stage = "follow single comparison";
  await compare(coast);
  checkPatchReader(diff.querySelector("pre")!);
  expect(!diff.hidden && diff.getAttribute("data-state") === "accumulated" &&
    diff.textContent?.includes("-High tide") && diff.textContent.includes("+North gate"));
  click("follow-back");

  stage = "follow single snapshot";
  await pin("revision");
  expect(dialog.open && dialog.dataset.space === "pinned" && panel.hidden);
  row(1, true);
  await ready(0, 1);
  expect(dialog.open && ui("revision-source").textContent?.endsWith(sha(0)) &&
    ui("revision-patch").textContent?.includes("+North gate"));
  close("revision");

  stage = "follow union modes";
  expect(list.querySelectorAll("th").length === 2 && paths().length === 2 &&
    !list.querySelector("[data-follow-sort]") && !window.sg.followStatsRequests());
  expect(path(note).title.includes("Added") && path(note).title.includes("Deleted"));
  click("follow-list");
  expect(path(coast).querySelector("bdi")?.textContent === "coast.txt");
  click("follow-tree");
  expect(list.querySelector("details summary") && paths().length === 2);

  stage = "follow reverted file";
  await compare(coast);
  expect(!diff.hidden && diff.dataset.state === "same" && diff.textContent?.includes("No changes") &&
    !diff.querySelector("pre"));
  click("follow-back");
  expect(diff.hidden && paths().length === 2);

  stage = "follow union snapshot";
  await pin("selected");
  expect(!dialog.open && !panel.hidden);
  row(3);
  await ready(3);
  expect(paths().length === 1 && path("other.txt") && !panel.hidden);
  const pinned = [...ui("selected-details").querySelectorAll("code")].map(node => node.textContent ?? "");
  expect(equalIds(pinned, [sha(0), sha(1)]));
  close("selected");
  expect(paths().length === 1 && path("other.txt"));

  stage = "follow coalesced selection";
  const before = window.sg.followRequests();
  row(4);
  row(0);
  row(1);
  row(2, true);
  await ready(1, 2);
  expect(window.sg.followRequests() === before + 1 && paths().length === 2 && !list.textContent?.includes("other.txt"));

  stage = "follow accumulated comparison";
  await compare(coast);
  expect(!diff.hidden && diff.getAttribute("data-state") === "accumulated" &&
    diff.textContent?.includes("+High tide") && diff.textContent.includes("-North end"));
  click("follow-back");

  stage = "follow stale comparison";
  // Navigation in this turn supersedes the old diff before native delivery.
  const pending = compare(note);
  expect(diff.getAttribute("data-state") === "loading");
  row(0);
  await pending;
  await ready(0);
  expect(diff.hidden && paths().length === 2 && !lower.textContent?.includes("Use the detour"));

  stage = "follow switched log";
  const tab = (id: number) => ui("repos").querySelector<HTMLButtonElement>('button[data-repo="' + id + '"]')!;
  const leaving = compare(coast);
  expect(diff.getAttribute("data-state") === "loading");
  tab(1).click();
  expect(diff.hidden && !paths().length && !lower.dataset.commits);
  await Promise.all([app.settled(), leaving]);
  expect(!app.evidence().error && app.evidence().repo === 1 && diff.hidden &&
    lower.dataset.commits === app.row(0)?.sha && !lower.textContent?.includes("North gate"));
  tab(saved.repo).click();
  await app.settled();
  await ready(0);

  stage = "follow restored log";
  const restored = app.evidence();
  expect(!restored.error && closed() && focused() && !window.sg.followStatsRequests() &&
    restored.repo === saved.repo && restored.scope === saved.scope && restored.snapshot === saved.snapshot &&
    restored.active === saved.active && equalIds(restored.selected, saved.selected) &&
    restored.first === saved.first && Math.abs(restored.pixel - saved.pixel) * devicePixelRatio <= 1);
  return {single:true, union:true, modes:true, noCounts:true, reverted:true, accumulated:true,
    singlePin:true, unionPin:true, dock:true, coalesced:true, stale:true, switched:true, restored:true};
}
