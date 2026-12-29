// A row is identified by its granted page and position. Only native code
// maps an entry index back to a raw Git path or an ordered parent edge.
type RevisionMode = "details" | "files" | "head";
type RevisionRequest =
  | { kind: "open"; offset: number; row: number; mode: RevisionMode }
  | { kind: "browse" | "compare"; ticket: string; index: number }
  | { kind: "ancestor"; ticket: string; depth: number }
  | { kind: "blame"; ticket: string; range: BlameRange | null }
  | { kind: "trace"; ticket: string; range: BlameRange }
  | { kind: "history"; ticket: string; index: number | null };

interface RevisionDetails {
  sha: string;
  tree: string;
  parents: string[];
  author: string;
  date: string;
  subject: string;
  message: string;
  files: { status: string; path: string }[];
  patch: string;
  verified: boolean;
}

interface RevisionEntry {
  name: string;
  kind: "blob" | "tree" | "symlink" | "gitlink";
  mode: string;
  oid: string;
}

interface RevisionEdge {
  revision: string;
  parent: string | null;
  parent_number: number | null;
  parent_count: number;
  status: string;
  subject: string;
  label: string;
  previous_label: string | null;
}

interface RevisionFiles {
  blame_available: boolean;
  trace_available: boolean;
  kind: "files";
  action: "tree" | "blob" | "history" | "diff";
  entries: RevisionEntry[];
  history: RevisionEdge[];
  label: string;
  text: string | null;
  size: number | null;
  notice: string | null;
  partial: boolean;
}

type RevisionReply = {
  ticket: string;
  repo: number;
  source: string;
  scope: string;
  selection: string;
} & (RevisionFiles | { kind: "details"; details: RevisionDetails } | { kind: "blame"; blame: BlameView } | TraceView);

function blameLineCount(item: RevisionEntry | undefined, files: RevisionFiles): number | null {
  if (!files.blame_available || item?.kind !== "blob" || !["100644", "100755"].includes(item.mode) ||
      files.action !== "blob" || files.partial || files.notice !== null || files.text === null) return null;
  // Git counts LF terminators. A trailing LF does not add an empty final line.
  if (!files.text) return 0;
  return files.text.split("\n").length - (files.text.endsWith("\n") ? 1 : 0);
}

function revisionNode<T extends keyof HTMLElementTagNameMap>(tag: T, text = "", id = "") {
  const node = document.createElement(tag);
  if (id) node.id = id;
  node.textContent = text;
  return node;
}

function revisionButton(label: string, action: () => void, id = "") {
  const button = revisionNode("button", label, id);
  button.type = "button";
  button.onclick = action;
  return button;
}

function revisionType(item: RevisionEntry) {
  switch (item.kind) {
    case "tree": return "Folder";
    case "symlink": return "Symlink";
    case "gitlink": return "Submodule";
    case "blob": return item.mode === "100755" ? "Executable" : "File";
  }
}

// The core emits a single first-parent patch. A type change can have two
// sections. If section counts disagree, keep the full patch without jumps.
// Split on LF only. A Unicode line separator can be part of a file's content.
function revisionSections(details: Pick<RevisionDetails, "files" | "patch">): number[] {
  const offsets: number[] = [];
  if (details.patch.startsWith("diff --git ")) offsets.push(0);
  let line = details.patch.indexOf("\ndiff --git ");
  while (line >= 0) {
    offsets.push(++line);
    line = details.patch.indexOf("\ndiff --git ", line);
  }
  const starts: number[] = [];
  let section = 0;
  for (const file of details.files) {
    starts.push(offsets[section]);
    section += file.status === "T" ? 2 : 1;
  }
  return section === offsets.length ? starts : [];
}

interface ChangedFileFocus {
  index: number;
  path: string;
  status: string;
}

class RevisionPanel {
  private readonly dialog = revisionNode("dialog", "", "revision-view");
  private readonly source = revisionNode("div", "", "revision-source");
  private readonly alert = revisionNode("div", "", "revision-alert");
  private readonly status = revisionNode("div", "", "revision-status");
  private readonly area = revisionNode("div", "", "revision-area");
  private readonly filter = revisionNode("input", "", "revision-filter");
  private readonly list = revisionNode("div", "", "revision-list");
  private readonly count = revisionNode("span", "", "revision-count");
  private readonly body = revisionNode("div", "", "revision-body");
  private readonly path = revisionNode("div", "", "revision-path");
  private readonly preview = revisionButton("Open", () => this.browse(), "revision-preview");
  private readonly history = revisionButton("History", () => this.showHistory(), "revision-history");
  private readonly up = revisionButton("Up", () => this.ascend(this.depth - 1), "revision-up");
  private readonly details = revisionButton("Details & Changed Files", () => this.openDetails(), "revision-details");
  private readonly files = revisionButton("Files", () => this.open("files"), "revision-files");
  private readonly head = revisionButton("HEAD Files", () => this.open("head"), "revision-head");
  private readonly filterIme = new SearchImeGuard();
  private ticket = "";
  private generation = 0;
  private previewMode?: QuickLookMode;
  onPreviewClose?: () => void;
  beforeModal?: () => void;

  closePreview() {
    if (this.previewMode) this.close();
  }

  openFromLog(mode: QuickLookMode) {
    this.open("details", false, mode);
  }

  // A verified commit is already pinned while optional Table counts load.
  // Moving in the log must not cancel the viewer just because counts lag.
  previewReady() {
    return this.pending;
  }

  matchesPreview(selection: LogSelection) {
    return !!this.previewMode && this.dialog.open && !!this.ticket &&
      this.commit?.sha === selection.rows[0].sha && !!sameLogSelection(selection, this.anchor?.selection);
  }
  private pending = Promise.resolve();
  private anchor?: {
    repo: number; scope: string; sha: string; selection?: LogSelection;
    forCopy: boolean; file?: ChangedFileFocus;
  };
  private depth = 0;
  private selected = -1;
  private fileVersion = 0;
  private lineRange: BlameRange | null = null;
  private traceSource?: { label: string; total: number };
  private items: RevisionEntry[] = [];
  private commit?: RevisionDetails;
  private jumpToPatch?: (index: number) => void;
  private edges: RevisionEdge[] = [];
  private patch?: PatchDialog;
  private changed?: ChangedFiles;
  private readonly filePreference: { mode: ChangedFilesMode } = { mode: "tree" };

  constructor(private readonly log: LogHistory,
              private readonly copyMessage: (event: MouseEvent, message: LogMessage) => void,
              private readonly canExport: boolean,
              private readonly canReadStatistics = false,
              private readonly showPlainTable = false,
              private readonly available = true,
              private readonly copyFiles?: (selection: LogSelection, files: FileContextSelection) => void,
              private readonly split = false,
              private readonly displayedCounts = false) {
    if (!available) return;
    const controls = revisionNode("div", "", "revision-controls");
    this.details.title = "View changed files, full message and first-parent patch for one selected commit";
    this.files.title = "Browse files at one selected commit";
    this.head.title = "Browse files at the viewed checkout HEAD, independent of the selected ref";
    controls.append(this.details, this.files, this.head);
    ui("details").prepend(controls);

    const close = revisionButton("Close", () => this.close(), "revision-close");
    const bar = revisionNode("div", "", "revision-bar");
    const { dock, handle } = fileViewerControls(this.dialog, "revision");
    bar.append(this.source, dock, close);
    this.dialog.setAttribute("aria-labelledby", this.source.id);
    this.status.setAttribute("role", "status");
    this.body.tabIndex = 0;
    this.alert.setAttribute("role", "alert");
    this.filter.type = "search";
    this.filter.maxLength = 256;
    this.filter.spellcheck = false;
    this.filter.autocomplete = "off";
    this.bindFilter();
    const sidebar = revisionNode("div", "", "revision-sidebar");
    const actions = revisionNode("div", "", "revision-actions");
    actions.append(this.up, this.preview, this.history);
    sidebar.append(this.filter, this.count, this.list, actions);
    this.area.append(sidebar, this.body);
    this.dialog.append(handle, bar, this.alert, this.status, this.path, this.area);
    document.body.append(this.dialog);

    // Esc in an input belongs to the editor/IME. Never forward an active
    // composition to a folder or history action.
    this.dialog.oncancel = event => {
      event.preventDefault();
      if (!(document.activeElement instanceof HTMLInputElement)) this.close();
    };
    this.dialog.addEventListener("keydown", event => {
      if (event.isComposing || event.keyCode === 229 || event.key === "Process") return;
      if (this.previewMode && event.key === "Escape" && !event.defaultPrevented &&
          !event.altKey && !event.shiftKey && !event.ctrlKey && !event.metaKey &&
          !quickLookInteractive(event.target, true)) {
        event.preventDefault();
        this.close();
        return;
      }
      if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey &&
          (event.code === "KeyF" || event.key.toLowerCase() === "f")) {
        event.preventDefault();
        this.filter.focus();
      }
    });
    this.refresh();
  }

  private bindFilter() {
    // The first terminal key may commit preedit text even if WebView2
    // reported only Process events. Keep it inside this local filter.
    const ime = this.filterIme;
    let composing = false;
    this.filter.addEventListener("compositionstart", () => {
      composing = true;
      ime.start();
    });
    this.filter.addEventListener("compositionend", () => {
      composing = false;
      this.renderList();
    });
    this.filter.oninput = event => {
      ime.input();
      if (!composing && !(event as InputEvent).isComposing) this.renderList();
    };
    const reset = () => {
      if (composing) this.renderList();
      composing = false;
      ime.reset();
    };
    this.filter.addEventListener("blur", reset);
    window.addEventListener("blur", reset);
    this.filter.onkeyup = event => ime.keyUp(event, composing);
    this.filter.onkeydown = event => {
      if (event.defaultPrevented) return;
      const action = ime.keyDown(event, composing);
      if (action === "native") return;
      if (action === "consume") {
        event.preventDefault();
      } else if (event.key === "Enter" || event.key === "ArrowDown") {
        event.preventDefault();
        if (this.changed) this.changed.focus();
        else this.list.querySelector<HTMLButtonElement>('button[tabindex="0"]')?.focus();
      } else if (event.key === "Escape") {
        event.preventDefault();
        if (!this.filter.value) this.close();
        else {
          this.filter.value = "";
          this.renderList();
        }
      }
    };
  }

  refresh() {
    const h = this.log;
    const active = h.rows[h.active];
    this.files.disabled = h.busy || !active ||
      h.selected.size !== 1 || !h.selected.has(active.sha);
    this.details.disabled = this.files.disabled || !!h.error;
    this.head.disabled = h.busy || !h.head || !h.rows.length;
  }

  async settled() {
    await this.pending;
    await this.patch?.pending;
    await this.changed?.pending;
  }

  close() {
    if (!this.dialog.open) return;
    const previous = this.generation++;
    const floating = this.previewMode;
    const restore = floating && this.dialog.contains(document.activeElement);
    if (floating) {
      this.previewMode = undefined;
      this.dialog.open = false;
      this.dialog.inert = false;
      this.dialog.removeAttribute("aria-modal");
      delete this.dialog.dataset.space;
      document.body.append(this.dialog);
    } else this.dialog.close();
    this.reset();
    void window.sg.cancelRevision(previous).catch(() => {});
    if (floating) this.onPreviewClose?.();
    if (restore) ui("history").focus({preventScroll: true});
  }

  private reset() {
    this.changed?.close();
    this.changed = undefined;
    this.patch?.close();
    this.patch = undefined;
    this.anchor = undefined;
    this.ticket = "";
    this.source.textContent = this.status.textContent = this.alert.textContent = "";
    this.filter.value = "";
    this.commit = undefined;
    this.items = [];
    this.selected = -1;
    this.clearFile();
    this.jumpToPatch = undefined;
    this.list.replaceChildren();
    this.body.replaceChildren();
    this.path.replaceChildren();
    this.area.hidden = true;
  }

  openDetails(forCopy = false) {
    this.open("details", forCopy);
  }

  openChangedFile(sha: string, index: number, path: string, status: string) {
    const selection = logSelection(this.log);
    if (!this.displayedCounts || !selection || selection.rows.length !== 1 || selection.rows[0].sha !== sha ||
        this.log.rows[this.log.active] !== selection.rows[0] || !Number.isSafeInteger(index) || index < 0) return;
    // The path only matches a returned row. IPC receives the same page and
    // row as an explicit Details click, never a Git argument from this list.
    this.open("details", false, undefined, {index, path, status});
  }

  private open(mode: RevisionMode, forCopy = false, preview?: QuickLookMode, file?: ChangedFileFocus) {
    if (this.available === false) return;
    if (!preview) this.beforeModal?.();
    const h = this.log;
    if (h.busy || !h.repo || this.dialog.open) return;
    const atHead = mode === "head";
    const index = atHead ? 0 : h.active;
    const sha = atHead ? h.head : h.rows[index]?.sha;
    if (!sha || !h.rows[index] || (!atHead && (h.selected.size !== 1 || !h.selected.has(sha)))) return;
    const selection = mode === "details" ? logSelection(h) : undefined;
    if (mode === "details" && !selection) return;
    this.reset();
    this.anchor = { repo: h.repo.id, scope: atHead ? "HEAD" : h.scope, sha, selection, forCopy, file };
    this.source.textContent = h.repo.name + " · " + sha;
    if (preview) {
      // Set open directly. Both show() and showModal() would move focus
      // away from the log before its Space release can be handled.
      this.previewMode = preview;
      this.dialog.dataset.space = preview;
      this.dialog.inert = preview === "held";
      this.dialog.setAttribute("aria-modal", "false");
      document.querySelector("main")!.append(this.dialog);
      this.dialog.open = true;
    } else this.dialog.showModal();
    const absolute = h.offset + index;
    this.request({ kind: "open", mode, offset: absolute - absolute % 100, row: absolute % 100 });
  }

  private request(request: RevisionRequest, focus?: LineOrigin | SelectionFocus) {
    const generation = ++this.generation;
    this.alert.textContent = "";
    this.status.textContent = "Checking the source and reading local Git objects…";
    this.area.inert = this.path.inert = true;
    this.pending = this.read(generation, request, focus);
  }

  private async read(generation: number, request: RevisionRequest, focus?: LineOrigin | SelectionFocus): Promise<void> {
    const origin = focus && "line" in focus ? focus : undefined;
    const selection = focus && "view" in focus ? focus : undefined;
    const selected = this.selected;
    const version = this.fileVersion;
    try {
      const result = await window.sg.revision(generation, request);
      if (generation !== this.generation || !this.dialog.open) return;
      if (!this.anchor || result.repo !== this.anchor.repo || result.scope !== this.anchor.scope ||
          result.selection !== this.anchor.sha || !result.ticket) throw Error();
      if (request.kind !== "open" && (request.ticket !== this.ticket || request.ticket === result.ticket)) throw Error();
      if (focus) {
        if (version !== this.fileVersion || selected !== this.selected ||
            selected !== focus.index || this.items[selected] !== focus.entry) throw Error();
        if (request.kind === "history" && (request.index !== selected || result.kind !== "files" ||
            result.action !== "history" || result.label !== focus.label)) throw Error();
      }
      if (origin) {
        if (request.kind === "browse") {
          // History replaced the native blob grant. Back first verifies the
          // same directory entry, then asks for the original range using
          // the newly issued ticket. Closing cancels either generation.
          if (request.index !== selected || result.kind !== "files" || result.label !== origin.label ||
              blameLineCount(origin.entry, result) !== origin.total) throw Error();
          this.traceSource = result.trace_available ? {label: result.label, total: origin.total} : undefined;
          this.ticket = result.ticket;
          this.edges = [];
          return this.read(++this.generation, { kind: "blame", ticket: result.ticket, range: origin.range }, origin);
        }
        if (request.kind === "blame" && (result.kind !== "blame" || !matchesOrigin(result.blame, origin))) throw Error();
      }
      if (request.kind === "blame" || result.kind === "blame") {
        if (request.kind !== "blame" || result.kind !== "blame" || selected !== this.selected ||
            request.ticket !== this.ticket || !blameMatches(result.blame, result.selection, request.range)) throw Error();
      }
      if (request.kind === "trace" || result.kind === "trace") {
        if (request.kind !== "trace" || result.kind !== "trace" || selected !== this.selected ||
            request.ticket !== this.ticket || !this.traceSource || result.ticket === request.ticket ||
            !traceMatches(result, result.selection, request.range, this.traceSource)) throw Error();
      }
      if (selection) {
        if (request.kind === "blame") {
          if (selection.view || result.kind !== "blame" || result.blame.label !== selection.label ||
              !request.range || request.range.first !== selection.range.first ||
              request.range.last !== selection.range.last) throw Error();
          // A stop notice (for example shallow history) must remain visible.
          // Only verified lines may start the second read on the same file.
          if (result.blame.range) {
            if (result.blame.total_lines !== selection.total) throw Error();
            this.ticket = result.ticket;
            this.status.textContent = "Finding last edits in the selected file’s history…";
            return this.read(++this.generation,
              { kind: "history", ticket: result.ticket, index: selected },
              { ...selection, view: result.blame });
          }
        } else if (request.kind === "browse") {
          if (!selection.view || request.index !== selected || result.kind !== "files" ||
              result.label !== selection.label || blameLineCount(selection.entry, result) !== selection.total) throw Error();
          this.lineRange = selection.range;
        } else if (request.kind !== "history" || !selection.view) throw Error();
      }
      this.ticket = result.ticket;
      this.status.textContent = "";
      this.area.inert = this.path.inert = false;
      this.area.hidden = false;
      const mode = this.previewMode === "pinned" ? "Pinned commit" :
        this.previewMode === "held" ? "Preview" : result.kind === "details" ? "Commit details" : "Files";
      this.source.textContent = mode + " · " + result.source + " (#" + result.repo +
        ") · " + result.scope + " · " + result.selection;
      if (result.kind === "details") {
        const {selection, forCopy, file} = this.anchor;
        if (!selection || result.details.sha !== result.selection || result.details.verified ||
            !sameLogSelection(selection, logSelection(this.log))) throw Error();
        if (file) {
          const entry = result.details.files[file.index];
          if (!entry || entry.path !== file.path || entry.status !== file.status) throw Error();
        }
        this.showDetails(result.details, selection, forCopy);
        if (file) this.changed?.reveal(file.index);
      } else if (result.kind === "blame" || result.kind === "trace") {
        const container = revisionNode("div", "", "revision-attribution");
        if (result.kind === "trace") {
          const rows = this.log.repo?.id === result.repo ? this.log.rows : [];
          renderTrace(container, result, rows, this.chooseBlame(), this.chooseBlame("trace"));
          if (result.boundary) this.offerComparisons(container, result);
        } else {
          renderBlame(container, result.blame, this.chooseBlame(),
            this.traceSource ? this.chooseBlame("trace") : undefined, this.fromBlame(result.blame));
          if (result.blame.range) this.offerComparisons(container, result.blame);
        }
        this.body.replaceChildren(container);
        this.focusPreview();
        if (origin) {
          const button = container.querySelector<HTMLButtonElement>('button[data-origin-line="' + origin.line + '"]');
          if (!button) throw Error();
          button.focus({ preventScroll: true });
          this.body.scrollTop = origin.top;
          this.body.scrollLeft = origin.left;
        }
      } else {
        this.traceSource = undefined;
        switch (result.action) {
          case "tree": this.showFolder(result); break;
          case "blob":
            if (request.kind !== "browse" || this.selected !== request.index) throw Error();
            this.showBlob(result);
            if (selection) {
              this.body.querySelector<HTMLButtonElement>('[data-file-line="' + selection.range.last + '"]')?.focus();
            }
            break;
          case "history": this.showEdges(result, origin, selection); break;
          case "diff":
            if (request.kind !== "compare" || !this.edges[request.index]) throw Error();
            this.showDiff(result, request.index);
            break;
        }
      }
    } catch {
      if (generation !== this.generation || !this.dialog.open) return;
      // A previous patch cannot stand in for a comparison that failed.
      this.reset();
      this.source.textContent = "Read unavailable";
      if (request.kind === "trace") {
        this.alert.textContent = "Cannot verify this range. Reopen Files on a regular committed file in Practice. " +
          "Trace requires complete linear history of at most 200 commits and bounded local objects.";
      } else if (request.kind === "blame") {
        this.alert.textContent = "Blame requires a standalone checkout and verifiable line origins. " +
          "Linked worktrees are unsupported. For a large file, reopen Files and try a smaller range.";
      } else {
        this.alert.textContent = request.kind === "open" && request.mode === "details"
          ? "Check the original parents and UTF-8 patch (1 MiB limit). Reload the log and try again."
          : "The checkout, history or local objects could not be verified within the preview limits. Reload the log and reopen Files.";
      }
    }
  }

  private showDetails(details: RevisionDetails, selection: LogSelection, forCopy: boolean) {
    this.commit = details;
    const comparison = details.parents.length > 1 ? "Merge · First parent → commit"
      : details.parents.length ? "Parent → commit" : "Empty tree → root commit";
    this.path.textContent = comparison + " · Git object only";
    if (this.previewMode) {
      if (this.previewMode === "held") this.path.append(" · Release Space to close");
    } else {
      // A completed read may arrive after another copy. Only a new user gesture
      // can publish the exact text from this still-current, reviewed selection.
      const copy = revisionNode("button", "Copy Full Message", "revision-copy");
      copy.disabled = !details.message;
      copy.onclick = event => {
        if (!event.isTrusted || !this.dialog.open || this.commit !== details) return;
        if (!sameLogSelection(selection, logSelection(this.log))) {
          copy.disabled = true;
          this.alert.textContent = "Selection changed. Reopen Details to copy this message.";
          return;
        }
        this.close();
        this.copyMessage(event, { selection, text: details.message });
      };
      this.path.append(copy);
      if (this.canExport) {
        const ticket = this.ticket;
        this.path.append(revisionButton("Create Patch…", () => {
          if (this.patch?.open) return;
          this.patch = new PatchDialog(ticket, details, () =>
            this.dialog.open && this.ticket === ticket && this.commit === details &&
            !!sameLogSelection(selection, logSelection(this.log)));
        }, "revision-export"));
      } else {
        this.path.append(revisionNode("span", "Patch export is available only in the main macOS Manager Practice window."));
      }
      if (forCopy) this.status.textContent = details.message
        ? "Review the message below, then choose Copy Full Message."
        : "This commit has no message to copy.";
    }
    const meta = revisionNode("pre", "Author   " + details.author + " · " + details.date +
      "\nTree     " + details.tree + "\nParents  " + (details.parents.join("  ") || "None"));
    const message = revisionNode("pre", details.message, "revision-message");
    const patch = revisionNode("pre", "", "revision-patch");
    if (details.patch) {
      const view = readPatch(patch, details.patch, {
        starts: revisionSections(details), held: this.previewMode === "held",
        split: this.split && !this.previewMode && !forCopy,
      });
      this.jumpToPatch = view.jump;
      this.body.replaceChildren(meta, message, view.root);
    } else {
      patch.textContent = "No changed files in this comparison.";
      this.body.replaceChildren(meta, message, patch);
    }
    this.listSetup("Filter changed files");
  }

  private showFolder(files: RevisionFiles) {
    this.items = files.entries;
    this.clearFile();
    this.selected = -1;
    this.path.replaceChildren();
    const parts = ["Root", ...(files.label ? files.label.split("/") : [])];
    this.depth = parts.length - 1;
    parts.forEach((name, i) => {
      const crumb = revisionButton(name, () => this.ascend(i));
      crumb.title = name;
      crumb.disabled = i === this.depth;
      this.path.append(crumb);
    });
    this.up.disabled = !this.depth;
    this.status.textContent = files.notice ?? "";
    this.body.textContent = "Select a file or folder. Press Return to open it, or inspect its history at this revision.";
    this.listSetup("Filter this folder");
  }

  private listSetup(label: string) {
    this.filter.value = "";
    this.filter.placeholder = label;
    this.filter.setAttribute("aria-label", label);
    this.up.hidden = this.preview.hidden = this.history.hidden = !!this.commit;
    if (this.commit && this.anchor?.selection) {
      const details = this.commit;
      const { selection, forCopy } = this.anchor;
      const ticket = this.ticket;
      const generation = this.generation;
      const copyFiles = !this.previewMode && !forCopy && this.copyFiles;
      this.changed = new ChangedFiles({
        details, ticket, available: this.canReadStatistics, plainTable: this.showPlainTable,
        displayedCounts: this.displayedCounts,
        copyFiles: copyFiles ? files => {
          if (this.filterIme.pending || this.patch?.open || !ticket) return;
          copyFiles(selection, { ...files, current: () =>
            this.generation === generation && !this.filterIme.pending && !this.patch?.open &&
            !this.previewMode && !this.area.inert && files.current() });
        } : undefined,
        // Copy Full Message must never start a line-count request.
        preference: forCopy || this.previewMode === "held" ? { mode: "tree" } : this.filePreference,
        current: () => this.dialog.open && this.ticket === ticket && this.commit === details &&
          (this.previewMode === "pinned" ?
            this.log.repo === selection.repo && this.log.snapshot === selection.snapshot &&
            this.log.scope === selection.scope && !this.log.error : !!sameLogSelection(selection, logSelection(this.log))),
        jump: index => this.jumpToPatch?.(index),
        filter: this.filter, list: this.list, count: this.count,
      });
    } else this.renderList();
    if (!this.previewMode) this.filter.focus();
  }

  private renderList() {
    if (this.changed) return this.changed.render();
    const key = logSearchKey(this.filter.value);
    const visible: HTMLButtonElement[] = [];
    this.items.forEach((item, i) => {
      if (key && !logSearchKey(item.name).includes(key)) return;
      const row = revisionButton("", () => this.select(i));
      row.dataset.revisionEntry = String(i);
      const type = revisionType(item);
      row.title = type + " · " + item.name;
      row.append(revisionNode("span", type), revisionNode("bdi", item.name));
      row.ondblclick = () => this.browse();
      row.onkeydown = event => {
        if (event.isComposing || event.keyCode === 229 || event.key === "Process") return;
        if (event.key === "Enter") {
          event.preventDefault();
          this.select(i);
          this.browse();
        }
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          const next = event.key === "ArrowDown" ? row.nextElementSibling : row.previousElementSibling;
          if (next instanceof HTMLButtonElement) {
            next.focus();
            this.select(Number(next.dataset.revisionEntry));
          }
        }
      };
      visible.push(row);
    });
    this.list.replaceChildren(...visible);
    this.count.textContent = visible.length + " of " + this.items.length + " entries";
    if (this.selected >= 0 && !visible.some(b => Number(b.dataset.revisionEntry) === this.selected)) {
      this.selected = -1;
      this.clearFile();
      this.body.textContent = "Select a file or folder to inspect its committed version.";
    }
    this.refreshList();
  }

  private refreshList() {
    const selected = this.items[this.selected];
    this.history.textContent = selected && selected.kind !== "tree" ? "File History" : "Folder History";
    this.history.title = selected ? selected.name : "Current folder";
    this.preview.disabled = !selected;
    this.preview.textContent = selected?.kind === "tree" ? "Open" : "Preview";
    const buttons = this.list.querySelectorAll<HTMLButtonElement>("button");
    for (const [i, row] of buttons.entries()) {
      const current = Number(row.dataset.revisionEntry) === this.selected;
      if (row.getAttribute("aria-pressed") !== String(current)) row.setAttribute("aria-pressed", String(current));
      const tab = current || (this.selected < 0 && !i) ? 0 : -1;
      if (!row.hasAttribute("tabindex") || row.tabIndex !== tab) row.tabIndex = tab;
    }
  }

  private clearFile() {
    this.fileVersion++;
    this.lineRange = null;
    this.traceSource = undefined;
    this.edges = [];
  }

  // A → B → A can keep both the directory ticket and row index. Controls
  // from the first preview must stay inactive even after returning to A.
  private fileGuard() {
    const { fileVersion, generation, ticket, selected } = this;
    return () => this.dialog.open && !this.area.inert && fileVersion === this.fileVersion &&
      selected === this.selected && ticket === this.ticket && generation === this.generation;
  }

  private select(index: number) {
    if (this.selected !== index) {
      this.selected = index;
      this.clearFile();
      const item = this.items[index];
      this.body.replaceChildren(revisionNode("pre", item.name + "\n" +
        revisionType(item) + " · " + item.mode + "\n" + item.oid));
    }
    this.refreshList();
  }

  private browse() {
    if (!this.commit && this.items[this.selected]) {
      this.request({ kind: "browse", ticket: this.ticket, index: this.selected });
    }
  }

  private ascend(depth: number) {
    this.request({ kind: "ancestor", ticket: this.ticket, depth });
  }

  private showHistory() {
    this.request({ kind: "history", ticket: this.ticket, index: this.selected < 0 ? null : this.selected });
  }

  private showBlob(files: RevisionFiles) {
    this.edges = [];
    const size = files.size === null ? "" : " · " + files.size + " bytes";
    const heading = revisionNode("strong", files.label + size);
    this.body.replaceChildren(heading);
    const total = blameLineCount(this.items[this.selected], files);
    if (!files.blame_available && this.items[this.selected]?.kind === "blob" && files.text !== null) {
      this.body.append(revisionNode("p", "Blame is unavailable for linked worktrees."));
    } else if (total !== null && total > 0 && total <= 2000) {
      if (files.trace_available) this.traceSource = { label: files.label, total };
      const current = this.fileGuard();
      const index = this.selected, entry = this.items[index];
      const controls = blameControls(total, null, this.chooseBlame(),
        this.traceSource ? this.chooseBlame("trace") : undefined, range => {
          if (!current() || this.items[index] !== entry) return;
          this.lineRange = range;
          this.request({kind: "blame", ticket: this.ticket, range},
            {index, entry, label: files.label, total, range, view: null});
        });
      const first = controls.querySelector<HTMLInputElement>("#blame-first")!;
      const last = controls.querySelector<HTMLInputElement>("#blame-last")!;
      const fill = (range: BlameRange) => {
        if (!current()) return;
        this.lineRange = range;
        first.value = String(range.first);
        last.value = String(range.last);
        controls.querySelector<HTMLElement>("#blame-error")!.textContent = "";
      };
      const lines = fileLines(files.text!, this.lineRange, fill);
      const sync = () => {
        if (!current()) return;
        this.lineRange = blameRange(first.valueAsNumber, last.valueAsNumber, total);
        markFileLines(lines, this.lineRange);
      };
      first.oninput = last.oninput = sync;
      if (this.lineRange) fill(this.lineRange);
      const hint = this.traceSource ? "Trace changes follows earlier edits within Practice limits." :
        "Last edits shows one origin per line. Full line tracing is unavailable in this workspace.";
      this.body.append(controls, revisionNode("p",
        "Select a line number. Shift-click or use Shift+↑/↓ to extend. " + hint), lines);
      this.focusPreview();
      if (this.lineRange) {
        lines.querySelector('[aria-pressed="true"]')?.scrollIntoView({ block: "nearest" });
      }
      return;
    } else if (total !== null) {
      this.body.append(revisionNode("p", total ? "Blame supports up to 2,000 lines." : "Empty file."));
    }
    if (files.notice) this.body.append(revisionNode("p", files.notice));
    this.body.append(revisionNode("pre", files.text ?? ""));
    this.focusPreview();
  }

  private focusPreview() {
    this.body.scrollTop = this.body.scrollLeft = 0;
    this.body.focus({ preventScroll: true });
  }

  private chooseBlame(kind: "blame" | "trace" = "blame") {
    const current = this.fileGuard(), ticket = this.ticket;
    return (range: BlameRange | null) => {
      if (!current()) return;
      if (range) this.lineRange = range;
      if (kind === "trace") {
        if (range && this.traceSource) this.request({ kind, ticket, range });
      } else {
        this.request({ kind, ticket, range });
      }
    };
  }

  private fromBlame(view: BlameView) {
    const index = this.selected;
    const entry = this.items?.[index];
    const { range, total_lines: total } = view;
    if (!entry || !range || !total) return;
    const current = this.fileGuard(), ticket = this.ticket;
    return (line: BlameLine) => {
      if (!current() || this.items[index] !== entry || view.lines[line.line - range.first] !== line) return;
      // Ask only for the selected file. The origin ID stays in this
      // window as a highlight hint, never as a read or path grant.
      this.request({ kind: "history", ticket, index }, {
        index, entry, range, total, label: view.label, revision: line.revision, line: line.line,
        top: this.body.scrollTop, left: this.body.scrollLeft,
      });
    };
  }

  private offerComparisons(container: HTMLElement, view: BlameView | TraceView) {
    const index = this.selected, entry = this.items?.[index];
    const {range, label, total_lines: total} = view;
    if (!entry || !range || !total) return;
    const current = this.fileGuard();
    const trace = "kind" in view;
    const button = revisionButton(trace ? "Compare traced changes" : "Compare last edits", () => {
      if (!current() || this.items[index] !== entry) return;
      this.request({kind: "history", ticket: this.ticket, index}, {entry, index, range, label, total, view});
    }, "selection-compare");
    // Editing the numeric fields does not change the result already on screen.
    button.textContent += " · lines " + range.first + "–" + range.last;
    container.querySelector("table")!.before(button);
  }

  private showEdges(files: RevisionFiles, origin?: LineOrigin, selection?: SelectionFocus) {
    this.edges = files.history;
    const current = () => this.dialog.open && !this.area.inert && this.edges === files.history;
    const matches = origin ? originMatches(this.edges, origin.revision) : [];
    const edges = revisionNode("div", "", "revision-edges");
    for (const [index, edge] of this.edges.entries()) {
      const path = edge.previous_label ? edge.previous_label + " → " + edge.label : edge.label;
      const parent = edge.parent ? "Parent " + edge.parent_number + "/" + edge.parent_count : "Empty tree";
      const row = revisionButton("", () => {
        if (current() && !row.hidden) this.request({ kind: "compare", ticket: this.ticket, index });
      });
      if (origin && matches.includes(index)) {
        row.dataset.originMatch = "true";
        row.append(revisionNode("strong", "Blame match · line " + origin.line));
      }
      row.dataset.revisionEdge = String(index);
      row.append(revisionNode("strong", edge.revision.slice(0, 10) + " · " + parent + " · " + edge.status),
        revisionNode("span", edge.subject), revisionNode("bdi", path || "Root"));
      row.title = (edge.parent ?? "Empty tree") + " → " + edge.revision;
      edges.append(row);
    }
    const note = files.notice ?? (files.partial ? "Earlier history may be missing." : "");
    const heading = revisionNode("strong", "History · " + (files.label || "Root"));
    const comparison = revisionNode("section", "", "revision-comparison");
    comparison.append(revisionNode("pre",
      this.edges.length ? "Choose a parent comparison to see its patch." : "No changes in the examined history.",
      "revision-diff"));
    this.body.replaceChildren(heading, revisionNode("p", note), edges, comparison);
    if (selection) {
      showSelectionHistory(this.body, edges, files, selection, current, () => {
        if (this.selected === selection.index && this.items[selection.index] === selection.entry) {
          this.request({kind: "browse", ticket: this.ticket, index: selection.index}, selection);
        }
      });
    } else if (origin) {
      const bar = revisionNode("div", "", "revision-origin");
      const back = revisionButton("Back to Blame", () => {
        if (current() && this.selected === origin.index && this.items[origin.index] === origin.entry) {
          this.request({ kind: "browse", ticket: this.ticket, index: origin.index }, origin);
        }
      }, "revision-back-blame");
      const message = matches.length ?
        "Choose a highlighted comparison for the whole file." :
        "No match in this file history. The origin may be on another path or outside the examined range.";
      const caption = revisionNode("span", "Line " + origin.line + " · " + origin.revision.slice(0, 12) + " · " + message);
      caption.title = origin.revision;
      caption.setAttribute("role", "status");
      bar.append(back, caption);
      this.body.prepend(bar);
      this.body.scrollTop = this.body.scrollLeft = 0;
      const focus = matches.length ? edges.children[matches[0]] as HTMLElement : back;
      focus.focus({ preventScroll: true });
      if (matches.length) edges.scrollTop = focus.getBoundingClientRect().top - edges.getBoundingClientRect().top;
    } else if (this.edges.length) (edges.firstElementChild as HTMLElement).focus();
    else this.history.focus();
  }

  private showDiff(files: RevisionFiles, index: number) {
    const edge = this.edges[index];
    const target = ui("revision-comparison");
    const pre = revisionNode("pre", "", "revision-diff");
    const prefix = (edge.parent ?? "Empty tree") + " → " + edge.revision + "\n" +
      (files.notice ? files.notice + "\n" : "");
    if (files.text) {
      target.replaceChildren(readPatch(pre, files.text, { prefix, partial: files.partial, split: this.split }).root);
    } else {
      pre.textContent = prefix;
      target.replaceChildren(pre);
    }
    for (const row of this.body.querySelectorAll<HTMLButtonElement>("button[data-revision-edge]")) {
      row.setAttribute("aria-pressed", String(Number(row.dataset.revisionEdge) === index));
      if (Number(row.dataset.revisionEdge) === index) row.focus({ preventScroll: true });
    }
    target.scrollIntoView({ block: "nearest" });
  }
}
