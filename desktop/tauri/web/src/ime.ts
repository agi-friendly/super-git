// Windows IMEs may consume printable keys as VK_PROCESSKEY (229) and
// publish committed text before a plain Enter/Escape, without DOM
// composition events. Keep that first transition away from app shortcuts.
class SearchImeGuard {
  pending = false;
  private codeLessProcess = false;
  start() { this.pending = true; }
  reset() { this.pending = false; this.codeLessProcess = false; }
  input() {
    // A code-less Process may be a mode toggle (no text) or native input.
    // Require input before protecting the latter's terminal transition.
    if (this.codeLessProcess) this.pending = true;
    this.codeLessProcess = false;
  }
  keyDown(event: Pick<KeyboardEvent, "key" | "code" | "keyCode" | "isComposing" | "repeat">, composing: boolean): "native" | "consume" | "normal" {
    if (composing || event.isComposing || event.keyCode === 229 || event.key === "Process") {
      if (composing || event.isComposing || event.code) this.pending = true;
      else this.codeLessProcess = true;
      return "native";
    }
    if (event.key === "Enter" || event.key === "Escape") {
      // A repeated keydown is not a new intent, even after a native echo.
      if (event.repeat || this.pending) {
        this.reset();
        return "consume";
      }
    }
    if (!["Control", "Shift", "Alt", "Meta", "CapsLock", "HangulMode"].includes(event.key)) this.reset();
    return "normal";
  }
  keyUp(event: Pick<KeyboardEvent, "key" | "code">, composing: boolean) {
    // Terminal hardware release remains observable with Process or stale
    // isComposing after compositionend; don't clear an active composition.
    if (!composing && (event.key === "Enter" || event.key === "Escape" ||
        event.code === "Enter" || event.code === "NumpadEnter" || event.code === "Escape")) this.reset();
  }
}

// Keep composition state local to the view. A search updates display
// state only. It cannot change the active checkout or execute Git.
function bindSearch(input: HTMLInputElement, history: HTMLElement, onFilter: () => void): () => boolean {
    const imeKeys = new SearchImeGuard();
    let composing = false;
    input.addEventListener("compositionstart", () => {
      composing = true;
      imeKeys.start();
    });
    const reconcileFocusLoss = () => {
      const wasComposing = composing;
      composing = false;
      imeKeys.reset();
      if (wasComposing) onFilter();
    };
    input.addEventListener("blur", reconcileFocusLoss);
    window.addEventListener("blur", reconcileFocusLoss);
    input.addEventListener("keyup", event => imeKeys.keyUp(event, composing));
    document.addEventListener("keydown", event => {
      // Inline previews keep the grid usable, but their own Find must
      // never bounce through the log and reset a pending composition.
      if ((event.target as Element | null)?.closest?.("dialog[data-space]") ||
          document.querySelector?.("dialog[open]:not([data-space]), main[inert]")) return;
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey ||
          !(event.code === "KeyF" || event.key.toLowerCase() === "f")) return;
      // Keep browser find from taking focus out of the app or preedit.
      event.preventDefault();
      if (event.isComposing || composing || event.keyCode === 229 || imeKeys.pending) return;
      input.focus({ preventScroll: true });
    }, true);
    input.addEventListener("compositionend", () => {
      composing = false;
      onFilter();
    });
    input.addEventListener("input", event => {
      imeKeys.input();
      if (!composing && !(event as InputEvent).isComposing) onFilter();
    });
    input.addEventListener("keydown", event => {
      // An app-level Find shortcut handled in capture must not be interpreted
      // as a fresh text key that clears a native pending transition.
      if (event.defaultPrevented) return;
      const disposition = imeKeys.keyDown(event, composing);
      if (disposition === "native") return;
      if (disposition === "consume") {
        event.preventDefault();
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        input.value = "";
        onFilter();
        history.focus({ preventScroll: true });
      }
      if (event.key === "Enter") {
        event.preventDefault();
        history.focus({ preventScroll: true });
      }
    });
    return () => composing;
}
