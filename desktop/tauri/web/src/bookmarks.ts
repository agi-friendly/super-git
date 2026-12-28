// Only a row from the current native page can save or locate a commit.
// A stored bookmark is a local hint, never permission to open another log.
interface BookmarkRow { offset: number; row: number }
type BookmarkRequest =
  | { kind: "list" }
  | { kind: "save"; revision: number; row: BookmarkRow }
  | { kind: "visit"; revision: number; row: BookmarkRow; id: string }
  | { kind: "remove"; revision: number; id: string };

interface BookmarkItem {
  id: string;
  repo: number;
  scope: string;
  branch: string | null;
  sha: string;
  created: number;
  expires: number;
  status: "saved" | "expired" | "clock" | "unavailable";
}
interface BookmarkReply {
  revision: number;
  observed: number;
  result: "listed" | "saved" | "exists" | "located" | "removed";
  marks: BookmarkItem[];
}

function bookmarkRow(log: LogHistory, index: number): BookmarkRow {
  const absolute = log.offset + index;
  return {offset: Math.floor(absolute / 100) * 100, row: absolute % 100};
}

function bookmarkSource(log: LogHistory, state: WorkspaceSnapshot | null) {
  return log.repo?.available && state?.viewing === log.repo.id && state.tabs.includes(log.repo.id) &&
    state.entries.some(entry => entry.id === state.viewing && entry.available) &&
    log.snapshot && !log.busy && !log.error;
}

function bookmarkSelection(log: LogHistory, state: WorkspaceSnapshot | null) {
  if (!bookmarkSource(log, state) || log.selected.size !== 1) return;
  const selection = logSelection(log);
  return selection?.rows[0] === log.rows[log.active] ? selection : undefined;
}

// Count sleep even on webviews that pause their monotonic clock. Only the
// native clock supplies the UTC reference. Neither local clock can extend
// the deadline or reverse a clock failure during this request's lifetime.
function bookmarkTimer() {
  const wall = Date.now(), tick = performance.now();
  let lastWall = wall, lastTick = tick;
  return () => {
    const time = Date.now(), now = performance.now();
    if (!(time >= lastWall && now >= lastTick)) {
      lastWall = NaN;
      return NaN;
    }
    lastWall = time;
    lastTick = now;
    return Math.ceil(Math.max(time - wall, now - tick));
  };
}

function bookmarkStatus(mark: BookmarkItem, observed: number, elapsed: number): BookmarkItem["status"] {
  if (mark.status !== "saved") return mark.status;
  if (![mark.created, mark.expires, observed, elapsed].every(Number.isSafeInteger) ||
      elapsed < 0 || observed < mark.created || mark.expires - mark.created !== 86_400_000) return "clock";
  return observed + elapsed >= mark.expires ? "expired" : "saved";
}

function bookmarkMatch(item: BookmarkItem, log: LogHistory) {
  return item.repo === log.repo?.id && item.scope === log.scope && item.branch === log.branch;
}

function bookmarkIndex(item: BookmarkItem, log: LogHistory, state: WorkspaceSnapshot | null) {
  if (!bookmarkSource(log, state) || !bookmarkMatch(item, log) ||
      !/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(item.sha)) return -1;
  return log.rows.findIndex(row => row.sha === item.sha);
}

function bookmarkFeedback(reply: BookmarkReply, log: LogHistory, elapsed: number) {
  // Different historical snapshots may display the same SHA and scope.
  // The native result distinguishes the exact key from a similar record.
  const matches = reply.marks.filter(mark => bookmarkMatch(mark, log) && mark.sha === log.rows[log.active]?.sha);
  const statuses = matches.map(mark => bookmarkStatus(mark, reply.observed, elapsed));
  if (reply.result === "listed") {
    if (statuses.includes("clock")) return "Unavailable. Check the system clock and remove the old bookmark.";
    if (statuses.includes("expired")) return "Expired. Remove the old bookmark before saving again.";
  }
  if (reply.result === "exists" && statuses.includes("saved")) return "Already bookmarked · expiry unchanged";
  if (reply.result === "saved" && matches[0] === reply.marks[0] && statuses[0] === "saved") {
    return "Bookmarked for 24 hours";
  }
  throw Error();
}

class CommitBookmarks {
  private readonly save = revisionButton("Bookmark", () => this.start("save"), "bookmark-save");
  private readonly list = revisionButton("Bookmarks…", () => this.start("list"), "bookmark-list");
  private readonly feedback = revisionNode("span", "", "bookmark-feedback");
  private readonly dialog = revisionNode("dialog", "", "bookmark-dialog");
  private readonly rows = revisionNode("fieldset", "", "bookmark-rows");
  private readonly message = revisionNode("div", "", "bookmark-message");
  private readonly dismiss = revisionButton("Close", () => this.close(), "bookmark-close");
  private task = Promise.resolve();
  private pending?: AbortController;
  private current?: () => boolean;
  private revision?: number;
  private timer?: number;

  constructor(private log: LogHistory, private workspace: () => WorkspaceSnapshot | null,
              private send: (request: BookmarkRequest, signal: AbortSignal) => Promise<BookmarkReply>,
              private reveal: (index: number) => void) {
    this.save.title = "Save the selected commit locally for 24 hours";
    this.list.setAttribute("aria-haspopup", "dialog");
    this.feedback.setAttribute("role", "status");
    const controls = ui("revision-controls");
    controls.classList.add("bookmark-tools");
    controls.append(this.save, this.list, this.feedback);
    const bar = revisionNode("div", "", "bookmark-bar");
    bar.append(revisionNode("strong", "Bookmarks"), revisionNode("span", "Local · 24 hours from save"), this.dismiss);
    this.dialog.setAttribute("aria-label", "Bookmarks");
    this.message.setAttribute("role", "status");
    this.dialog.append(bar, this.message, this.rows);
    this.dialog.oncancel = event => { event.preventDefault(); this.close(); };
    this.dialog.addEventListener("keydown", event => event.stopPropagation());
    document.body.append(this.dialog);
    this.refresh();
  }

  settled() { return this.task; }

  private inWork() {
    return !this.save.closest("[hidden],[inert]") && !ui<HTMLButtonElement>("manager-toggle").disabled &&
      !document.querySelector("dialog[open]:not(#bookmark-dialog):not([data-space])");
  }

  private bind(state: WorkspaceSnapshot) {
    const log = this.log;
    const {repo, revision, snapshot, scope, branch, head, active, rows, offset} = log;
    const identity = repo?.identity;
    const workspaceRevision = state.revision;
    const viewing = state.viewing;
    const query = ui<HTMLInputElement>("search").value;
    const selection = logSelection(log);
    const count = log.selected.size;
    return () => this.inWork() && !log.busy && this.workspace() === state && state.revision === workspaceRevision &&
      state.viewing === viewing && log.repo === repo && log.repo?.identity === identity &&
      log.revision === revision && log.snapshot === snapshot &&
      log.scope === scope && log.branch === branch && log.head === head && log.active === active &&
      log.rows === rows && log.offset === offset && ui<HTMLInputElement>("search").value === query &&
      (selection ? !!sameLogSelection(selection, logSelection(log)) : log.selected.size === count);
  }

  refresh() {
    if (this.current && !this.current()) this.reset();
    this.save.disabled = !!this.pending || !bookmarkSelection(this.log, this.workspace());
    this.list.disabled = !!this.pending || !this.workspace() || this.log.busy;
    this.rows.disabled = !!this.pending;
    this.dialog.setAttribute("aria-busy", String(!!this.pending));
  }

  private reset() {
    window.clearTimeout(this.timer);
    this.current = undefined;
    if (this.pending) this.revision = undefined;
    this.pending?.abort();
    this.pending = undefined;
    this.dismiss.disabled = false;
    this.feedback.textContent = "";
    if (this.dialog.open) this.dialog.close();
    this.rows.replaceChildren();
  }

  close() {
    if (this.dismiss.disabled) return;
    this.reset();
    this.refresh();
  }

  private start(kind: "save" | "list") {
    const state = this.workspace();
    if (!state || this.pending || this.dialog.open || this.log.busy || !this.inWork()) return;
    if (kind === "save" && !bookmarkSelection(this.log, state)) return;
    this.current = this.bind(state);
    this.feedback.textContent = "";
    if (kind === "list") this.dialog.showModal();
    this.task = this.submit(kind);
  }

  private async submit(kind: BookmarkRequest["kind"], item?: BookmarkItem, stillSaved?: () => boolean) {
    const binding = this.current;
    if (this.pending || !binding?.()) return;
    const controller = new AbortController();
    this.pending = controller;
    const current = () => this.pending === controller && this.current === binding && binding();
    const status = kind === "save" ? this.feedback : this.message;
    status.textContent = kind === "save" ? "Saving…" : kind === "remove" ? "Removing…" : "Checking bookmarks…";
    this.dismiss.disabled = kind === "remove";
    this.refresh();
    try {
      if (kind === "save" && this.revision === undefined) {
        const reply = await this.send({kind: "list"}, controller.signal);
        if (!current()) return;
        if (reply.result !== "listed" || !Number.isSafeInteger(reply.revision) || reply.marks.length > 128) throw Error();
        this.revision = reply.revision;
      }
      const revision = this.revision;
      const request = this.request(kind, revision, item);
      if (!request) throw Error();
      const elapsed = bookmarkTimer();
      const reply = await this.send(request, controller.signal);
      if (!current()) return;
      if (reply.marks.length > 128 || !Number.isSafeInteger(reply.revision)) throw Error();
      this.revision = reply.revision;
      if (kind === "save") {
        status.textContent = bookmarkFeedback(reply, this.log, elapsed());
      } else if (kind === "visit" && item && reply.result === "located") {
        const match = reply.marks.find(mark => mark.id === item.id);
        const index = bookmarkIndex(item, this.log, this.workspace());
        if (!this.dialog.open || !stillSaved?.() || index < 0 || !match ||
            !bookmarkMatch(match, this.log) || match.sha !== item.sha ||
            match.created !== item.created || match.expires !== item.expires ||
            revision !== reply.revision || bookmarkStatus(match, reply.observed, elapsed()) !== "saved") throw Error();
        this.pending = undefined;
        this.close();
        // Closing a modal can run focus handlers synchronously.
        if (!this.current && binding() && stillSaved() && bookmarkStatus(match, reply.observed, elapsed()) === "saved" &&
            index === bookmarkIndex(match, this.log, this.workspace())) this.reveal(index);
      } else {
        if (reply.result !== (kind === "remove" ? "removed" : "listed")) throw Error();
        status.textContent = kind === "visit" ? "Unavailable. Check the saved location and expiry." :
          kind === "remove" ? "Bookmark removed." : "";
        this.render(reply, elapsed);
      }
    } catch {
      if (!current()) return;
      this.revision = undefined;
      window.clearTimeout(this.timer);
      this.rows.replaceChildren();
      status.textContent = "Unavailable. Reopen Bookmarks to check the saved location and expiry.";
    } finally {
      if (this.pending === controller) {
        this.pending = undefined;
        this.dismiss.disabled = false;
        this.refresh();
      }
    }
  }

  private request(kind: BookmarkRequest["kind"], revision?: number, item?: BookmarkItem): BookmarkRequest | null {
    if (kind === "list") return {kind};
    if (revision === undefined) return null;
    if (kind === "save") {
      return bookmarkSelection(this.log, this.workspace()) ? {kind, revision, row: bookmarkRow(this.log, this.log.active)} : null;
    }
    if (!item || !this.dialog.open) return null;
    if (kind === "remove") return {kind, revision, id: item.id};
    const index = bookmarkIndex(item, this.log, this.workspace());
    return index < 0 ? null : {kind, revision, row: bookmarkRow(this.log, index), id: item.id};
  }

  private render(reply: BookmarkReply, elapsed: () => number) {
    window.clearTimeout(this.timer);
    this.rows.replaceChildren();
    if (!reply.marks.length) this.rows.textContent = "No saved bookmarks.";
    if (reply.marks.length === 128) this.message.textContent = "128 bookmarks. Remove one to make room.";
    const state = this.workspace();
    let next = Infinity;
    for (const item of reply.marks) {
      const entry = state?.entries.find(entry => entry.id === item.repo);
      const card = revisionNode("article");
      card.className = "bookmark-row";
      card.dataset.id = item.id;
      const label = revisionNode("div");
      label.append(revisionNode("bdi", entry?.alias || entry?.name || "Unavailable"),
        revisionNode("span", " · #" + item.repo + " · "), revisionNode("bdi", item.scope),
        revisionNode("span", " · Checkout "), revisionNode("bdi", item.branch ?? "detached"),
        revisionNode("code", item.sha));
      const timeStatus = bookmarkStatus(item, reply.observed, elapsed());
      const status = timeStatus === "saved" && !entry?.available ? "unavailable" : timeStatus;
      card.dataset.status = status;
      const index = bookmarkIndex(item, this.log, state);
      const date = new Date(item.expires).toLocaleString();
      const hint = status === "expired" ? "Expired · " + date :
        status === "clock" ? "Unavailable · check the system clock" :
        status === "unavailable" ? "Unavailable · checkout could not be verified" :
        "Expires " + date + " · " + (!bookmarkMatch(item, this.log) ? "Return to the original checkout and view" :
          index < 0 ? "Load this commit in the log" : "Loaded · verify before moving");
      label.append(revisionNode("span", hint));
      label.title = "Saved " + new Date(item.created).toLocaleString();
      const stillSaved = () => bookmarkStatus(item, reply.observed, elapsed()) === "saved";
      const act = (kind: "visit" | "remove") => {
        if (!this.rows.contains(card) || this.revision !== reply.revision || this.pending) return;
        if (kind === "visit" && !stillSaved()) {
          this.render(reply, elapsed);
          return;
        }
        this.task = this.submit(kind, item, stillSaved);
      };
      const go = revisionButton("Verify & Go", () => act("visit"));
      go.className = "bookmark-go";
      go.disabled = status !== "saved" || index < 0;
      const remove = revisionButton("Remove", () => act("remove"));
      remove.className = "bookmark-remove";
      card.append(label, go, remove);
      this.rows.append(card);
      if (status === "saved") next = Math.min(next, item.expires - reply.observed);
    }
    // Only the open list needs a timer. It refreshes local labels without
    // polling Git, touching the profile or silently extending a deadline.
    if (Number.isFinite(next)) this.timer = window.setTimeout(() => {
      if (this.dialog.open && this.current?.()) this.render(reply, elapsed);
    }, Math.max(1, next - elapsed()));
  }
}
