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

function previewMatches(list: ChangeList, request: PreviewRequest, reply: PreviewReply) {
  const staged = request.version === "staged";
  const selected = new Set(request.rows);
  const paths = request.rows.map(row => list.rows[row].path);
  const kept = list.rows.filter((file, row) => !selected.has(row) && changeVersion(file, "staged"));
  const replaced = !staged ? request.rows.filter(row => changeVersion(list.rows[row], "staged")) : [];
  const excluded = staged ? list.rows.filter(file => changeVersion(file, "unstaged")) : [];
  // Display order can differ from Git's byte order. Do not normalize path
  // spelling or accept an extra file from an unrelated staged change.
  function same(actual: string[], expected: string[]) {
    const set = new Set(actual);
    return set.size === actual.length && set.size === expected.length && expected.every(path => set.has(path));
  }
  return request.snapshot === list.snapshot && reply.snapshot === request.snapshot &&
    reply.version === request.version &&
    reply.head === list.head && reply.branch === list.branch &&
    reply.rows.length === request.rows.length && reply.rows.every((row, i) => row === request.rows[i]) &&
    same(reply.paths, paths) && same(reply.remaining_staged, kept.map(file => file.path)) &&
    same(reply.overwrites, replaced.map(row => list.rows[row].path)) &&
    same(reply.excluded, excluded.map(file => file.path)) &&
    !!reply.patch &&
    (staged ? !!reply.message?.trim() || reply.blockers.length > 0 :
      reply.message === null && !reply.excluded_patch && reply.author === null && reply.committer === null);
}

// Share only the picker. The normal workspace has no sample preview
// capability and cannot ask for a proposed index or commit eligibility.
type PreviewSource =
  | { mode: "sample"; read: (request: PreviewRequest, signal: AbortSignal) => Promise<PreviewReply> }
  | { mode: "workspace"; read: ChangesReader; currentPin: () => WorkspaceEntry | undefined };

function stagedMatches(list: ChangeList, request: StagedReview, reply: ChangesReply): reply is StagedReply {
  return reply.kind === "staged" && request.snapshot === list.snapshot && reply.snapshot === request.snapshot &&
    reply.head === list.head && reply.branch === list.branch &&
    Array.isArray(reply.rows) && reply.rows.length === request.rows.length &&
    reply.rows.every((row, i) => row === request.rows[i]) &&
    Array.isArray(reply.patches) && reply.patches.length === request.rows.length &&
    reply.patches.every(patch => typeof patch === "string" && patch.length > 0) &&
    (reply.message === null || typeof reply.message === "string");
}

class PreviewDialog {
  readonly button = changeButton("Review Files…", () => this.open());
  private readonly dialog = changeNode("dialog");
  private readonly target = changeNode("div", "preview-target");
  private readonly staged = changeButton("Staged", () => this.show("staged"));
  private readonly working = changeButton("Working", () => this.show("working"));
  private readonly listbox = changeNode("div", "preview-files");
  private readonly review = changeButton("", () => this.start());
  private readonly stop = changeButton("Cancel Read", () => this.clear("Read cancelled."));
  private readonly status = changeNode("div", "preview-status");
  private readonly result = changeNode("div", "preview-result");
  private readonly boxes = new Map<HTMLInputElement, number[]>();
  private readonly picks = { staged: new Set<number>(), working: new Set<number>() };
  private readonly jobs = new Set<Promise<void>>();
  private list?: ChangeList;
  private current?: AbortController;
  private version: PreviewVersion = "staged";

  constructor(private readonly source: PreviewSource) {
    const sample = source.mode === "sample";
    const prefix = sample ? "preview" : "staged-review";
    this.button.id = "show-" + prefix;
    if (!sample) this.button.textContent = "Review Staged…";
    this.button.disabled = true;
    this.button.setAttribute("aria-haspopup", "dialog");
    this.dialog.id = prefix + "-dialog";
    this.dialog.setAttribute("aria-labelledby", prefix + "-title");
    const heading = changeNode("div", "preview-heading");
    const title = changeNode("h2", "", sample ? "Whole-file review · Read only" : "Staged changes · Read only");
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
    sidebar.append(this.listbox, this.review, this.stop);
    this.result.tabIndex = 0;
    this.result.setAttribute("role", "region");
    this.result.setAttribute("aria-label", "Review details");
    const body = changeNode("div", "preview-body");
    body.append(sidebar, this.result);
    this.dialog.append(heading, this.target, changeNode("div", "preview-note", sample ?
      "All changes, independent of filters. Closing clears your picks. Nothing is staged or committed." :
      "Select up to 8 staged files, independent of filters. Closing clears your picks. No Git changes."),
      body, this.status);
    this.dialog.oncancel = event => { event.preventDefault(); this.close(); };
    document.body.append(this.dialog);
  }

  setList(list?: ChangeList) {
    this.close();
    this.list = list;
    this.comparing(false);
  }

  comparing(busy: boolean) {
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
      if (!pin) return;
      this.target.textContent = ["Work Target #" + pin.id, changeLabel(list.name),
        changeLabel(list.branch ?? "Detached HEAD"), list.head ?? "Unborn"].join(" · ") +
        "\n" + changeLabel(pin.path ?? "Path unavailable");
      this.show("staged");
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
    this.review.textContent = sample ? (staged ? "Preview Commit" : "Preview Staging") : "Read Staged Diffs";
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
    this.choice(this.listbox, "All " + version + " files", all);
    list.rows.forEach((file, row) => {
      if (!changeVersion(file, staged ? "staged" : "unstaged")) return;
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
      const note = mixed ? staged ? "Working edits excluded" : "Replaces staged" : file.original ? "Renamed" :
        file.index === "?" ? "Untracked" : (staged ? file.index : file.worktree) === "D" ? "Deletion" : "";
      const box = this.choice(parent, changeLabel(parts.join("/")), [row], changeTitle(file), note);
      box.dataset.row = String(row);
    });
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
    const hint = this.version === "staged" ?
      "Compare " + (this.list?.head ? "HEAD" : "the empty tree") + " with staged versions and review the saved draft." :
      "Compare the index with whole working files. The saved draft is unused.";
    this.notice(message || (picks.size > limit ? "Choose up to " + limit + " files per preview." :
      picks.size + " selected · " + hint), warning || picks.size > limit);
  }

  private notice(text: string, warning: boolean) {
    this.status.textContent = text;
    this.status.classList.toggle("warning", warning);
  }

  private start() {
    const list = this.list;
    if (!list || this.current || this.review.disabled || !this.dialog.open) return;
    if (this.source.mode === "workspace" && !this.source.currentPin()) return;
    const request = { snapshot: list.snapshot, version: this.version,
      rows: [...this.picks[this.version]].sort((a, b) => a - b) };
    const current = this.current = new AbortController();
    this.review.disabled = true;
    this.stop.hidden = false;
    this.result.replaceChildren();
    this.result.setAttribute("aria-busy", "true");
    this.notice("Verifying the pinned checkout and selected files…", false);
    const job = this.load(list, request, current);
    this.jobs.add(job);
    void job.finally(() => this.jobs.delete(job));
  }

  private async load(list: ChangeList, request: PreviewRequest, current: AbortController) {
    try {
      if (this.source.mode === "workspace") {
        const { snapshot, rows } = request;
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
          this.notice("Cannot verify staged changes. Close and refresh Changes, check Draft, or select fewer files.", true);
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
      }
    }
  }

  private paths(title: string, name: string, values: string[]) {
    const group = changeNode("div", "preview-" + name);
    group.append(changeNode("h3", "", title + " · " + values.length));
    for (const value of values) group.append(changeNode("div", "", value));
    this.result.append(group);
  }

  private displayStaged(list: ChangeList, reply: StagedReply) {
    const picked = new Set(reply.rows);
    const kept = list.rows.filter((file, row) => !picked.has(row) && changeVersion(file, "staged"));
    const working = list.rows.filter(file => file.index !== "?" && changeVersion(file, "unstaged"));
    const untracked = list.rows.filter(file => file.index === "?");
    this.paths("Selected staged files", "included", reply.rows.map(row => changeTitle(list.rows[row])));
    this.paths("Other staged files", "kept", kept.map(changeTitle));
    this.paths("Excluded working edits", "excluded", working.map(changeTitle));
    this.paths("Untracked files", "untracked", untracked.map(changeTitle));
    this.result.append(changeNode("h3", "", "Saved draft"),
      changeNode("pre", "preview-message", reply.message ?? "No saved draft."));
    const base = list.head ? "HEAD" : "Empty tree";
    reply.rows.forEach((row, index) => {
      this.result.append(changeNode("h3", "", base + " → Index · " + changeTitle(list.rows[row])),
        changeNode("pre", "preview-patch", reply.patches[index]));
    });
    this.result.scrollTop = 0;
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
