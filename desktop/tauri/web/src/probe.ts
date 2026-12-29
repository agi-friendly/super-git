// Only the native --check Practice launch runs this. Use real controls and the
// normal reader, with DOM events confined to the hidden webview. No OS input.
async function runChecks(app: LogApp): Promise<void> {
  const h = app.history;
  const firstReadyMs = Math.round(performance.now());
  let stage = "initial log";

  function expect(ok: unknown): asserts ok {
    if (!ok) throw new Error();
  }

  function tab(id: number) {
    const button = ui("repos").querySelector<HTMLButtonElement>(`button[data-repo="${id}"]`);
    expect(button);
    button.click();
  }

  async function ready() {
    await app.settled();
    expect(!h.busy && !app.evidence().error && ui("failure").hidden);
  }

  function row(index: number) {
    const item = ui("row-" + index);
    expect(item && item.dataset.sha === app.row(index)?.sha && item.querySelector("svg circle"));
    return item;
  }

  function active(index: number) {
    const commit = app.row(index);
    expect(commit && /^[a-f0-9]{40}$/.test(commit.sha));
    expect(h.offset + h.active === index && h.selected.has(commit.sha));
    expect(ui("sha").textContent === commit.sha && ui("subject").textContent === commit.subject);
    expect(ui("parents").textContent === (commit.parents.join("\n") || "None"));
    expect(row(index).getAttribute("aria-selected") === "true");
    return commit;
  }

  function scroll(top: number) {
    app.scroll.scrollTop = top;
    // A hidden webview need not deliver animation frames or a native scroll.
    app.scroll.dispatchEvent(new Event("scroll"));
  }

  function key(target: HTMLElement, key: string, options: KeyboardEventInit = {}) {
    target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...options }));
  }

  function input(value: string) {
    app.search.value = value;
    app.search.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function compose() {
    key(app.grid, "f", { ctrlKey: true, code: "KeyF" });
    expect(document.activeElement === app.search);
    app.search.dispatchEvent(new CompositionEvent("compositionstart"));
    input("한글 검색".normalize("NFD"));
    key(app.search, "Enter", { isComposing: true });
    expect(document.activeElement === app.search && app.evidence().matches === null);
    app.search.dispatchEvent(new CompositionEvent("compositionend"));
    key(app.search, "Enter");
    expect(document.activeElement === app.search && app.evidence().matches === 0);
    app.search.dispatchEvent(new KeyboardEvent("keyup", { key: "Enter", code: "Enter" }));
    key(app.search, "Enter");
    expect(document.activeElement === app.grid);
  }

  async function scope(name: string) {
    app.scope.value = name;
    expect(!app.scope.disabled && app.scope.value === name);
    app.scope.dispatchEvent(new Event("change"));
    await ready();
    expect(h.scope === name && app.scope.value === name);
    return active(0).sha;
  }

  // The extra remote tip leaves just one row on the last All Commits
  // page. A wheel gesture must work even when no scroll event is possible.
  async function checkShortPage(repo: number, size: number, remote: string, root: string) {
    stage = "all oldest " + repo;
    ui("oldest").click();
    await ready();
    const last = app.evidence();
    expect(last.scope === "ALL" && last.total === size + 1 && last.loaded === 1 &&
      last.offset === size && app.scroll.scrollTop === 0 && active(size).sha === root);
    stage = "all wheel " + repo;
    app.scroll.dispatchEvent(new WheelEvent("wheel", { deltaY: -90, bubbles: true, cancelable: true }));
    await ready();
    const previous = app.evidence();
    expect(previous.loaded === 101 && previous.offset === size - 100 && previous.snapshot === last.snapshot);
    expect(active(size).sha === root && previous.selected.length === 1 && h.hasPrevious);
    const bottom = app.scroll.scrollHeight - app.scroll.clientHeight;
    expect(Math.abs(app.scroll.scrollTop - bottom) <= 1);
    const revision = h.revision;
    app.scroll.dispatchEvent(new Event("scroll"));
    expect(h.revision === revision && !h.busy);
    const previousTop = app.row(previous.offset)?.sha;
    expect(previousTop);
    stage = "all newest " + repo;
    if (repo === 0) key(app.grid, "ArrowUp", { metaKey: true });
    else ui("newest").click();
    await ready();
    const newest = active(0).sha;
    expect(newest === remote && h.snapshot === last.snapshot && app.scroll.scrollTop === 0);
    return {
      total: last.total, last: last.active, tailRows: last.loaded, wheelRows: previous.loaded,
      previousOffset: previous.offset, previousTop, selected: previous.active, newest,
    };
  }

  async function sample(repo: number, size: number) {
    stage = "open " + repo;
    const start = performance.now();
    if (repo) tab(repo);
    await ready();
    const head = active(0).sha;
    const openMs = repo ? Math.round(performance.now() - start) : firstReadyMs;
    expect(h.repo?.id === repo && h.scope === "HEAD" && h.head === head && h.rows.length === 100);
    expect(row(0).querySelector(".ref.head") && app.scroll.clientHeight > 0);
    const snapshot = h.snapshot;
    stage = "literal text " + repo;
    row(7).click();
    const literal = active(7).subject;
    expect(literal.includes("<script>") && row(7).querySelector(".summary")?.textContent === literal);
    expect(!row(7).querySelector("script,b") && !ui("subject").childElementCount);
    if (!app.info.selected_files) checkContextPreview(app);
    row(0).click();

    stage = "page seam " + repo;
    scroll(app.scroll.scrollHeight - app.scroll.clientHeight - 7);
    expect(h.busy);
    row(99).dispatchEvent(new MouseEvent("click", { bubbles: true, ctrlKey: true }));
    const merge = active(99);
    const before = app.evidence();
    expect(before.selected.length === 2 && before.selected.includes(head));
    await ready();
    const after = app.evidence();
    expect(after.loaded === 200 && after.first === before.first && after.pixel === before.pixel);
    expect(equalIds(after.selected, before.selected) && active(99).parents.length === 2);
    const next = app.row(100);
    expect(next && merge.parents.includes(next.sha));
    const lanes = h.graph[99].parents;
    expect(h.graph[100].node === lanes[merge.parents.indexOf(next.sha)]);
    expect(row(99).querySelectorAll("svg path").length >= 2 && row(100).querySelector("svg path"));
    const edge = { sha: merge.sha, parents: merge.parents, next: next.sha, nextParents: next.parents, lanes };

    stage = "local reference comparison " + repo;
    checkLoadedRefs(app);
    stage = "multi-selection action palette " + repo;
    const actions = app.info.selected_files ? null : checkActionPalette(app, "multi");
    stage = "context preview " + repo;
    const context = app.info.selected_files ? null : checkContextPreview(app);
    const multi = size === 100000 ? await checkMultiBoundary(app, name => { stage = name; }) : null;
    stage = "oldest " + repo;
    scroll(2107);
    const saved = app.evidence();
    const topSha = app.row(saved.first)?.sha;
    const jumped = performance.now();
    if (repo === 0) key(app.grid, "ArrowDown", { metaKey: true });
    else key(app.grid, "End");
    await ready();
    const oldest = active(size - 1);
    const oldestMs = Math.round(performance.now() - jumped);
    expect(h.total === size && h.offset === size - 100 && !oldest.parents.length);
    if (repo === 0) {
      stage = "file lines and history";
      await checkInvestigation(app, oldest.sha);
      stage = "standalone root file context";
      ui("revision-details").click();
      await app.revision.settled();
      const observed: CheckedFileContext[] = [];
      checkFileContext(app, ["map.txt"], observed);
      if (!app.info.selected_files) {
        expect(observed.length === 1 && observed[0].commit === oldest.sha && observed[0].base === null &&
          observed[0].files.length === 1 && observed[0].files[0].status === "A");
      }
      ui("revision-close").click();
      expect(active(size - 1).sha === oldest.sha);
    }
    stage = "previous " + repo;
    const started = performance.now();
    scroll(7);
    // At fractional Windows DPI, WebView2 quantizes the requested scroll
    // position to physical pixels. Preserve the actual measured viewport.
    const beforePrevious = app.evidence();
    const previousTop = app.row(size - 100)?.sha;
    await ready();
    const previousMs = Math.round(performance.now() - started);
    const previousOffset = h.offset;
    const previous = app.evidence();
    const dpi = window.devicePixelRatio;
    expect(Number.isFinite(dpi) && dpi > 0 &&
      Math.abs(beforePrevious.pixel - 7) * dpi <= 1 &&
      Math.abs(previous.pixel - beforePrevious.pixel) * dpi <= 1 &&
      previousTop && beforePrevious.offset === size - 100 && beforePrevious.loaded === 100 &&
      previousOffset === size - 200 && previous.loaded === 200 && previous.active === oldest.sha &&
      previous.active === beforePrevious.active && equalIds(previous.selected, beforePrevious.selected) &&
      previous.snapshot === beforePrevious.snapshot &&
      previous.first === size - 100 && previous.first === beforePrevious.first &&
      app.row(previous.first)?.sha === previousTop);
    stage = "key during automatic prepend " + repo;
    const crossing = performance.now();
    scroll(7);
    expect(h.paging);
    const revision = h.revision;
    row(size - 200).click();
    key(app.grid, "ArrowUp", { shiftKey: true });
    key(app.grid, "ArrowUp", { shiftKey: true, repeat: true });
    await ready();
    const crossingMs = Math.round(performance.now() - crossing);
    const moved = active(size - 201);
    const view = app.evidence();
    expect(h.revision === revision && view.snapshot === snapshot && view.offset === size - 300 &&
      view.loaded === 300 && view.selected.length === 2 && view.selected.includes(moved.sha) &&
      view.selected[1] === app.row(size - 200)?.sha && document.activeElement === app.grid &&
      Math.abs(app.scroll.scrollTop - 99 * 30) * dpi <= 1);
    const boundary = { sha: moved.sha, parents: moved.parents, selected: view.selected, crossingMs, previousMs };

    stage = "return " + repo;
    ui("back").click();
    await ready();
    const restored = app.evidence();
    expect(topSha && restored.first === saved.first && restored.pixel === saved.pixel && app.row(restored.first)?.sha === topSha);
    expect(restored.active === merge.sha && equalIds(restored.selected, before.selected) && h.snapshot === snapshot);

    stage = "composition " + repo;
    compose();
    stage = "normalized search " + repo;
    ui("more").click();
    await ready();
    const hit = active(237);
    expect(hit.subject.includes("한글 검색") && app.evidence().matches === 1);
    input("한글 검색");
    expect(active(237).sha === hit.sha);
    input(next.sha);
    expect(active(100).sha === next.sha);
    input(hit.author);
    expect(app.evidence().matches && h.rows[h.active].author === hit.author);
    input("refs/tags/review-v1");
    expect(active(0).sha === head);

    stage = "search action palette " + repo;
    if (!app.info.selected_files) checkActionPalette(app, "search");
    stage = "references " + repo;
    const remote = await scope("refs/remotes/origin/main");
    expect(remote !== head && h.head === head && active(0).parents[0] === head);
    checkLoadedRefs(app);
    expect(await scope("ALL") === remote);
    const all = await checkShortPage(repo, size, remote, oldest.sha);
    stage = "tag and head " + repo;
    const tag = await scope("refs/tags/review-v1");
    expect(h.refs.some(r => r.name === "refs/tags/review-v1" && r.tip === tag && r.object !== tag));
    expect(tag === head && await scope("refs/heads/main") === head && await scope("HEAD") === head);
    return {
      repo, head, edge, actions, context, multi, last: oldest.sha, lastParents: oldest.parents, total: size, previousOffset,
      selected: restored.selected, topSha, previousTop, boundary, first: saved.first, pixel: saved.pixel, returnFirst: restored.first,
      returnPixel: restored.pixel, querySha: hit.sha, queryIndex: 237, remote, tag, all, openMs, oldestMs,
    };
  }

  async function exercise() {
    expect(!app.info.bookmarks && !app.bookmarks && !ui("bookmark-save") && !ui("bookmark-list"));
    expect(app.info.practice && app.info.check && app.info.repos.length === 3 &&
      !app.info.patch_export && !app.info.direct_finder);
    await ready();
    expect(active(0).sha === app.info.repos[0].head);
    if (app.info.secondary) {
      stage = "independent selection";
      expect(!app.info.single_files && !app.singleFollow && !ui("follow-changes"));
      expect(!app.info.multi_files && !app.ordinarySelected && !ui("selected-open"));
      tab(1);
      await ready();
      const head = active(0).sha;
      row(5).click();
      const chosen = active(5).sha;
      checkLoadedRefs(app);
      expect(h.repo?.id === 1 && h.selected.size === 1 && head === app.info.repos[1].head);
      stage = "secondary action palette";
      const actions = checkActionPalette(app, "refs");
      stage = "secondary context preview";
      const context = checkContextPreview(app);
      return { ok: true, firstReadyMs, repo: 1, head, actions, context, selected: [chosen], index: 5 };
    }
    stage = "new window";
    ui("second").click();
    await ready();
    const samples = [];
    for (const [index, size] of [1000, 10000, 100000].entries()) samples.push(await sample(index, size));
    stage = "cancel and switch";
    ui("oldest").click();
    const canceled = app.action;
    expect(h.busy && !ui("cancel").hidden);
    ui("cancel").click();
    expect(!h.busy && active(0).sha === samples[2].head);
    stage = "cancel selected viewer on switch";
    const viewer = app.ordinarySelected;
    expect(viewer && app.singleFollow);
    row(1).dispatchEvent(new MouseEvent("click", {bubbles:true, ctrlKey:true}));
    ui("selected-open").click();
    expect(viewer.isOpen && ui("selected-open").textContent === "Cancel Selected Files");
    const previous = viewer.pending;
    tab(1);
    const superseded = app.action;
    tab(0);
    await Promise.all([canceled, superseded, previous, app.settled()]);
    await ready();
    expect(h.repo?.id === 0 && active(0).sha === samples[0].head && h.selected.size === 1);
    await app.singleFollow.settled();
    expect(!viewer.isOpen && ui("selected-panel").hidden && !ui("selected-notice").textContent &&
      ui("follow-changes").dataset.commits === samples[0].head && ui("follow-changes").dataset.state === "ready");
    stage = "single changed files";
    const single = await checkSingleSelection(app, name => { stage = name; });
    expect(active(0).sha === samples[0].head && h.selected.size === 1);
    return { ok: true, firstReadyMs, samples, canceled: true, literal: true, simulatedIme: true, single };
  }

  // Never include a commit message, an error from IPC or a path in the proof.
  const result = await exercise().catch(error => ({
    ok: false, reason: error instanceof PatchReaderCheck ? error.message : stage,
  }));
  await window.sg.report(JSON.stringify(result));
}
