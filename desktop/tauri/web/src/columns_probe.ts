// Hidden release checks observe rendered metadata only. The check role
// cannot enter the trusted clipboard event path, even on confirmation.
function checkContextPreview(app: LogApp) {
  const h = app.history;
  const before = JSON.stringify(app.evidence());
  const workspace = app.workspace;
  const target = workspace?.target;
  const revision = h.revision;
  const selected = h.rows.filter(row => h.selected.has(row.sha));
  const dialog = ui<HTMLDialogElement>("context-preview");
  const subjects = ui<HTMLInputElement>("context-subjects");
  const text = ui("context-text");
  const copy = ui<HTMLButtonElement>("context-copy");
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error("Context preview");
  }
  function open() {
    ui("log-copy").click();
    const action = document.querySelector<HTMLButtonElement>('#log-copy-actions [data-copy="context"]');
    expect(action && !action.disabled);
    action.click();
    expect(dialog.open && !subjects.checked && !copy.disabled &&
      document.activeElement === ui("context-cancel") && !text.childElementCount);
  }
  expect(app.info.check && h.repo && selected.length && !h.shallow);
  open();
  const entry = workspace?.entries.find(item => item.id === h.repo?.id);
  const info = entry ? "Repository family #" + entry.family + " · Checkout #" + entry.id +
    (entry.main ? " (main)" : " (linked)") + " · profile-local"
    : "Repository family unavailable · Checkout #" + h.repo.id + " · window-local";
  const lines = ["Super Git · " + selected.length +
    (selected.length === 1 ? " selected commit" : " selected commits") + " · log order", info];
  for (const row of selected) {
    lines.push("", "Commit " + row.sha, "Parents " + (row.parents.join(" ") || "(none listed)"));
  }
  const original = text.textContent;
  expect(original === lines.join("\n"));
  const ids = original.split("\n").filter(line => line.startsWith("Commit ")).map(line => line.slice(7));
  subjects.click();
  expect(subjects.checked && !text.childElementCount &&
    selected.every(row => text.textContent?.includes("Subject " + JSON.stringify(row.subject))));
  copy.click();
  expect(dialog.open && !ui("log-copy-status").textContent);
  ui("context-cancel").click();
  expect(!dialog.open && !text.textContent && document.activeElement === app.grid);
  open();
  expect(text.textContent === original);
  dialog.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
  expect(!dialog.open && !text.textContent && document.activeElement === app.grid);
  expect(before === JSON.stringify(app.evidence()) && app.workspace === workspace &&
    app.workspace?.target === target && revision === h.revision);
  return ids;
}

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
    if (app.info.selected_files || app.info.manager_branches) expect(!actions.querySelector('[data-copy="context"]'));
    actions.close();
    if (!app.info.selected_files && !app.info.manager_branches) checkContextPreview(app);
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
