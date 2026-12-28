// Only Manager Practice owns this six-checkout profile. The direct Map
// checkout can opt in. Search registrations must not inherit that grant.
async function checkTracking(app: LogApp, restart: boolean) {
  function expect(ok: unknown, step: string): asserts ok {
    if (!ok) throw Error("tracking " + step);
  }

  async function click(selector: string) {
    const button = document.querySelector<HTMLButtonElement>(selector);
    expect(button && !button.disabled && !button.closest("[hidden],[inert]"), selector);
    button.click();
    await app.settled();
  }

  const state = app.workspace;
  const map = state?.entries.find(entry => entry.name === "Map 1k");
  const before = app.evidence();
  expect(app.info.practice && app.info.check && !app.info.secondary && !app.manager?.visible &&
    state && state.entries.length === 6 && map?.main && map.path && state.target === map.id &&
    state.viewing === map.id && app.history.active + app.history.offset === 995, "fixture");

  const layout = () => JSON.stringify([app.workspace?.entries.map(row => [row.id, row.family, row.path]),
    app.workspace?.viewing, app.workspace?.tabs, app.workspace?.target, app.workspace?.spaces]);
  const original = layout();
  const mode = () => app.workspace?.entries.find(row => row.id === map.id)?.tracking;
  const anchor = 'button[data-track="' + map.id + '"]';
  function checked() {
    const dialog = document.querySelector<HTMLDialogElement>("#tracking-dialog");
    expect(dialog?.open && dialog.querySelectorAll(".tracking-parent").length === 1 &&
      dialog.querySelectorAll(".tracking-row").length === 1 &&
      dialog.querySelector(".tracking-row .mgr-path")?.textContent === map?.path &&
      ui("tracking-status").textContent === "1 in scope · 0 excluded", "approved scope");
  }

  await click("#manager-toggle");
  await click('button[data-browse="all"]');
  const actions = document.querySelectorAll("[data-track]");
  if (!app.info.native_signals) {
    expect(!actions.length, "unsupported platform");
  } else {
    expect(actions.length === 1 && mode() === (restart ? "on" : "off"), "initial opt-in");
    if (restart) {
      await click(anchor);
      expect(!document.querySelector(".tracking-report"), "no automatic scope read");
      await click("#tracking-check");
      checked();
      await click("#tracking-save");
      expect(mode() === "off", "stop");
    }
    const revision = app.workspace?.revision;
    await click(anchor);
    checked();
    await click("#tracking-close");
    expect(mode() === "off" && app.workspace?.revision === revision, "cancel");
    await click(anchor);
    checked();
    await click("#tracking-save");
    expect(mode() === "on" && !document.querySelector("#tracking-dialog"), "confirm");
    await click(anchor);
    await click("#tracking-check");
    checked();
    await click("#tracking-close");
  }
  await click("#manager-toggle");
  const after = app.evidence();
  expect(original === layout() && !after.error && before.active === after.active && before.snapshot === after.snapshot &&
    before.first === after.first && Math.abs(before.pixel - after.pixel) * devicePixelRatio <= 1 &&
    JSON.stringify(before.selected) === JSON.stringify(after.selected), "preserve Work");
}
