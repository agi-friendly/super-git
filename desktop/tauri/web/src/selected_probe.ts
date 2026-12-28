// Hidden Practice only. Exercise the same webview controls, native ticket
// checks and offline workers as the user-facing SelectedPractice launcher.
async function checkSelectedFiles(app: LogApp) {
  let stage = "selected files launch";
  const files = app.selectedFiles!;
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error(stage);
  }
  const click = (id: string) => {
    const button = ui<HTMLButtonElement>(id);
    expect(button && !button.hidden && !button.disabled);
    button.click();
  };
  const row = (i: number, toggle = false) => {
    const item = ui("row-" + i);
    expect(item?.dataset.sha && item.dataset.sha === app.row(i)?.sha);
    item.dispatchEvent(new MouseEvent("click", {ctrlKey:toggle,bubbles:true}));
  };
  const paths = () => [...ui("selected-list").querySelectorAll<HTMLButtonElement>("button[data-row]")];
  async function show() {
    const before = app.evidence();
    click("selected-open");
    await files.pending;
    const after = app.evidence();
    expect(!ui("selected-panel").hidden && !ui("selected-notice").textContent);
    expect(before.active === after.active && equalIds(after.selected, before.selected));
    expect(before.repo === after.repo && before.snapshot === after.snapshot);
  }
  async function compare(name: string, expected: string) {
    const target = paths().find(item => item.title.startsWith(name + " · "));
    expect(target);
    target.click();
    target.dispatchEvent(new MouseEvent("dblclick", {bubbles:true}));
    const panel = ui("selected-diff");
    expect(panel);
    if (panel.dataset.state === "loading") {
      await new Promise<void>(resolve => {
        const observer = new MutationObserver(() => {
          if (panel.dataset.state !== "loading") {
            observer.disconnect();
            resolve();
          }
        });
        observer.observe(panel, {attributes:true});
      });
    }
    expect(panel.dataset.state === expected && !panel.querySelector("script"));
    return panel;
  }

  async function exercise() {
    expect(app.info.practice && app.info.check && !app.info.secondary && !app.workspace && files);
    expect(!ui("revision-files").hidden && ui("selected-open").hidden);
    const space = await checkSpacePreview(app).catch(error => {
      if (error instanceof Error && /^space [a-z ]+$/.test(error.message)) stage = error.message;
      throw error;
    });
    const following = await checkFollowing(app).catch(error => {
      if (error instanceof Error && /^follow [a-z ]+$/.test(error.message)) stage = error.message;
      throw error;
    });
    click("second");
    await app.settled();
    const head = app.row(0)!.sha;
    const path = "trails/coast.txt";
    stage = "selected files cancel";
    row(1, true);
    click("selected-open");
    click("selected-open");
    await files.pending;
    expect(ui("selected-panel").hidden);
    click("selected-open");
    row(2);
    await files.pending;
    expect(ui("selected-panel").hidden);

    stage = "revert stays listed";
    row(0);
    row(1, true);
    await show();
    expect(paths().length === 2 && !!ui("selected-list").querySelector("details"));
    expect(paths().every(el => el.title.endsWith("2 commits")));
    click("selected-list-mode");
    expect(!ui("selected-list").querySelector("details"));
    expect(paths().some(button => button.querySelector("bdi")?.textContent === "coast.txt" &&
      button.title.startsWith(path)));
    click("selected-table");
    const statuses = [...ui("selected-list").querySelectorAll("tbody tr td:nth-child(2)")];
    expect(ui("selected-list").querySelectorAll("th").length === 2 && statuses.length === 2 &&
      statuses.some(c => c.textContent === "Modified") &&
      statuses.some(c => c.textContent?.includes("Added") && c.textContent.includes("Deleted")));
    const ticket = files["ticket"];
    const reject = (row: number, id = ticket) => window.sg.selectedFiles(
      {kind:"diff",row,ticket:id}, new AbortController().signal).then(() => false, () => true);
    expect(await reject(2) && await reject(0, "never-issued"));
    row(2);
    expect(!ui("selected-panel").hidden && ui("selected-open").hidden);
    stage = "double click reverted";
    const empty = await compare(path, "accumulated");
    expect(empty.textContent?.includes("No changes") && empty.textContent.includes(head) &&
      !empty.querySelector("pre"));
    click("selected-close");
    expect(await reject(0));

    stage = "contiguous visible patch";
    row(1);
    row(2, true);
    await show();
    expect(ui("selected-list").dataset.mode === "table");
    const net = await compare(path, "accumulated");
    checkPatchReader(net.querySelector("pre")!);
    expect(net.textContent?.includes("+High tide") && net.textContent.includes("-North end"));
    click("selected-diff-back");
    const text = await compare("trails/길 안내.txt", "accumulated");
    expect(text.textContent?.includes("<script>Use the detour</script>"));
    click("selected-close");

    stage = "skip unrelated commit";
    row(2);
    row(4, true);
    await show();
    expect(paths().length === 1 && !ui("selected-list").textContent?.includes("other.txt"));
    const edges = await compare(path, "separate");
    for (const pre of edges.querySelectorAll("pre")) checkPatchReader(pre);
    const compared = [...edges.querySelectorAll("div code")].map(code => code.textContent);
    expect(edges.querySelectorAll("pre").length === 2 && compared.length === 2 &&
      compared[0] === app.row(2)?.sha && compared[1] === app.row(4)?.sha);
    expect(edges.textContent?.includes("+North gate") && edges.textContent.includes("+North end"));
    click("selected-close");

    stage = "rename endpoint";
    row(4);
    row(5, true);
    await show();
    expect(paths().length === 3);
    click("selected-list-mode");
    const guides = paths().filter(entry => entry.querySelector("bdi")?.textContent === "Guide.txt");
    expect(guides.length === 2 && guides[0].title !== guides[1].title &&
      guides[0].textContent !== guides[1].textContent);
    const rename = await compare("Guide.txt", "separate");
    expect(rename.textContent?.includes("rename to trails/Guide.txt"));
    click("selected-close");

    stage = "preserve live file view on pagination";
    await app.following!.settled();
    const activePath = ui("follow-paths").querySelector<HTMLButtonElement>("button[data-follow-row]")!;
    activePath.click();
    activePath.dispatchEvent(new MouseEvent("dblclick", {bubbles:true}));
    await app.following!.settled();
    const livePatch = ui("follow-diff").firstElementChild;
    const reads = window.sg.followRequests();
    expect(livePatch && !ui("follow-diff").hidden);
    stage = "two granted pages";
    app.scroll.scrollTop = app.scroll.scrollHeight - app.scroll.clientHeight - 7;
    app.scroll.dispatchEvent(new Event("scroll"));
    await app.settled();
    await app.following!.settled();
    expect(app.history.rows.length >= 200 && ui("follow-diff").firstElementChild === livePatch &&
      !ui("follow-diff").hidden && window.sg.followRequests() === reads);
    row(100, true);
    await show();
    expect(paths().length === 3 && app.evidence().selected.length === 3);
    const late = files["ticket"];
    const tab = ui("repos").querySelector<HTMLButtonElement>('button[data-repo="1"]')!;
    tab.click();
    await app.settled();
    expect(ui("selected-panel").hidden && await reject(0, late));
    return {ok:true, space, following, selectedFiles:{head, revert:true, contiguous:true, skipped:true, rename:true,
      modes:3, literal:true, crossPage:true, retainedDiff:true, cancelled:true, denied:4, switched:true}};
  }

  const result = await exercise().catch(error => ({
    ok: false, reason: error instanceof PatchReaderCheck ? error.message : stage,
  }));
  await window.sg.report(JSON.stringify(result));
}
