// Copy choices live for one rendering of the exact first-parent list.
// A filter, view or ticket change must never keep an invisible selection.
class FileContextChoices {
  private readonly bar = revisionNode("div", "", "file-context-actions");
  private readonly review = revisionButton("Copy Context…", () => this.open(), "file-context-review");
  private readonly clear = revisionButton("Clear", () => this.clearSelection(), "file-context-clear");
  private readonly picked = new Map<number, HTMLInputElement>();
  private version = 0;

  constructor(private readonly view: ChangedFilesContext,
              private readonly preview: (files: FileContextSelection) => void) {
    this.bar.append(this.review, this.clear);
    this.review.title = "Check up to 32 files. Changing filter or view clears the checks.";
    this.clear.title = "Clear checked files";
    this.view.list.before(this.bar);
    this.update();
  }

  close() {
    this.version++;
    this.picked.clear();
    this.bar.remove();
  }

  private clearSelection() {
    for (const box of this.picked.values()) box.checked = false;
    this.picked.clear();
    this.update();
  }

  private update() {
    this.version++;
    this.clear.disabled = !this.picked.size;
    this.review.disabled = !this.picked.size || this.picked.size > 32;
    this.review.textContent = this.picked.size > 32 ? "Choose up to 32 files" :
      "Copy Context (" + this.picked.size + ")…";
  }

  row(index: number, button: HTMLButtonElement) {
    const box = revisionNode("input");
    const file = this.view.details.files[index];
    box.type = "checkbox";
    box.dataset.contextIndex = String(index);
    box.disabled = !relativeContextPath(file.path);
    box.setAttribute("aria-label", "Include in context · " + button.title);
    box.title = box.disabled ? "Cannot copy this path unambiguously" : button.title;
    box.onchange = () => {
      if (box.checked) this.picked.set(index, box);
      else this.picked.delete(index);
      this.update();
    };
    const row = revisionNode("div");
    row.className = "file-context-row";
    row.append(box, button);
    row.oncontextmenu = event => {
      event.preventDefault();
      if (box.disabled || !this.bar.isConnected || !this.view.current()) return;
      // Right-click follows the Work log convention: a checked item keeps
      // the group. An unchecked one starts a new, single-file selection.
      if (!box.checked) {
        this.clearSelection();
        box.checked = true;
        this.picked.set(index, box);
        this.update();
      }
      this.open();
    };
    return row;
  }

  folderClosed() {
    for (const [index, box] of this.picked) {
      if (box.closest("details:not([open])")) {
        box.checked = false;
        this.picked.delete(index);
      }
    }
    this.update();
  }

  private open() {
    if (this.review.disabled) return;
    const version = this.version;
    const query = this.view.filter.value;
    const indices = [...this.picked.keys()];
    const current = () => this.version === version && this.bar.isConnected &&
      this.view.filter.value === query && this.view.current() &&
      indices.every(index => {
        const box = this.picked.get(index);
        return !!box?.checked && !box.disabled && this.view.list.contains(box) &&
          !box.closest("details:not([open]),[hidden],[inert]");
      });
    if (current()) this.preview({details: this.view.details, indices, current});
  }
}
