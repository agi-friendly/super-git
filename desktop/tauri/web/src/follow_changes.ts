// The live list and the floating viewer own separate native tickets.
// Replacing this list must never revoke a comparison in the pinned viewer.
type FollowRequest =
  | { kind: "follow"; rows: SelectedPosition[] }
  | { kind: "followdiff"; ticket: string; row: number }
  | { kind: "followstats"; ticket: string; parent: 1 | null };
type FollowStatistics = {
  kind: "stats"; commit: string; parent: string | null;
  rows: {id: number; added: number | null; removed: number | null}[];
};
type FollowReply = SelectedReply | FollowStatistics;

function followCounts(report: SelectedReport, reply: FollowStatistics): FollowCounts {
  const [commit] = report.selected;
  if (report.selected.length !== 1 || reply.commit !== commit.commit || reply.parent !== commit.parent ||
      reply.rows.length !== report.rows.length) throw Error();
  const valid = (n: number | null) => n === null || (Number.isSafeInteger(n) && n >= 0);
  const counts = new Map<number, {added:number|null; removed:number|null}>();
  for (const {id, added, removed} of reply.rows) {
    if (!Number.isInteger(id) || report.rows[id]?.id !== id || counts.has(id) ||
        !valid(added) || !valid(removed) || ((added === null) !== (removed === null))) throw Error();
    counts.set(id, {added, removed});
  }
  return counts;
}

function sameFollow(a: SelectedCapture, b: SelectedCapture) {
  return a.repo === b.repo && a.scope === b.scope && a.snapshot === b.snapshot &&
    a.commits.length === b.commits.length && a.commits.every((row, i) => row === b.commits[i] &&
      a.positions[i].offset === b.positions[i].offset && a.positions[i].row === b.positions[i].row);
}

function followComparison(report: SelectedReport, row: SelectedPath, diff: SelectedDiff, ordinary = false) {
  if (!selectedDiffMatches(report, row, diff, ordinary)) throw Error();
  const body = selectedNode("div");
  if (report.selected.some(c => c.parent_count > 1)) {
    body.append(selectedNode("small", "Merge comparisons use parent 1. "));
  }
  if (diff.kind === "accumulated") {
    const title = diff.selected.length === 1 ? "Commit diff" : "Accumulated Diff";
    body.append(selectedNode("strong", diff.no_net_changes ? "No changes" : title),
      selectedNode("code", (diff.base ?? "Empty tree") + " → " + diff.revision));
    if (diff.no_net_changes) body.append(selectedNode("p", "This path changed and returned to its starting version."));
    else body.append(selectedPatch(diff.text));
  } else {
    body.append(selectedNode("strong", "By Commit"), selectedNode("span", " · " + diff.reason));
    const remaining = { rows: 8000 };
    for (const edge of diff.edges) {
      body.append(selectedNode("code", (edge.parent ?? "Empty tree") + " → " + edge.commit),
        selectedPatch(edge.text, remaining));
    }
  }
  return body;
}

class FollowChanges {
  private readonly root = selectedNode("section", "", "follow-changes");
  private readonly status = selectedNode("span", "", "follow-status");
  private readonly list = selectedNode("div", "", "follow-paths");
  private readonly diff = selectedNode("div", "", "follow-diff");
  private readonly open = selectedAction("Open in separate viewer", "follow-open", () => {
    if (this.capture && this.current(this.capture)) this.pin();
  });
  private readonly retry = selectedAction("Retry", "follow-retry", () => {
    this.clear();
    this.refresh();
  });
  private readonly confirm = selectedAction("Count vs parent 1", "follow-parent", () => this.statistics(1));
  private readonly back = selectedAction("Back to files", "follow-back", () => this.returnToList());
  private readonly modes = new Map<SelectedLayout, HTMLButtonElement>();
  private readonly paths = new FollowPaths(this.list, id => { this.active = id; }, id => this.compare(id));
  private mode: SelectedLayout = "tree";
  private active: number | null = null;
  private paused = false;
  private capture?: SelectedCapture;
  private files?: {ticket: string; report: SelectedReport};
  private counts: FollowCounts | null = null;
  private request?: AbortController;
  private pending = Promise.resolve();

  constructor(private readonly log: LogHistory, private readonly canCount: boolean,
              private readonly pin: () => void) {
    const group = selectedNode("div", "", "follow-controls");
    group.setAttribute("role", "group");
    group.setAttribute("aria-label", "Changed files view");
    for (const mode of ["tree", "list", "table"] as const) {
      const button = selectedAction(mode[0].toUpperCase() + mode.slice(1), "follow-" + mode, () => {
        if (this.mode === mode && this.diff.hidden) return;
        this.mode = mode;
        this.returnToList();
      });
      this.modes.set(mode, button);
      group.append(button);
    }
    this.status.setAttribute("role", "status");
    const note = selectedNode("div", "", "follow-note");
    note.append(this.status, this.confirm, this.retry);
    group.prepend(selectedNode("strong", "Changed files"), this.back);
    group.append(this.open);
    this.list.setAttribute("aria-label", "Files in current selection");
    this.diff.tabIndex = 0;
    this.root.setAttribute("aria-label", "Changed files in the current log selection");
    this.root.append(group, note, this.list, this.diff);
    const details = ui("details");
    const strip = selectedNode("div", "", "follow-strip");
    details.before(strip);
    strip.append(details, this.root);
    this.clear();
    this.markMode();
  }

  pause() {
    this.paused = true;
    this.clear();
  }

  resume() {
    this.paused = false;
    this.refresh();
  }

  refresh() {
    if (this.paused) return;
    // An adjacent page keeps the displayed row grants. Do not discard an
    // open comparison or recount lines while the same rows remain selected.
    if (this.log.paging && this.capture && this.current(this.capture)) {
      this.open.disabled = true;
      return;
    }
    const next = selectedCapture(this.log, 1);
    if (next && this.capture && sameFollow(this.capture, next)) {
      this.open.disabled = false;
      return;
    }
    this.clear();
    if (!next) {
      const h = this.log;
      this.note(h.busy ? "Reading history…" : h.error ? "Reload the log to view changed files." :
        h.shallow ? "File comparison needs complete local history." :
        h.selected.size > 32 ? "Select up to 32 commits." : "Select a commit.");
      return;
    }
    this.capture = next;
    this.open.disabled = false;
    this.root.dataset.state = "loading";
    this.root.dataset.commits = next.commits.map(row => row.sha).join(",");
    this.note("Checking changed paths…");
    const signal = this.start();
    this.pending = this.read(next, signal);
  }

  // Probes wait for the actual request including a lazily requested table.
  async settled() {
    let work;
    do {
      work = this.pending;
      await work;
    } while (work !== this.pending);
  }

  private current(expected: SelectedCapture) {
    return !this.paused && this.capture === expected && this.log.repo === expected.repo &&
      this.log.snapshot === expected.snapshot && this.log.scope === expected.scope &&
      !this.log.error && (!this.log.busy || this.log.paging) && this.log.selected.size === expected.commits.length &&
      expected.commits.every(row => this.log.selected.has(row.sha));
  }

  private note(text: string) {
    this.status.textContent = this.status.title = text;
  }

  private start() {
    this.request?.abort();
    this.request = new AbortController();
    return this.request.signal;
  }

  private clear() {
    this.request?.abort();
    this.request = undefined;
    if (this.capture) void window.sg.closeFollow().catch(() => {});
    this.capture = this.files = undefined;
    this.active = this.counts = null;
    this.root.dataset.state = "empty";
    delete this.root.dataset.commits;
    this.open.disabled = true;
    this.retry.hidden = this.confirm.hidden = true;
    this.paths.clear();
    this.hideDiff();
    this.note("");
  }

  private async read(capture: SelectedCapture, signal: AbortSignal) {
    // Let a held arrow key finish moving before spending a local worker.
    await new Promise<void>(resolve => window.setTimeout(resolve, 140));
    if (signal.aborted || !this.current(capture)) return;
    try {
      const result = await window.sg.followFiles({kind:"follow", rows:capture.positions}, signal);
      if (signal.aborted || !this.current(capture)) return;
      if (result.kind !== "files" || !result.ticket || !selectedMatches(capture, result.report) ||
          result.report.rows.some((path, i) => path.id !== i || path.source !== capture.repo.id)) throw Error();
      this.files = result;
      this.root.dataset.state = "ready";
      this.render();
    } catch {
      if (signal.aborted || !this.current(capture)) return;
      this.root.dataset.state = "error";
      this.note("Changed files unavailable. Retry or reload this log.");
      this.retry.hidden = false;
    }
  }

  private markMode() {
    for (const [mode, button] of this.modes) button.setAttribute("aria-pressed", String(this.mode === mode));
  }

  private render() {
    if (!this.files) return;
    const report = this.files.report;
    const single = report.selected.length === 1;
    this.confirm.hidden = true;
    this.paths.render(report, this.mode, this.active, this.counts);
    const n = report.rows.length;
    const source = single ? report.selected[0].commit.slice(0, 10) : report.selected.length + " commits";
    const merge = report.selected.some(c => c.parent_count > 1);
    this.note(source + " · " + n + (n === 1 ? " path" : " paths") +
      (merge ? " · First parent" : "") + (n ? " · Double-click a file to compare" : ""));
    if (this.mode !== "table" || !single || !n) return;
    if (!this.canCount) {
      this.note("Path and status only. Open Space Manager for line counts.");
    } else if (this.counts) {
      this.note("Lines vs " + (report.selected[0].parent ? "parent 1" : "empty tree") + " · — unavailable");
    } else if (merge) {
      this.confirm.hidden = false;
      this.note("First-parent paths. Choose a parent in Details for other comparisons.");
    } else this.statistics(null);
  }

  private statistics(parent: 1 | null) {
    if (!this.files || !this.capture || !this.canCount || this.mode !== "table" ||
        this.files.report.selected.length !== 1 || !this.current(this.capture)) return;
    const {ticket, report} = this.files;
    const capture = this.capture;
    const signal = this.start();
    this.confirm.hidden = true;
    this.note("Reading line counts…");
    this.pending = window.sg.followFiles({kind:"followstats", ticket, parent}, signal).then(result => {
      if (signal.aborted || !this.current(capture)) return;
      if (result.kind !== "stats") throw Error();
      this.counts = followCounts(report, result);
      this.render();
    }).catch(() => {
      if (signal.aborted || !this.current(capture)) return;
      this.note("Counts unavailable. Retry or reload this log.");
      this.retry.hidden = false;
    });
  }

  private hideDiff() {
    this.diff.hidden = this.back.hidden = true;
    this.diff.replaceChildren();
    delete this.diff.dataset.state;
    this.list.hidden = false;
  }

  private returnToList() {
    this.markMode();
    if (!this.files) return;
    this.request?.abort();
    this.hideDiff();
    this.retry.hidden = true;
    this.render();
  }

  private compare(id: number) {
    if (!this.files || !this.capture || !this.current(this.capture)) return;
    const capture = this.capture;
    const {ticket, report} = this.files;
    const row = report.rows[id];
    if (!row || row.id !== id) return;
    const signal = this.start();
    this.retry.hidden = this.confirm.hidden = this.list.hidden = true;
    this.back.hidden = this.diff.hidden = false;
    this.diff.dataset.state = "loading";
    this.diff.replaceChildren();
    this.note(row.label + " · Reading comparison…");
    this.pending = window.sg.followFiles({kind:"followdiff", ticket, row:id}, signal).then(result => {
      if (signal.aborted || !this.current(capture)) return;
      if (result.kind !== "diff") throw Error();
      this.diff.replaceChildren(followComparison(report, row, result.diff));
      this.diff.dataset.state = result.diff.kind === "accumulated" && result.diff.no_net_changes ?
        "same" : result.diff.kind;
      this.note(row.label);
    }).catch(() => {
      if (signal.aborted || !this.current(capture)) return;
      this.diff.dataset.state = "error";
      this.note("Comparison unavailable. Go back or retry this selection.");
      this.retry.hidden = false;
    });
  }
}
