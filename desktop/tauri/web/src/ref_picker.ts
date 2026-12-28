// Search may fold text. Routing, checkout markers and tie breaks use the
// original full names from this window's bounded local reference catalog.
function compareRefNames(a: Reference, b: Reference): number {
  // Scalar order matches UTF-8 byte order for Git's decoded names. JS's
  // default UTF-16 ordering differs for supplementary characters.
  let i = 0;
  while (i < a.name.length && i < b.name.length) {
    const left = a.name.codePointAt(i)!;
    const right = b.name.codePointAt(i)!;
    if (left !== right) return left - right;
    i += left > 0xffff ? 2 : 1;
  }
  return a.name.length - b.name.length;
}

function referenceBadges(sha: string, head: string | null, refs: Reference[], scope: string, branch: string | null) {
  const current = head === sha && branch ? "refs/heads/" + branch : null;
  function rank(ref: Reference) {
    if (ref.name === scope) return 0;
    if (ref.symbolic) return 4;
    return ref.kind === "local" ? 1 : ref.kind === "remote" ? 2 : 3;
  }

  // The host has already grouped refs by peeled commit for this row. The
  // checked-out branch is represented once, without hiding its picker entry.
  const sorted = refs.filter(ref => ref.name !== current)
    .sort((a, b) => rank(a) - rank(b) || compareRefNames(a, b));
  const badges = sorted.map(ref => ({
    kind: ref.kind, label: refLabel(ref) + (ref.symbolic ? " → " + ref.symbolic : ""),
  }));
  if (head === sha) badges.splice(sorted[0]?.name === scope ? 1 : 0, 0,
    { kind: "head", label: branch ? "HEAD → " + branch : "HEAD" });
  return badges;
}

function cachedOrigin(refs: Reference[]) {
  const alias = refs.find(ref => ref.kind === "remote" && ref.name === "refs/remotes/origin/HEAD");
  const target = refs.find(ref => ref.kind === "remote" && ref.name === alias?.symbolic && ref.tip);
  return target ?? refs.find(ref => ref.kind === "remote" && ref.name === "refs/remotes/origin/main" && ref.tip);
}

type RefRelation = "Same tip" | "Ancestor" | "Outside" | "Unknown" | "No commit";

// The graph is a bounded window of one native snapshot. The parent of
// its last row proves an edge even when the parent's own row is missing.
// Only a complete walk to roots can exclude a tip from the base.
function referenceEvidence(rows: readonly Commit[], base: string | null, shallow: boolean) {
  const parents = new Map(rows.map(row => [row.sha, row.parents]));
  const visited = new Set<string>();
  const pending = base ? [base] : [];
  let complete = !!base && !shallow;
  while (pending.length) {
    const sha = pending.pop()!;
    if (visited.has(sha)) continue;
    visited.add(sha);
    const edges = parents.get(sha);
    if (!edges) complete = false;
    else for (const parent of edges) pending.push(parent);
  }
  return (tip: string | null): RefRelation => {
    if (!tip) return "No commit";
    if (tip === base) return "Same tip";
    if (visited.has(tip)) return "Ancestor";
    return complete ? "Outside" : "Unknown";
  };
}

type RefColumn = "name" | "committed" | "subject" | "relation";
type RefOrder = { column: RefColumn; descending: boolean };

function refCommitTime(timestamp: number | null) {
  const date = new Date((timestamp ?? NaN) * 1000);
  if (!Number.isFinite(date.valueOf())) return "—";
  return date.toISOString().slice(0, -5).replace("T", " ");
}

function refCatalog(refs: Reference[], relation = referenceEvidence([], null, false),
                    order: RefOrder = { column: "committed", descending: true }) {
  const ranks: Record<RefRelation, number> = {
    "Same tip": 0, "Ancestor": 1, "Outside": 2, "Unknown": 3, "No commit": 4,
  };
  return refs.map(ref => {
    const subject = ref.subject.includes("://") ?
      ref.subject.replace(/\S+/g, word => word.includes("://") ? "[URL]" : word) : ref.subject;
    const stamp = refCommitTime(ref.timestamp);
    const key = logSearchKey([ref.name, ref.symbolic, subject, ref.object, ref.tip, stamp].join("\n"));
    const status = relation(ref.tip);
    let value: string | number | null;
    switch (order.column) {
      case "committed": value = stamp === "—" ? null : ref.timestamp; break;
      case "name": value = logSearchKey(ref.name.replace(/^refs\/(heads|tags|remotes)\//, "")); break;
      case "subject": value = subject ? logSearchKey(subject) : null; break;
      case "relation": value = ranks[status]; break;
    }
    return { ref, subject, stamp, key, status, value };
  }).sort((a, b) => {
    // A missing date or subject stays at the end in either direction.
    if (a.value !== b.value) {
      if (a.value === null) return 1;
      if (b.value === null) return -1;
      return (a.value < b.value ? -1 : 1) * (order.descending ? -1 : 1);
    }
    return Number(!!a.ref.symbolic) - Number(!!b.ref.symbolic) || compareRefNames(a.ref, b.ref);
  });
}

function matchingRefs(catalog: ReturnType<typeof refCatalog>, query: string, kind: string, at: string | null) {
  const key = logSearchKey(query.trim());
  return catalog.filter(({ ref, key: text }) => (!kind || ref.kind === kind) &&
    (!at || ref.tip === at) && text.includes(key));
}

function refPickerNode<T extends keyof HTMLElementTagNameMap>(tag: T, id = "", label = "") {
  const node = document.createElement(tag);
  if (id) node.id = id;
  node.textContent = label;
  return node;
}

class RefPicker {
  private readonly scope = ui<HTMLSelectElement>("scope");
  private readonly browse = refPickerNode("button", "browse-refs", "Branches & Tags…");
  private readonly dialog = refPickerNode("dialog", "ref-picker");
  private readonly context = refPickerNode("div", "ref-context");
  private readonly search = refPickerNode("input", "ref-search");
  private readonly kind = refPickerNode("select", "ref-kind");
  private readonly at = refPickerNode("input", "ref-at");
  private readonly count = refPickerNode("span", "ref-count");
  private readonly base = refPickerNode("span", "ref-base");
  private readonly useBase = refPickerNode("button", "ref-use-base", "Set as base");
  private readonly resetBase = refPickerNode("button", "ref-reset-base", "Use HEAD");
  private readonly headers = refPickerNode("div", "ref-headers");
  private readonly buttons = new Map<RefColumn, HTMLButtonElement>();
  private order: RefOrder = { column: "committed", descending: true };
  private baseRef: Reference | null = null;
  private readonly list = refPickerNode("div", "ref-list");
  private readonly space = refPickerNode("div", "ref-space");
  private readonly detail = refPickerNode("div", "ref-evidence");
  private readonly go = refPickerNode("button", "ref-open", "Open Log");
  private readonly quick = refPickerNode("button", "ref-quick");
  private readonly ime = new SearchImeGuard();
  private composing = false;
  private readonly height = 31;
  private catalog: ReturnType<typeof refCatalog> = [];
  private matches: ReturnType<typeof refCatalog> = [];
  private active = -1;
  private revision = -1;
  private previousFocus: HTMLElement | null = null;
  private commit: string | null = null;

  constructor(private readonly log: LogHistory) {
    this.browse.disabled = true;
    this.browse.title = "Browse local branches, remote-tracking refs and tags (⌘Shift+B or Ctrl+Shift+B)";
    this.browse.setAttribute("aria-keyshortcuts", "Meta+Shift+B Control+Shift+B");
    this.browse.setAttribute("aria-haspopup", "dialog");
    this.browse.onclick = () => this.open();
    this.scope.after(this.browse);
    document.addEventListener("keydown", event => {
      if (event.defaultPrevented || event.repeat || event.isComposing || event.keyCode === 229 ||
          event.key === "Process" || event.altKey || !event.shiftKey || event.metaKey === event.ctrlKey ||
          !(event.code === "KeyB" || event.key.toLowerCase() === "b") ||
          (event.target instanceof Element && event.target.closest("input, textarea, select, [contenteditable]")) ||
          !this.ready() || document.querySelector("dialog[open]:not([data-space])")) return;
      event.preventDefault();
      this.open();
    });

    const title = refPickerNode("h2", "ref-title", "Branches & Tags");
    this.dialog.setAttribute("aria-labelledby", title.id);
    const tools = refPickerNode("div", "ref-tools");
    this.search.type = "search";
    this.search.maxLength = 256;
    this.search.autocomplete = "off";
    this.search.spellcheck = false;
    this.search.placeholder = "Find a name, subject, UTC date or ID";
    this.search.setAttribute("aria-label", this.search.placeholder);
    this.search.setAttribute("aria-controls", this.list.id);
    this.kind.setAttribute("aria-label", "Reference type");
    for (const [value, label] of [["", "All refs"], ["local", "Local"], ["remote", "Remote-tracking"], ["tag", "Tags"]]) {
      this.kind.add(new Option(label, value));
    }
    this.kind.onchange = () => this.filter();
    const at = refPickerNode("label");
    this.at.type = "checkbox";
    this.at.onchange = () => this.filter();
    at.append(this.at, "At selected commit");
    this.count.setAttribute("role", "status");
    this.useBase.title = "Compare tips to this exact commit without opening a log";
    this.resetBase.title = "Compare tips to the checkout HEAD at log load";
    tools.append(this.search, this.kind, at);
    const compare = refPickerNode("div", "ref-compare");
    compare.append(this.base, this.useBase, this.resetBase);
    this.useBase.onclick = () => {
      const ref = this.matches[this.active]?.ref;
      if (ref?.tip) this.compare(ref);
    };
    this.resetBase.onclick = () => this.compare(null);
    this.headers.append(refPickerNode("span", "", "Type"), this.sortButton("name", "Name"),
      refPickerNode("span", "", "Tip SHA"), this.sortButton("committed", "Committed (UTC)"),
      this.sortButton("relation", "Vs base"), this.sortButton("subject", "Subject"));
    this.list.setAttribute("role", "listbox");
    this.list.tabIndex = 0;
    this.list.append(this.space);
    this.list.onscroll = () => this.paint();
    window.addEventListener("resize", () => { if (this.dialog.open) this.paint(); });
    const footer = refPickerNode("div", "ref-actions");
    const close = refPickerNode("button", "ref-close", "Cancel");
    close.onclick = () => this.close();
    this.go.onclick = () => this.navigate(this.matches[this.active]?.ref);
    footer.append(this.quick, close, this.go);
    const hint = refPickerNode("p", "", "Refs at log load · Compare using loaded parents only. Open Log reads by name without checkout or fetch.");
    this.dialog.append(title, this.count, this.context, tools, compare, this.headers, this.list, this.detail, hint, footer);
    document.body.append(this.dialog);
    this.dialog.oncancel = event => {
      event.preventDefault();
      if (!this.composing && !this.ime.pending && document.activeElement !== this.search) this.close();
    };
    this.dialog.addEventListener("keydown", event => this.key(event), true);
    this.search.addEventListener("compositionstart", () => { this.composing = true; this.ime.start(); });
    this.search.addEventListener("compositionend", () => {
      this.composing = false;
      if (this.dialog.open) this.filter();
    });
    this.search.oninput = event => {
      this.ime.input();
      if (!this.composing && !(event as InputEvent).isComposing) this.filter();
    };
    this.search.onkeyup = event => this.ime.keyUp(event, this.composing);
    const end = () => {
      if (this.composing && this.dialog.open) this.filter();
      this.composing = false;
      this.ime.reset();
    };
    this.search.onblur = end;
    window.addEventListener("blur", end);
  }

  private sortButton(column: RefColumn, label: string) {
    const button = refPickerNode("button", "ref-sort-" + column, label);
    button.setAttribute("aria-controls", this.list.id);
    button.onclick = () => {
      if (!this.current()) return;
      this.order = { column, descending: this.order.column === column ? !this.order.descending : column === "committed" };
      this.rebuild();
    };
    this.buttons.set(column, button);
    return button;
  }

  private current() {
    return this.dialog.open && this.ready() && this.revision === this.log.revision &&
      !this.composing && !this.ime.pending;
  }

  private compare(ref: Reference | null) {
    if (!this.current() || (ref && !this.log.refs.includes(ref))) return;
    this.baseRef = ref;
    this.rebuild();
    // Both comparison buttons can disable themselves after activation.
    this.list.focus({ preventScroll: true });
  }

  private rebuild(preferred?: string) {
    const h = this.log;
    const base = this.baseRef?.tip ?? h.head;
    const name = this.baseRef?.name ?? "HEAD";
    describe(this.base, "Base · " + name + " · " + (base ?? "No commit"));
    this.resetBase.disabled = !this.baseRef;
    const relation = referenceEvidence(h.rows, base, h.shallow);
    this.catalog = refCatalog(h.refs, relation, this.order);
    const direction = this.order.descending ? "descending" : "ascending";
    for (const [column, button] of this.buttons) {
      const active = this.order.column === column;
      button.dataset.direction = active ? direction : "";
      const next = active ? !this.order.descending : column === "committed";
      button.title = "Sort " + (next ? "descending" : "ascending");
      button.setAttribute("aria-label", button.textContent + (active ? ", " + direction : "") + ". " + button.title);
    }
    const sorted = this.buttons.get(this.order.column)!.textContent;
    this.list.setAttribute("aria-label", "Local refs by " + sorted + ", " + direction);
    this.filter(preferred);
  }

  private ready() {
    return !!this.log.repo?.available && !!this.log.snapshot && !this.log.busy && !this.log.error &&
      !this.scope.disabled && !this.scope.closest("[hidden],[inert]") && this.scope.value === this.log.scope;
  }

  refresh() {
    this.browse.disabled = !this.log.snapshot || this.log.busy || !!this.log.error || this.scope.disabled;
    if (this.dialog.open && (!this.ready() || this.revision !== this.log.revision)) this.close();
  }

  private open() {
    if (!this.ready() || document.querySelector("dialog[open]:not([data-space])")) return;
    const h = this.log;
    this.revision = h.revision;
    this.baseRef = null;
    this.commit = h.selected.size === 1 && h.rows[h.active] ? h.rows[h.active].sha : null;
    this.at.disabled = !this.commit;
    this.at.checked = false;
    this.at.title = this.commit ?? "Select one commit in the log first.";
    this.kind.value = this.search.value = "";
    const branch = h.branch || (h.head ? "Detached" : "Unborn");
    describe(this.context, "Checkout · " + branch + "   /   Viewing · " + h.scope);
    const remote = cachedOrigin(h.refs);
    this.quick.hidden = !remote || remote.name === h.scope || remote.tip === h.head;
    if (remote) {
      this.quick.textContent = "View cached " + refLabel(remote);
      this.quick.title = refDescription(remote);
      this.quick.onclick = () => this.navigate(remote);
    }
    this.previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    this.dialog.showModal();
    this.rebuild(h.scope === "HEAD" && h.branch ? "refs/heads/" + h.branch : h.scope);
    this.search.focus({ preventScroll: true });
  }

  private close() {
    this.dialog.close();
    if (this.ready() && this.previousFocus?.isConnected) this.previousFocus.focus({ preventScroll: true });
    this.previousFocus = null;
    this.ime.reset();
    this.composing = false;
    this.baseRef = null;
    this.base.textContent = this.base.title = "";
    this.catalog = this.matches = [];
    this.active = -1;
    this.quick.onclick = null;
    this.space.replaceChildren();
    this.detail.replaceChildren();
  }

  private navigate(ref?: Reference) {
    if (!this.dialog.open || this.composing || this.ime.pending || !ref?.tip || !this.log.refs.includes(ref)) return;
    if (!this.ready() || this.revision !== this.log.revision) { this.close(); return; }
    // The existing scope selector is the only navigation route. Never
    // substitute a similar spelling or dispatch search text to the host.
    const option = [...this.scope.options].find(item => item.value === ref.name && !item.disabled);
    if (!option) return;
    this.close();
    if (this.log.scope === ref.name || !this.ready() || this.revision !== this.log.revision ||
        this.scope.options[option.index] !== option || option.value !== ref.name || option.disabled) return;
    this.scope.selectedIndex = option.index;
    this.scope.dispatchEvent(new Event("change", { bubbles: true }));
  }

  private filter(preferred = this.matches[this.active]?.ref.name) {
    this.matches = matchingRefs(this.catalog, this.search.value, this.kind.value, this.at.checked ? this.commit : null);
    this.count.textContent = this.matches.length + " of " + this.catalog.length + " refs";
    this.space.replaceChildren();
    this.space.style.height = this.matches.length * this.height + "px";
    const index = this.matches.findIndex(item => item.ref.name === preferred);
    this.select(index < 0 && this.matches.length ? 0 : index);
  }

  private select(index: number) {
    this.active = index;
    const entry = this.matches[index];
    const ref = entry?.ref;
    this.go.disabled = !ref?.tip;
    this.useBase.disabled = !ref?.tip || this.baseRef === ref;
    if (!ref) {
      this.detail.textContent = this.kind.value === "remote" && !this.catalog.some(item => item.ref.kind === "remote") ?
        "No remote-tracking refs are cached locally." : "No matching refs. Change the search or filter.";
    } else {
      const tip = ref.tip ? "Commit  " + ref.tip : "No local commit. This reference cannot open a log.";
      const kind = ref.kind === "tag" && ref.tip && ref.tip !== ref.object ? "Annotated tag" : "Object";
      this.detail.textContent = ref.name + (ref.symbolic ? " → " + ref.symbolic : "") + "\n" +
        kind + "  " + ref.object + "\n" + tip;
      const meaning: Record<RefRelation, string> = {
        "Same tip": "Same commit as the base.",
        "Ancestor": "A parent path from the base reaches this commit.",
        "Outside": "The base history was fully traced and does not contain this commit.",
        "Unknown": "The loaded history cannot establish this relationship.",
        "No commit": "This reference has no commit to compare.",
      };
      this.detail.textContent += "\n" + meaning[entry.status] + (entry.subject ? "  " + entry.subject : "");
      this.detail.scrollTop = 0;
    }
    const top = Math.max(index, 0) * this.height;
    if (top < this.list.scrollTop) this.list.scrollTop = top;
    else if (top + this.height > this.list.scrollTop + this.list.clientHeight) {
      this.list.scrollTop = top + this.height - this.list.clientHeight;
    }
    // Keep the clicked row mounted between mouse-downs of a double-click.
    if (ref && this.space.children.length && this.space.querySelector("#ref-row-" + index)) {
      for (const row of this.space.querySelectorAll("[role=option]")) {
        row.setAttribute("aria-selected", String(row.id === "ref-row-" + index));
      }
      this.list.setAttribute("aria-activedescendant", "ref-row-" + index);
    } else this.paint();
  }

  private paint() {
    // Keep a large catalog cheap to filter even at the native 4,096-ref cap.
    this.headers.style.width = this.list.clientWidth + "px";
    const first = Math.max(0, Math.floor(this.list.scrollTop / this.height) - 2);
    const end = Math.min(this.matches.length, Math.ceil((this.list.scrollTop + this.list.clientHeight) / this.height) + 2);
    const rows = document.createDocumentFragment();
    this.list.removeAttribute("aria-activedescendant");
    for (let i = first; i < end; i++) {
      const { ref, subject, stamp, status } = this.matches[i];
      const row = refPickerNode("div", "ref-row-" + i);
      row.style.top = i * this.height + "px";
      row.setAttribute("role", "option");
      row.setAttribute("aria-setsize", String(this.matches.length));
      row.setAttribute("aria-posinset", String(i + 1));
      row.setAttribute("aria-selected", String(i === this.active));
      if (i === this.active) this.list.setAttribute("aria-activedescendant", row.id);
      const current = this.log.branch && ref.name === "refs/heads/" + this.log.branch;
      const type = ref.kind === "local" ? "Local" : ref.kind === "tag" ? "Tag" : "Remote";
      const label = type + (current ? " · HEAD" : ref.symbolic ? " · Alias" : !ref.tip ? " · No commit" : "");
      row.append(refPickerNode("span", "", label), refPickerNode("bdi", "", refLabel(ref)),
        refPickerNode("code", "", ref.tip?.slice(0, 10) ?? "—"), refPickerNode("span", "", stamp),
        refPickerNode("span", "", status), refPickerNode("bdi", "", subject));
      row.title = refDescription(ref) + "\n" + stamp + (stamp === "—" ? "" : " UTC") + " · " + status + "\n" + subject;
      row.onclick = () => {
        if (this.matches[i]?.ref !== ref) return;
        this.list.focus({ preventScroll: true });
        this.select(i);
      };
      row.ondblclick = () => {
        if (i === this.active && this.matches[i]?.ref === ref) this.navigate(ref);
      };
      rows.append(row);
    }
    this.space.replaceChildren(rows);
  }

  private key(event: KeyboardEvent) {
    if (event.defaultPrevented || event.altKey) return;
    const input = event.target === this.search;
    if ((event.ctrlKey || event.metaKey) && !event.shiftKey && event.code === "KeyF") {
      event.preventDefault();
      if (!this.composing && !this.ime.pending && !event.isComposing && event.keyCode !== 229) this.search.focus();
      return;
    }
    if (input) {
      if (this.ime.pending && (event.key === "ArrowDown" || event.key === "ArrowUp")) return;
      const handling = this.ime.keyDown(event, this.composing);
      if (handling === "native") return;
      if (handling === "consume") { event.preventDefault(); return; }
    }
    if (event.ctrlKey || event.metaKey || event.shiftKey || this.composing ||
        event.keyCode === 229 || event.key === "Process" || event.isComposing) return;
    if (!input && event.target !== this.list) return;
    if (event.key === "Escape") {
      event.preventDefault();
      this.close();
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (!event.repeat) this.navigate(this.matches[this.active]?.ref);
    } else if (this.matches.length) {
      const last = this.matches.length - 1;
      const page = Math.max(1, Math.floor(this.list.clientHeight / this.height));
      const moves: Record<string, number> = {ArrowDown: this.active + 1, ArrowUp: this.active - 1};
      if (!input) Object.assign(moves, {Home: 0, End: last, PageDown: this.active + page, PageUp: this.active - page});
      if (typeof moves[event.key] === "number") {
        event.preventDefault();
        this.select(Math.min(last, Math.max(0, moves[event.key])));
      }
    }
  }
}
