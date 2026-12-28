// Hidden ManagerPractice only. Use the same controls, page tickets and
// worker as a normal viewer. Never send paths, revisions or marker tokens.
async function checkRevision(app: LogApp): Promise<void> {
  let stage = "revision source";
  const log = app.history;
  const dialog = ui<HTMLDialogElement>("revision-view");

  function expect(ok: unknown): asserts ok {
    if (!ok) throw new Error(stage);
  }

  function button(selector: string) {
    const target = document.querySelector<HTMLElement>(selector);
    expect(target && !target.matches(":disabled") && !target.closest("[hidden],[inert]"));
    return target;
  }

  async function click(selector: string) {
    button(selector).click();
    await app.revision.settled();
    await app.settled();
    expect(!log.busy && !app.evidence().error && !ui("revision-alert").textContent);
  }

  function source(scope: string, sha: string) {
    const label = ui("revision-source").textContent ?? "";
    expect(dialog.open && label.includes("Map 1k") && label.endsWith(scope + " · " + sha));
    expect(!dialog.querySelector("script"));
  }

  async function scope(name: string) {
    expect(!dialog.open && !app.scope.disabled);
    app.scope.value = name;
    expect(app.scope.value === name);
    app.scope.dispatchEvent(new Event("change", { bubbles: true }));
    await app.settled();
    expect(log.scope === name && !app.evidence().error);
    if (name === "HEAD") expect(log.active + log.offset === 999);
    else expect(log.active === 0 && log.offset === 0);
  }

  async function exercise() {
    expect(app.info.check && app.info.practice && !app.info.secondary && app.workspace);
    expect(!app.manager?.visible && !dialog.open && !app.search.value);
    const saved = app.evidence();
    const target = app.workspace.target;
    const layout = JSON.stringify([app.workspace.tabs, app.workspace.spaces]);
    expect(log.repo?.name === "Map 1k" && log.head && saved.active && saved.selected.length === 1);
    expect(saved.scope === "HEAD" && log.offset + log.active === 995);

    stage = "revision cancel";
    button("#revision-files").click();
    expect(dialog.open);
    button("#revision-close").click();
    await app.revision.settled();
    expect(!dialog.open && !ui("revision-alert").textContent);

    stage = "revision root comparison";
    app.scroll.scrollTop = app.scroll.scrollHeight;
    app.scroll.dispatchEvent(new Event("scroll"));
    await click("#row-999");
    const oldest = app.evidence().active;
    expect(oldest && !app.row(999)?.parents.length);
    await click("#revision-files");
    source("HEAD", oldest);
    await click("#revision-history");
    await click('button[data-revision-edge="0"]');
    const patch = ui("revision-diff").textContent ?? "";
    expect(patch.includes("Empty tree → " + oldest) && patch.includes("+journey"));
    await click("#revision-close");
    expect(app.evidence().active === oldest);

    stage = "revision changed files";
    await click("#revision-details");
    source("HEAD", oldest);
    expect(ui("revision-patch").textContent?.includes("+journey"));
    const filter = ui<HTMLInputElement>("revision-filter");
    filter.value = "guide.md";
    filter.dispatchEvent(new Event("input"));
    expect(!dialog.querySelector("[data-revision-entry]"));
    filter.value = "MAP";
    filter.dispatchEvent(new Event("input"));
    expect(button('[data-revision-entry="0"]').textContent?.includes("map.txt"));
    await click("#revision-close");

    stage = "revision scope and selection";
    const remote = "refs/remotes/origin/main";
    await scope(remote);
    const head = log.head;
    const tip = app.evidence().active;
    expect(tip && head && tip !== head);
    button("#row-1").dispatchEvent(new MouseEvent("click", { ctrlKey: true, bubbles: true }));
    expect(log.selected.size === 2 && ui<HTMLButtonElement>("revision-files").disabled &&
      ui<HTMLButtonElement>("revision-details").disabled);
    await click("#row-0");
    await click("#revision-details");
    source(remote, tip);
    expect(ui("revision-message").textContent?.includes("Remote preview"));
    await click("#revision-close");

    stage = "revision committed bytes";
    await click("#revision-files");
    source(remote, tip);
    expect(dialog.querySelectorAll("[data-revision-entry]").length === 1);
    await click('button[data-revision-entry="0"]');
    await click("#revision-preview");
    expect(ui("revision-body").querySelector("pre")?.textContent === "journey\n");
    await click("#revision-close");
    await click("#revision-head");
    source("HEAD", head);
    await click("#revision-close");
    expect(app.evidence().active === tip && log.scope === remote);

    stage = "revision literal message";
    const literal = log.rows.findIndex(row => row.subject.includes("<script>"));
    expect(literal >= 0);
    await click("#row-" + literal);
    await click("#log-copy");
    await click('#log-copy-actions [data-copy="message"]');
    source(remote, log.rows[literal].sha);
    const message = ui("revision-message");
    expect(!message.childElementCount && message.textContent?.includes(log.rows[literal].subject));
    expect(ui("revision-status").textContent?.includes("Copy Full Message"));
    // A scripted click may open a preview but must never publish it.
    await click("#revision-copy");
    expect(dialog.open && !ui("log-copy-status").textContent);
    await click("#revision-close");

    stage = "revision return";
    await scope(saved.scope);
    await click("#oldest");
    app.scroll.scrollTop = (saved.first - log.offset) * 30 + saved.pixel;
    app.scroll.dispatchEvent(new Event("scroll"));
    await click("#row-995");
    const end = app.evidence();
    expect(end.repo === saved.repo && end.scope === saved.scope && end.snapshot === saved.snapshot);
    expect(end.active === saved.active && equalIds(end.selected, saved.selected) && end.first === saved.first &&
      Math.abs(end.pixel - saved.pixel) * devicePixelRatio <= 1);
    expect(app.workspace.target === target && app.workspace.viewing === saved.repo &&
      JSON.stringify([app.workspace.tabs, app.workspace.spaces]) === layout);
  }

  try {
    await exercise();
  } catch {
    throw new Error(stage);
  } finally {
    if (dialog.open) app.revision.close();
  }
}
