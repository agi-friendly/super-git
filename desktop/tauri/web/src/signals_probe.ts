// Hidden ManagerPractice only. The second process must observe the same
// reviewed tips before any action could create or replace a checkpoint.
async function checkSignals(app: LogApp, restart: boolean): Promise<void> {
  let stage = "signals source";
  function expect(ok: unknown): asserts ok {
    if (!ok) throw new Error(stage);
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const element = document.querySelector<T>(selector);
    expect(element && !element.matches(":disabled") && !element.closest("[hidden],[inert]"));
    return element;
  }

  const dialog = ui<HTMLDialogElement>("signals-dialog");
  const log = app.history;
  const saved = app.evidence();
  const head = log.head;
  const target = app.workspace?.target;
  const layout = () => JSON.stringify([app.workspace?.tabs, app.workspace?.spaces, app.workspace?.active]);
  const original = layout();
  const native = app.info.native_signals;
  const reason = () => ui("signals-reason").textContent ?? "";

  // The dialog closes asynchronously. Observe the real button and badge
  // transitions instead of guessing how long a page comparison will take.
  async function waitFor(ready: () => boolean) {
    if (ready()) return;
    await new Promise<void>((resolve, reject) => {
      const observer = new MutationObserver(() => {
        if (!ready() && !ui("signals-error").textContent) return;
        observer.disconnect();
        window.clearTimeout(timer);
        resolve();
      });
      const timer = window.setTimeout(() => {
        observer.disconnect();
        reject(new Error(stage));
      }, 50_000);
      observer.observe(document.body, { childList: true, subtree: true, attributes: true });
    });
    expect(ready() && !ui("signals-error").textContent);
  }

  async function apply() {
    const closed = new Promise<void>(resolve => dialog.addEventListener("close", () => resolve(), { once: true }));
    control("#signals-apply").click();
    expect(!dialog.open && !ui("signals-error").textContent);
    await closed;
    await app.settled();
  }

  async function review(selector: string) {
    control(selector).click();
    await waitFor(() => !ui<HTMLButtonElement>("signals-compare").disabled);
    expect(dialog.open && !ui("signals-error").textContent);
    return control("#signals-review strong").textContent;
  }

  function roots(count: number) {
    const lists = [...dialog.querySelectorAll("#signals-review pre")];
    expect(lists.length === count && lists.every(list =>
      list.textContent === '"HEAD" → "refs/heads/main" · ' + head));
  }

  try {
    expect(app.info.check && app.info.practice && !app.info.secondary && app.signals && app.workspace);
    expect(!app.manager?.visible && !dialog.open && !saved.error && saved.selected.length === 1);
    expect(log.repo?.name === "Map 1k" && head && saved.scope === "HEAD" && log.active + log.offset === 995);
    expect(app.row(995)?.author === "Author 5" && app.row(999)?.parents.length === 0);

    stage = "signals window defaults";
    control("#signals-open").click();
    const authors = control<HTMLInputElement>("#signals-authors");
    const noKey = control<HTMLInputElement>("#signals-no-key");
    expect(dialog.open && !authors.value && !noKey.checked && ui("signals-bar").hidden);
    authors.value = "author 5";
    noKey.click();
    if (native) {
      const paths = control<HTMLTextAreaElement>("#signals-paths");
      expect(!paths.value && dialog.textContent?.includes("in this profile"));
      paths.value = "map.txt";
    } else {
      expect(!dialog.querySelector("#signals-paths, #signals-compare"));
    }

    stage = "signals independent text cues";
    await apply();
    expect(!ui("signals-bar").hidden && reason().includes("Author contains") && reason().includes("No issue key"));
    expect(control("#row-995 .signal-badge").textContent?.includes("Author · No key"));
    if (native) {
      stage = "signals changed path";
      await waitFor(() => !reason().includes("Checking paths"));
      expect(!reason().includes("unverified") && !reason().includes("Changed "));
      const kind = control<HTMLSelectElement>("#signals-kind");
      kind.value = "Path";
      kind.dispatchEvent(new Event("change"));
      expect(kind.value === "Path" && reason().includes("1 of " + log.rows.length + " loaded"));
      control("#signals-next").click();
      await app.settled();
      expect(app.evidence().active === app.row(999)?.sha && reason().includes('Changed "map.txt"'));
      expect(control("#row-999 .signal-badge").textContent?.includes("No key · Path"));
      control("#row-995").click();
      await app.settled();
    }

    control("#signals-open").click();
    if (native) {
      stage = restart ? "signals restored checkpoint" : "signals first review";
      const status = await review("#signals-compare");
      roots(restart ? 2 : 1);
      const ack = control<HTMLInputElement>("#signals-acknowledge");
      expect(!ack.checked && ui<HTMLButtonElement>("signals-mark").disabled);
      if (restart) {
        expect(status === "No new commits in this snapshot" && dialog.querySelector("#signals-forget:disabled"));
        expect(ui("signals-mark").textContent === "Replace checkpoint");
      } else {
        expect(status === "No checkpoint for this checkout and scope" && !dialog.querySelector("#signals-forget"));
        stage = "signals explicit save";
        ack.click();
        expect(await review("#signals-mark") === "No new commits in this snapshot");
        roots(2);
        expect(!dialog.querySelector("#signals-mark"));
      }
      expect(ui("signals-review").textContent?.includes(" · Saved "));
      control<HTMLTextAreaElement>("#signals-paths").value = "";
    }

    stage = "signals restore";
    authors.value = "";
    noKey.click();
    await apply();
    app.scroll.scrollTop = (saved.first - log.offset) * 30 + saved.pixel;
    app.scroll.dispatchEvent(new Event("scroll"));
    await app.settled();
    const end = app.evidence();
    expect(!end.error && end.repo === saved.repo && end.snapshot === saved.snapshot && end.scope === saved.scope);
    expect(end.active === saved.active && equalIds(end.selected, saved.selected) && end.first === saved.first &&
      Math.abs(end.pixel - saved.pixel) * devicePixelRatio <= 1);
    expect(app.workspace.target === target && app.workspace.viewing === saved.repo && layout() === original);
    expect(!document.querySelector("#row-995 .signal-badge"));
  } catch {
    throw new Error(stage);
  } finally {
    if (dialog.open) dialog.close();
  }
}
