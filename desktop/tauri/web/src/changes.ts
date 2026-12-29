type ChangeSide = "staged" | "unstaged";
interface ChangedPath {
  path: string;
  original: string | null;
  index: string;
  worktree: string;
  conflict: boolean;
}
interface ChangeList {
  kind: "list";
  name: string;
  branch: string | null;
  head: string | null;
  snapshot: string;
  rows: ChangedPath[];
}
interface ChangeComparison {
  kind: "diff";
  snapshot: string;
  row: number;
  side: ChangeSide;
}
interface StagedReview {
  kind: "staged";
  snapshot: string;
  rows: number[];
}
interface StagedReply extends StagedReview {
  patches: string[];
  message: string | null;
  head: string | null;
  branch: string | null;
}
interface CandidateRequest {
  kind: "candidate";
  snapshot: string;
  row: number;
}
type CandidateReason = "boundary" | "draft" | "target" | "layout" | "files" | "evidence";
interface CandidateContents {
  state: "limited";
  reason: "boundary";
  blob: string;
  patch: string;
  remaining: string[];
  excluded: string[];
  excluded_patch: string;
}
interface CandidateReply extends CandidateRequest {
  head: string | null;
  branch: string | null;
  message: string | null;
  assessment: CandidateContents | { state: "blocked" | "unknown"; reason: CandidateReason };
}
interface WorkingReview {
  kind: "working";
  snapshot: string;
  rows: number[];
}
interface WorkingFile {
  path: string;
  mode: "100644" | "100755";
  index_blob: string;
  working_blob: string;
  patch: string;
  staged_patch: string | null;
}
interface WorkingReply extends WorkingReview {
  head: string;
  branch: string;
  files: WorkingFile[];
}
type ChangesRequest = { kind: "list" } | ChangeComparison | StagedReview | CandidateRequest | WorkingReview;
type ChangesReply = ChangeList | (ChangeComparison & { patch: string }) | StagedReply | CandidateReply | WorkingReply;
type ChangesReader = (request: ChangesRequest, signal: AbortSignal) => Promise<ChangesReply>;

type ChangesMode = "sample" | "workspace" | "sealed";

// The native host grants each capability separately. A local checkout
// named like the example must never acquire the sample review controls.
function changesMode(info: AppInfo): ChangesMode | null {
  if (info.secondary || !info.workspace) return null;
  if (info.sealed_changes) return info.practice ? "sealed" : null;
  if (info.practice) return info.sample_changes ? "sample" : null;
  return info.workspace_changes ? "workspace" : null;
}

// Both sealed checkouts have the same eight changes. An incomplete
// observation must never appear as a clean checkout or a partial list.
function completeSealedList(list: ChangeList): boolean {
  const expected = ["R ", "M ", "MM", " M", " M", " M", " D", "??"];
  if (list.branch !== "main" || typeof list.head !== "string" || !/^[a-f0-9]{40}$/.test(list.head) ||
      list.rows.length !== expected.length) return false;
  const seen = new Set<string>();
  for (const file of list.rows) {
    if (!file || file.conflict !== false || typeof file.path !== "string" || !file.path ||
        seen.has(file.path) || typeof file.index !== "string" || typeof file.worktree !== "string" ||
        file.index.length !== 1 || file.worktree.length !== 1) return false;
    const at = expected.indexOf(file.index + file.worktree);
    if (at < 0) return false;
    if (file.index === "R") {
      if (typeof file.original !== "string" || !file.original || file.original === file.path) return false;
    } else if (file.original !== null) return false;
    expected.splice(at, 1);
    seen.add(file.path);
  }
  return true;
}

function changeNode<K extends keyof HTMLElementTagNameMap>(tag: K, style = "", text = "") {
  const node = document.createElement(tag);
  if (style) node.className = style;
  node.textContent = text;
  return node;
}

function changeButton(label: string, press: () => void) {
  const button = changeNode("button", "", label);
  button.type = "button";
  button.onclick = press;
  return button;
}

// Escape formatting characters only for display. Matching uses the original
// path and requests use a verified row number, never the displayed string.
function changeLabel(value: string): string {
  return value.replace(/[\\\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/gu,
    ch => ch === "\\" ? "\\\\" : "\\u" + ch.charCodeAt(0).toString(16).padStart(4, "0"));
}

function changeVersion(file: ChangedPath, side: ChangeSide): boolean {
  return side === "staged" ? ![" ", "?"].includes(file.index) : file.worktree !== " ";
}

function changeTitle(file: ChangedPath): string {
  const origin = file.original ? changeLabel(file.original) + " → " : "";
  return origin + changeLabel(file.path);
}

class ChangesPane {
  private readonly preview?: PreviewDialog;
  private readonly workingReview?: PreviewDialog;
  private readonly writer?: WriterDialog;
  private opened?: { pin: WorkspaceEntry; revision: number };
  private readonly target = changeNode("strong", "changes-target");
  private readonly search = changeNode("input");
  private readonly filter = changeNode("select");
  private readonly files = changeNode("div", "changes-files");
  private readonly count = changeNode("span", "changes-count");
  private readonly path = changeNode("div", "changes-path");
  private readonly status = changeNode("span", "changes-notice");
  private readonly comparison = changeNode("section", "changes-comparison");
  private patch!: HTMLPreElement;
  private readonly cancel = changeButton("Cancel", () => {
    this.stop();
    this.notice(this.list ? "Comparison cancelled." : "Read cancelled. Status unknown.");
  });
  private readonly staged = changeButton("HEAD → Index", () => void this.track(this.compare("staged")));
  private readonly working = changeButton("Index → Working tree", () => void this.track(this.compare("unstaged")));
  private readonly layout = changeButton("Flat list", () => {
    this.tree = !this.tree;
    this.layout.textContent = this.tree ? "Flat list" : "File tree";
    this.renderFiles();
  });
  private tree = true;
  private list?: ChangeList;
  private pending?: AbortController;
  private readonly jobs = new Set<Promise<void>>();
  private selected?: ChangeComparison;
  private readonly duplicates = new Set<string>();

  constructor(
    private readonly root: HTMLElement,
    private readonly read: ChangesReader,
    private readonly back: () => void,
    private readonly workspace: () => WorkspaceSnapshot | null,
    private readonly mode: ChangesMode,
    write?: WriterBridge,
    checkCommit = false,
    trial?: StageTrial,
  ) {
    if (trial !== undefined && (mode !== "workspace" || !write || (trial !== "A" && trial !== "B"))) {
      throw Error("Invalid stage trial.");
    }
    root.classList.add("changes-pane");
    root.setAttribute("aria-label", "Work target changes");
    const heading = changeNode("div", "changes-heading");
    const leave = changeButton("Back to Log", () => { this.close(); this.back(); });
    const refresh = changeButton("Refresh Changes", () => void this.refresh());
    leave.id = "hide-changes";
    refresh.id = "refresh-changes";
    this.cancel.id = "cancel-changes";
    this.staged.id = "changes-staged";
    this.working.id = "changes-unstaged";
    this.filter.id = "changes-filter";
    this.layout.id = "changes-layout";
    this.search.id = "changes-search";
    heading.append(leave, this.target);
    if (mode === "sealed") {
      heading.append(changeNode("span", "changes-readonly", "Read-only sample"));
      this.files.onkeydown = event => this.moveFile(event);
      this.search.addEventListener("compositionend", () => this.renderFiles());
    } else if (!trial) {
      const source: PreviewSource = mode === "sample" ? { mode, read: window.sg.preview } :
        { mode, read, currentPin: () => this.currentPin(), checkCommit: checkCommit && !write };
      this.preview = new PreviewDialog(source);
      heading.append(this.preview.button);
      // Opening a staged review must never silently choose newer bytes
      // just because the same path also has a working-tree change.
      if (source.mode === "workspace" && source.checkCommit) {
        this.workingReview = new PreviewDialog(source, true);
        heading.append(this.workingReview.button);
      }
    }
    if (mode === "workspace" && write) {
      this.writer = new WriterDialog(write, () => this.currentPin(), () => this.list, async () => {
        // A successful receipt doesn't make the old comparisons valid. Even
        // an interrupted request may have replaced the index or moved HEAD.
        this.clearSelection();
        await this.refresh();
      }, trial);
      heading.append(this.writer.button);
    }
    heading.append(refresh, this.cancel);
    this.search.type = "search";
    this.search.placeholder = "Filter paths";
    this.search.setAttribute("aria-label", "Filter changed paths");
    this.search.autocomplete = "off";
    this.search.spellcheck = false;
    this.search.maxLength = 256;
    // Searching never opens a file or leaves the input during IME composition.
    this.search.addEventListener("keydown", event => event.stopPropagation());
    this.search.oninput = event => {
      if (mode === "sealed" && event && "isComposing" in event && event.isComposing) return;
      this.preview?.filterChanged();
      this.workingReview?.filterChanged();
      this.renderFiles();
    };
    this.filter.setAttribute("aria-label", "Changes to show");
    for (const name of ["All", "Staged", "Unstaged"]) {
      this.filter.append(new Option(name, name.toLowerCase()));
    }
    this.filter.onchange = () => {
      this.preview?.filterChanged();
      this.workingReview?.filterChanged();
      this.clearSelection();
      this.renderFiles();
    };
    const tools = changeNode("div", "changes-tools");
    tools.append(this.filter, this.search, this.layout, this.count);
    const sidebar = changeNode("div", "changes-sidebar");
    sidebar.append(tools, this.files);
    this.status.setAttribute("role", "status");
    const versions = changeNode("div", "changes-versions");
    versions.append(this.staged, this.working);
    const viewer = changeNode("div", "changes-viewer");
    viewer.append(this.path, versions, this.status, this.comparison);
    const body = changeNode("div", "changes-body");
    body.append(sidebar, viewer);
    root.replaceChildren(heading, body);
    this.close();
  }

  get pinned() {
    const state = this.workspace();
    const entry = state?.entries.find(row => row.id === state.target);
    if (this.mode === "sample" && (entry?.name !== "Map 1k" || !entry.main)) return undefined;
    if (this.mode === "sealed" && !entry?.main) return undefined;
    return entry;
  }

  open() {
    this.close();
    const state = this.workspace();
    const pin = this.pinned;
    if (!state || !pin) return;
    this.opened = { pin, revision: state.revision };
    this.root.hidden = false;
    return this.refresh();
  }

  close() {
    const revoke = this.mode === "sealed" && this.opened !== undefined;
    this.root.hidden = true;
    this.opened = undefined;
    this.writer?.dismiss();
    this.search.value = "";
    this.filter.value = "all";
    this.clearList();
    // A completed list still grants comparisons until the pane is closed.
    if (revoke) void window.sg.closeSealedChanges().catch(() => {});
  }

  // A pin can stay outside the visible tabs. A new registration can
  // reuse its ID, so discard observations when the grant is renewed.
  private currentPin() {
    const opened = this.opened;
    if (!opened || this.root.hidden) return;
    if (opened.pin === this.pinned && opened.revision === this.workspace()?.revision) return opened.pin;
    this.close();
    this.back();
    return undefined;
  }

  // A superseded request may still be crossing the native cancellation
  // boundary. Waiting for only the newest task would miss a late repaint.
  private async track(job: Promise<void>) {
    this.jobs.add(job);
    try { await job; }
    finally { this.jobs.delete(job); }
  }

  async settled() {
    while (this.jobs.size) await Promise.all(this.jobs);
    await this.preview?.settled();
    await this.workingReview?.settled();
    await this.writer?.settled();
  }

  private stop() {
    this.pending?.abort();
    this.pending = undefined;
    this.preview?.comparing(false);
    this.workingReview?.comparing(false);
    this.writer?.comparing(false);
    this.cancel.hidden = true;
  }

  private begin() {
    this.stop();
    this.pending = new AbortController();
    this.writer?.comparing(true);
    this.cancel.hidden = false;
    return this.pending;
  }

  private notice(message: string, warning = false) {
    this.status.textContent = message;
    this.status.classList.toggle("warning", warning);
  }

  private clearPatch() {
    this.patch = changeNode("pre", "changes-patch");
    this.patch.setAttribute("aria-label", "Read-only comparison");
    this.patch.tabIndex = 0;
    this.comparison.replaceChildren(this.patch);
  }

  private clearSelection() {
    this.stop();
    this.selected = undefined;
    this.path.textContent = "";
    this.clearPatch();
    for (const button of [this.staged, this.working]) {
      button.disabled = true;
      button.setAttribute("aria-pressed", "false");
    }
    this.working.textContent = "Index → Working tree";
    this.notice("");
  }

  private clearList() {
    this.clearSelection();
    this.list = undefined;
    this.preview?.setList(undefined);
    this.workingReview?.setList(undefined);
    this.duplicates.clear();
    this.target.textContent = "";
    this.target.title = "";
    this.files.replaceChildren();
    this.count.textContent = "";
    this.search.disabled = this.filter.disabled = this.layout.disabled = true;
  }

  refresh() {
    return this.track(this.readList());
  }

  private unavailable() {
    this.clearList();
    this.notice(this.mode === "sealed"
      ? "Working status unknown. Refresh Changes or reopen Practice with a fresh sample."
      : "Working status unknown. Check the pinned target and refresh Changes.", true);
  }

  private async readList() {
    const pin = this.currentPin();
    if (!pin) return;
    const previous = this.selected;
    this.clearList();
    const current = this.begin();
    this.notice("Checking the pinned work target…");
    try {
      const list = await this.read({ kind: "list" }, current.signal);
      if (this.pending !== current || !this.currentPin()) return;
      if (list.kind !== "list" || list.name !== pin.name || !Array.isArray(list.rows) ||
          typeof list.snapshot !== "string" || !/^[a-f0-9]{64}$/.test(list.snapshot) ||
          (this.mode === "sealed" && !completeSealedList(list))) throw Error();
      this.list = list;
      this.preview?.setList(list);
      this.workingReview?.setList(list, pin);
      // Git names the entire family after the primary checkout. Show the
      // linked directory as well, without using the label to resolve a file.
      const folder = !pin.main && pin.path ? pin.path.slice(pin.path.lastIndexOf("/") + 1) : "";
      const name = folder ? list.name + " / " + folder : list.name;
      this.target.textContent = ["Work Target #" + pin.id, changeLabel(name),
        changeLabel(list.branch ?? "Detached HEAD"), list.head ?? "Unborn"].join(" · ");
      this.target.title = this.target.textContent + (pin.path ? "\n" + changeLabel(pin.path) : "");
      this.staged.textContent = list.head ? "HEAD → Index" : "Empty tree → Index";
      const seen = new Set<string>();
      for (const row of list.rows) {
        if (seen.has(row.path)) this.duplicates.add(row.path);
        seen.add(row.path);
      }
      this.search.disabled = this.filter.disabled = this.layout.disabled = false;
      this.renderFiles();
      this.pending = undefined;
      this.writer?.comparing(false);
      this.cancel.hidden = true;
      if (previous?.snapshot === list.snapshot) await this.select(previous.row, previous.side);
    } catch {
      if (this.pending !== current || !this.currentPin()) return;
      this.unavailable();
    }
  }

  private moveFile(event: KeyboardEvent) {
    if (!(event.target instanceof HTMLButtonElement) || event.defaultPrevented ||
        event.isComposing || event.keyCode === 229 || event.altKey || event.ctrlKey ||
        event.metaKey || event.shiftKey || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
    const visible = [...this.files.querySelectorAll<HTMLButtonElement>(".changes-file")]
      .filter(button => !button.disabled && !button.closest("details:not([open])"));
    const current = visible.indexOf(event.target);
    if (current < 0) return;
    event.preventDefault();
    const next = visible[current + (event.key === "ArrowUp" ? -1 : 1)];
    if (next) {
      next.focus();
      next.click();
    }
  }

  private renderFiles() {
    const list = this.list;
    if (!list) return;
    const query = this.search.value.normalize("NFC").toLowerCase();
    const filter = this.filter.value;
    const folders = new Map<string, HTMLDetailsElement>();
    const fragment = document.createDocumentFragment();
    let shown = 0;
    let hasSelection = false;
    list.rows.forEach((file, row) => {
      if (filter === "staged" && !changeVersion(file, "staged")) return;
      if (filter === "unstaged" && !changeVersion(file, "unstaged")) return;
      if (query && ![file.path, file.original ?? ""].some(p => p.normalize("NFC").toLowerCase().includes(query))) return;
      shown++;
      const parts = file.path.split("/");
      let parent: HTMLElement | DocumentFragment = fragment;
      // Avoid arbitrary DOM depth when a checkout has deeply nested paths.
      if (this.tree && parts.length <= 16) {
        let prefix = "";
        while (parts.length > 1) {
          const name = parts.shift()!;
          prefix += name + "/";
          let folder = folders.get(prefix);
          if (!folder) {
            folder = changeNode("details");
            folder.open = true;
            folder.append(changeNode("summary", "", changeLabel(name) + "/"));
            folders.set(prefix, folder);
            parent.append(folder);
          }
          parent = folder;
        }
      }
      const button = changeButton("", () => {
        if (list === this.list) void this.track(this.select(row));
      });
      button.className = "changes-file";
      button.dataset.row = String(row);
      const selected = row === this.selected?.row;
      hasSelection ||= selected;
      button.setAttribute("aria-current", String(selected));
      const mixed = changeVersion(file, "staged") && changeVersion(file, "unstaged");
      let state = file.index === "?" ? "Untracked" : mixed ? "Both" :
        changeVersion(file, "staged") ? "Staged" : "Unstaged";
      if (this.mode === "sealed") {
        if (mixed) state = "MM · Both";
        else if (file.index === "R") state = "Renamed";
        else if (file.worktree === "D") state = "Deleted";
      }
      if (file.conflict) state = "Conflict";
      else if (this.duplicates.has(file.path)) state = "Ambiguous";
      button.disabled = file.conflict || this.duplicates.has(file.path);
      button.title = changeTitle(file) + " · " + state + " · Git [" + file.index + file.worktree + "]";
      button.setAttribute("aria-label", button.title);
      button.append(changeNode("span", "changes-name", changeLabel(parts.join("/"))),
        changeNode("span", "changes-state", state));
      parent.append(button);
    });
    this.files.replaceChildren(fragment);
    this.count.textContent = shown + " / " + list.rows.length;
    if (this.selected && !hasSelection) this.clearSelection();
    if (!this.selected) {
      this.notice(!list.rows.length ? "No changes in the verified work target." :
        shown ? "Select a file. Conflicts and ambiguous paths cannot be compared." : "No matching changes.");
    }
  }

  private async select(row: number, preferred?: ChangeSide) {
    const list = this.list;
    const file = list?.rows[row];
    if (!list || !file || file.conflict || this.duplicates.has(file.path)) return;
    const side = preferred ?? (this.filter.value === "unstaged" || !changeVersion(file, "staged")
      ? "unstaged" : "staged");
    this.selected = { kind: "diff", snapshot: list.snapshot, row, side };
    this.path.textContent = changeTitle(file);
    this.staged.disabled = !changeVersion(file, "staged");
    this.working.disabled = !changeVersion(file, "unstaged");
    this.working.textContent = file.index !== "?" ? "Index → Working tree" :
      this.mode === "sealed" ? "Untracked · New file" : "Untracked · Raw file";
    for (const button of this.files.querySelectorAll<HTMLElement>(".changes-file")) {
      button.setAttribute("aria-current", String(button.dataset.row === String(row)));
    }
    await this.compare(side);
  }

  private async compare(side: ChangeSide) {
    if (!this.currentPin()) return;
    const selected = this.selected;
    const file = selected && this.list?.rows[selected.row];
    if (!selected || !file || !changeVersion(file, side)) return;
    const current = this.begin();
    this.preview?.comparing(true);
    this.workingReview?.comparing(true);
    const request = this.selected = { ...selected, side };
    this.staged.setAttribute("aria-pressed", String(side === "staged"));
    this.working.setAttribute("aria-pressed", String(side === "unstaged"));
    this.clearPatch();
    this.notice("Reading the selected version…");
    try {
      const reply = await this.read(request, current.signal);
      if (this.pending !== current || !this.currentPin()) return;
      if (reply.kind !== "diff" || reply.snapshot !== request.snapshot ||
          reply.row !== request.row || reply.side !== request.side ||
          typeof reply.patch !== "string" || !reply.patch) throw Error();
      // An untracked preview is a literal working copy, not patch input.
      if (!this.writer && file.index !== "?" && reply.patch.startsWith("diff --")) {
        this.comparison.replaceChildren(readPatch(this.patch, reply.patch).root);
      } else this.patch.textContent = reply.patch;
      this.patch.scrollTop = this.patch.scrollLeft = 0;
      this.notice(this.mode === "sealed"
        ? "Read-only comparison at the time of inspection."
        : "Read-only comparison. Refresh after external edits.");
    } catch {
      if (this.pending !== current || !this.currentPin()) return;
      if (this.mode === "sealed") return this.unavailable();
      this.notice("Cannot verify this version. Refresh Changes or inspect the file in Git.", true);
    } finally {
      if (this.pending === current) {
        this.pending = undefined;
        this.preview?.comparing(false);
        this.workingReview?.comparing(false);
        this.writer?.comparing(false);
        this.cancel.hidden = true;
      }
    }
  }
}
