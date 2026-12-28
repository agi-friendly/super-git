// The only source of a commit is an active, granted row. Link names and
// displayed SHAs never travel back as checkout, revision or path authority.
interface LinkRow { offset: number; row: number }
type LinkRequest =
  | { kind: "list"; row: LinkRow | null }
  | { kind: "mark"; revision: number; row: LinkRow }
  | { kind: "clear"; revision: number }
  | { kind: "link"; revision: number; row: LinkRow; name: string }
  | { kind: "add" | "repoint"; revision: number; row: LinkRow; group: string }
  | { kind: "rename"; revision: number; group: string; name: string }
  | { kind: "remove" | "open"; revision: number; group: string; member: string };

interface LinkMember {
  id: string;
  repo: number;
  source: string;
  scope: string;
  sha: string;
  current: boolean;
  here: boolean;
}
interface LinkGroup { id: string; name: string; members: LinkMember[] }
interface LinkReply { revision: number; pending: LinkMember | null; groups: LinkGroup[] }

type LinkSend = (request: LinkRequest, signal: AbortSignal) => Promise<LinkReply>;

function linkNode<K extends keyof HTMLElementTagNameMap>(tag: K, text = "", id = "") {
  const el = document.createElement(tag);
  if (id) el.id = id;
  el.textContent = text;
  return el;
}

function linkButton(text: string, action: () => void, id = "") {
  const button = linkNode("button", text, id);
  button.type = "button";
  button.onclick = action;
  return button;
}

function linkSource(log: LogHistory) {
  const { repo, scope, active, selected, rows, offset } = log;
  const sha = rows[active]?.sha;
  if (log.busy || log.error || !repo || !sha || selected.size !== 1 || !selected.has(sha)) return null;
  const index = offset + active;
  return {
    source: repo.name, repo: repo.id, scope, sha,
    row: { offset: index - index % 100, row: index % 100 },
  };
}

function linkMatches(groups: LinkGroup[], query: string) {
  const key = logSearchKey(query.trim());
  const related = (group: LinkGroup) => Number(group.members.some(member => member.current));
  return groups.filter(group => logSearchKey(group.name).includes(key))
    .sort((a, b) => related(b) - related(a));
}

function linkLabel(item: Pick<LinkMember, "source" | "repo" | "scope" | "sha">) {
  const line = linkNode("div");
  // A label is for display. Equal names need the local catalog slot as well.
  line.append(linkNode("bdi", item.source), linkNode("span", " · #" + item.repo + " · "),
    linkNode("bdi", item.scope), linkNode("code", item.sha));
  return line;
}

class LinkedWork {
  private readonly dialog = linkNode("dialog", "", "links-dialog");
  private readonly alert = linkNode("div", "", "links-alert");
  private readonly body = linkNode("fieldset", "", "links-body");
  private readonly editor = linkNode("section", "", "links-editor");
  private readonly search = linkNode("input", "", "links-search");
  private readonly groups = linkNode("div", "", "links-groups");
  private readonly details = linkNode("section", "", "links-members");
  private readonly trigger = linkButton("Linked Work", () => this.open(), "links-show");
  private readonly dismiss = linkButton("Close", () => this.close(), "links-close");
  private task = Promise.resolve();
  private active?: AbortController;
  private context = "";
  private focused = "";

  constructor(private log: LogHistory, private send: LinkSend, private onOpened: () => Promise<void>) {
    const header = linkNode("div", "", "links-header");
    header.append(linkNode("strong", "Linked Work"), linkNode("span", "Local to this workspace"),
      this.dismiss);
    this.dialog.setAttribute("aria-label", "Linked Work");
    this.alert.setAttribute("role", "alert");
    this.search.type = "search";
    this.search.placeholder = "Search work names";
    this.search.setAttribute("aria-label", "Search work names");
    this.dialog.append(header, this.alert, this.body);
    this.dialog.addEventListener("cancel", event => {
      event.preventDefault();
      this.close();
    });
    this.dialog.addEventListener("keydown", event => event.stopPropagation());
    document.body.append(this.dialog);
    (document.getElementById("revision-controls") || ui("details")).append(this.trigger);
  }

  settled() { return this.task; }

  private selection() {
    return JSON.stringify([this.log.repo?.id, this.log.scope, this.log.snapshot, linkSource(this.log)]);
  }

  refresh() {
    this.trigger.disabled = this.log.busy;
    if (this.dialog.open && this.context !== this.selection()) this.close();
  }

  close() {
    // A local edit or jump may already be durable when its answer reaches
    // this dialog. Only an observational lookup can be abandoned safely.
    if (this.dismiss.disabled) return;
    this.active?.abort();
    this.active = undefined;
    if (this.dialog.open) this.dialog.close();
  }

  open() { this.start(false); }
  mark() { this.start(true); }

  private start(shortcut: boolean) {
    if (this.dialog.open || this.log.busy) return;
    const row = linkSource(this.log)?.row ?? null;
    if (shortcut && !row) return;
    this.context = this.selection();
    this.focused = "";
    this.search.value = "";
    this.body.replaceChildren();
    this.dialog.showModal();
    this.submit({ kind: "list", row }, shortcut);
  }

  private submit(request: LinkRequest, shortcut = false) {
    if (!this.dialog.open || this.active || this.context !== this.selection()) return;
    const controller = new AbortController();
    this.active = controller;
    this.dismiss.disabled = request.kind !== "list";
    this.alert.textContent = "";
    this.body.disabled = true;
    this.dialog.setAttribute("aria-busy", "true");
    const current = () => this.active === controller && this.context === this.selection();
    this.task = (async () => {
      let saved = false;
      let opened = false;
      try {
        let reply = await this.send(request, controller.signal);
        if (request.kind === "open") {
          opened = true;
          this.dismiss.disabled = false;
          this.close();
          await this.onOpened();
          return;
        }
        if (!current()) return;
        // Non-row edits do not receive or infer the current commit. Ask
        // for its native membership again using the original selection.
        if (request.kind === "rename" || request.kind === "clear" || request.kind === "remove") {
          saved = true;
          reply = await this.send({ kind: "list", row: linkSource(this.log)?.row ?? null }, controller.signal);
          if (!current()) return;
        }
        if (shortcut && !reply.pending && request.kind === "list" && request.row) {
          this.dismiss.disabled = true;
          reply = await this.send({ kind: "mark", revision: reply.revision, row: request.row }, controller.signal);
          if (!current()) return;
        }
        if (request.kind === "link") {
          this.search.value = "";
          this.focused = reply.groups[0].id;
        }
        this.body.disabled = false;
        this.render(reply);
        if (shortcut && reply.pending && !reply.pending.current) ui("links-name").focus();
      } catch (error) {
        if (opened) {
          showFailure("Reopen the workspace to verify the linked position.");
        } else if (current()) {
          this.alert.textContent = saved ? "Saved locally. Reopen Linked Work to refresh." :
            typeof error === "string" ? error : "Cannot verify Linked Work. Reopen it to try again.";
        }
      } finally {
        if (this.active === controller) {
          this.active = undefined;
          this.dismiss.disabled = false;
          this.body.disabled = false;
          this.dialog.setAttribute("aria-busy", "false");
        }
      }
    })();
  }

  private render(reply: LinkReply) {
    const { revision, pending } = reply;
    const selected = linkSource(this.log);
    this.editor.replaceChildren(linkNode("strong", "Selected commit"));
    if (selected) this.editor.append(linkLabel(selected));
    else this.editor.append(linkNode("span", "Choose one log row to mark or add it."));
    if (pending) {
      this.editor.append(linkNode("strong", "Marked commit"), linkLabel(pending),
        linkButton("Clear Mark", () => this.submit({ kind: "clear", revision }), "links-clear"));
      if (pending.current) this.editor.append(linkNode("span", "Select another commit to create a link."));
      else if (selected) {
        const name = linkNode("input", "", "links-name");
        name.placeholder = "Name this work";
        name.setAttribute("aria-label", "Name this work");
        this.editor.append(name, linkButton("Create Link", () => {
          this.submit({ kind: "link", revision, row: selected.row, name: name.value });
        }, "links-create"));
      }
    } else if (selected) {
      this.editor.append(linkButton("Mark for Link", () =>
        this.submit({ kind: "mark", revision, row: selected.row }), "links-mark"));
    }
    const browser = linkNode("div", "", "links-browser");
    const side = linkNode("section");
    side.append(this.search, this.groups);
    browser.append(side, this.details);
    this.body.replaceChildren(this.editor, browser);
    this.search.oninput = () => this.browse(reply);
    this.browse(reply);
  }

  private browse(reply: LinkReply) {
    const groups = linkMatches(reply.groups, this.search.value);
    const focused = groups.find(g => g.id === this.focused) ?? groups[0];
    this.details.replaceChildren();
    this.groups.replaceChildren();
    if (!focused) {
      this.groups.textContent = reply.groups.length ? "No matches" : "No saved links yet";
      return;
    }
    this.focused = focused.id;
    for (const group of groups) {
      const select = linkButton("", () => {
        this.focused = group.id;
        this.browse(reply);
        this.groups.querySelector<HTMLElement>('[aria-pressed="true"]')?.focus();
      });
      select.dataset.linkGroup = group.id;
      select.setAttribute("aria-pressed", String(group === focused));
      if (group.members.some(m => m.current)) select.append(linkNode("span", "Related · "));
      select.append(linkNode("bdi", group.name));
      this.groups.append(select);
    }
    this.members(focused, reply.revision);
  }

  private members(item: LinkGroup, revision: number) {
    const group = item.id;
    const selected = linkSource(this.log);
    const title = linkNode("input", "", "links-rename");
    title.value = item.name;
    title.setAttribute("aria-label", "Work name");
    this.details.append(title, linkButton("Rename", () => {
      this.submit({ kind: "rename", revision, group, name: title.value });
    }, "links-save-name"));
    if (selected && !item.members.some(m => m.current)) {
      this.details.append(linkButton("Add Current", () =>
        this.submit({ kind: "add", revision, group, row: selected.row }), "links-add"));
    }
    this.details.append(linkNode("p", "Saved locations are checked when opened. Git stays unchanged."));
    for (const endpoint of item.members) {
      const member = endpoint.id;
      const card = linkNode("article");
      card.dataset.linkRepo = String(endpoint.repo);
      if (endpoint.current) card.append(linkNode("strong", "Selected commit"));
      const open = linkButton("Open Commit", () => this.submit({ kind: "open", group, member, revision }));
      open.dataset.linkOpen = member;
      card.append(linkLabel(endpoint), open);
      if (selected && endpoint.current && !endpoint.here) {
        card.append(linkButton("Use Selected Location", () => {
          this.submit({ kind: "repoint", group, row: selected.row, revision });
        }, "links-repoint"));
      }
      const confirm = linkNode("div");
      card.append(linkButton("Remove…", () => {
        const pair = item.members.length === 2;
        confirm.replaceChildren(linkNode("span", pair ? "Unlink this pair and remove its group?" : "Remove this local link?"),
          linkButton(pair ? "Unlink Pair" : "Remove Link", () =>
            this.submit({ kind: "remove", group, member, revision }), "links-remove"),
          linkButton("Cancel", () => confirm.replaceChildren()));
        for (const other of this.details.querySelectorAll(".links-confirm")) {
          if (other !== confirm) other.replaceChildren();
        }
      }), confirm);
      confirm.className = "links-confirm";
      this.details.append(card);
    }
  }
}
