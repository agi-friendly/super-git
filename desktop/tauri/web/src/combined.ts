// The native window owns both HEAD grants and advances their cursors together.
// This temporary list has no authority to navigate the underlying Work log.
type CombinedRequest = { kind: "open" | "next" };
interface CombinedReply {
  viewer: Page | null;
  target: Page | null;
  sameFamily: boolean;
  viewerName: string;
  targetName: string;
  next: boolean;
}
interface CombinedSource {
  entry: WorkspaceEntry;
  name: string;
  first: Page;
  tail: LogChunk;
  commits: Commit[];
  labels: Map<string, string[]>;
}
interface CombinedRow {
  key: string;
  commit: Commit;
  source: "viewer" | "target" | "both";
}
interface CombinedLog {
  viewer: CombinedSource;
  target: CombinedSource;
  sameFamily: boolean;
  rows: CombinedRow[];
  next: boolean;
}
const combinedLimit = 10_000;

class CombinedFailure extends Error {
  constructor(message = "History changed or the page was incomplete. Reload both logs.") {
    super(message);
  }
}

function combinedSource(entry: WorkspaceEntry, name: string, page: Page | null, prior?: CombinedSource): CombinedSource {
  if (prior && (prior.entry.id !== entry.id || prior.entry.path !== entry.path ||
      prior.entry.family !== entry.family || prior.name !== name)) throw new CombinedFailure();
  if (prior && prior.tail.next === null && page === null) return prior;
  const offset = prior ? prior.tail.next : 0;
  if (!page || page.repo !== entry.id || page.scope !== "HEAD" || !page.identity ||
      !page.snapshot || page.offset !== offset || page.commits.length > 100 ||
      (prior && (!page.commits.length || page.identity !== prior.first.identity ||
        page.snapshot !== prior.first.snapshot || page.head !== prior.first.head ||
        page.shallow !== prior.first.shallow || page.branch !== prior.first.branch)) ||
      (!prior && (page.commits[0]?.sha ?? null) !== page.head)) throw new CombinedFailure();

  const tail = logChunk(page, prior?.tail);
  if (prior) checkSeam(prior.tail, tail);
  const commits = (prior?.commits ?? []).concat(page.commits);
  const ids = new Set(commits.map(row => row.sha));
  if (commits.length > combinedLimit || ids.size !== commits.length ||
      page.commits.some(row => !combinedId(row.sha) || !Number.isSafeInteger(row.timestamp)) ||
      (page.next === null ? page.next_sha !== null || page.next_parents !== null :
        page.next !== offset + 100 || page.next !== commits.length ||
        !page.next_sha || !combinedId(page.next_sha) || !page.next_parents || ids.has(page.next_sha))) {
    throw new CombinedFailure();
  }

  const labels = prior?.labels ?? new Map<string, string[]>();
  if (!prior) {
    if (page.head) labels.set(page.head, ["HEAD"]);
    for (const ref of page.refs) {
      if (!ref.tip) continue;
      const names = labels.get(ref.tip) ?? [];
      names.push(ref.name);
      labels.set(ref.tip, names);
    }
  }
  return { entry, name, first: prior?.first ?? page, tail, commits, labels };
}

function combinedId(value: string) {
  return /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(value);
}

function combinedRows(viewer: Commit[], target: Commit[], sameFamily: boolean): CombinedRow[] {
  // A parent's clock can be ahead of its child's. Compare only the two
  // front rows and wait for both walks to reach a shared object.
  const seenByView = new Set(sameFamily ? viewer.map(c => c.sha) : []);
  const seenByTarget = new Set(sameFamily ? target.map(c => c.sha) : []);
  const rows: CombinedRow[] = [];
  let v = 0;
  let t = 0;
  while (v < viewer.length || t < target.length) {
    const a = viewer[v];
    const b = target[t];
    if (a && b && sameFamily && a.sha === b.sha) {
      if (!equalIds(a.parents, b.parents) || a.timestamp !== b.timestamp) throw new CombinedFailure();
      rows.push({ key: a.sha, source: "both", commit: a });
      v++;
      t++;
      continue;
    }
    const waitingA = a && seenByTarget.has(a.sha);
    const waitingB = b && seenByView.has(b.sha);
    if (waitingA && waitingB) {
      throw new CombinedFailure("Shared commits appear in different Git orders. View each log separately.");
    }
    if (!b || (a && !waitingA && (waitingB || a.timestamp >= b.timestamp))) {
      rows.push({ key: sameFamily ? a.sha : "viewer:" + a.sha, source: "viewer", commit: a });
      v++;
    } else {
      rows.push({ key: sameFamily ? b.sha : "target:" + b.sha, source: "target", commit: b });
      t++;
    }
  }
  return rows;
}

function combinedLog(state: WorkspaceSnapshot | null, reply: CombinedReply, prior?: CombinedLog): CombinedLog {
  const a = state?.entries.find(e => e.id === state.viewing);
  const b = state?.entries.find(e => e.id === state.target);
  if (!a?.available || !b?.available || !a.path || !b.path || a.path === b.path ||
      reply.sameFamily !== (a.family === b.family) ||
      (prior && (!prior.next || prior.sameFamily !== reply.sameFamily))) throw new CombinedFailure();
  // Validate both pages, including the prior boundary and all previously
  // loaded IDs, before publishing either side or replacing the selection.
  const viewer = combinedSource(a, reply.viewerName, reply.viewer, prior?.viewer);
  const target = combinedSource(b, reply.targetName, reply.target, prior?.target);
  const next = viewer.tail.next !== null || target.tail.next !== null;
  if (next !== reply.next) throw new CombinedFailure();
  const rows = combinedRows(viewer.commits, target.commits, reply.sameFamily);
  return { viewer, target, next, sameFamily: reply.sameFamily, rows };
}

function combinedSources(log: CombinedLog, row: CombinedRow) {
  return row.source === "both" ? [log.viewer, log.target] : [log[row.source]];
}

function combinedFilter(log: CombinedLog, text: string) {
  const query = logSearchKey(text.trim());
  if (!query) return log.rows;
  const matches = (value: string) => logSearchKey(value).includes(query);
  const sourceMatch = (source: CombinedSource, role: string) =>
    [source.name, source.entry.name, source.entry.alias ?? "", source.entry.path ?? "",
      source.first.branch ?? "", role].some(matches);
  const viewer = sourceMatch(log.viewer, "Viewing");
  const target = sourceMatch(log.target, "Work target");
  return log.rows.filter(row => {
    const c = row.commit;
    return (row.source !== "viewer" && target) || (row.source !== "target" && viewer) ||
      (row.source === "both" && matches("Both")) ||
      [c.subject, c.author, c.committer, c.sha].some(matches) ||
      combinedSources(log, row).some(source => source.labels.get(c.sha)?.some(matches));
  });
}

function combinedNode<K extends keyof HTMLElementTagNameMap>(tag: K, id = "", label = "") {
  const node = document.createElement(tag);
  if (id) node.id = "combined-" + id;
  node.textContent = label;
  return node;
}

function combinedName(source: CombinedSource) {
  return source.entry.alias || source.name || source.entry.name;
}

function combinedLabel(source: CombinedSource) {
  const page = source.first;
  const branch = page.branch || (page.head ? "Detached" : "Unborn");
  return [combinedName(source), branch, source.entry.path, page.head || "No commits",
    page.shallow && "Shallow"].filter(Boolean).join(" · ");
}

class CombinedPane {
  private readonly dialog = combinedNode("dialog", "dialog");
  private readonly search = combinedNode("input", "search");
  private readonly sources = combinedNode("div", "sources");
  private readonly list = combinedNode("div", "list");
  private readonly space = combinedNode("div", "space");
  private readonly details = combinedNode("div", "details");
  private readonly status = combinedNode("div", "status");
  private readonly next = combinedNode("button", "next", "Next pages");
  private readonly reload = combinedNode("button", "reload", "Reload both");
  private readonly stop = combinedNode("button", "stop", "Stop");
  private readonly height = 30;
  private composing = false;
  private query = "";
  private readonly ime = new SearchImeGuard();
  private job = Promise.resolve();
  private pending?: AbortController;
  private failed = false;
  private log?: CombinedLog;
  private rows: CombinedRow[] = [];
  private active = -1;
  private lastTop = 0;
  private advance = 0;
  private bookmark?: { active: string; first: string; pixel: number };

  constructor(
    private readonly workspace: () => WorkspaceSnapshot | null,
    private readonly read: (request: CombinedRequest, signal: AbortSignal) => Promise<CombinedReply>,
  ) {
    const tools = combinedNode("div", "tools");
    const heading = combinedNode("strong", "title", "Combined HEADs");
    const close = combinedNode("button", "close", "Back to Log");
    close.onclick = () => this.close();
    this.search.type = "search";
    this.search.maxLength = 256;
    this.search.autocomplete = "off";
    this.search.spellcheck = false;
    this.search.placeholder = "Filter loaded commits, sources or refs";
    this.search.setAttribute("aria-label", this.search.placeholder);
    // Scope Find and the IME guard to this modal. Work keeps sole ownership
    // of document shortcuts when the dialog is closed.
    this.search.addEventListener("compositionstart", () => { this.composing = true; this.ime.start(); });
    this.search.addEventListener("compositionend", () => { this.composing = false; this.filter(); });
    this.search.oninput = event => {
      this.ime.input();
      if (!this.composing && !(event as InputEvent).isComposing) this.filter();
    };
    this.search.onkeyup = event => this.ime.keyUp(event, this.composing);
    this.search.onkeydown = event => {
      if (event.defaultPrevented) return;
      const handling = this.ime.keyDown(event, this.composing);
      if (handling === "native") return;
      if (handling === "consume") event.preventDefault();
      else if (event.key === "Enter" || event.key === "Escape") {
        event.preventDefault();
        if (event.key === "Escape" && this.search.value) {
          this.search.value = "";
          this.filter();
        }
        this.list.focus({ preventScroll: true });
      }
    };
    const endInput = () => {
      if (this.composing) this.filter();
      this.composing = false;
      this.ime.reset();
    };
    this.search.onblur = endInput;
    window.addEventListener("blur", endInput);
    this.next.title = "Read up to 100 more commits from each log (⌘L or Ctrl+L in the list)";
    this.next.onclick = () => this.load("next");
    this.reload.onclick = () => this.load("open");
    this.stop.onclick = () => this.cancel();
    tools.append(heading, this.search, this.next, this.reload, this.stop, close);
    this.status.setAttribute("role", "status");
    this.list.tabIndex = 0;
    this.list.setAttribute("role", "listbox");
    this.list.setAttribute("aria-label", "Combined local commits");
    this.list.append(this.space);
    this.list.onscroll = event => {
      const delta = this.list.scrollTop - this.lastTop;
      this.lastTop = this.list.scrollTop;
      this.paint();
      if (delta !== 0) this.advance = 0;
      if (delta > 0) this.readNearEnd(event);
    };
    this.list.addEventListener("wheel", event => {
      // Another page can insert only earlier rows. A further scroll at the
      // same bottom edge then produces no scroll event.
      if (!event.ctrlKey && event.deltaY > 0 && this.list.scrollTop > 0 &&
          this.list.scrollTop + this.list.clientHeight >= this.rows.length * this.height - 1) {
        this.readNearEnd(event);
      }
    }, { passive: true });
    this.list.onblur = () => { this.advance = 0; };
    this.list.onclick = event => {
      const row = (event.target as Element).closest<HTMLElement>("[data-combined-row]");
      if (!row || this.composing) return;
      const index = Number(row.dataset.combinedRow);
      if (row.dataset.key !== this.rows[index]?.key) return;
      this.list.focus({ preventScroll: true });
      this.select(index);
    };
    this.dialog.setAttribute("aria-labelledby", heading.id);
    this.dialog.append(tools, this.sources, this.list, this.details, this.status);
    this.dialog.addEventListener("keydown", event => this.key(event), true);
    window.addEventListener("resize", () => { if (this.dialog.open) this.paint(); });
    this.dialog.oncancel = event => {
      event.preventDefault();
      if (!this.composing && document.activeElement !== this.search) this.close();
    };
    document.body.append(this.dialog);
  }

  open() {
    if (this.dialog.open) return;
    this.dialog.showModal();
    this.list.focus({ preventScroll: true });
    this.load("open");
  }

  close() {
    this.pending?.abort();
    this.pending = undefined;
    this.dialog.close();
    this.composing = false;
    this.ime.reset();
    this.log = this.bookmark = undefined;
    this.rows = [];
    this.active = -1;
    this.lastTop = this.advance = 0;
    this.search.value = this.query = "";
    this.sources.replaceChildren();
    this.details.replaceChildren();
    this.space.replaceChildren();
    this.space.style.height = "0px";
    this.status.textContent = "";
  }

  settled() { return this.job; }

  private readNearEnd(event: Event) {
    // The hidden Practice check supplies its own input. Browser-generated
    // events in a background window must not start another pair of reads.
    // A Windows IME can mark Process/229 input without compositionstart.
    if (!this.dialog.open || !this.rows.length || this.composing || this.ime.pending ||
        !this.list.clientHeight ||
        this.list.closest("[hidden],[inert]") || (event.isTrusted && document.hidden)) return;
    const remaining = this.rows.length * this.height - this.list.scrollTop - this.list.clientHeight;
    if (remaining < 10 * this.height) this.load("next");
  }

  private load(kind: CombinedRequest["kind"]) {
    if (this.pending || !this.dialog.open || (kind === "next" && this.next.disabled)) return;
    const operation = new AbortController();
    this.pending = operation;
    this.advance = 0;
    this.controls("Verifying both local histories…");
    this.job = this.receive(kind, operation);
  }

  private async receive(kind: CombinedRequest["kind"], operation: AbortController) {
    try {
      const reply = await this.read({ kind }, operation.signal);
      if (this.pending !== operation) return;
      const extending = kind === "next";
      const log = combinedLog(this.workspace(), reply, extending ? this.log : undefined);
      const position = extending ? this.position() : undefined;
      const advance = extending ? this.advance : 0;
      if (!extending) this.bookmark = undefined;
      this.log = log;
      const viewing = combinedNode("div");
      const target = combinedNode("div");
      describe(viewing, "Viewing · " + combinedLabel(log.viewer));
      describe(target, "Work target · " + combinedLabel(log.target));
      this.sources.replaceChildren(viewing, target);
      this.display(position);
      // Only a still-focused keyboard move past the boundary can change
      // selection. Locate it by checkout and SHA after interleaving the rows.
      if (advance && document.activeElement === this.list && this.rows[this.active]?.key === position?.active) {
        this.select(this.active + advance);
      }
      this.pending = undefined;
      this.failed = false;
      this.controls();
    } catch (error) {
      if (this.pending !== operation) return;
      this.pending = undefined;
      this.failed = true;
      this.controls(error instanceof CombinedFailure ? error.message :
        "Could not verify both histories. Reload both logs.");
    }
  }

  private cancel() {
    this.pending?.abort();
    this.pending = undefined;
    this.advance = 0;
    // The native pair may already have advanced just before cancellation.
    this.failed = true;
    this.controls("Stopped. Reload both logs to continue.");
  }

  private controls(message = "") {
    const log = this.log;
    const limited = log && log.next && Math.max(log.viewer.commits.length, log.target.commits.length) >= combinedLimit;
    this.stop.hidden = !this.pending;
    this.reload.disabled = !!this.pending;
    this.next.disabled = !!this.pending || this.failed || !log?.next || !!limited;
    this.status.classList.toggle("warning", this.failed && !this.pending);
    const count = log ? this.rows.length + " shown · " + log.rows.length + " loaded" : "";
    const scope = limited ? "10,000 per source limit" :
      log?.next ? "Scroll down or choose Next pages for more" : "End of both local histories";
    this.status.textContent = [count, message || scope].filter(Boolean).join(" · ");
  }

  private position() {
    const top = this.list.scrollTop;
    return {
      active: this.rows[this.active]?.key ?? "",
      first: this.rows[Math.floor(top / this.height)]?.key ?? "",
      pixel: top % this.height,
    };
  }

  private filter() {
    // A background page may arrive during IME composition. Filter the new
    // rows with the last committed query, never with unfinished preedit.
    this.query = this.search.value.trim();
    if (!this.log) return;
    const filtering = !!this.query;
    if (filtering && !this.bookmark) this.bookmark = this.position();
    this.display(filtering ? undefined : this.bookmark);
    if (!filtering) this.bookmark = undefined;
  }

  private display(position?: ReturnType<CombinedPane["position"]>) {
    if (!this.log) return;
    this.rows = combinedFilter(this.log, this.query);
    this.space.style.height = this.rows.length * this.height + "px";
    const first = this.rows.findIndex(row => row.key === position?.first);
    const active = this.rows.findIndex(row => row.key === position?.active);
    this.list.scrollTop = position && first >= 0 ? first * this.height + position.pixel : 0;
    this.select(active < 0 ? 0 : active, false);
    if (!this.pending && !this.failed) this.controls();
  }

  private select(index: number, reveal = true) {
    this.advance = 0;
    this.active = this.rows.length ? Math.max(0, Math.min(index, this.rows.length - 1)) : -1;
    const row = this.rows[this.active];
    if (!row || !this.log) {
      this.list.removeAttribute("aria-activedescendant");
      this.details.textContent = this.query ? "No matches in loaded commits." : "No local commits.";
    } else {
      this.list.setAttribute("aria-activedescendant", "combined-row-" + this.active);
      const c = row.commit;
      const details = [c.sha + " · " + c.subject,
        c.author + " · Committed by " + c.committer + " · " + c.committed_at];
      for (const source of combinedSources(this.log, row)) {
        const labels = source.labels.get(c.sha) ?? [];
        details.push([source.entry.path, ...labels].join(" · "));
      }
      this.details.textContent = details.join("\n");
      if (reveal) {
        const y = this.active * this.height;
        const start = this.list.scrollTop;
        if (y < start) this.list.scrollTop = y;
        else if (y + this.height > start + this.list.clientHeight) {
          this.list.scrollTop = y + this.height - this.list.clientHeight;
        }
      }
    }
    // Restoring an anchor can move it hundreds of pixels. The resulting
    // asynchronous scroll is not another request to extend the histories.
    this.lastTop = this.list.scrollTop;
    this.paint();
  }

  private paint() {
    if (!this.log) return;
    const first = Math.max(0, Math.floor(this.list.scrollTop / this.height) - 3);
    const end = Math.ceil((this.list.scrollTop + this.list.clientHeight) / this.height) + 3;
    const visible = new DocumentFragment();
    // Keep even a scrolled-out active descendant accessible by its exact ID.
    for (let i = first; i < Math.min(this.rows.length, end); i++) visible.append(this.item(i));
    if (this.active >= 0 && (this.active < first || this.active >= end)) visible.append(this.item(this.active));
    this.space.replaceChildren(visible);
  }

  private item(index: number) {
    const row = this.rows[index];
    const source = row.source === "both" ? "Both" :
      (row.source === "viewer" ? "Viewing · " : "Target · ") + combinedName(this.log![row.source]);
    const element = combinedNode("div", "row-" + index);
    element.dataset.combinedRow = String(index);
    element.dataset.source = row.source;
    element.dataset.key = row.key;
    element.dataset.sha = row.commit.sha;
    element.setAttribute("role", "option");
    element.setAttribute("aria-selected", String(index === this.active));
    element.setAttribute("aria-posinset", String(index + 1));
    element.setAttribute("aria-setsize", String(this.rows.length));
    element.style.top = index * this.height + "px";
    for (const text of [source, row.commit.subject, row.commit.author, row.commit.sha.slice(0, 10), row.commit.date]) {
      const cell = combinedNode("span");
      describe(cell, text);
      element.append(cell);
    }
    return element;
  }

  private key(event: KeyboardEvent) {
    const composing = event.isComposing || event.keyCode === 229 || event.key === "Process" || this.composing || this.ime.pending;
    if (event.altKey || event.shiftKey) return;
    if (event.ctrlKey || event.metaKey) {
      if (event.code === "KeyF") {
        event.preventDefault();
        if (!composing) this.search.focus();
      } else if (!composing && event.code === "KeyL" && event.target === this.list) {
        event.preventDefault();
        if (!event.repeat) this.load("next");
      }
      return;
    }
    if (composing || event.target !== this.list || !this.rows.length) return;
    const step = Math.max(1, Math.floor(this.list.clientHeight / this.height) - 1);
    const delta: Record<string, number> = {
      ArrowDown: 1, ArrowUp: -1, PageDown: step, PageUp: -step, Home: -this.active, End: this.rows.length,
    };
    if (Object.prototype.hasOwnProperty.call(delta, event.key)) {
      event.preventDefault();
      const index = this.active + delta[event.key];
      this.select(index);
      if (delta[event.key] > 0) {
        this.readNearEnd(event);
        if (event.key !== "End" && this.pending) this.advance = index - this.active;
      }
    }
  }
}
