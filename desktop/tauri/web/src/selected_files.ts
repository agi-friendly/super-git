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

function selectedCapture(h: LogHistory, minimum: 1 | 2 = 2): SelectedCapture | null {
  if (!h.repo || h.busy || h.error || h.shallow || !h.snapshot || h.selected.size < minimum || h.selected.size > 32) {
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
  onPreviewClose?: () => void;
  beforeButtonOpen?: () => void;
  buttonOpened?: () => void;
  matchesPreview(selection: LogSelection) {
    const source = this.source;
    return !!this.ticket && !!source && this.sameHistory(source) &&
      source.repo === selection.repo && source.commits.length === selection.rows.length &&
      source.commits.every((commit, i) => selection.rows[i] === commit);
  }
  private source?: SelectedCapture & { opening: SelectedOpening };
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

  get isOpen(): boolean { return !!this.source; }

  openFromLog(momentary: boolean): void {
    if (!this.isOpen) this.open(momentary ? "momentary" : "pinned");
  }

  refresh() {
    const h = this.log;
    // Space previews follow the live selection only while held. Published
    // pinned panels remain independent of navigation in this same history.
    const source = this.source;
    if (source && (!this.sameHistory(source) ||
        ((this.job || source.opening === "momentary") && !this.sameSelection(source)))) {
      return this.close();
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
    const wasOpen = !!this.source;
    this.job?.abort();
    this.job = this.source = undefined;
    this.ticket = "";
    this.notice.textContent = "";
    void window.sg.closeSelected().catch(() => {});
    if (wasOpen) this.onPreviewClose?.();
  }

  close(): void {
    this.panel.close();
    if (this.source) this.dismiss();
    this.notice.textContent = "";
    this.refresh();
  }

  private toggle() {
    if (this.job) return this.close();
    this.beforeButtonOpen?.();
    this.open("button");
  }

  private open(opening: SelectedOpening) {
    const capture = selectedCapture(this.log);
    if (!capture) return;
    this.close();
    this.source = {...capture, opening};
    const job = this.job = new AbortController();
    this.refresh();
    this.pending = this.load(capture, job, opening);
  }

  private async load(capture: SelectedCapture, job: AbortController, opening: SelectedOpening) {
    try {
      const result = await window.sg.selectedFiles({kind:"inspect", rows:capture.positions}, job.signal);
      if (this.job !== job) return;
      if (!this.sameHistory(capture) || !this.sameSelection(capture)) return this.close();
      if (result.kind !== "files" || !result.ticket || !selectedMatches(capture, result.report)) throw Error();
      this.ticket = result.ticket;
      // A pending button request can outlive focus, including a new IME
      // composition in Find. Publish the same pin without moving the caret.
      const keepFocus = opening === "button" && document.activeElement !== this.button;
      this.panel.show(result.report, keepFocus ? "pinned" : opening);
      if (opening === "button") this.buttonOpened?.();
    } catch {
      if (this.job === job) {
        this.close();
        if (opening !== "momentary" && this.sameHistory(capture) && this.sameSelection(capture)) {
          this.notice.textContent = "Unavailable · reload or select fewer commits";
        }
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
    if (!ticket || !this.source || this.source.opening === "momentary" || !this.sameHistory(this.source)) throw Error();
    const reply = await window.sg.selectedFiles({kind:"diff", ticket, row}, signal);
    if (signal.aborted || reply.kind !== "diff" || ticket !== this.ticket ||
        !this.source || !this.sameHistory(this.source)) throw Error();
    return reply.diff;
  }
}
