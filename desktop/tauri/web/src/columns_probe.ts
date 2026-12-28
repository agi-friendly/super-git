// Hidden ManagerPractice only. Verify WebView controls and the native profile
// acknowledgement. Copy formats go to strings, never to the system clipboard.
async function checkColumns(app: LogApp): Promise<void> {
  let stage = "column source";
  const log = app.history;
  const options = ui<HTMLDialogElement>("log-column-options");
  const actions = ui<HTMLDialogElement>("log-copy-actions");

  function expect(ok: unknown): asserts ok {
    if (!ok) throw new Error(stage);
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const target = document.querySelector<T>(selector);
    expect(target && !target.matches(":disabled") && !target.closest("[hidden],[inert]"));
    return target;
  }

  async function click(selector: string) {
    control(selector).click();
    await app.settled();
    expect(!app.evidence().error && ui("failure").hidden);
  }

  function savedLayout() {
    const layout = app.workspace?.columns;
    expect(layout && layout.version === 1);
    return logLayout(layout);
  }

  function displayed(selector: string) {
    return Array.from(document.querySelectorAll<HTMLElement>(selector + " [data-column]"),
      item => item.dataset.column!);
  }

  async function reset() {
    if (actions.open) actions.close();
    if (!options.open) await click("#log-columns");
    await click("#log-column-reset");
    options.close();
  }

  expect(app.info.check && app.info.practice && !app.info.secondary && app.workspace);
  expect(app.columns instanceof LogColumns && !app.manager?.visible && !options.open && !actions.open);
  const saved = app.evidence();
  const target = app.workspace.target;
  const tabs = JSON.stringify([app.workspace.tabs, app.workspace.spaces]);
  expect(log.repo?.name === "Map 1k" && saved.scope === "HEAD" && saved.selected.length === 1);
  expect(log.offset + log.active === 995 && app.workspace.columns === null);
  const normal = visibleLogFields(logLayout());
  expect(equalIds(displayed(".log-headings"), normal));
  try {
    stage = "column visibility";
    await click("#log-columns");
    expect(options.open);
    await click('[data-field="Date"]');
    expect(!savedLayout().visible.includes("Date") && !document.querySelector('#row-995 [data-column="Date"]'));
    for (const field of ["Committer", "AuthorTime", "CommitTime", "Source", "FullSha"]) {
      await click('[data-field="' + field + '"]');
      expect(savedLayout().visible.includes(field as LogColumnId));
    }

    stage = "column order and width";
    await click('#log-column-options button[aria-label="Move Author up"]');
    const width = control<HTMLInputElement>('#log-column-options input[aria-label="Subject width in pixels"]');
    width.value = "275";
    width.dispatchEvent(new Event("change", { bubbles: true }));
    await app.settled();
    options.close();
    const layout = savedLayout();
    const expected = ["Graph","Author","Subject","Commit","Committer","AuthorTime","CommitTime","Source","FullSha"];
    expect(layout.widths.Subject === 275 && equalIds(visibleLogFields(layout), expected));
    expect(equalIds(displayed(".log-headings"), expected) && equalIds(displayed("#row-995"), expected));

    stage = "column copy selection";
    control("#row-994").dispatchEvent(new MouseEvent("click", {ctrlKey: true, bubbles: true}));
    await app.settled();
    control("#row-995").dispatchEvent(new MouseEvent("contextmenu", {bubbles: true, cancelable: true}));
    expect(actions.open && control('#log-copy-actions [data-copy="rows"]').textContent === "Copy 2 Rows");
    expect(!actions.querySelector('[data-copy="details"],[data-copy="message"]'));
    actions.close();
    const selection = logSelection(log);
    const rowA = app.row(994);
    const rowB = app.row(995);
    expect(selection && rowA && rowB && selection.rows[0] === rowA && selection.rows[1] === rowB);
    const host = {
      workspace: () => app.workspace,
      refs: (sha: string) => log.refs.filter(ref => ref.tip === sha),
    };
    const rendered = [994, 995].map(index =>
      expected.slice(1).map(field => control('#row-' + index + ' [data-column="' + field + '"]').textContent)
        .join("\t")).join("\n");
    expect(logCopyText("rows", selection, layout, host) === rendered);
    expect(logCopyText("sha", selection, layout, host) === [rowA.sha, rowB.sha].join("\n"));
    expect(logCopyText("subject", selection, layout, host) === [rowA.subject, rowB.subject].join("\n"));
    const entry = app.workspace.entries.find(item => item.id === saved.repo);
    expect(entry?.available && entry.path && !rendered.includes(entry.path));
    expect(logCopyText("paths", selection, layout, host) ===
      [entry.path + "\t" + rowA.sha, entry.path + "\t" + rowB.sha].join("\n"));
    await click("#row-995");
    stage = "column reset";
  } finally {
    await reset();
  }
  expect(app.workspace.columns === null && equalIds(displayed(".log-headings"), normal));
  expect(equalIds(displayed("#row-995"), normal));
  const current = app.evidence();
  expect(current.scope === saved.scope && current.snapshot === saved.snapshot && current.repo === saved.repo);
  expect(current.active === saved.active && equalIds(current.selected, saved.selected));
  expect(current.first === saved.first && Math.abs(current.pixel - saved.pixel) * devicePixelRatio <= 1);
  expect(app.workspace.viewing === saved.repo && app.workspace.target === target &&
    JSON.stringify([app.workspace.tabs, app.workspace.spaces]) === tabs);
}
