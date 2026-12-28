type FollowCounts = ReadonlyMap<number, { added: number | null; removed: number | null }>;

function followStatus(row: SelectedPath) {
  return [...new Set(row.changes.map(change => selectedChange(change)))].join(", ");
}

// The lower list follows the log, so replacing a report must never move focus.
// Only a user action on a row can start a comparison.
class FollowPaths {
  private report?: SelectedReport;
  private current?: HTMLButtonElement;
  private sort?: "added" | "removed";
  private descending = false;
  private readonly buttons = new Map<number, HTMLButtonElement>();
  private updateCounts?: (counts: FollowCounts | null) => void;

  constructor(readonly root: HTMLElement, private readonly select: (id: number) => void,
              private readonly compare: (id: number) => void) {
    root.onkeydown = event => this.navigate(event);
  }

  clear() {
    this.report = undefined;
    this.current = undefined;
    this.sort = undefined;
    this.updateCounts = undefined;
    this.buttons.clear();
    this.root.replaceChildren();
  }

  render(report: SelectedReport, mode: SelectedLayout, active: number | null, counts: FollowCounts | null) {
    const same = report === this.report;
    if (!same) this.sort = undefined;
    if (same && active === null && this.current) active = Number(this.current.dataset.followRow);
    if (same && this.root.dataset.mode === mode) {
      this.updateCounts?.(counts);
      if (active !== null) this.mark(this.buttons.get(active));
      return;
    }

    this.report = report;
    this.root.dataset.mode = mode;
    this.current = undefined;
    this.updateCounts = undefined;
    this.buttons.clear();
    const fragment = document.createDocumentFragment();
    for (const source of report.sources) {
      const rows = report.rows.filter(row => row.source === source.source);
      const title = source.name + " · " + source.path;
      const heading = selectedNode("div");
      heading.className = "follow-source";
      heading.title = title;
      heading.append(selectedNode("bdi", source.name), selectedNode("bdi", source.path));
      fragment.append(heading);
      if (!rows.length) {
        fragment.append(selectedNode("p", "No changed paths."));
        continue;
      }
      const duplicates = selectedDuplicates(rows);
      const sameName = mode === "list" ? selectedDuplicates(rows, selectedBasename) : null;
      const folders = new Map<string, HTMLDetailsElement>();
      for (const row of rows) {
        let parent: ParentNode = fragment;
        let depth = 0, prefix = "";
        // Keep an unbounded Git path from producing unbounded DOM nesting.
        while (mode === "tree" && depth < Math.min(8, row.parts.length - 1)) {
          const part = row.parts[depth++];
          prefix += part + "/";
          let folder = folders.get(prefix);
          if (!folder) {
            folder = selectedNode("details");
            folder.open = true;
            const label = selectedNode("summary");
            label.append(selectedNode("bdi", part + "/"));
            folder.append(label);
            parent.append(folder);
            folders.set(prefix, folder);
          }
          parent = folder;
        }
        const name = mode === "list" ? selectedBasename(row) : row.parts.slice(depth).join("/");
        const suffix = duplicates.has(row.label.normalize("NFC")) ? " · #" + (row.id + 1) : "";
        const button = selectedAction("", "", () => this.choose(row.id, button));
        button.dataset.followRow = String(row.id);
        button.title = row.label + suffix + " · " + followStatus(row) + " · " + title;
        button.setAttribute("aria-label", button.title);
        button.tabIndex = this.buttons.size ? -1 : 0;
        button.ondblclick = () => this.choose(row.id, button, true);
        button.append(selectedNode("bdi", name + suffix));
        if (sameName?.has(name.normalize("NFC"))) {
          button.append(selectedNode("bdi", row.parts.slice(0, -1).join("/") || "."));
        }
        this.buttons.set(row.id, button);
        if (mode !== "table") parent.append(button);
      }
      if (mode === "table") {
        const single = report.selected.length === 1 && report.selected[0].source === source.source;
        fragment.append(this.table(rows, title, single, counts));
      }
    }
    this.root.replaceChildren(fragment);
    this.root.scrollTop = 0;
    if (active !== null) {
      const button = this.buttons.get(active);
      this.mark(button);
      if (same) button?.scrollIntoView({ block: "nearest" });
    }
  }

  private table(rows: SelectedPath[], title: string, single: boolean, counts: FollowCounts | null) {
    const table = selectedNode("table"), head = selectedNode("thead"), body = selectedNode("tbody");
    const header = selectedNode("tr");
    table.setAttribute("aria-label", "Changed files in " + title);
    for (const label of ["Path", "Status"]) {
      const th = selectedNode("th", label);
      th.scope = "col";
      header.append(th);
    }
    head.append(header);
    table.append(head, body);
    const cells: { id: number; tr: HTMLTableRowElement; added: HTMLTableCellElement; removed: HTMLTableCellElement }[] = [];
    for (const row of rows) {
      const button = this.buttons.get(row.id)!;
      const tr = selectedNode("tr"), path = selectedNode("td");
      path.append(button);
      const cell = (text = "") => {
        const td = selectedNode("td", text);
        td.onclick = () => button.click();
        td.ondblclick = () => this.choose(row.id, button, true);
        tr.append(td);
        return td;
      };
      tr.append(path);
      cell(followStatus(row));
      if (single) cells.push({ id: row.id, tr, added: cell(), removed: cell() });
      body.append(tr);
    }
    if (!single) return table;

    const headings = (["added", "removed"] as const).map(column => {
      const th = selectedNode("th");
      th.scope = "col";
      const button = selectedAction("Lines " + column, "", () => {
        if (!counts || !this.root.contains(button)) return;
        this.descending = this.sort === column && !this.descending;
        this.sort = column;
        order();
      });
      button.dataset.followSort = column;
      th.append(button);
      header.append(th);
      return { column, th, button };
    });
    const order = () => {
      for (const { column, th, button } of headings) {
        button.disabled = !counts;
        const active = counts && this.sort === column;
        th.setAttribute("aria-sort", active ? (this.descending ? "descending" : "ascending") : "none");
      }
      const sort = this.sort;
      if (!counts || !sort) return;
      const ordered = cells.slice().sort((a, b) => {
        const left = counts?.get(a.id)?.[sort] ?? null, right = counts?.get(b.id)?.[sort] ?? null;
        if (left === null || right === null) return Number(left === null) - Number(right === null);
        return this.descending ? right - left : left - right;
      });
      body.replaceChildren(...ordered.map(cell => cell.tr));
    };
    // Counts may arrive between clicks. Update cells without replacing the
    // buttons, or a slower response could break double-click and keyboard use.
    let populated = false;
    this.updateCounts = values => {
      if (populated && counts === values) return;
      populated = true;
      counts = values;
      for (const cell of cells) {
        const value = counts?.get(cell.id);
        cell.added.textContent = String(value?.added ?? "—");
        cell.removed.textContent = String(value?.removed ?? "—");
      }
      order();
    };
    this.updateCounts(counts);
    return table;
  }

  private mark(button?: HTMLButtonElement) {
    if (!button || button === this.current) return;
    const previous = this.current ?? this.buttons.values().next().value;
    if (previous) {
      previous.tabIndex = -1;
      previous.removeAttribute("aria-current");
    }
    this.current = button;
    button.tabIndex = 0;
    button.setAttribute("aria-current", "true");
  }

  private choose(id: number, button: HTMLButtonElement, open = false) {
    if (this.buttons.get(id) !== button) return;
    if (button !== this.current) {
      this.mark(button);
      this.select(id);
    }
    if (open && this.buttons.get(id) === button) this.compare(id);
  }

  private navigate(event: KeyboardEvent) {
    if (event.isComposing || event.keyCode === 229 || event.defaultPrevented ||
        event.altKey || event.metaKey || event.shiftKey || event.ctrlKey) return;
    const target = event.target;
    if (event.key === "Enter" && target instanceof HTMLButtonElement && target.dataset.followRow !== undefined) {
      event.preventDefault();
      if (!event.repeat) this.choose(Number(target.dataset.followRow), target, true);
      return;
    }
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    const items = [...this.root.querySelectorAll<HTMLElement>("[data-follow-row],summary")]
      .filter(item => item.getClientRects().length);
    const index = items.indexOf(target as HTMLElement);
    if (index < 0) return;
    event.preventDefault();
    const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 :
      index + (event.key === "ArrowDown" ? 1 : -1);
    const item = items[next];
    if (!item) return;
    item.focus();
    if (item instanceof HTMLButtonElement) item.click();
  }
}
