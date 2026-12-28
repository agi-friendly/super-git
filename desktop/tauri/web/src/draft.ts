// Drafts belong to the primary window's pinned checkout. No editable label,
// selected commit, path or branch in the webview can identify a save target.
type DraftRequest =
  | { kind: "open" }
  | { kind: "save"; token: string; message: string }
  | { kind: "restore" | "discard"; token: string };

interface DraftBasis {
  head: string | null;
  branch: string | null;
}

interface DraftReply {
  target: number;
  message: string;
  saved: boolean;
  basis: DraftBasis | null;
  current: DraftBasis | null;
  mode: "editable" | "review" | "unavailable";
  token: string;
}

type DraftConfirmation = "cancel" | "discard" | "restore";

function draftIssue(message: string) {
  if (message.includes("\0") || /[\uD800-\uDFFF]/u.test(message)) {
    return "Remove invalid characters before saving.";
  }
  if (message.length > 65536 || new TextEncoder().encode(message).length > 65536) {
    return "Shorten the message to 65,536 UTF-8 bytes or fewer.";
  }
  return "";
}

function draftLabel(text: string) {
  return text.replace(/[\p{Cc}\p{Bidi_Control}\u2028\u2029]/gu,
    ch => "\\u" + ch.charCodeAt(0).toString(16).padStart(4, "0"));
}

function draftBasis(label: string, basis: DraftBasis) {
  return label + " · " + (basis.branch === null ? "Detached HEAD" : draftLabel(basis.branch)) +
    " · " + (basis.head ?? "No commit yet");
}

class DraftEditor {
  private readonly target = managerNode("strong", "draft-target");
  private readonly path = managerNode("div", "draft-path");
  private readonly basis = managerNode("div", "draft-head");
  private readonly current = managerNode("div", "draft-head");
  private readonly status = managerNode("div", "draft-status");
  private readonly actions = managerNode("div", "draft-actions");
  private readonly question = managerNode("div", "draft-actions");
  private readonly cancel = managerButton("Close", () => this.leave(), "", "draft-close");
  private readonly discard = managerButton("Discard Draft…", () => this.ask("discard"), "", "draft-discard");
  private readonly restore = managerButton("Review HEAD…", () => this.ask("restore"), "", "draft-restore");
  private readonly save = managerButton("Save Draft", () => this.submit("save"), "", "draft-save");
  private readonly retry = managerButton("Retry Open", () => this.submit("open"), "", "draft-retry");
  private readonly back = managerButton("Cancel", () => this.resume(), "", "draft-back");
  private readonly confirm = managerButton("", () => this.accept(), "", "draft-confirm");
  private readonly showPins = managerButton("Show pins", () => this.togglePins(), "", "draft-show-pins");
  private readonly references = managerNode("div");
  private pinRead?: AbortController;
  private message = managerNode("textarea");
  private view?: DraftReply;
  private pin?: number;
  private confirmation?: DraftConfirmation;
  private pending?: DraftRequest["kind"];
  private failed?: DraftRequest["kind"];
  private composing = false;
  private generation = 0;
  private job = Promise.resolve();

  constructor(
    private readonly dialog: HTMLDialogElement,
    private readonly workspace: () => WorkspaceSnapshot | null,
    private readonly request: (intent: DraftRequest) => Promise<DraftReply>,
    private readonly pins?: DraftPins,
  ) {
    const title = managerNode("h2", "", "Commit message draft");
    title.id = "draft-title";
    const note = managerNode("div", "draft-note",
      "Save Draft stores plain text in this profile only. Git and working files stay unchanged.");
    this.status.setAttribute("role", "status");
    this.status.id = "draft-status";
    if (pins) {
      this.references.id = "draft-references";
      this.references.hidden = true;
      this.references.setAttribute("role", "status");
      this.showPins.setAttribute("aria-controls", this.references.id);
      this.showPins.setAttribute("aria-expanded", "false");
      // Reading the references with a mouse must not take the text caret.
      this.showPins.onmousedown = event => event.preventDefault();
      this.actions.append(this.showPins);
      window.addEventListener("blur", () => this.clearPins());
    }
    this.actions.append(this.discard, this.cancel, this.restore, this.retry, this.save);
    this.question.append(this.back, this.confirm);
    dialog.setAttribute("aria-labelledby", title.id);
    dialog.append(title, this.target, this.path, this.basis, this.current, this.message,
      note, this.status, this.actions, this.question);
    if (pins) dialog.append(this.references);
    // Handle plain Escape ourselves. An IME's native cancel must never
    // dismiss the editor or confirm a destructive choice.
    dialog.oncancel = event => event.preventDefault();
    dialog.onkeydown = event => {
      event.stopPropagation();
      // Keep browser Find and Save Page from interrupting the editor.
      if ((event.ctrlKey || event.metaKey) && !event.altKey && ["KeyF", "KeyS"].includes(event.code)) {
        event.preventDefault();
        return;
      }
      if (event.defaultPrevented || event.isComposing || event.keyCode === 229 || this.composing) return;
      if (event.key === "Escape") {
        event.preventDefault();
        if (!event.repeat) this.leave();
      }
    };
  }

  get isOpen() { return this.dialog.open; }
  settled() { return this.job; }

  open() {
    const state = this.workspace();
    const entry = state?.entries.find(row => row.id === state.target);
    if (!state || !entry || this.isOpen || document.querySelector("dialog[open]:not([data-space])")) return;
    this.pin = entry.id;
    const target = ["Work Target", entry.alias, entry.name, "#" + entry.id].filter(Boolean).join(" · ");
    const position = !state.tabs.includes(entry.id) ? "Outside tabs" : state.viewing !== entry.id ? "Different from Viewing" : "";
    this.target.textContent = draftLabel(target) + (position ? " · " + position : "");
    this.path.textContent = entry.path ? draftLabel(entry.path) : "Folder unavailable";
    this.editor();
    this.dialog.showModal();
    this.submit("open");
  }

  private editor() {
    // A fresh control also isolates native undo and marked text by checkout.
    const field = managerNode("textarea");
    field.id = "draft-message";
    field.readOnly = true;
    field.setAttribute("aria-label", "Commit message for the pinned work target");
    field.setAttribute("aria-describedby", this.status.id);
    field.setAttribute("autocorrect", "off");
    field.autocapitalize = "off";
    field.autocomplete = "off";
    field.spellcheck = false;
    field.placeholder = "Write a local draft…";
    const ime = new SearchImeGuard();
    field.onkeydown = event => {
      const pending = ime.pending;
      const disposition = ime.keyDown(event, this.composing);
      if (disposition === "native") this.clearPins();
      // Enter otherwise remains a normal multiline editor key.
      if (disposition === "consume" && (pending || event.key === "Escape")) event.preventDefault();
    };
    field.onkeyup = event => ime.keyUp(event, this.composing);
    field.addEventListener("compositionstart", () => {
      this.clearPins();
      this.composing = true;
      ime.start();
      this.paint();
    });
    field.addEventListener("compositionend", () => { this.composing = false; this.paint(); });
    field.onblur = () => { this.composing = false; ime.reset(); this.paint(); };
    field.oninput = () => { this.clearPins(); ime.input(); this.paint(); };
    this.message.replaceWith(field);
    this.message = field;
  }

  private clearPins() {
    if (!this.pinRead) return;
    this.pinRead.abort();
    this.pinRead = undefined;
    this.references.hidden = true;
    this.references.replaceChildren();
    this.showPins.textContent = "Show pins";
    this.showPins.setAttribute("aria-expanded", "false");
  }

  private togglePins() {
    if (this.pinRead) return this.clearPins();
    const {pins, view} = this;
    if (!pins || !view || !this.isOpen || this.showPins.hidden || this.showPins.disabled ||
        this.workspace()?.target !== view.target || this.message.readOnly) return;
    const read = new AbortController();
    this.pinRead = read;
    this.references.hidden = false;
    this.references.textContent = "Checking saved references…";
    this.showPins.textContent = "Hide pins";
    this.showPins.setAttribute("aria-expanded", "true");
    const clear = () => { if (this.pinRead === read) this.clearPins(); };
    this.job = pins.references(view, read.signal, clear).then(({rows, remaining}) => {
      if (read.signal.aborted) return;
      const ms = remaining();
      if (!this.isOpen || view !== this.view || !(ms > 0)) return clear();
      this.references.replaceChildren(...rows);
      if (!rows.length) this.references.textContent = "No active references for this saved draft.";
      if (Number.isFinite(ms)) {
        const timeout = window.setTimeout(clear, ms);
        read.signal.addEventListener("abort", () => window.clearTimeout(timeout), {once: true});
      }
    }).catch(() => {
      if (!read.signal.aborted) this.references.textContent = "References unavailable. Check the saved draft and Work Target.";
    });
  }

  private get dirty() {
    return !!this.view && this.message.value !== this.view.message.replace(/\r\n?/g, "\n");
  }

  private submit(kind: DraftRequest["kind"]) {
    if (!this.isOpen || this.pending || this.composing) return;
    if (this.workspace()?.target !== this.pin) { this.paint(); return; }
    const { view } = this;
    let intent: DraftRequest;
    if (kind === "open") {
      if (view) return;
      intent = { kind };
    } else {
      if (!view || view.target !== this.pin) return;
      if (kind === "save") {
        if (this.save.disabled || this.save.hidden) return;
        intent = { kind, token: view.token, message: this.message.value };
      } else {
        if (this.confirmation !== kind || !view.saved || (kind === "restore" && view.mode !== "review")) return;
        intent = { kind, token: view.token };
      }
    }
    this.pending = kind;
    this.confirmation = this.failed = undefined;
    this.paint();
    this.job = this.exchange(intent, ++this.generation);
  }

  private async exchange(intent: DraftRequest, generation: number) {
    const { kind } = intent;
    try {
      const reply = await this.request(intent);
      if (!this.isOpen || this.generation !== generation) return;
      if (reply.target !== this.pin || this.workspace()?.target !== this.pin ||
          (intent.kind === "save" && (!reply.saved || reply.message !== intent.message)) ||
          (intent.kind === "discard" && reply.saved) ||
          (intent.kind === "restore" && (!reply.saved || reply.message !== this.view?.message))) {
        this.failed = kind;
        return;
      }
      this.view = reply;
      if (kind === "discard") this.editor();
      this.message.value = reply.message;
      this.basis.textContent = reply.basis && reply.mode !== "editable" ? draftBasis("Saved", reply.basis) : "";
      this.current.textContent = reply.current ? draftBasis("Current", reply.current) : "";
    } catch {
      // Keep the caller's exact edits and original token. A retry is the
      // same local profile request, never a Git or working-tree operation.
      if (this.generation === generation) this.failed = kind;
    } finally {
      if (this.isOpen && this.generation === generation) {
        this.pending = undefined;
        this.paint();
        if (this.view) this.message.focus({ preventScroll: true });
      }
    }
  }

  private paint() {
    const { view, confirmation, pending } = this;
    const moved = this.workspace()?.target !== this.pin;
    // HTML textareas normalize CR to LF. Never silently rewrite a draft
    // created through another client.
    const legacy = view?.message.includes("\r");
    this.message.readOnly = !!pending || !!confirmation || moved || !!legacy || view?.mode !== "editable";
    this.message.hidden = !view;
    this.showPins.hidden = this.message.readOnly || !!this.failed || !view?.saved || !view.message.trim();
    this.showPins.disabled = this.composing;
    if (this.showPins.hidden || this.composing) this.clearPins();
    this.actions.hidden = !!confirmation;
    this.question.hidden = !confirmation;
    this.cancel.disabled = !!pending && pending !== "open";
    this.cancel.textContent = this.dirty || pending === "open" ? "Cancel" : "Close";
    this.discard.hidden = !view?.saved || moved;
    this.restore.hidden = view?.mode !== "review" || moved;
    this.save.hidden = view?.mode !== "editable" || moved || !!legacy;
    this.retry.hidden = this.failed !== "open" || moved;
    this.discard.disabled = this.restore.disabled = !!pending || this.composing;
    const issue = draftIssue(this.message.value);
    this.save.disabled = this.message.readOnly || this.composing || !this.dirty || !!issue || !this.message.value;
    this.save.textContent = this.failed === "save" ? "Retry Save" : "Save Draft";
    this.dialog.setAttribute("aria-busy", String(!!pending));
    if (confirmation) return;
    let notice = "";
    if (moved) notice = "Work Target changed. Close and open the draft again.";
    else if (pending) notice = pending === "open" ? "Reading the pinned checkout…" : "Saving locally…";
    else if (this.failed === "open") notice = "Could not open the draft. Check the pinned checkout and retry.";
    else if (issue) notice = issue;
    else if (this.failed) notice = "Local update unconfirmed. Retry or copy your edits before reopening to check the target.";
    else if (view?.mode === "unavailable") notice = view.saved ?
      "Target unavailable. Saved text is read-only." : "Target unavailable. No saved message.";
    else if (view?.mode === "review") notice = "The branch or HEAD changed. Review both before keeping the message.";
    else if (legacy) notice = "Read-only to preserve the original line endings.";
    else if (this.dirty && !this.message.value) notice = "Use Discard Draft to remove the saved message.";
    this.status.classList.toggle("warning", !!notice && !pending);
    this.status.textContent = notice || (this.dirty ? "Unsaved edits · Save before closing this window." :
      view?.saved ? "Saved locally" : "No saved message");
  }

  private ask(kind: DraftConfirmation) {
    if (this.pending || this.composing || this.confirmation) return;
    this.confirmation = kind;
    this.back.textContent = kind === "cancel" ? "Keep Editing" : "Cancel";
    this.confirm.textContent = kind === "cancel" ? "Drop Edits" : kind === "discard" ? "Discard Draft" : "Keep Message";
    this.status.textContent = kind === "cancel" ? "Close without saving these edits?" :
      kind === "discard" ? "Remove this saved draft and any edits for this target?" :
        "Keep the saved message for the current branch and HEAD of this same checkout?";
    this.status.classList.add("warning");
    this.paint();
    this.back.focus();
  }

  private resume() {
    this.confirmation = undefined;
    this.paint();
    this.message.focus();
  }

  private accept() {
    if (this.confirmation === "cancel") this.close();
    else if (this.confirmation) this.submit(this.confirmation);
  }

  private leave() {
    if (this.composing || this.cancel.disabled) return;
    if (this.confirmation) this.resume();
    else if (this.dirty) this.ask("cancel");
    else this.close();
  }

  private close() {
    this.clearPins();
    ++this.generation;
    this.dialog.close();
    this.view = this.pin = this.confirmation = this.pending = this.failed = undefined;
    this.message.value = this.path.textContent = this.target.textContent = "";
    this.basis.textContent = this.current.textContent = this.status.textContent = "";
  }
}
