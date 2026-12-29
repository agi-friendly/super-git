// These are independent observations of the existing index and a proposed
// index. Neither preview grants permission to write, even with no blockers.
type PreviewVersion = "staged" | "working";
interface PreviewRequest {
  snapshot: string;
  version: PreviewVersion;
  rows: number[];
}
interface PreviewReply extends PreviewRequest {
  branch: string;
  head: string;
  paths: string[];
  overwrites: string[];
  remaining_staged: string[];
  patch: string;
  excluded: string[];
  excluded_patch: string;
  author: string | null;
  committer: string | null;
  blockers: string[];
  message: string | null;
}

// Git sorts by raw bytes. Compare exact names without trusting display order
// or normalizing two distinct paths into the same label.
function sameReviewPaths(actual: string[], expected: string[]) {
  if (!Array.isArray(actual) || actual.length !== expected.length) return false;
  const names = new Set(actual);
  return names.size === actual.length && expected.every(path => names.has(path));
}

function previewMatches(list: ChangeList, request: PreviewRequest, reply: PreviewReply) {
  const staged = request.version === "staged";
  const selected = new Set(request.rows);
  const paths = request.rows.map(row => list.rows[row].path);
  const kept = list.rows.filter((file, row) => !selected.has(row) && changeVersion(file, "staged"));
  const replaced = !staged ? request.rows.filter(row => changeVersion(list.rows[row], "staged")) : [];
  const excluded = staged ? list.rows.filter(file => changeVersion(file, "unstaged")) : [];
  return request.snapshot === list.snapshot && reply.snapshot === request.snapshot &&
    reply.version === request.version &&
    reply.head === list.head && reply.branch === list.branch &&
    reply.rows.length === request.rows.length && reply.rows.every((row, i) => row === request.rows[i]) &&
    sameReviewPaths(reply.paths, paths) && sameReviewPaths(reply.remaining_staged, kept.map(file => file.path)) &&
    sameReviewPaths(reply.overwrites, replaced.map(row => list.rows[row].path)) &&
    sameReviewPaths(reply.excluded, excluded.map(file => file.path)) &&
    !!reply.patch &&
    (staged ? !!reply.message?.trim() || reply.blockers.length > 0 :
      reply.message === null && !reply.excluded_patch && reply.author === null && reply.committer === null);
}

// Only the sample picker can switch versions. An ordinary working
// comparison has its own explicit entry point and never proposes an index.
type PreviewSource =
  | { mode: "sample"; read: (request: PreviewRequest, signal: AbortSignal) => Promise<PreviewReply> }
  | { mode: "workspace"; read: ChangesReader; currentPin: () => WorkspaceEntry | undefined; checkCommit: boolean };

function stagedMatches(list: ChangeList, request: StagedReview, reply: ChangesReply): reply is StagedReply {
  return reply.kind === "staged" && request.snapshot === list.snapshot && reply.snapshot === request.snapshot &&
    reply.head === list.head && reply.branch === list.branch &&
    Array.isArray(reply.rows) && reply.rows.length === request.rows.length &&
    reply.rows.every((row, i) => row === request.rows[i]) &&
    Array.isArray(reply.patches) && reply.patches.length === request.rows.length &&
    reply.patches.every(patch => typeof patch === "string" && patch.length > 0) &&
    (reply.message === null || typeof reply.message === "string");
}

// Native failures can contain private paths or settings. Never render an
// arbitrary reason, even when the rest of a response looks valid.
function candidateReason(reason: CandidateReason): string {
  switch (reason) {
    case "draft": return "Save or restore a draft for this branch and HEAD first.";
    case "target": return "Check the pinned Work Target, branch and HEAD, then refresh Changes.";
    case "layout": return "This check requires a directly registered main checkout.";
    case "files": return "Choose a staged modification. Additions, deletions, renames and ambiguous lists cannot be checked.";
    case "evidence": return "Cannot confirm complete text changes. Refresh Changes or check for binary, mode-only or oversized edits.";
    case "boundary": return "Git identity, commit policy and the entire checkout are outside this check.";
    default: throw Error();
  }
}

function candidateMatches(list: ChangeList, request: CandidateRequest, reply: ChangesReply): reply is CandidateReply {
  if (reply.kind !== "candidate" || list.snapshot !== request.snapshot || reply.snapshot !== request.snapshot ||
      reply.row !== request.row || reply.head !== list.head || reply.branch !== list.branch) return false;
  const selected = list.rows[request.row];
  if (!selected || !changeVersion(selected, "staged")) return false;
  const result = reply.assessment;
  if (result.state === "blocked" || result.state === "unknown") return reply.message === null;
  // This view never receives the full writer's identity or policy result.
  if (result.state !== "limited" || "author" in result || "committer" in result ||
      result.reason !== "boundary" || selected.index !== "M" || selected.original !== null ||
      selected.conflict || (selected.worktree !== " " && selected.worktree !== "M")) return false;
  const kept = list.rows.filter((file, row) => row !== request.row && changeVersion(file, "staged"));
  const excluded = list.rows.filter(file => changeVersion(file, "unstaged"));
  return typeof reply.head === "string" && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(reply.head) && !/^0+$/.test(reply.head) &&
    typeof result.blob === "string" && result.blob.length === reply.head.length &&
    /^[a-f0-9]+$/.test(result.blob) && !/^0+$/.test(result.blob) &&
    typeof reply.branch === "string" && !!reply.branch.trim() &&
    typeof reply.message === "string" && !!reply.message.trim() &&
    typeof result.patch === "string" && !!result.patch.trim() &&
    typeof result.excluded_patch === "string" &&
    (changeVersion(selected, "unstaged") ? !!result.excluded_patch.trim() : !result.excluded_patch) &&
    sameReviewPaths(result.remaining, kept.map(file => file.path)) &&
    sameReviewPaths(result.excluded, excluded.map(file => file.path));
}

// A working comparison is the pinned list's tracked whole-file edit.
// A path or patch label alone cannot identify the reviewed version.
function workingEdit(file: ChangedPath) {
  return !file.conflict && file.original === null && file.worktree === "M" &&
    !/["\\\u0000-\u001f\u007f-\u009f]/u.test(file.path) &&
    (file.index === " " || file.index === "M");
}

function fullReviewId(value: unknown): value is string {
  return typeof value === "string" && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(value) && !/^0+$/.test(value);
}

function workingLimit(list?: ChangeList, pin?: WorkspaceEntry) {
  if (!list) return "Refresh Changes to verify the Work Target.";
  // Only directly registered macOS mains carry a tracking state. Both
  // on and off qualify for display. The worker rechecks the actual scope.
  if (!pin?.main || !pin.path || pin.name !== list.name || !pin.available ||
      (pin.tracking !== "on" && pin.tracking !== "off")) {
    return "Review for staging requires a directly registered main checkout.";
  }
  if (!fullReviewId(list.head) || !list.branch?.trim()) return "Choose a local branch with a commit.";
  if (pin.branch !== list.branch) return "The pinned branch changed. Refresh the checkout first.";
  if (new Set(list.rows.map(row => row.path)).size !== list.rows.length ||
      list.rows.some(row => row.conflict || row.original !== null ||
        ![" M", "MM", "MD", "M ", "A ", "AM", "AD", "D ", " D", "??"].includes(row.index + row.worktree) ||
        row.path.split("/").some(name => !name || name === "." || name === ".." || name.toLowerCase() === ".git"))) {
    return "Cannot review a list with conflicts, renames, duplicate paths or unsupported entries.";
  }
  return list.rows.some(workingEdit) ? "" : "No supported tracked modifications to review.";
}

function workingPatch(file: WorkingFile, staged: boolean) {
  const { path, mode, index_blob, working_blob } = file;
  const text = staged ? file.staged_patch : file.patch;
  if (typeof text !== "string" || !text.endsWith("\n") || text.includes("\0") ||
      text.includes("\ndiff --git ")) return false;
  const [header, line, before, after, hunk] = text.split("\n", 5);
  const matches = (value: string, prefix: string) =>
    value === prefix + path || (path.includes(" ") && value === prefix + path + "\t");
  if (header !== "diff --git a/" + path + " b/" + path || !hunk?.startsWith("@@ -") ||
      !matches(before, "--- a/") || !matches(after, "+++ b/")) return false;
  const old = staged ? line.slice("index ".length, "index ".length + index_blob.length) : index_blob;
  const next = staged ? index_blob : working_blob;
  return fullReviewId(old) && old !== next && old !== working_blob &&
    line === "index " + old + ".." + next + " " + mode;
}

function workingMatches(list: ChangeList, request: WorkingReview, reply: ChangesReply): reply is WorkingReply {
  if (reply.kind !== "working" || Object.keys(reply).length !== 6 ||
      request.snapshot !== list.snapshot || reply.snapshot !== request.snapshot ||
      !fullReviewId(reply.head) || reply.head !== list.head || !reply.branch || reply.branch !== list.branch ||
      !request.rows.length || request.rows.length > 8 || !Array.isArray(reply.rows) || !Array.isArray(reply.files) ||
      reply.rows.length !== request.rows.length || reply.files.length !== request.rows.length) return false;
  return request.rows.every((row, i) => {
    const entry = list.rows[row], file = reply.files[i];
    if (!Number.isInteger(row) || (i && row <= request.rows[i - 1]) || reply.rows[i] !== row ||
        !entry || !workingEdit(entry) || !file || Object.keys(file).length !== 6 || file.path !== entry.path ||
        (file.mode !== "100644" && file.mode !== "100755") ||
        !fullReviewId(file.index_blob) || !fullReviewId(file.working_blob) ||
        file.index_blob.length !== reply.head.length || file.working_blob.length !== reply.head.length ||
        !workingPatch(file, false)) return false;
    // For MM the staged destination must be exactly the starting blob of
    // the working patch. Never silently omit the older staged version.
    return entry.index === "M" ? workingPatch(file, true) : file.staged_patch === null;
  });
}

class PreviewDialog {
  readonly button = changeButton("Review Files…", () => this.open());
  private readonly dialog = changeNode("dialog");
  private readonly target = changeNode("div", "preview-target");
  private readonly staged = changeButton("Staged", () => this.show("staged"));
  private readonly working = changeButton("Working", () => this.show("working"));
  private readonly listbox = changeNode("div", "preview-files");
  private readonly review = changeButton("", () => this.start());
  private readonly check?: HTMLButtonElement;
  private readonly stop = changeButton("Cancel Read", () => {
    const retry = this.forStaging && document.activeElement === this.stop;
    this.clear("Read cancelled.");
    if (retry) this.review.focus({ preventScroll: true });
  });
  private readonly status = changeNode("div", "preview-status");
  private readonly result = changeNode("div", "preview-result");
  private readonly boxes = new Map<HTMLInputElement, number[]>();
  private readonly picks = { staged: new Set<number>(), working: new Set<number>() };
  private readonly jobs = new Set<Promise<void>>();
  private list?: ChangeList;
  private current?: AbortController;
  private version: PreviewVersion = "staged";

  private blocked = "";

  constructor(private readonly source: PreviewSource, private readonly forStaging = false) {
    if (forStaging && (source.mode !== "workspace" || !source.checkCommit)) throw Error();
    const sample = source.mode === "sample";
    const prefix = sample ? "preview" : forStaging ? "working-review" : "staged-review";
    this.button.id = "show-" + prefix;
    if (!sample) this.button.textContent = forStaging ? "Review for Staging…" : "Review Staged…";
    this.button.disabled = true;
    this.button.setAttribute("aria-haspopup", "dialog");
    this.dialog.id = prefix + "-dialog";
    this.dialog.setAttribute("aria-labelledby", prefix + "-title");
    const heading = changeNode("div", "preview-heading");
    const title = changeNode("h2", "", sample ? "Whole-file review · Read only" :
      forStaging ? "Review for staging · Read only" : "Staged changes · Read only");
    title.id = prefix + "-title";
    const close = changeButton("Close", () => this.close());
    close.id = prefix + "-close";
    heading.append(title, close);
    this.review.id = prefix + "-read";
    this.stop.id = prefix + "-stop";
    this.status.setAttribute("role", "status");
    const sidebar = changeNode("div", "preview-sidebar");
    if (sample) {
      this.staged.id = "preview-staged";
      this.working.id = "preview-working";
      const versions = changeNode("div", "preview-versions");
      versions.append(this.staged, this.working);
      sidebar.append(versions);
    }
    sidebar.append(this.listbox, this.review);
    if (!forStaging && source.mode === "workspace" && source.checkCommit) {
      this.check = changeButton("Check Commit Contents", () => this.start(true));
      this.check.id = "staged-review-check";
      const note = changeNode("div", "preview-check-note",
        "Check one modified text file and its saved draft on the pinned Work Target. Requires a directly registered main checkout. No identity lookup, approval, Git writes or network.");
      note.id = "staged-review-notice";
      this.check.setAttribute("aria-describedby", note.id);
      sidebar.append(note, this.check);
    }
    sidebar.append(this.stop);
    this.result.tabIndex = 0;
    this.result.setAttribute("role", "region");
    this.result.setAttribute("aria-label", "Review details");
    const body = changeNode("div", "preview-body");
    body.append(sidebar, this.result);
    this.dialog.append(heading, this.target, changeNode("div", "preview-note", sample ?
      "All changes, independent of filters. Closing clears your picks. Nothing is staged or committed." :
      forStaging ? "Choose 1–8 tracked text modifications on a directly registered main checkout. Filters do not apply. " +
        "Closing clears your picks. No staging or approval." :
      "Select up to 8 staged files, independent of filters. Closing clears your picks. No Git changes."),
      body, this.status);
    this.dialog.oncancel = event => { event.preventDefault(); this.close(); };
    document.body.append(this.dialog);
  }

  setList(list?: ChangeList, pin?: WorkspaceEntry) {
    this.close();
    this.list = list;
    if (this.forStaging) {
      this.blocked = workingLimit(list, pin);
      this.button.title = this.blocked || "Read whole working changes. No files will be staged.";
    }
    this.comparing(false);
  }

  filterChanged() {
    if (this.dialog.open && (this.check || this.forStaging)) this.close();
  }

  comparing(busy: boolean) {
    if (this.forStaging) {
      if (busy && this.dialog.open) this.close();
      this.button.disabled = busy || !this.list || !!this.blocked;
      return;
    }
    // A single diff and a staged set share a cancellation generation.
    // Opening the set must not turn an in-flight diff into an error.
    this.button.disabled = !this.list?.rows.length || (this.source.mode === "workspace" &&
      (busy || !this.list.rows.some(file => changeVersion(file, "staged"))));
  }

  async settled() {
    while (this.jobs.size) await Promise.all(this.jobs);
  }

  private close() {
    if (this.dialog.open) this.dialog.close();
    this.picks.staged.clear();
    this.picks.working.clear();
    this.boxes.clear();
    this.clear("");
    this.listbox.replaceChildren();
    this.target.textContent = "";
    this.status.textContent = "";
  }

  private open() {
    const list = this.list;
    if (!list || this.dialog.open || this.button.disabled) return;
    if (this.source.mode === "workspace") {
      const pin = this.source.currentPin();
      if (!pin || (this.forStaging && workingLimit(list, pin))) return;
      this.target.textContent = ["Work Target #" + pin.id, changeLabel(list.name),
        changeLabel(list.branch ?? "Detached HEAD"), list.head ?? "Unborn"].join(" · ") +
        "\n" + changeLabel(pin.path ?? "Path unavailable");
      this.show(this.forStaging ? "working" : "staged");
      this.dialog.showModal();
      this.boxes.keys().next().value?.focus();
      return;
    }
    this.target.textContent = ["Work Target", changeLabel(list.name),
      changeLabel(list.branch ?? "Detached HEAD"), list.head ?? "Unborn"].join(" · ");
    this.show(list.rows.some(file => changeVersion(file, "staged")) ? "staged" : "working");
    this.dialog.showModal();
    (this.version === "staged" ? this.staged : this.working).focus();
  }

  private show(version: PreviewVersion) {
    const list = this.list;
    if (!list || (this.dialog.open && this.version === version)) return;
    this.version = version;
    const staged = version === "staged";
    this.staged.setAttribute("aria-pressed", String(staged));
    this.working.setAttribute("aria-pressed", String(!staged));
    const sample = this.source.mode === "sample";
    this.review.textContent = sample ? (staged ? "Preview Commit" : "Preview Staging") :
      this.forStaging ? "Read Working Diffs" : "Read Staged Diffs";
    this.boxes.clear();
    this.listbox.replaceChildren();
    const seen = new Set(list.rows.map(file => file.path));
    if (sample && (!list.head || !list.branch)) {
      this.clear("Review requires a local branch with a commit.", true);
      return;
    }
    if (list.rows.length !== seen.size || list.rows.some(file => file.conflict || (sample && file.original !== null))) {
      this.clear(sample ? "Resolve conflicts, duplicate paths and renames before reviewing files." :
        "Resolve conflicts and duplicate paths before reviewing staged changes.", true);
      return;
    }

    // Group the original row numbers without deriving any request from
    // display text, the selected diff, or a filtered position.
    const folders = new Map<string, { rows: number[]; group: HTMLElement }>();
    const all: number[] = [];
    this.choice(this.listbox, this.forStaging ? "All eligible modifications" : "All " + version + " files", all);
    list.rows.forEach((file, row) => {
      if (this.forStaging ? !workingEdit(file) : !changeVersion(file, staged ? "staged" : "unstaged")) return;
      all.push(row);
      const parts = file.path.split("/");
      let parent: HTMLElement = this.listbox;
      let folder = "";
      while (parts.length > 1 && parts.length <= 16) {
        const name = parts.shift()! + "/";
        folder += name;
        let section = folders.get(folder);
        if (!section) {
          const group = changeNode("div", "preview-folder");
          section = { rows: [], group };
          this.choice(parent, changeLabel(name), section.rows, changeLabel(folder));
          parent.append(group);
          folders.set(folder, section);
        }
        section.rows.push(row);
        parent = section.group;
      }
      const mixed = changeVersion(file, "staged") && changeVersion(file, "unstaged");
      const note = this.forStaging ? (mixed ? "MM · Staged version at risk" : "Modified") :
        mixed ? staged ? "Working edits excluded" : "Replaces staged" : file.original ? "Renamed" :
        file.index === "?" ? "Untracked" : (staged ? file.index : file.worktree) === "D" ? "Deletion" : "";
      const box = this.choice(parent, changeLabel(parts.join("/")), [row], changeTitle(file), note);
      box.dataset.row = String(row);
    });
    if (this.forStaging) {
      const omitted = list.rows.filter(file => changeVersion(file, "unstaged")).length - all.length;
      if (omitted > 0) {
        this.listbox.append(changeNode("div", "preview-check-note",
          "Other working paths · " + omitted + " excluded. Only tracked modifications with supported names can be selected."));
      }
    }
    this.clear(all.length ? "" : "No " + version + " changes for this target.");
  }

  private choice(parent: HTMLElement, name: string, rows: number[], title = name, note = "") {
    const label = changeNode("label");
    const box = changeNode("input");
    box.type = "checkbox";
    box.setAttribute("aria-label", note ? title + " · " + note : title);
    label.title = title;
    label.append(box, changeNode("span", "", name));
    if (note) label.append(changeNode("small", "", note));
    this.boxes.set(box, rows);
    box.onchange = () => {
      const picks = this.picks[this.version];
      for (const row of rows) {
        if (box.checked) picks.add(row);
        else picks.delete(row);
      }
      this.clear("");
    };
    parent.append(label);
    return box;
  }

  private clear(message: string, warning = false) {
    this.current?.abort();
    this.current = undefined;
    this.result.setAttribute("aria-busy", "false");
    this.stop.hidden = true;
    this.result.replaceChildren();
    this.result.scrollTop = 0;
    const picks = this.picks[this.version];
    for (const [box, rows] of this.boxes) {
      const count = rows.filter(row => picks.has(row)).length;
      box.checked = count > 0 && count === rows.length;
      box.indeterminate = count > 0 && count < rows.length;
      box.disabled = !rows.length;
    }
    const limit = this.source.mode === "workspace" ? 8 : 128;
    this.review.disabled = !picks.size || picks.size > limit;
    if (this.check) this.check.disabled = picks.size !== 1;
    const hint = this.version === "staged" ?
      "Compare " + (this.list?.head ? "HEAD" : "the empty tree") + " with staged versions and review the saved draft." :
      this.forStaging ? "Compare index and working bytes. The index stays unchanged." :
      "Compare the index with whole working files. The saved draft is unused.";
    this.notice(message || (picks.size > limit ? "Choose up to " + limit + " files per preview." :
      picks.size + " selected · " + hint), warning || picks.size > limit);
  }

  private notice(text: string, warning: boolean) {
    this.status.textContent = text;
    this.status.classList.toggle("warning", warning);
  }

  private start(checkCommit = false) {
    const list = this.list;
    if (!list || this.current || this.review.disabled || !this.dialog.open) return;
    if (this.source.mode === "workspace" && !this.source.currentPin()) return;
    if (checkCommit && (!this.check || this.check.disabled || this.picks.staged.size !== 1)) return;
    if (this.source.mode === "workspace" && this.forStaging !== (this.version === "working")) return;
    const request = { snapshot: list.snapshot, version: this.version,
      rows: [...this.picks[this.version]].sort((a, b) => a - b) };
    const current = this.current = new AbortController();
    this.review.disabled = true;
    if (this.check) this.check.disabled = true;
    this.stop.hidden = false;
    this.result.replaceChildren();
    this.result.setAttribute("aria-busy", "true");
    this.notice("Verifying the pinned checkout and selected files…", false);
    const job = this.load(list, request, current, checkCommit);
    this.jobs.add(job);
    void job.finally(() => this.jobs.delete(job));
  }

  private async load(list: ChangeList, request: PreviewRequest, current: AbortController, checkCommit: boolean) {
    try {
      if (this.source.mode === "workspace") {
        const { snapshot, rows } = request;
        if (this.forStaging) {
          const query: WorkingReview = { kind: "working", snapshot, rows };
          const reply = await this.source.read(query, current.signal);
          if (current !== this.current || !this.source.currentPin()) return;
          if (!workingMatches(list, query, reply)) throw Error();
          this.displayWorking(list, reply);
          this.notice("Read-only review · " + rows.length + " selected · Working bytes at the last check. " +
            "Read again after edits. No staging or approval.", false);
          return;
        }
        if (checkCommit) {
          const query: CandidateRequest = { kind: "candidate", snapshot, row: rows[0] };
          const reply = await this.source.read(query, current.signal);
          if (current !== this.current || !this.source.currentPin()) return;
          if (!candidateMatches(list, query, reply)) throw Error();
          this.displayCandidate(list, reply);
          return;
        }
        const query: StagedReview = { kind: "staged", snapshot, rows };
        const reply = await this.source.read(query, current.signal);
        if (current !== this.current || !this.source.currentPin()) return;
        if (!stagedMatches(list, query, reply)) throw Error();
        this.displayStaged(list, reply);
        this.notice("Read-only review · " + rows.length + " selected · Refresh after external edits.", false);
        return;
      }
      const reply = await this.source.read(request, current.signal);
      if (current !== this.current) return;
      if (!previewMatches(list, request, reply)) throw Error();
      this.display(reply);
      this.notice(reply.blockers.length ? "Blocked · See the reasons above." :
        "Read-only preview · " + reply.paths.length + " selected · Refresh after external edits.", !!reply.blockers.length);
    } catch (error) {
      if (current !== this.current) return;
      this.result.replaceChildren();
      if (this.source.mode === "workspace") {
        if (this.source.currentPin()) {
          this.notice(this.forStaging ?
            "Cannot verify these working changes. Refresh Changes and check for locks, binary data, mode changes or oversized files. The index stays unchanged." :
            checkCommit ?
            "Unknown · Cannot verify commit contents. Refresh Changes and check Draft. Execution locked." :
            "Cannot verify staged changes. Close and refresh Changes, check Draft, or select fewer files.", true);
        }
        return;
      }
      // Map known categories only. A helper diagnostic can contain private data.
      this.notice(error === "EXAMPLE_CHANGED" ?
        "Example changed. Close this window and run ManagerPractice.command --fresh." :
        error === "REVIEW_TOO_LARGE" ?
        "Review too large. Shorten the draft or select fewer files." :
        "Preview unavailable. Close and refresh Changes, then check your selection.", true);
    } finally {
      if (current === this.current) {
        this.current = undefined;
        this.result.setAttribute("aria-busy", "false");
        this.stop.hidden = true;
        this.review.disabled = false;
        if (this.check) this.check.disabled = this.picks.staged.size !== 1;
      }
    }
  }

  private paths(title: string, name: string, values: string[]) {
    const group = changeNode("div", "preview-" + name);
    group.append(changeNode("h3", "", title + " · " + values.length));
    for (const value of values) group.append(changeNode("div", "", value));
    this.result.append(group);
  }

  private stagedPaths(list: ChangeList, rows: number[]) {
    const picked = new Set(rows);
    const kept = list.rows.filter((file, row) => !picked.has(row) && changeVersion(file, "staged"));
    const working = list.rows.filter(file => file.index !== "?" && changeVersion(file, "unstaged"));
    const untracked = list.rows.filter(file => file.index === "?");
    this.paths("Selected staged files", "included", rows.map(row => changeTitle(list.rows[row])));
    this.paths("Other staged files", "kept", kept.map(changeTitle));
    this.paths("Excluded working edits", "excluded", working.map(changeTitle));
    this.paths("Untracked files", "untracked", untracked.map(changeTitle));
  }

  private displayWorking(list: ChangeList, reply: WorkingReply) {
    const picked = new Set(reply.rows);
    const remaining = list.rows.filter((file, row) => !picked.has(row) && changeVersion(file, "staged"));
    const other = list.rows.filter((file, row) => !picked.has(row) && changeVersion(file, "unstaged"));
    this.paths("Selected working versions", "included", reply.rows.map(row => changeTitle(list.rows[row])));
    this.paths("Other staged paths", "remaining", remaining.map(changeTitle));
    this.paths("Other working paths · Names only", "excluded", other.map(changeTitle));
    const budget = { rows: 8000 };
    const patch = (style: string, raw: string) => readPatch(changeNode("pre", style), raw, { remaining: budget }).root;
    reply.files.forEach((file, i) => {
      const card = changeNode("section", "working-file");
      card.dataset.row = String(reply.rows[i]);
      card.append(changeNode("h3", "working-path", changeLabel(file.path)),
        changeNode("div", "working-mode", "File mode · " + file.mode),
        changeNode("div", "working-index-blob", "Index blob · " + file.index_blob),
        changeNode("div", "working-disk-blob", "Working blob · " + file.working_blob));
      if (file.staged_patch !== null) {
        card.append(changeNode("div", "working-warning",
          "MM · Staging the whole file would replace the current staged version. " +
          "That would need separate confirmation. This review grants no approval."),
          changeNode("h3", "", "HEAD → Index · Current staged changes"),
          patch("preview-excluded-patch", file.staged_patch));
      }
      card.append(changeNode("h3", "", "Index → Working tree · Last checked"),
        patch("preview-patch", file.patch));
      this.result.append(card);
    });
    this.result.scrollTop = 0;
  }

  private displayStaged(list: ChangeList, reply: StagedReply) {
    this.stagedPaths(list, reply.rows);
    this.result.append(changeNode("h3", "", "Saved draft"),
      changeNode("pre", "preview-message", reply.message ?? "No saved draft."));
    const base = list.head ? "HEAD" : "Empty tree";
    reply.rows.forEach((row, index) => {
      this.result.append(changeNode("h3", "", base + " → Index · " + changeTitle(list.rows[row])),
        changeNode("pre", "preview-patch", reply.patches[index]));
    });
    this.result.scrollTop = 0;
  }

  private displayCandidate(list: ChangeList, reply: CandidateReply) {
    const result = reply.assessment;
    if (result.state !== "limited") {
      const status = result.state === "blocked" ? "Blocked" : "Unknown";
      this.notice(status + " · " + candidateReason(result.reason) + " Execution locked.", true);
      return;
    }
    const scope = changeNode("details", "preview-scope");
    const checks = changeNode("ul");
    checks.append(
      changeNode("li", "", "The author and committer names and email addresses Git would use, and which settings supply them (repository, global or system)."),
      changeNode("li", "", "Commit policy and signing settings."),
      changeNode("li", "", "Configured hook paths and commit hook presence, even for non-executable files. No hook contents or execution."),
      changeNode("li", "", "Other tracked files, only for a broader review of the checkout."));
    scope.append(changeNode("summary", "", "What remains unverified?"),
      changeNode("div", "", "These checks would require separate permission. Opening this list grants no access."), checks);
    this.result.append(changeNode("div", "preview-blocked", candidateReason(result.reason)),
      changeNode("div", "preview-author", "Author · Unverified"),
      changeNode("div", "preview-committer", "Committer · Unverified"),
      scope,
      changeNode("h3", "", "Parent commit"),
      changeNode("div", "preview-parent", reply.head!),
      changeNode("h3", "", "Staged blob ID from Git"),
      changeNode("div", "preview-blob", result.blob),
      changeNode("h3", "", "Saved draft"), changeNode("pre", "preview-message", reply.message!));
    this.stagedPaths(list, [reply.row]);
    this.result.append(changeNode("div", "preview-check-note",
      "Other staged files stay staged. Working files remain unchanged. Other paths are listed by name only."),
      changeNode("h3", "", "HEAD → Index · " + changeTitle(list.rows[reply.row])),
      changeNode("pre", "preview-patch", result.patch));
    if (result.excluded_patch) {
      this.result.append(changeNode("h3", "", "Excluded · Index → Working tree · " + changeTitle(list.rows[reply.row])),
        changeNode("pre", "preview-excluded-patch", result.excluded_patch));
    }
    this.result.scrollTop = 0;
    this.notice("Limited · Execution locked. Refresh after external edits.", true);
  }

  private display(reply: PreviewReply) {
    const staged = reply.version === "staged";
    if (reply.blockers.length) this.paths("Review blocked", "blocked", reply.blockers.map(changeLabel));
    if (reply.overwrites.length) this.paths("Would replace staged versions", "overwrite", reply.overwrites.map(changeLabel));
    this.paths(staged ? "Selected for commit" : "Selected for staging", "included", reply.paths.map(changeLabel));
    this.paths("Would remain staged", "kept", reply.remaining_staged.map(changeLabel));
    if (staged) {
      this.paths("Excluded working changes", "excluded", reply.excluded.map(changeLabel));
      this.result.append(changeNode("h3", "", "Saved draft"),
        changeNode("pre", "preview-message", reply.message ?? "Return to Log and save a current Draft first."),
        changeNode("div", "", "Author · " + changeLabel(reply.author || "Unavailable")),
        changeNode("div", "", "Committer · " + changeLabel(reply.committer || "Unavailable")));
    }
    this.result.append(changeNode("h3", "", staged ? "HEAD → Selected staged versions" : "Index → Proposed index"),
      changeNode("pre", "preview-patch", reply.patch));
    if (staged) {
      this.result.append(changeNode("h3", "", "Excluded · Index → Working tree"),
        changeNode("pre", "preview-excluded-patch", reply.excluded_patch || "No tracked working patch. Untracked contents excluded."));
    }
    this.result.scrollTop = 0;
  }
}
