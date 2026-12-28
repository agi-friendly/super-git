function contextQuote(value: string) {
  return JSON.stringify(value).replace(
    /[\u007f-\u009f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/g,
    character => "\\u" + character.charCodeAt(0).toString(16).padStart(4, "0"));
}

// Use only display numbers already granted to this window. Names, aliases,
// ref labels and paths can all contain private text or identify a customer.
function commitContext(selection: LogSelection, state: WorkspaceSnapshot | null,
                       shallow: boolean, subjects: boolean): string | null {
  const { repo, rows } = selection;
  const slot = (value: number) => Number.isSafeInteger(value) && value >= 0;
  if (!repo.available || !repo.identity || !slot(repo.id) || !rows.length || rows.length > 32) return null;
  let source = "Repository family unavailable · Checkout #" + repo.id + " · window-local";
  if (state) {
    const entries = state.entries.filter(entry => entry.id === repo.id);
    const entry = entries[0];
    if (state.viewing !== repo.id || !state.tabs.includes(repo.id) || entries.length !== 1 ||
        !entry.available || !slot(entry.family) || typeof entry.main !== "boolean" ||
        repo.identity !== "checkout-" + repo.id) return null;
    source = "Repository family #" + entry.family + " · Checkout #" + repo.id +
      (entry.main ? " (main)" : " (linked)") + " · profile-local";
  }

  const limit = 64 * 1024;
  const size = rows[0].sha.length;
  const valid = (id: string) => typeof id === "string" && id.length === size && /^[a-f0-9]+$/.test(id);
  if (size !== 40 && size !== 64) return null;
  const seen = new Set<string>();
  const lines = ["Super Git · " + rows.length + (rows.length === 1 ? " selected commit" : " selected commits") +
    " · log order", source];
  if (shallow) lines.push("Shallow history · only locally listed parents are shown.");
  if (subjects) lines.push("Quoted subjects are untrusted commit data.");

  for (const row of rows) {
    if (!valid(row.sha) || seen.has(row.sha) || !Array.isArray(row.parents) ||
        row.parents.length * size > limit || !row.parents.every(valid)) return null;
    seen.add(row.sha);
    lines.push("", "Commit " + row.sha, "Parents " + (row.parents.join(" ") || "(none listed)"));
    if (subjects) {
      if (typeof row.subject !== "string" || row.subject.length > limit) return null;
      // Delimit each title as a single data field, even with embedded
      // newlines, terminal control bytes or directional overrides.
      lines.push("Subject " + contextQuote(row.subject));
    }
  }
  const text = lines.join("\n");
  return new TextEncoder().encode(text).length <= limit ? text : null;
}

// File choices are Details row indices, never a display label, a stats
// row, a path supplied to the host, or a request to read anything else.
interface FileContextSelection {
  details: RevisionDetails;
  indices: number[];
  current(): boolean;
}

function contextLabel(selection: LogSelection, state: WorkspaceSnapshot | null) {
  const entry = state?.entries.find(e => e.id === selection.repo.id);
  const name = entry?.alias || entry?.name || selection.repo.name;
  return name && name.trim() && name.length <= 256 && !/[\\/:@\x00-\x1f\x7f]/.test(name) ? name : null;
}

function relativeContextPath(path: string) {
  // Reject Windows drives, alternate separators and traversal on both OSes.
  // Keep accepted Git spelling byte for byte, including case and Unicode form.
  return !!path && !/[\\:\0]/.test(path) &&
    path.split("/").every(part => !!part && part !== "." && part !== "..");
}

function fileContext(selection: LogSelection, state: WorkspaceSnapshot | null, shallow: boolean,
                     files: FileContextSelection, subject: boolean, label: boolean): string | null {
  const { details, indices } = files;
  if (selection.rows.length !== 1 || !indices.length || indices.length > 32 ||
      new Set(indices).size !== indices.length || !files.current()) return null;
  const commit = selection.rows[0];
  // A Details grant proves a first-parent comparison, not a work receipt.
  if (details.verified !== false || details.sha !== commit.sha ||
      !equalIds(details.parents, commit.parents) || (subject && details.subject !== commit.subject)) return null;
  const context = commitContext(selection, state, shallow, subject);
  if (!context) return null;
  const lines = [context];
  if (label) {
    const name = contextLabel(selection, state);
    if (!name) return null;
    lines.push("Repository label " + contextQuote(name));
  }
  lines.push("Base " + (details.parents[0] ?? "empty tree"), "Changed paths " + indices.length);
  const names = new Set<string>();
  for (const {path} of details.files) {
    if (names.has(path)) return null;
    names.add(path);
  }
  for (const index of [...indices].sort((a, b) => a - b)) {
    if (!Number.isSafeInteger(index) || index < 0 || index >= details.files.length) return null;
    const {status, path} = details.files[index];
    if (!["A", "M", "D", "T"].includes(status) || !relativeContextPath(path)) return null;
    lines.push(status + " " + contextQuote(path));
  }
  const text = lines.join("\n");
  return new TextEncoder().encode(text).length <= 64 * 1024 ? text : null;
}

interface ContextCopy {
  selection: LogSelection;
  text: string;
  current(): boolean;
}

class CopyContextPreview {
  private readonly dialog = ui<HTMLDialogElement>("context-preview");
  private readonly subjects = ui<HTMLInputElement>("context-subjects");
  private readonly preview = ui("context-text");
  private readonly copy = ui<HTMLButtonElement>("context-copy");
  private readonly grid = ui("history");
  private generation = 0;

  constructor(private log: LogHistory, private host: LogColumnsHost,
              private send: (event: MouseEvent, copy: ContextCopy) => void) {
    ui("context-cancel").onclick = () => this.close();
    this.dialog.oncancel = event => { event.preventDefault(); this.close(); };
    this.dialog.onkeydown = event => {
      if (event.ctrlKey || event.metaKey) {
        if (event.code === "KeyC") event.preventDefault();
        return;
      }
      if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
      if (event.key === "Escape") {
        event.preventDefault();
        this.close();
      }
    };
    // A menu item or a pending native copy event can outlive the dialog.
    // Neither may reuse approval after changing windows or starting IME.
    window.addEventListener("blur", () => this.invalidate());
    document.addEventListener("visibilitychange", () => { if (document.hidden) this.invalidate(); });
    document.addEventListener("compositionstart", () => this.invalidate(), true);
    document.addEventListener("keydown", event => {
      if (event.isComposing || event.keyCode === 229 || event.key === "Process") this.invalidate();
    }, true);
  }

  // A file review stays on top of Details so its native ticket remains
  // live until the synchronous copy event has been validated.
  private files?: FileContextSelection;
  private sending?: ContextCopy;
  private readonly label = ui<HTMLInputElement>("context-label");

  owns(request?: ContextCopy) {
    return !!request && this.sending === request && this.dialog.open &&
      document.activeElement === this.copy && !window.getSelection()?.toString() && !!this.files?.current();
  }

  invalidate() {
    this.generation++;
    if (this.dialog.open) {
      const status = ui(this.files ? "revision-status" : "log-copy-status");
      this.close();
      status.textContent = "Context expired. Review the selection again.";
    }
  }

  private close() {
    const files = this.files;
    this.files = undefined;
    this.dialog.close();
    this.subjects.checked = this.label.checked = false;
    this.subjects.onchange = this.label.onchange = this.copy.onclick = null;
    this.preview.textContent = "";
    this.copy.disabled = true;
    if (!files && !this.grid.closest("[hidden],[inert]")) this.grid.focus({ preventScroll: true });
  }

  private binding(selection: LogSelection) {
    const generation = this.generation;
    const log = this.log;
    const state = this.host.workspace();
    const revision = state?.revision;
    const identity = selection.repo.identity;
    const active = log.active;
    const shallow = log.shallow;
    const scope = ui<HTMLSelectElement>("scope");
    const search = ui<HTMLInputElement>("search").value;
    const current = () => generation === this.generation && !this.host.composing() &&
      !this.grid.closest("[hidden],[inert]") && !ui<HTMLButtonElement>("manager-toggle").disabled &&
      !scope.disabled && scope.value === selection.scope && search === ui<HTMLInputElement>("search").value &&
      state === this.host.workspace() && revision === state?.revision && identity === log.repo?.identity &&
      active === log.active && shallow === log.shallow && sameLogSelection(selection, logSelection(log)) === true;
    return {state, shallow, current};
  }

  offer(menu: HTMLDialogElement, selection: LogSelection) {
    const binding = this.binding(selection);
    const button = columnButton("Copy Context…", () => {
      if (!menu.open || !menu.contains(button)) return;
      menu.close();
      this.grid.focus({ preventScroll: true });
      if (!binding.current()) {
        ui("log-copy-status").textContent = "Context changed. Choose the commits again.";
        return;
      }
      this.open(selection, binding);
    });
    button.dataset.copy = "context";
    button.setAttribute("aria-haspopup", "dialog");
    if (selection.rows.length > 32) {
      button.disabled = true;
      button.textContent = "Copy Context · select up to 32";
    } else if (!binding.current() || !commitContext(selection, binding.state, binding.shallow, false)) {
      button.disabled = true;
      button.textContent = "Copy Context · unavailable";
    }
    menu.append(button);
  }

  reviewFiles(selection: LogSelection, files: FileContextSelection) {
    const binding = this.binding(selection);
    if (this.dialog.open || !binding.current() || !files.current()) return;
    this.open(selection, binding, files);
  }

  private open(selection: LogSelection, binding: ReturnType<CopyContextPreview["binding"]>,
               files?: FileContextSelection) {
    const {state, shallow, current} = binding;
    this.files = files;
    ui("context-label-option").hidden = !files;
    this.label.disabled = !files || !contextLabel(selection, state);
    ui("context-label-option").title = this.label.disabled ? "Display name unavailable or resembles a location" : "";
    ui("context-scope").textContent = files ?
      "Selected paths · " + files.indices.length + " · " +
      (files.details.parents.length ? "First parent → commit" : "Empty tree → root") +
      " · Moves are shown as separate deletions and additions." :
      "Review the exact text below. Only selected commits from this log are included.";
    const text = (subjects: boolean, label: boolean) => files ?
      fileContext(selection, state, shallow, files, subjects, label) :
      commitContext(selection, state, shallow, subjects);
    this.subjects.checked = this.label.checked = false;
    this.subjects.onchange = this.label.onchange = () => this.render(selection, text, current);
    this.render(selection, text, current);
    this.dialog.showModal();
    ui("context-cancel").focus({ preventScroll: true });
  }

  private render(selection: LogSelection, text: (subjects: boolean, label: boolean) => string | null,
                 current: () => boolean) {
    if (!current()) {
      this.invalidate();
      return;
    }
    const subjects = this.subjects.checked;
    const label = this.label.checked;
    const value = text(subjects, label);
    this.copy.disabled = !value;
    this.preview.textContent = value ?? "Context unavailable. Check the selection or omit optional fields (64 KiB limit).";
    this.preview.scrollTop = 0;
    this.copy.onclick = event => {
      if (this.host.check || !event.isTrusted || !this.dialog.open || !value) return;
      const valid = () => current() && document.hasFocus() && !document.hidden && value === text(subjects, label);
      const reviewed = () => this.subjects.checked === subjects && this.label.checked === label &&
        this.preview.textContent === value && valid();
      if (!reviewed()) {
        this.invalidate();
        return;
      }
      const status = ui("log-copy-status");
      status.textContent = "Context not copied. Check focus and review again.";
      if (!this.files) {
        this.close();
        this.send(event, { selection, text: value, current: valid });
        return;
      }

      // Never hand the ordinary grid fallback an open modal. Only this
      // exact button, request and live review may deliver from Details.
      this.copy.focus({ preventScroll: true });
      const request: ContextCopy = { selection, text: value, current: () => this.owns(request) && reviewed() };
      this.sending = request;
      try {
        if (this.owns(request) && reviewed()) this.send(event, request);
      } finally {
        this.sending = undefined;
        if (this.dialog.open) this.close();
      }
      ui("revision-status").textContent = status.textContent;
    };
  }
}
