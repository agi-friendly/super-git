// Keep the graph and the witnesses with the rows they describe. In particular,
// an older window cannot be prepended using a guessed empty graph frontier.
interface LogChunk {
  offset: number;
  rows: Commit[];
  graph: GraphRow[];
  before: string[];
  after: string[];
  next: number | null;
  nextSha: string | null;
  nextParents: string[] | null;
}

interface LogBookmark {
  chunks: LogChunk[];
  selected: Set<string>;
  active: number;
  anchor: number;
  top: number;
}

interface ForwardScan {
  query: string;
  start: number;
  tail: LogChunk;
}

type LogAction = "open" | "next" | "previous" | "oldest" | "newest" | "find";

interface RestoreStep {
  request: ReadRequest;
  join: "open" | "next" | "previous";
}

function equalIds(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((sha, i) => sha === b[i]);
}

function checkSeam(left: LogChunk, right: LogChunk) {
  const first = right.rows[0];
  if (!first || left.next !== right.offset || left.nextSha !== first.sha ||
      !left.nextParents || !equalIds(left.nextParents, first.parents) ||
      !equalIds(left.after, right.before)) {
    throw new Error("The history boundary changed. Reload the log.");
  }
}

function logChunk(page: Page, earlier: LogChunk | undefined): LogChunk {
  const before = page.lanes ?? earlier?.after;
  if (!before || (page.offset === 0 && before.length)) {
    throw new Error("Missing or invalid graph boundary. Reload the log.");
  }
  const after = before.slice();
  const graph = graphFrontier(page.commits, after);
  if (page.next === null && after.length) {
    throw new Error("Local history ended with unresolved parents. Reload the log.");
  }
  return {
    offset: page.offset, rows: page.commits, graph, before, after,
    next: page.next, nextSha: page.next_sha, nextParents: page.next_parents,
  };
}

function verifiedWindow(action: LogAction, chunks: LogChunk[], page: Page): LogChunk[] {
  const maxPages = 10;
  const forward = action === "next" || action === "find";
  const tail = chunks[chunks.length - 1];
  const chunk = logChunk(page, forward ? tail : undefined);
  let joined = [chunk];
  if (forward) {
    checkSeam(tail, chunk);
    joined = [...chunks, chunk];
  } else if (action === "previous") {
    checkSeam(chunk, chunks[0]);
    joined = [chunk, ...chunks];
  }

  // Check the new boundary before evicting anything the user is reading.
  const seen = new Set<string>();
  for (const part of joined) {
    for (const row of part.rows) {
      if (seen.has(row.sha)) throw new Error("A commit was repeated. Reload the log.");
      seen.add(row.sha);
    }
  }
  const next = joined[joined.length - 1].nextSha;
  if (next && seen.has(next)) throw new Error("The log continuation repeats a commit. Reload the log.");
  return forward ? joined.slice(-maxPages) : joined.slice(0, maxPages);
}

// Search keys are disposable. Original ref names, display strings and exact
// object IDs always come from the native reader, including on scope changes.
function logSearchKey(text: string): string {
  return text.normalize("NFC").toLowerCase();
}

class LogHistory {
  private static readonly searchPages = 10;
  private static readonly rowHeight = 30;
  private generation = 0;
  private action: LogAction | null = null;
  private chunks: LogChunk[] = [];
  private bookmark: LogBookmark | null = null;
  private resume: ForwardScan | null = null;
  private anchor = -1;
  private boundaryMove?: {
    from: number;
    sha: string;
    delta: number;
    range: boolean;
    focused: () => boolean;
  };
  private labels = new Map<string, string[]>();

  repo: Repository | null = null;
  scope = "HEAD";
  snapshot = "";
  head: string | null = null;
  branch: string | null = null;
  rows: Commit[] = [];
  graph: GraphRow[] = [];
  refs: Reference[] = [];
  total: number | null = null;
  shallow = false;
  selected = new Set<string>();
  active = -1;
  error = "";
  message = "";

  constructor(
    private change: (top?: number) => void,
    private getScrollTop: () => number,
    private viewportHeight: () => number = () => 0,
  ) {}

  private get tail() { return this.chunks[this.chunks.length - 1]; }
  get revision() { return this.generation; }
  get busy() { return this.action !== null; }
  get paging() { return this.action === "next" || this.action === "previous"; }
  get offset() { return this.chunks[0]?.offset ?? 0; }
  get hasNext() { return this.tail?.next != null; }
  get hasPrevious() { return this.offset > 0; }
  get canReturn() { return this.bookmark !== null; }

  closeLog() {
    this.stop();
    this.repo = null;
    this.scope = "HEAD";
    this.snapshot = "";
    this.head = this.branch = null;
    this.refs = [];
    this.total = null;
    this.labels.clear();
    this.shallow = false;
    this.bookmark = this.resume = null;
    this.error = this.message = "";
    this.display([]);
    this.choose(-1);
    this.change(0);
  }

  async open(repo: Repository, scope = "HEAD", reading?: WorkspaceReading | null,
             observed?: (page: Page) => void) {
    this.stop();
    this.repo = repo;
    this.scope = scope;
    this.snapshot = "";
    this.head = this.branch = null;
    this.total = null;
    this.shallow = false;
    this.refs = [];
    this.labels.clear();
    this.bookmark = this.resume = null;
    this.display([]);
    this.choose(-1);
    this.message = this.error = "";
    if (!repo.available) {
      this.error = repo.reason || "This repository is unavailable.";
      this.change(0);
      return;
    }
    await this.load("open", "", reading, observed);
  }

  async next() {
    if (!this.busy && this.hasNext) await this.load("next");
  }

  async previous() {
    if (!this.busy && this.hasPrevious) await this.load("previous");
  }

  // A wheel or scroll may already own the page read when the key arrives.
  // Coalesce repeats into one step on this read only, never queue more pages.
  crossBoundary(delta: number, range: boolean, focused: () => boolean) {
    const action = delta < 0 ? "previous" : "next";
    const row = this.rows[this.active];
    if (!row || (this.busy && this.action !== action)) return;
    this.boundaryMove ??= { from: this.offset + this.active, sha: row.sha, delta, range, focused };
    return this.busy ? undefined : this.load(action);
  }

  discardMove() {
    this.boundaryMove = undefined;
  }

  scrolled(delta: number) {
    // Keep the new viewport if the user scrolls away before the page arrives.
    if (this.boundaryMove && this.boundaryMove.delta * delta < 0) this.discardMove();
  }

  revealTop(index: number, top: number) {
    const height = LogHistory.rowHeight;
    const y = index * height;
    if (y < top) return y;
    return Math.max(top, y + height - this.viewportHeight());
  }

  async oldest() {
    if (this.busy || !this.rows.length) return;
    if (this.hasNext) await this.load("oldest");
    else this.change(this.jump(this.chunks, true));
  }

  async newest() {
    if (this.busy || !this.rows.length) return;
    if (this.hasPrevious) await this.load("newest");
    else this.change(this.jump(this.chunks, false));
  }

  async back() {
    const saved = this.bookmark;
    if (!saved) return;
    this.stop();
    this.display(saved.chunks);
    this.active = saved.active;
    this.anchor = saved.anchor;
    this.selected = saved.selected;
    this.bookmark = this.resume = null;
    this.message = "Returned to the saved snapshot.";
    this.change(saved.top);
  }

  // A late response must never publish after a tab switch, even if the native
  // process has already completed and cancellation crosses its reply.
  private stop() {
    if (!this.busy) return;
    this.discardMove();
    const pending = this.generation++;
    this.action = null;
    void window.sg.cancel(pending).catch(() => {
      if (this.generation === pending + 1) {
        this.error = "Cancellation could not be confirmed. Late results will be ignored.";
        this.change();
      }
    });
  }

  cancel() {
    if (!this.busy) return;
    this.stop();
    this.message = this.rows.length ? "Read cancelled." : "Read cancelled. Reload to try again.";
    this.change();
  }

  private choose(index: number) {
    this.active = this.anchor = index;
    this.selected = new Set(index < 0 ? [] : [this.rows[index].sha]);
  }

  select(index: number, range = false, toggle = false) {
    if (!this.rows[index]) return;
    if (this.action === "open" || this.action === "oldest" || this.action === "newest") this.stop();
    this.clearSearch();
    this.applySelection(index, range, toggle);
    this.change();
  }

  private applySelection(index: number, range: boolean, toggle: boolean) {
    const row = this.rows[index];
    if (range && this.anchor >= 0) {
      if (!toggle) this.selected.clear();
      for (let i = Math.min(this.anchor, index); i <= Math.max(this.anchor, index); i++) {
        this.selected.add(this.rows[i].sha);
      }
      this.active = index;
    } else if (toggle) {
      if (this.selected.delete(row.sha)) {
        this.active = this.anchor = this.rows.findIndex(r => this.selected.has(r.sha));
      } else {
        this.selected.add(row.sha);
        this.active = this.anchor = index;
      }
    } else {
      this.choose(index);
    }
  }

  selectAll() {
    this.discardMove();
    if (this.busy || !this.rows.length) return;
    this.clearSearch();
    if (this.active < 0) this.choose(0);
    this.selected = new Set(this.rows.map(row => row.sha));
    this.change();
  }

  clearSearch() {
    this.discardMove();
    this.resume = null;
    this.message = "";
    if (this.action === "find" || (this.action === "open" && this.rows.length)) this.cancel();
  }

  private match(commit: Commit, key: string): boolean {
    return commit.sha.includes(key) || logSearchKey(commit.subject).includes(key) ||
      logSearchKey(commit.author).includes(key) || logSearchKey(commit.committer).includes(key) ||
      !!this.labels.get(commit.sha)?.some(label => label.includes(key));
  }

  matches(index: number, query: string): boolean {
    return !!this.rows[index] && this.match(this.rows[index], logSearchKey(query.trim()));
  }

  async search(query: string) {
    const key = logSearchKey(query.trim());
    if (!key || this.busy || !this.rows.length) return;
    if (this.resume?.query !== key) this.resume = null;
    if (this.resume?.tail.next === null) return;
    if (!this.resume) {
      const start = this.active + 1;
      for (let i = start; i < this.rows.length; i++) {
        if (this.match(this.rows[i], key)) {
          this.change(this.found(i));
          return;
        }
      }
      if (!this.hasNext) {
        this.message = "No further match through the end of local history.";
        this.change();
        return;
      }
    }
    await this.load("find", key);
  }

  private found(index: number) {
    this.choose(index);
    this.resume = null;
    this.message = "Match at row " + (this.offset + index + 1) + ".";
    return Math.max(0, index - 3) * LogHistory.rowHeight;
  }

  private display(chunks: LogChunk[]) {
    this.chunks = chunks;
    this.rows = chunks.flatMap(c => c.rows);
    this.graph = chunks.flatMap(c => c.graph);
  }

  private jump(chunks: LogChunk[], oldest: boolean) {
    this.bookmark ??= {
      chunks: this.chunks, selected: new Set(this.selected),
      active: this.active, anchor: this.anchor, top: this.getScrollTop(),
    };
    this.resume = null;
    this.message = "";
    this.display(chunks);
    this.choose(oldest ? this.rows.length - 1 : 0);
    return this.active * LogHistory.rowHeight;
  }

  private move(chunks: LogChunk[]) {
    const delta = this.offset - chunks[0].offset;
    const top = this.getScrollTop();
    const shiftedTop = top + delta * LogHistory.rowHeight;
    const tail = chunks[chunks.length - 1];
    const end = tail.offset + tail.rows.length;
    // During a slow read the user may already have scrolled to the opposite
    // edge. Keep their current viewport if the new page would evict it.
    if (shiftedTop < 0 || (end < this.offset + this.rows.length &&
        top + this.viewportHeight() > (end - this.offset) * LogHistory.rowHeight)) {
      this.message = "Kept your place. Scroll to the edge to resume.";
      return top;
    }
    const active = this.rows[this.active]?.sha;
    const anchor = this.rows[this.anchor]?.sha;
    this.display(chunks);
    this.active = this.rows.findIndex(row => row.sha === active);
    this.anchor = this.rows.findIndex(row => row.sha === anchor);
    // Never silently transfer an evicted selection to the same row number.
    if (this.rows.filter(row => this.selected.has(row.sha)).length !== this.selected.size) {
      this.choose(-1);
      this.message = "Selection left the loaded history window and was cleared.";
      return shiftedTop;
    }
    // Publish selection and viewport together, only after the verified page
    // was admitted. A rejected window must not move to its nearest edge.
    const move = this.boundaryMove;
    if (move && move.from === this.offset + this.active && move.sha === active && move.focused()) {
      const index = Math.max(0, Math.min(this.rows.length - 1, this.active + move.delta));
      this.applySelection(index, move.range, false);
      return this.revealTop(index, shiftedTop);
    }
    return shiftedTop;
  }

  private check(page: Page, request: ReadRequest) {
    const end = page.offset + page.commits.length;
    const total = page.total ?? this.total;
    // A fresh read may legitimately have a new HEAD since the launch catalog.
    // Continuations remain bound to the exact first page of this scope.
    if (page.repo !== request.repo || page.identity !== this.repo?.identity ||
        page.scope !== request.scope || !page.snapshot ||
        (request.snapshot !== null && (page.snapshot !== request.snapshot ||
          page.head !== this.head || page.branch !== this.branch || page.shallow !== this.shallow))) {
      throw new Error("The checkout or reference changed. Reload the log.");
    }
    if ((request.mode !== "oldest" && page.offset !== request.offset) ||
        (request.mode !== "page" && (page.total === null || !page.lanes)) ||
        (request.mode === "oldest" && page.next !== null) ||
        page.offset < 0 || page.offset % 100 !== 0 || page.commits.length > 100 ||
        (page.offset > 0 && !page.commits.length) ||
        (page.next !== null && (page.next !== page.offset + 100 || end !== page.next ||
          !page.next_sha || !page.next_parents)) ||
        (page.next === null && (page.next_sha !== null || page.next_parents !== null)) ||
        (this.total !== null && this.total !== total) ||
        (total !== null && (page.next === null ? end !== total : end >= total))) {
      throw new Error("History changed or the page was incomplete. Reload the log.");
    }
  }

  private request(action: LogAction, repo: number, tail: LogChunk | undefined): ReadRequest {
    const base = { repo, scope: this.scope, snapshot: this.snapshot || null };
    switch (action) {
      case "open": return { ...base, mode: "page", offset: 0 };
      case "oldest": return { ...base, mode: "oldest", offset: 0 };
      case "newest": return { ...base, mode: "window", offset: 0 };
      case "previous": return { ...base, mode: "window", offset: this.offset - 100 };
      case "find":
      case "next":
        if (!tail || tail.next === null || tail.next >= 200_000) {
          throw new Error("This log view covers up to 200,000 commits. Choose a narrower reference.");
        }
        return { ...base, mode: "page", offset: tail.next };
    }
  }

  private publishFirst(page: Page, chunk: LogChunk) {
    this.snapshot = page.snapshot;
    this.branch = page.branch;
    this.head = page.head;
    this.shallow = page.shallow;
    this.refs = page.refs;
    for (const ref of this.refs) {
      if (!ref.tip) continue;
      const names = this.labels.get(ref.tip) ?? [];
      names.push(logSearchKey(ref.name));
      this.labels.set(ref.tip, names);
    }
    if (page.head) {
      const names = this.labels.get(page.head) ?? [];
      names.push("head");
      this.labels.set(page.head, names);
    }
    this.display([chunk]);
  }

  // The offset is a hint, never proof of a selection. The host resolves its
  // own saved page under the fresh snapshot. Avoid walking arbitrary history
  // on startup: read that page and at most one neighbor for the viewport.
  private restore(reading: WorkspaceReading, chunks: LogChunk[], request: ReadRequest): RestoreStep | number {
    const { scope, sha, offset, first, pixel } = reading;
    const height = LogHistory.rowHeight;
    if (scope !== this.scope || !/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(sha) ||
        !Number.isInteger(offset) || offset < 0 || offset >= 200_000 ||
        !Number.isInteger(first) || first < 0 || first >= 200_000 ||
        !Number.isFinite(pixel) || pixel < 0 || pixel >= height) {
      this.message = "Invalid saved reading position. Choose a commit.";
      return 0;
    }
    const start = chunks[0].offset;
    const tail = chunks[chunks.length - 1];
    const index = chunks.flatMap(c => c.rows).findIndex(row => row.sha === sha);
    const base = { repo: request.repo, scope, snapshot: this.snapshot };
    if (index < 0) {
      const page = Math.floor(offset / 100) * 100;
      if (!request.snapshot && page && tail.next !== null) {
        return {
          request: { ...base, mode: "restore", offset: page },
          join: page === tail.next ? "next" : "open",
        };
      }
      // A new tip can push the last saved row just past the page. The seam
      // tells us where to look, but selection still requires the full row.
      if (tail.next !== null && tail.next < 200_000 && tail.nextSha === sha) {
        return { request: { ...base, mode: "page", offset: tail.next }, join: "next" };
      }
      this.message = "Saved commit not found near its previous position. Choose a commit.";
      return 0;
    }
    // Preserve the selected row's relative position if new commits moved it.
    const anchor = Math.max(0, start + index + first - offset);
    const end = tail.offset + tail.rows.length;
    if (!request.snapshot || request.mode === "restore") {
      if (anchor < start && anchor >= start - 100) {
        return { request: { ...base, mode: "window", offset: start - 100 }, join: "previous" };
      }
      if (tail.next !== null && tail.next < 200_000 && anchor < end + 100 &&
          (anchor - end) * height + pixel + this.viewportHeight() > 0) {
        return { request: { ...base, mode: "page", offset: tail.next }, join: "next" };
      }
    }
    this.display(chunks);
    this.choose(index);
    if (anchor < start || anchor >= end) {
      this.message = "Restored the commit. Its previous viewport was outside the loaded pages.";
      return Math.max(0, index - 3) * height;
    }
    return (anchor - start) * height + pixel;
  }

  private async load(action: LogAction, query = "", reading?: WorkspaceReading | null,
                     observed?: (page: Page) => void) {
    if (!this.repo) return;
    const repo = this.repo.id;
    const resume = action === "find" ? this.resume : null;
    const start = resume?.start ?? this.offset + this.active + 1;
    let chunks = resume ? [resume.tail] : this.chunks;
    let top: number | undefined;
    let step: RestoreStep | undefined;
    let first: Page | undefined;
    let ticket = this.generation;
    this.action = action;
    this.error = this.message = "";
    if (action !== "find") this.resume = null;
    try {
      // Search privately until a match arrives. Cancelling or exhausting the
      // budget must leave the visible window and its selection untouched.
      for (let count = 1; count <= LogHistory.searchPages; count++) {
        const request = step?.request ?? this.request(action, repo, chunks[chunks.length - 1]);
        ticket = ++this.generation;
        this.change(action === "open" && !step ? 0 : undefined);
        if (ticket !== this.generation) return;
        const page = await window.sg.read(ticket, request);
        if (ticket !== this.generation) return;
        this.check(page, request);
        // The first page stays browsable while the saved location is read.
        // A manual scroll there takes priority over a late automatic jump.
        if (step && this.getScrollTop() > 0) {
          this.message = "Kept your current position. Choose a commit.";
          return;
        }
        chunks = verifiedWindow(step?.join ?? action, chunks, page);
        const chunk = chunks[chunks.length - 1];
        this.total = page.total ?? (page.next === null ? page.offset + page.commits.length : this.total);
        if (action === "open") {
          if (!step) {
            this.publishFirst(page, chunk);
            if (observed) first = page;
          }
          if (!reading) {
            this.choose(this.rows.length ? 0 : -1);
            top = 0;
          } else {
            this.message = "";
            const result = this.restore(reading, chunks, request);
            if (typeof result !== "number") {
              step = result;
              this.message = "Restoring reading position…";
              continue;
            }
            top = result;
          }
        } else if (action === "oldest" || action === "newest") {
          top = this.jump(chunks, action === "oldest");
        } else if (action === "find") {
          const index = chunk.rows.findIndex(row => this.match(row, query));
          const end = chunk.offset + chunk.rows.length;
          if (index >= 0) {
            this.display(chunks);
            top = this.found(chunk.offset - this.offset + index);
          } else if (chunk.next === null || count === LogHistory.searchPages) {
            this.resume = { query, start, tail: chunk };
            this.message = "No match in rows " + (start + 1) + "–" + end +
              (chunk.next !== null ? ". Find Next to continue." : ". End of local history.");
          } else {
            this.message = "Searched through row " + end + "…";
            continue;
          }
        } else top = this.move(chunks);
        return;
      }
    } catch (failure) {
      if (ticket !== this.generation) return;
      this.error = typeof failure === "string" ? failure :
        failure instanceof Error ? failure.message : "Could not read local history.";
      this.message = "";
    } finally {
      if (ticket === this.generation) {
        this.discardMove();
        this.action = null;
        // A restore can end far from HEAD. Publish its original page only
        // after the entire open succeeded in this window generation.
        if (first && !this.error) observed?.(first);
        this.change(top);
      }
    }
  }
}
