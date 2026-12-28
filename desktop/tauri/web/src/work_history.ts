// History has its own read contract. Only a position in a native journal
// snapshot can request evidence, never an operation token or a checkout.
type WorkHistoryRequest = { kind: "list"; offset: number } | { kind: "inspect"; ticket: string; row: number };

interface WorkHistoryRow {
  id: string;
  ordinal: number;
  action: "stage" | "commit";
  repository: string;
  branch: string;
  head: string;
  outcome: "pending" | "staged" | "committed" | "notApplied";
  recovered: boolean;
  pathCount: number;
  commit: string | null;
  tree: string | null;
  index: string | null;
}

interface WorkHistoryPage {
  kind: "list";
  ticket: string;
  total: number;
  offset: number;
  rows: WorkHistoryRow[];
}

interface WorkHistoryDetail {
  kind: "detail";
  row: WorkHistoryRow;
  verified: "commit" | "stage" | "unavailable" | "recorded";
  reason: string;
  paths: string[];
  message: string | null;
  patch: string | null;
  author: string | null;
  date: string | null;
}

type WorkHistoryReply = WorkHistoryPage | WorkHistoryDetail;

const historyPageSize = 50;
const historyOutcome = {
  committed: "Committed", staged: "Staged", pending: "Pending · outcome unknown", notApplied: "Not applied",
};

function historyTitle(row: WorkHistoryRow) {
  const action = row.action === "commit" ? "Commit" : "Stage";
  return "#" + row.ordinal + " · " + action + " · " + changeLabel(row.repository);
}

function validHistoryRow(row: WorkHistoryRow) {
  const oid = /^[a-f0-9]{40}$/;
  if (!row.id || !row.repository || !row.branch || !oid.test(row.head) ||
    !Number.isSafeInteger(row.ordinal) || row.ordinal < 1 || typeof row.recovered !== "boolean" ||
    !Number.isSafeInteger(row.pathCount) || row.pathCount < 1 || row.pathCount > 128 ||
    (row.action !== "stage" && row.action !== "commit")) return false;
  switch (row.outcome) {
    case "committed":
      return row.action === "commit" && oid.test(row.commit ?? "") && oid.test(row.tree ?? "") && row.index === null;
    case "staged":
      return row.action === "stage" && /^[a-f0-9]{64}$/.test(row.index ?? "") && row.commit === null && row.tree === null;
    case "notApplied":
    case "pending":
      return row.commit === null && row.index === null && row.tree === null;
    default: return false;
  }
}

function historyMatches(expected: WorkHistoryRow, detail: WorkHistoryDetail) {
  // A matching SHA alone cannot distinguish two attempts, or two repositories.
  const fields = Object.keys(expected) as (keyof WorkHistoryRow)[];
  if (!fields.every(key => expected[key] === detail.row[key]) ||
    !Array.isArray(detail.paths) || new Set(detail.paths).size !== detail.paths.length ||
    (detail.paths.length && detail.paths.length !== expected.pathCount)) return false;
  switch (detail.verified) {
    case "commit": return expected.outcome === "committed" && detail.paths.length === expected.pathCount;
    case "stage": return expected.outcome === "staged" && detail.paths.length === expected.pathCount;
    case "recorded":
    case "unavailable": return true;
    default: return false;
  }
}

class WorkHistory {
  readonly button = changeButton("Work History", () => this.open());
  private readonly dialog = changeNode("dialog");
  private readonly filter = changeNode("input");
  private readonly newer = changeButton("Newer", () => this.move(-historyPageSize));
  private readonly older = changeButton("Older", () => this.move(historyPageSize));
  private readonly count = changeNode("span");
  private readonly rows = changeNode("div");
  private readonly detail = changeNode("div");
  private readonly status = changeNode("div");
  private readonly ime = new SearchImeGuard();
  private composing = false;
  private page?: WorkHistoryPage;
  private selected = -1;
  private pending?: AbortController;
  private job = Promise.resolve();

  constructor(private readonly read: (query: WorkHistoryRequest, signal: AbortSignal) => Promise<WorkHistoryReply>,
              private readonly dismiss: () => void = () => {}) {
    this.button.id = "show-work-history";
    this.button.setAttribute("aria-haspopup", "dialog");
    this.dialog.id = "work-history-dialog";
    const title = changeNode("h2", "", "Work History");
    title.id = "work-history-title";
    this.dialog.setAttribute("aria-labelledby", title.id);
    const refresh = changeButton("Refresh", () => this.list(0));
    refresh.id = "work-history-refresh";
    const close = changeButton("Close", () => this.close());
    close.id = "work-history-close";
    const heading = changeNode("div", "work-history-bar");
    heading.append(title, changeNode("span", "", "Writer Lab · Read only"), refresh, close);
    const note = changeNode("div", "work-history-note",
      "Local records, newest first. Select a record to check its evidence. Cancellations before approval leave no record.");

    this.filter.id = "work-history-filter";
    this.filter.type = "search";
    this.filter.maxLength = 256;
    this.filter.autocomplete = "off";
    this.filter.spellcheck = false;
    this.filter.placeholder = "Filter this page by repository, branch, SHA, ID or outcome";
    this.filter.setAttribute("aria-label", this.filter.placeholder);
    this.newer.id = "work-history-newer";
    this.older.id = "work-history-older";
    this.count.id = "work-history-count";
    const tools = changeNode("div", "work-history-bar");
    tools.append(this.filter, this.count, this.newer, this.older);
    this.rows.id = "work-history-rows";
    this.rows.setAttribute("role", "group");
    this.rows.setAttribute("aria-label", "Recorded attempts");
    this.rows.onkeydown = event => {
      if (event.isComposing || event.keyCode === 229 ||
        event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      const choices = [...this.rows.querySelectorAll("button")];
      const index = choices.findIndex(item => item === event.target);
      if (index < 0) return;
      const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
      if (step) {
        event.preventDefault();
        // Navigating the list should not touch Git until the user activates a row.
        choices[index + step]?.focus();
      }
    };
    this.detail.id = "work-history-detail";
    this.detail.tabIndex = 0;
    this.detail.setAttribute("role", "region");
    this.detail.setAttribute("aria-label", "Selected record and verification");
    const body = changeNode("div", "work-history-body");
    body.append(this.rows, this.detail);
    this.status.id = "work-history-status";
    this.status.setAttribute("role", "status");
    this.dialog.append(heading, note, tools, body, this.status);

    this.filter.addEventListener("compositionstart", () => { this.composing = true; this.ime.start(); });
    this.filter.addEventListener("compositionend", () => { this.composing = false; this.display(); });
    this.filter.oninput = event => {
      this.ime.input();
      if (!this.composing && !(event as InputEvent).isComposing) this.display();
    };
    this.filter.onblur = () => {
      if (this.composing) this.display();
      this.composing = false;
      this.ime.reset();
    };
    this.dialog.oncancel = event => event.preventDefault();
    this.dialog.onkeydown = event => {
      event.stopPropagation();
      if (event.defaultPrevented) return;
      if ((event.metaKey || event.ctrlKey) && event.code === "KeyF") {
        event.preventDefault();
        if (!this.composing && !this.ime.pending && !event.isComposing && event.keyCode !== 229) this.filter.focus();
        return;
      }
      const route = this.ime.keyDown(event, this.composing);
      if (route === "native") return;
      if (route === "consume") event.preventDefault();
      else if (event.key === "Escape") {
        event.preventDefault();
        if (event.target === this.filter && this.filter.value) {
          this.filter.value = "";
          this.display();
        } else this.close();
      } else if (event.key === "Enter" && event.target === this.filter) {
        event.preventDefault();
        this.rows.querySelector("button")?.focus();
      }
    };
    this.dialog.onkeyup = event => this.ime.keyUp(event, this.composing);
    document.body.append(this.dialog);
  }

  open() {
    if (this.button.disabled || this.dialog.open || document.querySelector("dialog[open]")) return;
    this.dialog.showModal();
    this.filter.focus();
    this.list(0);
  }

  close() {
    if (!this.dialog.open) return;
    this.reset();
    this.ime.reset();
    this.composing = false;
    this.filter.value = "";
    this.dialog.close();
    this.dismiss();
  }

  settled() { return this.job; }

  private reset() {
    this.pending?.abort();
    this.pending = undefined;
    this.page = undefined;
    this.selected = -1;
    this.rows.replaceChildren();
    this.detail.replaceChildren();
    delete this.detail.dataset.verified;
    this.count.textContent = this.status.textContent = "";
    this.newer.disabled = this.older.disabled = true;
  }

  private async request(query: WorkHistoryRequest, apply: (reply: WorkHistoryReply) => void) {
    this.pending?.abort();
    const controller = this.pending = new AbortController();
    try {
      const reply = await this.read(query, controller.signal);
      if (this.pending === controller) apply(reply);
    } catch {
      if (this.pending !== controller) return;
      this.reset();
      this.status.textContent = "History unavailable or changed. Refresh to read the records again.";
    } finally {
      if (this.pending === controller) this.pending = undefined;
    }
  }

  private move(delta: number) {
    if (!this.page) return;
    const offset = this.page.offset + delta;
    if (offset >= 0 && offset < this.page.total) this.list(offset);
  }

  private list(offset: number) {
    if (!this.dialog.open) return;
    this.reset();
    this.status.textContent = "Reading local records…";
    this.job = this.request({kind: "list", offset}, reply => {
      if (reply.kind !== "list" || !reply.ticket || reply.offset !== offset ||
        !Number.isSafeInteger(reply.total) || reply.total < offset || reply.total > 4096 ||
        reply.rows.length !== Math.min(historyPageSize, reply.total - offset) ||
        new Set(reply.rows.map(row => row.id)).size !== reply.rows.length ||
        !reply.rows.every((row, i) => validHistoryRow(row) && row.ordinal === reply.total - offset - i)) throw Error();
      this.page = reply;
      this.newer.disabled = offset === 0;
      this.older.disabled = offset + reply.rows.length >= reply.total;
      this.display();
    });
  }

  private display() {
    const page = this.page;
    if (!page) return;
    const query = logSearchKey(this.filter.value.trim());
    this.rows.replaceChildren();
    let matches = 0;
    let visible = false;
    page.rows.forEach((row, index) => {
      const outcome = historyOutcome[row.outcome] + (row.recovered ? " · Recovered this session" : "");
      const keys = [row.id, row.repository, row.branch, row.head, row.action, row.commit, row.index, row.tree, outcome];
      if (query && !keys.some(value => value && logSearchKey(value).includes(query))) return;
      const button = changeButton("", () => {
        if (this.rows.contains(button)) this.inspect(page, index);
      });
      button.dataset.row = String(index);
      button.dataset.outcome = row.outcome;
      button.setAttribute("aria-pressed", String(this.selected === index));
      const sha = row.commit ?? row.head;
      button.title = changeLabel(row.branch) + " · " + (row.commit ? "Commit " : "Original HEAD ") + sha;
      const branch = changeLabel(row.branch) + " · " + (row.commit ? "" : "HEAD ") + sha.slice(0, 12);
      button.append(changeNode("strong", "", historyTitle(row)), changeNode("span", "", branch),
        changeNode("span", "work-history-outcome", outcome));
      this.rows.append(button);
      if (this.selected === index) visible = true;
      matches++;
    });
    this.count.textContent = (query ? matches + " on page · " : "") +
      (page.total ? (page.offset + 1) + "–" + (page.offset + page.rows.length) + " of " + page.total : "0 records");
    if (visible) return;
    if (this.selected >= 0) {
      this.selected = -1;
      this.pending?.abort();
      this.pending = undefined;
    }
    this.detail.replaceChildren();
    delete this.detail.dataset.verified;
    this.status.textContent = !page.total ? "No attempts recorded in this profile." :
      matches ? "Recorded outcomes only. Git evidence has not been checked." : "No matching records on this page.";
  }

  private inspect(page: WorkHistoryPage, index: number) {
    if (page !== this.page) return;
    this.selected = index;
    for (const button of this.rows.querySelectorAll("button")) {
      button.setAttribute("aria-pressed", String(button.dataset.row === String(index)));
    }
    const row = page.rows[index];
    this.detail.replaceChildren();
    this.detail.scrollTop = 0;
    delete this.detail.dataset.verified;
    this.status.textContent = "Checking record #" + row.ordinal + "…";
    this.job = this.request({kind: "inspect", ticket: page.ticket, row: index}, reply => {
      if (reply.kind !== "detail" || !historyMatches(row, reply)) throw Error();
      this.show(reply);
    });
  }

  private show(detail: WorkHistoryDetail) {
    const row = detail.row;
    const state = {
      commit: "Commit verified", stage: "Staged index verified",
      unavailable: "Verification unavailable", recorded: "Recorded only",
    }[detail.verified];
    const header = changeNode("h3", "", historyTitle(row) + " · " + changeLabel(row.branch));
    const outcome = "Recorded · " + historyOutcome[row.outcome] + (row.recovered ? " · Recovered this session" : "");
    this.detail.append(header, changeNode("div", "", outcome), changeNode("strong", "work-history-proof", state));
    if (detail.reason) this.detail.append(changeNode("div", "", changeLabel(detail.reason)));
    const metadata = changeNode("dl");
    const field = (key: string, value: string | null) => {
      if (value) metadata.append(changeNode("dt", "", key), changeNode("dd", "", changeLabel(value)));
    };
    field("Attempt", row.id);
    field("Original HEAD", row.head);
    field("Commit", row.commit);
    field("Tree", row.tree);
    field("Index digest", row.index);
    if (detail.verified === "commit") {
      field("Author", detail.author);
      field("Author date", detail.date);
    }
    this.detail.append(metadata);
    if (detail.paths.length) {
      const paths = changeNode("ul");
      paths.id = "work-history-paths";
      for (const path of detail.paths) paths.append(changeNode("li", "", changeLabel(path)));
      this.detail.append(changeNode("h4", "", "Recorded paths · " + row.pathCount), paths);
    }
    if (detail.verified === "commit") {
      if (detail.message !== null) {
        const message = changeNode("pre", "", detail.message);
        message.id = "work-history-message";
        this.detail.append(changeNode("h4", "", "Commit message"), message);
      }
      if (detail.patch !== null) {
        const patch = changeNode("pre", "", detail.patch);
        patch.id = "work-history-patch";
        this.detail.append(changeNode("h4", "", "Committed changes"), patch);
      }
    }
    this.detail.dataset.verified = detail.verified;
    this.status.textContent = "Record #" + row.ordinal + " · " + state + ". History cannot replay or repair an operation.";
  }
}
