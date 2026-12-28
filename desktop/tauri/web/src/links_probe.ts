// Only run with ManagerPractice's isolated check profile after restoring the
// distant Map selection. The second process must find the original group.
async function checkLinks(app: LogApp, panel: LinkedWork, restart: boolean): Promise<void> {
  let stage = "links source";
  const saved = app.evidence();
  const layout = () => JSON.stringify([app.workspace?.tabs, app.workspace?.spaces, app.workspace?.target]);
  const initial = layout();
  const map = app.workspace?.target;
  const linked = app.workspace?.entries.find(entry => entry.branch === "review-1");
  const dialog = ui<HTMLDialogElement>("links-dialog");

  function expect(ok: unknown): asserts ok {
    if (!ok) throw new Error(stage);
  }

  async function click(selector: string) {
    const el = document.querySelector<HTMLButtonElement>(selector);
    expect(el && !el.matches(":disabled") && !el.closest("[hidden],[inert]"));
    el.click();
    await panel.settled();
    await app.settled();
    expect(!app.evidence().error && !ui("links-alert").textContent);
  }

  function membership() {
    expect(dialog.open && ui("links-groups").textContent?.includes("Related"));
    expect(ui("links-groups").textContent?.includes("하늘 <script>") && !dialog.querySelector("script"));
    expect(dialog.querySelectorAll("[data-link-open]").length === 2);
    expect(saved.active && ui("links-members").textContent?.includes(saved.active));
    expect(ui("links-members").textContent?.includes(" · #" + map + " · "));
  }

  try {
    expect(app.info.check && app.info.practice && !app.info.secondary && app.workspace);
    expect(map === saved.repo && linked && app.workspace.tabs.includes(linked.id));
    expect(saved.scope === "HEAD" && app.history.offset + app.history.active === 995);
    await click("#links-show");
    if (!restart) {
      stage = "links mark";
      await click("#links-mark");
      expect(saved.active && ui("links-editor").textContent?.includes(saved.active));
      await click("#links-close");
      await click('button[data-repo="' + linked.id + '"]');
      stage = "links create";
      await click("#links-show");
      ui<HTMLInputElement>("links-name").value = "First link";
      await click("#links-create");
      ui<HTMLInputElement>("links-rename").value = "하늘 <script>";
      await click("#links-save-name");
    } else {
      stage = "links restore";
      membership();
      await click('[data-link-repo="' + linked.id + '"] [data-link-open]');
      expect(!dialog.open && app.workspace.viewing === linked.id);
      await click("#links-show");
    }
    stage = "links sibling to original";
    membership();
    await click('[data-link-repo="' + map + '"] [data-link-open]');
    expect(!dialog.open && app.workspace.viewing === map && app.evidence().active === saved.active);
    await click("#links-show");
    membership();
    await click("#links-close");
    expect(layout() === initial);
    expect(app.workspace.entries.every(entry => entry.available));
    expect(!ui("pinned").textContent?.includes("Unavailable"));
    app.scroll.scrollTop = (saved.first - app.history.offset) * 30 + saved.pixel;
    app.scroll.dispatchEvent(new Event("scroll"));
    await app.settled();
  } finally {
    panel.close();
  }
}
