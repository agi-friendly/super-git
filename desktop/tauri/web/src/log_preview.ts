// A gesture borrows the log's own selection and read tickets. It cannot
// construct a new revision query or turn a preview into an export.
class LogPreview implements QuickLookHost<LogSelection, boolean> {
  private readonly machine = new QuickLookMachine(this);
  private visible?: QuickLookPanel<LogSelection>;
  private pending = Promise.resolve(false);

  constructor(
    private readonly log: LogHistory,
    private readonly grid: HTMLElement,
    private readonly revision: RevisionPanel,
    private readonly selected: SelectedFiles | null,
    private readonly composing: () => boolean,
    private readonly hiddenCheck: boolean,
  ) {
    grid.addEventListener("keydown", event => {
      if (this.machine.keyDown(event, event.target === grid && this.canHold(), this.composing())) {
        event.preventDefault();
      }
    });
    // Only a press accepted at the log can arm a release. If focus moved,
    // release the old read without consuming the new target's input.
    document.addEventListener("keyup", event => {
      if (this.machine.holding && this.machine.keyUp(event, event.target === grid && this.canHold(), this.composing())) {
        event.preventDefault();
      }
    }, true);
    const lose = () => this.machine.focusLost();
    grid.addEventListener("blur", lose);
    grid.addEventListener("compositionstart", lose);
    window.addEventListener("blur", lose);
    document.addEventListener("visibilitychange", () => { if (document.hidden) lose(); });
    window.addEventListener("pagehide", () => this.invalidate());
    revision.onPreviewClose = revision.beforeModal = () => this.invalidate();
    if (selected) {
      selected.onPreviewClose = selected.beforeButtonOpen = () => this.invalidate();
      // The existing button opens a real pin too. Adopt its verified
      // report so a subsequent hold cannot replace an inspected diff.
      selected.buttonOpened = () => { this.machine.pin(); };
    }
  }

  canHold() {
    return (!this.selected?.isOpen || !!this.visible) && document.activeElement === this.grid && !this.grid.closest("[hidden],[inert]") &&
      (this.hiddenCheck || !document.hidden) && !this.composing() &&
      !document.querySelector("dialog[open]:not([data-space])");
  }

  capture(): QuickLookCapture<LogSelection> | null {
    const h = this.log;
    const selection = logSelection(h);
    if (!selection || selection.rows.length > 32 || (selection.rows.length > 1 && (!this.selected || h.shallow)) ||
        (selection.rows.length === 1 && h.rows[h.active] !== selection.rows[0])) return null;
    const key = JSON.stringify([selection.repo.identity, selection.repo.id, selection.scope,
      selection.snapshot, selection.revision, selection.head, selection.branch, h.offset,
      selection.rows.map(row => row.sha)]);
    return { key, anchor: selection };
  }

  pin() {
    if (this.canHold()) this.machine.pin();
  }

  refresh() {
    const h = this.log;
    const source = this.visible?.capture.anchor;
    if (source && (source.repo !== h.repo || source.scope !== h.scope ||
        source.snapshot !== h.snapshot || h.error)) {
      this.invalidate();
    } else this.machine.selectionChanged();
  }

  invalidate() { this.machine.invalidate(); }

  loading(panel: QuickLookPanel<LogSelection>) {
    if (this.selected?.isOpen && !this.selected.matchesPreview(panel.capture.anchor)) this.selected.close();
    this.visible = panel;
  }

  load(panel: QuickLookPanel<LogSelection>, signal: AbortSignal) {
    if (signal.aborted || this.visible !== panel ||
        !sameLogSelection(panel.capture.anchor, logSelection(this.log))) return Promise.resolve(false);
    // Ordinary logs borrow the existing Details ticket for one commit.
    // A separately granted union can only inspect the captured multi-selection.
    let read: Promise<void>;
    if (panel.capture.anchor.rows.length === 1) {
      this.revision.openFromLog(panel.mode);
      read = this.revision.previewReady();
    } else {
      if (!this.selected) return Promise.resolve(false);
      this.selected.openFromLog(panel.mode === "held");
      read = this.selected.pending;
    }
    this.pending = read.then(() => !signal.aborted && this.visible === panel);
    return this.pending;
  }

  accepts(panel: QuickLookPanel<LogSelection>, valid: boolean) {
    const source = panel.capture.anchor;
    return valid && this.visible === panel && sameLogSelection(source, logSelection(this.log)) === true &&
      (source.rows.length === 1 ? this.revision.matchesPreview(source) : !!this.selected?.matchesPreview(source));
  }

  show() { /* The validated presenter owns its own DOM and focus. */ }
  failed() { /* Preserve the presenter's safe diagnostic until dismissal. */ }

  hide(panel: QuickLookPanel<LogSelection>) {
    if (this.visible !== panel) return;
    this.visible = undefined;
    if (panel.capture.anchor.rows.length === 1) this.revision.closePreview();
    else this.selected?.close();
  }

  async settled() {
    await Promise.resolve();
    await this.pending;
    await Promise.resolve();
  }
}
