// Only shortcuts to existing Work controls belong here. Query text and
// repository data never resolve to a bridge command or DOM selector.
interface LogActionItem {
  id: string;
  title: string;
  aliases: string;
  shortcut?: string;
  hint: string;
}

const logActions: readonly LogActionItem[] = [
  { id: "revision-details", title: "Details & Changed Files", shortcut: "Enter",
    aliases: "commit message diff patch changes 커밋 상세 메시지 변경 파일 비교 차이",
    hint: "Inspect the selected commit and its changes" },
  { id: "revision-files", title: "Files at Selected Commit",
    aliases: "tree file history blame lines snapshot 파일 이력 히스토리 선택 시점 줄 기록",
    hint: "Open Files, then choose a path for history or blame" },
  { id: "browse-refs", title: "Branches & Tags", shortcut: "⌘⇧B / Ctrl+Shift+B",
    aliases: "refs reference remote compare cmd+shift+b cmd shift b 브랜치 분기 태그 원격 기준",
    hint: "Browse locally known refs without checkout or fetch" },
  { id: "search", title: "Find in History", shortcut: "⌘F / Ctrl+F",
    aliases: "search log author sha subject cmd+f cmd f 검색 찾기 작성자 제목 로그",
    hint: "Focus the log search field" },
  { id: "more", title: "Find Next", shortcut: "F3",
    aliases: "next match 다음 결과",
    hint: "Use the log query in loaded rows and up to 1,000 more commits" },
  { id: "oldest", title: "Jump to Oldest", shortcut: "End",
    aliases: "first initial root cmd+down ctrl+down cmd down ctrl down 최초 처음 오래된 첫 커밋",
    hint: "Last row in this local history" },
  { id: "newest", title: "Jump to Newest", shortcut: "Home",
    aliases: "latest top cmd+up ctrl+up cmd up ctrl up 최신 최근 맨 위",
    hint: "First row in this local history" },
  { id: "back", title: "Return to Reading Position",
    aliases: "back restore bookmark 돌아가기 복귀 이전 위치",
    hint: "Restore the selection and scroll position before the jump" },
  { id: "revision-head", title: "HEAD Files",
    aliases: "current checkout tree files 현재 체크아웃 파일",
    hint: "Browse the viewed checkout’s HEAD, independent of the selected row" },
];

function supportsActionPalette(info: AppInfo) {
  return !info.workspace_writer && !info.fetch_example && !info.sealed_changes &&
    !info.manager_branches && !info.selected_example && !info.selected_files;
}

function matchActions(actions: readonly LogActionItem[], input: string) {
  const terms = logSearchKey(input.trim()).split(/\s+/).filter(Boolean);
  return actions.filter(item => {
    const key = logSearchKey([item.title, item.aliases, item.shortcut].join(" "));
    return terms.every(term => key.includes(term));
  });
}

class ActionPalette {
  private readonly trigger = ui<HTMLButtonElement>("find-action");
  private readonly dialog = ui<HTMLDialogElement>("action-palette");
  private readonly query = ui<HTMLInputElement>("action-query");
  private readonly list = ui("action-results");
  private readonly ime = new SearchImeGuard();
  private composing = false;
  private previousFocus: HTMLElement | null = null;
  private results: LogActionItem[] = [];
  private active = -1;
  private context = "";
  private terminal = "";

  constructor(private readonly log: LogHistory, private readonly editing: () => boolean) {
    this.trigger.hidden = false;
    this.trigger.onmousedown = event => event.preventDefault();
    this.trigger.onclick = () => this.open();
    document.addEventListener("keydown", event => {
      // A held Enter or Esc can outlive the dialog and otherwise open
      // Details or clear the log query after focus has returned.
      if (event.repeat && this.terminal && this.terminal === event.key) {
        event.preventDefault();
        event.stopImmediatePropagation();
        return;
      }
      if (!event.repeat) this.terminal = "";
      if (event.defaultPrevented || event.repeat || event.altKey || event.isComposing ||
          event.keyCode === 229 || event.key === "Process" || !event.shiftKey ||
          event.ctrlKey === event.metaKey || !(event.code === "KeyA" || event.key.toLowerCase() === "a") ||
          (event.target instanceof Element && event.target.closest("input,textarea,select,[contenteditable]")) ||
          !this.ready() || this.dialog.open) return;
      event.preventDefault();
      this.open();
    }, true);
    document.addEventListener("keyup", event => {
      if (event.key === this.terminal) this.terminal = "";
    });

    ui("action-close").onclick = () => this.close();
    this.dialog.oncancel = event => {
      // Escape in a preedit can also produce a native dialog cancel.
      event.preventDefault();
      if (document.activeElement !== this.query) this.close();
    };
    this.dialog.onkeydown = event => this.key(event);
    this.query.addEventListener("compositionstart", () => { this.composing = true; this.ime.start(); });
    this.query.addEventListener("compositionend", () => {
      this.composing = false;
      if (this.dialog.open) this.filter();
    });
    this.query.oninput = event => {
      this.ime.input();
      if (this.dialog.open && !this.composing && !(event as InputEvent).isComposing) this.filter();
    };
    this.query.onkeyup = event => this.ime.keyUp(event, this.composing);
    this.query.onblur = () => {
      if (this.composing && this.dialog.open) this.filter();
      this.composing = false;
      this.ime.reset();
    };
    window.addEventListener("blur", () => { if (this.dialog.open) this.close(); });
  }

  private ready() {
    const h = this.log;
    return !!h.repo?.available && !!h.snapshot && !h.busy && !h.error && !this.editing() &&
      !this.trigger.closest("[hidden],[inert]") && !ui<HTMLButtonElement>("manager-toggle").disabled &&
      ui<HTMLSelectElement>("scope").value === h.scope && !document.querySelector("dialog[open]:not(#action-palette)");
  }

  // Focus restoration can itself run handlers. Verify the same read context
  // on both sides of closing, rather than dispatching a new first match.
  private stamp() {
    const h = this.log;
    return JSON.stringify([h.revision, h.repo?.id, h.scope, h.snapshot, h.active,
      [...h.selected], ui<HTMLInputElement>("search").value]);
  }

  refresh() {
    this.trigger.disabled = this.log.busy || !this.log.repo?.available || !this.log.snapshot || !!this.log.error;
    if (this.dialog.open && (!this.ready() || this.context !== this.stamp())) this.close();
  }

  private target(action: LogActionItem) {
    const control = document.getElementById(action.id) as HTMLButtonElement | HTMLInputElement | null;
    if (!control || control.disabled || control.hidden || control.closest("[hidden],[inert]")) return null;
    return control;
  }

  private open() {
    if (this.dialog.open || this.trigger.disabled || !this.ready()) return;
    this.previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    this.context = this.stamp();
    this.query.value = "";
    this.dialog.showModal();
    this.query.setAttribute("aria-expanded", "true");
    this.filter();
    this.query.focus({ preventScroll: true });
  }

  private close() {
    if (!this.dialog.open) return;
    this.dialog.close();
    this.composing = false;
    this.ime.reset();
    this.query.value = "";
    this.query.setAttribute("aria-expanded", "false");
    this.query.removeAttribute("aria-activedescendant");
    this.context = "";
    this.results = [];
    this.list.replaceChildren();
    const focus = this.previousFocus;
    this.previousFocus = null;
    if (focus?.isConnected && !focus.closest("[hidden],[inert]")) focus.focus({ preventScroll: true });
  }

  private run(action: LogActionItem) {
    if (!this.dialog.open || this.composing || !this.results.includes(action)) return;
    const target = this.target(action);
    const context = this.context;
    if (!target || !this.ready() || context !== this.stamp()) {
      this.close();
      return;
    }
    this.close();
    if (!this.ready() || this.dialog.open || context !== this.stamp() || this.target(action) !== target) return;
    if (action.id === "search") target.focus({ preventScroll: true });
    else target.click();
  }

  private filter() {
    this.results = matchActions(logActions, this.query.value).filter(action => this.target(action));
    this.list.replaceChildren();
    for (const action of this.results) {
      const option = document.createElement("div");
      option.id = "action-option-" + action.id;
      option.dataset.action = action.id;
      option.setAttribute("role", "option");
      const label = document.createElement("strong");
      label.textContent = action.title;
      const hint = document.createElement("span");
      hint.textContent = action.hint;
      const keys = document.createElement("kbd");
      keys.textContent = action.shortcut ?? "";
      option.append(label, keys, hint);
      option.onmousedown = event => event.preventDefault();
      option.onclick = () => { if (this.list.contains(option)) this.run(action); };
      this.list.append(option);
    }
    const count = this.results.length;
    ui("action-status").textContent = count ? count + (count === 1 ? " action" : " actions") + " available in this log"
      : "No available action. Try a different name or select one commit.";
    this.select(count ? 0 : -1);
  }

  private select(index: number) {
    this.active = index;
    this.query.removeAttribute("aria-activedescendant");
    for (const [i, option] of Array.from(this.list.children).entries()) {
      option.setAttribute("aria-selected", String(i === index));
      if (i === index) {
        this.query.setAttribute("aria-activedescendant", option.id);
        option.scrollIntoView({ block: "nearest" });
      }
    }
  }

  private key(event: KeyboardEvent) {
    if (event.defaultPrevented || !this.dialog.open) return;
    // A shifted Korean consonant may arrive only as Process/229 in
    // WebView2. Record native ownership before filtering any modifiers.
    const native = this.composing || event.isComposing || event.key === "Process" || event.keyCode === 229;
    if (native && event.target === this.query) this.ime.keyDown(event, this.composing);
    if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey &&
        (event.code === "KeyF" || event.key.toLowerCase() === "f")) {
      event.preventDefault();
      if (!native && !this.ime.pending) this.query.focus({ preventScroll: true });
      return;
    }
    if (native || event.target !== this.query || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    const arrow = event.key === "ArrowDown" || event.key === "ArrowUp";
    if (arrow && this.ime.pending) return;
    const handling = this.ime.keyDown(event, this.composing);
    if (handling === "native") return;
    if (handling === "consume") { event.preventDefault(); return; }
    if (event.key === "Escape") {
      event.preventDefault();
      this.terminal = event.key;
      this.close();
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (this.active >= 0) {
        this.terminal = event.key;
        this.run(this.results[this.active]);
      }
    } else if (arrow && this.results.length) {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      this.select(Math.max(0, Math.min(this.results.length - 1, this.active + step)));
    }
  }
}
