// A hidden Organizer gets two synthetic folder picks or a preseeded pair. Only the native
// owner can answer a request, and check mode always declines it. Keep paths,
// draft contents, patches and native errors out of the report.
async function runWriterCheck(app: LogApp): Promise<void> {
  let phase = "writer launch";
  const message = "Review map changes\n\n경로 확인";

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

  const text = (selector: string) => control(selector).textContent ?? "";
  async function click(selector: string) {
    control(selector).click();
    await app.changes?.settled();
    await app.draft?.settled();
    await app.settled();
    expect(!app.evidence().error && ui("failure").hidden);
  }

  async function register(name: string) {
    const before = state().entries.length;
    await click("#manager-add");
    const choices = document.querySelectorAll<HTMLInputElement>("input[data-candidate]:enabled");
    expect(choices.length === 1 && !choices[0].checked && ui<HTMLButtonElement>("manager-register").disabled);
    await click("#manager-select-all");
    await click("#manager-register");
    const entry = state().entries.find(row => row.name === name);
    expect(entry?.available && entry.main && entry.path && state().entries.length === before + 1 &&
      !state().tabs.length && state().target === null && state().viewing === null);
    return entry;
  }

  function paths(group: string, expected: string[]) {
    const rows = control("#writer-details .preview-" + group).querySelectorAll(":scope > div");
    const names = [...rows].map(row => row.textContent?.normalize("NFC"));
    expect(names.length === expected.length && expected.every(name => names.includes(name)));
  }

  async function review(action: WriterAction, atlas: WorkspaceEntry, head: string, row: string) {
    const stage = action === "stage";
    phase = action + " review";
    await click("#show-writer");
    const dialog = control("#writer-dialog[open]");
    const target = text("#writer-dialog .preview-target");
    expect(atlas.path && target.includes("Work Target #" + atlas.id) && target.includes(atlas.branch) &&
      target.includes(head) && target.includes(changeLabel(atlas.path)) && !text("#writer-record"));
    await click("#writer-" + action);
    const boxes = [...dialog.querySelectorAll<HTMLInputElement>("input[data-row]")];
    expect(boxes.length === (stage ? 3 : 2) && boxes.every(box => !box.disabled && !box.checked) &&
      ui<HTMLButtonElement>("writer-preview").disabled && ui("writer-request").hidden);
    await click(`#writer-dialog input[data-row="${row}"]`);
    await click("#writer-preview");
    const patch = text("#writer-details .preview-patch");
    paths("included", ["map.txt"]);
    paths("kept", ["guide.md"]);
    expect(!patch.includes("guide.md") && !patch.includes("extra.txt") && !patch.normalize("NFC").includes("메모.txt"));
    if (stage) {
      paths("overwrite", ["map.txt"]);
      expect(patch.includes("-staged\n+working\n") && !patch.includes("-base\n") &&
        !dialog.querySelector(".preview-message"));
    } else {
      paths("excluded", ["map.txt", "extra.txt", "메모.txt"]);
      expect(patch.includes("-base\n+staged\n") && !patch.includes("+working\n") &&
        text("#writer-details .preview-excluded-patch").includes("-staged\n+working\n") &&
        text("#writer-details .preview-message") === message && !dialog.querySelector(".preview-overwrite"));
    }
    phase = action + " cancellation";
    await click("#writer-request");
    expect(text("#writer-status").includes("cancelled") && !text("#writer-details") &&
      !text("#writer-record") && ui("writer-request").hidden && ui<HTMLButtonElement>("writer-request").disabled);
    await click("#writer-close");
    expect(!dialog.hasAttribute("open"));
  }

  async function checkHistory() {
    const history = app.workHistory;
    expect(history);
    phase = "history list";
    control("#show-work-history").click();
    await history.settled();
    const rows = () => [...control("#work-history-rows").querySelectorAll<HTMLButtonElement>("button")];
    const close = () => control("#work-history-close").click();
    if (!rows().length) {
      expect(text("#work-history-status").includes("No attempts"));
      close();
      return false;
    }

    // Only the isolated external verifier provides a prepopulated journal.
    // Checks have no approval route and never fill in an unfinished attempt.
    expect(rows().map(row => row.dataset.outcome).join() === "pending,notApplied,committed,staged");
    const inspect = async (n: number, expected: string) => {
      rows()[n].click();
      await history.settled();
      expect(control("#work-history-detail").dataset.verified === expected);
    };
    phase = "history unknown";
    await inspect(0, "recorded");
    expect(text("#work-history-detail").includes("Outcome unknown") && !document.getElementById("work-history-patch"));
    phase = "history stopped";
    await inspect(1, "recorded");
    expect(text("#work-history-detail").includes("Not applied"));
    phase = "history stage superseded";
    await inspect(3, "unavailable");
    phase = "history commit";
    await inspect(2, "commit");
    const patch = text("#work-history-patch");
    expect(text("#work-history-message").trim() === "Record selected version\n\n별도 검증" &&
      text("#work-history-paths") === "map.txt" && patch.includes("-base\n+staged") &&
      !patch.includes("+working") && !patch.includes("extra.txt"));
    const filter = control<HTMLInputElement>("#work-history-filter");
    filter.value = "committed";
    filter.dispatchEvent(new Event("input"));
    expect(rows().length === 1 && rows()[0].dataset.row === "2");
    filter.value = "";
    filter.dispatchEvent(new Event("input"));
    phase = "history close during read";
    rows()[2].click();
    close();
    await history.settled();
    expect(!document.getElementById("work-history-patch"));
    control("#show-work-history").click();
    await history.settled();
    expect(rows().length === 4 && rows()[0].dataset.outcome === "pending");
    close();
    return true;
  }

  // The paired trial starts with a sealed target and a different viewing
  // checkout. Both denials use real row numbers from the same observation.
  async function exerciseTrial(profile: StageTrial) {
    phase = "stage trial startup";
    expect(app.info.check && !app.info.practice && !app.info.secondary && app.info.workspace_writer &&
      app.info.workspace_changes && !app.info.sample_changes && !app.draft && app.changes && app.manager &&
      (profile === "A" || profile === "B"));
    const [atlas, garden] = state().entries;
    expect(state().entries.length === 2 && atlas.name === "Atlas" && garden.name === "Garden" &&
      stageTrialTarget(atlas) && garden.main && garden.available && garden.path &&
      atlas.path && atlas.path !== garden.path && atlas.family !== garden.family &&
      state().target === atlas.id && state().viewing === garden.id && sameMembers(state().tabs, [atlas.id, garden.id]));
    expect(!document.querySelector("#manager-add, #work-open-folder, #writer-commit, #writer-stage, " +
      "#show-staged-review, #show-working-review, #staged-review-dialog, #working-review-dialog"));
    if (app.manager.visible) await click("#manager-toggle");
    const reading = app.evidence();
    expect(text("#mode") === "Stage Practice " + profile && ui("show-draft").hidden && ui("second").hidden &&
      reading.repo === garden.id && reading.active && reading.snapshot);
    await click("#show-changes");
    phase = "stage trial pinned changes";
    expect(text("#show-writer") === "Stage selected files…" && text(".changes-count") === "4 / 4");
    const list = await window.sg.changes({ kind: "list" }, new AbortController().signal);
    expect(list.kind === "list" && list.name === atlas.name && list.head && list.branch === "main" &&
      list.rows.length === 4 && text(".changes-target").includes(list.head));
    const extra = list.rows.findIndex(file => file.path === "extra.txt");
    const map = list.rows.findIndex(file => file.path === "map.txt");
    const note = list.rows.findIndex(file => file.path.normalize("NFC") === "메모.txt" && file.index === "?");
    expect(note >= 0 && extra >= 0 && map >= 0 && stageTrialFile(list.rows[extra]) && stageTrialFile(list.rows[map]));
    phase = "stage trial denied versions";
    for (const [action, row] of [["commit", map], ["stage", note]] as const) {
      const denied = await window.sg.writer({ kind: "preview", action, snapshot: list.snapshot, rows: [row] });
      expect(denied.kind === "blocked");
    }

    for (const row of [extra, map]) {
      const mixed = row === map;
      phase = mixed ? "stage trial replacement" : "stage trial plain";
      await click("#show-writer");
      const dialog = control("#writer-dialog[open]");
      const target = text("#writer-dialog .preview-target");
      expect(target.includes("Stage Practice " + profile) && target.includes("Work Target #" + atlas.id) &&
        target.includes(changeLabel(atlas.path)) && target.includes(list.branch) && target.includes(list.head) &&
        !text("#writer-record") && ui("writer-preview").textContent === "Preview Staging");
      const boxes = [...dialog.querySelectorAll<HTMLInputElement>("input[data-row]")];
      expect(boxes.length === 2 && boxes.every(box => !box.disabled && !box.checked) &&
        [extra, map].every(id => boxes.some(box => box.dataset.row === String(id))) &&
        ui<HTMLButtonElement>("writer-preview").disabled && ui("writer-request").hidden);
      await click(`#writer-dialog input[data-row="${row}"]`);
      await click("#writer-preview");
      paths("included", [list.rows[row].path]);
      paths("kept", mixed ? ["guide.md"] : ["guide.md", "map.txt"]);
      paths("excluded", [mixed ? "extra.txt" : "map.txt", "메모.txt"]);
      const patch = text("#writer-details .preview-patch");
      expect(!dialog.querySelector(".preview-message") && !patch.includes("guide.md") &&
        !patch.includes(mixed ? "extra.txt" : "map.txt") && !patch.normalize("NFC").includes("메모.txt"));
      if (mixed) {
        paths("overwrite", ["map.txt"]);
        expect(text("#writer-status").includes("second macOS confirmation") &&
          patch.includes("-staged\n+working\n") && !patch.includes("-base\n"));
      } else expect(patch.includes("-old\n+new\n") && !dialog.querySelector(".preview-overwrite"));
      phase = "stage trial cancellation";
      await click("#writer-request");
      expect(text("#writer-status").includes("cancelled") && !text("#writer-details") &&
        !text("#writer-record") && ui("writer-request").hidden && ui<HTMLButtonElement>("writer-request").disabled &&
        boxes.every(box => !box.checked) && ui<HTMLButtonElement>("writer-preview").disabled);
      await click("#writer-close");
      expect(!dialog.hasAttribute("open"));
    }
    await click("#hide-changes");
    expect(!await checkHistory());
    phase = "stage trial retained";
    expect(state().target === atlas.id && state().viewing === garden.id &&
      sameMembers(state().tabs, [atlas.id, garden.id]) && !app.draft && ui("show-draft").hidden &&
      JSON.stringify(app.evidence()) === JSON.stringify(reading));
    return { ok: true, writer: true, stageTrial: profile, cancelled: 2, retained: true, emptyHistory: true };
  }

  async function exercise() {
    if (app.info.stage_trial) return exerciseTrial(app.info.stage_trial);
    expect(app.info.check && !app.info.practice && !app.info.secondary && app.info.workspace_writer &&
      app.info.workspace_changes && !app.info.sample_changes && app.manager?.visible &&
      app.draft && app.changes && !state().entries.length);
    phase = "register two families";
    const atlas = await register("Atlas");
    const garden = await register("Garden");
    expect(atlas.family !== garden.family && atlas.path !== garden.path);
    phase = "pin and save draft";
    await click(`button[data-open="${atlas.id}"]`);
    const head = app.history.head;
    expect(head && state().target === atlas.id && state().viewing === atlas.id);
    await click("#show-draft");
    const field = control<HTMLTextAreaElement>("#draft-message");
    expect(!field.readOnly && !field.value);
    field.value = message;
    field.dispatchEvent(new Event("input", { bubbles: true }));
    await click("#draft-save");
    expect(text("#draft-status") === "Saved locally");
    await click("#draft-close");

    phase = "view other log and inspect pin";
    await click("#manager-toggle");
    await click(`button[data-open="${garden.id}"]`);
    const reading = app.evidence();
    expect(state().target === atlas.id && state().viewing === garden.id &&
      reading.repo === garden.id && reading.active && reading.snapshot);
    if (await checkHistory()) {
      const after = app.evidence();
      expect(state().target === atlas.id && state().viewing === garden.id &&
        sameMembers(state().tabs, [atlas.id, garden.id]) && after.active === reading.active &&
        after.snapshot === reading.snapshot && JSON.stringify(after.selected) === JSON.stringify(reading.selected));
      return {ok:true, writer:true, history:true, committed:true, pending:true, notApplied:true,
        superseded:true, retained:true, cancelledRead:true};
    }
    await click("#show-changes");
    const row = control('.changes-file[title^="map.txt · Both"]').dataset.row;
    expect(row && text(".changes-target").includes(head) && text(".changes-count") === "4 / 4");
    await review("stage", atlas, head, row);
    await review("commit", atlas, head, row);

    phase = "preserve pin, draft and viewing";
    await click("#hide-changes");
    expect(!await checkHistory());
    await click("#show-draft");
    expect(text(".draft-target").includes("Atlas") && text("#draft-status") === "Saved locally" &&
      control<HTMLTextAreaElement>("#draft-message").value === message);
    await click("#draft-close");
    const after = app.evidence();
    expect(state().target === atlas.id && state().viewing === garden.id &&
      sameMembers(state().tabs, [atlas.id, garden.id]) && after.repo === reading.repo &&
      after.snapshot === reading.snapshot && after.active === reading.active &&
      JSON.stringify(after.selected) === JSON.stringify(reading.selected));
    return { ok: true, writer: true, stage: true, commit: true, cancelled: 2, retained: true, emptyHistory:true };
  }

  const result = await exercise().catch(() => ({ ok: false, reason: phase }));
  await window.sg.report(JSON.stringify(result));
}
