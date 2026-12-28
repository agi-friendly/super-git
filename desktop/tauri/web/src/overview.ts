// Only open tab IDs are candidates. Cursor state, active ref and the pin
// remain with Work, even when the user compares another checkout here.
interface OverviewRequest { repo: number; revision: number }
interface OverviewSummary {
  repo: number;
  observedAt: number;
  branch: string | null;
  head: string | null;
  tracking: "remote" | "local" | "none" | "missing" | "unborn" | "detached" | "unknown";
  upstream: string | null;
  upstreamTip: string | null;
  ahead: number | null;
  behind: number | null;
  refUpdatedAt: number | null;
  comparisonError: string | null;
  recent: OverviewCommit[];
  incoming: OverviewCommit[];
}
type OverviewCommit = Pick<Commit, "subject" | "sha" | "author" | "date">;
type OverviewRead = (request: OverviewRequest, signal: AbortSignal) => Promise<OverviewSummary>;
type OverviewResult = OverviewSummary | "Unavailable" | "Stopped" | "Reading…";

function overviewComparison(item: OverviewSummary): string {
  if (item.comparisonError) return item.comparisonError;
  switch (item.tracking) {
    case "none": return "No upstream configured";
    case "missing": return "Upstream missing locally";
    case "unborn": return "No commits yet";
    case "detached": return "Detached HEAD";
    case "unknown": return "Upstream unknown";
  }
  if (!item.upstream || !item.upstreamTip || item.ahead === null || item.behind === null) {
    return "Comparison unavailable";
  }
  const state = item.ahead && item.behind ? "Diverged · " : "";
  return state + item.ahead + " ahead · " + item.behind + " behind";
}

function overviewFilter(rows: OverviewCommit[], text: string) {
  const query = logSearchKey(text.trim());
  if (!query) return rows;
  return rows.filter(row => [row.author, row.subject, row.sha].some(value => logSearchKey(value).includes(query)));
}

function overviewTime(seconds: number | null) {
  if (seconds === null || !Number.isSafeInteger(seconds)) return "unknown";
  const value = new Date(seconds * 1000);
  return Number.isNaN(value.getTime()) ? "unknown" : value.toLocaleString();
}

function overviewNode<K extends keyof HTMLElementTagNameMap>(tag: K, name = "", text = "") {
  const el = document.createElement(tag);
  if (name) el.id = "overview-" + name;
  el.textContent = text;
  return el;
}

class OverviewPane {
  private readonly dialog = overviewNode("dialog", "dialog");
  private readonly refresh = overviewNode("button", "refresh", "Refresh Local");
  private readonly stop = overviewNode("button", "stop", "Stop");
  private readonly status = overviewNode("div", "status");
  private readonly tabs = overviewNode("div", "tabs");
  private readonly details = overviewNode("div", "details");
  private readonly feed = overviewNode("select", "feed");
  private readonly search = overviewNode("input", "search");
  private readonly count = overviewNode("span", "count");
  private readonly commits = overviewNode("div", "commits");
  private readonly results = new Map<number, OverviewResult>();
  private selected = -1;
  private pending?: AbortController;
  private job = Promise.resolve();

  constructor(
    private readonly workspace: () => WorkspaceSnapshot | null,
    private readonly read: OverviewRead,
    private readonly available: boolean,
  ) {
    const tools = overviewNode("div", "tools");
    const title = overviewNode("strong", "title", "Space Overview");
    const close = overviewNode("button", "close", "Back to Log");
    this.refresh.onclick = () => this.load();
    this.stop.onclick = () => this.cancel();
    close.onclick = () => this.close();
    this.status.setAttribute("role", "status");
    tools.append(title, this.status, this.refresh, this.stop, close);
    const scope = overviewNode("div", "scope",
      "Open tabs · Local refs only · Server state unknown · Working status not checked");
    const filters = overviewNode("div", "filters");
    this.feed.add(new Option("Recent HEAD", "recent"));
    this.feed.add(new Option("Upstream only", "incoming"));
    this.feed.setAttribute("aria-label", "History range for selected tab");
    this.feed.onchange = () => this.display();
    this.search.type = "search";
    this.search.maxLength = 256;
    this.search.autocomplete = "off";
    this.search.spellcheck = false;
    this.search.placeholder = "Filter these commits by subject, author or SHA";
    this.search.setAttribute("aria-label", this.search.placeholder);
    this.commits.tabIndex = 0;
    this.commits.setAttribute("role", "region");
    this.commits.setAttribute("aria-label", "Local commits for selected tab");
    // Do not install Work's document-wide Find binding on a hidden modal.
    let composing = false;
    const ime = new SearchImeGuard();
    this.search.addEventListener("compositionstart", () => { composing = true; ime.start(); });
    this.search.addEventListener("compositionend", () => { composing = false; this.display(); });
    this.search.oninput = event => {
      ime.input();
      if (!composing && !(event as InputEvent).isComposing) this.display();
    };
    this.search.onkeyup = event => ime.keyUp(event, composing);
    this.search.onkeydown = event => {
      if (event.defaultPrevented) return;
      const handling = ime.keyDown(event, composing);
      if (handling === "native") return;
      if (handling === "consume") event.preventDefault();
      else if (event.key === "Enter" || event.key === "Escape") {
        event.preventDefault();
        if (event.key === "Escape") {
          this.search.value = "";
          this.display();
        }
        this.commits.focus({preventScroll: true});
      }
    };
    const reset = () => {
      if (composing && this.dialog.open) this.display();
      composing = false;
      ime.reset();
    };
    this.search.onblur = reset;
    window.addEventListener("blur", reset);
    this.dialog.addEventListener("keydown", event => {
      if (event.altKey || event.shiftKey || !(event.ctrlKey || event.metaKey) || event.code !== "KeyF") return;
      event.preventDefault();
      if (!composing && !ime.pending && !event.isComposing && event.keyCode !== 229) this.search.focus();
    }, true);
    filters.append(this.feed, this.search, this.count);
    this.dialog.setAttribute("aria-labelledby", title.id);
    this.dialog.append(tools, scope, this.tabs, this.details, filters, this.commits);
    this.dialog.oncancel = event => {
      event.preventDefault();
      if (!composing && document.activeElement !== this.search) this.close();
    };
    document.body.append(this.dialog);
  }

  open() {
    const state = this.workspace();
    if (this.dialog.open || !state?.tabs.length || state.tabs.length > 32) return;
    this.selected = state.viewing ?? state.tabs[0];
    this.dialog.showModal();
    this.load();
  }

  close() {
    this.pending?.abort();
    this.pending = undefined;
    this.dialog.close();
    this.results.clear();
    this.tabs.replaceChildren();
    this.details.replaceChildren();
    this.commits.replaceChildren();
    this.search.value = "";
    this.feed.value = "recent";
  }

  settled() { return this.job; }

  private load() {
    const state = this.workspace();
    if (!state || this.pending || !this.dialog.open) return;
    this.results.clear();
    const tabs = state.tabs.map(id => state.entries.find(entry => entry.id === id));
    if (!tabs.length || tabs.length > 32 || tabs.some(entry => !entry) || !state.tabs.includes(this.selected)) {
      this.close();
      return;
    }
    this.tabs.replaceChildren();
    for (const entry of tabs) {
      if (!entry) continue;
      const button = overviewNode("button");
      button.dataset.overviewRepo = String(entry.id);
      const name = overviewNode("span");
      const roles = [entry.id === state.viewing && "Viewing", entry.id === state.target && "Work target"];
      const title = entry.alias || entry.name;
      const duplicate = tabs.some(other => other && other.id !== entry.id && (other.alias || other.name) === title);
      describe(name, [title, duplicate && "#" + entry.id, ...roles].filter(Boolean).join(" · "));
      button.title = entry.path || entry.name;
      button.append(name, overviewNode("span"), overviewNode("span"), overviewNode("span"));
      button.onclick = () => { this.selected = entry.id; this.paint(); };
      this.tabs.append(button);
      this.results.set(entry.id, this.available && entry.available ? "Reading…" : "Unavailable");
    }
    this.tabs.scrollTop = 0;
    this.search.disabled = this.feed.disabled = !this.available;
    if (!this.available) {
      this.paint();
      return;
    }
    const job = new AbortController();
    this.pending = job;
    this.paint();
    this.job = this.receive(state, job);
  }

  private async receive(state: WorkspaceSnapshot, job: AbortController) {
    // One bounded native request at a time. Display the selected row first,
    // without moving it out of tab order or taking over the log's cursor.
    const revision = state.revision;
    const ids = [this.selected, ...state.tabs.filter(id => id !== this.selected)];
    for (const repo of ids) {
      if (this.results.get(repo) !== "Reading…") continue;
      let result: OverviewResult = "Unavailable";
      try {
        const reply = await this.read({repo, revision}, job.signal);
        if (reply.repo === repo) result = reply;
      } catch {
        // A failed checkout has no data. Never substitute another tab's
        // record or leak raw worker diagnostics into this surface.
      }
      if (this.pending !== job) return;
      if (this.workspace()?.revision !== revision) {
        this.close();
        return;
      }
      this.results.set(repo, result);
      this.paint(this.selected === repo);
    }
    this.pending = undefined;
    this.paint(false);
  }

  private cancel() {
    this.pending?.abort();
    this.pending = undefined;
    for (const [id, result] of this.results) if (result === "Reading…") this.results.set(id, "Stopped");
    this.paint();
  }

  private paint(showSelection = true) {
    let read = 0;
    for (const button of this.tabs.querySelectorAll<HTMLButtonElement>("button")) {
      const id = Number(button.dataset.overviewRepo);
      const item = this.results.get(id)!;
      const [, branch, tracking, evidence] = button.children as HTMLCollectionOf<HTMLElement>;
      button.setAttribute("aria-pressed", String(id === this.selected));
      if (typeof item === "string") {
        branch.textContent = tracking.textContent = "";
        describe(evidence, item);
        continue;
      }
      read++;
      describe(branch, item.branch || "Detached HEAD");
      describe(tracking, item.upstream || "—");
      describe(evidence, overviewComparison(item));
    }
    this.status.textContent = this.available ? read + " of " + this.results.size + " read locally" :
      "Local overview unavailable on this platform";
    this.stop.hidden = !this.pending;
    this.refresh.disabled = !!this.pending || !this.available;
    if (showSelection) this.display();
  }

  private display() {
    this.commits.replaceChildren();
    this.commits.scrollTop = 0;
    this.count.textContent = "";
    const entry = this.workspace()?.entries.find(e => e.id === this.selected);
    const item = this.results.get(this.selected);
    const path = entry?.path || entry?.name || "";
    if (!item || typeof item === "string") {
      this.details.textContent = [path, item].filter(Boolean).join(" · ");
      if (this.available && item === "Unavailable") {
        this.commits.textContent = "Cannot verify this checkout or its history. Check the folder and refresh.";
      }
      return;
    }
    const times = ["Local check " + overviewTime(item.observedAt)];
    if (item.upstreamTip) times.push("Last local ref movement " + overviewTime(item.refUpdatedAt));
    const reference = item.upstream ? item.upstream + " · " + (item.upstreamTip || "Tip unavailable") : "";
    this.details.textContent = [path + " · " + times.join(" · "), "HEAD · " + (item.head || "No commits"),
      reference, overviewComparison(item)].filter(Boolean).join("\n");
    const incoming = this.feed.value === "incoming";
    const rows = incoming ? item.incoming : item.recent;
    if (!rows.length) {
      this.commits.textContent = incoming ? item.behind === 0 ? "No upstream-only commits in the local comparison." :
        "Upstream comparison unavailable." : item.head ? "Recent history unavailable." : "No commits yet.";
      return;
    }
    const filtered = overviewFilter(rows, this.search.value);
    this.count.textContent = filtered.length + " of " + rows.length + " · Up to 50 per range";
    if (!filtered.length) this.commits.textContent = "No matches in these commits.";
    for (const row of filtered) {
      const line = overviewNode("div");
      line.dataset.overviewSha = row.sha;
      for (const value of [row.subject, row.author, row.date, row.sha]) {
        const cell = overviewNode("span");
        describe(cell, value);
        line.append(cell);
      }
      this.commits.append(line);
    }
  }
}
