class PatchReaderCheck extends Error {}

// Exercise the same displayed patch in the hidden webview. No command,
// clipboard access or new worker request is needed for hunk navigation.
function checkPatchReader(pre: HTMLElement, held = false, split = false) {
  function expect(ok: unknown, part: string): asserts ok {
    if (!ok) throw new PatchReaderCheck("Patch reader · " + part);
  }
  const reader = pre.parentElement;
  expect(reader?.dataset.mode === "unified", "unified mode");
  expect(pre.clientHeight > 0, "visible unified view");
  const focus = document.activeElement;
  const raw = pre.textContent;
  const add = pre.querySelector<HTMLElement>('[data-kind="add"]');
  const del = pre.querySelector<HTMLElement>('[data-kind="remove"]');
  expect(raw && (add || del) && !pre.querySelector("script"), "literal changes");
  if (add) expect(Number(add.dataset.new) > 0 && !add.dataset.old && add.textContent?.startsWith("+"), "new side");
  if (del) expect(Number(del.dataset.old) > 0 && !del.dataset.new && del.textContent?.startsWith("-"), "old side");
  const hunks = pre.querySelectorAll<HTMLElement>('[data-kind="hunk"]');
  expect(hunks.length && getComputedStyle(hunks[0]).display === "block", "hunk rows");
  if (held) {
    expect(!reader.querySelector("button") && pre.tabIndex < 0 && document.activeElement === focus, "held");
    return;
  }
  const toggle = reader.querySelector<HTMLButtonElement>(".patch-toggle");
  const move = reader.querySelectorAll<HTMLButtonElement>(".patch-navigation button");
  expect(toggle && move.length === 2 && move[0].disabled && !move[1].disabled, "local controls");
  move[1].click();
  expect(hunks[0].getAttribute("aria-current") === "true", "first hunk");
  if (hunks.length > 1) {
    const key = (isComposing: boolean) => pre.dispatchEvent(new KeyboardEvent("keydown",
      {key: "ArrowDown", altKey: true, isComposing, bubbles: true, cancelable: true}));
    expect(key(true) && !hunks[1].hasAttribute("aria-current"), "composition");
    expect(!key(false) && hunks[1].getAttribute("aria-current") === "true", "next hunk");
    move[0].click();
    expect(hunks[0].getAttribute("aria-current") === "true", "previous hunk");
  }
  toggle.click();
  expect(reader.getAttribute("data-mode") === "raw" && pre.textContent === raw &&
    getComputedStyle(hunks[0]).display === "inline", "raw text");
  toggle.click();
  expect(reader.dataset.mode === "unified" && pre.textContent === raw && document.activeElement === focus,
    "original text and focus");
  if (split) checkSplitPatch(pre);
  else expect(!reader.querySelector(".patch-split, .split-scroll"), "existing role");
}

function checkSplitPatch(pre: HTMLElement) {
  function expect(ok: unknown, part: string): asserts ok {
    if (!ok) throw new PatchReaderCheck("Split reader · " + part);
  }
  const reader = pre.parentElement!;
  const raw = pre.textContent;
  const focus = document.activeElement;
  const unified = reader.querySelector<HTMLButtonElement>(".patch-unified")!;
  const split = reader.querySelector<HTMLButtonElement>(".patch-split")!;
  const toggle = reader.querySelector<HTMLButtonElement>(".patch-toggle")!;
  const lines = [...pre.querySelectorAll<HTMLElement>(".patch-line")];
  const mode = () => reader.dataset.mode;
  const oldTop = pre.scrollTop;
  expect(raw && mode() === "unified" && unified && split && toggle &&
    !reader.querySelector(".split-scroll"), "lazy controls");
  split.click();
  const pane = reader.querySelector<HTMLElement>(".split-scroll")!;
  expect(mode() === "split" && pre.hidden && pane?.clientHeight && !pane.querySelector("script") &&
    pane.scrollWidth <= pane.clientWidth + 1 && split.getAttribute("aria-pressed") === "true", "visible");
  // Every numbered source line is present exactly once on its own side.
  // Compare with the original DOM, independently of the pairing algorithm.
  for (const side of ["before", "after"]) {
    const field = side === "before" ? "old" : "new";
    const cells = [...pane.querySelectorAll<HTMLElement>('.split-cell[data-side="' + side + '"]')];
    const visible = cells.filter(cell => cell.dataset.kind !== "gap");
    const wanted = lines.filter((line, i) => {
      const source = line.dataset.kind === "note" ? lines[i - 1] : line;
      return source.dataset.kind !== "hunk" && !!source.dataset[field];
    });
    expect(visible.length === wanted.length && cells.every(cell => cell.dataset.kind !== "gap" ||
      (!cell.textContent && !cell.dataset.line)), side + " rows");
    for (const [i, cell] of visible.entries()) {
      const line = wanted[i];
      const text = line.textContent!.replace(/\r?\n$/, "");
      expect(cell.dataset.index === line.dataset.index && cell.dataset.line === line.dataset[field] &&
        cell.dataset.kind === line.dataset.kind && cell.dataset.crlf === line.dataset.crlf &&
        cell.textContent === (line.dataset.kind === "note" ? text : text.slice(1)), side + " exact");
    }
  }
  const hunks = pane.querySelectorAll<HTMLElement>('[data-kind="hunk"]');
  expect(hunks.length === pre.querySelectorAll('[data-kind="hunk"]').length, "headers");
  // Round trips must not change a viewport despite a different row count.
  unified.click();
  expect(mode() === "unified" && Math.abs(oldTop - pre.scrollTop) <= 1 && !pre.hidden, "viewport");
  split.click();
  expect(pane === reader.querySelector(".split-scroll"), "reuse");
  const key = (key: string, isComposing = false) => pane.dispatchEvent(new KeyboardEvent("keydown",
    {key, altKey:true, isComposing, bubbles:true, cancelable:true}));
  const active = () => pane.querySelector('[aria-current="true"]');
  const before = active();
  expect(key("ArrowDown", true) && active() === before, "IME");
  if (!before) key("ArrowDown");
  expect(active() === hunks[0], "first hunk");
  if (hunks.length > 1) {
    expect(!key("ArrowDown") && active() === hunks[1], "next hunk");
    expect(!key("ArrowUp") && active() === hunks[0], "previous hunk");
  }
  toggle.click();
  expect(mode() === "raw" && pre.textContent === raw && !pre.hidden && pane.hidden, "raw from split");
  toggle.click();
  expect(mode() === "split" && active() === hunks[0], "hunk retained");
  unified.click();
  expect(!pre.hidden && pane.hidden && pre.textContent === raw && document.activeElement === focus, "restore");
}

// The standard Manager example has an earlier two-line version beneath
// the current one-line edit. Reveal it without replacing the native index.
async function checkHistoryFilter(app: LogApp) {
  const before = app.evidence();
  const target = app.workspace?.target;
  const dialog = ui<HTMLDialogElement>("revision-view");
  const expect = (ok: unknown, step: string) => {
    if (!ok) throw Error("Statistics selection history · " + step);
  };
  async function click(button: HTMLButtonElement) {
    expect(button && !button.disabled && !button.closest("[inert],[hidden]"), "enabled");
    button.click();
    await app.revision.settled();
    expect(!ui("revision-alert").textContent, "verified read");
  }
  async function open(name: string) {
    const item = Array.from(ui("revision-list").querySelectorAll<HTMLButtonElement>("button"))
      .find(row => row.querySelector("bdi")?.textContent === name);
    await click(item!);
    await click(ui("revision-preview"));
  }
  try {
    await click(ui("revision-files"));
    await open("docs");
    await open("guide.txt");
    expect(ui("file-lines").textContent === "green\n", "current text");
    await click(ui("selection-edits"));
    const rows = Array.from(ui("revision-edges").querySelectorAll<HTMLButtonElement>("button"));
    expect(rows.length === 2 && !rows[0].hidden && rows[1].hidden, "range filter");
    const ticket = app.revision["ticket"];
    rows[1].click();
    expect(ticket === app.revision["ticket"] && !ui("revision-area").inert, "hidden comparison");
    const all = ui<HTMLInputElement>("selection-all");
    all.click();
    expect(!rows[1].hidden && rows[1].dataset.revisionEdge === "1" &&
      ticket === app.revision["ticket"], "original edge");
    await click(rows[1]);
    const patch = ui("revision-diff").textContent;
    expect(patch?.includes("+red") && patch.includes("+blue"), "older patch");
    checkPatchReader(ui("revision-diff"), false, supportsActionPalette(app.info) && !app.info.secondary);
    all.click();
    expect(rows[1].hidden && !ui("revision-diff").textContent?.includes("+red") &&
      !ui("revision-comparison").querySelector(".patch-tools"), "no stale patch");
    await click(ui("selection-back"));
    expect(ui("file-lines").textContent === "green\n" &&
      dialog.querySelector('[data-file-line="1"]')?.getAttribute("aria-pressed") === "true", "return");
  } finally {
    if (dialog.open) app.revision.close();
  }
  expect(app.workspace?.target === target && JSON.stringify(app.evidence()) === JSON.stringify(before),
    "work target and log");
}

async function checkBlameRoundTrip(app: LogApp, root: string, click: (selector: string) => Promise<void>) {
  const dialog = ui<HTMLDialogElement>("revision-view");
  const before = app.evidence();
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error("revision blame round trip");
  }
  const link = dialog.querySelector<HTMLButtonElement>('button[data-origin-line="1"]');
  expect(link && link.title.includes(root));
  await click('button[data-origin-line="1"]');
  expect(dialog.querySelectorAll("[data-origin-match]").length === 1 &&
    !dialog.querySelector("[data-revision-edge][aria-pressed=true]"));
  const edge = dialog.querySelector<HTMLButtonElement>("[data-origin-match]")!;
  expect(edge.title === "Empty tree → " + root);
  await click("[data-origin-match]");
  expect(ui("revision-diff").textContent?.includes("+journey"));
  checkPatchReader(ui("revision-diff"), false, supportsActionPalette(app.info) && !app.info.secondary);
  await click("#revision-back-blame");
  const restored = dialog.querySelector<HTMLButtonElement>('button[data-origin-line="1"]');
  expect(restored && restored !== link && document.activeElement === restored && restored.title.includes(root));
  const current = app.revision["ticket"];
  link.click();
  edge.click();
  expect(app.revision["ticket"] === current && !ui("revision-area").inert);
  expect(JSON.stringify(app.evidence()) === JSON.stringify(before));
}

// Exercise the normal Files action on the actual Practice root commit.
async function checkInvestigation(app: LogApp, root: string) {
  const dialog = ui<HTMLDialogElement>("revision-view");
  const before = app.evidence();
  const revision = app.history.revision;
  const workspace = app.workspace;
  const click = async (id: string) => {
    const button = dialog.querySelector<HTMLButtonElement>(id);
    if (!button || button.disabled || button.closest("[inert],[hidden]")) throw Error(id);
    button.click();
    await app.revision.settled();
    if (ui("revision-alert").textContent) throw Error(id);
  };
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error("Committed investigation");
  }
  try {
    if (app.info.selected_files) ui("revision-files").click();
    else checkActionPalette(app, "files");
    await app.revision.settled();
    expect(dialog.open && ui("revision-source").textContent?.endsWith(root));
    await click('[data-revision-entry="0"]');
    await click("#revision-preview");
    expect(ui("file-lines").textContent === "journey\n");
    await click('button[data-file-line="1"]');
    expect(ui<HTMLInputElement>("blame-first").value === "1" &&
      dialog.querySelector('[data-file-line="1"]')?.getAttribute("aria-pressed") === "true");
    await click("#blame-range");
    await checkBlameRoundTrip(app, root, click);
    await click("#revision-preview");
    await click("#selection-edits");
    expect(ui("selection-summary").textContent === "Last edits · Line 1 · 1 commit · 1 comparison");
    const match = dialog.querySelector<HTMLButtonElement>("button[data-origin-match]");
    expect(match && match.title === "Empty tree → " + root && match.dataset.revisionEdge === "0" &&
      !match.hidden && !dialog.querySelector('[data-revision-edge][aria-pressed="true"]'));
    await click("[data-origin-match]");
    expect(ui("revision-diff").textContent?.includes("+journey"));
    await click("#selection-back");
    expect(document.activeElement === dialog.querySelector('[data-file-line="1"]'));
    const ticket = app.revision["ticket"];
    match.click();
    expect(!ui("revision-area").inert && ticket === app.revision["ticket"]);
    await click("#trace-range");
    await click("#selection-compare");
    expect(ui("selection-summary").textContent === "Trace · Line 1 · 1 commit · 1 comparison" &&
      ui("selection-scope").textContent?.includes("root commit"));
    await click("#selection-back");
    expect(ui("file-lines").textContent === "journey\n" &&
      dialog.querySelector('[data-file-line="1"]')?.getAttribute("aria-pressed") === "true");
  } finally {
    if (dialog.open) app.revision.close();
  }
  const after = app.evidence();
  expect(app.history.revision === revision && app.workspace === workspace && before.repo === after.repo &&
    before.scope === after.scope && before.snapshot === after.snapshot && before.active === after.active &&
    equalIds(before.selected, after.selected) && before.first === after.first &&
    Math.abs(before.pixel - after.pixel) * devicePixelRatio <= 1);
}

interface CheckedFileContext {
  commit: string;
  base: string | null;
  files: {status: string; path: string}[];
}

// Hidden synthetic examples only. Never send arbitrary paths or preview
// text in the report. The Python oracle independently reads these fixtures.
function checkFileContext(app: LogApp, paths: string[], results: CheckedFileContext[]) {
  function expect(ok: unknown, step: string): asserts ok {
    if (!ok) throw Error("revision context " + step);
  }
  const review = ui<HTMLButtonElement>("file-context-review");
  if (app.info.selected_files || app.info.manager_branches) {
    expect(!review, "separate role");
    return;
  }
  const panel = app.revision;
  const ticket = panel["ticket"];
  const commit = panel["commit"];
  const before = JSON.stringify(app.evidence());
  const workspace = app.workspace;
  const target = workspace?.target;
  expect(app.info.check && app.info.practice && commit && ticket &&
    app.history.selected.size === 1 && app.evidence().active === commit.sha, "single source");
  const entry = workspace?.entries.find(item => item.id === workspace.viewing);
  expect((!workspace || entry?.available) && review?.disabled, "no implicit file");
  const dialog = ui<HTMLDialogElement>("context-preview");
  const text = ui("context-text");
  const label = ui<HTMLInputElement>("context-label");
  const subjects = ui<HTMLInputElement>("context-subjects");
  const copy = ui<HTMLButtonElement>("context-copy");
  const wanted = commit.files.filter(file => paths.includes(file.path));
  expect(wanted.length === paths.length, "fixture names");
  const index = (path: string) => commit.files.findIndex(item => item.path === path);
  const rightClick = () => {
    const row = document.querySelector<HTMLButtonElement>('[data-revision-entry="' + index(paths[0]) + '"]');
    expect(row, "context row");
    row.dispatchEvent(new MouseEvent("contextmenu", {bubbles:true, cancelable:true}));
  };
  if (paths.length === 1) rightClick();
  else {
    // Deliberately choose the two same-name entries in reverse order.
    for (const path of [...paths].reverse()) {
      const box = document.querySelector<HTMLInputElement>('[data-context-index="' + index(path) + '"]');
      expect(box && !box.checked && !box.disabled, "checkbox");
      box.click();
    }
    review.click();
  }
  const base = commit.parents[0] ?? null;
  const original = text.textContent;
  expect(dialog.open && !subjects.checked && !label.checked && !copy.disabled &&
    original && !text.childElementCount && document.activeElement === ui("context-cancel"), "preview");
  const lines = original.split("\n");
  const files = lines.filter(s => /^[AMDT] /.test(s)).map(line => ({
    status: line[0], path: JSON.parse(line.slice(2)) as string,
  }));
  expect(lines.includes("Commit " + commit.sha) && lines.includes("Base " + (base ?? "empty tree")) &&
    !lines.some(s => /^Subject |^Repository label /.test(s)) && files.length === paths.length &&
    files.every((file, i) => file.path === wanted[i].path && file.status === wanted[i].status), "exact scope");
  results.push({commit:commit.sha, base, files});
  const name = entry?.alias || entry?.name || app.history.repo?.name;
  label.click();
  expect(text.textContent?.includes("Repository label " + JSON.stringify(name)) &&
    !text.textContent?.includes("\nSubject "), "label only");
  subjects.click();
  expect(text.textContent?.includes("Subject " + JSON.stringify(commit.subject)), "opt-in subject");
  copy.click();
  expect(dialog.open && !text.childElementCount, "check mode cannot deliver");
  ui("context-cancel").click();
  expect(!dialog.open && !text.textContent && ui<HTMLDialogElement>("revision-view").open, "return to Details");
  rightClick();
  expect(dialog.open && !label.checked && !subjects.checked && text.textContent === original, "review reset");
  dialog.dispatchEvent(new CompositionEvent("compositionstart", {bubbles:true}));
  expect(!dialog.open && !text.textContent && panel["ticket"] === ticket, "IME invalidation");
  ui("file-context-clear").click();
  expect(review.disabled && JSON.stringify(app.evidence()) === before &&
    app.workspace === workspace && app.workspace?.target === target, "unchanged log");
}

// Hidden ManagerPractice only. Use the same controls, page tickets and
// worker as a normal viewer. Never send paths, revisions or marker tokens.
async function checkRevision(app: LogApp, restart: boolean, contexts: CheckedFileContext[]): Promise<void> {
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

  function attribution(scope: string, selection: string, oldest: string) {
    source(scope, selection);
    // The staged and working copies differ. Only the root commit introduced
    // the one line still present in both committed snapshots.
    const rows = ui("revision-attribution").querySelectorAll("table tr");
    expect(rows.length === 2);
    const cells = rows[1].querySelectorAll("td");
    expect(cells.length === 5 && cells[0].textContent === "1");
    expect(cells[1].title === oldest && cells[1].textContent === oldest.slice(0, 12));
    expect(cells[2].textContent === "Author 1" && cells[3].textContent === "map.txt:1");
    expect(cells[4].querySelector("code")?.textContent === "journey");
  }

  async function rejectBlame(request: RevisionRequest) {
    // Use the next valid generation so stale-generation rejection cannot
    // conceal a missing ticket or field check. The next real click must work.
    const generation = app.revision["generation"] + 1;
    const denied = await window.sg.revision(generation, request).then(() => false, () => true);
    expect(denied);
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

    managerStage("revision-cancel");
    stage = "revision cancel";
    button("#revision-files").click();
    expect(dialog.open);
    button("#revision-close").click();
    await app.revision.settled();
    expect(!dialog.open && !ui("revision-alert").textContent);

    managerStage("root-files");
    stage = "revision root comparison";
    app.scroll.scrollTop = app.scroll.scrollHeight;
    app.scroll.dispatchEvent(new Event("scroll"));
    await click("#row-999");
    const oldest = app.evidence().active;
    expect(oldest && !app.row(999)?.parents.length);
    await click("#revision-files");
    source("HEAD", oldest);
    managerStage("root-trace");
    stage = "revision root line trace";
    await click('button[data-revision-entry="0"]');
    await click("#revision-preview");
    const number = button('[data-file-line="1"]');
    number.click();
    expect(ui("file-lines").textContent === "journey\n" && number.getAttribute("aria-pressed") === "true");
    const rootBlob = app.revision["ticket"];
    const trace = { kind: "trace", ticket: rootBlob, range: { first: 1, last: 1 } } as const;
    const injected = { ...trace, token: "forged" };
    await rejectBlame(injected);
    await rejectBlame({ ...trace, range: { first: 1, last: 2 } });
    await click("#trace-range");
    source("HEAD", oldest);
    const changes = ui("trace-results").querySelectorAll("tr");
    const root = changes[1].querySelectorAll("td");
    expect(changes.length === 2 && root[0].title === oldest && root[1].textContent === "Root" &&
      root[2].textContent === app.row(999)?.subject && ui("trace-boundary").textContent?.includes("root commit"));
    expect(!dialog.querySelector("a") && app.revision["ticket"] !== rootBlob);
    await rejectBlame(trace);
    managerStage("root-blame");
    await click("#blame-all");
    attribution("HEAD", oldest, oldest);
    // On restart the existing draft check below must still find the exact
    // saved message after investigating a commit other than the draft HEAD.
    if (restart) {
      stage = "revision saved work and line history";
      await checkBlameRoundTrip(app, oldest, click);
      attribution("HEAD", oldest, oldest);
      await click("#selection-compare");
      expect(ui("selection-summary").textContent?.startsWith("Last edits · Line 1") &&
        dialog.querySelectorAll("[data-origin-match]").length === 1);
      await click("#selection-back");
      expect(ui("file-lines").textContent === "journey\n");
      expect(app.workspace.target === target && app.workspace.viewing === saved.repo &&
        layout === JSON.stringify([app.workspace.tabs, app.workspace.spaces]));
    }
    managerStage("root-history");
    stage = "revision root comparison";
    await click("#revision-close");
    await click("#revision-files");
    source("HEAD", oldest);
    await click("#revision-history");
    await click('button[data-revision-edge="0"]');
    const patch = ui("revision-diff").textContent ?? "";
    expect(patch.includes("Empty tree → " + oldest) && patch.includes("+journey"));
    await click("#revision-close");
    expect(app.evidence().active === oldest);

    managerStage("root-details");
    stage = "revision changed files";
    await click("#revision-details");
    source("HEAD", oldest);
    expect(ui("revision-patch").textContent?.includes("+journey"));
    checkPatchReader(ui("revision-patch"), false, supportsActionPalette(app.info) && !app.info.secondary);
    checkFileContext(app, ["map.txt"], contexts);
    if (app.info.patch_export) {
      managerStage("patch-preview");
      stage = "revision export native preview";
      await click("#revision-export");
      await click("#patch-raw");
      expect(!ui("patch-error").textContent && ui("patch-text").textContent?.includes("+journey"));
      expect(ui("patch-status").textContent?.includes("empty tree"));
      await click("#patch-save");
      // A programmatic click has no trusted gesture. The button stays live
      // and no file is created. The check-mode host also denies any picker.
      expect(button("#patch-save") && ui("patch-status").textContent?.includes("SHA-256"));
      await click("#patch-email");
      expect(!ui("patch-error").textContent && ui("patch-text").textContent?.startsWith("From " + oldest));
      const current = app.revision["patch"]!["ready"]!;
      expect(current.ticket && current.format === "email");
      const save = {kind: "save", ticket: current.ticket} as const;
      expect((await window.sg.patch(save)).kind === "cancelled");
      expect(await window.sg.patch(save).then(() => false, () => true));
      await click("#patch-back");
      expect(!document.getElementById("patch-view") && app.evidence().active === oldest);
      stage = "revision changed files";
    } else {
      expect(!document.getElementById("revision-export"));
    }
    const filter = ui<HTMLInputElement>("revision-filter");
    const oldReview = ui<HTMLButtonElement>("file-context-review");
    if (oldReview) {
      button('[data-context-index="0"]').click();
      expect(!oldReview.disabled);
    }
    filter.value = "guide.md";
    filter.dispatchEvent(new Event("input"));
    expect(!dialog.querySelector("[data-revision-entry]"));
    if (oldReview) {
      oldReview.click();
      expect(!ui<HTMLDialogElement>("context-preview").open &&
        ui<HTMLButtonElement>("file-context-review").disabled);
    }
    filter.value = "MAP";
    filter.dispatchEvent(new Event("input"));
    expect(button('[data-revision-entry="0"]').textContent?.includes("map.txt"));
    await click("#revision-close");

    managerStage("revision-remote");
    stage = "revision scope and selection";
    const remote = "refs/remotes/origin/main";
    await scope(remote);
    const head = log.head;
    const tip = app.evidence().active;
    expect(tip && head && tip !== head);
    button("#row-1").dispatchEvent(new MouseEvent("click", { ctrlKey: true, bubbles: true }));
    expect(log.selected.size === 2 && ui<HTMLButtonElement>("revision-files").disabled &&
      ui<HTMLButtonElement>("revision-details").disabled);
    if (app.selectedFiles) {
      stage = "selected files preserve workspace";
      button("#selected-open").click();
      await app.selectedFiles.pending;
      expect(!ui("selected-panel").hidden && log.selected.size === 2 &&
        app.workspace.target === target && JSON.stringify([app.workspace.tabs, app.workspace.spaces]) === layout);
      button("#selected-close").click();
    }
    managerStage("remote-details");
    await click("#row-0");
    await click("#revision-details");
    source(remote, tip);
    expect(ui("revision-message").textContent?.includes("Remote preview"));
    expect(!ui("file-context-review") && !dialog.querySelector("[data-context-index]"));
    await click("#revision-close");

    managerStage("remote-files");
    stage = "revision committed bytes";
    await click("#revision-files");
    source(remote, tip);
    expect(dialog.querySelectorAll("[data-revision-entry]").length === 1);
    expect(!dialog.querySelector("#revision-blame"));
    await rejectBlame({ kind: "blame", ticket: app.revision["ticket"], range: null });
    await click('button[data-revision-entry="0"]');
    await click("#revision-preview");
    expect(ui("revision-body").querySelector("pre")?.textContent === "journey\n");

    managerStage("blame-refusal");
    stage = "revision blame ticket and field refusal";
    const blob = app.revision["ticket"];
    expect(blob);
    const request = { kind: "blame", ticket: blob, range: null } as const;
    await rejectBlame({ ...request, ticket: "forged" });
    const extra = { ...request, token: "forged" };
    await rejectBlame(extra);
    await rejectBlame({ ...request, range: { first: 1, last: 2 } });

    managerStage("blame-remote");
    stage = "revision blame selected commit";
    await click("#revision-blame");
    attribution(remote, tip, oldest);
    const all = app.revision["ticket"];
    expect(all && all !== blob);
    await rejectBlame(request);

    stage = "revision blame invalid range";
    ui<HTMLInputElement>("blame-last").value = "2";
    await click("#blame-range");
    expect(ui("blame-error").textContent && app.revision["ticket"] === all);

    managerStage("blame-range");
    stage = "revision blame inclusive range";
    ui<HTMLInputElement>("blame-first").value = "1";
    ui<HTMLInputElement>("blame-last").value = "1";
    await click("#blame-range");
    attribution(remote, tip, oldest);
    const range = app.revision["ticket"];
    expect(range && range !== all);
    await click("#blame-all");
    attribution(remote, tip, oldest);
    expect(app.revision["ticket"] !== range);

    managerStage("trace-limit");
    stage = "revision trace ancestry limit";
    await click("#trace-range");
    source(remote, tip);
    expect(!dialog.querySelector("#selection-compare") &&
      !dialog.querySelector("#trace-results") && !dialog.querySelector("#trace-boundary") &&
      ui("trace-notice").textContent?.includes("200 commits"));
    await click("#blame-all");
    attribution(remote, tip, oldest);

    managerStage("blame-cancel");
    stage = "revision blame close during read";
    button("#blame-range").click();
    expect(ui("revision-area").inert);
    await click("#revision-close");
    expect(!dialog.open && !ui("revision-body").childElementCount && !ui("revision-source").textContent);
    expect(app.evidence().active === tip && log.scope === remote && app.workspace.target === target);

    managerStage("blame-head");
    stage = "revision blame independent HEAD";
    await click("#revision-head");
    source("HEAD", head);
    await click('button[data-revision-entry="0"]');
    await click("#revision-preview");
    await click("#revision-blame");
    attribution("HEAD", head, oldest);
    await click("#revision-preview");
    expect(!dialog.querySelector("#revision-attribution") &&
      ui("revision-body").querySelector("pre")?.textContent === "journey\n");
    managerStage("trace-cancel");
    stage = "revision close during trace";
    button("#trace-range").click();
    expect(ui("revision-area").inert);
    await click("#revision-close");
    expect(!dialog.open && !ui("revision-body").childElementCount &&
      app.evidence().active === tip && log.scope === remote && app.workspace.target === target);

    managerStage("literal-message");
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

    managerStage("revision-return");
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
