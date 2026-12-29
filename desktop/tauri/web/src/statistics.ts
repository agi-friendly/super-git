// The patch is always against the first parent. Keep selection by the
// original Details index even when a table folds a delete/add into R100.
type ChangedFilesMode = "tree" | "list" | "table";
type CountColumn = "added" | "removed";

function statisticsMatch(details: RevisionDetails, parent: number | null, stats: FileStatistics): boolean {
  const merge = details.parents.length > 1;
  if (merge ? !parent || !Number.isInteger(parent) || !details.parents[parent - 1] : parent !== null) return false;
  if (stats.commit !== details.sha || stats.parent_count !== details.parents.length ||
      stats.parent !== (details.parents[(parent ?? 1) - 1] ?? null) || stats.rows.length > 4096) return false;
  const first = !parent || parent === 1;
  const seen = new Set<number>();
  function consume(index: number | null, status: string) {
    if (!first) return index === null;
    if (index === null || !Number.isInteger(index) || seen.has(index) ||
        details.files[index]?.status !== status) return false;
    seen.add(index);
    return true;
  }
  const validCount = (n: number | null) => n === null || (Number.isSafeInteger(n) && n >= 0);
  for (const file of stats.rows) {
    const rename = file.status === "R100";
    if (!file.label || !["A", "D", "M", "T", "R100"].includes(file.status) ||
        !validCount(file.added) || !validCount(file.removed) ||
        (file.added === null) !== (file.removed === null) ||
        !consume(file.index, rename ? "A" : file.status)) return false;
    if (rename ? !file.original_label || !consume(file.original_index, "D")
               : file.original_label !== null || file.original_index !== null) return false;
  }
  return !first || seen.size === details.files.length;
}

function statisticOrder(rows: FileStatistic[], query: string, sort?: CountColumn, descending = false) {
  const indices = rows.map((_, i) => i).filter(i => !query ||
    [rows[i].label, rows[i].original_label ?? ""].some(path => logSearchKey(path).includes(query)));
  if (sort) indices.sort((a, b) => {
    const x = rows[a][sort], y = rows[b][sort];
    // A binary file or submodule never sorts as a zero-line edit.
    if (x === null || y === null) return Number(x === null) - Number(y === null);
    return descending ? y - x : x - y;
  });
  return indices;
}

interface ChangedFilesContext {
  ticket: string;
  details: RevisionDetails;
  available: boolean;
  plainTable?: boolean;
  displayedCounts?: boolean;
  preference: { mode: ChangedFilesMode };
  current(): boolean;
  copyFiles?(files: FileContextSelection): void;
  jump(index: number): void;
  filter: HTMLInputElement;
  count: HTMLElement;
  list: HTMLElement;
}

class ChangedFiles {
  private readonly controls = revisionNode("div", "", "revision-modes");
  private readonly parent = revisionNode("select", "", "statistics-parent");
  private readonly status = revisionNode("div", "", "statistics-status");
  private readonly retry = revisionButton("Retry", () => this.load(), "statistics-retry");
  private selected = -1;
  private readonly buttons: HTMLButtonElement[] = [];
  private focusRow?: HTMLButtonElement;
  private sort?: CountColumn;
  private descending = false;
  private request?: AbortController;
  private stats?: FileStatistics;
  private patchRows?: FileStatistic[];
  private choices?: FileContextChoices;
  pending = Promise.resolve();

  private get canShowTable() {
    return this.context.available || this.context.plainTable || this.context.displayedCounts;
  }

  constructor(private readonly context: ChangedFilesContext) {
    const { details, filter, preference } = context;
    for (const mode of ["tree", "list", "table"] as const) {
      const button = revisionButton(mode[0].toUpperCase() + mode.slice(1),
        () => this.show(mode), "revision-" + mode + "-mode");
      if (mode === "table" && !this.canShowTable) {
        button.disabled = true;
        button.title = "Line counts require the main macOS Manager Practice window.";
      }
      this.controls.append(button);
    }
    this.controls.setAttribute("role", "group");
    this.controls.setAttribute("aria-label", "Changed files view");
    this.parent.setAttribute("aria-label", "Compare merge against parent");
    this.parent.append(new Option("Choose a parent…", ""));
    if (details.parents.length > 1) details.parents.forEach((sha, i) =>
      this.parent.append(new Option("Parent " + (i + 1) + " · " + sha, String(i + 1))));
    this.parent.onchange = () => this.load();
    this.status.setAttribute("role", "status");
    filter.before(this.controls, this.parent);
    filter.after(this.status, this.retry);
    this.show(preference.mode === "table" && !this.canShowTable ? "tree" : preference.mode);
  }

  close() {
    this.request?.abort();
    this.choices?.close();
    this.controls.remove();
    this.parent.remove();
    this.status.remove();
    this.retry.remove();
    this.context.list.removeAttribute("data-mode");
    this.context.list.removeAttribute("tabindex");
  }

  private show(mode: ChangedFilesMode) {
    const { list, preference, details, available } = this.context;
    if (list.dataset.mode === mode || (mode === "table" && !this.canShowTable)) return;
    this.request?.abort();
    this.stats = undefined;
    this.status.textContent = this.canShowTable ? "" : "Table requires the main macOS Manager Practice window.";
    if (mode === "table" && !available) {
      if (this.context.displayedCounts) {
        // The visible patch already proves this first-parent comparison.
        // Sorting and filtering must never request another parent or Git read.
        const base = details.parents.length > 1 ? "parent 1" : details.parents.length ? "parent" : "empty tree";
        this.status.textContent = "Patch lines · " + base + " → commit · — unavailable";
        if (!this.patchRows) {
          const counts = displayedPatchCounts(details);
          this.patchRows = details.files.map((file, index) => ({
            index, label: changeLabel(file.path), status: file.status, original_label: null, original_index: null, ...counts[index],
          }));
        }
      } else this.status.textContent = "Path and status only. Open Space Manager for line counts.";
    }
    this.retry.hidden = true;
    list.dataset.mode = preference.mode = mode;
    for (const button of this.controls.querySelectorAll("button")) {
      button.setAttribute("aria-pressed", String(button.id === "revision-" + mode + "-mode"));
    }
    this.parent.hidden = !available || mode !== "table" || details.parents.length <= 1;
    if (mode === "table" && available) this.load();
    else this.render();
  }

  private load() {
    const { details, preference, available } = this.context;
    if (!available || preference.mode !== "table") return;
    this.request?.abort();
    this.stats = undefined;
    this.retry.hidden = true;
    this.render();
    if (details.parents.length > 64) {
      this.status.textContent = "This merge exceeds the table limit of 64 parents.";
      return;
    }
    const parent = this.parent.value ? Number(this.parent.value) : null;
    if (details.parents.length > 1 && !parent) {
      this.status.textContent = "Choose a parent for the table. The patch compares parent 1.";
      return;
    }
    this.request = new AbortController();
    this.pending = this.read(parent, this.request.signal);
  }

  private async read(parent: number | null, signal: AbortSignal) {
    const { details, ticket, current } = this.context;
    this.status.textContent = "Reading line counts…";
    try {
      if (!current()) throw Error();
      const stats = await window.sg.statistics({ ticket, parent }, signal);
      if (signal.aborted) return;
      if (!current() || !statisticsMatch(details, parent, stats)) throw Error();
      this.stats = stats;
      const note = parent && parent > 1 ? "Table only for parent " + parent + ". Patch stays on parent 1. " : "";
      this.status.textContent = note + "— Unknown (binary or submodule). R100 combines identical moves.";
      this.render();
    } catch {
      if (signal.aborted) return;
      this.stats = undefined;
      this.status.textContent = "Could not verify line counts. Retry or reopen a smaller commit.";
      this.retry.hidden = false;
    }
  }

  render() {
    const { preference, filter, list, count } = this.context;
    const key = logSearchKey(filter.value);
    this.choices?.close();
    this.choices = undefined;
    list.replaceChildren();
    this.focusRow = undefined;
    this.buttons.length = 0;
    count.textContent = "";
    if (preference.mode === "table") {
      if (this.stats) this.table(this.stats.rows, key);
      else if (this.patchRows) this.table(this.patchRows, key);
      // The standalone log has a first-parent path list, but no count grant.
      else if (!this.context.available && this.context.plainTable) {
        this.table(this.context.details.files.map((file, index) => ({
          index, label:file.path, status:file.status, original_label:null,
          original_index:null, added:null, removed:null,
        })), key);
      }
    } else {
      // Statistics can fold two endpoints or show a different parent.
      // Only the original Details indices are eligible for context.
      if (this.context.copyFiles && this.context.details.files.length) {
        this.choices = new FileContextChoices(this.context, this.context.copyFiles);
      }
      this.paths(key, preference.mode);
    }
    this.focusRow ??= this.buttons[0];
    if (this.focusRow) {
      this.focusRow.tabIndex = 0;
      this.focusRow.scrollIntoView({ block: "nearest" });
    }
    // A different merge parent has no links to the first-parent patch.
    list.tabIndex = this.buttons.length ? -1 : 0;
  }

  focus() {
    if (this.focusRow && !this.focusRow.closest("details:not([open])")) this.focusRow.focus();
    else (this.buttons.find(row => !row.closest("details:not([open])")) ?? this.context.list).focus();
  }

  reveal(index: number) {
    const row = this.buttons.find(button => button.dataset.revisionEntry === String(index));
    if (!row) return;
    row.click();
    row.focus({ preventScroll: true });
    row.scrollIntoView({ block: "nearest" });
  }

  private paths(key: string, mode: "tree" | "list") {
    const { list, details, count } = this.context;
    const duplicates = new Set<string>();
    const names = details.files.map(file => file.path.slice(file.path.lastIndexOf("/") + 1));
    if (mode === "list") {
      const seen = new Set<string>();
      for (const name of names) {
        const normalized = logSearchKey(name);
        if (seen.has(normalized)) duplicates.add(normalized);
        seen.add(normalized);
      }
    }
    const folders = new Map<string, HTMLDetailsElement>();
    const fragment = document.createDocumentFragment();
    let shown = 0;
    details.files.forEach(({ path, status }, i) => {
      if (key && !logSearchKey(path).includes(key)) return;
      shown++;
      let target: HTMLElement | DocumentFragment = fragment;
      const parts = path.split("/");
      // Cap the DOM nesting independently of repository depth.
      if (mode === "tree") {
        let prefix = "";
        for (const name of parts.splice(0, Math.min(8, parts.length - 1))) {
          prefix += name + "/";
          let folder = folders.get(prefix);
          if (!folder) {
            folder = revisionNode("details");
            folder.open = true;
            const choices = this.choices;
            if (choices) folder.ontoggle = () => { if (!folder?.open) choices.folderClosed(); };
            folder.append(revisionNode("summary", changeLabel(name) + "/"));
            folders.set(prefix, folder);
            target.append(folder);
          }
          target = folder;
        }
      }
      const label = changeLabel(mode === "tree" ? parts.join("/") : names[i]);
      const button = this.rowButton(i, status + " · " + changeLabel(path));
      button.append(revisionNode("span", status), revisionNode("bdi", label));
      if (mode === "list" && duplicates.has(logSearchKey(names[i]))) {
        const directory = path.slice(0, path.lastIndexOf("/") + 1) || "./";
        button.append(revisionNode("small", changeLabel(directory)));
      }
      target.append(this.choices ? this.choices.row(i, button) : button);
    });
    list.append(fragment);
    count.textContent = shown + " of " + details.files.length + " changed files";
  }

  private table(rows: FileStatistic[], key: string) {
    const { list, count } = this.context;
    const order = statisticOrder(rows, key, this.sort, this.descending);
    const table = revisionNode("table", "", "statistics-table");
    const head = table.createTHead().insertRow();
    head.append(revisionNode("th", "Path"), revisionNode("th", "Status"));
    for (const column of ["added", "removed"] as const) {
      const th = revisionNode("th");
      const active = this.sort === column;
      const text = "Lines " + column + (active ? (this.descending ? " ↓" : " ↑") : "");
      if (!this.context.available && !this.patchRows) {
        th.textContent = text;
        head.append(th);
        continue;
      }
      const id = "statistics-" + column;
      th.setAttribute("aria-sort", active ? (this.descending ? "descending" : "ascending") : "none");
      th.append(revisionButton(text, () => {
        this.descending = active && !this.descending;
        this.sort = column;
        this.render();
        ui(id).focus({ preventScroll: true });
      }, id));
      head.append(th);
    }
    const body = table.createTBody();
    for (const i of order) {
      const item = rows[i];
      const row = body.insertRow();
      row.dataset.statistic = String(i);
      const name = (item.original_label ? item.original_label + " → " : "") + item.label;
      const path = row.insertCell();
      path.title = name;
      if (item.index !== null) {
        const button = this.rowButton(item.index, name, item.original_index);
        button.append(revisionNode("bdi", name));
        path.append(button);
        row.onclick = event => {
          if (!button.contains(event.target as Node)) button.click();
        };
      } else path.textContent = name;
      row.insertCell().textContent = item.status;
      row.insertCell().textContent = String(item.added ?? "—");
      row.insertCell().textContent = String(item.removed ?? "—");
    }
    list.append(table);
    count.textContent = order.length + " of " + rows.length + " changed files";
  }

  private rowButton(index: number, title: string, original: number | null = null) {
    const button = revisionButton("", () => {
      if (this.focusRow) {
        this.focusRow.tabIndex = -1;
        this.focusRow.setAttribute("aria-pressed", "false");
      }
      this.focusRow = button;
      button.tabIndex = 0;
      button.setAttribute("aria-pressed", "true");
      this.selected = index;
      this.context.jump(index);
    });
    const active = index === this.selected || original === this.selected;
    if (active) this.focusRow = button;
    button.tabIndex = -1;
    button.dataset.revisionEntry = String(index);
    button.title = title;
    button.setAttribute("aria-label", title);
    button.setAttribute("aria-pressed", String(active));
    const position = this.buttons.push(button) - 1;
    button.onkeydown = event => {
      if (event.isComposing || event.keyCode === 229 || event.key === "Process") return;
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      for (let i = position + step; i >= 0 && i < this.buttons.length; i += step) {
        const next = this.buttons[i];
        if (next.closest("details:not([open])")) continue;
        next.focus();
        next.click();
        break;
      }
    };
    return button;
  }
}
