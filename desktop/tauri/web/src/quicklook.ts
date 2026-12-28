// Space gesture for an already selected log row. This component never
// listens globally, moves focus, mutates Git or selects a Work Target.
// The integrating view owns DOM focus, current native selection grants,
// the reader, result validation and the visible panel.
const QUICK_LOOK_HOLD_MS = 300;

type QuickLookMode = "pinned" | "held";
type QuickLookOrigin = "keyboard" | "menu";
type QuickLookKey = Pick<KeyboardEvent, "key" | "code" | "keyCode" | "isComposing" |
  "repeat" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey" | "defaultPrevented"> & {
    target?: EventTarget | null;
  };

interface QuickLookCapture<Anchor> {
  // Stable opaque identity covering the session, source, scope, exact
  // snapshot and every selected row. Never just a SHA or display index.
  readonly key: string;
  // Native request coordinates captured now, not looked up on completion.
  readonly anchor: Anchor;
}

interface QuickLookClock {
  now(): number;
  after(ms: number, callback: () => void): () => void;
}

const quickLookClock: QuickLookClock = {
  now: () => performance.now(),
  after: (ms, callback) => {
    const timer = window.setTimeout(callback, ms);
    return () => window.clearTimeout(timer);
  },
};

interface QuickLookPanel<Anchor> {
  readonly capture: QuickLookCapture<Anchor>;
  readonly mode: QuickLookMode;
  readonly origin: QuickLookOrigin;
  readonly generation: number;
}

interface QuickLookHost<Anchor, Result> {
  // Current selected rows, independently of focus (menu also uses it).
  // Return a fresh immutable capture, or null for an unavailable selection.
  capture(): QuickLookCapture<Anchor> | null;
  // True only while the active/visible app's eligible log focus remains.
  // This is checked again on timer expiry and on a held result.
  canHold(): boolean;
  // Abort must immediately revoke the corresponding native read grant.
  // A late native response must not close/revoke a newer generation.
  load(panel: QuickLookPanel<Anchor>, signal: AbortSignal): Promise<Result>;
  // Compare response witness with exact captured native row(s).
  accepts(panel: QuickLookPanel<Anchor>, result: Result): boolean;
  // These callbacks must NOT steal focus in held mode. Prefer retaining log
  // focus for a keyboard pin too, so the next short Space closes it.
  loading(panel: QuickLookPanel<Anchor>): void;
  show(panel: QuickLookPanel<Anchor>, result: Result): void;
  failed(panel: QuickLookPanel<Anchor>): void;
  // Called even if load is pending: clear UI and revoke this generation.
  hide(panel: QuickLookPanel<Anchor>): void;
}

function quickLookInteractive(target: EventTarget | null | undefined, allowControl = false): boolean {
  // Pure structural query so tests need no DOM. An ancestor editable region
  // (including inherited contenteditable) is conservative exclusion.
  const node = target as (EventTarget & {
    isContentEditable?: boolean;
    closest?: (query: string) => unknown;
  }) | null | undefined;
  return node?.isContentEditable === true || !!node?.closest?.(
    'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [role="textbox"], [role="searchbox"], [role="combobox"]' +
    (allowControl ? "" : ", button, a[href]"),
  );
}

function quickLookIme(event: QuickLookKey, composing: boolean): boolean {
  return composing || event.isComposing || event.keyCode === 229 || event.key === "Process";
}

function quickLookPlain(event: QuickLookKey, composing: boolean, allowControl = false): boolean {
  return !event.defaultPrevented && !quickLookIme(event, composing) &&
    !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey &&
    !quickLookInteractive(event.target, allowControl);
}

function quickLookSpace(event: QuickLookKey): boolean {
  return event.code === "Space" || event.key === " " || event.key === "Spacebar";
}

interface QuickLookPress<Anchor> {
  capture: QuickLookCapture<Anchor>;
  started: number;
  closeOnly?: number;
  long: boolean;
  cancelTimer: () => void;
}

interface QuickLookRead<Anchor> {
  panel: QuickLookPanel<Anchor>;
  controller: AbortController;
  ready: boolean;
}

class QuickLookMachine<Anchor, Result> {
  private press?: QuickLookPress<Anchor>;
  private view?: QuickLookRead<Anchor>;
  private generation = 0;

  constructor(private readonly host: QuickLookHost<Anchor, Result>,
              private readonly clock: QuickLookClock = quickLookClock,
              private readonly holdMs = QUICK_LOOK_HOLD_MS) {
    if (!Number.isFinite(holdMs) || holdMs <= 0) throw new RangeError("Invalid Quick Look hold threshold");
  }

  get mode(): QuickLookMode | null { return this.view?.panel.mode ?? null; }
  get holding(): boolean { return !!this.press; }

  // Attach only to an eligible history focus; caller prevents default only
  // when true. Document keyup can release a previously accepted press.
  keyDown(event: QuickLookKey, eligible: boolean, composing = false): boolean {
    if (quickLookIme(event, composing)) {
      this.focusLost();
      return false;
    }
    if (event.key === "Escape" || event.code === "Escape") {
      return this.escape(event, eligible, composing);
    }
    if (!quickLookSpace(event)) {
      // A second key (including a modifier) changes the gesture's meaning.
      // Cancel a held/undecided press, but keep an existing pinned view.
      if (this.press) this.focusLost();
      return false;
    }
    if (!eligible || !quickLookPlain(event, composing) || !this.host.canHold()) {
      this.focusLost();
      return false;
    }
    // Repeats are never a new intent. Consume repeats only for a currently
    // tracked press, so the native browser cannot scroll while we hold it.
    if (event.repeat) return !!this.press;
    this.focusLost(); // recover from a missed physical release
    // An empty or oversized selection cannot start a new read. It must
    // still be possible to dismiss the exact pin already on the screen.
    const selected = this.capture();
    const closing = !selected && this.mode === "pinned" ? this.view?.panel : undefined;
    const capture = selected ?? closing?.capture;
    if (!capture) return false;
    const press: QuickLookPress<Anchor> = {
      capture, closeOnly: closing?.generation, started: this.clock.now(), long: false, cancelTimer: () => {},
    };
    this.press = press;
    press.cancelTimer = this.clock.after(this.holdMs, () => this.threshold(press));
    return true;
  }

  keyUp(event: QuickLookKey, eligible: boolean, composing = false): boolean {
    const press = this.press;
    if (!press || !quickLookSpace(event)) return false;
    this.releasePress();
    // A physical release still cancels an accepted gesture after focus or
    // IME changes, but never steals the new input target's native event.
    if (!eligible || !quickLookPlain(event, composing) || !this.host.canHold()) {
      this.closeHeld();
      return false;
    }
    if (!this.validPress(press)) {
      this.closeHeld();
      return true;
    }
    // A delayed timer callback must not reinterpret a long hold as a tap.
    // If it never actually ran before release, no preview should flash.
    if (press.long || this.clock.now() - press.started >= this.holdMs) {
      this.closeHeld();
      return true;
    }
    if (this.mode === "pinned") this.closeView();
    else this.open(press.capture, "pinned", "keyboard");
    return true;
  }

  // Escape may also be routed from the pinned panel's non-editable surface
  // by the host. It must not override an IME or text input's own Escape.
  escape(event: QuickLookKey, eligible: boolean, composing = false): boolean {
    if (event.key !== "Escape" && event.code !== "Escape") return false;
    if (!eligible || !quickLookPlain(event, composing, true)) {
      // Preserve the focused control's native Escape, but don't retain a
      // stale held gesture if its focus/composition loss was not observed.
      this.focusLost();
      return false;
    }
    if (event.repeat) return false;
    if (!this.press && !this.view) return false;
    this.releasePress();
    this.closeView();
    return true;
  }

  // Menu / right-click is an explicit pin, not the Space toggle. Reopening
  // the same pinned snapshot is idempotent; a new selection replaces it.
  pin(): boolean {
    this.releasePress();
    const capture = this.capture();
    if (!capture) {
      this.closeHeld();
      return false;
    }
    if (this.mode === "pinned" && this.view?.panel.capture.key === capture.key) return true;
    this.open(capture, "pinned", "menu");
    return true;
  }

  // Call on application blur, log focus leaving, lost key release,
  // compositionstart and document becoming hidden. A pinned preview stays.
  focusLost(): void {
    this.releasePress();
    this.closeHeld();
  }

  // Call on row selection changes. A ready pin deliberately stays pinned
  // to its earlier snapshot; an in-flight pin or any held preview cannot
  // publish with an obsolete selection.
  selectionChanged(): void {
    if (this.press && !this.validPress(this.press)) this.focusLost();
    const view = this.view;
    if (view && (view.panel.mode === "held" || !view.ready) && !this.current(view.panel.capture)) {
      this.closeView();
    }
  }

  // Call on explicit clear/close, history or view switch, session reset or
  // disposal. The host owns checking whether a ready pin's history changed.
  invalidate(): void {
    this.releasePress();
    this.closeView();
  }

  private capture(): QuickLookCapture<Anchor> | null {
    const capture = this.host.capture();
    return capture?.key ? {key: capture.key, anchor: capture.anchor} : null;
  }

  private current(capture: QuickLookCapture<Anchor>): boolean {
    return this.host.capture()?.key === capture.key;
  }

  private validPress(press: QuickLookPress<Anchor>): boolean {
    return press.closeOnly === undefined ? this.current(press.capture) :
      this.mode === "pinned" && this.view?.panel.generation === press.closeOnly;
  }

  private releasePress(): void {
    const press = this.press;
    this.press = undefined;
    press?.cancelTimer();
  }

  private threshold(press: QuickLookPress<Anchor>): void {
    if (this.press !== press) return;
    if (!this.host.canHold() || !this.validPress(press)) {
      this.focusLost();
      return;
    }
    const remaining = this.holdMs - (this.clock.now() - press.started);
    if (remaining > 0) {
      press.cancelTimer = this.clock.after(remaining, () => this.threshold(press));
      return;
    }
    press.long = true;
    // Holding Space on an already pinned (or loading pinned) view is
    // intentionally not a toggle. Only a subsequent short tap closes it.
    if (this.mode !== "pinned") this.open(press.capture, "held", "keyboard");
  }

  private closeHeld(): void {
    if (this.mode === "held") this.closeView();
  }

  private closeView(): void {
    const view = this.view;
    this.view = undefined;
    if (!view) return;
    view.controller.abort();
    this.host.hide(view.panel);
  }

  private open(capture: QuickLookCapture<Anchor>, mode: QuickLookMode, origin: QuickLookOrigin): void {
    this.closeView();
    const panel: QuickLookPanel<Anchor> = {capture, mode, origin, generation: ++this.generation};
    const view = this.view = {panel, controller: new AbortController(), ready: false};
    this.host.loading(panel);
    // A keyup can arrive before the native read starts. Never launch a
    // request whose held generation has already been revoked.
    void this.load(view);
  }

  private valid(view: QuickLookRead<Anchor>): boolean {
    return this.view === view && !view.controller.signal.aborted && this.current(view.panel.capture) &&
      (view.panel.mode === "pinned" || (!!this.press && this.host.canHold()));
  }

  private async load(view: QuickLookRead<Anchor>): Promise<void> {
    try {
      await Promise.resolve();
      if (!this.valid(view)) {
        if (this.view === view) this.closeView();
        return;
      }
      const result = await this.host.load(view.panel, view.controller.signal);
      if (!this.valid(view)) {
        if (this.view === view) this.closeView();
        return;
      }
      if (!this.host.accepts(view.panel, result)) throw Error("Stale Quick Look result");
      view.ready = true;
      this.host.show(view.panel, result);
    } catch {
      if (!this.valid(view)) {
        if (this.view === view) this.closeView();
        return;
      }
      // A visible error is not a successful pinned snapshot; selection
      // changes may dismiss it. Escape/short Space still closes normally.
      this.host.failed(view.panel);
    }
  }
}
