// Only a row from the current native page can save, edit or locate a commit.
// A stored bookmark is a local hint, never permission to open another log.
const bookmarkPeriods = {
  "24h": {label: "24 hours", days: 1},
  "3d": {label: "3 days", days: 3},
  "7d": {label: "7 days", days: 7},
  "30d": {label: "30 days", days: 30},
  forever: {label: "Keep forever", days: null},
};
type BookmarkDuration = keyof typeof bookmarkPeriods;
interface BookmarkChange { duration: BookmarkDuration; setDefault: boolean }
interface BookmarkRow { offset: number; row: number }
type BookmarkRequest =
  | { kind: "list" }
  | { kind: "save"; revision: number; row: BookmarkRow }
  | { kind: "visit"; revision: number; row: BookmarkRow; id: string }
  | ({ kind: "retention"; revision: number; row: BookmarkRow; id: string } & BookmarkChange)
  | { kind: "remove"; revision: number; id: string };

interface BookmarkItem {
  id: string;
  repo: number;
  scope: string;
  branch: string | null;
  sha: string;
  created: number;
  duration: BookmarkDuration;
  expires: number | null;
  status: "saved" | "expired" | "clock" | "unavailable";
}
interface BookmarkReply {
  revision: number;
  observed: number;
  result: "listed" | "saved" | "exists" | "located" | "removed" | "updated";
  defaultDuration: BookmarkDuration;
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

function bookmarkDuration(value: string): value is BookmarkDuration {
  return typeof value === "string" && Object.prototype.hasOwnProperty.call(bookmarkPeriods, value);
}

// These are elapsed UTC days from the first save. DST and edit time never move the origin.
function bookmarkDeadline(created: number, duration: BookmarkDuration) {
  const days = bookmarkPeriods[duration].days;
  return days === null ? null : created + days * 86_400_000;
}

function bookmarkStatus(mark: BookmarkItem, observed: number, elapsed: number): BookmarkItem["status"] {
  if (mark.status !== "saved") return mark.status;
  if (![mark.created, observed, elapsed, observed + elapsed].every(Number.isSafeInteger) ||
      mark.created <= 0 || elapsed < 0 || observed < mark.created || !bookmarkDuration(mark.duration) ||
      mark.expires !== bookmarkDeadline(mark.created, mark.duration)) return "clock";
  return mark.expires !== null && observed + elapsed >= mark.expires ? "expired" : "saved";
}

function bookmarkUTC(time: number) {
  const date = new Date(time);
  return Number.isFinite(date.getTime()) ? date.toISOString().replace("T", " ").replace("Z", " UTC") : "Unknown time";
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
    const duration = matches[0].duration;
    return duration === "forever" ? "Bookmarked · no expiry" : "Bookmarked for " + bookmarkPeriods[duration].label;
  }
  throw Error();
}

function bookmarkEditor(item: BookmarkItem, preference: BookmarkDuration, refresh: () => void,
                        submit: (change: BookmarkChange) => void, cancel: () => void) {
  const element = revisionNode("div", "", "bookmark-editor");
  const select = revisionNode("select", "", "bookmark-duration");
  select.setAttribute("aria-label", "Bookmark period");
  const options = Object.keys(bookmarkPeriods).map(key => {
    if (!bookmarkDuration(key)) throw Error();
    const option = revisionNode("option", bookmarkPeriods[key].label);
    option.value = key;
    select.append(option);
    return {option, end: bookmarkDeadline(item.created, key)};
  });
  select.value = item.duration;
  const check = revisionNode("input", "", "bookmark-set-default");
  check.type = "checkbox";
  check.checked = false;
  const label = revisionNode("label");
  label.append(check, revisionNode("span", "Set as default for new bookmarks"));
  const deadline = revisionNode("span", "", "bookmark-deadline");
  deadline.setAttribute("role", "status");
  select.setAttribute("aria-describedby", "bookmark-deadline");
  select.onchange = check.onchange = refresh;
  const apply = revisionButton("Apply", () => {
    // A suspended webview may not have fired the scheduled expiry callback yet.
    refresh();
    if (!apply.disabled && bookmarkDuration(select.value)) {
      submit({duration: select.value, setDefault: check.checked});
    }
  }, "bookmark-apply");
  element.append(select, label, apply, revisionButton("Cancel", cancel, "bookmark-cancel"),
    revisionNode("span", "Period starts at the original save · " + bookmarkUTC(item.created)), deadline);

  function update(now: number, eligible: boolean) {
    let next = Infinity;
    for (const {option, end} of options) {
      option.disabled = end !== null && end <= now;
      if (end !== null && end > now) next = Math.min(next, end);
    }
    const choice = select.value;
    const allowed = eligible && bookmarkDuration(choice);
    const expires = allowed ? bookmarkDeadline(item.created, choice) : null;
    const passed = expires !== null && expires <= now;
    deadline.textContent = !allowed ? "Unavailable. Reopen Bookmarks to check this row." :
      expires === null ? "No expiry" : (passed ? "Already passed · " : "Expires ") + bookmarkUTC(expires);
    apply.disabled = !allowed || passed || (choice === item.duration && (!check.checked || choice === preference));
    return eligible ? next : Infinity;
  }
  return {element, select, update};
}

function bindBookmarkContext(log: LogHistory, state: WorkspaceSnapshot,
                             workspace: () => WorkspaceSnapshot | null, inWork: () => boolean) {
  const {repo, revision, snapshot, scope, branch, head, active, rows, offset} = log;
  const identity = repo?.identity;
  const workspaceRevision = state.revision;
  const viewing = state.viewing;
  const query = ui<HTMLInputElement>("search").value;
  const selection = logSelection(log);
  const count = log.selected.size;
  return () => inWork() && !log.busy && workspace() === state && state.revision === workspaceRevision &&
    state.viewing === viewing && log.repo === repo && log.repo?.identity === identity &&
    log.revision === revision && log.snapshot === snapshot &&
    log.scope === scope && log.branch === branch && log.head === head && log.active === active &&
    log.rows === rows && log.offset === offset && ui<HTMLInputElement>("search").value === query &&
    (selection ? !!sameLogSelection(selection, logSelection(log)) : log.selected.size === count);
}

class CommitBookmarks {
  private readonly save = revisionButton("Bookmark", () => this.start("save"), "bookmark-save");
  private readonly list = revisionButton("Bookmarks…", () => this.start("list"), "bookmark-list");
  private readonly feedback = revisionNode("span", "", "bookmark-feedback");
  private readonly dialog = revisionNode("dialog", "", "bookmark-dialog");
  private readonly rows = revisionNode("fieldset", "", "bookmark-rows");
  private readonly preference = revisionNode("span", "", "bookmark-default");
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
    this.save.title = "Save the selected commit locally using the default period";
    this.list.setAttribute("aria-haspopup", "dialog");
    this.feedback.setAttribute("role", "status");
    const controls = ui("revision-controls");
    controls.classList.add("bookmark-tools");
    controls.append(this.save, this.list, this.feedback);
    const bar = revisionNode("div", "", "bookmark-bar");
    bar.append(revisionNode("strong", "Bookmarks"), this.preference, this.dismiss);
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
    this.preference.textContent = "";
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
    this.current = bindBookmarkContext(this.log, state, this.workspace, () => this.inWork());
    this.feedback.textContent = "";
    if (kind === "list") this.dialog.showModal();
    this.task = this.submit(kind);
  }

  private async submit(kind: BookmarkRequest["kind"], item?: BookmarkItem, stillSaved?: () => boolean,
                       edit?: {change: BookmarkChange; before: BookmarkReply}) {
    const binding = this.current;
    if (this.pending || !binding?.()) return;
    const controller = new AbortController();
    this.pending = controller;
    const current = () => this.pending === controller && this.current === binding && binding();
    const status = kind === "save" ? this.feedback : this.message;
    status.textContent = kind === "save" || kind === "retention" ? "Saving…" :
      kind === "remove" ? "Removing…" : "Checking bookmarks…";
    this.dismiss.disabled = kind === "remove" || kind === "retention";
    this.refresh();
    try {
      if (kind === "save" && this.revision === undefined) {
        const reply = await this.send({kind: "list"}, controller.signal);
        if (!current()) return;
        if (reply.result !== "listed" || !Number.isSafeInteger(reply.revision) || reply.marks.length > 128 ||
            !bookmarkDuration(reply.defaultDuration)) throw Error();
        this.revision = reply.revision;
      }
      const revision = this.revision;
      const request = this.request(kind, revision, item, edit?.change);
      if (!request) throw Error();
      const elapsed = bookmarkTimer();
      const reply = await this.send(request, controller.signal);
      if (!current()) return;
      if (reply.marks.length > 128 || !Number.isSafeInteger(reply.revision) ||
          !bookmarkDuration(reply.defaultDuration)) throw Error();
      this.revision = reply.revision;
      if (kind === "save") {
        status.textContent = bookmarkFeedback(reply, this.log, elapsed());
      } else if (item && ((request.kind === "visit" && reply.result === "located") ||
                          (request.kind === "retention" && reply.result === "updated"))) {
        const match = reply.marks.find(mark => mark.id === item.id);
        const index = bookmarkIndex(item, this.log, this.workspace());
        if (!this.dialog.open || index < 0 || !match ||
            !bookmarkMatch(match, this.log) || match.sha !== item.sha ||
            match.created !== item.created || bookmarkStatus(match, reply.observed, elapsed()) !== "saved") throw Error();
        if (request.kind === "retention") {
          if (!edit || reply.observed < edit.before.observed || reply.revision !== request.revision + 1 ||
              (item.expires !== null && reply.observed >= item.expires) ||
              match.duration !== request.duration ||
              reply.defaultDuration !== (request.setDefault ? request.duration : edit.before.defaultDuration)) throw Error();
          // The host may have accepted the edit just before the old
          // deadline. Show the persisted values if the reply arrived later.
          status.textContent = !stillSaved?.() ? "Review the current period and default before making another change." :
            request.setDefault ? "Saved for this bookmark and new bookmarks." : "Bookmark period saved.";
          this.render(reply, elapsed);
          return;
        }
        if (!stillSaved?.() || revision !== reply.revision ||
            match.duration !== item.duration || match.expires !== item.expires) throw Error();
        this.pending = undefined;
        this.close();
        // Closing a modal can run focus handlers synchronously.
        if (!this.current && binding() && stillSaved() && bookmarkStatus(match, reply.observed, elapsed()) === "saved" &&
            index === bookmarkIndex(match, this.log, this.workspace())) this.reveal(index);
      } else {
        if (reply.result !== (kind === "remove" ? "removed" : "listed")) throw Error();
        // Another deadline may have passed during publication, after the record was saved.
        status.textContent = kind === "retention" ? "Verification unavailable. Review the current period and default." :
          kind === "visit" ? "Unavailable. Check the saved location and expiry." :
          kind === "remove" ? "Bookmark removed." : "";
        this.render(reply, elapsed);
      }
    } catch {
      if (!current()) return;
      this.revision = undefined;
      window.clearTimeout(this.timer);
      this.rows.replaceChildren();
      this.preference.textContent = "";
      status.textContent = "Unavailable. Reopen Bookmarks to check the saved location and expiry.";
    } finally {
      if (this.pending === controller) {
        this.pending = undefined;
        this.dismiss.disabled = false;
        this.refresh();
      }
    }
  }

  private request(kind: BookmarkRequest["kind"], revision?: number, item?: BookmarkItem,
                  change?: BookmarkChange): BookmarkRequest | null {
    if (kind === "list") return {kind};
    if (revision === undefined) return null;
    if (kind === "save") {
      return bookmarkSelection(this.log, this.workspace()) ? {kind, revision, row: bookmarkRow(this.log, this.log.active)} : null;
    }
    if (!item || !this.dialog.open) return null;
    if (kind === "remove") return {kind, revision, id: item.id};
    const index = bookmarkIndex(item, this.log, this.workspace());
    if (index < 0) return null;
    const row = bookmarkRow(this.log, index);
    if (kind === "retention") return change ? {kind, revision, row, id: item.id, ...change} : null;
    return {kind, revision, row, id: item.id};
  }

  private render(reply: BookmarkReply, elapsed: () => number) {
    window.clearTimeout(this.timer);
    this.rows.replaceChildren();
    this.preference.textContent = "Local · New bookmarks · " + bookmarkPeriods[reply.defaultDuration].label;
    if (!reply.marks.length) this.rows.textContent = "No saved bookmarks.";
    if (reply.marks.length === 128 && !this.message.textContent) {
      this.message.textContent = "128 bookmarks. Remove one to make room.";
    }
    const state = this.workspace();
    const binding = this.current;
    let editor: ReturnType<typeof bookmarkEditor> | undefined;
    const updates: ((ms: number) => number)[] = [];
    // Update labels in place. An unrelated expiry must not discard an open edit.
    const refresh = () => {
      if (!this.dialog.open || this.current !== binding || !binding?.() || this.revision !== reply.revision) return;
      window.clearTimeout(this.timer);
      const ms = elapsed();
      const next = Math.min(...updates.map(update => update(ms)));
      if (Number.isFinite(next)) {
        // Browsers overflow signed 32-bit timer delays for a fresh 30-day bookmark.
        const delay = Math.min(2_147_483_647, Math.max(1, next - reply.observed - elapsed()));
        this.timer = window.setTimeout(refresh, delay);
      }
    };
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
      const index = bookmarkIndex(item, this.log, state);
      const row = this.log.rows[index];
      const hint = revisionNode("span");
      const date = item.expires === null ? "" : bookmarkUTC(item.expires);
      label.append(hint);
      label.title = "Saved " + bookmarkUTC(item.created);
      const loaded = () => index >= 0 && this.log.rows[index] === row &&
        bookmarkIndex(item, this.log, this.workspace()) === index;
      const stillSaved = () => loaded() && bookmarkStatus(item, reply.observed, elapsed()) === "saved";
      const current = () => !this.pending && this.current === binding && binding?.() &&
        this.rows.contains(card) && this.revision === reply.revision && this.dialog.open;
      const act = (kind: "visit" | "remove") => {
        if (editor || !current()) return;
        if (kind === "visit" && !stillSaved()) return refresh();
        this.task = this.submit(kind, item, stillSaved);
      };
      const go = revisionButton("Verify & Go", () => act("visit"));
      go.className = "bookmark-go";
      const edit = revisionButton("Change period…", () => {
        if (editor || !current()) return;
        if (!stillSaved()) return refresh();
        const active = () => current() && editor === form;
        const form = bookmarkEditor(item, reply.defaultDuration, () => {
          if (active()) refresh();
        }, change => {
          if (!active() || !stillSaved()) return;
          this.task = this.submit("retention", item, stillSaved, {change, before: reply});
        }, () => {
          if (!active()) return;
          editor = undefined;
          form.element.remove();
          refresh();
          edit.focus();
        });
        editor = form;
        this.message.textContent = "";
        card.append(form.element);
        refresh();
        form.select.focus();
      });
      edit.className = "bookmark-edit";
      const remove = revisionButton("Remove", () => act("remove"));
      remove.className = "bookmark-remove";
      card.append(label, go, edit, remove);
      this.rows.append(card);
      updates.push(ms => {
        const timeStatus = bookmarkStatus(item, reply.observed, ms);
        const status = timeStatus === "saved" && !entry?.available ? "unavailable" : timeStatus;
        card.dataset.status = status;
        const eligible = status === "saved" && loaded();
        const period = item.expires === null ? "No expiry" : bookmarkPeriods[item.duration]?.label + " · Expires " + date;
        hint.textContent = status === "expired" ? "Expired · " + date :
          status === "clock" ? "Unavailable · check the system clock" :
          status === "unavailable" ? "Unavailable · checkout could not be verified" :
          period + " · " + (!bookmarkMatch(item, this.log) ? "Return to the original checkout and view" :
            !eligible ? "Load this commit in the log" : "Loaded · verification required");
        go.disabled = edit.disabled = !eligible || !!editor;
        remove.disabled = !!editor;
        let next = status === "saved" ? item.expires ?? Infinity : Infinity;
        if (editor && card.contains(editor.element)) {
          next = Math.min(next, editor.update(reply.observed + ms, eligible));
        }
        return next;
      });
    }
    refresh();
  }
}
