// This role has no normal Workspace entries. Paths and SHAs are display
// values only. Review and continuation spend different native tickets.
type PrimaryDirection = "first" | "previous" | "next" | "oldest";
type PrimaryAction =
  | { kind: "list" | "pick" }
  | { kind: "register"; token: string }
  | { kind: "open"; id: number }
  | { kind: "page"; ticket: string; direction: PrimaryDirection };

interface PrimaryItem {
  id: number;
  name: string;
  path: string;
  branch: string;
  head: string;
  warnings: string[];
}

interface PrimaryResult {
  saved: PrimaryItem[];
  review: { item: PrimaryItem; token: string } | null;
  log: {
    item: PrimaryItem;
    ticket: string;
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
  for (const name of item.warnings) {
    summary.append(managerNode("div", "mgr-review primary-warning", "Linked worktree unavailable · " + name));
  }
  return summary;
}

class PrimaryLogs {
  private readonly root = ui("manager");
  private state: PrimaryResult = { saved: [], review: null, log: null };
  private generation = 0;
  private pending?: PrimaryAction["kind"] | "dismiss";
  private loaded = false;
  private error = "";
  settled = Promise.resolve();

  constructor(private revision: number) {
    document.querySelector("main")!.hidden = true;
    ui("mode").textContent = "Main checkout practice";
    document.querySelector("footer")!.replaceChildren(
      managerNode("span", "", "Git read-only"), managerNode("span", "", "Working status unavailable"),
      managerNode("span", "", "No Work Target or draft"));
    this.root.classList.add("primary-logs");
    this.root.hidden = false;
    this.run({ kind: "list" });
  }

  private run(action: PrimaryAction | "dismiss") {
    if (action === "dismiss") {
      // Once an explicit registration is submitted, wait for the save result.
      if (this.pending === "dismiss" || this.pending === "register" ||
          (!this.pending && !this.state.review)) return;
    } else if (this.pending) return;
    const generation = ++this.generation;
    this.pending = action === "dismiss" ? "dismiss" : action.kind;
    this.error = "";
    this.state = { saved: this.state.saved, review: null, log: null };
    this.render();
    this.settled = this.request(action, generation);
  }

  private async request(action: PrimaryAction | "dismiss", generation: number) {
    try {
      if (action === "dismiss") {
        await window.sg.dismiss();
      } else {
        const reply = await window.sg.organize(this.revision, { kind: "primary", action });
        if (generation !== this.generation) return;
        if (!reply.primary || reply.proposal || reply.finder) throw Error();
        this.revision = reply.workspace.revision;
        this.state = reply.primary;
        this.loaded = true;
      }
    } catch (error) {
      if (generation !== this.generation) return;
      this.error = typeof error === "string" && error ? error : "The main checkout is unavailable. Review the folder again.";
    }
    if (generation !== this.generation) return;
    this.pending = undefined;
    this.render();
  }

  private render() {
    const { saved, review, log } = this.state;
    const generation = this.generation;
    const button = (label: string, action: PrimaryAction | "dismiss", id: string) =>
      managerButton(label, () => {
        // A queued click from an old page cannot reuse its review or log ticket.
        if (generation === this.generation) this.run(action);
      }, "", "primary-" + id);
    const tools = managerNode("div", "mgr-actions");
    const status = managerNode("span", "mgr-muted", "Example only · Checks names in the approved parent folder. Linked folders stay closed.");
    status.setAttribute("role", "status");
    tools.append(managerNode("h2", "", "Repo Manager"), status);
    if (this.pending) {
      status.textContent = {
        list: "Loading registrations…", pick: "Checking the main checkout…",
        register: "Saving registration…", open: "Checking HEAD…",
        page: "Reading history…", dismiss: "Canceling…",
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
      open.disabled = !!this.pending || !!review;
      card.append(managerNode("span", "mgr-muted", "Saved snapshot"), open);
      catalog.append(card);
    }
    const panel = managerNode("section", "mgr-panel");
    if (this.error) {
      const failure = managerNode("div", "mgr-alert", this.error);
      failure.setAttribute("role", "alert");
      panel.append(failure);
    } else if (review) {
      const missing = review.item.warnings.length ? "A linked folder is missing. " : "";
      panel.append(managerNode("h2", "", "Review main checkout"), primarySummary(review.item),
        managerNode("p", "mgr-muted", missing + "Only the main checkout will be registered. No linked folder will be registered or repaired."));
    } else if (log) {
      panel.append(managerNode("h2", "", "HEAD · " + log.item.name + " · " + log.item.branch),
        managerNode("div", "mono", log.item.head));
      const paging = managerNode("div", "mgr-actions");
      const range = log.offset + 1 + "–" + (log.offset + log.commits.length);
      const count = managerNode("span", "mgr-muted", "Commits " + range + (log.total === null ? "" : " of " + log.total));
      count.setAttribute("role", "status");
      paging.append(count);
      const controls = new Map<string, HTMLButtonElement>();
      const move = (direction: PrimaryDirection, title: string, key: string, enabled: boolean) => {
        const control = button(title, { kind: "page", ticket: log.ticket, direction }, direction);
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
    } else if (!this.pending) {
      panel.append(managerNode("p", "mgr-note", saved.length ?
        "Choose Open HEAD to check the saved main checkout and read its log." :
        "Use Add Folder to review the example checkout and see which linked worktrees are unavailable."));
    }
    body.append(catalog, panel);
    this.root.replaceChildren(tools, body);
    this.root.onkeydown = event => {
      if (event.key === "Escape" && !event.repeat && !event.isComposing && event.keyCode !== 229) {
        this.root.querySelector<HTMLButtonElement>("#primary-cancel")?.click();
      }
    };
    this.root.querySelector<HTMLElement>(log ? ".primary-list" : "button:enabled")?.focus();
  }
}

async function launchPrimaryLogs(info: AppInfo) {
  if (!info.primary_logs || !info.practice || info.secondary || !info.workspace) throw Error();
  const app = new PrimaryLogs(info.workspace.revision);
  await app.settled;
  if (!info.check) return;

  // Read back the rendered rows. The native fixture oracle checks their
  // exact order independently without collecting paths, names or subjects.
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
  try {
    stage = "role boundaries";
    expect(!info.sample_changes && !info.workspace_changes && !info.workspace_writer &&
      !info.bookmarks && !info.native_signals && !info.fetch_review && !info.patch_export &&
      !info.scan_available && !info.direct_finder && !info.worktree_heads && !info.manager_branches);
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
      expect(root.querySelectorAll(".mgr-panel .primary-warning").length === 1);
      control("#primary-register");
      await click("#primary-cancel");
      expect(!cards().length && !root.querySelector("#primary-register"));
      await click("#primary-pick");
      await click("#primary-register");
    }
    expect(cards().length === 1);
    const head = control(".mgr-side .mono").textContent;
    const branch = control(".mgr-side .mgr-branch").textContent;
    const warnings = root.querySelectorAll(".mgr-side .primary-warning").length;
    expect(head && /^[a-f0-9]{40}$/.test(head) && branch === "main" && warnings === 1);
    const pages: { offset: number; shas: string[] }[] = [];
    function capture(offset: number) {
      const list = control(".primary-list");
      const shas = [...list.querySelectorAll<HTMLTableCellElement>("tbody td.mono")].map(cell => cell.title);
      const count = control(".mgr-panel [role=status]").textContent;
      expect(count?.startsWith("Commits " + (offset + 1) + "–" + (offset + 100)) &&
        shas.length === 100 && (offset || shas[0] === head) && control(".mgr-panel .mono").textContent === head);
      pages.push({ offset, shas });
    }
    await click(".mgr-side button");
    capture(0);
    await click("#primary-next");
    capture(100);
    stage = "keyboard previous";
    const list = control(".primary-list");
    list.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", isComposing: true }));
    expect(root.contains(list));
    list.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft" }));
    await app.settled;
    capture(0);
    await click("#primary-oldest");
    capture(900);
    expect(ui<HTMLButtonElement>("primary-next").disabled);
    await click("#primary-first");
    capture(0);
    await window.sg.report(JSON.stringify({ ok: true, observations: { restart, head, branch, warnings, pages } }));
  } catch {
    await window.sg.report(JSON.stringify({ ok: false, stage }));
  }
}
