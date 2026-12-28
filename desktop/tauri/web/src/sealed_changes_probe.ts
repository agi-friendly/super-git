// Only the hidden, two-checkout Changes example runs this check. Keep the
// report to fixed stages and counts. The launcher checks Git independently.
async function runSealedChangesCheck(app: LogApp): Promise<void> {
  const head = "a5dae07d61a6fd785f246fdfa8f7639ddca8dc51";
  const message = "  Harbor review\n한글 메모\n";
  const note = "notes/한글 문서.txt";
  const edits = new Map([
    ["after.txt", "R "], ["binary.bin", " M"], ["crlf.txt", " M"], ["delete.txt", " D"],
    ["mixed.txt", "MM"], ["staged.txt", "M "], ["unstaged.txt", " M"], [note, "??"],
  ]);
  const comparisons = new Set<string>();
  let rows = 0;
  let denials = 0;
  let stage = "example launch";

  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error();
  }

  function state() {
    expect(app.workspace);
    return app.workspace;
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const el = document.querySelector<T>(selector);
    expect(el && !el.matches(":disabled") && !el.closest("[hidden],[inert]"));
    return el;
  }

  async function click(selector: string | HTMLElement) {
    (typeof selector === "string" ? control(selector) : selector).click();
    await app.changes?.settled();
    await app.draft?.settled();
    await app.settled();
    expect(ui("failure").hidden && !app.evidence().error);
  }

  function checkWork(target: number, before: ReturnType<LogApp["evidence"]>) {
    const current = state();
    const [space] = current.spaces;
    const row = control("#row-0");
    const after = app.evidence();
    const reading = current.entries.find(entry => entry.id === 1)?.reading;
    expect(!app.manager?.visible && !app.history.busy && ui("change-view").hidden &&
      current.target === target && current.viewing === 1 && sameMembers(current.tabs, [0, 1]) &&
      current.spaces.length === 1 && space.id === current.active && space.name === "Review" &&
      sameMembers(space.members, [0, 1]) && ui("pinned").textContent?.includes("#" + target));
    expect(control('button[data-repo="1"]').getAttribute("aria-current") === "true" &&
      control('button[data-repo="0"]').getAttribute("aria-current") === "false");
    expect(!after.error && after.repo === 1 && after.loaded === 1 && after.scope === "HEAD" &&
      after.snapshot && after.snapshot === before.snapshot && after.active === head &&
      after.matches === 1 && app.search.value === "practice" &&
      after.first === before.first && Math.abs(after.pixel - before.pixel) * devicePixelRatio <= 1 &&
      after.selected.length === 1 && after.selected[0] === head && app.history.head === head &&
      row.dataset.sha === head && row.getAttribute("aria-selected") === "true" && ui("sha").textContent === head);
    expect(reading?.sha === head && reading.scope === after.scope && reading.offset === 0 &&
      reading.first === after.first && reading.pixel === after.pixel);
  }

  async function draft(name: string, mode: "create" | "saved" | "empty") {
    const saved = mode === "saved";
    await click("#show-draft");
    const field = control<HTMLTextAreaElement>("#draft-message");
    expect(!field.readOnly && field.value === (saved ? message : "") &&
      control(".draft-target").textContent?.includes(name) && control(".draft-head:not(:empty)").textContent?.includes(head) &&
      ui("draft-status").textContent === (saved ? "Saved locally" : "No saved message"));
    if (mode === "create") {
      field.value = message;
      field.dispatchEvent(new Event("input", { bubbles: true }));
      await click("#draft-save");
      expect(field.value === message && ui("draft-status").textContent === "Saved locally");
    }
    await click("#draft-close");
    expect(!app.draft?.isOpen);
  }

  async function pin(id: number) {
    await click("#manager-toggle");
    expect(!document.querySelector("#manager-add, #manager-find, #manager-scan, #manager-forget-multiple, [data-forget]"));
    await click('button[data-browse="tabs"]');
    await click(`button[data-pin="${id}"]`);
    await click("#manager-toggle");
    expect(state().target === id && state().viewing === 1);
  }

  const files = () => [...document.querySelectorAll<HTMLButtonElement>("#change-view button.changes-file[data-row]")];
  const patch = () => control(".changes-patch").textContent ?? "";

  function file(path: string) {
    const label = path === "after.txt" ? "before.txt → after.txt" : path;
    const matches = files().filter(button => button.title.normalize("NFC").startsWith(label + " · "));
    expect(matches.length === 1 && !matches[0].disabled &&
      matches[0].title.includes("Git [" + edits.get(path) + "]"));
    return matches[0];
  }

  function filter(side: "all" | ChangeSide, count: number) {
    const select = control<HTMLSelectElement>("#changes-filter");
    select.value = side;
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(select.value === side && files().length === count && !patch());
  }

  async function compare(path: string, side: ChangeSide, selector?: string) {
    await click(selector ?? file(path));
    const label = path === "after.txt" ? "before.txt → after.txt" : path;
    expect(control(".changes-path").textContent?.normalize("NFC") === label &&
      file(path).getAttribute("aria-current") === "true" &&
      control("#changes-" + side).getAttribute("aria-pressed") === "true" &&
      !control(".changes-notice").classList.contains("warning") && patch());
    comparisons.add(side + ":" + path);
    return patch();
  }

  async function checkPane() {
    stage = "open pinned tree";
    await click("#show-changes");
    const target = control(".changes-target").textContent;
    expect(target?.includes("Harbor") && target.includes(head) && target.includes("main") &&
      !target.includes("Meadow") && files().length === edits.size && !patch() &&
      control(".changes-readonly").textContent === "Read-only sample" &&
      !document.querySelector("#show-preview, #show-staged-review, #show-writer, #writer-dialog"));
    rows = files().length;
    for (const name of edits.keys()) file(name);
    expect(file(note).closest("details")?.open && file("mixed.txt").textContent?.includes("MM"));

    stage = "mixed staged version";
    const staged = await compare("mixed.txt", "staged");
    expect(staged.includes("-A0\n+A1\n") && staged.endsWith(" B0\n") && !staged.includes("A2") && !staged.includes("B1"));
    stage = "mixed working version";
    checkPatchReader(control(".changes-patch"));
    const working = await compare("mixed.txt", "unstaged", "#changes-unstaged");
    checkPatchReader(control(".changes-patch"));
    expect(working.includes("-A1\n+A2\n") && working.endsWith("-B0\n+B1\n") && !working.includes("A0"));
    await click("#changes-layout");
    expect(!file(note).closest("details") && file(note).textContent?.normalize("NFC").includes(note) && patch() === working);

    stage = "staged filter and rename";
    filter("staged", 3);
    expect((await compare("after.txt", "staged")).endsWith(
      "similarity index 100%\nrename from before.txt\nrename to after.txt\n") &&
      ui<HTMLButtonElement>("changes-unstaged").disabled);
    stage = "arrow navigation";
    const rename = file("after.txt");
    const arrow = { key: "ArrowDown", bubbles: true, cancelable: true };
    rename.dispatchEvent(new KeyboardEvent("keydown", { ...arrow, isComposing: true }));
    expect(rename.getAttribute("aria-current") === "true");
    rename.dispatchEvent(new KeyboardEvent("keydown", arrow));
    await app.changes?.settled();
    expect(file("mixed.txt").getAttribute("aria-current") === "true" && patch() === staged);
    expect((await compare("staged.txt", "staged")).endsWith("-staged before\n+staged after\n"));
    stage = "working filter and binary";
    filter("unstaged", 6);
    expect((await compare("mixed.txt", "unstaged")) === working);
    expect((await compare("binary.bin", "unstaged")).endsWith("Binary files a/binary.bin and b/binary.bin differ\n") &&
      ui<HTMLButtonElement>("changes-staged").disabled);
    stage = "line endings and deletion";
    expect((await compare("crlf.txt", "unstaged")).endsWith("-line before\r\n+line after\r\n"));
    expect((await compare("delete.txt", "unstaged")).endsWith("-delete me\n"));
    expect((await compare("unstaged.txt", "unstaged")).endsWith("-unstaged before\n+unstaged after\n"));
    stage = "untracked normalized search";
    const search = control<HTMLInputElement>("#changes-search");
    search.dispatchEvent(new Event("compositionstart"));
    search.value = "한글".normalize("NFD");
    search.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing: true }));
    expect(files().length === 6 && patch());
    search.dispatchEvent(new Event("compositionend"));
    expect(files().length === 1 && !patch());
    const raw = await compare(note, "unstaged");
    expect(raw.includes("--- /dev/null\n") && raw.endsWith("+새 문서\n") &&
      ui<HTMLButtonElement>("changes-staged").disabled && comparisons.size === 9);

    stage = "cancel and close during comparison";
    file(note).click();
    await click("#cancel-changes");
    expect(!patch() && control(".changes-notice").textContent?.includes("cancelled"));
    await click("#refresh-changes");
    file(note).click();
    await click("#hide-changes");
    expect(!document.querySelector(".changes-patch")?.textContent && !files().length);
  }

  async function shortcut(ctrlKey: boolean) {
    stage = ctrlKey ? "control shortcut" : "command shortcut";
    const key = { code: "KeyD", key: "D", ctrlKey, metaKey: !ctrlKey, shiftKey: true, bubbles: true, cancelable: true };
    app.search.dispatchEvent(new KeyboardEvent("keydown", key));
    app.grid.dispatchEvent(new KeyboardEvent("keydown", { ...key, isComposing: true }));
    expect(ui("change-view").hidden);
    app.grid.dispatchEvent(new KeyboardEvent("keydown", key));
    await app.changes?.settled();
    expect(!ui("change-view").hidden && files().length === 8 && !patch() &&
      control(".changes-target").textContent?.includes("Harbor"));
    filter("all", 8);
    await click("#hide-changes");
  }

  const read = (request: ChangesRequest) => window.sg.changes(request, new AbortController().signal);
  async function deny(request: ChangesRequest) {
    const denied = await read(request).then(() => false,
      error => error === "This Changes list is unavailable. Refresh the pinned example.");
    expect(denied);
    denials++;
  }

  // A rejected request alone cannot establish the scope of a ticket. Use
  // a real comparison on the current list as the positive control each time.
  async function witness(name: string, path = "mixed.txt") {
    const list = await read({ kind: "list" });
    expect(list.kind === "list" && list.head === head && list.branch === "main" && list.name === name &&
      list.rows.length === edits.size && new Set(list.rows.map(item => item.path)).size === edits.size);
    for (const item of list.rows) {
      expect(!item.conflict && edits.get(item.path) === item.index + item.worktree &&
        item.original === (item.path === "after.txt" ? "before.txt" : null));
    }
    const row = list.rows.findIndex(item => item.path === path);
    const side = path === note ? "unstaged" : "staged";
    const request: ChangeComparison = { kind: "diff", snapshot: list.snapshot, row, side };
    const result = await read(request);
    expect(result.kind === "diff" && result.snapshot === list.snapshot && result.row === row &&
      result.side === side && result.patch.includes(path === note ? "+새 문서\n" : "-A0\n+A1\n"));
    return request;
  }

  async function exercise() {
    const restart = app.info.sealed_restart;
    expect(typeof restart === "boolean" && app.info.check && app.info.practice && app.info.sealed_changes && !app.info.secondary &&
      !app.info.workspace_writer && !app.info.workspace_changes && !app.info.fetch_example &&
      !app.info.scan_available && !app.info.direct_finder && !app.info.fetch_review &&
      app.changes && app.manager && app.draft && ui("second").hidden &&
      ui("show-overview").hidden && ui("show-combined").hidden &&
      !document.querySelector("#work-open-folder, #revision-details, #revision-files, #revision-head"));
    stage = "initial reading";
    app.search.value = "practice";
    app.search.dispatchEvent(new Event("input", { bubbles: true }));
    await app.settled();
    const before = app.evidence();
    const [a, b] = state().entries;
    expect(state().entries.length === 2 && a.id === 0 && b.id === 1 && a.name === "Harbor" &&
      b.name === "Meadow" && a.family !== b.family && a.available && b.available);
    checkWork(a.id, before);
    stage = "local message";
    await draft(a.name, restart ? "saved" : "create");
    await checkPane();
    stage = "return from comparison";
    checkWork(a.id, before);
    for (const ctrlKey of [true, false]) {
      await shortcut(ctrlKey);
      checkWork(a.id, before);
    }

    stage = "reject wrong row";
    await deny({ ...await witness(a.name), row: edits.size });
    stage = "reject missing side";
    await deny({ ...await witness(a.name, note), side: "staged" });
    stage = "reject staged review";
    const staged = await witness(a.name);
    await deny({ kind: "staged", snapshot: staged.snapshot, rows: [staged.row] });
    stage = "reject replaced list";
    const prior = await witness(a.name);
    const current = await witness(a.name);
    expect(prior.snapshot !== current.snapshot);
    await deny(prior);
    stage = "reject dismissed list";
    const closed = await witness(a.name);
    await window.sg.closeSealedChanges();
    await deny(closed);

    // Equal Git objects in two families must not make their lists, log
    // anchors or saved messages interchangeable, including a round trip.
    stage = "reject other pin";
    const first = await witness(a.name);
    await pin(b.id);
    checkWork(b.id, before);
    await deny(first);
    await draft(b.name, "empty");
    const second = await witness(b.name);
    stage = "reject returned pin";
    await pin(a.id);
    await deny(first);
    await deny(second);
    stage = "reject same target after round trip";
    const untouched = await witness(a.name);
    await pin(b.id);
    await pin(a.id);
    await deny(untouched);
    await witness(a.name);
    await window.sg.closeSealedChanges();
    stage = "return to saved work";
    await draft(a.name, "saved");
    checkWork(a.id, before);
    return { ok: true, observations: {
      restart, rows, comparisons: comparisons.size, denials,
      draft: true, reading: true, spaces: true, cancelled: true, shortcut: true,
    } };
  }

  const report = await exercise().catch(() => ({ ok: false, reason: stage }));
  await window.sg.report(JSON.stringify(report));
}
