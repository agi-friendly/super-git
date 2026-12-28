// The native side re-resolves these positions through the private page
// tickets. SHA and scope are kept here only to reject stale display results.
interface SelectedPosition { offset: number; row: number }
type SelectedRequest =
  | { kind: "inspect"; rows: SelectedPosition[] }
  | { kind: "diff"; ticket: string; row: number };
type SelectedReply =
  | { kind: "files"; report: SelectedReport; ticket: string }
  | { kind: "diff"; diff: SelectedDiff };

interface SelectedCapture {
  repo: Repository;
  snapshot: string;
  scope: string;
  commits: Commit[];
  positions: SelectedPosition[];
}

function selectedCapture(h: LogHistory): SelectedCapture | null {
  if (!h.repo || h.busy || h.error || h.shallow || !h.snapshot || h.selected.size < 2 || h.selected.size > 32) {
    return null;
  }
  const commits: Commit[] = [];
  const positions: SelectedPosition[] = [];
  h.rows.forEach((commit, index) => {
    if (!h.selected.has(commit.sha)) return;
    const absolute = h.offset + index;
    const row = absolute % 100;
    positions.push({offset: absolute - row, row});
    commits.push(commit);
  });
  if (positions.length !== h.selected.size) return null;
  return {repo:h.repo, scope:h.scope, snapshot:h.snapshot, commits, positions};
}

function selectedMatches(capture: SelectedCapture, report: SelectedReport) {
  return report.sources.length === 1 && report.sources[0].source === capture.repo.id &&
    report.selected.length === capture.commits.length && report.selected.every((c, index) => {
      const row = capture.commits[index];
      return c.source === capture.repo.id && c.commit === row.sha && c.parent === (row.parents[0] ?? null) &&
        c.parent_count === row.parents.length && c.parent_number === (row.parents.length ? 1 : null);
    });
}

class SelectedFiles {
  private ticket = "";
  private source?: SelectedCapture;
  private job?: AbortController;
  private readonly button = revisionButton("Selected Files…", () => this.toggle(), "selected-open");
  private readonly notice = revisionNode("span", "", "selected-notice");
  private readonly panel = new SelectedPanel(() => this.dismiss(), (row, signal) => this.readDiff(row, signal));
  pending = Promise.resolve();

  constructor(private readonly log: LogHistory) {
    ui("revision-files").after(this.button);
    this.notice.setAttribute("role", "status");
    ui("revision-controls").append(this.notice);
    this.refresh();
  }

  refresh() {
    const h = this.log;
    // Once shown, the panel stays pinned while browsing the same history.
    // Only an in-flight selection follows changes to the selected rows.
    if (this.source && (!this.sameHistory(this.source) || (this.job && !this.sameSelection(this.source)))) {
      this.close();
    }
    const multi = h.selected.size > 1;
    this.button.hidden = !multi;
    ui("revision-files").hidden = multi;
    this.button.disabled = !this.job && (!multi || !!h.error || h.busy || h.shallow || h.selected.size > 32);
    this.button.textContent = this.job ? "Cancel Selected Files" : "Selected Files…";
    this.button.title = h.selected.size > 32 ? "Choose up to 32 commits" :
      h.shallow ? "A complete local parent history is required" :
      "Show files touched by the selected commits against their first parents";
    if (!multi) this.notice.textContent = "";
  }

  private sameHistory(c: SelectedCapture) {
    return this.log.repo === c.repo && this.log.scope === c.scope &&
      this.log.snapshot === c.snapshot && !this.log.error;
  }

  private sameSelection(c: SelectedCapture) {
    return this.log.selected.size === c.commits.length && c.commits.every(row => this.log.selected.has(row.sha));
  }

  private dismiss() {
    this.job?.abort();
    this.job = this.source = undefined;
    this.ticket = "";
    this.notice.textContent = "";
    void window.sg.closeSelected().catch(() => {});
  }

  close() {
    this.panel.close();
    if (this.source) this.dismiss();
    this.refresh();
  }

  private toggle() {
    if (this.job) return this.close();
    const capture = selectedCapture(this.log);
    if (!capture) return;
    this.close();
    this.source = capture;
    const job = this.job = new AbortController();
    this.refresh();
    this.pending = this.load(capture, job);
  }

  private async load(capture: SelectedCapture, job: AbortController) {
    try {
      const result = await window.sg.selectedFiles({kind:"inspect", rows:capture.positions}, job.signal);
      if (this.job !== job || !this.sameHistory(capture) || !this.sameSelection(capture)) return;
      if (result.kind !== "files" || !result.ticket || !selectedMatches(capture, result.report)) throw Error();
      this.ticket = result.ticket;
      this.panel.show(result.report);
    } catch {
      if (this.job === job) {
        this.dismiss();
        this.notice.textContent = "Unavailable · reload or select fewer commits";
        this.refresh();
      }
    } finally {
      if (this.job === job) {
        this.job = undefined;
        this.refresh();
      }
    }
  }

  private async readDiff(row: number, signal: AbortSignal) {
    const ticket = this.ticket;
    if (!ticket || !this.source || !this.sameHistory(this.source)) throw Error();
    const reply = await window.sg.selectedFiles({kind:"diff", ticket, row}, signal);
    if (signal.aborted || reply.kind !== "diff" || ticket !== this.ticket ||
        !this.source || !this.sameHistory(this.source)) throw Error();
    return reply.diff;
  }
}
