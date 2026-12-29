function managerStage(name: string): void {
  if (typeof window === "undefined") return;
  (window as Window & { __managerStage?: (name: string) => void }).__managerStage?.(name);
}

// ManagerPractice --check drives the bundled controls inside the hidden
// webview. Reuse its isolated profile on the second process launch.
async function runManagerChecks(app: LogApp): Promise<void> {
  let stage = "manager launch";

  function expect(ok: unknown): asserts ok {
    if (!ok) throw new Error();
  }

  function state(): WorkspaceSnapshot {
    expect(app.workspace);
    return app.workspace;
  }

  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const element = document.querySelector<T>(selector);
    expect(element && !element.matches(":disabled") && !element.closest("[hidden],[inert]"));
    return element;
  }

  async function click(selector: string) {
    control(selector).click();
    await app.settled();
  }

  async function shortcut(code: string, shiftKey = false) {
    app.grid.dispatchEvent(new KeyboardEvent("keydown", {
      code, shiftKey, ctrlKey: true, bubbles: true, cancelable: true,
    }));
    await app.settled();
  }

  function input(selector: string, text: string) {
    const field = control<HTMLInputElement>(selector);
    field.value = text;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function tabKey(key: string, options: KeyboardEventInit = {}) {
    const event = new KeyboardEvent("keydown", { key, code: key, bubbles: true, cancelable: true, ...options });
    control("#tab-search").dispatchEvent(event);
    return event.defaultPrevented;
  }

  function candidates() {
    const rows = [...document.querySelectorAll<HTMLInputElement>("input[data-candidate]:enabled")];
    expect(rows.every(row => !row.checked));
    return rows.map(row => row.dataset.candidate!);
  }

  async function approve(count: number) {
    const choices = candidates();
    expect(choices.length === count && ui<HTMLButtonElement>("manager-register").disabled);
    for (const id of choices) await click(`input[data-candidate="${id}"]`);
    await click("#manager-register");
    expect(!state().tabs.length && state().viewing === null && state().target === null);
  }

  async function register() {
    managerStage("first-launch");
    stage = "direct folder preview";
    expect(app.manager?.visible && !state().entries.length);
    await click("#manager-add");
    await approve(1);
    expect(state().entries.length === 1);
    managerStage("direct-cancel");
    stage = "cancel direct family";
    await click("#manager-add");
    const direct = candidates();
    expect(direct.length === 3);
    await click(`input[data-candidate="${direct[0]}"]`);
    await click("#manager-cancel");
    expect(state().entries.length === 1 && !state().tabs.length);
    if (document.getElementById("manager-scan")) {
      managerStage("parent-cancel");
      stage = "cancel parent preview";
      await click("#manager-scan");
      const choices = candidates();
      expect(choices.length === 5);
      await click(`input[data-candidate="${choices[0]}"]`);
      await click("#manager-cancel");
      expect(state().entries.length === 1 && !state().roots.length);

      managerStage("parent-register");
      stage = "parent selection";
      await click("#manager-scan");
      await approve(5);
      expect(state().roots.length === 1 && state().entries.length === 6);
      managerStage("parent-rescan");
      stage = "duplicate rescan";
      await click("#manager-rescan");
      expect(candidates().length === 0);
      await click("#manager-cancel");
    } else {
      // The hidden check must not open an OS permission dialog. A marker
      // result is never selectable for registration, even in Practice.
      managerStage("finder-search");
      stage = "Windows metadata-only search";
      await click("#manager-find");
      expect(document.querySelectorAll("[data-review-direct]").length === 6);
      expect(!document.querySelector("#manager-register, input[data-candidate], #manager-select-all"));
      expect(document.getElementById("manager")?.textContent?.includes("Direct review required"));
      await click("#manager-cancel");
      expect(state().entries.length === 1 && !state().roots.length && !state().tabs.length);
      // Separate exact picks still register a primary and a linked checkout.
      managerStage("primary-register");
      stage = "direct primary selection";
      await click("#manager-add");
      await approve(2);
      managerStage("linked-register");
      stage = "direct linked selection";
      await click("#manager-add");
      await approve(3);
      expect(state().entries.length === 6 && !state().roots.length);
    }
  }

  function families() {
    const entries = state().entries;
    expect(entries.length === 6 && entries.every(row => row.available && row.path));
    const map = entries.find(row => row.name === "Map 1k");
    const [one, two, three] = [1, 2, 3].map(n => entries.find(row => row.branch === "review-" + n));
    expect(map?.main && one && two && three && !one.main && !two.main && !three.main);
    const north = entries.find(row => row.main && row.family === one.family);
    const south = entries.find(row => row.main && row.family === three.family);
    expect(north && south && north.name === south.name && north.path !== south.path);
    expect(new Set([map.family, north.family, south.family]).size === 3 && two.family === one.family);
    return [map, north, south, one, two, three];
  }

  function work(repo: number, target: number, index = 0) {
    const h = app.history;
    expect(!app.manager?.visible && state().viewing === repo && state().target === target);
    expect(!h.busy && !app.evidence().error && ui("failure").hidden && h.repo?.id === repo && h.head);
    const row = control("#row-" + index);
    const sha = app.row(index)?.sha;
    expect(sha && row.dataset.sha === sha && row.getAttribute("aria-selected") === "true");
    expect(h.active + h.offset === index && h.selected.has(sha) && ui("sha").textContent === sha);
    expect(control(`button[data-repo="${repo}"]`).getAttribute("aria-current") === "true");
    return { id: repo, head: h.head, branch: h.branch };
  }

  async function switchTo(space: WorkspaceSpace) {
    const select = control<HTMLSelectElement>("#tab-space");
    select.value = space.id;
    expect(select.value === space.id);
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await app.settled();
    expect(state().active === space.id && sameMembers(state().tabs, space.members));
  }

  function position(map: number) {
    work(map, map, 995);
    const point = app.evidence();
    expect(point.active && point.first >= 900 && point.first <= 995);
    return { sha: point.active, first: point.first, pixel: point.pixel };
  }

  function checkHeads(ids: number[], restart: boolean) {
    stage = "worktree HEADs · ordinary Manager only";
    expect(app.info.worktree_heads === (!app.info.selected_files && !app.info.manager_branches));
    if (!app.info.worktree_heads) {
      expect(!document.querySelector("#manager-heads, #worktree-heads"));
      return null;
    }
    const [map, north, , one, two] = ids;
    const before = JSON.stringify([state(), app.evidence(), app.draft?.isOpen]);
    const trigger = control("#manager-heads");
    trigger.click();
    const dialog = control("#worktree-heads[open]");
    const visible = () => [...dialog.querySelectorAll<HTMLTableRowElement>("tbody tr[data-id]")];
    const sort = (key: string) => control('#worktree-heads button[data-sort="' + key + '"]');
    expect(document.activeElement === control("#worktree-heads-search") &&
      visible().length === ids.length && ui("worktree-heads-count").textContent === "6 of 6");

    // Check the actual displayed cells and detail panel. Return only an
    // index into the fixture's two known subjects, never a subject or path.
    const subjects = ["[001000] Map 1k · Adjust the west shore route 37", "Start the garden"];
    const observed = ids.map((id, index) => {
      stage = "worktree HEADs · checkout " + index;
      const entry = state().entries.find(item => item.id === id);
      const row = visible().find(item => item.dataset.id === String(id));
      expect(entry?.path && row);
      const [name, branch, head, subject, date, working] = row.cells;
      expect(name.querySelector("span")?.textContent === (entry.alias || entry.name) &&
        name.title === entry.path && working.textContent === "Unknown (not checked)");
      row.click();
      expect(row.getAttribute("aria-selected") === "true" &&
        ui("worktree-heads-path").textContent === entry.path && ui("worktree-heads-sha").textContent === head.title &&
        ui("worktree-heads-subject").textContent === subject.textContent);
      // A saved reading is not a fresh HEAD observation. Only Map was
      // read on restart, at row 995 rather than at its current tip.
      if (restart && id !== map) {
        expect(!entry.checkedHead && row.dataset.state === "unchecked" && branch.textContent === "Not checked" &&
          head.title === "—" && subject.textContent === "—" && date.textContent === "Unknown");
        return { id, checked: false };
      }
      expect(row.dataset.state === "checked" && head.textContent === head.title.slice(0, 12));
      if (restart) expect(head.title === app.history.head && head.title !== app.evidence().active);
      else expect(entry.checkedHead?.sha === head.title && entry.checkedHead.branch === branch.textContent);
      return { id, checked: true, sha: head.title, branch: branch.textContent,
        utc: date.textContent, subjectIndex: subjects.indexOf(subject.textContent!) };
    });

    if (!restart) {
      stage = "worktree HEADs · order";
      const names = () => visible().map(row => row.cells[0].querySelector("span")!.textContent!);
      const compare = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
      const ordered = [...names()].sort(compare.compare);
      expect(JSON.stringify(names()) === JSON.stringify(ordered));
      sort("name").click();
      expect(sort("name").closest("th")?.getAttribute("aria-sort") === "descending" &&
        JSON.stringify(names()) === JSON.stringify(ordered.reverse()));
      for (const direction of ["descending", "ascending"]) {
        sort("date").click();
        const dates = visible().map(row => row.cells[4].textContent!);
        const sorted = [...dates].sort();
        if (direction === "descending") sorted.reverse();
        expect(sort("date").closest("th")?.getAttribute("aria-sort") === direction &&
          new Set(dates).size === 2 && JSON.stringify(dates) === JSON.stringify(sorted));
      }
      stage = "worktree HEADs · independent same-SHA entries";
      input("#worktree-heads-search", "기록 하나".normalize("NFD"));
      expect(visible().length === 1 && visible()[0].dataset.id === String(one));
      input("#worktree-heads-search", "REVIEW-2");
      expect(visible().length === 1 && visible()[0].dataset.id === String(two));
      input("#worktree-heads-search", observed[3].sha!);
      const matches = visible().map(row => Number(row.dataset.id));
      expect(matches.length === 3 && [north, one, two].every(id => matches.includes(id)));
      input("#worktree-heads-search", "west shore route");
      expect(visible().length === 1 && visible()[0].dataset.id === String(map));
    }
    stage = "worktree HEADs · unchanged Work";
    control("#worktree-heads-close").click();
    expect(document.activeElement === trigger && !dialog.matches("[open]") &&
      before === JSON.stringify([state(), app.evidence(), app.draft?.isOpen]));
    return observed;
  }

  async function exercise() {
    managerStage("manager-start");
    expect(app.info.check && !app.info.secondary && app.manager);
    await app.settled();
    const restart = state().entries.length > 0;
    if (restart) managerStage("restart");
    if (!restart) await register();
    stage = "checkout families";
    const rows = families();
    const ids = rows.map(row => row.id);
    const [map, north, south, one, two, three] = ids;
    const day = [map, north, south, one, three, two];
    const pair = [three, one];
    const opened = [];
    const contexts: CheckedFileContext[] = [];
    let fileStatistics = null;
    let splitInspection = null;
    let linkedHeads = null;
    let worktreeHeads = null;
    let refreshedHeads = null;

    if (!restart) {
      managerStage("family-search");
      stage = "search folded family";
      const fold = `button[data-collapse="${rows[1].family}"]`;
      await click(fold);
      expect(!document.querySelector(`button[data-open="${one}"]`));
      input("#manager-search", "기록 하나".normalize("NFD"));
      control(`button[data-open="${one}"]`);
      input("#manager-search", "");
      await click(fold);
      managerStage("family-favorites");
      stage = "family favorites";
      const star = (id: number) => control(`button[data-star="${id}"]`);
      const mainX = star(north).getBoundingClientRect().left;
      expect([map, south].every(id => Math.abs(star(id).getBoundingClientRect().left - mainX) <= 1));
      expect(document.querySelectorAll("[data-star]").length === 3);
      await click(`button[data-star="${north}"]`);
      expect(star(north).getAttribute("aria-pressed") === "true" && star(south).getAttribute("aria-pressed") === "false");
      for (const id of [one, two, three]) {
        const row = control(`[data-entry="${id}"]`);
        expect(!row.querySelector('[data-star], [aria-label*="Favorites"]'));
        const parent = id === three ? south : north;
        expect(control(`[data-entry="${id}"] .mgr-caption`).getBoundingClientRect().left >
          control(`[data-entry="${parent}"] .mgr-caption`).getBoundingClientRect().left);
      }
      await click('button[data-browse="favorites"]');
      const favorites = [...document.querySelectorAll<HTMLElement>("[data-entry]")].map(row => Number(row.dataset.entry));
      expect(favorites.length === 3 && [north, one, two].every(id => favorites.includes(id)));
      await click('button[data-browse="all"]');

      for (const id of ids) {
        managerStage("open-tab");
        stage = "open checkout " + opened.length;
        if (id === north) {
          await click("#tab-add");
          expect(!app.manager.visible && control("#tab-search") === document.activeElement);
          await click("#tab-manager");
          expect(app.manager.visible);
        }
        if (id === one) {
          stage = "tab chooser · composition and exact linked checkout";
          await shortcut("KeyT");
          const field = control("#tab-search");
          field.dispatchEvent(new Event("compositionstart"));
          input("#tab-search", "기록 하나".normalize("NFD"));
          field.dispatchEvent(new Event("compositionend"));
          expect(tabKey("f", { code: "KeyF", ctrlKey: true }) && tabKey("Enter"));
          expect(control("#tab-search") === field && state().viewing === south);
          expect(document.querySelectorAll('#tab-choices [role="option"]').length === 1);
          expect(control("#tab-choice-" + one).textContent?.includes("review-1"));
          field.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", code: "Enter" }));
          expect(tabKey("Enter"));
          await app.settled();
        } else {
          if (!app.manager.visible) await click("#manager-toggle");
          await click(`button[data-open="${id}"]`);
        }
        opened.push(work(id, map));
        if (id === two) {
          stage = "combined linked worktrees";
          await click("#manager-toggle");
          await click('button[data-browse="tabs"]');
          await click(`button[data-pin="${one}"]`);
          await click("#manager-toggle");
          work(two, one);
          linkedHeads = await checkLinkedHeads(app, two, one);
          await click("#manager-toggle");
          await click(`button[data-pin="${map}"]`);
          expect(state().target === map && state().viewing === two);
          await click('button[data-browse="all"]');
        }
        if (id === north && app.info.file_statistics) {
          managerStage("file-statistics");
          stage = "changed files";
          try {
            fileStatistics = await checkFileStatistics(app, contexts);
          } catch (error) {
            if (error instanceof Error && error.message.startsWith("Statistics ")) stage = error.message;
            throw error;
          }
          work(id, map);
        }
        if (id === north && supportsActionPalette(app.info)) {
          managerStage("revision");
          stage = "split file comparisons";
          splitInspection = await checkSplitInspection(app);
          work(id, map);
        }
      }
      expect(sameMembers(state().tabs, ids));
      expect(control(`button[data-repo="${north}"]`).textContent !== control(`button[data-repo="${south}"]`).textContent);
      managerStage("pin-order-tabs");
      stage = "pin and order tabs";
      await click("#manager-toggle");
      worktreeHeads = checkHeads(ids, false);
      await click('button[data-browse="tabs"]');
      if (worktreeHeads) {
        control("#manager-heads").click();
        expect(ui("worktree-heads-count").textContent === "6 of 6");
        control("#worktree-heads-close").click();
      } else expect(!document.querySelector("#manager-heads"));
      stage = "pin and order tabs";
      expect(document.querySelectorAll("[data-star]").length === 3);
      await click(`button[data-pin="${one}"]`);
      expect(state().target === one && state().viewing === three);
      await click(`button[data-pin="${map}"]`);
      await click(`button[data-move-tab-up="${three}"]`);
      expect(state().target === map && state().viewing === three && sameMembers(state().tabs, day));

      managerStage("save-tabs");
      stage = "save tabs";
      await click("#manager-save-tabs");
      input("dialog[open] #manager-space-name", "Field day");
      await click("dialog[open] #manager-confirm");
      expect(state().spaces.length === 1 && state().active === state().spaces[0].id);
      managerStage("space-order");
      stage = "filtered member order";
      await click("#manager-new-space");
      input("#manager-space-name", "공유 검토");
      input("#manager-search", "review-1");
      await click(`input[data-member="${one}"]`);
      input("#manager-search", "review-3");
      await click(`input[data-member="${three}"]`);
      await click(`button[data-move-member-up="${three}"]`);
      await click("#manager-save");
      expect(state().spaces.length === 2 && sameMembers(state().spaces[1].members, pair));
      await click(`button[data-move-space-up="${state().spaces[1].id}"]`);
      expect(sameMembers(state().tabs, day) && state().viewing === three && state().target === map);

      managerStage("tab-shortcuts");
      stage = "keyboard tab order";
      await click("#manager-toggle");
      await shortcut("Digit6");
      work(two, map);
      await shortcut("Digit9");
      work(two, map);
      await shortcut("Digit1");
      work(map, map);
      managerStage("oldest");
      stage = "distant reading point";
      await click("#oldest");
      await click("#row-995");
    }

    stage = restart ? "restore workspace" : "saved layout";
    const [both, all] = state().spaces;
    expect(state().spaces.length === 2 && both.name === "공유 검토" && all.name === "Field day");
    expect(sameMembers(both.members, pair) && sameMembers(all.members, day));
    expect(state().entries.every(row => row.starred === [north, one, two].includes(row.id)));
    expect(state().active === all.id && sameMembers(state().tabs, day));
    const reading = position(map);
    if (restart && app.info.worktree_heads) {
      await click("#manager-toggle");
      worktreeHeads = checkHeads(ids, true);
      // Explicit catalog verification can supply full IDs without reading
      // a single sibling log. No reading hint can supply a commit date.
      stage = "worktree HEADs · explicit refresh";
      const revision = state().revision;
      await click("#manager-refresh");
      expect(state().revision === revision);
      control("#manager-heads").click();
      refreshedHeads = ids.map(id => {
        const tr = control<HTMLTableRowElement>('#worktree-heads tr[data-id="' + id + '"]');
        expect(tr.dataset.state === "checked" && tr.cells[5].textContent === "Unknown (not checked)");
        if (id !== map) expect(tr.cells[3].textContent === "—" && tr.cells[4].textContent === "Unknown");
        return tr.cells[2].title;
      });
      control("#worktree-heads-close").click();
      await click("#manager-toggle");
      expect(JSON.stringify(position(map)) === JSON.stringify(reading));
    }
    stage = "bookmark save, restore and verified row";
    const bookmark = await checkBookmark(app, restart, false);
    if (app.info.selected_files) {
      // Check the opt-in Manager after restoring a distant page, not only
      // the stand-alone log where every launch starts at the newest row.
      managerStage("saved-space-key");
      stage = "Space on saved reading";
      expect(app.quickLook && app.selectedFiles);
      app.grid.focus({preventScroll:true});
      const tap = () => {
        for (const type of ["keydown", "keyup"]) {
          expect(document.activeElement === app.grid);
          app.grid.dispatchEvent(new KeyboardEvent(type, {
            key:" ", code:"Space", bubbles:true, cancelable:true,
          }));
        }
      };
      tap();
      await Promise.resolve();
      await app.revision.settled();
      await app.quickLook.settled();
      const dialog = ui<HTMLDialogElement>("revision-view");
      expect(dialog.open && dialog.dataset.space === "pinned" &&
        ui("revision-source").textContent?.endsWith(reading.sha) && !ui("revision-alert").textContent);
      tap();
      const after = position(map);
      expect(!dialog.open && after.sha === reading.sha && after.first === reading.first &&
        Math.abs(after.pixel - reading.pixel) * devicePixelRatio <= 1);
    }
    managerStage("chooser-cancel");
    stage = "tab chooser · same names, cancellation and current reading";
    await click("#tab-add");
    expect(!document.querySelector("#tab-choices [data-star]"));
    input("#tab-search", "Garden");
    const gardens = [...document.querySelectorAll<HTMLElement>('#tab-choices [role="option"]')];
    // Linked entries share their family's name. The checkout path, not
    // the number of text hits, distinguishes siblings and same-name clones.
    for (const row of rows.slice(1)) {
      expect(control("#tab-choice-" + row.id).textContent?.includes(row.path!));
    }
    expect(tabKey("ArrowDown"));
    expect(control("#tab-search").getAttribute("aria-activedescendant") === gardens[1].id);
    expect(tabKey("Escape") && !document.querySelector("#tab-chooser[open]"));
    expect(position(map).sha === reading.sha);
    await shortcut("KeyT");
    await click("#tab-choice-" + map);
    expect(position(map).sha === reading.sha && sameMembers(state().tabs, day));
    managerStage("outside-target");
    stage = "view outside target";
    await switchTo(both);
    work(restart ? one : three, map);
    expect(ui("pinned").textContent?.includes("Outside tabs"));
    if (!restart) await click(`button[data-repo="${one}"]`);
    work(one, map);
    stage = "bookmark outside target";
    await checkBookmark(app, restart, true);
    stage = "action palette outside target";
    if (!app.info.selected_files && !app.info.manager_branches) {
      checkActionPalette(app, "workspace");
      stage = "context preview outside target";
      checkContextPreview(app);
    } else expect(ui("find-action").hidden);
    stage = "combined history";
    let combinedHeads;
    try { combinedHeads = await checkCombined(app); } catch (error) {
      if (error instanceof Error && error.message.startsWith("Combined check failed")) stage = error.message;
      throw error;
    }
    managerStage("background-close");
    stage = "temporary background close";
    await click(`button[data-close="${three}"]`);
    work(one, map);
    expect(sameMembers(state().tabs, [one]) && sameMembers(state().spaces[0].members, pair));
    managerStage("reopen-tab");
    stage = "reopen closed tab";
    await shortcut("KeyT", true);
    work(three, map);
    expect(sameMembers(state().tabs, pair));
    managerStage("chooser-reuse");
    stage = "tab chooser · reuse open tab outside target";
    await click("#tab-add");
    input("#tab-search", "REVIEW-1");
    await click("#tab-choice-" + one);
    work(one, map);
    expect(sameMembers(state().tabs, pair) && sameMembers(state().spaces[0].members, pair));
    managerStage("return-reading");
    stage = "return to saved reading";
    await switchTo(all);
    const restored = position(map);
    expect(restored.sha === reading.sha && restored.first === reading.first &&
      Math.abs(restored.pixel - reading.pixel) * devicePixelRatio <= 1);
    stage = "revision window";
    try {
      managerStage("tracking");
      stage = "family tracking";
      await checkTracking(app, restart);
      managerStage("ref-picker");
      stage = "local refs";
      await checkRefPicker(app, restart);
      managerStage("columns");
      await checkColumns(app);
      managerStage("revision");
      await checkRevision(app, restart, contexts);
      stage = "pinned changes";
      if (app.info.sample_changes) managerStage("changes");
      if (app.info.sample_changes) await checkChanges(app);
      managerStage("draft");
      await checkDraft(app, restart);
      stage = "file review";
      if (app.info.sample_changes) managerStage("file-review");
      if (app.info.sample_changes) await checkPreview(app);
      managerStage("linked-work");
      stage = "linked work";
      expect(app.links);
      await checkLinks(app, app.links, restart);
      managerStage("overview");
      stage = "overview";
      await checkOverview(app);
      managerStage("signals");
      stage = "signals";
      await checkSignals(app, restart);
    } catch (error) {
      if (error instanceof Error && /^(tracking |Preview check failed|overview |refs |column |revision |Changes check failed|Draft check failed|signals |links )/.test(error.message)) stage = error.message;
      throw error;
    }
    stage = "branches";
    const branches = app.info.manager_branches ? await checkManagerBranches(app).catch(error => {
      if (error instanceof Error && error.message.startsWith("branches ")) stage = error.message;
      throw error;
    }) : undefined;
    const saved = state();
    return {
      ok: true, tracking: app.info.native_signals, preview: app.info.sample_changes, overview: true, refs: true, linked: true, combined: true, signals: true, checkpoint: app.info.native_signals, columns: true, drafts: true, revision: true, changes: app.info.sample_changes, restart, ids, opened, reading, roots: saved.roots.length,
      branches, bookmark, combinedHeads, linkedHeads, worktreeHeads, refreshedHeads, contexts, patchPreview: app.info.patch_export,
      fileStatistics, splitInspection, tabChooser: true,
      selectedFiles: app.info.selected_files && app.selectedFiles !== null && app.quickLook !== null,
      tabs: saved.tabs, spaces: saved.spaces.map(space => space.members),
      viewing: saved.viewing, target: saved.target,
    };
  }

  const result = await exercise().catch(error => ({
    ok: false, reason: error instanceof PatchReaderCheck ? error.message : stage,
  }));
  await window.sg.report(JSON.stringify(result));
}
