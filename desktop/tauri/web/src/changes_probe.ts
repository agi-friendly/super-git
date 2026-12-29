// Both hidden checks use the same Map fixture and visible controls. The
// ordinary Organizer reviews staged and working versions separately.
async function checkChanges(app: LogApp, reviewPinned?: (head: string) => Promise<void>): Promise<void> {
  function expect(value: unknown, step: string): asserts value {
    if (!value) throw Error("Changes check failed · " + step);
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string): T {
    const element = document.querySelector<T>(selector);
    expect(element && !element.matches(":disabled") && !element.closest("[hidden],[inert]"), selector);
    return element;
  }

  const state = app.workspace;
  expect(app.info.check && !app.info.secondary && app.changes && state, "primary organizer window");
  if (app.info.sample_changes) {
    expect(!document.querySelector("#show-working-review, #working-review-dialog"), "working review role");
  }
  const pane = app.changes;
  const map = state.entries.find(entry => entry.name === "Map 1k");
  const other = state.entries.find(entry => !entry.main && state.tabs.includes(entry.id));
  const head = app.history.head;
  expect(map && other && head && state.target === map.id && state.viewing === map.id, "pinned Map");
  const root = ui("change-view");
  const saved = app.evidence();
  const layout = () => JSON.stringify([
    app.workspace?.target, app.workspace?.tabs, app.workspace?.active,
    app.workspace?.spaces.map(space => [space.id, space.members]),
  ]);
  const original = layout();

  function sameLog(before: ReturnType<LogApp["evidence"]>) {
    const after = app.evidence();
    expect(!after.error && !app.history.busy && layout() === original, "work target and spaces");
    expect(after.repo === before.repo && app.workspace?.viewing === before.repo &&
      after.scope === before.scope && after.snapshot === before.snapshot, "log identity");
    expect(after.active === before.active && JSON.stringify(after.selected) === JSON.stringify(before.selected),
      "log selection");
    expect(after.first === before.first && Math.abs(after.pixel - before.pixel) * devicePixelRatio <= 1,
      "log viewport");
    const active = control("#row-" + (app.history.offset + app.history.active));
    expect(active.dataset.sha === before.active && active.getAttribute("aria-selected") === "true",
      "selected row in the grid");
  }

  async function click(button: string | HTMLButtonElement) {
    (typeof button === "string" ? control(button) : button).click();
    await pane.settled();
  }

  async function tab(id: number) {
    control('button[data-repo="' + id + '"]').click();
    await app.settled();
    expect(app.workspace?.viewing === id && app.history.repo?.id === id && !app.evidence().error,
      "tab navigation");
  }

  function files() {
    return [...root.querySelectorAll<HTMLButtonElement>("button.changes-file[data-row]")];
  }

  function file(name: string): HTMLButtonElement {
    const matches = files().filter(button =>
      button.querySelector(".changes-name")?.textContent?.normalize("NFC") === name);
    expect(matches.length === 1 && !matches[0].disabled, "unique file " + name);
    return matches[0];
  }

  function filter(value: string) {
    const select = control<HTMLSelectElement>("#changes-filter");
    select.value = value;
    select.dispatchEvent(new Event("change", { bubbles: true }));
    expect(select.value === value && !patch(), "filter " + value);
  }

  function search(text: string) {
    const field = control<HTMLInputElement>("#changes-search");
    field.value = text;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function patch() {
    return control(".changes-patch").textContent ?? "";
  }

  function version(path: string, side: ChangeSide) {
    expect(control(".changes-path").textContent?.normalize("NFC") === path, "selected path");
    expect(control("#changes-" + side).getAttribute("aria-pressed") === "true", side);
    expect(!control(".changes-notice").classList.contains("warning"), "verified version");
  }

  // Close a live comparison before its worker can finish. The log must keep
  // its distant viewport and the hidden pane must stay empty after settlement.
  await click("#show-changes");
  file("map.txt").click();
  control("#cancel-changes");
  await click("#hide-changes");
  await app.settled();
  expect(root.hidden && !root.querySelector(".changes-patch")?.textContent, "late reply after close");
  sameLog(saved);

  await tab(other.id);
  const linked = app.evidence();
  expect(app.history.head !== head && app.workspace?.target === map.id, "different checkout");
  await click("#show-changes");
  const target = control(".changes-target").textContent;
  expect(target?.includes("Map 1k") && target.includes(head) && files().length === 3, "pinned changes");
  expect(file("길 안내.txt").closest("details")?.open, "file tree");
  await click("#changes-layout");
  expect(!file("notes/길 안내.txt").closest("details"), "flat paths");
  await click("#changes-layout");
  await click(file("map.txt"));
  version("map.txt", "staged");
  expect(patch().includes("-journey\n+Staged trail\n") && !patch().includes("Working trail"), "HEAD to index");
  const stagedPatch = control(".changes-patch");
  checkPatchReader(stagedPatch);
  await click("#changes-unstaged");
  version("map.txt", "unstaged");
  expect(patch().includes("-Staged trail\n+Working trail\n") && !patch().includes("journey"), "index to disk");
  expect(!stagedPatch.isConnected, "staged presentation retired");
  checkPatchReader(control(".changes-patch"));
  const working = patch();
  await click("#refresh-changes");
  version("map.txt", "unstaged");
  expect(patch() === working, "refresh selected comparison");

  filter("staged");
  expect(files().length === 2, "two staged records");
  file("map.txt").click();
  await click(file("guide.md"));
  version("guide.md", "staged");
  expect(ui<HTMLButtonElement>("changes-unstaged").disabled &&
    patch().includes("+Landmarks\n") && !patch().includes("Staged trail"), "latest staged-only selection");

  filter("unstaged");
  expect(files().length === 2, "two unstaged records");
  file("map.txt").click();
  await click("#cancel-changes");
  expect(!patch() && !root.querySelector(".patch-tools") &&
    control(".changes-notice").textContent?.includes("cancelled"), "cancel comparison");
  search("길 안내".normalize("NFD"));
  expect(files().length === 1, "normalized search only");
  await click(file("길 안내.txt"));
  version("notes/길 안내.txt", "unstaged");
  expect(ui<HTMLButtonElement>("changes-staged").disabled &&
    patch() === "Untracked file • raw working copy\n+A note\n", "untracked bytes");
  // The only visible row is untracked. Review picks belong to the whole
  // pinned checkout, independent of both this filter and the viewed log.
  if (reviewPinned) {
    const original = patch();
    await reviewPinned(head);
    version("notes/길 안내.txt", "unstaged");
    expect(files().length === 1 && patch() === original, "comparison after pinned reviews");
  }
  await click("#hide-changes");
  await app.settled();
  sameLog(linked);
  await tab(map.id);
  sameLog(saved);
}

// The ordinary Organizer check has its own empty synthetic profile and a
// broker that answers folder requests in a fixed order. Never emit paths,
// patches, draft contents or raw IPC errors in the check report.
async function runWorkspaceChangesCheck(app: LogApp): Promise<void> {
  let stage = "workspace launch";

  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error();
  }

  function state() {
    expect(app.workspace);
    return app.workspace;
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const node = document.querySelector<T>(selector);
    expect(node && !node.matches(":disabled") && !node.closest("[hidden],[inert]"));
    return node;
  }

  async function click(selector: string) {
    control(selector).click();
    await app.changes?.settled();
    await app.draft?.settled();
    await app.settled();
    expect(!app.evidence().error && ui("failure").hidden);
  }

  async function register(count: number) {
    const before = state().entries.length;
    await click("#manager-add");
    const choices = [...document.querySelectorAll<HTMLInputElement>("input[data-candidate]:enabled")];
    expect(choices.length === count && choices.every(choice => !choice.checked));
    await click("#manager-select-all");
    await click("#manager-register");
    expect(state().entries.length === before + count && !state().tabs.length && state().target === null);
  }

  async function pin(id: number) {
    const before = state().viewing;
    await click("#manager-toggle");
    await click('button[data-browse="tabs"]');
    await click(`button[data-pin="${id}"]`);
    await click("#manager-toggle");
    expect(state().viewing === before && state().target === id);
  }

  const read = "#staged-review-read";
  const close = "#staged-review-close";
  const staged = "#staged-review-dialog[open]";
  const text = (selector: string) =>
    control(selector.startsWith(".preview-") ? staged + " " + selector : selector).textContent ?? "";
  const pick = (path: string) => `${staged} .preview-files label[title="${path}"] input[data-row]`;
  const patches = () => [...document.querySelectorAll(staged + " .preview-patch")].map(node => node.textContent ?? "");

  // Independent Git blob IDs for the two fixture lines, including the final LF.
  const indexBlob = "9876d61cb0b5728c9918407c2770ec6cf1a85060";
  const diskBlob = "4c239d69fd2284df5bffae623eb80f700eac9cda";

  async function openReview(entry: WorkspaceEntry, head: string, count: number) {
    expect(state().target === entry.id && state().viewing !== entry.id);
    await click("#show-staged-review");
    const dialog = control<HTMLDialogElement>("#staged-review-dialog[open]");
    const target = text(".preview-target");
    const choices = [...dialog.querySelectorAll<HTMLInputElement>(".preview-files input[data-row]")];
    expect(entry.path && target.includes(changeLabel(entry.path)) &&
      target.includes(entry.branch) && target.includes(head));
    expect(choices.length === count && choices.every(box => !box.checked && !box.disabled) &&
      ui<HTMLButtonElement>("staged-review-read").disabled && !text(".preview-result"));
    expect(!document.querySelector("#show-preview, #preview-dialog, #preview-working, #preview-staged"));
  }

  async function reviewWorking(map: WorkspaceEntry, head: string, message: string) {
    stage = "working review on a pinned main outside the visible filter";
    const before = state().viewing;
    expect(before !== map.id && state().target === map.id && app.history.head !== head);
    const open = "#show-working-review";
    const dialog = "#working-review-dialog[open]";
    const mixed = dialog + ' .preview-files label[title="map.txt"] input[data-row]';
    const readWorking = "#working-review-read";
    const done = "#working-review-close";
    const shown = (selector: string) => text(dialog + " " + selector);
    await click(open);
    const target = shown(".preview-target");
    const choices = control(dialog).querySelectorAll<HTMLInputElement>(".preview-files input[data-row]:enabled");
    const choice = control<HTMLInputElement>(mixed);
    expect(map.path && target.includes(changeLabel(map.path)) && target.includes(map.branch) && target.includes(head) &&
      choices.length === 1 && choices[0] === choice && !choice.checked &&
      ui<HTMLButtonElement>("working-review-read").disabled && !shown(".preview-result"));

    stage = "working review cancellation retires the pending version";
    await click(mixed);
    control(readWorking).click();
    control("#working-review-stop").focus();
    await click("#working-review-stop");
    expect(document.activeElement === control(readWorking));
    expect(!shown(".preview-result") && shown(".preview-status").includes("Read cancelled."));

    stage = "working version and staged replacement witness";
    await click(readWorking);
    const card = `.working-file[data-row="${choice.dataset.row}"]`;
    const working = shown(card + " .preview-patch");
    const previous = shown(card + " .preview-excluded-patch");
    const output = shown(".preview-result");
    expect(shown(".preview-status").startsWith("Read-only review") &&
      control(dialog).querySelectorAll(".working-file").length === 1 &&
      shown(card + " .working-path").includes("map.txt") && shown(card + " .working-mode").includes("100644") &&
      shown(card + " .working-index-blob").includes(indexBlob) && shown(card + " .working-disk-blob").includes(diskBlob) &&
      !!shown(card + " .working-warning") &&
      working.includes("-Staged trail\n+Working trail\n") && !working.includes("journey") &&
      previous.includes("-journey\n+Staged trail\n") && !previous.includes("Working trail"));
    expect(shown(".preview-included").includes("map.txt") && !shown(".preview-included").includes("guide.md") &&
      shown(".preview-remaining").includes("guide.md") && !shown(".preview-remaining").includes("map.txt") &&
      shown(".preview-excluded").normalize("NFC").includes("notes/길 안내.txt") &&
      !output.includes("Landmarks") && !output.includes("A note") && !output.includes(message) &&
      !control(dialog).querySelector(".preview-message, #staged-review-check") &&
      state().target === map.id && state().viewing === before);
    await click(done);
    stage = "working picks reset on close";
    await click(open);
    expect(!control<HTMLInputElement>(mixed).checked && !shown(".preview-result") &&
      ui<HTMLButtonElement>("working-review-read").disabled);
    await click(done);
  }

  async function reviewMap(map: WorkspaceEntry, head: string, message: string) {
    stage = "staged subset while viewing another checkout";
    expect(app.history.head !== head);
    await openReview(map, head, 2);
    await click(pick("map.txt"));
    await click(read);
    const single = patches();
    expect(text(".preview-status").includes("Read-only review") &&
      single.length === 1 && single[0].includes("-journey\n+Staged trail\n") &&
      !single[0].includes("Working trail") && !single[0].includes("Landmarks"));
    expect(text(".preview-included").includes("map.txt") && !text(".preview-included").includes("guide.md") &&
      text(".preview-kept").includes("guide.md") && text(".preview-excluded").includes("map.txt") &&
      text(".preview-untracked").normalize("NFC").includes("notes/길 안내.txt") &&
      text(".preview-message") === message);

    stage = "cancel the content check";
    const check = "#staged-review-check";
    control(check).click();
    await click("#staged-review-stop");
    expect(!text(".preview-result") && text(".preview-status").includes("Read cancelled."));
    stage = "check one mixed file and the saved draft on the other tab";
    await click(check);
    expect(text(".preview-status").startsWith("Limited · Execution locked") &&
      text(".preview-author").includes("Unverified") && text(".preview-committer").includes("Unverified") &&
      text(".preview-blob") === indexBlob &&
      text(".preview-parent") === head && text(".preview-message") === message &&
      text(".preview-patch") === single[0] &&
      text(".preview-excluded-patch").includes("-Staged trail\n+Working trail\n") &&
      text(".preview-kept").includes("guide.md") && !text(".preview-result").includes("Landmarks") &&
      !text(".preview-result").includes("+A note") && state().target === map.id && state().viewing !== map.id);
    stage = "read scope disclosure grants nothing";
    const scope = control<HTMLDetailsElement>(".preview-scope");
    expect(!scope.open && !scope.querySelector("input,button,a,form"));
    await click(".preview-scope summary");
    expect(scope.open && scope.textContent?.includes("Opening this list grants no access") &&
      text(".preview-author").includes("Unverified") && text(".preview-committer").includes("Unverified") &&
      text(".preview-patch") === single[0] && text(".preview-message") === message);
    stage = "cancel staged pair and reject late reply";
    await click(pick("guide.md"));
    expect(!text(".preview-result") && !document.querySelector(".preview-scope") &&
      ui<HTMLButtonElement>("staged-review-check").disabled);
    control(read).click();
    await click("#staged-review-stop");
    expect(!text(".preview-result") && text(".preview-status").includes("Read cancelled."));
    stage = "retry staged pair";
    await click(read);
    const pair = patches();
    expect(pair.length === 2 && pair.includes(single[0]) && pair.some(patch => patch.includes("+Landmarks\n")) &&
      pair.every(patch => !patch.includes("Working trail") && !patch.includes("+A note")) &&
      text(".preview-included").includes("guide.md") && text(".preview-message") === message);
    await click(close);
    stage = "staged picks reset on close";
    await openReview(map, head, 2);
    await click(close);
    await reviewWorking(map, head, message);
  }

  async function exercise() {
    expect(app.info.check && !app.info.practice && !app.info.secondary && app.info.workspace_changes &&
      !app.info.sample_changes && !app.info.patch_export && !app.info.direct_finder &&
      app.manager?.visible && app.changes && app.draft && !state().entries.length);
    stage = "direct family registration";
    await register(1);
    await register(3);
    await register(2);
    const entries = state().entries;
    const map = entries.find(entry => entry.main && entry.name === "Map 1k");
    const [linked, clean, filtered] = [1, 2, 3].map(n => entries.find(entry => entry.branch === "review-" + n));
    expect(map && linked && clean && filtered && entries.every(entry => entry.available) &&
      linked.family === clean.family && filtered.family !== linked.family);
    stage = "open workspace tabs";
    const tabs = [map.id, linked.id, clean.id, filtered.id];
    let linkedHead: string | null = null;
    for (const id of tabs) {
      if (!app.manager.visible) await click("#manager-toggle");
      await click(`button[data-open="${id}"]`);
      expect(!app.manager.visible && state().viewing === id && state().target === map.id);
      if (id === linked.id) linkedHead = app.history.head;
    }
    stage = "linked file list outside the pinned target";
    await click(`button[data-repo="${linked.id}"]`);
    expect(app.singleFollow && linkedHead && state().viewing === linked.id && state().target === map.id);
    await app.singleFollow.settled();
    const lower = ui("follow-changes");
    expect(lower.dataset.state === "ready" && lower.dataset.commits === linkedHead);
    await click(`button[data-repo="${map.id}"]`);
    await click("#oldest");
    stage = "single-commit changed paths";
    expect(app.info.single_files);
    await checkSingleRoot(app);
    await click("#row-995");
    const reading = app.evidence();
    expect(reading.active && reading.active === app.row(995)?.sha && reading.first >= 900);
    stage = "save pinned draft";
    const message = "  Local draft\n기록 하나\n";
    await click("#show-draft");
    const field = control<HTMLTextAreaElement>("#draft-message");
    expect(!field.readOnly && !field.value);
    field.value = message;
    field.dispatchEvent(new Event("input", { bubbles: true }));
    await click("#draft-save");
    expect(ui("draft-status").textContent === "Saved locally");
    await click("#draft-close");

    // Follow another checkout while the original Map draft remains pinned.
    await click(`button[data-repo="${linked.id}"]`);
    await checkMultiWorkspace(app, name => { stage = name; });
    await click(`button[data-repo="${map.id}"]`);
    const returned = app.evidence();
    expect(state().target === map.id && state().viewing === map.id && sameMembers(state().tabs, tabs) &&
      returned.active === reading.active && returned.snapshot === reading.snapshot && returned.first === reading.first &&
      Math.abs(returned.pixel - reading.pixel) * devicePixelRatio <= 1 && equalIds(returned.selected, reading.selected));

    stage = "main staged, unstaged and cancellation";
    await checkChanges(app, head => reviewMap(map, head, message));
    stage = "ignored path and review refusal";
    expect(!document.querySelector("#show-preview, #preview-dialog"));
    // Use an otherwise valid request so bad row data cannot mask an
    // accidentally enabled preview command in a normal workspace.
    const signal = new AbortController().signal;
    const list = await window.sg.changes({ kind: "list" }, signal);
    expect(list.kind === "list" && list.rows.length === 3 &&
      !list.rows.some(file => file.path === "ghost.ignore"));
    const row = list.rows.findIndex(file => file.path === "map.txt" && file.index === "M");
    expect(row >= 0 && list.rows[row].worktree === "M");
    const denied = await window.sg.preview({ snapshot: list.snapshot, version: "staged", rows: [row] }, signal)
      .then(() => false, reason => reason === "This request is unavailable.");
    expect(denied);

    // Prove this exact request succeeds on the original target before
    // checking refusal after repinning. A malformed request proves nothing.
    stage = "working review before target change";
    const request = { kind: "working" as const, snapshot: list.snapshot, rows: [row] };
    const reviewed = await window.sg.changes(request, signal);
    expect(reviewed.kind === "working" && reviewed.head === list.head && reviewed.branch === list.branch &&
      reviewed.snapshot === list.snapshot && reviewed.rows.length === 1 && reviewed.rows[0] === row &&
      reviewed.files.length === 1 && reviewed.files[0].path === "map.txt" && reviewed.files[0].mode === "100644" &&
      reviewed.files[0].index_blob === indexBlob && reviewed.files[0].working_blob === diskBlob &&
      reviewed.files[0].patch.includes("-Staged trail\n+Working trail\n") &&
      reviewed.files[0].staged_patch?.includes("-journey\n+Staged trail\n") &&
      !("message" in reviewed) && !("plan" in reviewed) && !("ticket" in reviewed));

    stage = "linked checkout comparison";
    await pin(linked.id);
    stage = "Space inspection keeps the pinned linked target and the Map reading";
    await app.singleFollow.settled();
    expect(state().viewing === map.id && lower.dataset.state === "ready" &&
      lower.dataset.commits === reading.active);
    await click("#follow-open");
    await app.quickLook?.settled();
    expect(control("#revision-view").dataset.space === "pinned" &&
      ui("revision-source").textContent?.endsWith(reading.active) && !ui("revision-alert").textContent &&
      state().target === linked.id && app.evidence().active === reading.active);
    await click("#revision-close");
    stage = "old list cannot follow the pin";
    const stale = await window.sg.changes({ kind: "candidate", snapshot: list.snapshot, row }, signal)
      .then(() => false, () => true);
    expect(stale);
    stage = "working review cannot follow a different target";
    const staleWorking = await window.sg.changes(request, signal).then(() => false, () => true);
    expect(staleWorking);
    stage = "linked draft";
    await click("#show-draft");
    expect(!control<HTMLTextAreaElement>("#draft-message").value && ui("draft-status").textContent === "No saved message");
    await click("#draft-close");
    const shortcut = { code: "KeyD", key: "D", metaKey: true, shiftKey: true, bubbles: true, cancelable: true };
    app.grid.dispatchEvent(new KeyboardEvent("keydown", { ...shortcut, isComposing: true }));
    expect(ui("change-view").hidden);
    app.grid.dispatchEvent(new KeyboardEvent("keydown", shortcut));
    await app.changes.settled();
    stage = "linked status";
    const target = text(".changes-target");
    expect(target.includes("review-1") && target.normalize("NFC").includes("기록 하나") &&
      control(".changes-count").textContent === "1 / 1" && ui<HTMLButtonElement>("show-working-review").disabled);
    stage = "linked mixed row";
    await click('.changes-file[title^="garden.txt · Both"]');
    stage = "linked staged bytes";
    const patch = () => control(".changes-patch").textContent ?? "";
    expect(control("#changes-staged").getAttribute("aria-pressed") === "true" &&
      patch().includes("-north\n+Linked index\n") && !patch().includes("Linked disk"));
    checkPatchReader(control(".changes-patch"));
    stage = "linked working bytes";
    await click("#changes-unstaged");
    expect(control("#changes-unstaged").getAttribute("aria-pressed") === "true" &&
      patch().includes("-Linked index\n+Linked disk\n") && !patch().includes("-north"));
    checkPatchReader(control(".changes-patch"));
    stage = "linked staged review without a draft";
    const working = patch();
    expect(linkedHead && linkedHead !== list.head && target.includes(linkedHead));
    await openReview(linked, linkedHead, 1);
    await click(pick("garden.txt"));
    await click(read);
    const garden = patches();
    expect(garden.length === 1 && garden[0].includes("-north\n+Linked index\n") &&
      !garden[0].includes("Linked disk") && text(".preview-excluded").includes("garden.txt") &&
      text(".preview-message") === "No saved draft." && !text(".preview-result").includes(message));
    stage = "linked layout cannot authorize a content check";
    await click("#staged-review-check");
    expect(text(".preview-status").startsWith("Blocked") && !text(".preview-result"));
    await click(close);
    expect(patch() === working && control("#changes-unstaged").getAttribute("aria-pressed") === "true");
    await click("#hide-changes");

    stage = "verified clean sibling";
    await pin(clean.id);
    await click("#show-changes");
    expect(control(".changes-target").textContent?.includes("review-2") && !patch() &&
      ui<HTMLButtonElement>("show-staged-review").disabled &&
      ui<HTMLButtonElement>("show-working-review").disabled &&
      control(".changes-count").textContent === "0 / 0" &&
      control(".changes-notice:not(.warning)").textContent === "No changes in the verified work target.");
    await click("#hide-changes");
    stage = "active filter must stay unknown";
    await pin(filtered.id);
    await click("#show-changes");
    expect(control(".changes-notice.warning").textContent?.includes("Working status unknown") &&
      ui<HTMLButtonElement>("show-staged-review").disabled &&
      ui<HTMLButtonElement>("show-working-review").disabled &&
      !control(".changes-count").textContent && !patch() && !document.querySelector(".changes-file"));
    await click("#hide-changes");

    stage = "return to pinned draft and reading";
    await pin(map.id);
    await click("#show-draft");
    expect(control<HTMLTextAreaElement>("#draft-message").value === message);
    await click("#draft-close");
    stage = "offline fetch review";
    expect(app.fetchReview && !app.info.fetch_example);
    await click("#show-fetch");
    await app.fetchReview.settled();
    expect(document.querySelectorAll("#fetch-groups [data-fetch-repo]").length === tabs.length &&
      !document.querySelector("#fetch-request, [data-fetch-select]") && !document.querySelector("#fetch-dialog input[type=password]"));
    app.fetchReview.close();
    await app.fetchReview.settled();
    const refused = await window.sg.fetchReview({kind:"request",token:"not-a-grant",group:0}).then(() => false, () => true);
    expect(refused);
    const after = app.evidence();
    expect(state().viewing === map.id && state().target === map.id && sameMembers(state().tabs, tabs) &&
      after.active === reading.active && after.snapshot === reading.snapshot && after.first === reading.first &&
      Math.abs(after.pixel - reading.pixel) * devicePixelRatio <= 1 &&
      JSON.stringify(after.selected) === JSON.stringify(reading.selected));
    return { ok: true, observations: {
      checkouts: entries.length, main: true, linked: true, ignored: true, clean: true, unknown: true,
      singleRoot: true, singleLinked: true, singleOutsidePin: true,
      multiReverted: true, multiAccumulated: true, multiSeparate: true, multiMerge: true,
      multiPinned: true, multiCancelled: true,
      offlineFetch: true, cancelled: true, previewDenied: denied, draft: true, reading: true,
      stagedSubset: true, stagedPair: true, stagedCancelled: true, linkedReview: true,
      workingMixed: true, workingCancelled: true, workingPicksReset: true, staleWorkingDenied: staleWorking,
      commitContents: true, policyDisclosure: true, contentCancelled: true, linkedContentBlocked: true, staleContentDenied: stale,
    } };
  }

  const report = await exercise().catch(error => ({
    ok: false, reason: error instanceof Error && error.message.startsWith("Changes check failed · ") ?
      error.message : stage,
  }));
  await window.sg.report(JSON.stringify(report));
}
