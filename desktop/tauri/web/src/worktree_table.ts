type WorktreeOrder = "name" | "branch" | "date";

function worktreeHeadLabel(row: WorktreeRow): string {
  switch (row.state) {
    case "checked": return row.branch ?? "Detached HEAD";
    case "unborn": return (row.branch ? row.branch + " · " : "") + "Unborn · no commit";
    case "unchecked": return "Not checked";
    case "unavailable": return "Unavailable";
  }
}

function orderedWorktrees(rows: WorktreeRow[], query: string, order: WorktreeOrder, descending: boolean) {
  const key = logSearchKey(query.trim());
  const matches = rows.filter(row => !key || [
    row.name, row.alias, row.path, worktreeHeadLabel(row), row.sha, row.subject,
  ].some(value => value && logSearchKey(value).includes(key)));
  const value = (row: WorktreeRow) => {
    if (order === "name") return row.alias || row.name;
    if (order === "branch") return row.state === "checked" || row.state === "unborn" ? row.branch : null;
    return row.timestamp;
  };
  const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  return matches.sort((a, b) => {
    const left = value(a);
    const right = value(b);
    // An unknown date is neither the newest nor the oldest commit.
    if (left === right) return 0;
    if (left === null) return 1;
    if (right === null) return -1;
    const diff = typeof left === "number" && typeof right === "number"
      ? left - right : collator.compare(String(left), String(right));
    return descending ? -diff : diff;
  });
}

function worktreeNode<K extends keyof HTMLElementTagNameMap>(tag: K, suffix = "", text = "") {
  const el = managerNode(tag, "", text);
  el.id = suffix ? "worktree-heads-" + suffix : "worktree-heads";
  return el;
}

// All interaction stays in the opened snapshot. A table selection must never
// open a checkout, move a Work pin or initiate a background Git read.
class WorktreeTable {
  private readonly dialog = worktreeNode("dialog");
  private readonly search = managerInput("worktree-heads-search", "Name, alias, branch, SHA, subject or path", "");
  private readonly count = worktreeNode("span", "count");
  private readonly previous = managerButton("Previous", () => this.page(-1), "", "worktree-heads-prev");
  private readonly next = managerButton("Next", () => this.page(1), "", "worktree-heads-next");
  private readonly headers = new Map<WorktreeOrder, HTMLTableCellElement>();
  private readonly body = worktreeNode("tbody", "rows");
  private readonly empty = worktreeNode("p", "empty", "No matching worktrees.");
  private readonly detail = worktreeNode("dl", "detail");
  private static readonly pageSize = 100;
  private trigger?: HTMLButtonElement;
  private rows: WorktreeRow[] = [];
  private matches: WorktreeRow[] = [];
  private active?: HTMLTableRowElement;
  private picked?: WorktreeRow;
  private start = 0;
  private order: WorktreeOrder = "name";
  private descending = false;

  constructor() {
    const title = worktreeNode("strong", "title", "Worktree HEADs");
    const tools = worktreeNode("div", "tools");
    this.search.type = "search";
    this.search.maxLength = 256;
    managerText(this.search, () => this.filter(), () => this.active?.focus(), event => {
      if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
      if (event.key === "Escape") {
        event.preventDefault();
        this.close();
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        this.active?.focus();
      }
    });
    this.count.setAttribute("role", "status");
    tools.append(title, this.search, this.count, this.previous, this.next,
      managerButton("Close", () => this.close(), "", "worktree-heads-close"));
    const grid = worktreeNode("div", "grid");
    const table = managerNode("table");
    table.setAttribute("aria-label", "Registered worktrees and their last observed HEADs");
    const head = managerNode("thead");
    const columns = managerNode("tr");
    const column = (title: string, order?: WorktreeOrder) => {
      const th = managerNode("th");
      th.scope = "col";
      if (order) {
        const button = managerButton(title, () => {
          this.descending = this.order === order ? !this.descending : order === "date";
          this.order = order;
          this.filter();
        });
        button.dataset.sort = order;
        th.append(button);
        this.headers.set(order, th);
      } else th.textContent = title;
      columns.append(th);
    };
    column("Name", "name");
    column("Local branch", "branch");
    column("HEAD");
    column("Commit subject");
    column("Committer date (UTC)", "date");
    column("Working state");
    head.append(columns);
    table.append(head, this.body);
    grid.append(table, this.empty);
    const note = worktreeNode("div", "note",
      "Last local observations only. Use Refresh in Manager to verify registered HEADs. " +
      "Open a worktree’s log in Work for missing commit details. Commit time does not indicate last use or safe removal.");
    this.dialog.setAttribute("aria-labelledby", title.id);
    this.dialog.append(tools, note, grid, this.detail);
    this.dialog.addEventListener("keydown", event => {
      if (event.key === "Escape" && document.activeElement !== this.search &&
          !event.isComposing && event.keyCode !== 229 && !event.repeat) {
        event.preventDefault();
        this.close();
        return;
      }
      if (event.ctrlKey === event.metaKey || event.altKey || event.shiftKey ||
          (event.code !== "KeyF" && event.key.toLowerCase() !== "f")) return;
      event.preventDefault();
      if (!event.isComposing && event.keyCode !== 229 && document.activeElement !== this.search) this.search.focus();
    }, true);
    this.dialog.oncancel = event => {
      // managerText owns Escape while an IME may still be composing.
      event.preventDefault();
      if (document.activeElement !== this.search) this.close();
    };
    document.body.append(this.dialog);
  }

  isOpen() { return this.dialog.open; }

  open(rows: WorktreeRow[], trigger: HTMLButtonElement) {
    if (this.dialog.open) return;
    this.trigger = trigger;
    this.rows = rows;
    this.order = "name";
    this.descending = false;
    this.dialog.showModal();
    this.search.focus({ preventScroll: true });
    this.filter();
  }

  close() {
    if (!this.dialog.open) return;
    this.dialog.close();
    this.search.value = "";
    this.rows = this.matches = [];
    this.active = this.picked = undefined;
    this.body.replaceChildren();
    this.detail.replaceChildren();
    this.trigger?.focus({ preventScroll: true });
    this.trigger = undefined;
  }

  private filter() {
    this.matches = orderedWorktrees(this.rows, this.search.value, this.order, this.descending);
    for (const [column, th] of this.headers) {
      if (column === this.order) th.setAttribute("aria-sort", this.descending ? "descending" : "ascending");
      else th.removeAttribute("aria-sort");
    }
    // Distinct checkouts can share every displayed label and the same SHA.
    this.select(Math.max(0, this.matches.findIndex(row => row.id === this.picked?.id)), true);
  }

  private page(direction: number) {
    this.select(this.start + direction * WorktreeTable.pageSize);
  }

  private select(index: number, refresh = false) {
    const row = this.matches[index];
    if (!refresh && !row) return;
    const size = WorktreeTable.pageSize;
    const start = Math.floor(index / size) * size;
    if (refresh || start !== this.start) this.renderPage(start);
    if (this.active) {
      this.active.tabIndex = -1;
      this.active.removeAttribute("aria-selected");
    }
    this.active = this.body.rows[index - start];
    this.detail.replaceChildren();
    if (!row || !this.active) return;
    this.active.tabIndex = 0;
    this.active.setAttribute("aria-selected", "true");
    if (!refresh) {
      this.picked = row;
      this.active.focus({ preventScroll: true });
    }
    this.active.scrollIntoView({ block: "nearest", inline: "nearest" });
    const add = (title: string, suffix: string, value: string) => {
      this.detail.append(managerNode("dt", "", title), worktreeNode("dd", suffix, value));
    };
    add(row.main ? "Main" : "Linked", "name", row.name + " · " + worktreeHeadLabel(row));
    add("Folder", "path", row.path ?? "Unavailable");
    add("HEAD SHA", "sha", row.sha ?? "—");
    add("Subject", "subject", row.subject === null ? "—" : row.subject || "(no subject)");
    const details = row.evidence === "log" ? "Worktree log" :
      row.evidence === "ref" ? "Matching local tip in this family’s log" : "Not loaded";
    add("Commit details", "evidence", row.state === "checked" ? details : worktreeHeadLabel(row));
    this.detail.scrollTop = 0;
  }

  private renderPage(start: number) {
    this.start = start;
    const total = this.matches.length;
    const end = Math.min(total, start + WorktreeTable.pageSize);
    this.previous.hidden = this.next.hidden = total <= WorktreeTable.pageSize;
    this.previous.disabled = start === 0;
    this.next.disabled = end === total;
    const range = this.next.hidden ? "" : " · " + (start + 1) + "–" + end;
    this.count.textContent = total + " of " + this.rows.length + range;
    this.empty.hidden = total > 0;
    const fragment = document.createDocumentFragment();
    for (let i = start; i < end; i++) {
      const row = this.matches[i];
      const tr = managerNode("tr");
      tr.dataset.id = String(row.id);
      tr.dataset.state = row.state;
      tr.tabIndex = -1;
      const cell = (text: string, title = text) => {
        const td = tr.insertCell();
        td.textContent = text;
        td.title = title;
        return td;
      };
      const name = cell("", row.path ?? row.name);
      const label = managerNode("div");
      label.append(managerNode("span", "", row.alias || row.name));
      if (row.viewing) label.append(managerNode("span", "head-marker", "Viewing"));
      if (row.target) label.append(managerNode("span", "head-marker", "Work Target"));
      name.append(label);
      cell(worktreeHeadLabel(row));
      cell(row.sha?.slice(0, 12) ?? "—", row.sha ?? "—");
      cell(row.subject === null ? "—" : row.subject || "(no subject)");
      cell(row.timestamp === null ? "Unknown" :
        new Date(row.timestamp * 1000).toISOString().replace("T", " ").replace(".000Z", ""));
      cell(row.state === "unavailable" ? "Unavailable" : "Unknown (not checked)");
      tr.onclick = () => this.select(i);
      tr.onkeydown = event => {
        if (event.isComposing || event.keyCode === 229 || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        let index: number;
        switch (event.key) {
          case "ArrowUp": index = i - 1; break;
          case "ArrowDown": index = i + 1; break;
          case "Home": index = 0; break;
          case "End": index = total - 1; break;
          default: return;
        }
        event.preventDefault();
        this.select(index);
      };
      fragment.append(tr);
    }
    this.body.replaceChildren(fragment);
  }
}
