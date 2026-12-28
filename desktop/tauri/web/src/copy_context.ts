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
      const quoted = JSON.stringify(row.subject).replace(
        /[\u007f-\u009f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/g,
        character => "\\u" + character.charCodeAt(0).toString(16).padStart(4, "0"));
      lines.push("Subject " + quoted);
    }
  }
  const text = lines.join("\n");
  return new TextEncoder().encode(text).length <= limit ? text : null;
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

  invalidate() {
    this.generation++;
    if (this.dialog.open) {
      this.close();
      ui("log-copy-status").textContent = "Context expired. Review the selection again.";
    }
  }

  private close() {
    this.dialog.close();
    this.subjects.checked = false;
    this.subjects.onchange = this.copy.onclick = null;
    this.preview.textContent = "";
    this.copy.disabled = true;
    if (!this.grid.closest("[hidden],[inert]")) this.grid.focus({ preventScroll: true });
  }

  offer(menu: HTMLDialogElement, selection: LogSelection) {
    const generation = this.generation;
    const log = this.log;
    const state = this.host.workspace();
    const revision = state?.revision;
    const identity = selection.repo.identity;
    const active = log.active;
    const shallow = log.shallow;
    const scope = ui<HTMLSelectElement>("scope");
    const search = ui<HTMLInputElement>("search").value;
    const text = (subjects: boolean) => commitContext(selection, state, shallow, subjects);
    const current = () => generation === this.generation && !this.host.composing() &&
      !this.grid.closest("[hidden],[inert]") && !ui<HTMLButtonElement>("manager-toggle").disabled &&
      !scope.disabled && scope.value === selection.scope && search === ui<HTMLInputElement>("search").value &&
      state === this.host.workspace() && revision === state?.revision && identity === log.repo?.identity &&
      active === log.active && shallow === log.shallow && sameLogSelection(selection, logSelection(log)) === true;

    const button = columnButton("Copy Context…", () => {
      if (!menu.open || !menu.contains(button)) return;
      menu.close();
      this.grid.focus({ preventScroll: true });
      if (!current()) {
        ui("log-copy-status").textContent = "Context changed. Choose the commits again.";
        return;
      }
      this.subjects.checked = false;
      this.subjects.onchange = () => this.render(selection, text, current);
      this.render(selection, text, current);
      this.dialog.showModal();
      ui("context-cancel").focus({ preventScroll: true });
    });
    button.dataset.copy = "context";
    button.setAttribute("aria-haspopup", "dialog");
    if (selection.rows.length > 32) {
      button.disabled = true;
      button.textContent = "Copy Context · select up to 32";
    } else if (!current() || !text(false)) {
      button.disabled = true;
      button.textContent = "Copy Context · unavailable";
    }
    menu.append(button);
  }

  private render(selection: LogSelection, text: (subjects: boolean) => string | null, current: () => boolean) {
    if (!current()) {
      this.invalidate();
      return;
    }
    const subjects = this.subjects.checked;
    const value = text(subjects);
    this.copy.disabled = !value;
    this.preview.textContent = value ?? "Context unavailable. Check the selection or omit subjects (64 KiB limit).";
    this.preview.scrollTop = 0;
    this.copy.onclick = event => {
      if (this.host.check || !event.isTrusted || !this.dialog.open || !value) return;
      // Close restores grid focus before the existing synchronous copy path.
      // Revalidate the exact reviewed string again inside the copy event.
      const valid = () => current() && document.hasFocus() && !document.hidden && value === text(subjects);
      if (!valid() || this.subjects.checked !== subjects || this.preview.textContent !== value) {
        this.invalidate();
        return;
      }
      ui("log-copy-status").textContent = "Context not copied. Check focus and review again.";
      this.close();
      this.send(event, { selection, text: value, current: valid });
    };
  }
}
