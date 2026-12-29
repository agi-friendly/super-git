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
  async function exercise() {
    expect(app.info.check && app.info.direct_check && canReadMain(app.info) &&
      app.manager?.visible && app.workspace && !app.workspace.entries.length && !app.workspace.tabs.length);
    const before = JSON.stringify(app.evidence());
    const revision = app.workspace.revision;
    const view = "#main-only[open]";
    const summary = view + " .primary-summary";
    await click("#manager-main-only");
    const saved = !!document.querySelector("#main-only-forget");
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
    if (document.querySelector("#main-only-paged")) {
      stage = "main-only paging offer";
      expect(!document.querySelector(view + " .primary-list"));
      await click("#main-only-paged");
    }
    stage = "main-only first page";
    const count = control(view + " [data-mode]");
    const mode = count.getAttribute("data-mode");
    const total = Number(count.textContent?.split(" of ")[1]);
    expect(Number.isSafeInteger(total) && total > 100 && mode === (total > 10000 ? "paged" : "indexed"));
    const head = control(summary + " .mono").textContent;
    const warnings = [...control(summary).querySelectorAll(".primary-warning")];
    expect(head && warnings.length && warnings.every(row => row.textContent?.includes("Unverified")));
    const locked = warnings.filter(row => row.textContent?.includes("Lock marker")).length;
    const pages: {offset: number; shas: string[]}[] = [];
    const capture = (offset: number) => {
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
    stage = "main-only keyboard paging";
    const key = (node: HTMLElement, key: string, isComposing = false) =>
      node.dispatchEvent(new KeyboardEvent("keydown", {key, isComposing, bubbles:true, cancelable:true}));
    key(list, "ArrowRight", true);
    expect(list.isConnected);
    await click("#main-only-next");
    key(capture(100), "ArrowLeft");
    await app.settled();
    key(capture(0), "End");
    await app.settled();
    key(capture(Math.floor((total - 1) / 100) * 100), "Home");
    await app.settled();
    stage = "main-only close";
    key(capture(0), "Escape");
    await app.settled();
    expect(!document.querySelector(view) && !document.querySelector("#main-only .primary-list"));
    expect(app.workspace.revision === revision + Number(!saved) && !app.workspace.entries.length &&
      !app.workspace.tabs.length && !app.workspace.spaces.length && app.workspace.viewing === null &&
      app.workspace.target === null && JSON.stringify(app.evidence()) === before);
    return {ok:true, saved, head, total, warnings:warnings.length, locked, pages, mode};
  }
  const result = await exercise().catch(() => ({ok:false, reason:stage}));
  await window.sg.report(JSON.stringify(result));
}
