// Only the opt-in Manager check has this synthetic family. Exercise the
// visible controls before testing native denials independently of the UI.
async function checkManagerBranches(app: LogApp) {
  let stage = "fixture";
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error("branches " + stage);
  }
  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const element = document.querySelector<T>(selector);
    expect(element && !element.matches(":disabled") && !element.closest("[hidden],[inert]"));
    return element;
  }
  function key(node: HTMLElement, key: string, isComposing = false) {
    node.dispatchEvent(new KeyboardEvent("keydown", { key, code: key, isComposing, bubbles: true, cancelable: true }));
  }
  async function draft() {
    control("#show-draft").click();
    await app.draft?.settled();
    const value = control<HTMLTextAreaElement>("#draft-message").value;
    expect(value && app.history.head && control(".draft-head:not(:empty)").textContent?.includes(app.history.head));
    control("#draft-close").click();
    expect(!app.draft?.isOpen);
    return value;
  }

  const manager = app.manager;
  const panel = manager?.branches;
  const state = app.workspace;
  const map = state?.entries.find(entry => entry.name === "Map 1k");
  const linked = state?.entries.find(entry => entry.branch === "review-1");
  const north = state?.entries.find(entry => entry.main && entry.family === linked?.family);
  const south = state?.entries.find(entry => entry.main && entry.name === north?.name && entry.family !== north?.family);
  const head = app.history.head;
  const before = app.evidence();
  expect(app.info.manager_branches && app.info.practice && app.info.check && !app.info.secondary &&
    manager && !manager.visible && panel && state && state.tabs.length === 6 && state.spaces.length === 2 &&
    north?.path && south?.path && south.path !== north.path && linked?.path && map?.reading &&
    head && state.viewing === map.id && state.target === map.id && !before.error &&
    before.active && before.active === map.reading.sha && before.active === app.row(995)?.sha);
  const layout = JSON.stringify(state);
  const dialog = ui<HTMLDialogElement>("branches-dialog");
  const search = ui<HTMLInputElement>("branches-search");
  const total = app.info.selected_files ? 129 : 128;
  const rows = () => [...dialog.querySelectorAll<HTMLTableRowElement>("#branches-rows > tr[data-row]")];
  const cell = (row: HTMLElement, column: BranchTable.Column) => {
    const td = row.querySelector<HTMLTableCellElement>('td[data-column="' + column + '"]');
    expect(td);
    return td;
  };
  const branch = (row: HTMLElement) => cell(row, "branch").title;
  function find(name: string) {
    const matches = rows().filter(row => branch(row) === name);
    expect(matches.length === 1);
    return matches[0];
  }
  function current(entry: WorkspaceEntry) {
    const active = rows().filter(row => row.dataset.current === "true");
    expect(active.length === 1 && branch(active[0]) === entry.branch && entry.path &&
      cell(active[0], "path").title === entry.path && ui("branches-message").textContent?.includes(entry.path));
    return cell(active[0], "sha").title;
  }
  function filter(value: string) {
    search.value = value;
    search.dispatchEvent(new Event("input", { bubbles: true }));
  }
  function sorted(column: "authoredAt" | "committedAt", descending: boolean) {
    const header = control("#branches-" + column);
    expect(header.getAttribute("aria-sort") === (descending ? "descending" : "ascending"));
    const visible = rows();
    const times = visible.map(row => Date.parse(cell(row, column).title));
    expect(times.length === total && times.every((value, i) => Number.isFinite(value) &&
      (!i || (descending ? times[i - 1] >= value : times[i - 1] <= value))));
    return visible.map(branch).join("\n");
  }
  async function open(entry: WorkspaceEntry) {
    const button = control('button[data-branches="' + entry.id + '"]');
    button.focus();
    button.click();
    await app.settled();
    expect(dialog.open && document.activeElement === search && !search.value &&
      ui("branches-all").getAttribute("aria-pressed") === "true");
    return button;
  }

  try {
    const savedDraft = await draft();
    stage = "open registered family";
    control("#manager-toggle").click();
    await app.settled();
    control('[data-browse="all"]').click();
    expect(app.manager?.visible && document.querySelectorAll("button[data-branches]").length === 6);
    const trigger = await open(north);
    const main = current(north);
    expect(/^[a-f0-9]{40}$/.test(main) && ui("branches-summary").textContent === "Base · refs/heads/main · " + main);
    const reachable = () => rows().filter(row => cell(row, "merged").textContent === "Yes").length;
    expect(reachable() === 3 && cell(find("route/120"), "merged").textContent === "No");

    stage = "author and committer order";
    const committed = sorted("committedAt", true);
    control("#branches-authoredAt button").click();
    expect(sorted("authoredAt", true) !== committed);
    control("#branches-authoredAt button").click();
    sorted("authoredAt", false);
    stage = "linked rows and keyboard";
    control("#branches-worktrees").click();
    expect(rows().length === 3 && ui("branches-count").textContent === "3 of " + total &&
      rows().every(row => cell(row, "sha").title === main) &&
      cell(find("review-1"), "status").dataset.state === "dirty" &&
      cell(find("review-2"), "status").textContent?.includes("Locked"));
    filter("기록 하나".normalize("NFD"));
    expect(rows().length === 1 && branch(rows()[0]) === "review-1");
    key(search, "Escape");
    expect(dialog.open && !search.value && rows().length === 3);
    key(search, "Enter");
    key(control('#branches-rows [aria-selected="true"]'), "End");
    expect(document.activeElement === rows()[2] && rows()[2].getAttribute("aria-selected") === "true");
    key(rows()[2], "ArrowUp");
    expect(document.activeElement === rows()[1]);

    stage = "literal subject, tracking and IME";
    control("#branches-branches").click();
    expect(rows().length === total);
    rows()[0].focus();
    rows()[0].dispatchEvent(new KeyboardEvent("keydown", { key: "f", code: "KeyF", metaKey: true,
      bubbles: true, cancelable: true }));
    expect(document.activeElement === search);
    search.dispatchEvent(new Event("compositionstart"));
    filter("별빛".normalize("NFD"));
    key(search, "Enter", true);
    search.dispatchEvent(new Event("compositionend"));
    key(search, "Enter");
    expect(document.activeElement === search && rows().length === 1 && branch(rows()[0]) === "route/002" &&
      cell(rows()[0], "subject").textContent?.includes("<b>North & South</b>") && !rows()[0].querySelector("b"));
    search.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", code: "Enter" }));
    filter("ORIGIN/MAIN");
    expect(rows().length === 1 && branch(rows()[0]) === "route/120");
    filter("route/120");
    const route = find("route/120");
    const tip = cell(route, "sha").title;
    route.click();
    expect(tip !== main && ui("branches-details").textContent?.includes(tip));
    filter(tip);
    expect(rows().length === 1 && branch(rows()[0]) === "route/120");
    filter("");

    stage = "explicit local base";
    const select = control<HTMLSelectElement>("#branches-base");
    expect(route.dataset.row);
    select.value = route.dataset.row;
    select.dispatchEvent(new Event("change"));
    expect(select.selectedOptions[0].textContent === "route/120" && ui("branches-summary").textContent?.endsWith(main));
    control("#branches-compare").click();
    await panel.settled();
    expect(ui("branches-summary").textContent === "Base · refs/heads/route/120 · " + tip &&
      current(north) === main && reachable() === 123 && cell(find("route/121"), "merged").textContent === "No" &&
      find("route/120").getAttribute("aria-selected") === "true" && app.workspace?.target === map.id);
    search.focus();
    key(search, "Escape");
    expect(!dialog.open && !rows().length && document.activeElement === trigger);

    stage = "cancel pending review";
    trigger.click();
    expect(dialog.open);
    control("#branches-close").click();
    await panel.settled();
    expect(!dialog.open && !rows().length && !ui("branches-summary").textContent && document.activeElement === trigger);

    stage = "same SHA and distinct family";
    await open(linked);
    expect(current(linked) === main && !find("main").dataset.current && rows().length === total);
    control("#branches-close").click();
    await open(south);
    expect(current(south) !== main && rows().length === 2 && find("review-3"));
    control("#branches-close").click();

    // Obtain a fresh ticket for each negative control. A rejection must
    // not accidentally pass because the previous test spent its ticket.
    stage = "native comparison";
    const revision = state.revision;
    const read = (repo: number, choice: Parameters<BranchesRead>[0]["choice"] = null, rev = revision) =>
      window.sg.branches({ repo, revision: rev, choice }, new AbortController().signal);
    const initial = await read(north.id);
    const choice = { ticket: initial.ticket, row: initial.rows.findIndex(row => row.branch === "route/120") };
    expect(initial.repo === north.id && initial.revision === revision && initial.base === "main" &&
      initial.baseSha === main && initial.rows.length === total && initial.rows[initial.current]?.path === north.path &&
      initial.rows[choice.row]?.sha === tip);
    const compared = await read(north.id, choice);
    expect(compared.base === "route/120" && compared.baseSha === tip && compared.ticket !== choice.ticket);
    let denied = 0;
    async function reject(pending: Promise<BranchReport>) {
      const error = await pending.then(() => null, reason => reason);
      expect(error === "This branch review expired. Open Branches again." ||
        error === "The workspace or review changed. Try again.");
      denied++;
    }
    stage = "spent ticket";
    await reject(read(north.id, choice));
    stage = "foreign checkout";
    const foreign = await read(south.id);
    const other = foreign.rows.findIndex(row => row.branch === "review-3");
    expect(other >= 0);
    await reject(read(north.id, { ticket: foreign.ticket, row: other }));
    stage = "stale revision";
    const stale = await read(south.id);
    await reject(read(south.id, { ticket: stale.ticket, row: other }, revision - 1));
    stage = "ungranted row";
    const last = await read(south.id);
    await reject(read(south.id, { ticket: last.ticket, row: last.rows.length }));

    stage = "restore Work and pinned draft";
    control("#manager-toggle").click();
    await app.settled();
    expect(!manager.visible && document.activeElement === app.grid && await draft() === savedDraft);
    const after = app.evidence();
    expect(layout === JSON.stringify(app.workspace) && !after.error && before.repo === after.repo &&
      app.history.head === head && before.scope === after.scope && before.snapshot === after.snapshot &&
      before.active === after.active && equalIds(before.selected, after.selected) &&
      before.first === after.first && Math.abs(before.pixel - after.pixel) * devicePixelRatio <= 1);

    // The external Git oracle checks these synthetic rows. Never forward
    // a checkout path, ticket, draft or unsanitized worker error.
    stage = "oracle sample";
    const sample = ["main", "review-1", "review-2", "route/002", "route/120"].map(branch => {
      const row = initial.rows.find(item => item.branch === branch);
      expect(row);
      return { branch, sha: row.sha, subject: row.subject, authoredAt: row.authoredAt, committedAt: row.committedAt,
        upstream: row.upstream, status: row.status, merged: row.merged, main: row.main, locked: row.locked };
    });
    return {
      repo: initial.repo, base: initial.base, baseSha: initial.baseSha, rows: initial.rows.length,
      worktrees: initial.rows.filter(row => row.path !== null).length,
      reachable: initial.rows.filter(row => row.merged).length, sample, denied,
      comparison: { base: compared.base, baseSha: compared.baseSha, reachable: compared.rows.filter(row => row.merged).length },
    };
  } catch {
    throw Error("branches " + stage);
  } finally {
    if (dialog.open) panel.close();
  }
}
