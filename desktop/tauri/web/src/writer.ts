// These intents can only ask the native owner to present its own review.
// Neither the target, saved message, paths nor consent come from this view.
type StageTrial = "A" | "B";
type WriterAction = "stage" | "commit";
type WriterSelection = { kind: "preview"; action: WriterAction; snapshot: string; rows: number[] };
type WriterRequest = WriterSelection | { kind: "request" | "verify"; token: string } | { kind: "cancel" | "state" };
interface WriterTarget {
  action: WriterAction;
  target: string;
  branch: string;
  head: string;
  paths: string[];
}
interface WriterPreview extends WriterTarget {
  kind: "preview";
  token: string;
  overwrites: string[];
  remaining_staged: string[];
  patch: string;
  excluded: string[];
  excluded_patch: string;
  author: string | null;
  committer: string | null;
  message: string | null;
}
interface WriterRecord extends WriterTarget {
  kind: "record";
  token: string | null;
  outcome: "verified" | "notApplied" | "unknown" | "recorded";
  commit: string | null;
  tree: string | null;
  index: string | null;
}
type WriterReply = WriterPreview | WriterRecord |
  { kind: "ready" | "cancelled" | "blocked" | "unknown"; reason?: string };
type WriterBridge = (request: WriterRequest) => Promise<WriterReply>;

function writerMatches(list: ChangeList, target: string, query: WriterSelection, reply: WriterPreview) {
  if (reply.target !== target || reply.action !== query.action || !reply.token) return false;
  const commit = query.action === "commit";
  if (commit && (!reply.author?.trim() || !reply.committer?.trim() ||
    (list.rows.some(file => file.index !== "?" && changeVersion(file, "unstaged")) && !reply.excluded_patch))) {
    return false;
  }
  // The host returns paths rather than echoing picker positions. Apply
  // the same exact full-set checks as the non-executable file review.
  const request: PreviewRequest = { snapshot: query.snapshot, rows: query.rows, version: commit ? "staged" : "working" };
  return previewMatches(list, request, { ...reply, ...request, blockers: [] });
}

function writerRecordMatches(source: WriterTarget, result: WriterRecord) {
  const names = new Set(result.paths);
  return source.target === result.target && source.action === result.action &&
    source.branch === result.branch && source.head === result.head &&
    names.size === result.paths.length && source.paths.length === names.size &&
    source.paths.every(path => names.has(path));
}

function writerRecordValid(result: WriterRecord) {
  const oid = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/;
  return (result.action === "stage" || result.action === "commit") && !!result.target && !!result.branch &&
    oid.test(result.head) && Array.isArray(result.paths) && result.paths.length > 0 && result.paths.length <= 128 &&
    new Set(result.paths).size === result.paths.length &&
    ["verified", "recorded", "notApplied", "unknown"].includes(result.outcome) &&
    (result.outcome !== "verified" || result.action !== "commit" || oid.test(result.commit ?? ""));
}

// A role label changes presentation only. The owner binds both profiles
// and rechecks the selected checkout before and after native confirmation.
function stageTrialTarget(pin?: WorkspaceEntry) {
  return !!pin?.main && pin.available && pin.name === "Atlas" && pin.branch === "main" &&
    !!pin.path?.endsWith("/Atlas");
}

function stageTrialFile(file: ChangedPath) {
  return !file.conflict && file.original === null && file.worktree === "M" &&
    ((file.path === "map.txt" && file.index === "M") || (file.path === "extra.txt" && file.index === " "));
}

function stageTrialPreview(list: ChangeList, request: WriterSelection, preview: WriterPreview) {
  if (request.action !== "stage" || preview.action !== "stage" || request.rows.length < 1 ||
      request.rows.length > 2 || typeof preview.patch !== "string" || !preview.patch.startsWith("diff --git ") ||
      !preview.patch.endsWith("\n") || preview.patch.includes("\0")) return false;
  const sections = preview.patch.split("\n").filter(line => line.startsWith("diff --git "));
  const expected = request.rows.map(row => {
    const file = list.rows[row];
    if (!file || !stageTrialFile(file)) return "";
    return "diff --git a/" + file.path + " b/" + file.path;
  });
  return sameReviewPaths(sections, expected);
}

function stageTrialRecord(pin: WorkspaceEntry | undefined, result: WriterRecord) {
  return stageTrialTarget(pin) && result.target === pin?.path && result.action === "stage" &&
    result.branch === pin?.branch && result.commit === null && result.tree === null &&
    result.paths.every(path => path === "map.txt" || path === "extra.txt") &&
    ((result.outcome === "verified" || result.outcome === "recorded") ?
      typeof result.index === "string" && /^[0-9a-f]{64}$/.test(result.index) : result.index === null);
}

class WriterDialog {
  readonly button = changeButton("Stage / Commit…", () => this.open());
  private readonly dialog = changeNode("dialog");
  private readonly target = changeNode("div", "preview-target");
  private readonly stage = changeButton("Working", () => this.switchTo("stage"));
  private readonly commit = changeButton("Staged", () => this.switchTo("commit"));
  private readonly files = changeNode("div", "preview-files");
  private readonly preview = changeButton("", () => this.review());
  private readonly request = changeButton("Request System Confirmation…", () => this.prompt());
  private readonly cancel = changeButton("Cancel Preview", () => this.cancelPreview());
  private readonly close = changeButton("Close", () => this.leave());
  private readonly state = changeButton("Check Record", () => this.checkRecord());
  private readonly verify = changeButton("Verify Result", () => this.verifyResult());
  private readonly record = changeNode("div");
  private readonly details = changeNode("div");
  private readonly result = changeNode("div", "preview-result");
  private readonly status = changeNode("div", "preview-status");
  private readonly picks = { stage: new Set<number>(), commit: new Set<number>() };
  private readonly jobs = new Set<Promise<void>>();
  private readonly boxes = new Map<number, HTMLInputElement>();
  private action: WriterAction = "stage";
  private list?: ChangeList;
  private pin?: WorkspaceEntry;
  private plan?: WriterPreview;
  private receipt?: WriterRecord;
  private pending?: WriterRequest["kind"];
  private generation = 0;
  private blocked = true;
  private comparingFile = false;

  constructor(
    private readonly send: WriterBridge,
    private readonly currentPin: () => WorkspaceEntry | undefined,
    private readonly currentList: () => ChangeList | undefined,
    private readonly reload: () => Promise<void>,
    private readonly trial?: StageTrial,
  ) {
    this.button.id = "show-writer";
    if (trial) this.button.textContent = "Stage selected files…";
    this.button.setAttribute("aria-haspopup", "dialog");
    this.dialog.id = "writer-dialog";
    this.dialog.setAttribute("aria-labelledby", "writer-title");
    const title = changeNode("h2", "", trial ? "Stage Practice " + trial + " · Stage selected files" :
      "Stage or commit whole files");
    title.id = "writer-title";
    const heading = changeNode("div", "preview-heading");
    this.close.id = "writer-close";
    heading.append(title, this.close);
    const versions = changeNode("div", "preview-versions");
    this.stage.id = "writer-stage";
    this.commit.id = "writer-commit";
    versions.append(this.stage, this.commit);
    this.preview.id = "writer-preview";
    this.cancel.id = "writer-cancel";
    this.request.id = "writer-request";
    const sidebar = changeNode("div", "preview-sidebar");
    if (!trial) sidebar.append(versions);
    sidebar.append(this.files, this.preview, this.cancel, this.request);
    this.details.id = "writer-details";
    this.record.id = "writer-record";
    this.result.tabIndex = 0;
    this.result.setAttribute("role", "region");
    this.result.setAttribute("aria-label", "Review and receipt");
    this.result.append(this.details, this.record);
    const body = changeNode("div", "preview-body");
    body.append(sidebar, this.result);
    const footer = changeNode("div", "writer-footer");
    this.status.id = "writer-status";
    this.status.setAttribute("role", "status");
    this.state.id = "writer-state";
    this.verify.id = "writer-verify";
    footer.append(this.status, this.state, this.verify);
    this.dialog.append(heading, this.target, changeNode("div", "preview-note", trial ?
      "Generated Atlas only · Select whole working files, regardless of filters. Profiles A and B share the same index. " +
      "Only a separate macOS confirmation can stage files." :
      "Experimental · All files, regardless of filters. Each action requires separate confirmation in macOS."), body, footer);
    this.dialog.oncancel = event => event.preventDefault();
    const ime = new SearchImeGuard();
    this.dialog.onkeydown = event => {
      event.stopPropagation();
      if ((event.ctrlKey || event.metaKey) && ["KeyF", "KeyS"].includes(event.code)) {
        event.preventDefault();
        return;
      }
      const disposition = ime.keyDown(event, false);
      if (disposition !== "normal" || event.key === "Escape" ||
          (event.key === "Enter" && event.target === this.request)) event.preventDefault();
      if (disposition === "normal" && event.key === "Escape") this.leave();
    };
    this.dialog.onkeyup = event => ime.keyUp(event, false);
    this.dialog.onclose = () => ime.reset();
    document.body.append(this.dialog);
  }

  comparing(busy: boolean) {
    this.comparingFile = busy;
    const unavailable = this.trial && !stageTrialTarget(this.currentPin());
    this.button.disabled = busy || !!this.jobs.size || !!unavailable;
    if (this.trial) this.button.title = unavailable ? "Pin the generated Atlas checkout to review staging." :
      "Stage Practice " + this.trial + " · Preview working changes in Atlas";
    // A new observation revokes even an identical-looking list. Preserve
    // only the receipt being shown while we reload after a terminal reply.
    if (busy && this.pending !== "request" && this.pending !== "verify") this.dismiss();
  }

  async settled() {
    while (this.jobs.size) await Promise.all(this.jobs);
  }

  private open() {
    if (this.button.disabled || this.dialog.open || document.querySelector("dialog[open]")) return;
    const pin = this.currentPin();
    if (!pin || (this.trial && !stageTrialTarget(pin))) return;
    this.pin = pin;
    this.list = this.currentList();
    this.blocked = true;
    this.action = this.trial || this.list?.rows.some(file => changeVersion(file, "unstaged")) ? "stage" : "commit";
    this.drawFiles();
    this.dialog.showModal();
    this.close.focus();
    this.checkRecord();
  }

  private leave() {
    if (!this.close.disabled) this.dismiss();
  }

  dismiss() {
    if (!this.dialog.open) return;
    const release = this.plan || this.pending === "preview" || this.pending === "request";
    ++this.generation;
    this.dialog.close();
    this.pending = this.pin = this.list = this.plan = this.receipt = undefined;
    this.picks.stage.clear();
    this.picks.commit.clear();
    this.boxes.clear();
    this.files.replaceChildren();
    this.record.replaceChildren();
    this.details.replaceChildren();
    this.status.textContent = this.target.textContent = "";
    if (release) this.track(this.send({ kind: "cancel" }).then(() => {}, () => {}));
  }

  private current() {
    if (!this.dialog.open) return false;
    if (this.pin && this.pin === this.currentPin() && this.list === this.currentList() &&
        (!this.trial || stageTrialTarget(this.pin))) return true;
    this.dismiss();
    return false;
  }

  private switchTo(action: WriterAction) {
    if (this.trial || this.pending || this.plan || this.blocked || !this.current() || action === this.action) return;
    this.action = action;
    this.drawFiles();
    this.paint();
  }

  private drawFiles() {
    const list = this.list;
    const stage = this.action === "stage";
    const pin = this.pin;
    if (!pin) return;
    this.target.textContent = (this.trial ? "Stage Practice " + this.trial + " · " : "") +
      ["Work Target #" + pin.id, changeLabel(pin.name),
      changeLabel(list ? list.branch ?? "Detached HEAD" : "Branch unavailable"), list?.head ?? "HEAD unavailable"].join(" · ") +
      "\n" + changeLabel(pin.path ?? "Path unavailable");
    this.boxes.clear();
    this.files.replaceChildren();
    this.stage.setAttribute("aria-pressed", String(stage));
    this.commit.setAttribute("aria-pressed", String(!stage));
    this.preview.textContent = stage ? "Preview Staging" : "Preview Commit";
    list?.rows.forEach((file, row) => {
      if (!changeVersion(file, stage ? "unstaged" : "staged") || (this.trial && !stageTrialFile(file))) return;
      const label = changeNode("label");
      const name = changeTitle(file);
      const mixed = changeVersion(file, "staged") && changeVersion(file, "unstaged");
      const note = mixed ? stage ? "Replaces staged" : "Working edits excluded" :
        file.index === "?" ? "Untracked" : (stage ? file.worktree : file.index) === "D" ? "Deletion" : "";
      const box = changeNode("input");
      this.boxes.set(row, box);
      box.type = "checkbox";
      box.dataset.row = String(row);
      box.setAttribute("aria-label", note ? name + " · " + note : name);
      box.onchange = () => {
        if (box.disabled || this.boxes.get(row) !== box || !this.current()) return;
        const picks = this.picks[this.action];
        if (box.checked) picks.add(row);
        else picks.delete(row);
        this.paint();
      };
      label.append(box, changeNode("span", "", name));
      if (note) label.append(changeNode("small", "", note));
      this.files.append(label);
    });
  }

  private paint(message = "", warning = false) {
    const count = this.picks[this.action].size;
    const list = this.list;
    const ambiguous = list && (list.rows.some(file => file.conflict || file.original !== null) ||
      new Set(list.rows.map(file => file.path)).size !== list.rows.length);
    const reason = !this.pin?.path || !list ? "Refresh Changes before reviewing files." :
      this.trial && (this.action !== "stage" || !stageTrialTarget(this.pin) || list.name !== this.pin.name ||
        list.branch !== this.pin.branch || !fullReviewId(list.head) || !/^[a-f0-9]{64}$/.test(list.snapshot)) ?
        "Refresh Atlas before choosing working files." :
      !list.branch || !list.head ? "Select a local branch with a commit." :
      ambiguous ? "Resolve conflicts, renames and duplicate paths first." :
      !this.boxes.size ? (this.trial ? "No eligible working modifications in extra.txt or map.txt." :
        "No files in this version.") : count > 128 ? "Choose up to 128 files." : "";
    const locked = this.blocked || !!this.plan || !!this.pending;
    this.stage.disabled = this.commit.disabled = locked || !!this.trial;
    for (const [row, box] of this.boxes) {
      box.disabled = locked || !!ambiguous || !list?.head || !list.branch || !this.pin?.path || (!!this.trial && !!reason);
      box.checked = this.picks[this.action].has(row);
    }
    this.preview.disabled = locked || !!reason || count < 1;
    this.cancel.hidden = !this.plan && this.pending !== "preview";
    this.request.hidden = !this.plan;
    this.request.disabled = !this.plan || !!this.pending || this.blocked;
    this.close.disabled = this.pending === "request" || this.pending === "verify";
    this.state.disabled = !!this.pending || !!this.plan;
    this.verify.hidden = !this.receipt?.token || this.receipt.target !== this.pin?.path;
    this.verify.disabled = this.state.disabled || this.verify.hidden;
    this.record.hidden = !!this.plan || this.pending === "request";
    this.result.setAttribute("aria-busy", String(!!this.pending));
    const hint = this.trial ? "Review working versions. Preview does not stage anything." :
      this.action === "stage" ? "Stage selected working versions. The draft stays unchanged." :
      "Commit selected staged versions with the saved Draft. Save it from Log first.";
    this.status.textContent = message || reason || (count + " selected · " + hint);
    this.status.classList.toggle("warning", warning || (!message && !!reason));
  }

  private checkRecord() {
    if (this.pending || this.plan || !this.current()) return;
    this.blocked = true;
    this.launch({ kind: "state" }, "Checking the latest profile record…");
  }

  private verifyResult() {
    const receipt = this.receipt;
    if (this.pending || this.plan || !receipt?.token || this.verify.disabled || !this.current()) return;
    this.launch({ kind: "verify", token: receipt.token }, "Verifying evidence. No action is repeated.", receipt);
  }

  private review() {
    const list = this.list;
    if (!list || this.preview.disabled || this.pending || this.plan || !this.current()) return;
    const rows = [...this.picks[this.action]].sort((a, b) => a - b);
    if (this.trial && (this.action !== "stage" || !rows.length ||
        rows.some(row => !this.boxes.has(row) || !stageTrialFile(list.rows[row])))) return;
    this.launch({ kind: "preview", action: this.action, snapshot: list.snapshot, rows },
      "Checking the pinned checkout and selected versions…");
  }

  private cancelPreview() {
    if (this.cancel.hidden || !this.current()) return;
    this.plan = undefined;
    this.details.replaceChildren();
    this.launch({ kind: "cancel" }, "Releasing the preview…");
  }

  private prompt() {
    if (!this.plan || this.request.disabled || this.pending || !this.current()) return;
    const preview = this.plan;
    this.plan = undefined;
    this.launch({ kind: "request", token: preview.token },
      "Waiting for macOS confirmation. Check the target before continuing.", preview);
  }

  private track(job: Promise<void>) {
    this.jobs.add(job);
    this.button.disabled = true;
    void job.finally(() => {
      this.jobs.delete(job);
      this.comparing(this.comparingFile);
    });
  }

  private launch(query: WriterRequest, message: string, original?: WriterTarget) {
    // The native owner retires the previous verification ticket on every
    // exchange, including a preview that is later cancelled.
    if (this.receipt?.token) this.receipt = { ...this.receipt, token: null };
    this.pending = query.kind;
    this.paint(message);
    this.track(this.exchange(query, ++this.generation, original));
  }

  private async exchange(query: WriterRequest, generation: number, original?: WriterTarget) {
    const live = () => generation === this.generation && this.current();
    let reload = query.kind === "request" || query.kind === "verify";
    let keepChoices = query.kind === "verify";
    try {
      const reply = await this.send(query);
      if (!live()) return;
      if (query.kind === "request" || query.kind === "cancel") this.details.replaceChildren();
      this.pending = undefined;
      if (reply.kind === "preview") {
        if (query.kind !== "preview" || !this.list || !this.pin?.path ||
            (this.trial && !stageTrialPreview(this.list, query, reply)) ||
            !writerMatches(this.list, this.pin.path, query, reply)) {
          // The owner may still hold a valid ticket for a reply that cannot
          // be displayed faithfully. Revoke it without sending it back.
          this.pending = "cancel";
          this.paint("Releasing the mismatched preview…");
          await this.send({ kind: "cancel" });
          throw Error();
        }
        this.plan = reply;
        this.display(reply);
        this.paint(reply.overwrites.length ?
          "Replacing staged files requires a second macOS confirmation. Review every replacement first." :
          "Read the full preview before requesting system confirmation.", !!reply.overwrites.length);
        return;
      }
      if (reply.kind === "cancelled" && (query.kind === "request" || query.kind === "cancel")) {
        reload = false;
        if (this.trial) this.picks.stage.clear();
        this.paint("Preview cancelled. Review again to request confirmation.");
        return;
      }
      if (reply.kind === "ready" && query.kind === "state") {
        this.clearRecord();
        this.blocked = false;
        this.paint();
        return;
      }
      if (reply.kind === "record" && (query.kind === "state" || reload)) {
        if (!writerRecordValid(reply) || (this.trial && !stageTrialRecord(this.pin, reply)) ||
            (reload && (!original || !writerRecordMatches(original, reply)))) throw Error();
        this.receipt = reply;
        this.blocked = reply.outcome === "unknown";
        this.showRecord(reply);
        if (this.blocked) {
          this.paint("Result unresolved. Verify the recorded operation before a new review.", true);
        } else if (reply.outcome === "recorded") this.paint();
        else this.paint(reply.outcome === "verified" ? "Verified result. Review the recorded target." :
          "Confirmed not applied. Start a fresh review for any new operation.");
        return;
      }
      if (reply.kind !== "blocked" && reply.kind !== "unknown") throw Error();
      if (reply.kind === "blocked") keepChoices = true;
      this.clearRecord();
      this.blocked = reply.kind === "unknown" || query.kind !== "preview";
      this.paint(reply.reason || "Could not verify this operation. Check the record and refresh Changes.", true);
    } catch {
      if (!live()) return;
      this.pending = undefined;
      this.blocked = true;
      this.plan = undefined;
      this.clearRecord();
      this.details.replaceChildren();
      this.paint(reload ? "Result unknown. Check the record before doing anything else. Do not repeat this action." :
        "Could not verify this review. Check the record and refresh Changes.", true);
    } finally {
      if (reload && live()) {
        this.pending = query.kind;
        const message = this.status.textContent;
        this.paint(message, this.blocked);
        const before = this.list;
        await this.reload();
        if (generation === this.generation && this.pin === this.currentPin()) {
          this.pending = undefined;
          this.list = this.currentList();
          // Keep choices after a refusal or evidence check only while the
          // row numbers are still bound to the same pinned observation.
          if (!keepChoices || this.list?.snapshot !== before?.snapshot) {
            this.picks.stage.clear();
            this.picks.commit.clear();
          }
          this.drawFiles();
          if (this.list) this.paint(message, this.blocked);
          else this.paint(message + " Working status unavailable. Close and refresh Changes.", true);
        }
      }
    }
  }

  private clearRecord() {
    this.receipt = undefined;
    this.record.replaceChildren();
  }

  private paths(title: string, style: string, paths: string[]) {
    const group = changeNode("div", "preview-" + style);
    group.append(changeNode("h3", "", title + " · " + paths.length));
    for (const path of paths) group.append(changeNode("div", "", changeLabel(path)));
    this.details.append(group);
  }

  private display(plan: WriterPreview) {
    this.details.replaceChildren();
    if (plan.overwrites.length) this.paths("Replaces staged versions", "overwrite", plan.overwrites);
    this.paths(plan.action === "stage" ? "Stage working files" : "Commit staged versions", "included", plan.paths);
    this.paths("Other staged files kept", "kept", plan.remaining_staged);
    if (this.trial && this.list) {
      const excluded = this.list.rows.filter(file => changeVersion(file, "unstaged") && !plan.paths.includes(file.path));
      this.paths("Other working paths · Names only", "excluded", excluded.map(file => file.path));
    }
    if (plan.action === "commit") {
      this.paths("Excluded working changes", "excluded", plan.excluded);
      this.details.append(changeNode("h3", "", "Saved Draft"), changeNode("pre", "preview-message", plan.message!),
        changeNode("div", "", "Author · " + changeLabel(plan.author!)),
        changeNode("div", "", "Committer · " + changeLabel(plan.committer!)));
    }
    this.details.append(changeNode("h3", "", plan.action === "stage" ? "Index → Proposed index" : "HEAD → Selected versions"),
      changeNode("pre", "preview-patch", plan.patch));
    if (plan.action === "commit") {
      this.details.append(changeNode("h3", "", "Excluded · Index → Working tree"),
        changeNode("pre", "preview-excluded-patch", plan.excluded_patch || "No tracked working patch. Untracked contents excluded."));
    }
    this.result.scrollTop = 0;
  }

  private showRecord(record: WriterRecord) {
    this.record.replaceChildren();
    const same = record.target === this.pin?.path;
    const label = this.trial ? "Stage Practice " + this.trial + " · Latest profile record" :
      same ? "Latest profile record" : "Latest profile record · Different from Work Target";
    const outcome = { recorded: "Recorded earlier · current state not checked", unknown: "Unknown",
      verified: "Verified", notApplied: "Not applied" }[record.outcome];
    this.record.append(changeNode("h3", "", label),
      changeNode("div", "", (record.action === "stage" ? "Stage" : "Commit") + " · " + outcome),
      changeNode("div", "", changeLabel(record.target)),
      changeNode("div", "", changeLabel(record.branch) + " · Original HEAD " + record.head));
    for (const path of record.paths) this.record.append(changeNode("div", "", changeLabel(path)));
    if (record.commit) this.record.append(changeNode("div", "", "Commit · " + record.commit));
    if (record.tree) this.record.append(changeNode("div", "", "Tree · " + record.tree));
    if (record.index) this.record.append(changeNode("div", "", "Index · " + record.index));
    if (this.blocked) this.record.append(changeNode("div", "preview-blocked", same ?
      "Choose Check Record if needed, then Verify Result to compare evidence without repeating the operation." :
      "Pin the recorded checkout to verify its result. No operation will run again."));
    this.result.scrollTop = 0;
  }
}
