// This role has no normal Workspace entries. Paths and SHAs are display
// values only. Review and continuation spend different native tickets.
type PrimaryDirection = "first" | "previous" | "next" | "oldest";
type PrimaryAction =
  | { kind: "list" | "pick" }
  | { kind: "register"; token: string }
  | { kind: "open"; id: number }
  | { kind: "paged"; token: string }
  | { kind: "page"; ticket: string; direction: PrimaryDirection };

interface PrimaryItem {
  id: number;
  name: string;
  path: string;
  branch: string;
  head: string;
  slots: { name: string; locked: boolean }[];
}

interface PrimaryResult {
  saved: PrimaryItem[];
  review: { item: PrimaryItem; token: string } | null;
  offer?: { item: PrimaryItem; token: string; total: number; remainingMs: number } | null;
  log: {
    item: PrimaryItem;
    mode: "indexed" | "paged";
    ticket: string;
    remainingMs: number;
    offset: number;
    total: number | null;
    commits: Commit[];
    more: boolean;
  } | null;
}

function primarySummary(item: PrimaryItem) {
  const summary = managerNode("div", "primary-summary");
  summary.append(managerNode("strong", "", item.name), managerNode("span", "mgr-branch", item.branch),
    managerNode("div", "mgr-path", item.path), managerNode("div", "mono", item.head));
  if (item.slots.length) {
    summary.append(managerNode("span", "mgr-muted primary-slots", "Linked worktrees · Admin names only"));
  }
  for (const slot of item.slots) {
    // An admin record says nothing about the checkout at the other end.
    const status = slot.locked ? "Unverified · Lock marker" : "Unverified";
    summary.append(managerNode("div", "mgr-review primary-warning", slot.name + " · " + status));
  }
  return summary;
}

// Share the read-only display. The role that owns the page also owns
// its ticket, lifetime and continuation protocol.
function primaryPage(panel: HTMLElement, log: NonNullable<PrimaryResult["log"]>,
                     pageButton: (label: string, direction: PrimaryDirection) => HTMLButtonElement,
                     close?: HTMLButtonElement) {
  const paging = managerNode("div", "mgr-actions");
  const range = log.offset + 1 + "–" + (log.offset + log.commits.length);
  const count = managerNode("span", "mgr-muted", "Commits " + range + (log.total === null ? "" : " of " + log.total));
  count.setAttribute("role", "status");
  count.setAttribute("data-mode", log.mode);
  paging.append(count);
  const controls = new Map<string, HTMLButtonElement>();
  const move = (direction: PrimaryDirection, title: string, key: string, enabled: boolean) => {
    const control = pageButton(title, direction);
    control.title = title + " (" + key + ")";
    control.setAttribute("aria-keyshortcuts", key);
    control.disabled = !enabled;
    controls.set(key, control);
    paging.append(control);
  };
  move("first", "Newest", "Home", log.offset > 0);
  move("previous", "Newer", "ArrowLeft", log.offset > 0);
  move("next", "Older", "ArrowRight", log.more);
  move("oldest", "Oldest", "End", log.more);
  if (close) paging.append(close);

  const list = managerNode("div", "mgr-list primary-list");
  list.tabIndex = 0;
  list.setAttribute("role", "region");
  list.setAttribute("aria-label", "HEAD commits. Left and right switch pages. Home and End jump to the newest and oldest page.");
  list.onkeydown = event => {
    if (event.isComposing || event.keyCode === 229 || event.ctrlKey || event.altKey || event.shiftKey) return;
    const key = event.metaKey ? (event.key === "ArrowUp" ? "Home" : event.key === "ArrowDown" ? "End" : "") : event.key;
    const control = controls.get(key);
    if (!control) return;
    event.preventDefault();
    if (!event.repeat) control.click();
  };
  const table = managerNode("table");
  const heading = table.createTHead().insertRow();
  for (const field of ["Subject", "Author", "Commit", "Committed"]) heading.append(managerNode("th", "", field));
  const rows = table.createTBody();
  for (const commit of log.commits) {
    const row = rows.insertRow();
    const text = [commit.subject || "(no subject)", commit.author, commit.sha, commit.date];
    for (const value of text) describe(row.insertCell(), value);
    row.cells[2].textContent = commit.sha.slice(0, 12);
    row.cells[2].className = "mono";
    row.cells[3].title = commit.committed_at;
  }
  list.append(table);
  panel.append(paging, list, managerNode("span", "mgr-muted", "← Newer · → Older · Home Newest · End Oldest"));
}

class PrimaryLogs {
  private readonly root = ui("manager");
  private state: PrimaryResult = { saved: [], review: null, log: null };
  private generation = 0;
  private pending?: PrimaryAction["kind"] | "dismiss";
  private loaded = false;
  private error = "";
  private lifetime?: { elapsed: () => number; until: number };
  private timer?: number;
  settled = Promise.resolve();

  constructor(private revision: number, private readonly large = false) {
    document.querySelector("main")!.hidden = true;
    ui("mode").textContent = "Main checkout practice";
    document.querySelector("footer")!.replaceChildren(
      managerNode("span", "", "Git read-only"), managerNode("span", "", "Working status unavailable"),
      managerNode("span", "", "No Work Target or draft"));
    this.root.classList.add("primary-logs");
    this.root.hidden = false;
    // A suspended webview may resume before its deferred timer runs.
    document.addEventListener("visibilitychange", this.checkExpiry);
    window.addEventListener("pageshow", this.checkExpiry);
    this.run({ kind: "list" });
  }

  get remainingMs() {
    return this.lifetime ? this.lifetime.until - this.lifetime.elapsed() : 0;
  }

  private clearExpiry() {
    window.clearTimeout(this.timer);
    this.lifetime = undefined;
  }

  private checkExpiry = () => {
    if (!this.lifetime) return false;
    window.clearTimeout(this.timer);
    const ms = this.remainingMs;
    if (!(ms > 0)) {
      this.run("dismiss", "History expired. Choose Open HEAD to verify it again.");
      return true;
    }
    this.timer = window.setTimeout(this.checkExpiry, ms);
    return false;
  };

  private run(action: PrimaryAction | "dismiss", notice = "") {
    if (action === "dismiss") {
      // Once an explicit registration is submitted, wait for the save result.
      if (this.pending === "dismiss" || this.pending === "register" ||
          (!this.pending && !this.state.review && !this.state.offer && !this.state.log)) return;
    } else if (this.pending) return;
    // Waiting at the offer and checking the first page share one native deadline.
    const continuing = action !== "dismiss" && (action.kind === "paged" || action.kind === "page");
    if (continuing && (!this.lifetime || this.checkExpiry())) return;
    const generation = ++this.generation;
    this.pending = action === "dismiss" ? "dismiss" : action.kind;
    if (!continuing) this.clearExpiry();
    this.error = notice;
    this.state = { saved: this.state.saved, review: null, log: null };
    this.render(!notice);
    this.settled = this.request(action, generation);
  }

  private matchesRead(action: PrimaryAction, { offer, log, review }: PrimaryResult) {
    // Only a verified size offer can invite a slower read. A failed Open
    // or a page error cannot silently change how history is verified.
    if (!offer && !log) return action.kind !== "open" && action.kind !== "paged" && action.kind !== "page";
    const saved = this.state.saved[0];
    const item = offer?.item ?? log?.item;
    if (review || !item || !saved || item.id !== saved.id || item.path !== saved.path ||
        item.head !== saved.head || item.branch !== saved.branch) return false;
    if (offer) {
      return !log && this.large && action.kind === "open" && action.id === 0 && item.id === action.id &&
        typeof offer.token === "string" && !!offer.token && Number.isSafeInteger(offer.total) && offer.total > 10_000;
    }
    if (!log || log.mode !== (this.large ? "paged" : "indexed")) return false;
    if (action.kind === "page") return true;
    return log.offset === 0 && (this.large ? action.kind === "paged" : action.kind === "open" && action.id === item.id);
  }

  private async request(action: PrimaryAction | "dismiss", generation: number): Promise<void> {
    try {
      if (action === "dismiss") {
        await window.sg.dismiss();
      } else {
        // Charge even the round trip against the display budget. A new page
        // can shorten the first deadline but never restart the five minutes.
        const elapsed = this.lifetime?.elapsed ?? bookmarkTimer();
        const started = elapsed();
        const reply = await window.sg.organize(this.revision, { kind: "primary", action });
        if (generation !== this.generation) return;
        if (!reply.primary || reply.proposal || reply.finder || !this.matchesRead(action, reply.primary)) throw Error();
        const timed = reply.primary.offer ?? reply.primary.log;
        if (timed) {
          const ms = timed.remainingMs;
          if (!Number.isInteger(ms) || ms <= 0 || ms > 300_000) {
            this.run("dismiss", "Cannot verify the history lifetime. Choose Open HEAD to retry.");
            return this.settled;
          }
          this.lifetime = { elapsed, until: Math.min(this.lifetime?.until ?? Infinity, started + ms) };
          if (this.checkExpiry()) return this.settled;
        }
        this.revision = reply.workspace.revision;
        this.state = reply.primary;
        this.loaded = true;
      }
    } catch (error) {
      if (generation !== this.generation) return;
      this.clearExpiry();
      this.error = typeof error === "string" && error ? error : "The main checkout is unavailable. Review the folder again.";
    }
    if (generation !== this.generation) return;
    this.pending = undefined;
    this.render(!this.error);
  }

  private render(focus: boolean) {
    const { saved, review, offer, log } = this.state;
    const generation = this.generation;
    const button = (label: string, action: PrimaryAction | "dismiss", id: string) =>
      managerButton(label, () => {
        // A queued click from an old page cannot reuse its review or log ticket.
        if (generation === this.generation) this.run(action);
      }, "", "primary-" + id);
    const tools = managerNode("div", "mgr-actions");
    const status = managerNode("span", "mgr-muted", "Example only · Checked-out HEAD only · No linked folders or Fetch");
    status.setAttribute("role", "status");
    tools.append(managerNode("h2", "", "Repo Manager"), status);
    if (this.pending) {
      status.textContent = {
        list: "Loading registrations…", pick: "Checking the main checkout…",
        register: "Saving registration…", open: "Checking HEAD…",
        paged: "Copying and verifying objects for this page…",
        page: this.large ? "Copying and verifying objects for this page…" : "Reading history…", dismiss: "Canceling…",
      }[this.pending];
      if (this.pending !== "register" && this.pending !== "dismiss") tools.append(button("Cancel", "dismiss", "cancel"));
    } else if (review) {
      tools.append(button("Cancel", "dismiss", "cancel"),
        button("Register Main Only", { kind: "register", token: review.token }, "register"));
    } else if (!this.loaded) {
      tools.append(button("Reload Catalog", { kind: "list" }, "reload"));
    } else if (!saved.length) {
      // The synthetic profile holds exactly one main checkout.
      tools.append(button("Add Folder…", { kind: "pick" }, "pick"));
    }

    const body = managerNode("div", "mgr-body");
    const catalog = managerNode("aside", "mgr-side");
    catalog.append(managerNode("h2", "", "Registered main checkouts"));
    if (!saved.length && this.loaded) catalog.append(managerNode("span", "mgr-muted", "No saved checkouts."));
    for (const item of saved) {
      const card = primarySummary(item);
      const open = button("Open HEAD", { kind: "open", id: item.id }, "open-" + item.id);
      if (log?.item.id === item.id) open.setAttribute("aria-current", "true");
      open.disabled = !!this.pending || !!review || !!offer;
      card.append(managerNode("span", "mgr-muted", "Saved snapshot"), open);
      catalog.append(card);
    }
    const panel = managerNode("section", "mgr-panel");
    if (this.error) {
      const failure = managerNode("div", "mgr-alert", this.error);
      failure.setAttribute("role", "alert");
      panel.append(failure, managerNode("p", "mgr-muted",
        "Object stores over 128 MiB cannot be opened, even one page at a time. " +
        (saved.length ? "Choose Open HEAD to verify the checkout again." : "Review the example again to retry.")));
    } else if (review) {
      panel.append(managerNode("h2", "", "Review main checkout"), primarySummary(review.item),
        managerNode("p", "mgr-muted", "Registering the main checkout grants no access to linked folders. " +
          "A lock marker can protect a worktree on an offline drive."));
    } else if (offer) {
      const title = managerNode("h2", "", "Over 10,000 commits");
      title.setAttribute("role", "status");
      const choices = managerNode("div", "mgr-actions");
      choices.append(button("Cancel", "dismiss", "cancel"),
        button("Read 100 at a time", { kind: "paged", token: offer.token }, "paged"));
      panel.append(title,
        managerNode("div", "", offer.item.branch + " · " + offer.total.toLocaleString("en-US") + " commits"),
        managerNode("div", "mono", offer.item.head),
        managerNode("p", "mgr-muted", "Each page copies and verifies the full object store again. " +
          "This is slower and saves no history rows. The 128 MiB limit still applies."), choices);
    } else if (log) {
      panel.append(managerNode("h2", "", "HEAD · " + log.item.name + " · " + log.item.branch),
        managerNode("div", "mono", log.item.head),
        managerNode("span", "mgr-muted primary-read-mode",
          log.mode === "paged" ? "Full verification on every page · No saved rows" : "Verified in-memory index"));
      primaryPage(panel, log,
        (label, direction) => button(label, { kind: "page", ticket: log.ticket, direction }, direction),
        button("Close History", "dismiss", "close"));
    } else if (!this.pending) {
      panel.append(managerNode("p", "mgr-note", saved.length ?
        "Choose Open HEAD to check the saved main checkout and read its log." :
        "Choose Add Folder to review the example main checkout and its linked worktree records."),
        managerNode("p", "mgr-note", "Verification includes local branches, remote-tracking refs and tags. " +
          "Only the checked-out HEAD can be opened."));
    }
    body.append(catalog, panel);
    const localFocus = !document.activeElement || document.activeElement === document.body ||
      this.root.contains(document.activeElement);
    this.root.replaceChildren(tools, body);
    this.root.onkeydown = event => {
      if (event.key === "Escape" && !event.repeat && !event.isComposing && event.keyCode !== 229) {
        this.root.querySelector<HTMLButtonElement>("#primary-cancel, #primary-close")?.click();
      }
    };
    if (focus && localFocus && !document.hidden) {
      this.root.querySelector<HTMLElement>(log ? ".primary-list" : "button:enabled")?.focus();
    }
  }
}

async function launchPrimaryLogs(info: AppInfo) {
  if (!info.primary_logs || !info.practice || info.secondary || !info.workspace) throw Error();
  if (info.sample_changes || info.workspace_changes || info.workspace_candidate || info.workspace_writer ||
      info.sealed_changes || info.sealed_restart || info.bookmarks || info.native_signals || info.fetch_review ||
      info.fetch_example || info.patch_export || info.selected_files || info.selected_example || info.file_statistics ||
      info.scan_available || info.direct_finder || info.worktree_heads || info.manager_branches) throw Error();
  const app = new PrimaryLogs(info.workspace.revision, info.primary_large);
  await app.settled;
  if (!info.check) return;

  // Read back the rendered rows. The native fixture oracle checks their
  // exact order independently without collecting paths, names or subjects.
  const elapsedMs: number[] = [];
  const measure = async (...selectors: string[]) => {
    const start = performance.now();
    for (const selector of selectors) await click(selector);
    elapsedMs.push(Math.round(performance.now() - start));
  };
  let stage = "list";
  function expect(ok: unknown): asserts ok {
    if (!ok) throw Error();
  }
  const root = ui("manager");
  function control(selector: string) {
    const element = root.querySelector<HTMLElement>(selector);
    expect(element && !element.matches(":disabled") && !element.closest("[hidden],[inert]"));
    return element;
  }
  async function click(selector: string) {
    stage = selector;
    control(selector).click();
    await app.settled;
    expect(!root.querySelector(".mgr-alert"));
  }
  function checkSlots(side: string) {
    const card = control(side + " .primary-summary");
    const rows = [...card.querySelectorAll(".primary-warning")];
    const expected = [
      "absent · Unverified", "active · Unverified", "offline · Unverified · Lock marker", "opaque · Unverified",
    ];
    expect(rows.length === expected.length && rows.every((row, i) =>
      row instanceof HTMLDivElement && row.textContent === expected[i] && !row.children.length &&
      !row.hasAttribute("tabindex") && !row.onclick && !row.title));
    expect(!/Offline storage|invalid\0slot|\/other\/(offline|opaque)/.test(root.outerHTML));
    return { warnings: rows.length, locked: rows.filter(row => row.textContent?.endsWith(" · Lock marker")).length };
  }
  try {
    stage = "role boundaries";
    expect(!info.repos.length && !info.workspace.entries.length && !info.workspace.tabs.length &&
      !info.workspace.roots.length && info.workspace.target === null && info.workspace.viewing === null);
    const refused = (request: Promise<unknown>) => request.then(() => false, () => true);
    expect(await refused(window.sg.organize(info.workspace.revision, { kind: "verify" })));
    expect(await refused(window.sg.draft({ kind: "open" })));
    expect(await refused(window.sg.changes({ kind: "list" }, new AbortController().signal)));
    stage = "saved primary list";
    const cards = () => root.querySelectorAll(".mgr-side .primary-summary");
    const restart = cards().length > 0;
    expect(!root.querySelector(".mgr-alert") && !root.querySelector(".primary-list"));
    if (!restart) {
      await click("#primary-pick");
      checkSlots(".mgr-panel");
      expect(!root.querySelector(".mgr-panel .primary-summary button"));
      control("#primary-register");
      await click("#primary-cancel");
      expect(!cards().length && !root.querySelector("#primary-register"));
      await click("#primary-pick");
      await click("#primary-register");
    }
    expect(cards().length === 1);
    const head = control(".mgr-side .mono").textContent;
    const branch = control(".mgr-side .mgr-branch").textContent;
    const { warnings, locked } = checkSlots(".mgr-side");
    expect(head && /^[a-f0-9]{40}$/.test(head) && branch === "main" && warnings === 4 && locked === 1);
    expect(root.querySelectorAll(".mgr-side button").length === 1 && control(".mgr-side button").textContent === "Open HEAD");
    const open = [".mgr-side button"];
    if (info.primary_large) {
      await click(".mgr-side button");
      expect(!root.querySelector(".primary-list") && app.remainingMs > 0 && app.remainingMs <= 300_000);
      expect(control(".mgr-panel h2").textContent === "Over 10,000 commits" &&
        control(".mgr-panel").textContent?.includes("10,100 commits") && control(".mgr-panel .mono").textContent === head);
      const oldOffer = control("#primary-paged");
      expect(oldOffer.textContent === "Read 100 at a time");
      await click("#primary-cancel");
      oldOffer.click();
      await app.settled;
      expect(!root.querySelector("#primary-paged, .primary-list, .mgr-alert") && app.remainingMs === 0);
      open.push("#primary-paged");
    }
    const pages: { offset: number; shas: string[] }[] = [];
    let priorLifetime = 300_000;
    function readRows(offset: number) {
      const list = control(".primary-list");
      const ms = app.remainingMs;
      expect(Number.isInteger(ms) && ms > 0 && ms <= priorLifetime);
      priorLifetime = ms;
      expect(control("#primary-close").textContent === "Close History");
      expect(control(".mgr-side button").getAttribute("aria-current") === "true");
      expect(control(".mgr-side .mono").textContent === head && control(".mgr-side .mgr-branch").textContent === branch);
      const shas = [...list.querySelectorAll<HTMLTableCellElement>("tbody td.mono")].map(cell => cell.title);
      const count = control(".mgr-panel [role=status]");
      expect(count.getAttribute("data-mode") === mode &&
        count.textContent?.startsWith("Commits " + (offset + 1) + "–" + (offset + 100)) &&
        shas.length === 100 && (offset || shas[0] === head) && control(".mgr-panel .mono").textContent === head);
      if (!offset && pages.length) expect(shas.every((sha, i) => sha === pages[0].shas[i]));
      return shas;
    }
    function capture(offset: number) {
      pages.push({ offset, shas: readRows(offset) });
    }
    await measure(...open);
    const mode = control(".mgr-panel [role=status]").getAttribute("data-mode");
    expect(mode === (info.primary_large ? "paged" : "indexed"));
    capture(0);
    await measure("#primary-next");
    capture(100);
    stage = "keyboard previous";
    const list = control(".primary-list");
    list.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", isComposing: true }));
    expect(root.contains(list));
    const start = performance.now();
    list.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft" }));
    await app.settled;
    elapsedMs.push(Math.round(performance.now() - start));
    capture(0);
    await measure("#primary-oldest");
    capture(info.primary_large ? 10_000 : 900);
    expect(ui<HTMLButtonElement>("primary-next").disabled);
    await measure("#primary-first");
    capture(0);
    const oldNext = control("#primary-next");
    await click("#primary-close");
    expect(!root.querySelector(".primary-list") && app.remainingMs === 0 &&
      !control(".mgr-side button").hasAttribute("aria-current") && cards().length === 1);
    priorLifetime = 300_000;
    await measure(...open);
    stage = "fresh history after close";
    oldNext.click();
    await app.settled;
    readRows(0);
    await click("#primary-close");
    expect(!root.querySelector(".primary-list") && app.remainingMs === 0);
    await window.sg.report(JSON.stringify({ ok: true, elapsedMs, observations: { restart, head, branch, warnings, locked, pages, mode } }));
  } catch {
    await window.sg.report(JSON.stringify({ ok: false, stage }));
  }
}
