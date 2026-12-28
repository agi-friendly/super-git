// Manager Practice has a local origin/main ref but no configured upstream.
// It must never be guessed from the branch name. The pinned worktree has
// mixed changes; no working status is collected by this history-only read.
async function checkOverview(app: LogApp): Promise<void> {
  function expect(ok: unknown, stage: string): asserts ok {
    if (!ok) throw Error("overview " + stage);
  }
  const panel = app.overview;
  const state = app.workspace;
  const map = state?.entries.find(entry => entry.name === "Map 1k");
  const linked = state?.entries.find(entry => entry.branch === "review-1");
  const original = app.evidence();
  const scope = () => JSON.stringify([app.workspace?.revision, app.workspace?.viewing,
    app.workspace?.target, app.workspace?.tabs, app.workspace?.spaces]);
  const initial = scope();
  expect(panel && app.info.practice && app.info.check && !app.info.secondary && state &&
    state.tabs.length === 6 && linked?.path && map?.path && map.id === state.target &&
    state.viewing === map.id && app.history.head, "setup");
  const dialog = ui<HTMLDialogElement>("overview-dialog");
  const rows = () => dialog.querySelectorAll<HTMLElement>("[data-overview-sha]");
  const refresh = ui<HTMLButtonElement>("overview-refresh");
  const close = ui<HTMLButtonElement>("overview-close");
  ui("show-overview").click();
  try {
    await panel.settled();
    const tabs = [...dialog.querySelectorAll<HTMLButtonElement>("[data-overview-repo]")];
    expect(dialog.open && sameMembers(tabs.map(t => Number(t.dataset.overviewRepo)), state.tabs), "tab order");
    expect(ui("overview-scope").textContent?.includes("Working status not checked"), "history only");
    if (app.info.native_signals) {
      expect(!refresh.disabled && tabs.every(t => t.textContent?.includes("No upstream configured")),
        "local comparison");
      expect(rows().length === 50 && rows()[0].dataset.overviewSha === app.history.head &&
        ui("overview-details").textContent?.includes(map.path), "HEAD, not selected commit");
      const query = ui<HTMLInputElement>("overview-search");
      query.value = "<script>";
      query.dispatchEvent(new Event("input", {bubbles: true}));
      expect(rows().length === 1 && !dialog.querySelector("script") &&
        rows()[0].textContent?.includes("<script>"), "literal subject");
      query.value = "";
      query.dispatchEvent(new Event("input", {bubbles: true}));
      tabs.find(t => Number(t.dataset.overviewRepo) === linked.id)?.click();
      expect(ui("overview-details").textContent?.includes(linked.path) && rows().length === 1,
        "independent linked selection");
      const feed = ui<HTMLSelectElement>("overview-feed");
      feed.value = "incoming";
      feed.dispatchEvent(new Event("change"));
      expect(!rows().length && ui("overview-commits").textContent?.includes("unavailable"), "unknown incoming");
      refresh.click();
      ui("overview-stop").click();
      await panel.settled();
      expect(refresh.disabled === false && ui("overview-tabs").textContent?.includes("Stopped"), "cancellation");
      refresh.click();
    } else {
      expect(refresh.disabled && ui("overview-status").textContent?.includes("unavailable") && !rows().length,
        "unavailable reader");
    }
    close.click();
    await panel.settled();
    const after = app.evidence();
    expect(!dialog.open && !rows().length && initial === scope() && !after.error &&
      after.active === original.active && after.snapshot === original.snapshot &&
      after.first === original.first && Math.abs(after.pixel - original.pixel) * devicePixelRatio <= 1 &&
      JSON.stringify(after.selected) === JSON.stringify(original.selected), "unchanged Work");
  } finally {
    panel.close();
  }
}
