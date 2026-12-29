interface SelectedReport {
  selected: {
    source: number;
    commit: string;
    parent: string | null;
    parent_count: number;
    parent_number: number | null;
  }[];
  rows: {
    source: number;
    id: number;
    label: string;
    parts: string[];
    changes: { selected: number; kind: string; counterpart: number | null }[];
  }[];
  sources: { source: number; name: string; path: string }[];
}

type SelectedDiff =
  | { kind: "accumulated"; base: string | null; revision: string; selected: string[];
      no_net_changes: boolean; text: string | null }
  | { kind: "separate"; reason: string;
      edges: { commit: string; parent: string | null; text: string | null }[] };

type SelectedPath = SelectedReport["rows"][number];
type SelectedLayout = "tree" | "list" | "table";
type SelectedOpening = "button" | "pinned" | "momentary";

function selectedNode<T extends keyof HTMLElementTagNameMap>(tag: T, text = "", id = "") {
  const node = document.createElement(tag);
  if (id) node.id = id;
  node.textContent = text;
  return node;
}

function selectedAction(text: string, id: string, action: () => void) {
  const button = selectedNode("button", text, id);
  button.type = "button";
  button.onclick = action;
  return button;
}

// Both viewers float above Work. Moving one exposes the other side of the
// log without changing its viewport, reading position or selected commits.
function fileViewerControls(root: HTMLElement, prefix: "revision" | "selected") {
  root.dataset.dock = "right";
  const dock = selectedAction("Move left", prefix + "-dock", () => {
    if (root.inert) return;
    const left = root.dataset.dock === "right";
    root.dataset.dock = left ? "left" : "right";
    dock.textContent = left ? "Move right" : "Move left";
  });
  dock.setAttribute("aria-controls", root.id);
  dock.title = "Move the viewer to reveal the log and current selection";

  const handle = selectedNode("div", "", prefix + "-resize");
  handle.tabIndex = 0;
  handle.setAttribute("role", "separator");
  handle.setAttribute("aria-label", "File viewer height");
  handle.setAttribute("aria-controls", root.id);
  handle.setAttribute("aria-orientation", "horizontal");
  handle.setAttribute("aria-valuemin", "35");
  handle.setAttribute("aria-valuemax", "82");
  let height: number;
  const resize = (percent: number) => {
    height = Math.min(82, Math.max(35, Math.round(percent)));
    root.style.setProperty("--viewer-height", height + "vh");
    handle.setAttribute("aria-valuenow", String(height));
  };
  // By default leave the live changed-file list visible below the viewer.
  resize(53);
  handle.onpointerdown = event => {
    if (root.inert || event.button !== 0) return;
    const initial = height;
    handle.setPointerCapture(event.pointerId);
    handle.onpointermove = move => {
      if (handle.hasPointerCapture(move.pointerId)) resize(initial + 100 * (move.clientY - event.clientY) / window.innerHeight);
    };
  };
  handle.onlostpointercapture = () => { handle.onpointermove = null; };
  handle.onkeydown = event => {
    if (root.inert || event.defaultPrevented || event.isComposing || event.keyCode === 229 ||
        event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    event.preventDefault();
    resize(height + (event.key === "ArrowDown" ? 4 : -4));
  };
  return {dock, handle};
}

function selectedComparison(commit: SelectedReport["selected"][number]) {
  if (!commit.parent_count) return "Root commit · compared with the empty tree";
  const label = commit.parent_count > 1 ? "Merge · first parent of " + commit.parent_count : "Parent";
  return label + " · " + commit.parent;
}

function selectedChange(change: SelectedPath["changes"][number], rows?: SelectedPath[]) {
  const other = change.counterpart === null ? undefined : rows?.[change.counterpart];
  switch (change.kind) {
    case "added": return "Added";
    case "deleted": return "Deleted";
    case "modified": return "Modified";
    case "type_changed": return "Type changed";
    case "renamed_from": return other ? "Renamed to " + other.label : "Rename source";
    case "renamed_to": return other ? "Renamed from " + other.label : "Rename destination";
    default: return "Unknown change";
  }
}

// A path deleted and then recreated may describe a different file. A
// simultaneous add/delete pair may be a move. Only individual comparisons
// are meaningful here; never infer a rename from the displayed names.
function unambiguousPath(report: SelectedReport, row: SelectedPath, ordered: string[]) {
  const order = row.changes.map(c => ordered.indexOf(report.selected[c.selected].commit));
  const last = Math.max(...order);
  const added = new Set<number>(), deleted = new Set<number>();
  for (const file of report.rows) {
    for (const change of file.changes) {
      if (change.kind === "added") added.add(change.selected);
      if (change.kind === "deleted") deleted.add(change.selected);
    }
  }
  return row.changes.every((c, i) => {
    if (c.kind === "deleted") return order[i] === last && !added.has(c.selected);
    if (c.kind === "added") return !deleted.has(c.selected);
    return c.kind === "modified";
  });
}

// The host owns comparison authority. Check that the returned edges also
// describe the pinned selection before labeling a patch as accumulated.
function selectedDiffMatches(report: SelectedReport, row: SelectedPath, diff: SelectedDiff, ordinary = false) {
  const text = (value: unknown) => value === null || typeof value === "string";
  const rename = row.changes.some(c => c.kind === "renamed_from" || c.kind === "renamed_to");
  const merge = report.selected.some(c => c.parent_count > 1);
  if (diff.kind === "separate") {
    const gap = "Selected commits are not one contiguous first-parent chain.";
    const recognized = ordinary ?
      (merge ? diff.reason === "A merge is selected. Each comparison uses parent 1." :
        diff.reason === gap || diff.reason === "Path history is ambiguous. Showing individual selected comparisons.") :
      diff.reason === (rename ? "Renamed path: individual selected comparisons." : gap);
    return recognized && diff.edges.length === row.changes.length &&
      diff.edges.every((edge, i) => {
        const expected = report.selected[row.changes[i].selected];
        return expected.source === row.source && expected.commit === edge.commit &&
          expected.parent === edge.parent && text(edge.text);
      });
  }
  if (diff.kind !== "accumulated" || rename || !text(diff.text) ||
      typeof diff.no_net_changes !== "boolean" || (diff.no_net_changes && diff.text !== null) ||
      diff.selected.length !== report.selected.length || diff.selected.length < 1) return false;
  const commits = new Map(report.selected.map(c => [c.commit, c]));
  if (commits.size !== report.selected.length || new Set(diff.selected).size !== commits.size ||
      diff.revision !== diff.selected[diff.selected.length - 1] || (diff.base && commits.has(diff.base))) return false;
  if (ordinary && (merge || !unambiguousPath(report, row, diff.selected))) return false;
  return diff.selected.every((sha, i) => {
    const commit = commits.get(sha);
    return commit?.source === row.source && commit.parent === (i ? diff.selected[i - 1] : diff.base);
  });
}

function selectedPatch(text: string | null, remaining?: { rows: number }) {
  if (!text) return selectedNode("p", "Patch text unavailable for this comparison.");
  const patch = selectedNode("pre", text);
  patch.className = "selected-patch";
  patch.tabIndex = 0;
  return text.startsWith("diff --") ? readPatch(patch, text, { remaining }).root : patch;
}

// Folder names are presentation only. Even identical-looking names in the
// same checkout must keep separate buttons for distinct native Git paths.
function selectedBasename(row: SelectedPath) {
  return row.parts[row.parts.length - 1];
}

function selectedDuplicates(rows: SelectedPath[], name = (row: SelectedPath) => row.label) {
  const seen = new Set<string>(), duplicates = new Set<string>();
  for (const row of rows) {
    const label = name(row).normalize("NFC");
    if (seen.has(label)) duplicates.add(label);
    seen.add(label);
  }
  return duplicates;
}

function selectedTable(fragment: DocumentFragment, source: string) {
  const table = selectedNode("table");
  table.setAttribute("aria-label", "Selected files in " + source);
  const header = selectedNode("thead"), columns = selectedNode("tr"), body = selectedNode("tbody");
  for (const name of ["Path", "Status"]) {
    const cell = selectedNode("th", name);
    cell.scope = "col";
    columns.append(cell);
  }
  header.append(columns);
  table.append(header, body);
  fragment.append(table);
  return body;
}

// All observed changes matter, even if a later commit reverted the file.
function selectedTableRow(body: HTMLTableSectionElement, button: HTMLButtonElement,
                          row: SelectedPath, compare: () => void) {
  const statuses = [...new Set(row.changes.map(change => selectedChange(change)))].join(", ");
  const entry = selectedNode("tr"), path = selectedNode("td"), status = selectedNode("td", statuses);
  button.setAttribute("aria-label", button.title + " · " + statuses);
  status.onclick = () => button.click();
  status.ondblclick = compare;
  path.append(button);
  entry.append(path, status);
  body.append(entry);
}

class SelectedPanel {
  private readonly root = selectedNode("section", "", "selected-panel");
  private readonly list = selectedNode("div", "", "selected-list");
  private readonly details = selectedNode("div", "", "selected-details");
  private readonly status = selectedNode("span", "", "selected-status");
  private readonly tree = selectedAction("Tree", "selected-tree", () => this.layout("tree"));
  private readonly names = selectedAction("List", "selected-list-mode", () => this.layout("list"));
  private readonly table = selectedAction("Table", "selected-table", () => this.layout("table"));
  private readonly dismiss = selectedAction("Close", "selected-close", () => this.close());
  private report?: SelectedReport;
  private mode: SelectedLayout = "tree";
  private current?: HTMLButtonElement;
  private comparison?: AbortController;
  comparisonReady = Promise.resolve();

  constructor(private readonly onClose: () => void,
              private readonly readDiff: (row: number, signal: AbortSignal) => Promise<SelectedDiff>,
              private readonly ordinary = false) {
    const { dock, handle } = fileViewerControls(this.root, "selected");
    const bar = selectedNode("div", "", "selected-tools");
    const area = selectedNode("div", "", "selected-area");
    bar.append(selectedNode("strong", "Selected Files", "selected-title"),
      this.status, this.tree, this.names, this.table, dock, this.dismiss);
    this.status.setAttribute("role", "status");
    this.root.setAttribute("role", "dialog");
    this.root.setAttribute("aria-modal", "false");
    this.root.setAttribute("aria-labelledby", "selected-title");
    this.root.setAttribute("aria-describedby", this.status.id);
    this.details.setAttribute("aria-label", "Changes in the selected commits");
    this.details.tabIndex = 0;
    area.append(this.list, this.details);
    this.root.append(handle, bar, area);
    this.root.hidden = true;
    this.root.onkeydown = event => {
      if (this.root.inert || event.defaultPrevented || event.repeat || event.isComposing || event.keyCode === 229 ||
          event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      if (event.key === "Escape") {
        event.preventDefault();
        this.close();
      }
    };
    this.list.onkeydown = event => this.navigate(event);
    document.querySelector("main")!.append(this.root);
  }

  show(report: SelectedReport, opening: SelectedOpening = "button") {
    if (report.selected.length < 2 || report.selected.length > 32) return this.close();
    this.cancelDiff();
    this.report = report;
    this.root.inert = opening === "momentary";
    this.root.hidden = false;
    this.current = undefined;
    const mode = this.root.inert ? "Preview · release Space to close" : "Pinned snapshot";
    this.status.textContent = mode + " · " + report.selected.length +
      " commits · " + report.rows.length + (report.rows.length === 1 ? " path" : " paths") +
      (report.selected.some(commit => commit.parent_count > 1) ? " · Merges use parent 1" : "");
    const current = this.layout(this.mode);
    if (!current) {
      this.details.replaceChildren(selectedNode("p", "No paths changed in these commits against their first parents or the empty tree."));
    }
    // The grid must receive the matching Space keyup, even for empty results.
    if (opening === "button") (current ?? this.dismiss).focus({ preventScroll: true });
  }

  close() {
    if (this.root.hidden) return;
    this.cancelDiff();
    const restore = this.root.contains(document.activeElement);
    this.root.hidden = true;
    this.root.inert = false;
    this.current = undefined;
    this.report = undefined;
    this.list.replaceChildren();
    this.details.replaceChildren();
    this.status.textContent = "";
    if (restore) document.getElementById("history")?.focus({ preventScroll: true });
    this.onClose();
  }

  private layout(mode: SelectedLayout) {
    const report = this.report;
    if (!report) return;
    const selected = this.current?.dataset.row;
    let chosen: { row: SelectedPath; button: HTMLButtonElement } | undefined;
    this.mode = mode;
    this.list.dataset.mode = mode;
    this.tree.setAttribute("aria-pressed", String(mode === "tree"));
    this.names.setAttribute("aria-pressed", String(mode === "list"));
    this.table.setAttribute("aria-pressed", String(mode === "table"));
    const fragment = document.createDocumentFragment();
    for (const source of report.sources) {
      const rows = report.rows.filter(row => row.source === source.source);
      const duplicates = selectedDuplicates(rows);
      const sameName = mode === "list" ? selectedDuplicates(rows, selectedBasename) : null;
      const folders = new Map<string, HTMLDetailsElement>();
      const heading = selectedNode("div");
      heading.className = "selected-source";
      heading.title = source.name + " · " + source.path;
      heading.append(selectedNode("bdi", source.name), selectedNode("bdi", source.path));
      fragment.append(heading);
      if (!rows.length) {
        fragment.append(selectedNode("p", "No changed paths."));
        continue;
      }
      const body = mode === "table" ? selectedTable(fragment, heading.title) : null;
      for (const row of rows) {
        let parent: Node & ParentNode = fragment;
        let depth = 0, prefix = "";
        // Very deep Git paths keep a readable suffix without unbounded DOM nesting.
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
            folders.set(prefix, folder);
            parent.append(folder);
          }
          parent = folder;
        }
        const name = mode === "list" ? selectedBasename(row) : row.parts.slice(depth).join("/");
        const suffix = duplicates.has(row.label.normalize("NFC")) ? " · #" + (row.id + 1) : "";
        const count = row.changes.length + (row.changes.length === 1 ? " commit" : " commits");
        const button = selectedAction("", "", () => {
          if (!this.root.inert) this.select(button, row);
        });
        const compare = () => { void this.compare(button, row); };
        button.ondblclick = compare;
        button.dataset.row = String(row.id);
        button.tabIndex = -1;
        button.title = row.label + suffix + " · " + count;
        button.setAttribute("aria-label", button.title);
        button.append(selectedNode("bdi", name + suffix));
        if (sameName?.has(name.normalize("NFC"))) {
          button.append(selectedNode("bdi", row.parts.slice(0, -1).join("/") || "."));
        }
        if (body) selectedTableRow(body, button, row, compare);
        else {
          button.append(selectedNode("span", count));
          parent.append(button);
        }
        if (!chosen || selected === button.dataset.row) chosen = { row, button };
      }
    }
    this.list.replaceChildren(fragment);
    if (chosen) {
      this.select(chosen.button, chosen.row);
      chosen.button.scrollIntoView({ block: "nearest" });
    }
    return chosen?.button;
  }

  private select(button: HTMLButtonElement, row: SelectedPath) {
    const report = this.report;
    if (!report || report.rows[row.id] !== row || button === this.current || !this.list.contains(button)) return;
    const changed = button.dataset.row !== this.current?.dataset.row;
    if (this.current) {
      this.current.tabIndex = -1;
      this.current.removeAttribute("aria-current");
    }
    this.current = button;
    button.tabIndex = 0;
    button.setAttribute("aria-current", "true");
    if (changed) this.describe(row);
  }

  private describe(row: SelectedPath) {
    const report = this.report!;
    this.cancelDiff();
    const show = selectedAction("Show Diff", "selected-show-diff", () => {
      if (this.current && this.details.contains(show)) void this.compare(this.current, row);
    });
    this.details.replaceChildren(show, selectedNode("strong", row.label));
    for (const change of row.changes) {
      const commit = report.selected[change.selected];
      const entry = selectedNode("div");
      entry.append(selectedNode("bdi", selectedChange(change, report.rows)),
        selectedNode("code", commit.commit), selectedNode("small", selectedComparison(commit)));
      this.details.append(entry);
    }
    this.details.scrollTop = 0;
  }

  private cancelDiff() {
    this.comparison?.abort();
    this.comparison = undefined;
  }

  private back() {
    if (!this.current || !this.report) return;
    this.describe(this.report.rows[Number(this.current.dataset.row)]);
    this.current.focus();
  }

  private compare(button: HTMLButtonElement, row: SelectedPath) {
    this.comparisonReady = this.showComparison(button, row);
    return this.comparisonReady;
  }

  private async showComparison(button: HTMLButtonElement, row: SelectedPath) {
    const report = this.report;
    if (this.root.inert || !report || button !== this.current || this.comparison || report.rows[row.id] !== row) return;
    const request = this.comparison = new AbortController();
    const back = selectedAction("Back to Changes", "selected-diff-back", () => {
      if (request === this.comparison) this.back();
    });
    const pane = selectedNode("section", "", "selected-diff");
    const title = selectedNode("strong", "Loading comparison…", "selected-diff-heading");
    title.setAttribute("role", "status");
    pane.dataset.state = "loading";
    pane.append(back, title, selectedNode("p", row.label));
    this.details.replaceChildren(pane);
    this.details.scrollTop = 0;
    back.focus({ preventScroll: true });
    try {
      const diff = await this.readDiff(row.id, request.signal);
      if (this.comparison !== request) return;
      if (!selectedDiffMatches(report, row, diff, this.ordinary)) throw Error();
      if (diff.kind === "accumulated") {
        title.textContent = "Accumulated Diff · " + diff.selected.length + " consecutive commits";
        pane.append(selectedNode("small", diff.base ? "Oldest commit’s first parent · " + diff.base : "Base · empty tree"),
          selectedNode("code", "Newest commit · " + diff.revision),
          diff.no_net_changes ? selectedNode("p", "No changes between endpoints. This path changed and returned to its starting version.") :
            selectedPatch(diff.text));
      } else {
        title.textContent = "By Commit";
        pane.append(selectedNode("p", diff.reason));
        const remaining = { rows: 8000 };
        diff.edges.forEach((edge, i) => {
          const change = row.changes[i];
          const entry = selectedNode("div");
          entry.append(selectedNode("bdi", selectedChange(change, report.rows)),
            selectedNode("code", edge.commit), selectedNode("small", selectedComparison(report.selected[change.selected])),
            selectedPatch(edge.text, remaining));
          pane.append(entry);
        });
      }
      pane.dataset.state = diff.kind;
    } catch {
      if (this.comparison !== request) return;
      title.textContent = "Comparison unavailable. Reopen Selected Files to verify the selection.";
      pane.dataset.state = "error";
    }
  }

  private navigate(event: KeyboardEvent) {
    if (this.root.inert || event.isComposing || event.keyCode === 229 || event.ctrlKey || event.metaKey || event.altKey ||
        event.shiftKey || event.defaultPrevented) return;
    if (event.key === "Enter" && event.target instanceof HTMLButtonElement) {
      event.preventDefault();
      if (!event.repeat) {
        event.target.click();
        const row = this.report?.rows[Number(event.target.dataset.row)];
        if (row) void this.compare(event.target, row);
      }
      return;
    }
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    const items = [...this.list.querySelectorAll<HTMLElement>("button,summary")].filter(el => el.getClientRects().length);
    const index = items.indexOf(event.target as HTMLElement);
    if (index < 0) return;
    event.preventDefault();
    const to = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 :
      index + (event.key === "ArrowDown" ? 1 : -1);
    const item = items[to];
    if (!item) return;
    item.focus();
    if (item instanceof HTMLButtonElement) item.click();
  }
}
