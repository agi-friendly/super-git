// The host owns checkout identities, credentials, remote configuration and
// consent. The renderer can only return one whole group from a live review.
type FetchRequest = { kind: "review"; revision: number }
  | { kind: "request"; token: string; group: number }
  | { kind: "cancel" };
type FetchReply = { kind: "review"; revision: number; token: string; groups: FetchGroup[] }
  | { kind: "cancelled" }
  | { kind: "result"; group: number; receipt: FetchReceipt };
type FetchBridge = (request: FetchRequest) => Promise<FetchReply>;
interface FetchGroup {
  id: number;
  members: FetchMember[];
  transport: "https" | "local" | null;
  host: string | null;
  incremental: boolean;
  blocked: string | null;
  previous: FetchReceipt | null;
}
interface FetchMember {
  repo: number;
  branch: string | null;
  head: string | null;
  upstream: string | null;
  tip: string | null;
}
interface FetchReceipt {
  time: number;
  state: "updated" | "unchanged" | "failed" | "unknown";
  updates: { upstream: string; before: string | null; after: string; count: number }[];
  bytes: number | null;
  objects: number | null;
}

function fetchNode<T extends keyof HTMLElementTagNameMap>(tag: T, id = "", text = "") {
  const node = document.createElement(tag);
  if (id) node.id = "fetch-" + id;
  node.textContent = text;
  return node;
}

function fetchMatches(state: WorkspaceSnapshot, groups: FetchGroup[]) {
  const tabs = new Set(state.tabs);
  const ids = new Set<number>();
  if (tabs.size !== state.tabs.length || !tabs.size || tabs.size > 32) return false;
  for (const group of groups) {
    if (!Number.isSafeInteger(group.id) || group.id < 0 || ids.has(group.id) || !group.members.length) return false;
    ids.add(group.id);
    const entries = group.members.map(member => state.entries.find(entry => entry.id === member.repo));
    for (const entry of entries) {
      if (!entry || entry.family !== entries[0]?.family || !tabs.delete(entry.id)) return false;
    }
  }
  return !tabs.size;
}

function fetchBlocker(group: FetchGroup, experiment: boolean) {
  if (group.blocked !== null) return changeLabel(group.blocked) || "Group unavailable.";
  if (group.members.length > 4) return "More than four worktrees. Close extra tabs and review again.";
  if (group.transport !== "https" && !(experiment && group.transport === "local")) {
    return "Unsupported origin.";
  }
  if (group.transport === "https" && !fetchHost(group)) return "Host unavailable.";
  if (group.members.some(m => !m.head || !m.branch || !m.upstream?.startsWith("refs/remotes/origin/"))) {
    return "Incomplete checkout or tracking information.";
  }
  return null;
}

function fetchHost(group: FetchGroup) {
  if (group.transport !== "https" || !group.host || /[/\\@\s]/u.test(group.host)) return "";
  return changeLabel(group.host);
}

// A result for a different upstream must never appear as this group's
// successful transfer. Two linked checkouts may share a single update.
function fetchReceiptMatches(group: FetchGroup, receipt: FetchReceipt) {
  if (receipt.state === "failed" || receipt.state === "unknown") return receipt.updates.length === 0;
  const tips = new Map(group.members.map(m => [m.upstream, m.tip]));
  let changed = false;
  for (const update of receipt.updates) {
    if (tips.get(update.upstream) !== update.before || !tips.delete(update.upstream) ||
        !/^[a-f0-9]{40}$/.test(update.after) || !Number.isSafeInteger(update.count) || update.count < 0) return false;
    if (update.before !== update.after) changed = true;
  }
  return !tips.size && receipt.state === (changed ? "updated" : "unchanged");
}

function fetchReceipt(label: string, receipt: FetchReceipt) {
  const row = fetchNode("div");
  row.dataset.fetchState = receipt.state;
  const summary = [label, overviewTime(receipt.time), receipt.state];
  if (receipt.state === "updated" || receipt.state === "unchanged") {
    const changed = receipt.updates.filter(update => update.before !== update.after);
    summary.push(changed.length + " of " + receipt.updates.length + " tracking refs changed");
    if (receipt.bytes !== null) summary.push(receipt.bytes + " pack bytes");
    if (receipt.objects !== null) summary.push(receipt.objects + " objects");
  }
  row.append(fetchNode("strong", "", summary.join(" · ")));
  if (receipt.state === "unknown") {
    row.append(fetchNode("div", "", "Check local refs before another review. No automatic retry."));
  }
  for (const update of receipt.updates) {
    // These commits can already be in HEAD. This count compares tracking tips.
    const count = update.count + " newly reachable " + (update.count === 1 ? "commit" : "commits");
    row.append(fetchNode("div", "", changeLabel(update.upstream) + " · " + count),
      fetchNode("code", "", (update.before ?? "New ref") + " → " + update.after));
  }
  return row;
}

class FetchReview {
  readonly button = changeButton("Review Fetch…", () => this.open());
  private readonly dialog = fetchNode("dialog", "dialog");
  private readonly status = fetchNode("div", "status");
  private readonly search = fetchNode("input", "search");
  private readonly count = fetchNode("span", "count");
  private readonly groups = fetchNode("div", "groups");
  private readonly result = fetchNode("div", "result");
  private readonly refresh = fetchNode("button", "refresh", "Review Again");
  private readonly stop = fetchNode("button", "stop", "Stop Review");
  private readonly back = fetchNode("button", "close", "Back to Work");
  private readonly request = fetchNode("button", "request", "Request System Confirmation…");
  private readonly choices = new Map<FetchGroup, HTMLInputElement>();
  private ticket?: Extract<FetchReply, { kind: "review" }>;
  private selected?: FetchGroup;
  private generation = 0;
  private expires = 0;
  private timer?: number;
  private reading = false;
  private requesting = false;
  private job = Promise.resolve();
  private cancelling?: Promise<void>;

  constructor(
    private readonly workspace: () => WorkspaceSnapshot | null,
    private readonly send: FetchBridge,
    private readonly experiment: boolean,
  ) {
    this.button.id = "show-fetch";
    this.button.setAttribute("aria-haspopup", "dialog");
    const title = fetchNode("strong", "title", "Review Fetch · Open Tabs");
    const tools = fetchNode("div", "tools");
    tools.append(title, this.refresh, this.stop, this.back);
    const note = fetchNode("div", "scope", experiment ?
      "Practice only · Select one whole group of up to four worktrees. Only system confirmation can authorize a fetch. Tracking refs only. No tags, prune, pull or push." :
      "Offline HTTPS readiness only · No remote connection, sign-in or ref updates. The server has not been checked.");
    const filters = fetchNode("div", "filters");
    this.search.type = "search";
    this.search.placeholder = "Filter groups by checkout, branch, host or ref";
    this.search.maxLength = 256;
    this.search.autocomplete = "off";
    this.search.spellcheck = false;
    this.search.setAttribute("aria-label", this.search.placeholder);
    this.search.setAttribute("aria-controls", this.groups.id);
    filters.append(this.search, this.count);
    this.groups.tabIndex = 0;
    this.groups.setAttribute("role", "region");
    this.groups.setAttribute("aria-label", "Reviewed origin groups");
    this.result.setAttribute("aria-live", "polite");
    this.status.setAttribute("role", "status");
    const actions = fetchNode("div", "actions");
    actions.append(this.status);
    if (experiment) actions.append(this.request);
    this.request.onclick = () => this.confirm();
    this.refresh.onclick = () => this.load();
    this.stop.onclick = () => this.clear("Stopped. No fetch requested.");
    this.back.onclick = () => this.close();
    this.dialog.setAttribute("aria-labelledby", title.id);
    this.dialog.append(tools, note, filters, this.groups, this.result, actions);
    this.bindFilter();
    document.body.append(this.dialog);
  }

  open() {
    const state = this.workspace();
    if (document.querySelector("dialog[open]") || !state?.tabs.length || state.tabs.length > 32) return;
    this.dialog.showModal();
    this.load();
  }

  close() {
    if (!this.dialog.open || this.requesting) return;
    this.clear("");
    this.dialog.close();
  }

  async settled() {
    await this.job;
    await this.cancelling;
  }

  private controls() {
    this.back.disabled = this.requesting;
    this.refresh.disabled = this.requesting || this.reading;
    this.stop.hidden = !this.reading && !this.ticket;
    this.request.disabled = !this.ticket || !this.selected;
    this.search.disabled = !this.ticket;
    for (const box of this.choices.values()) box.disabled = !this.ticket;
  }

  private clear(message: string) {
    if (this.requesting) return;
    this.generation++;
    window.clearTimeout(this.timer);
    if (this.reading || this.ticket) {
      // Cancel is window-scoped. Wait for it before issuing the next review
      // so an old dismissal cannot revoke a newly issued native ticket.
      this.cancelling ??= this.send({kind: "cancel"}).then(() => {}, () => {}).finally(() => {
        this.cancelling = undefined;
      });
    }
    this.ticket = this.selected = undefined;
    this.reading = false;
    this.choices.clear();
    this.groups.replaceChildren();
    this.result.replaceChildren();
    this.search.value = this.count.textContent = "";
    this.status.textContent = message;
    this.controls();
  }

  private load() {
    if (!this.dialog.open || this.requesting || this.reading) return;
    const state = this.workspace();
    this.clear("Checking Open Tabs locally…");
    if (!state?.tabs.length || state.tabs.length > 32) {
      this.status.textContent = "Open a checkout in Work before reviewing.";
      return;
    }
    this.reading = true;
    this.controls();
    this.job = this.review(state.revision, this.generation);
  }

  private async review(revision: number, generation: number) {
    if (this.cancelling) await this.cancelling;
    if (this.generation !== generation) return;
    try {
      const reply = await this.send({kind: "review", revision});
      if (this.generation !== generation) return;
      const state = this.workspace();
      if (reply.kind !== "review" || reply.revision !== revision || state?.revision !== revision ||
          !fetchMatches(state, reply.groups) || (this.experiment && !reply.token)) {
        this.clear("Could not verify the current Open Tabs. Review again.");
        return;
      }
      this.reading = false;
      this.ticket = reply;
      for (const group of reply.groups) this.renderGroup(group, state);
      this.groups.scrollTop = 0;
      this.status.textContent = this.experiment && this.choices.size ?
        "No group selected. Review expires in five minutes." : "Local review complete.";
      this.expires = Date.now() + 300_000;
      this.timer = window.setTimeout(() => {
        if (this.generation === generation && this.ticket) this.clear("Review expired. Review again.");
      }, 300_000);
      this.controls();
      this.filter();
    } catch {
      if (this.generation === generation) this.clear("Review unavailable. Check Open Tabs and review again.");
    }
  }

  private renderGroup(group: FetchGroup, state: WorkspaceSnapshot) {
    const row = fetchNode("section");
    row.dataset.fetchGroup = String(group.id);
    const blocker = fetchBlocker(group, this.experiment);
    const family = state.entries.find(entry => entry.id === group.members[0].repo)!.family;
    const transport = group.transport === "https" ? "HTTPS" : group.transport === "local" ? "Local bare" : "";
    const title = ["Family #" + family, "origin", transport, fetchHost(group)].filter(Boolean).join(" · ");
    const heading = fetchNode("label");
    if (this.experiment && !blocker) {
      const box = fetchNode("input");
      box.type = "radio";
      box.name = "fetch-selection";
      box.dataset.fetchSelect = String(group.id);
      box.onchange = () => {
        if (!box.checked || !this.ticket || this.choices.get(group) !== box) return;
        this.selected = group;
        const size = group.members.length;
        this.status.textContent = "Selected " + title + " · " + size + (size === 1 ? " worktree" : " worktrees");
        this.controls();
        this.filter();
      };
      this.choices.set(group, box);
      heading.append(box);
    }
    heading.append(fetchNode("strong", "", title));
    const verdict = fetchNode("span", "", blocker ? "Blocked · " + blocker : "Verified locally");
    verdict.className = blocker ? "fetch-blocked" : "fetch-verified";
    heading.append(verdict);
    row.append(heading);
    if (!blocker && group.transport === "https") {
      row.append(fetchNode("div", "", group.incremental ?
        "Incremental eligible · Only previously verified upstream tips may be shared." :
        "Full transfer if needed · No local tips shared."));
    }
    for (const member of group.members) {
      const entry = state.entries.find(item => item.id === member.repo)!;
      const name = [entry.alias, entry.name, "#" + member.repo].filter(Boolean).join(" · ");
      const checkout = fetchNode("div");
      checkout.dataset.fetchRepo = String(member.repo);
      checkout.append(fetchNode("strong", "", changeLabel(name)),
        fetchNode("span", "", changeLabel(member.branch ?? "Branch unavailable")),
        fetchNode("code", "", "HEAD · " + (member.head ?? "Unknown")),
        fetchNode("span", "", changeLabel(member.upstream ?? "No verified upstream")),
        fetchNode("code", "", "Tracking tip · " + (member.tip ?? (blocker ? "Unknown" : "New ref"))));
      row.append(checkout);
    }
    if (group.previous) row.append(fetchReceipt("Last attempt", group.previous));
    this.groups.append(row);
  }

  private confirm() {
    const ticket = this.ticket;
    const group = this.selected;
    if (!this.experiment || !ticket || !group || !this.choices.get(group)?.checked) return;
    const state = this.workspace();
    if (Date.now() >= this.expires || state?.revision !== ticket.revision || !fetchMatches(state, ticket.groups)) {
      this.clear("Review expired or Open Tabs changed. Review again.");
      return;
    }
    // Consume once, even on refusal or a lost reply. Only the owner window
    // can supply an actual decision outside this renderer.
    window.clearTimeout(this.timer);
    this.ticket = undefined;
    this.requesting = true;
    this.controls();
    this.status.textContent = "Waiting for system confirmation and the final outcome…";
    this.job = this.receive(ticket.token, group);
  }

  private async receive(token: string, group: FetchGroup) {
    try {
      const reply = await this.send({kind: "request", token, group: group.id});
      if (reply.kind === "cancelled") {
        this.status.textContent = "Cancelled. Review again to select a group.";
      } else if (reply.kind === "result" && reply.group === group.id && fetchReceiptMatches(group, reply.receipt)) {
        this.result.append(fetchReceipt("This attempt", reply.receipt));
        this.status.textContent = "Review ended. A new request requires a fresh review.";
      } else {
        throw Error();
      }
    } catch {
      this.status.textContent = "Outcome unknown. Check local refs before another review. No automatic retry.";
    } finally {
      this.requesting = false;
      this.controls();
    }
  }

  private filter() {
    const query = logSearchKey(this.search.value.trim());
    let matches = 0;
    let pinned = false;
    for (const row of this.groups.children as HTMLCollectionOf<HTMLElement>) {
      const match = logSearchKey(row.textContent ?? "").includes(query);
      if (match) matches++;
      // Never hide what would be submitted. The filter only affects other
      // whole groups and cannot remove a linked member from this selection.
      const selected = this.selected?.id === Number(row.dataset.fetchGroup);
      row.hidden = !match && !selected;
      if (selected && !match) pinned = true;
    }
    this.count.textContent = matches + " of " + this.groups.children.length + " groups" +
      (pinned ? " + selected group" : "");
  }

  private bindFilter() {
    let composing = false;
    const ime = new SearchImeGuard();
    this.search.addEventListener("compositionstart", () => { composing = true; ime.start(); });
    this.search.addEventListener("compositionend", () => { composing = false; this.filter(); });
    this.search.oninput = event => {
      ime.input();
      if (!composing && !(event as InputEvent).isComposing) this.filter();
    };
    this.search.onkeyup = event => ime.keyUp(event, composing);
    this.search.onkeydown = event => {
      if (event.defaultPrevented) return;
      const handling = ime.keyDown(event, composing);
      if (handling === "native") return;
      if (handling === "consume" || event.key === "Escape" || event.key === "Enter") event.preventDefault();
      if (handling === "consume") return;
      if (event.key === "Escape") {
        this.search.value = "";
        this.filter();
      }
      if (event.key === "Escape" || event.key === "Enter") this.groups.focus({preventScroll: true});
    };
    const reset = () => {
      if (composing && this.ticket) this.filter();
      ime.reset();
      composing = false;
    };
    this.search.onblur = reset;
    window.addEventListener("blur", reset);
    this.dialog.addEventListener("keydown", event => {
      if (event.altKey || event.shiftKey || !(event.ctrlKey || event.metaKey) || event.code !== "KeyF") return;
      event.preventDefault();
      if (!composing && !ime.pending && !event.isComposing && event.keyCode !== 229) this.search.focus();
    }, true);
    this.dialog.oncancel = event => {
      event.preventDefault();
      if (!composing && !ime.pending && document.activeElement !== this.search) this.close();
    };
  }
}
