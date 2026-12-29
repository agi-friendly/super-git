// Only the hidden Organizer check can report synthetic SHAs. The picker
// broker and Git oracle are independent of these rendered rows.
async function runMainCheck(app: LogApp) {
  let stage = "main-only role";
  function expect(value: unknown): asserts value {
    if (!value) throw Error();
  }
  const control = (selector: string) => {
    const node = document.querySelector<HTMLElement>(selector);
    expect(node && !node.closest("[hidden],[inert]") && !node.matches(":disabled"));
    return node;
  };
  const click = async (selector: string) => {
    control(selector).click();
    await app.settled();
  };
  const view = "#main-only[open]";
  const summary = view + " .primary-summary";
  function temporaryView() {
    expect(control(view).getAttribute("aria-label") === "Read once · Not saved");
    expect(control(view + " h2").textContent === "Read once · Not saved");
    expect(!document.querySelector("#main-only-register, #main-only-forget, #main-only-pick"));
  }
  function closed() {
    expect(!document.querySelector(view) && !document.querySelector("#main-only .primary-list"));
  }
  async function readPages(temporary: boolean) {
    const role = temporary ? "read once" : "main-only";
    if (temporary) temporaryView();
    const offered = !!document.querySelector("#main-only-paged");
    if (offered) {
      stage = role + " paging offer";
      expect(!document.querySelector(view + " .primary-list"));
      await click("#main-only-paged");
    }
    stage = role + " first page";
    const count = control(view + " [data-mode]");
    const mode = count.getAttribute("data-mode");
    const total = Number(count.textContent?.split(" of ")[1]);
    expect(Number.isSafeInteger(total) && total > 100 && mode === (total > 10000 ? "paged" : "indexed"));
    expect(offered === (mode === "paged"));
    const head = control(summary + " .mono").textContent;
    const warnings = [...control(summary).querySelectorAll(".primary-warning")];
    expect(head && warnings.length && warnings.every(row => row.textContent?.includes("Unverified")));
    expect(warnings.every(row => !row.matches("[tabindex], [role=button]") &&
      !row.querySelector("button, a, input, [tabindex], [role=button]")));
    const locked = warnings.filter(row => row.textContent?.includes("Lock marker")).length;
    const pages: {offset: number; shas: string[]}[] = [];
    const capture = (offset: number) => {
      if (temporary) temporaryView();
      const list = control(view + " .primary-list");
      const shas = [...list.querySelectorAll<HTMLTableCellElement>("tbody td.mono")].map(cell => cell.title);
      expect(shas.length === Math.min(100, total - offset));
      expect(control(view + " [data-mode]").textContent ===
        "Commits " + (offset + 1) + "–" + (offset + shas.length) + " of " + total);
      expect(offset || shas[0] === head);
      pages.push({offset, shas});
      return list;
    };
    const list = capture(0);
    stage = role + " keyboard paging";
    const key = (node: HTMLElement, key: string, isComposing = false) =>
      node.dispatchEvent(new KeyboardEvent("keydown", {key, isComposing, bubbles:true, cancelable:true}));
    key(list, "ArrowRight", true);
    expect(list.isConnected);
    await click("#main-only-next");
    key(capture(100), "ArrowLeft");
    await app.settled();
    if (!temporary) {
      key(capture(0), "End");
      await app.settled();
      key(capture(Math.floor((total - 1) / 100) * 100), "Home");
      await app.settled();
    }
    stage = role + " close";
    key(capture(0), "Escape");
    await app.settled();
    closed();
    return {head, total, warnings: warnings.length, locked, pages, mode};
  }
  async function readOnce() {
    const trigger = control("#manager-read-once");
    expect(trigger instanceof HTMLButtonElement && trigger.getAttribute("aria-haspopup") === "dialog" &&
      trigger.textContent === "Open Main Once…");
    const workspace = JSON.stringify(app.workspace);
    const before = JSON.stringify(app.evidence());
    const unchanged = () => {
      closed();
      expect(app.manager?.visible && JSON.stringify(app.workspace) === workspace &&
        JSON.stringify(app.evidence()) === before);
    };
    for (const reason of ["picker", "consent"]) {
      stage = "read once canceled " + reason;
      await click("#manager-read-once");
      temporaryView();
      expect(control("#main-only-cancelled[role=status]").textContent === "Cancelled. No history was opened.");
      expect(!document.querySelector(summary + ", #main-only-paged, #main-only .primary-list"));
      await click("#main-only-close");
      unchanged();
    }
    stage = "read once folder";
    await click("#manager-read-once");
    const result = await readPages(true);
    unchanged();
    return {...result, cancelled: 2};
  }
  async function exercise() {
    expect(app.info.check && app.info.direct_check && canReadMain(app.info) &&
      app.manager?.visible && app.workspace && !app.workspace.entries.length && !app.workspace.tabs.length &&
      !app.workspace.roots.length && !app.workspace.spaces.length &&
      app.workspace.viewing === null && app.workspace.target === null);
    const before = JSON.stringify(app.evidence());
    const revision = app.workspace.revision;
    expect(!!document.querySelector("#manager-read-once") === (revision === 0));
    // The next broker request checks disk before permitting registration.
    // Reopening a saved record must not replay the temporary authorizations.
    const temporary = revision === 0 ? await readOnce() : null;
    stage = "main-only list";
    await click("#manager-main-only");
    const saved = !!document.querySelector("#main-only-forget");
    expect(saved === (revision !== 0));
    if (!saved) {
      for (const reason of ["picker", "consent"]) {
        stage = "main-only canceled " + reason;
        await click("#main-only-pick");
        expect(!document.querySelector(summary) && !document.querySelector("#main-only-register"));
        expect(app.workspace.revision === revision);
      }
    }
    stage = "main-only folder";
    await click("#main-only-pick");
    if (!saved) {
      stage = "main-only registration";
      control(summary);
      await click("#main-only-register");
    }
    const registered = await readPages(false);
    expect(!document.querySelector("#manager-read-once"));
    expect(app.workspace.revision === revision + Number(!saved) && !app.workspace.entries.length &&
      !app.workspace.tabs.length && !app.workspace.spaces.length && app.workspace.viewing === null &&
      app.workspace.target === null && JSON.stringify(app.evidence()) === before);
    return {ok:true, saved, ...registered, temporary};
  }
  const result = await exercise().catch(() => ({ok:false, reason:stage}));
  await window.sg.report(JSON.stringify(result));
}
