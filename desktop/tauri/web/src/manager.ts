// The renderer can arrange approved identifiers. It never submits a path,
// a discovery cursor or an assertion that a checkout is safe to read.
interface WorkspaceReading {
  scope: string;
  sha: string;
  offset: number;
  first: number;
  pixel: number;
}
interface WorkspaceEntry {
  checkedHead?: WorktreeTip;
  id: number;
  family: number;
  tracking?: "off" | "on" | null;
  name: string;
  branch: string;
  main: boolean;
  alias: string | null;
  starred: boolean;
  path: string | null;
  reading: WorkspaceReading | null;
  other_scopes: WorkspaceReading[];
  available: boolean;
  reason: string | null;
}
interface WorkspaceSpace {
  id: string;
  name: string;
  members: number[];
  lastViewed: number | null;
}
interface WorkspaceSnapshot {
  columns: LogColumnLayout | null;
  revision: number;
  entries: WorkspaceEntry[];
  tabs: number[];
  viewing: number | null;
  target: number | null;
  recent: number[];
  spaces: WorkspaceSpace[];
  active: string | null;
  reopen: number | null;
  pathOrder: boolean;
  roots: { id: number; path: string }[];
}
type WorkspaceAction =
  | { kind: "open" | "select" | "close" | "pin" | "star"; repo: number }
  | { kind: "reopen" }
  | { kind: "alias"; repo: number; name: string }
  | { kind: "moveTab" | "moveFamily"; repo: number; index: number }
  | { kind: "sort"; pathOrder: boolean }
  | { kind: "forget"; members: number[] }
  | { kind: "createSpace"; name: string; members: number[] }
  | { kind: "saveTabs"; name: string }
  | { kind: "editSpace"; id: string; name: string; members: number[] }
  | { kind: "openSpace" | "deleteSpace" | "updateSpace"; id: string }
  | { kind: "moveSpace"; id: string; index: number };

interface ProposalItem {
  id: number;
  name: string;
  path: string;
  branch: string;
  main: boolean;
  family: string;
  registered: boolean;
  available: boolean;
  reason: string | null;
}
interface CatalogProposal {
  token: string;
  title: string;
  items: ProposalItem[];
  more: boolean;
  summary: string;
}
// Windows discovery offers metadata only. Keeping this separate from
// CatalogProposal prevents marker IDs from entering a registration batch.
interface FinderReview {
  token: string;
  title: string;
  summary: string;
  notice: string;
  more: boolean;
  items: { id: number; name: string; path: string; branch: string | null; linked_marker: boolean; reason: string | null }[];
  issues: { path: string; reason: string }[];
}

type ReadOnceMode = "ordinary" | "check";

function canOpenOnce(mode: ReadOnceMode | undefined, revision: number) {
  return mode === "ordinary" ? Number.isSafeInteger(revision) && revision >= 0 :
    mode === "check" && revision === 0;
}

interface ManagerHost {
  heads?: WorktreeHeads;
  mainOnly?: MainSend;
  readOnceMode?: ReadOnceMode;
  finder?: {
    search(): Promise<FinderReview | null>;
    more(token: string): Promise<FinderReview | null>;
    review(token: string, id: number): Promise<CatalogProposal | null>;
  };
  tracking?: TrackingSend;
  branches?: BranchesRead;
  action(action: WorkspaceAction): Promise<WorkspaceSnapshot>;
  readonly fixedExamples?: "fetch" | "changes" | "stage";
  pick(scan: boolean): Promise<CatalogProposal | null>;
  rescan(root: number): Promise<CatalogProposal>;
  more(): Promise<CatalogProposal>;
  register(ids: number[]): Promise<WorkspaceSnapshot>;
  remaining(): CatalogProposal | null;
  verify(): Promise<WorkspaceSnapshot>;
  cancel(): Promise<void>;
  work(visible: boolean): void;
  leaveCombined?(): void;
  scanAvailable: boolean;
}

// Only an explicitly sanitized native explanation is suitable for display.
class ManagerNotice extends Error {}

const browseNames = { all: "All Repositories", favorites: "Favorites", recent: "Recent", tabs: "Open Tabs" };
type BrowseSource = keyof typeof browseNames;
const browseSources = Object.keys(browseNames) as BrowseSource[];
interface SpaceEdit {
  original?: WorkspaceSpace;
  name: string;
  members: number[];
  source: BrowseSource;
  search: string;
}

function sameMembers(a: number[], b: number[]) {
  return a.length === b.length && a.every((id, index) => id === b[index]);
}

// Native may offer a fresh proof for the same verified checkout. Only
// an individual checkbox can grant this review; bulk controls exclude it.
function needsNewReview(item: ProposalItem) {
  return item.available && !item.registered && !!item.reason;
}

function ordinaryChoices(items: ProposalItem[]) {
  return items.filter(item => item.available && !item.registered && !needsNewReview(item));
}

// Keep a complete family together at a batch boundary when it fits in a
// separate approval. Even the next batch needs another explicit press.
function registrationBatch(groups: Map<string, ProposalItem[]>, chosen: Set<number>) {
  const batch: number[] = [];
  for (const family of groups.values()) {
    const ids = family.filter(item => chosen.has(item.id)).map(item => item.id);
    if (ids.length + batch.length > 100 && batch.length) break;
    batch.push(...ids.slice(0, 100));
    if (batch.length === 100) break;
  }
  return batch;
}

// Continue and partial registration can reissue the originating review. Do
// not transfer a choice by array position or by a visually similar label.
function retainedCandidates(previous: CatalogProposal | undefined, next: CatalogProposal | null, chosen: Set<number>) {
  const old = new Map(previous?.items.map(item => [item.id, item]));
  const retained = new Set<number>();
  for (const row of next?.items || []) {
    const prior = old.get(row.id);
    if (row.available && !row.registered && prior?.available && !prior.registered && prior.path === row.path &&
        prior.family === row.family && prior.main === row.main && prior.branch === row.branch &&
        prior.reason === row.reason &&
        chosen.has(row.id)) retained.add(row.id);
  }
  return retained;
}

function managerTabLabel(entry: WorkspaceEntry, tabs: WorkspaceEntry[]) {
  const base = entry.alias || entry.name;
  const matches = tabs.filter(item => logSearchKey(item.alias || item.name) === logSearchKey(base));
  if (matches.length < 2) return base;
  const suffix = entry.branch || entry.name;
  const same = matches.filter(item => logSearchKey(item.branch || item.name) === logSearchKey(suffix));
  return base + " · " + suffix + (same.length > 1 ? " #" + entry.id : "");
}

function managerMatch(entry: WorkspaceEntry, query: string) {
  return !query || [entry.name, entry.alias, entry.path, entry.branch]
    .some(value => value && logSearchKey(value).includes(query));
}

function managerNode<K extends keyof HTMLElementTagNameMap>(tag: K, style = "", text = "") {
  const el = document.createElement(tag);
  if (style) el.className = style;
  if (text) el.textContent = text;
  return el;
}

function managerButton(text: string, press: () => void, label = "", id = "") {
  const button = managerNode("button", "", text);
  button.type = "button";
  if (id) button.id = id;
  if (label) {
    button.title = label;
    button.setAttribute("aria-label", label);
  }
  button.onclick = press;
  return button;
}

function managerText(input: HTMLInputElement, change: () => void, enter: () => void,
                     navigate?: (event: KeyboardEvent) => void) {
  // Keep the same composition boundary as the log. Confirming a syllable
  // must not submit a name or open the first matching repository.
  const guard = new SearchImeGuard();
  let composing = false;
  input.addEventListener("compositionstart", () => { composing = true; guard.start(); });
  input.addEventListener("compositionend", () => { composing = false; change(); });
  input.oninput = event => {
    guard.input();
    if (!composing && !(event as InputEvent).isComposing) change();
  };
  input.onblur = () => {
    if (composing) change();
    composing = false;
    guard.reset();
  };
  input.onkeyup = event => guard.keyUp(event, composing);
  input.onkeydown = event => {
    if (event.defaultPrevented) return;
    const disposition = guard.keyDown(event, composing);
    if (disposition === "native") return;
    if (disposition === "consume" || event.key === "Enter") {
      event.preventDefault();
      if (disposition === "normal") enter();
    } else navigate?.(event);
  };
}

function managerInput(id: string, label: string, value: string) {
  const input = managerNode("input");
  input.id = id;
  input.setAttribute("aria-label", label);
  input.placeholder = label;
  input.value = value;
  input.autocomplete = "off";
  input.spellcheck = false;
  return input;
}

function managerMoves(index: number, count: number, title: string, move: (to: number) => void) {
  const moves = managerNode("div", "mgr-buttons");
  const up = managerButton("↑", () => move(index - 1), "Move up · " + title);
  const down = managerButton("↓", () => move(index + 1), "Move down · " + title);
  up.disabled = index === 0;
  down.disabled = index === count - 1;
  moves.append(up, down);
  return moves;
}

// Use pointer coordinates within one list. No platform drag payload,
// clipboard, file drop, or authorization crosses this gesture.
function managerDrag(row: HTMLElement, index: number, move: (to: number) => void) {
  row.dataset.order = String(index);
  row.onpointerdown = down => {
    if (!down.isPrimary || down.button !== 0 || (down.target as Element).closest("input, select, [data-no-drag]")) return;
    const owner = row.parentElement!;
    let dragging = false;
    let target: HTMLElement | null = null;
    function track(event: PointerEvent) {
      if (event.pointerId !== down.pointerId) return;
      if (!dragging && Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) < 6) return;
      dragging = true;
      const next = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-order]");
      target?.classList.remove("mgr-destination");
      target = next?.parentElement === owner && next !== row ? next : null;
      target?.classList.add("mgr-destination");
    }
    function clear() {
      target?.classList.remove("mgr-destination");
      window.removeEventListener("pointermove", track);
      window.removeEventListener("pointerup", finish, true);
      window.removeEventListener("pointercancel", clear);
      window.removeEventListener("blur", clear);
    }
    function finish(event: PointerEvent) {
      if (event.pointerId !== down.pointerId) return;
      clear();
      if (!dragging) return;
      const stop = (click: MouseEvent) => { click.preventDefault(); click.stopPropagation(); };
      owner.addEventListener("click", stop, { once: true, capture: true });
      setTimeout(() => owner.removeEventListener("click", stop, true), 0);
      if (target?.isConnected && row.isConnected) move(Number(target.dataset.order));
    }
    window.addEventListener("pointermove", track);
    window.addEventListener("pointerup", finish, true);
    window.addEventListener("pointercancel", clear);
    window.addEventListener("blur", clear);
  };
}

class RepoManager {
  readonly tracking?: TrackingPane;
  readonly branches?: BranchPane;
  private readonly heads?: WorktreeTable;
  private readonly mainOnly?: MainOnly;
  private readonly root = ui("manager");
  private readonly main = document.querySelector("main")!;
  private readonly tabs = ui("repos");
  private readonly toggle = ui<HTMLButtonElement>("manager-toggle");
  private readonly alert = managerNode("div", "mgr-alert");
  private readonly collapsed = new Set<number>();
  private chosen = new Set<number>();
  private source: BrowseSource = "all";
  private search = "";
  private edit?: SpaceEdit;
  private paused?: SpaceEdit;
  private proposal?: CatalogProposal;
  private finder?: FinderReview;
  private inFlight?: Promise<void>;
  private reviewing = false;
  private checking = false;
  private queuedTab?: number;
  private openingTab?: number;
  private job = 0;

  constructor(private state: WorkspaceSnapshot, private readonly host: ManagerHost) {
    if (host.heads) this.heads = new WorktreeTable();
    if (host.mainOnly && !host.fixedExamples) {
      this.mainOnly = new MainOnly(host.mainOnly, host.cancel, canOpenOnce(host.readOnceMode, state.revision));
    }
    if (host.branches) this.branches = new BranchPane(host.branches);
    if (host.tracking) this.tracking = new TrackingPane(() => this.state, host.tracking, snapshot => this.refresh(snapshot));
    this.alert.id = "manager-alert";
    this.alert.setAttribute("role", "alert");
    this.toggle.hidden = false;
    this.toggle.onclick = () => this.switchMode(!this.visible);
    const folder = managerNode("button", "", "Open Folder…");
    folder.type = "button";
    folder.id = "work-open-folder";
    folder.title = "Choose a checkout to review in Manager (⌘O or Ctrl+O)";
    folder.setAttribute("aria-keyshortcuts", "Meta+O Control+O");
    folder.onclick = event => this.pickFromWork(event);
    if (!host.fixedExamples) this.main.querySelector(".toolbar")!.prepend(folder);
    const show = managerButton("Show Target", () => this.showTarget(), "Show Work Target log (⌥⌘T or Ctrl+Alt+T)", "show-target");
    show.setAttribute("aria-keyshortcuts", "Meta+Alt+T Control+Alt+T");
    ui("pinned").after(show);
    document.addEventListener("keydown", event => this.key(event), true);
    this.switchMode(!state.tabs.length);
  }

  get visible() { return !this.root.hidden; }

  async settled() {
    while (this.inFlight) await this.inFlight;
    await this.tracking?.settled();
    await this.branches?.settled();
    await this.mainOnly?.settled;
  }

  refresh(snapshot: WorkspaceSnapshot) {
    if (snapshot.revision < this.state.revision) return;
    this.heads?.close();
    if (snapshot.revision !== this.state.revision) {
      this.branches?.close();
      this.mainOnly?.close();
    }
    this.state = snapshot;
    this.render();
  }

  private entry(id: number) { return this.state.entries.find(e => e.id === id)!; }
  private get active() { return this.state.spaces.find(space => space.id === this.state.active); }
  private get modified() { return this.active && !sameMembers(this.active.members, this.state.tabs); }
  private get dirty() {
    const edit = this.edit;
    if (!edit) return false;
    if (!edit.original) return !!edit.name || !!edit.members.length;
    return edit.name !== edit.original.name || !sameMembers(edit.members, edit.original.members);
  }

  private describeEntry(entry: WorkspaceEntry) {
    return [entry.alias, entry.name, entry.branch, entry.path, entry.reason, "Checkout #" + entry.id].filter(Boolean).join("\n");
  }

  private message(text = "") {
    this.alert.textContent = text;
    this.alert.hidden = !text;
  }

  // Only the passive check may be superseded by another action. A pending
  // proposal stays modal, and an approval is never canceled halfway through.
  private run(job: () => Promise<void>, mode: "layout" | "check" | "review" = "layout") {
    if (this.inFlight && !this.checking) return;
    const id = ++this.job;
    const cancel = this.checking ? this.host.cancel() : undefined;
    this.checking = mode === "check";
    this.reviewing = mode === "review";
    this.message();
    this.root.setAttribute("aria-busy", "true");
    this.toggle.disabled = !this.checking;
    this.root.inert = mode === "layout";
    const pending = cancel ? cancel.then(() => id === this.job ? job() : undefined) : job();
    this.inFlight = pending.catch(error => {
      if (id !== this.job) return;
      this.checking = this.reviewing = false;
      this.message(error instanceof ManagerNotice ? error.message : "Could not complete the request. Review the current workspace and try again.");
      this.render();
    }).finally(() => {
      if (id !== this.job) return;
      this.checking = this.reviewing = false;
      this.root.inert = false;
      this.inFlight = undefined;
      this.toggle.disabled = false;
      this.root.setAttribute("aria-busy", "false");
      this.openingTab = undefined;
      const queued = this.queuedTab;
      this.queuedTab = undefined;
      if (queued !== undefined && !this.visible && this.state.tabs.includes(queued)) this.open(queued);
    });
  }

  private verify() {
    if (this.checking) {
      this.cancelReview();
      return;
    }
    this.run(async () => {
      const id = this.job;
      this.drawManager();
      const snapshot = await this.host.verify();
      if (id !== this.job) return;
      this.checking = false;
      this.refresh(snapshot);
    }, "check");
  }

  private apply(action: WorkspaceAction, after?: () => void) {
    this.run(async () => {
      this.state = await this.host.action(action);
      after?.();
      this.render();
    });
  }

  private switchMode(manager: boolean) {
    if (!manager && (this.dirty || this.paused || this.proposal || this.finder)) {
      this.message("Finish or cancel your edits before returning to Work.");
      return;
    }
    this.heads?.close();
    if (this.mainOnly?.active) return;
    if (this.checking) this.cancelReview();
    this.message();
    this.root.hidden = !manager;
    this.main.inert = manager;
    this.toggle.textContent = manager ? "Work" : "Manager";
    this.toggle.title = manager ? "Return to Work" : "Repo Manager (⇧⌘M or Ctrl+Shift+M)";
    if (manager) this.toggle.removeAttribute("aria-keyshortcuts");
    else this.toggle.setAttribute("aria-keyshortcuts", "Meta+Shift+M Control+Shift+M");
    this.tabs.inert = manager;
    this.edit = undefined;
    this.render();
    this.host.work(!manager);
    if (manager) document.getElementById("manager-search")?.focus();
  }

  private pickFromWork(event: Event) {
    if (this.host.fixedExamples) return;
    if (!event.isTrusted || this.inFlight || this.main.inert || this.visible || document.querySelector("dialog[open]:not([data-space])")) return;
    // The picker can fail or be dismissed. Only a real proposal should
    // cover the current log, and no checkout in the family starts checked.
    this.run(async () => {
      const proposal = await this.host.pick(false);
      if (!proposal) return;
      // A window-local dialog can take focus while Git checks the folder.
      if (this.main.inert || document.querySelector("dialog[open]:not([data-space])")) {
        await this.host.cancel();
        return;
      }
      this.replaceProposal(undefined, proposal);
      this.switchMode(true);
    });
  }

  private showTarget() {
    const { target, tabs } = this.state;
    if (this.main.inert || this.visible || this.inFlight || target === null || document.querySelector("dialog[open]:not([data-space])")) return;
    if (tabs.length >= 32 && !tabs.includes(target)) {
      this.message("Close a tab before opening the Work Target. All 32 tabs are in use.");
      return;
    }
    this.open(target);
  }

  private open(id: number) {
    if (this.paused || this.dirty || this.proposal || this.finder || this.reviewing) return;
    if (this.inFlight && !this.checking) {
      if (!this.visible && this.openingTab !== undefined && this.state.tabs.includes(id)) this.queuedTab = id;
      return;
    }
    // Both tab clicks and tab shortcuts must leave the paired view before
    // deciding whether this is just a return to the mounted single log.
    this.host.leaveCombined?.();
    if (!this.visible && id === this.state.viewing && this.entry(id).available) {
      this.switchMode(false);
      return;
    }
    this.openingTab = id;
    this.apply({ kind: this.state.tabs.includes(id) ? "select" : "open", repo: id }, () => this.switchMode(false));
  }

  private key(event: KeyboardEvent) {
    if (document.getElementById?.("change-view")?.hidden === false) return;
    if (event.defaultPrevented || event.isComposing || event.keyCode === 229 || event.key === "Process" ||
        (event.metaKey && event.ctrlKey) ||
        document.querySelector("dialog[open]:not([data-space]):not(#combined-dialog)")) return;
    const mod = event.metaKey || event.ctrlKey;
    const code = event.code;
    const bracket = mod && event.shiftKey && (code === "BracketLeft" || code === "BracketRight");
    const cycle = (event.ctrlKey && !event.metaKey && event.key === "Tab") || bracket;
    const number = mod && !event.shiftKey && /^Digit[1-9]$/.test(code);
    // Combined is a nonmodal view. Only tab navigation can reach the
    // underlying strip; in particular, never close a hidden Work tab.
    if (document.getElementById?.("combined-dialog")?.hasAttribute("open") &&
        (event.altKey || !(cycle || number))) return;
    if (this.visible && mod && !event.altKey && !event.shiftKey && (event.key.toLowerCase() === "f" || event.code === "KeyF")) {
      event.preventDefault();
      if (!(event.target instanceof HTMLInputElement)) document.getElementById("manager-search")?.focus();
      return;
    }
    if (event.target instanceof Element && event.target.closest("input, textarea, select, [contenteditable]")) return;
    if (event.altKey) {
      if (!this.visible && mod && !event.shiftKey && event.code === "KeyT" &&
          !(event.ctrlKey && event.getModifierState("AltGraph"))) {
        event.preventDefault();
        if (!event.repeat) this.showTarget();
      }
      return;
    }
    if (this.visible) {
      if (event.key === "Escape" && !this.inFlight) {
        event.preventDefault();
        if (this.proposal || this.finder) this.cancelReview();
        else this.switchMode(false);
      }
      return;
    }
    const { tabs, viewing } = this.state;
    if (mod && !event.shiftKey && code === "KeyO") {
      event.preventDefault();
      if (!event.repeat) this.pickFromWork(event);
    } else if (mod && event.shiftKey && code === "KeyM") {
      event.preventDefault();
      if (!event.repeat && !this.inFlight) this.switchMode(true);
    } else if (cycle) {
      event.preventDefault();
      const position = tabs.indexOf(this.queuedTab ?? this.openingTab ?? viewing!);
      const previous = bracket ? code === "BracketLeft" : event.shiftKey;
      if (tabs.length) this.open(tabs[(position + (previous ? -1 : 1) + tabs.length) % tabs.length]);
    } else if (number) {
      event.preventDefault();
      const id = tabs[Number(code.slice(-1)) - 1];
      if (id !== undefined) this.open(id);
    } else if (mod && code === "KeyT") {
      event.preventDefault();
      if (event.repeat || this.inFlight) return;
      if (event.shiftKey) {
        if (this.state.reopen !== null) this.apply({ kind: "reopen" });
      } else this.addTab();
    } else if (mod && !event.shiftKey && code === "KeyW") {
      event.preventDefault();
      if (!event.repeat && viewing !== null) this.apply({ kind: "close", repo: viewing });
    }
  }

  private addTab() {
    if (this.inFlight || this.visible || this.main.inert || document.querySelector("dialog[open]:not([data-space])")) return;
    // Filter the approved snapshot locally. Only opening an exact member
    // goes through the host's normal scope, identity and branch checks.
    const snapshot = this.state;
    const dialog = managerNode("dialog", "mgr-dialog");
    dialog.id = "tab-chooser";
    dialog.setAttribute("aria-label", "Open a registered worktree");
    const field = managerInput("tab-search", "Find by name, alias, branch or path", "");
    field.maxLength = 256;
    field.setAttribute("role", "combobox");
    field.setAttribute("aria-autocomplete", "list");
    field.setAttribute("aria-expanded", "true");
    const list = managerNode("div", "mgr-members");
    list.id = "tab-choices";
    list.setAttribute("role", "listbox");
    list.setAttribute("aria-label", "Registered worktrees");
    field.setAttribute("aria-controls", list.id);
    const count = managerNode("span", "mgr-muted");
    count.setAttribute("role", "status");
    const actions = managerNode("div", "mgr-actions");
    const close = () => { dialog.close(); dialog.remove(); };
    const manager = managerButton("Repo Manager…", () => {
      close();
      this.source = "all";
      this.search = "";
      this.switchMode(true);
    }, "", "tab-manager");
    const full = snapshot.tabs.length >= 32;
    const allowed = (entry: WorkspaceEntry) => entry.available && (!full || snapshot.tabs.includes(entry.id));
    const choose = (entry: WorkspaceEntry) => {
      if (!dialog.open || !matches.includes(entry) || !allowed(entry)) return;
      close();
      if (this.state !== snapshot) {
        this.message("The catalog changed. Open the tab chooser again.");
        return;
      }
      this.open(entry.id);
    };
    let matches: WorkspaceEntry[] = [];
    let active = -1;
    // An approved catalog can have thousands of entries. Draw only a
    // small batch, but search every folder, including collapsed children.
    const append = () => {
      const start = list.childElementCount;
      for (const entry of matches.slice(start, start + 40)) {
        const row = managerNode("div", "mgr-row");
        row.id = "tab-choice-" + entry.id;
        row.setAttribute("role", "option");
        row.setAttribute("aria-selected", "false");
        row.setAttribute("aria-disabled", String(!allowed(entry)));
        const tab = snapshot.tabs.indexOf(entry.id);
        const action = !entry.available ? "Unavailable" : tab >= 0 ? "Tab " + (tab + 1) : full ? "Tab limit" : "Open";
        row.append(this.caption(entry), managerNode("span", "mgr-muted", action));
        row.onmousedown = event => event.preventDefault();
        row.onclick = () => choose(entry);
        list.append(row);
      }
    };
    list.onscroll = () => {
      if (list.scrollHeight - list.scrollTop - list.clientHeight < 120) append();
    };
    const highlight = (index: number) => {
      if (!matches.length || index < 0 || index >= matches.length) return;
      if (index >= list.childElementCount) append();
      list.children[active]?.setAttribute("aria-selected", "false");
      active = index;
      const row = list.children[index];
      row.setAttribute("aria-selected", "true");
      field.setAttribute("aria-activedescendant", row.id);
      row.scrollIntoView({ block: "nearest" });
    };
    const filter = () => {
      const query = logSearchKey(field.value.trim());
      matches = snapshot.entries.filter(entry => managerMatch(entry, query));
      list.replaceChildren();
      list.scrollTop = 0;
      active = -1;
      field.removeAttribute("aria-activedescendant");
      count.textContent = matches.length + " of " + snapshot.entries.length;
      if (!matches.length) {
        list.append(managerNode("p", "mgr-note", snapshot.entries.length ?
          "No matching worktrees." : "Add a folder in Repo Manager to get started."));
        return;
      }
      append();
      highlight(0);
    };
    // Find must not reset a pending IME confirmation or focus the log.
    dialog.addEventListener("keydown", event => {
      if (event.metaKey === event.ctrlKey || event.altKey || event.shiftKey ||
          (event.code !== "KeyF" && event.key.toLowerCase() !== "f")) return;
      event.preventDefault();
      if (document.activeElement !== field && !event.isComposing && event.keyCode !== 229) field.focus();
    }, true);
    managerText(field, filter, () => {
      if (matches[active]) choose(matches[active]);
    }, event => {
      if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
      if (event.key === "Escape") {
        event.preventDefault();
        close();
      } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        highlight(active + (event.key === "ArrowDown" ? 1 : -1));
      }
    });
    // A native composition cancellation must not also dismiss the dialog.
    dialog.oncancel = event => {
      if (document.activeElement === field) event.preventDefault();
    };
    dialog.onclose = () => dialog.remove();
    actions.append(count, manager, managerButton("Cancel", close, "", "tab-cancel"));
    dialog.append(managerNode("h2", "", "Open a registered worktree"), field, list,
      managerNode("p", "mgr-muted", full ? "All 32 tabs are open. Switch tabs or close one first." :
        "↑ ↓ Choose · Enter to open · Esc to cancel · Check unavailable folders in Manager."), actions);
    document.body.append(dialog);
    dialog.showModal();
    field.focus();
    filter();
  }

  private render() {
    this.drawTabs();
    if (this.visible) this.drawManager();
    else if (this.alert.parentElement !== this.main) this.main.prepend(this.alert);
  }

  private drawTabs() {
    const s = this.state;
    const strip = managerNode("div", "mgr-strip");
    const current = this.active;
    const picker = managerNode("select");
    picker.id = "tab-space";
    picker.setAttribute("aria-label", "Open a saved Repo Space");
    picker.add(new Option((current?.name || "Open Tabs") + (this.modified ? " •" : ""), ""));
    for (const space of s.spaces) picker.add(new Option(space.name, space.id));
    picker.onchange = () => {
      const id = picker.value;
      picker.selectedIndex = 0;
      if (id) this.apply({ kind: "openSpace", id });
    };
    picker.hidden = !s.spaces.length;
    const tabs = s.tabs.map(id => this.entry(id));
    tabs.forEach((entry, index) => {
      const id = entry.id;
      const label = managerTabLabel(entry, tabs);
      const tab = managerNode("div", "mgr-tab");
      const open = managerButton(label, () => this.open(id));
      open.dataset.repo = String(id);
      open.title = this.describeEntry(entry);
      open.setAttribute("aria-current", String(id === s.viewing));
      open.classList.toggle("unavailable", !entry.available);
      const close = managerButton("×", () => this.apply({ kind: "close", repo: id }), "Close tab · " + label);
      close.dataset.close = String(id);
      close.dataset.noDrag = "";
      tab.append(open, close);
      tab.onauxclick = event => {
        if (event.button === 1) {
          event.preventDefault();
          this.apply({ kind: "close", repo: id });
        }
      };
      managerDrag(tab, index, to => this.apply({ kind: "moveTab", repo: id, index: to }));
      strip.append(tab);
    });
    const add = managerButton("+", () => this.addTab(), "Open a registered worktree (⌘T or Ctrl+T)", "tab-add");
    add.setAttribute("aria-keyshortcuts", "Meta+T Control+T");
    add.setAttribute("aria-haspopup", "dialog");
    this.tabs.replaceChildren(picker, strip, add);
    strip.querySelector<HTMLElement>('[aria-current="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
    const target = s.target === null ? null : this.entry(s.target);
    const label = target ? [target.alias || target.name, target.branch, "#" + target.id,
      !target.available ? "Unavailable" : target.reason ? "Saved" : "", !s.tabs.includes(target.id) ? "Outside tabs" : "",
      current && !current.members.includes(target.id) ? "Outside space" : ""].filter(Boolean).join(" · ") : "None";
    describe(ui("pinned"), "Work Target · " + label);
    if (target) ui("pinned").title += "\n" + this.describeEntry(target);
    ui("show-target").hidden = !target || target.id === s.viewing;
  }

  private drawManager() {
    const previous = this.root.querySelector(".mgr-list")?.scrollTop || 0;
    const order = this.root.querySelector(".mgr-members")?.scrollTop || 0;
    const side = this.root.querySelector(".mgr-side")?.scrollTop || 0;
    const input = document.activeElement;
    const focused = input instanceof HTMLInputElement && this.root.contains(input) && input.id ? input : null;
    const panel = managerNode("div", "mgr-panel");
    this.root.replaceChildren(panel, this.alert);
    if (this.reviewing) {
      panel.append(managerNode("p", "mgr-note", "Checking local worktrees…"),
        managerButton("Cancel", () => this.cancelReview(), "", "manager-cancel"));
    } else if (this.finder) {
      this.drawFinder(panel, this.finder);
    } else if (this.proposal) {
      this.drawReview(panel, this.proposal);
    } else {
      const body = managerNode("div", "mgr-body");
      body.append(this.sidebar(), panel);
      this.root.prepend(body);
      if (this.edit) this.editor(panel, this.edit);
      else this.browse(panel);
    }
    const list = this.root.querySelector(".mgr-list");
    if (list) list.scrollTop = previous;
    const members = this.root.querySelector(".mgr-members");
    if (members) members.scrollTop = order;
    const sidebar = this.root.querySelector(".mgr-side");
    if (sidebar) sidebar.scrollTop = side;
    if (focused) {
      const next = ui<HTMLInputElement>(focused.id);
      if (next && next.value === focused.value) {
        next.focus({ preventScroll: true });
        next.setSelectionRange(focused.selectionStart, focused.selectionEnd);
      }
    }
  }

  private sidebar() {
    const sidebar = managerNode("aside", "mgr-side");
    sidebar.append(managerNode("h2", "", "Browse"));
    for (const source of browseSources) {
      const button = managerButton(browseNames[source], () => {
        if (this.dirty) this.paused = this.edit;
        this.edit = undefined;
        this.source = source;
        this.search = "";
        this.message();
        this.drawManager();
      });
      button.dataset.browse = source;
      button.setAttribute("aria-current", String(!this.edit && this.source === source));
      sidebar.append(button);
    }
    const heading = managerNode("div", "mgr-line");
    const create = managerButton("+", () => this.begin(), "New Repo Space", "manager-new-space");
    create.disabled = !!this.paused || this.dirty;
    heading.append(managerNode("h2", "", "Repo Spaces"), create);
    sidebar.append(heading);
    this.state.spaces.forEach((space, index) => {
      const row = managerNode("div", "mgr-line");
      row.dataset.spaceRow = space.id;
      const active = space.id === this.state.active;
      const button = managerButton(space.name + (active ? this.modified ? " •" : " ✓" : ""), () => this.begin(space));
      button.dataset.space = space.id;
      button.title = space.name + " · " + space.members.length + " worktrees";
      button.setAttribute("aria-current", String(this.edit?.original?.id === space.id));
      button.disabled = !!this.paused || this.dirty;
      const move = (to: number) => this.apply({ kind: "moveSpace", id: space.id, index: to });
      const controls = managerMoves(index, this.state.spaces.length, space.name, move);
      controls.firstElementChild!.setAttribute("data-move-space-up", space.id);
      row.append(button, controls);
      managerDrag(row, index, move);
      sidebar.append(row);
    });
    return sidebar;
  }

  private browse(panel: HTMLElement) {
    const s = this.state;
    const actions = managerNode("div", "mgr-actions");
    actions.append(managerNode("h2", "", browseNames[this.source]));
    if (this.paused) {
      actions.append(managerNode("span", "mgr-muted", "Unsaved edits"),
        managerButton("Resume Editing", () => {
          this.edit = this.paused;
          this.paused = undefined;
          this.drawManager();
        }), managerButton("Discard Edits", () => { this.paused = undefined; this.drawManager(); }));
    } else {
      if (this.host.fixedExamples) actions.append(managerNode("span", "mgr-muted", this.host.fixedExamples === "changes"
        ? "Work Changes Practice · Only the two generated worktrees are available."
        : this.host.fixedExamples === "stage" ? "Stage Practice · Atlas and Garden only. Pin Atlas for staging."
        : "Fetch Practice · Only the four generated worktrees are available."));
      else actions.append(managerButton("Add Folder…", () => this.pick(false), "", "manager-add"));
      if (this.mainOnly) {
        const main = managerButton("Read Main Only…", () => {
          if (!this.visible || this.inFlight || this.state !== s || !main.isConnected) return;
          this.mainOnly?.open(main);
        }, "Read Main Only… · Register or reopen a saved main checkout", "manager-main-only");
        main.setAttribute("aria-haspopup", "dialog");
        main.disabled = this.checking;
        actions.append(main);
        const mode = this.host.readOnceMode;
        if (canOpenOnce(mode, s.revision)) {
          const once = managerNode("button", "", "Open Main Once…");
          once.id = "manager-read-once";
          once.type = "button";
          once.title = "Choose a main folder and read its HEAD without saving a registration or changing Work.";
          once.setAttribute("aria-haspopup", "dialog");
          once.setAttribute("aria-controls", "main-only");
          once.disabled = this.checking;
          once.onclick = event => {
            // Only the hidden check drives a button programmatically. The
            // native picker and confirmation own the actual read grant.
            if (mode !== "check" && !event.isTrusted) return;
            if (!this.visible || this.inFlight || this.state !== s || !once.isConnected ||
                once.disabled || !canOpenOnce(mode, s.revision)) return;
            this.mainOnly?.openOnce(once);
          };
          actions.append(once);
        }
      }
      const finder = this.host.finder;
      if (finder) {
        actions.append(managerButton("Find Repositories…", () => this.check(() => finder.search()),
          "Find example checkouts for individual direct review", "manager-find"));
      } else if (this.host.scanAvailable) {
        actions.append(managerButton("Find Repositories…", () => this.pick(true), "", "manager-scan"));
        if (s.roots.length) {
          const roots = managerNode("select");
          roots.id = "manager-root";
          roots.setAttribute("aria-label", "Saved search root");
          for (const root of s.roots) {
            const option = new Option(root.path, String(root.id));
            option.title = root.path;
            roots.add(option);
          }
          actions.append(roots, managerButton("Rescan", () => this.pick(true, Number(roots.value)), "", "manager-rescan"));
        }
      }
    }
    if (s.entries.length && !this.paused && this.heads && this.host.heads &&
        (this.source === "all" || this.source === "tabs")) {
      const heads = this.host.heads;
      const show = managerButton("Worktree HEADs…", () => {
        if (!this.visible || this.inFlight || this.state !== s || !show.isConnected) return;
        this.heads?.open(heads.rows(s), show);
      }, "Compare last checked HEADs across all registered worktrees", "manager-heads");
      show.disabled = this.checking;
      actions.append(show);
    }
    panel.append(actions);
    if (this.source === "all" && !this.host.fixedExamples && !this.host.scanAvailable && !this.host.finder) {
      panel.append(managerNode("span", "mgr-muted", "Folder discovery unavailable. Add an exact checkout folder."));
    }
    const tools = managerNode("div", "mgr-line");
    const list = managerNode("div", "mgr-list");
    const search = this.searchBox(list);
    tools.append(search);
    if (s.entries.length) {
      const status = managerNode("span", "mgr-muted");
      status.setAttribute("role", "status");
      const unavailable = s.entries.filter(entry => !entry.available).length;
      status.textContent = this.checking ? "Checking…" : unavailable ? unavailable + " unavailable" : "Cached branches";
      tools.append(status, managerButton(this.checking ? "Stop" : "Refresh", () => this.verify(), "", "manager-refresh"));
    }
    if (this.source === "all") {
      const sort = managerNode("select");
      sort.id = "manager-sort";
      sort.setAttribute("aria-label", "Family order");
      sort.add(new Option("Manual", "manual"));
      sort.add(new Option("Path", "path"));
      sort.value = s.pathOrder ? "path" : "manual";
      sort.onchange = () => this.apply({ kind: "sort", pathOrder: sort.value === "path" });
      tools.append(sort);
    }
    panel.append(tools, list);
    this.rows(list);
    if (this.paused) return;
    const footer = managerNode("div", "mgr-actions");
    const target = managerNode("span", "mgr-muted", s.tabs.length + "/32 open" + (this.modified ? " · Temporary changes" : ""));
    footer.append(target);
    if (this.source === "all" && s.entries.length > 1 && this.host.fixedExamples !== "changes" &&
        this.host.fixedExamples !== "stage") {
      footer.append(managerButton("Forget Multiple…", () => this.chooseForget(), "", "manager-forget-multiple"));
    }
    if (s.reopen !== null) {
      const reopen = managerButton("Reopen Closed Tab", () => this.apply({ kind: "reopen" }, () => this.switchMode(false)), "", "manager-reopen");
      reopen.title = this.describeEntry(this.entry(s.reopen));
      reopen.disabled = s.tabs.length >= 32;
      footer.append(reopen);
    }
    const space = this.active;
    if (space && this.modified && s.tabs.length) {
      footer.append(managerButton("Update Space…", () => this.confirm("Update Space", space.name,
        "Replace this saved list with the current tabs. The tabs and target will stay in place.", s.tabs,
        () => this.apply({ kind: "updateSpace", id: space.id })), "", "manager-update"));
    }
    const save = managerButton("Save Tabs as Repo Space…", () => this.saveTabs(), "", "manager-save-tabs");
    save.disabled = !s.tabs.length;
    footer.append(save);
    panel.append(footer);
  }

  private searchBox(list: HTMLElement) {
    const field = managerInput("manager-search", "Find by name, alias, branch or path", this.edit?.search ?? this.search);
    field.type = "search";
    field.maxLength = 256;
    managerText(field, () => {
      if (this.edit) this.edit.search = field.value;
      else this.search = field.value;
      this.rows(list);
      list.scrollTop = 0;
    }, () => list.querySelector<HTMLElement>("button[data-open]:enabled, input[data-member]:enabled")?.focus());
    return field;
  }

  private rows(list: HTMLElement) {
    const s = this.state;
    const source = this.edit?.source ?? this.source;
    const query = logSearchKey((this.edit?.search ?? this.search).trim());
    const matches = (entry: WorkspaceEntry) => managerMatch(entry, query);
    list.replaceChildren();
    if (source === "recent" || source === "tabs") {
      const ids = source === "tabs" ? s.tabs : s.recent;
      ids.forEach((id, index) => {
        const entry = this.entry(id);
        if (!matches(entry)) return;
        const row = this.row(entry);
        if (source === "tabs" && !this.edit && !this.paused && !query) {
          const move = (to: number) => this.apply({ kind: "moveTab", repo: id, index: to });
          const controls = managerMoves(index, ids.length, entry.name, move);
          controls.firstElementChild!.setAttribute("data-move-tab-up", String(id));
          row.append(controls,
            managerButton("Close", () => this.apply({ kind: "close", repo: id }), "Close tab · " + entry.name));
          managerDrag(row, index, move);
        }
        list.append(row);
      });
    } else {
      const groups = new Map<number, WorkspaceEntry[]>();
      for (const entry of s.entries) {
        if (!groups.has(entry.family)) groups.set(entry.family, []);
        groups.get(entry.family)!.push(entry);
      }
      // Reserve the disclosure column for standalone rows too, so stars
      // line up and a child never starts to the left of its parent.
      const reserveFold = !this.edit && groups.size < s.entries.length;
      [...groups.values()].forEach((family, index) => {
        const anchor = family.find(entry => entry.main) || family[0];
        if (source === "favorites" && !anchor.starred) return;
        const children = family.filter(entry => entry !== anchor && matches(entry));
        if (!matches(anchor) && !children.length) return;
        const row = this.row(anchor);
        if (anchor.starred && !anchor.main) {
          row.querySelector(".mgr-caption")?.append(managerNode("span", "mgr-muted",
            "Register the main worktree to change this family’s favorite."));
        }
        const closed = this.collapsed.has(anchor.family) && !query;
        if (children.length) {
          const toggle = managerButton((closed ? "▸ " : "▾ ") + children.length, () => {
            if (closed) this.collapsed.delete(anchor.family);
            else this.collapsed.add(anchor.family);
            this.rows(list);
          }, (closed ? "Expand" : "Collapse") + " family · " + anchor.name);
          toggle.dataset.collapse = String(anchor.family);
          toggle.setAttribute("aria-expanded", String(!closed));
          toggle.disabled = !!query;
          row.prepend(toggle);
        } else if (reserveFold) {
          row.prepend(managerNode("span", "mgr-fold-gap"));
        }
        if (!this.edit && !this.paused && !s.pathOrder && source === "all" && !query && groups.size > 1) {
          const move = (to: number) => this.apply({ kind: "moveFamily", repo: anchor.id, index: to });
          row.append(managerMoves(index, groups.size, anchor.name, move));
        }
        list.append(row);
        if (!closed) {
          for (const entry of children) {
            const linked = this.row(entry);
            if (reserveFold) linked.prepend(managerNode("span", "mgr-fold-gap"));
            linked.classList.add("mgr-child");
            list.append(linked);
          }
        }
      });
    }
    if (!list.childElementCount) {
      const empty = query ? "No matching worktrees." : {
        all: "No registered worktrees. Add a folder to review it first.",
        recent: "Open a log to see it here.",
        tabs: "No open tabs. Open a worktree from All Repositories.",
        favorites: "Star a repository in All Repositories to see its family here.",
      }[source];
      list.append(managerNode("p", "mgr-note", empty));
    }
  }

  private caption(entry: WorkspaceEntry) {
    const caption = managerNode("div", "mgr-caption");
    const heading = managerNode("div", "mgr-line");
    const name = managerNode("strong", "", [entry.alias, entry.name].filter(Boolean).join(" · "));
    const branch = managerNode("span", "mgr-branch", entry.branch);
    heading.append(name, branch);
    if (entry.id === this.state.viewing) heading.append(managerNode("span", "mgr-badge", "Viewing"));
    if (entry.id === this.state.target) heading.append(managerNode("span", "mgr-badge", "Target"));
    caption.append(heading, managerNode("span", "mgr-path", (entry.main ? "Main" : "Linked") + " · " + (entry.path || "#" + entry.id)));
    if (entry.reason || !entry.available) {
      caption.append(managerNode("span", entry.available ? "mgr-muted" : "mgr-unavailable", entry.reason || "Unavailable"));
    }
    caption.title = this.describeEntry(entry);
    return caption;
  }

  private row(entry: WorkspaceEntry) {
    const row = managerNode("div", "mgr-row");
    const repo = entry.id;
    row.dataset.entry = String(repo);
    const caption = this.caption(entry);
    const edit = this.edit;
    if (edit) {
      const label = managerNode("label", "mgr-check");
      const check = managerNode("input");
      check.type = "checkbox";
      check.dataset.member = String(repo);
      check.checked = edit.members.includes(repo);
      check.disabled = !check.checked && (edit.members.length >= 32 || !entry.available);
      check.onchange = () => {
        if (check.checked) edit.members.push(repo);
        else edit.members = edit.members.filter(id => id !== repo);
        this.drawManager();
        this.root.querySelector<HTMLElement>('input[data-member="' + repo + '"]')?.focus({ preventScroll: true });
      };
      label.append(check, caption);
      row.append(label);
      return row;
    }
    if (entry.main) {
      const star = managerButton(entry.starred ? "★" : "☆", () => this.apply({ kind: "star", repo }),
        (entry.starred ? "Remove family from Favorites" : "Add family to Favorites") + " · " + entry.name);
      star.dataset.star = String(repo);
      star.setAttribute("aria-pressed", String(entry.starred));
      row.append(star);
    } else {
      row.append(managerNode("span", "mgr-star-gap"));
    }
    row.append(caption);
    const memberships = this.state.spaces.filter(space => space.members.includes(repo)).map(space => space.name);
    if (memberships.length) {
      const spaces = managerNode("span", "mgr-spaces", memberships.join(", "));
      spaces.title = "Repo Spaces · " + memberships.join("\n");
      row.append(spaces);
    }
    if (!this.paused && !this.checking) {
      const pane = this.branches;
      if (pane) {
        const browse = managerButton("Branches…", () => pane.open(repo, this.state.revision, browse),
          "Inspect branches and worktrees · " + this.describeEntry(entry));
        browse.dataset.branches = String(repo);
        browse.disabled = !entry.available;
        row.append(browse);
      }
      const button = this.tracking?.button(entry);
      if (button) row.append(button);
    }
    if (this.paused) return row;
    const inTabs = this.state.tabs.includes(repo);
    if (inTabs && this.state.target !== repo) {
      const pin = managerButton("Pin Target", () => this.apply({ kind: "pin", repo }), "Pin Work Target · " + entry.name);
      pin.dataset.pin = String(repo);
      pin.disabled = !entry.available;
      row.append(pin);
    }
    if (this.source === "all") {
      const alias = managerButton("Alias…", () => this.rename(entry), "Edit family alias · " + entry.name);
      alias.dataset.alias = String(repo);
      alias.disabled = !entry.available;
      row.append(alias);
      if (this.host.fixedExamples !== "changes" && this.host.fixedExamples !== "stage") {
        const forget = managerButton("Forget…", () => this.forget([repo]), "Forget from catalog · " + entry.name);
        forget.dataset.forget = String(repo);
        row.append(forget);
      }
    }
    const open = managerButton(!entry.available ? "Retry" : inTabs ? "View" : "Open", () => this.open(repo), "Open log · " + entry.name);
    open.disabled = !inTabs && this.state.tabs.length >= 32;
    open.dataset.open = String(repo);
    caption.ondblclick = () => open.click();
    row.append(open);
    return row;
  }

  private begin(space?: WorkspaceSpace) {
    if (this.dirty || this.paused) {
      this.message("Finish the current edits before starting another space.");
      return;
    }
    this.edit = { original: space, name: space?.name ?? "", members: [...space?.members ?? []], source: "all", search: "" };
    this.message();
    this.drawManager();
    ui("manager-space-name").focus();
  }

  private validName(text: string, space?: WorkspaceSpace) {
    const name = text.trim();
    return !!name && [...text].length <= 64 &&
      !this.state.spaces.some(other => other.id !== space?.id && logSearchKey(other.name) === logSearchKey(name));
  }

  private editor(panel: HTMLElement, edit: SpaceEdit) {
    const space = edit.original;
    const heading = managerNode("div", "mgr-line");
    const input = managerInput("manager-space-name", "Repo Space name", edit.name);
    heading.append(managerNode("h2", "", space ? "Edit Repo Space" : "New Repo Space"), input);
    const panes = managerNode("div", "mgr-panes");
    const members = managerNode("div", "mgr-panel");
    const choices = managerNode("div", "mgr-panel");
    members.append(managerNode("h2", "", "Saved order · " + edit.members.length + "/32"));
    const order = managerNode("div", "mgr-members");
    edit.members.forEach((id, index) => {
      const entry = this.entry(id);
      const row = managerNode("div", "mgr-row");
      row.dataset.memberRow = String(id);
      const move = (to: number) => {
        edit.members.splice(index, 1);
        edit.members.splice(to, 0, id);
        this.drawManager();
        this.root.querySelector<HTMLElement>('[data-member-row="' + id + '"]')?.scrollIntoView({ block: "nearest" });
      };
      const controls = managerMoves(index, edit.members.length, entry.name, move);
      controls.firstElementChild!.setAttribute("data-move-member-up", String(id));
      row.append(this.caption(entry), controls, managerButton("×", () => {
        edit.members.splice(index, 1);
        this.drawManager();
      }, "Remove from space · " + entry.name));
      managerDrag(row, index, move);
      order.append(row);
    });
    if (!edit.members.length) order.append(managerNode("p", "mgr-note", "Choose worktrees on the right. Tabs will stay as they are."));
    members.append(order);
    const tools = managerNode("div", "mgr-line");
    const source = managerNode("select");
    source.id = "manager-source";
    source.setAttribute("aria-label", "Add worktrees from");
    for (const key of browseSources) source.add(new Option(browseNames[key], key));
    source.value = edit.source;
    const list = managerNode("div", "mgr-list");
    source.onchange = () => {
      edit.source = source.value as BrowseSource;
      this.rows(list);
      list.scrollTop = 0;
    };
    tools.append(managerNode("h2", "", "Add worktrees"), source);
    choices.append(tools, this.searchBox(list), list);
    this.rows(list);
    panes.append(members, choices);
    const actions = managerNode("div", "mgr-actions");
    const hint = managerNode("span", "mgr-muted");
    const cancel = managerButton("Cancel", () => {
      this.edit = undefined;
      this.message();
      this.drawManager();
    }, "", "manager-cancel");
    const save = managerButton(space ? "Save Changes" : "Create Space", () => {
      const before = new Set(this.state.spaces.map(item => item.id));
      const fields = { name: edit.name.trim(), members: [...edit.members] };
      this.apply(space ? { kind: "editSpace", id: space.id, ...fields } : { kind: "createSpace", ...fields }, () => {
        const saved = this.state.spaces.find(item => space ? item.id === space.id : !before.has(item.id));
        this.edit = undefined;
        this.begin(saved);
      });
    }, "", "manager-save");
    const remove = managerButton("Delete Space…", () => {
      if (!space || this.dirty) return;
      this.confirm("Delete Space", space.name, "Remove this saved list only. Worktrees, open tabs and the target stay in place.",
        space.members, () => this.apply({ kind: "deleteSpace", id: space.id }, () => { this.edit = undefined; }));
    }, "", "manager-delete");
    const open = managerButton("Open Space", () => {
      if (space && !this.dirty) this.apply({ kind: "openSpace", id: space.id }, () => this.switchMode(false));
    }, "", "manager-open-space");
    const validate = () => {
      edit.name = input.value;
      const valid = this.validName(edit.name, space);
      save.disabled = !edit.members.length || !valid || !this.dirty;
      remove.disabled = open.disabled = this.dirty;
      hint.textContent = !valid ? "Use a unique name of 1–64 characters." :
        !edit.members.length ? "Choose a worktree." : this.dirty ? "Unsaved · tabs unchanged" : "Open to replace tabs.";
      for (const button of this.root.querySelectorAll<HTMLButtonElement>("[data-space], #manager-new-space")) {
        button.disabled = this.dirty;
      }
    };
    managerText(input, validate, () => save.click());
    validate();
    actions.append(hint);
    if (space) actions.append(remove, open);
    actions.append(cancel, save);
    panel.append(heading, panes, actions);
  }

  private confirm(action: string, title: string, explanation: string, ids: number[], submit: () => void,
                  input?: HTMLInputElement, valid?: () => boolean) {
    const dialog = managerNode("dialog", "mgr-dialog");
    dialog.setAttribute("aria-label", action);
    const summary = managerNode("div", "mgr-members");
    for (const id of ids) summary.append(this.caption(this.entry(id)));
    const actions = managerNode("div", "mgr-actions");
    const close = () => { dialog.close(); dialog.remove(); };
    const apply = managerButton(action, () => { close(); submit(); }, "", "manager-confirm");
    const cancel = managerButton("Cancel", close, "", "manager-dismiss");
    cancel.autofocus = true;
    actions.append(cancel, apply);
    dialog.append(managerNode("h2", "", title), managerNode("p", "", explanation), summary);
    if (input) {
      const check = () => { apply.disabled = !valid?.(); };
      managerText(input, check, () => apply.click());
      check();
      dialog.append(input);
    }
    dialog.append(actions);
    document.body.append(dialog);
    dialog.onclose = () => dialog.remove();
    dialog.showModal();
    input?.focus();
    input?.select();
  }

  private forgetReferences(entry: WorkspaceEntry) {
    return [
      entry.starred ? "Favorites" : "", this.state.target === entry.id ? "Work Target" : "",
      this.state.tabs.includes(entry.id) ? "Open Tabs" : "",
      ...this.state.spaces.filter(space => space.members.includes(entry.id)).map(space => space.name),
    ].filter(Boolean);
  }

  private chooseForget() {
    const dialog = managerNode("dialog", "mgr-dialog");
    dialog.setAttribute("aria-label", "Select checkouts to forget");
    const selected = new Set<number>();
    const field = managerInput("manager-forget-search", "Find by name, alias, branch or path", this.search);
    field.type = "search";
    const list = managerNode("div", "mgr-members");
    const actions = managerNode("div", "mgr-actions");
    const review = managerButton("Review", () => {
      dialog.close();
      this.forget([...selected]);
    }, "", "manager-forget-review");
    const update = () => {
      review.textContent = "Review " + selected.size + "…";
      review.disabled = !selected.size;
    };
    const filter = () => {
      const query = logSearchKey(field.value.trim());
      list.replaceChildren();
      for (const entry of this.state.entries) {
        if (!managerMatch(entry, query)) continue;
        const row = managerNode("label", "mgr-row");
        const check = managerNode("input");
        check.type = "checkbox";
        check.dataset.forgetMember = String(entry.id);
        check.checked = selected.has(entry.id);
        check.onchange = () => {
          if (check.checked) selected.add(entry.id);
          else selected.delete(entry.id);
          update();
        };
        const caption = this.caption(entry);
        const blocked = this.forgetReferences(entry);
        check.disabled = !!blocked.length;
        if (blocked.length) caption.append(managerNode("span", "mgr-muted", "In use · " + blocked.join(", ")));
        row.append(check, caption);
        list.append(row);
      }
      if (!list.childElementCount) list.append(managerNode("p", "mgr-note", "No matching worktrees."));
    };
    managerText(field, filter, () => list.querySelector<HTMLInputElement>("input:enabled")?.focus());
    actions.append(managerButton("Cancel", () => dialog.close()), review);
    dialog.append(managerNode("h2", "", "Select unused checkouts to forget"),
      managerNode("p", "", "Selections stay checked across searches. A saved draft blocks the entire request."),
      field, list, actions);
    filter();
    update();
    document.body.append(dialog);
    dialog.onclose = () => dialog.remove();
    dialog.showModal();
    field.focus();
  }

  private forget(ids: number[]) {
    // Draft membership is private to the native profile. Never retry a
    // rejected group by dropping the blocked row or sending single actions.
    if (!ids.length) return;
    for (const id of ids) {
      const entry = this.entry(id);
      const blocked = this.forgetReferences(entry);
      if (blocked.length) {
        this.message("Still in use · " + entry.name + " · " + blocked.join(", ") + ". Remove those references before forgetting.");
        return;
      }
    }
    const families = new Set(ids.map(id => this.entry(id).family));
    const tracked = this.state.entries.some(entry => entry.tracking === "on" && families.has(entry.family));
    this.confirm("Forget from Catalog", ids.length === 1 ? this.entry(ids[0]).name : "Forget " + ids.length + " checkouts?",
      "Remove these registrations and reading positions from this profile. No files or Git data will be deleted." +
        (tracked ? " This also stops tracking for each selected family, including its other worktrees." : ""),
      ids, () => this.apply({ kind: "forget", members: ids }));
  }

  private saveTabs() {
    const name = managerInput("manager-space-name", "Repo Space name", "");
    this.confirm("Save Space", "Save Tabs as Repo Space", "Use a unique name of 1–64 characters. This becomes the active space.",
      this.state.tabs, () => this.apply({ kind: "saveTabs", name: name.value.trim() }), name, () => this.validName(name.value));
  }

  private rename(entry: WorkspaceEntry) {
    const name = managerInput("manager-alias", "Family alias", entry.alias || "");
    this.confirm("Save Alias", "Family alias", "Use up to 64 characters. This applies to the whole family. Leave blank to remove.",
      this.state.entries.filter(item => item.family === entry.family).map(item => item.id),
      () => this.apply({ kind: "alias", repo: entry.id, name: name.value.trim() }), name, () => [...name.value].length <= 64);
  }

  private pick(scan: boolean, root?: number) {
    this.chosen.clear();
    this.check(() => root === undefined ? this.host.pick(scan) : this.host.rescan(root));
  }

  private check(read: () => Promise<CatalogProposal | FinderReview | null>) {
    this.run(async () => {
      const id = this.job;
      const previous = this.proposal;
      this.proposal = undefined;
      this.finder = undefined;
      this.drawManager();
      const result = await read();
      if (id !== this.job) return;
      if (result && "notice" in result) {
        this.chosen.clear();
        this.finder = result;
      } else {
        this.replaceProposal(previous, result);
      }
      this.reviewing = false;
      this.drawManager();
    }, "review");
  }

  private replaceProposal(previous: CatalogProposal | undefined, next: CatalogProposal | null) {
    this.chosen = retainedCandidates(previous, next, this.chosen);
    this.proposal = next ?? undefined;
  }

  private cancelReview() {
    if (this.inFlight && !this.reviewing && !this.checking) return;
    ++this.job;
    this.checking = this.reviewing = false;
    this.inFlight = undefined;
    this.proposal = undefined;
    this.finder = undefined;
    this.chosen.clear();
    this.drawManager();
    this.run(() => this.host.cancel());
  }

  private drawFinder(panel: HTMLElement, found: FinderReview) {
    const finder = this.host.finder!;
    const actions = managerNode("div", "mgr-actions");
    if (found.more) actions.append(managerButton("Continue", () => this.check(() => finder.more(found.token)), "", "manager-continue"));
    actions.append(managerButton("Cancel", () => this.cancelReview(), "", "manager-cancel"));
    const list = managerNode("div", "mgr-list");
    for (const item of found.items) {
      const row = managerNode("div", "mgr-row");
      const caption = managerNode("div", "mgr-caption");
      const detail = item.linked_marker ? "Git file · link unverified" : item.branch || "Branch unverified";
      caption.append(managerNode("strong", "", item.name + " · " + detail),
        managerNode("span", "mgr-path", item.path));
      if (item.reason) caption.append(managerNode("span", "mgr-muted", item.reason));
      const direct = managerButton("Review directly…", () => {
        if (this.finder === found) this.check(() => finder.review(found.token, item.id));
      }, "Review checkout directly · " + item.path);
      direct.dataset.reviewDirect = String(item.id);
      row.append(caption, direct);
      list.append(row);
    }
    for (const issue of found.issues) {
      const skipped = managerNode("div", "mgr-caption");
      skipped.append(managerNode("strong", "mgr-unavailable", "Skipped · " + issue.reason),
        managerNode("span", "mgr-path", issue.path));
      list.append(skipped);
    }
    panel.append(managerNode("h2", "", found.title), managerNode("span", "mgr-muted", found.summary),
      managerNode("span", "mgr-review", "Direct review required · " + found.notice), list, actions);
  }

  private drawReview(panel: HTMLElement, proposal: CatalogProposal) {
    const bar = managerNode("div", "mgr-actions");
    const submit = managerButton("Register", () => {
      const ids = registrationBatch(grouped, this.chosen);
      if (!ids.length || ids.length > 100) return;
      this.run(async () => {
        // The native host consumes this review even on a stale result.
        // Do not offer a second submission against an expired token.
        this.proposal = undefined;
        this.state = await this.host.register(ids);
        for (const id of ids) this.chosen.delete(id);
        this.replaceProposal(proposal, this.host.remaining());
        this.source = "all";
        this.search = "";
        this.render();
      });
    }, "", "manager-register");
    const list = managerNode("div", "mgr-list");
    const eligible = proposal.items.filter(item => item.available && !item.registered);
    const reviewIds = new Set(eligible.filter(needsNewReview).map(item => item.id));
    const update = () => {
      const batch = registrationBatch(grouped, this.chosen);
      const reviews = batch.filter(id => reviewIds.has(id)).length;
      const label = !reviews ? "Register" : reviews === batch.length ? "Confirm review" : "Register / review";
      submit.textContent = label + " " + batch.length + (this.chosen.size > batch.length ? " of " + this.chosen.size : "");
      submit.disabled = !batch.length;
      for (const check of list.querySelectorAll<HTMLInputElement>("input[data-candidate]")) {
        check.checked = this.chosen.has(Number(check.dataset.candidate));
      }
    };
    if (proposal.more) bar.append(managerButton("Continue", () => this.check(() => this.host.more()), "", "manager-continue"));
    const ordinary = ordinaryChoices(eligible);
    const all = managerButton("Select Verified", () => {
      for (const item of ordinary) this.chosen.add(item.id);
      update();
    }, "", "manager-select-all");
    all.disabled = !ordinary.length;
    bar.append(all, managerButton("Clear", () => { this.chosen.clear(); update(); }),
      managerButton("Cancel", () => this.cancelReview(), "", "manager-cancel"), submit);
    const grouped = new Map<string, ProposalItem[]>();
    for (const item of eligible) {
      if (!grouped.has(item.family)) grouped.set(item.family, []);
      grouped.get(item.family)!.push(item);
    }
    for (const family of grouped.values()) {
      const direct = ordinaryChoices(family);
      if (direct.length > 1) {
        const title = direct.length === family.length ? "Select family" : "Select verified in family";
        const button = managerButton(title + " · " + direct.length, () => {
          for (const row of direct) this.chosen.add(row.id);
          update();
        });
        list.append(button);
      }
      for (const item of family) {
        const label = managerNode("label", "mgr-row");
        const box = managerNode("input");
        box.type = "checkbox";
        box.dataset.candidate = String(item.id);
        box.onchange = () => {
          if (box.checked) this.chosen.add(item.id);
          else this.chosen.delete(item.id);
          update();
        };
        label.append(box, this.proposalCaption(item));
        list.append(label);
      }
    }
    for (const item of proposal.items) {
      if (!item.available || item.registered) list.append(this.proposalCaption(item));
    }
    update();
    panel.append(managerNode("h2", "", proposal.title), managerNode("span", "mgr-muted", proposal.summary),
      managerNode("span", "", "Confirm up to 100 checked worktrees in list order. Tabs and future siblings are not added."));
    if (reviewIds.size) {
      panel.append(managerNode("span", "mgr-review", "Review again · Check these worktrees individually to renew their saved verification."));
    }
    panel.append(list, bar);
  }

  private proposalCaption(item: ProposalItem) {
    const caption = managerNode("div", "mgr-caption");
    const role = item.available || item.registered ? (item.main ? "Main" : "Linked") : "";
    const text = [item.name, role, item.branch, item.registered && !item.reason ? "Already registered" : ""]
      .filter(Boolean).join(" · ");
    caption.append(managerNode("strong", item.available ? "" : "mgr-unavailable", text), managerNode("span", "mgr-path", item.path));
    if (item.reason) {
      caption.append(managerNode("span", needsNewReview(item) ? "mgr-review" : "mgr-unavailable", item.reason));
    }
    caption.title = [text, item.path, item.reason].filter(Boolean).join("\n");
    return caption;
  }
}
