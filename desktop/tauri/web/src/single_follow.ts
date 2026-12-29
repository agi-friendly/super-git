// The ordinary reader follows one authorized row. The selection trial has
// its own native union tickets and must never receive this panel's requests.
interface SingleCapture {
  repo: Repository;
  identity: string;
  scope: string;
  snapshot: string;
  head: string | null;
  branch: string | null;
  commit: Commit;
  offset: number;
  row: number;
}

function singleReport(capture: SingleCapture, files: SingleFilesReply["files"]): SelectedReport {
  const { repo, commit } = capture;
  const kinds = new Map([["A", "added"], ["D", "deleted"], ["M", "modified"], ["T", "type_changed"]]);
  const seen = new Set<string>();
  if (!Array.isArray(files) || files.length > 4096) throw Error();
  return {
    sources: [{source:repo.id, name:changeLabel(repo.name), path:commit.sha}],
    selected: [{source:repo.id, commit:commit.sha, parent:commit.parents[0] ?? null,
      parent_count:commit.parents.length, parent_number:commit.parents.length ? 1 : null}],
    rows: files.map(({ path, status }, id) => {
      const kind = kinds.get(status);
      if (!kind || !path || path.includes("\0") || seen.has(path)) throw Error();
      seen.add(path);
      // Escaping is for presentation only. Opening Details still uses the
      // original file position, exact path and status in the native order.
      const label = changeLabel(path);
      return { source:repo.id, id, label, parts:label.split("/"), changes:[{ selected:0, kind, counterpart:null }] };
    }),
  };
}

class SingleFollow {
  private readonly root = selectedNode("section", "", "follow-changes");
  private readonly status = selectedNode("span", "", "follow-status");
  private readonly paths = new FollowPaths(selectedNode("div", "", "follow-paths"),
    id => { this.active = id; }, id => this.compare(id));
  private readonly modes = new Map<SelectedLayout, HTMLButtonElement>();
  private readonly open = selectedAction("Open in separate viewer", "follow-open", () => {
    if (this.ready()) this.pin();
  });
  private readonly count = selectedAction("Count patch lines", "follow-count", () => this.readCounts());
  private readonly retry = selectedAction("Retry file list", "follow-retry", () => {
    this.clear();
    this.refresh();
  });
  private mode: SelectedLayout = "tree";
  private active: number | null = null;
  private capture?: SingleCapture;
  private list?: { files: SingleFilesReply["files"]; report: SelectedReport };
  private counts: FollowCounts | null = null;
  private paused = false;
  private request?: AbortController;
  private pending = Promise.resolve();

  constructor(private readonly log: LogHistory, private readonly pin: () => void,
              private readonly openFile: (sha:string, index:number, path:string, status:string) => void) {
    const controls = selectedNode("div", "", "follow-controls");
    controls.setAttribute("role", "group");
    controls.setAttribute("aria-label", "Changed files view");
    controls.append(selectedNode("strong", "Changed files"));
    for (const mode of ["tree", "list", "table"] as const) {
      const button = selectedAction(mode[0].toUpperCase() + mode.slice(1), "follow-" + mode, () => {
        if (!this.ready()) return;
        if (this.mode !== mode) {
          this.request?.abort();
          this.mode = mode;
          this.render();
        }
        // Keeping Table selected across commits is a layout preference.
        // Only a fresh click on Table or Count can request a patch.
        if (mode === "table") this.readCounts();
      });
      this.modes.set(mode, button);
      controls.append(button);
    }
    controls.append(this.open);
    this.status.setAttribute("role", "status");
    const note = selectedNode("div", "", "follow-note");
    note.append(this.status, this.count, this.retry);
    this.paths.root.setAttribute("aria-label", "Changed files in the selected commit");
    this.root.setAttribute("aria-label", "Changed files");
    this.root.append(controls, note, this.paths.root);
    const strip = selectedNode("div", "", "follow-strip"), details = ui("details");
    details.before(strip);
    strip.append(details, this.root);
    this.clear();
  }

  pause() {
    this.paused = true;
    this.clear();
  }

  resume() {
    this.paused = false;
    this.refresh();
  }

  private current(c: SingleCapture) {
    const h = this.log;
    return this.capture === c && !this.paused && !h.error && !h.shallow && (!h.busy || h.paging) &&
      h.repo === c.repo && h.repo.available && h.repo.identity === c.identity &&
      h.scope === c.scope && h.snapshot === c.snapshot && h.head === c.head && h.branch === c.branch &&
      h.rows[h.active] === c.commit &&
      h.offset + h.active === c.offset + c.row && h.selected.size === 1 && h.selected.has(c.commit.sha);
  }

  private ready() {
    return !!this.capture && !!this.list && !this.log.busy && this.current(this.capture);
  }

  private controls() {
    const enabled = this.ready();
    this.open.disabled = !enabled;
    this.count.disabled = !enabled;
    for (const [mode, button] of this.modes) {
      button.disabled = !enabled;
      button.setAttribute("aria-pressed", String(this.mode === mode));
    }
  }

  private note(message: string) {
    this.status.textContent = this.status.title = message;
  }

  private clear() {
    this.request?.abort();
    this.request = undefined;
    this.capture = undefined;
    this.list = undefined;
    this.counts = this.active = null;
    this.paths.clear();
    this.retry.hidden = this.count.hidden = true;
    this.root.dataset.state = "empty";
    delete this.root.dataset.commits;
    this.controls();
    this.note("");
  }

  refresh() {
    const h = this.log;
    if (this.paused) return;
    if (this.capture && this.current(this.capture)) {
      this.controls();
      return;
    }
    this.clear();
    const commit = h.rows[h.active];
    if (!h.repo?.available || !h.snapshot || h.busy || h.error || h.shallow ||
        !commit || h.selected.size !== 1 || !h.selected.has(commit.sha)) {
      this.note(h.busy ? "Reading history…" : h.error ? "Reload the log to view changed files." :
        h.shallow ? "File comparison needs complete local history." : "Select one commit.");
      return;
    }
    const absolute = h.offset + h.active, row = absolute % 100;
    this.capture = {repo:h.repo, identity:h.repo.identity, scope:h.scope, snapshot:h.snapshot,
      branch:h.branch, head:h.head, commit, offset:absolute - row, row};
    this.root.dataset.state = "loading";
    this.root.dataset.commits = commit.sha;
    this.note("Checking changed paths…");
    this.request = new AbortController();
    this.pending = this.read(this.capture, false, this.request.signal);
  }

  async settled() {
    await this.pending;
  }

  private compare(id: number) {
    const file = this.list?.files[id];
    if (this.capture && file && this.ready()) {
      this.openFile(this.capture.commit.sha, id, file.path, file.status);
    }
  }

  private render() {
    if (!this.list || !this.capture) return;
    this.controls();
    const { commit } = this.capture;
    const n = this.list.files.length;
    this.paths.render(this.list.report, this.mode, this.active, this.counts);
    const table = this.mode === "table" && n > 0;
    this.count.hidden = !table || !!this.counts;
    const basis = commit.parents.length ? "Parent 1" : "Empty tree";
    if (table && this.counts) this.note("Patch lines · " + basis + " · — unknown");
    else this.note(commit.sha.slice(0, 10) + " · " + n + (n === 1 ? " path" : " paths") +
      " · " + basis + (n ? " · Double-click a file to compare" : ""));
  }

  private readCounts() {
    if (this.mode !== "table" || !this.ready() || !this.capture || !this.list?.files.length ||
        this.counts || this.count.hidden) return;
    this.count.hidden = true;
    this.note("Reading patch lines…");
    this.request = new AbortController();
    this.pending = this.read(this.capture, true, this.request.signal);
  }

  private async read(c: SingleCapture, counts: boolean, signal: AbortSignal) {
    // Coalesce held arrow keys without delaying explicit Table actions.
    if (!counts) await new Promise<void>(resolve => window.setTimeout(resolve, 170));
    if (signal.aborted || !this.current(c)) return;
    try {
      const result = await window.sg.singleFiles({offset:c.offset, row:c.row, counts}, signal);
      if (signal.aborted || !this.current(c)) return;
      if (result.sha !== c.commit.sha || result.parents.length !== c.commit.parents.length ||
          result.parents.some((parent, i) => parent !== c.commit.parents[i])) throw Error();
      if (counts) {
        // A second read can only decorate the same exact ordered file list.
        const files = this.list?.files;
        if (!files || typeof result.patch !== "string" || result.files.length !== files.length ||
            result.files.some((f,i) => f.path !== files[i].path || f.status !== files[i].status)) throw Error();
        const lines = displayedPatchCounts({files, patch:result.patch});
        if (lines.length !== files.length) throw Error();
        this.counts = new Map(lines.map((line, id) => [id, line]));
      } else {
        if (result.patch !== null) throw Error();
        this.list = {files:result.files, report:singleReport(c, result.files)};
      }
      this.root.dataset.state = "ready";
      this.render();
    } catch {
      if (signal.aborted || !this.current(c)) return;
      this.clear();
      // A failed row stays failed until Retry or a real selection change.
      this.capture = c;
      this.root.dataset.state = "error";
      this.root.dataset.commits = c.commit.sha;
      this.retry.hidden = false;
      this.note(counts ? "Patch lines unavailable. Retry the file list or reload the log." :
        "Changed files unavailable. Retry or reload the log.");
    }
  }
}
