interface BranchReport {
  ticket: string;
  repo: number;
  revision: number;
  base: string;
  baseSha: string;
  rows: BranchTable.Row[];
  current: number;
}
type BranchesRead = (request: {
  repo: number;
  revision: number;
  choice: { ticket: string; row: number } | null;
}, signal: AbortSignal) => Promise<BranchReport>;

const branchColumns: [BranchTable.Column, string][] = [
  ["branch", "Local branch"], ["subject", "Last commit"], ["committedAt", "Committer date"],
  ["authoredAt", "Author date"], ["status", "Worktree"], ["merged", "Tip in base"],
  ["upstream", "Tracking ref"], ["sha", "Tip SHA"], ["path", "Folder"],
];

function branchCell(row: BranchTable.Row, column: BranchTable.Column): string {
  switch (column) {
    case "branch": return row.branch || "Detached HEAD";
    case "subject": return row.subject || "(no subject)";
    case "status": return BranchTable.statusText(row);
    case "merged": return BranchTable.reachability(row);
    case "authoredAt":
    case "committedAt": return BranchTable.utc(row[column]);
    case "sha": return row.sha.slice(0, 12);
    case "path": return row.path?.split("/").slice(-2).join("/") || "—";
    default: return row[column] || "—";
  }
}

// A detached checkout and several branches can share a tip.
function sameBranchRow(a: BranchTable.Row, b: BranchTable.Row) {
  return a.branch === b.branch && a.path === b.path && a.sha === b.sha;
}

function branchNode<K extends keyof HTMLElementTagNameMap>(tag: K, name: string, text = "") {
  const node = managerNode(tag, "", text);
  node.id = "branches-" + name;
  return node;
}

class BranchPane {
  private readonly dialog = branchNode("dialog", "dialog");
  private readonly message = branchNode("span", "message");
  private readonly search = branchNode("input", "search");
  private readonly count = branchNode("span", "count");
  private readonly base = branchNode("select", "base");
  private readonly compare = managerButton("Compare", () => this.changeBase(), "", "branches-compare");
  private readonly summary = branchNode("span", "summary");
  private readonly grid = branchNode("div", "grid");
  private readonly body = branchNode("tbody", "rows");
  private readonly empty = branchNode("p", "empty", "No matching rows.");
  private readonly details = branchNode("dl", "details");
  private readonly modes = new Map<BranchTable.Mode, HTMLButtonElement>();
  private readonly headers = new Map<BranchTable.Column, HTMLTableCellElement>();
  private mode: BranchTable.Mode = "all";
  private order: BranchTable.Order = { column: "committedAt", descending: true };
  private trigger?: HTMLElement;
  private report?: BranchReport;
  private picked?: BranchTable.Row;
  private active?: HTMLTableRowElement;
  private pending?: AbortController;
  private job = Promise.resolve();

  constructor(private readonly read: BranchesRead) {
    const title = branchNode("strong", "title", "Branches & Worktrees");
    const tools = branchNode("div", "tools");
    this.message.setAttribute("role", "status");
    tools.append(title, this.message, managerButton("Close", () => this.close(), "", "branches-close"));
    const baseLine = branchNode("div", "comparison");
    const label = branchNode("label", "label", "Local base");
    label.htmlFor = this.base.id;
    this.base.onchange = () => { this.compare.disabled = this.chosenBase() === undefined; };
    baseLine.append(label, this.base, this.compare, this.summary);
    const filters = branchNode("div", "filters");
    for (const mode of ["all", "branches", "worktrees"] as const) {
      const button = managerButton(mode[0].toUpperCase() + mode.slice(1), () => {
        this.mode = mode;
        this.render();
      }, "", "branches-" + mode);
      this.modes.set(mode, button);
      filters.append(button);
    }
    this.search.type = "search";
    this.search.maxLength = 256;
    this.search.autocomplete = "off";
    this.search.spellcheck = false;
    this.search.placeholder = "Branch, tracking ref, SHA, subject or path";
    this.search.setAttribute("aria-label", this.search.placeholder);
    managerText(this.search, () => this.render(), () => this.active?.focus(), event => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      if (!this.search.value) return this.close();
      this.search.value = "";
      this.render();
    });
    this.count.setAttribute("role", "status");
    filters.append(this.search, this.count);
    const table = managerNode("table");
    table.setAttribute("aria-label", "Local branch tips and worktree HEADs");
    const head = managerNode("thead");
    const columns = managerNode("tr");
    for (const [column, label] of branchColumns) {
      const header = branchNode("th", column);
      header.scope = "col";
      const sort = managerButton(label, () => {
        const descending = this.order.column === column ? !this.order.descending : BranchTable.dateColumn(column);
        this.order = { column, descending };
        this.render();
      });
      if (column === "merged") sort.title = "Is the tip reachable from this local base commit?";
      if (column === "upstream") sort.title = "Configured name only. Remote state is unknown.";
      header.append(sort);
      columns.append(header);
      this.headers.set(column, header);
    }
    head.append(columns);
    table.append(head, this.body);
    this.grid.append(table, this.empty);
    const note = branchNode("div", "note",
      "Read-only · Tip in base shows local reachability. Unknown means unverified. " +
      "Table dates are UTC. Details keep original offsets. Current identifies the inspected folder. The Work Target stays pinned. Commit age does not show last use or safe removal.");
    this.dialog.setAttribute("aria-labelledby", title.id);
    this.dialog.append(tools, baseLine, filters, this.grid, this.details, note);
    this.dialog.addEventListener("keydown", event => {
      if (event.metaKey === event.ctrlKey || event.altKey || event.shiftKey ||
          (event.code !== "KeyF" && event.key.toLowerCase() !== "f")) return;
      event.preventDefault();
      if (!event.isComposing && event.keyCode !== 229 && document.activeElement !== this.search) this.search.focus();
    }, true);
    this.dialog.oncancel = event => {
      event.preventDefault();
      // The field handles Escape only after the input method has finished.
      if (document.activeElement !== this.search) this.close();
    };
    document.body.append(this.dialog);
  }

  open(repo: number, revision: number, trigger: HTMLElement): void {
    if (this.dialog.open) return;
    this.trigger = trigger;
    this.mode = "all";
    this.order = { column: "committedAt", descending: true };
    this.search.value = "";
    this.dialog.showModal();
    this.search.focus({ preventScroll: true });
    this.job = this.load(repo, revision);
  }

  settled(): Promise<void> { return this.job; }

  close(): void {
    if (!this.dialog.open) return;
    this.pending?.abort();
    // A completed comparison still owns a native ticket until dismissal.
    void window.sg.closeBranches().catch(() => {});
    this.pending = undefined;
    this.dialog.close();
    this.clear();
    this.picked = undefined;
    this.search.value = "";
    this.trigger?.focus({ preventScroll: true });
    this.trigger = undefined;
  }

  private clear() {
    this.report = undefined;
    this.active = undefined;
    this.base.replaceChildren();
    this.base.disabled = this.compare.disabled = true;
    this.message.textContent = this.message.title = "";
    this.summary.textContent = this.summary.title = this.count.textContent = "";
    this.body.replaceChildren();
    this.details.replaceChildren();
    this.empty.hidden = true;
  }

  private chosenBase() {
    const report = this.report;
    if (!report || this.pending || !this.base.value) return;
    // Sorted and filtered positions have no authority. Each option holds
    // the original local branch row in the native snapshot.
    const index = Number(this.base.value);
    const row = report.rows[index];
    return row?.branch && row.branch !== report.base ? index : undefined;
  }

  private changeBase() {
    const report = this.report;
    const index = this.chosenBase();
    if (!report || index === undefined) return;
    this.job = this.load(report.repo, report.revision, { ticket: report.ticket, row: index });
  }

  private async load(repo: number, revision: number, choice: Parameters<BranchesRead>[0]["choice"] = null) {
    const prior = this.report;
    const job = new AbortController();
    this.pending = job;
    this.clear();
    this.message.textContent = "Reading local snapshot…";
    try {
      const reply = await this.read({ repo, revision, choice }, job.signal);
      if (this.pending !== job) return;
      const current = reply.rows[reply.current];
      const base = reply.rows.findIndex(row => row.branch === reply.base && row.sha === reply.baseSha);
      if (reply.repo !== repo || reply.revision !== revision || !reply.ticket || !current?.path ||
          !reply.base || !reply.baseSha || base < 0) throw Error();
      if (choice && (!prior || reply.ticket === choice.ticket ||
          !sameBranchRow(prior.rows[prior.current], current) ||
          !sameBranchRow(prior.rows[choice.row], reply.rows[base]))) throw Error();
      this.report = reply;
      this.message.textContent = "Inspected checkout · " + current.path;
      this.message.title = this.message.textContent;
      this.summary.textContent = "Base · refs/heads/" + reply.base + " · " + reply.baseSha;
      this.summary.title = this.summary.textContent;
      reply.rows.forEach((row, index) => {
        if (row.branch) this.base.add(new Option(row.branch, String(index)));
      });
      this.base.value = String(base);
      this.base.disabled = false;
      this.render();
    } catch (error) {
      if (this.pending !== job) return;
      this.clear();
      // Only disclose the fixed registration instruction. Worker errors
      // may contain private details that do not belong in the webview.
      const missing = "Unavailable. Register the main folder and all linked worktrees in this example first.";
      this.message.textContent = error === missing ? missing :
        "Unavailable. Close and reopen to verify this checkout and its local refs.";
      this.message.title = this.message.textContent;
    } finally {
      if (this.pending === job) this.pending = undefined;
    }
  }

  private render() {
    const report = this.report;
    if (!report) return;
    const rows = BranchTable.visibleRows(report.rows, this.mode, this.search.value, this.order);
    const positions = new Map(report.rows.map((row, index) => [row, index]));
    const fragment = document.createDocumentFragment();
    for (const row of rows) {
      const tr = managerNode("tr");
      const original = positions.get(row)!;
      tr.dataset.row = String(original);
      if (original === report.current) tr.dataset.current = "true";
      tr.tabIndex = -1;
      for (const [column] of branchColumns) {
        const cell = tr.insertCell();
        cell.dataset.column = column;
        const value = branchCell(row, column);
        cell.title = column === "sha" || column === "path" || BranchTable.dateColumn(column)
          ? row[column] || value : value;
        if (column === "branch") {
          cell.append(managerNode("span", "", value));
          if (original === report.current) cell.append(managerNode("span", "branch-current", "Current"));
        } else cell.textContent = value;
        if (column === "status") cell.dataset.state = row.status;
      }
      const pick = (index: number) => {
        if (!rows[index]) return;
        this.picked = rows[index];
        this.select(rows[index], this.body.rows[index]);
        this.active?.focus({ preventScroll: true });
        this.active?.scrollIntoView({ block: "nearest", inline: "nearest" });
      };
      tr.onclick = () => pick(tr.sectionRowIndex);
      tr.onkeydown = event => {
        if (event.isComposing || event.keyCode === 229 || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        let index = tr.sectionRowIndex;
        switch (event.key) {
          case "ArrowUp": index--; break;
          case "ArrowDown": index++; break;
          case "Home": index = 0; break;
          case "End": index = rows.length - 1; break;
          default: return;
        }
        event.preventDefault();
        pick(index);
      };
      fragment.append(tr);
    }
    this.body.replaceChildren(fragment);
    const selected = this.picked;
    const previous = selected ? rows.findIndex(row => sameBranchRow(row, selected)) : -1;
    const index = Math.max(previous, 0);
    this.select(rows[index], this.body.rows[index]);
    if (previous >= 0) this.active?.scrollIntoView({ block: "nearest", inline: "nearest" });
    else this.grid.scrollTop = 0;
    this.count.textContent = rows.length + " of " + report.rows.length;
    this.empty.hidden = rows.length > 0;
    for (const [mode, button] of this.modes) button.setAttribute("aria-pressed", String(mode === this.mode));
    for (const [column, th] of this.headers) {
      if (column === this.order.column) th.setAttribute("aria-sort", this.order.descending ? "descending" : "ascending");
      else th.removeAttribute("aria-sort");
    }
  }

  private select(row?: BranchTable.Row, tr?: HTMLTableRowElement) {
    if (this.active) {
      this.active.tabIndex = -1;
      this.active.removeAttribute("aria-selected");
    }
    this.active = tr;
    this.details.replaceChildren();
    if (!tr || !row) return;
    tr.tabIndex = 0;
    tr.setAttribute("aria-selected", "true");
    const kind = row.main ? "Main · " : row.path !== null ? "Linked · " : "";
    const add = (name: string, value: string) => {
      this.details.append(managerNode("dt", "", name), managerNode("dd", "", value));
    };
    add("Branch", branchCell(row, "branch"));
    add("Tip SHA", row.sha);
    add("Subject", branchCell(row, "subject"));
    add("Tracking ref", row.upstream || "—");
    add("Worktree", row.path ?? "No worktree");
    add("Status", kind + BranchTable.statusText(row));
    add("Author date", row.authoredAt || "Unknown");
    add("Committer date", row.committedAt || "Unknown");
    add("Tip in base", BranchTable.reachability(row));
    this.details.scrollTop = 0;
  }
}
