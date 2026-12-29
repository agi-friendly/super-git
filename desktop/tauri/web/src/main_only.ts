// A main-only record never identifies a Workspace entry. The approved
// path is supplied exclusively by the native picker, including on reopen.
type MainAction = Exclude<PrimaryAction, {kind: "open"}> | { kind: "forget" } | { kind: "readOnce" };
interface MainResult {
  saved: PrimaryItem | null;
  review: { item: PrimaryItem; token: string; remainingMs: number } | null;
  expired?: boolean;
  temporary?: boolean;
  offer: NonNullable<PrimaryResult["offer"]> | null;
  log: (NonNullable<PrimaryResult["log"]> & { total: number }) | null;
}
type MainSend = (action: MainAction) => Promise<MainResult>;

function canReadMain(info: AppInfo) {
  return info.direct_main === true && !!info.workspace && !info.practice && !info.secondary &&
    !info.primary_logs && !info.workspace_writer && !info.fetch_example && !info.sealed_changes &&
    !info.manager_branches && !info.selected_example;
}

// Only the macOS primary Organizer supplies both native flags. Never
// treat an absent flag or a mixed example/check role as an ordinary run.
function mainOnceMode(info: AppInfo): ReadOnceMode | undefined {
  if (!canReadMain(info) || info.direct_finder || info.stage_trial || info.sample_changes ||
      info.sealed_restart || info.primary_large || info.selected_files || info.file_statistics || info.patch_export) return;
  if (info.check === true && info.direct_check === true) return "check";
  if (info.check === false && info.direct_check === false) return "ordinary";
  return undefined;
}

// Keep the saved-entry recovery advice and unexpected bridge diagnostics
// out of a one-time read, including errors from a later page.
const onceNotices = new Set([
  "Choose the exact local main folder. Aliases, linked folders and redirected paths are unavailable.",
  "Cannot verify the full history within the 10,000-row and 4 MiB index limits. No partial history was opened.",
  "Cannot verify this HEAD history within the isolated reader limits (128 MiB stored, 200,000 objects).",
  "The request or history exceeds the reader limits.",
  "Could not complete the Main Only folder choice. Try again from the active Organizer window.",
  "The review or page is no longer current. Reopen the main checkout.",
]);

function onceNotice(error: unknown) {
  if (error === "Cannot verify the main checkout and its local refs.") {
    return "Could not verify the shared Git metadata. Choose a local SHA-1 main on a branch with 1–99 supported linked records.";
  }
  if (error === "The selected checkout, refs or object store changed. Select the main again. " +
      "If the saved entry is outdated, forget only that entry before registering again.") {
    return "The selected checkout changed. Choose the main folder again.";
  }
  if (typeof error === "string" && onceNotices.has(error)) return error;
  return "Could not verify this checkout. Close and choose the exact local main folder again.";
}

function sameMain(a: PrimaryItem | null, b: PrimaryItem | null) {
  return a && b ? a.path === b.path && a.id === b.id && a.branch === b.branch && a.head === b.head : a === b;
}

// A temporary observation has no saved anchor. Keep the first picker
// result, including its inert warnings, bound to each continuation.
function temporaryItem(result: MainResult): PrimaryItem | undefined {
  const { saved, review, offer, log } = result;
  if (result.temporary !== true || result.expired || saved !== null || review !== null ||
      (offer === null) === (log === null)) return;
  const item = (offer ?? log)?.item;
  const token = offer?.token ?? log?.ticket;
  if (!item || typeof token !== "string" || !token || !Number.isSafeInteger(item.id) || item.id < 0 ||
      ![item.name, item.path, item.branch, item.head].every(value => typeof value === "string" && !!value) ||
      !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(item.head) || /^0+$/.test(item.head) ||
      !Array.isArray(item.slots) || item.slots.some(slot => !slot || typeof slot.name !== "string" ||
        !slot.name || /[/\\]/.test(slot.name) || typeof slot.locked !== "boolean")) return;
  return item;
}

function readOnceReply(action: MainAction, prior: MainResult | undefined, result: MainResult) {
  if (action.kind === "readOnce") {
    if (prior) return false;
    // Declining either native sheet returns an empty response. Never use
    // a saved entry or prompt for a second choice on this path.
    if (!result.temporary) return !result.expired && result.saved === null && result.review === null &&
      result.log === null && result.offer === null;
  } else if (action.kind !== "page" && action.kind !== "paged") return false;

  const item = temporaryItem(result);
  if (!item) return false;
  if (prior) {
    const before = temporaryItem(prior);
    if (!before || !sameMain(before, item) || before.name !== item.name ||
        before.slots.length !== item.slots.length || before.slots.some((slot, i) =>
          slot.name !== item.slots[i].name || slot.locked !== item.slots[i].locked)) return false;
    const spent = action.kind === "page" ? action.ticket : action.kind === "paged" ? action.token : undefined;
    if (!spent || spent !== (prior.log?.ticket ?? prior.offer?.token) || spent === result.log?.ticket) return false;
  }
  return mainHistoryReply(action, prior, item, result);
}

// Only native checks grant access. These checks keep late, mixed or
// partial replies from presenting another checkout as the selected one.
function mainReply(action: MainAction, prior: MainResult | undefined, result: MainResult) {
  const { saved, review, offer, log } = result;
  if (result.temporary !== undefined && typeof result.temporary !== "boolean") return false;
  if (action.kind === "readOnce" || prior?.temporary) return readOnceReply(action, prior, result);
  if (result.temporary) return false;
  const old = prior?.saved ?? null;
  // A save can finish after the authorized read ends. This is a receipt
  // for the reviewed folder only, never a new offer or a usable ticket.
  if (result.expired) return result.expired === true && action.kind === "register" &&
    !review && !log && !offer && !!saved && !!prior?.review && sameMain(saved, prior.review.item);
  if (review) return !old && !saved && !offer && !log && action.kind === "pick" && !!review.token;
  if (!offer && !log) return action.kind === "list" ||
    (action.kind === "pick" && sameMain(saved, old)) || (action.kind === "forget" && !saved);
  const expected = action.kind === "register" ? prior?.review?.item : old;
  if (!saved || !expected || !sameMain(saved, expected)) return false;
  return mainHistoryReply(action, prior, saved, result);
}

function mainHistoryReply(action: MainAction, prior: MainResult | undefined, anchor: PrimaryItem, result: MainResult) {
  const { offer, log } = result;
  const starting = action.kind === "pick" || action.kind === "register" || action.kind === "readOnce";
  if (offer) return starting && !log && !!offer.token && sameMain(offer.item, anchor) &&
    Number.isSafeInteger(offer.total) && offer.total > 10_000;
  if (!log || !sameMain(log.item, anchor) || !log.ticket || !Array.isArray(log.commits)) return false;
  const { offset, total, commits } = log;
  if (!Number.isSafeInteger(total) || total <= 0 || !Number.isSafeInteger(offset) ||
      offset < 0 || offset >= total || offset % 100 || commits.length !== Math.min(100, total - offset) ||
      log.more !== (offset + commits.length < total) ||
      log.mode !== (total > 10_000 ? "paged" : "indexed") ||
      (!offset && commits[0]?.sha !== anchor.head)) return false;
  if (starting) return !offset && log.mode === "indexed";
  if (action.kind === "paged") return !offset && prior?.offer?.total === total && log.mode === "paged";
  if (action.kind !== "page" || prior?.log?.total !== total) return false;
  const from = prior.log.offset;
  return offset === { first: 0, previous: from - 100, next: from + 100,
    oldest: Math.floor((total - 1) / 100) * 100 }[action.direction];
}

class MainOnly {
  private readonly dialog = managerNode("dialog", "mgr-dialog primary-logs");
  private trigger?: HTMLButtonElement;
  private once = false;
  private generation = 0;
  private state?: MainResult;
  private pending?: MainAction["kind"] | "dismiss";
  private timer?: number;
  private lifetime?: { elapsed: () => number; until: number };
  settled = Promise.resolve();

  constructor(private readonly send: MainSend, private readonly cancel: () => Promise<void>,
              private readonly allowOnce = false) {
    this.dialog.id = "main-only";
    this.dialog.setAttribute("aria-label", "Read Main Only");
    this.dialog.oncancel = event => {
      event.preventDefault();
      this.close();
    };
    this.dialog.onkeydown = event => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      if (!event.repeat && !event.isComposing && event.keyCode !== 229) this.close();
    };
    // Recheck a sleeping window before the next page or an old confirmation.
    document.addEventListener("visibilitychange", this.expired);
    window.addEventListener("pageshow", this.expired);
    document.body.append(this.dialog);
  }

  get active() { return this.dialog.open; }

  open(trigger: HTMLButtonElement) {
    this.begin(trigger, false);
  }

  openOnce(trigger: HTMLButtonElement) {
    if (this.allowOnce === true) this.begin(trigger, true);
  }

  private begin(trigger: HTMLButtonElement, once: boolean) {
    if (this.active || document.querySelector("dialog[open]")) return;
    this.trigger = trigger;
    this.once = once;
    this.dialog.setAttribute("aria-label", once ? "Read once · Not saved" : "Read Main Only");
    this.dialog.showModal();
    this.run(once ? {kind: "readOnce"} : {kind: "list"});
  }

  private get saving() { return this.pending === "register" || this.pending === "forget"; }

  close() {
    // Never race a profile save with a dismissal. All other operations
    // can be discarded even when the native response has yet to arrive.
    if (!this.active || this.saving || this.pending === "dismiss") return;
    const prior = this.settled;
    ++this.generation;
    this.clearLifetime();
    this.pending = "dismiss";
    this.state = undefined;
    this.render();
    // Even a failed cancel can return before the native sheet has retired.
    // Keep retry locked until both replies arrive, and discard the old choice.
    this.settled = Promise.allSettled([this.cancel(), prior]).then(results => {
      this.pending = undefined;
      if (results.some(result => result.status === "rejected")) {
        this.render("Could not confirm cancellation. Close again or restart Organizer.");
        return;
      }
      this.once = false;
      this.dialog.close();
      this.dialog.replaceChildren();
      if (this.trigger?.isConnected) this.trigger.focus({ preventScroll: true });
      this.trigger = undefined;
    });
  }

  private clearLifetime() {
    window.clearTimeout(this.timer);
    this.lifetime = undefined;
  }

  private expired = () => {
    if (!this.lifetime) return false;
    window.clearTimeout(this.timer);
    const ms = this.lifetime.until - this.lifetime.elapsed();
    if (!(ms > 0)) {
      this.close();
      return true;
    }
    this.timer = window.setTimeout(this.expired, ms);
    return false;
  };

  private run(action: MainAction) {
    if (!this.active || this.pending || this.expired()) return;
    if (this.once && action.kind !== "readOnce" && action.kind !== "page" && action.kind !== "paged") return;
    if (action.kind === "readOnce" && (!this.once || this.state)) return;
    const prior = this.lifetime;
    if (action.kind !== "page" && action.kind !== "paged") this.clearLifetime();
    const generation = ++this.generation;
    this.pending = action.kind;
    this.render();
    this.settled = this.send(action).then(reply => {
      if (generation !== this.generation) return;
      if (!mainReply(action, this.state, reply)) throw Error();
      this.pending = undefined;
      const timed = reply.review ?? reply.offer ?? reply.log;
      if (timed) {
        const ms = timed.remainingMs;
        if (!Number.isInteger(ms) || ms <= 0 || ms > 300_000) throw Error();
        // The OS picker has a separate deadline before consent. Start
        // the display clock on the first native reply, then only shorten it.
        const elapsed = prior?.elapsed ?? bookmarkTimer();
        const now = elapsed();
        const until = Math.min(prior?.until ?? Infinity, now + ms);
        if (action.kind === "register" && !(now < until)) {
          this.state = {saved: reply.saved, expired: true, review: null, log: null, offer: null};
          this.render();
          return;
        }
        this.lifetime = {elapsed, until};
        if (this.expired()) return;
      }
      this.state = reply;
      this.render();
    }).catch(error => {
      if (generation !== this.generation) return;
      this.pending = undefined;
      this.state = undefined;
      this.clearLifetime();
      this.render(this.once ? onceNotice(error) :
        typeof error === "string" && error ? error :
        "Could not verify the main checkout. Close and try again.");
    });
  }

  private render(error?: string) {
    const generation = this.generation;
    const button = (id: string, label: string, action: () => void) =>
      managerButton(label, () => {
        if (this.active && generation === this.generation) action();
      }, "", "main-only-" + id);
    const close = button("close", this.pending ? "Cancel" : "Close", () => this.close());
    close.disabled = this.saving || this.pending === "dismiss";
    const heading = managerNode("div", "mgr-actions");
    heading.append(managerNode("h2", "", this.once ? "Read once · Not saved" : "Read Main Only"), close);
    const panel = managerNode("section", "mgr-panel");
    const { saved, review, offer, log } = this.state ?? {};
    if (this.pending) {
      const status = managerNode("p", "mgr-note", {
        list: "Reading local registration…", pick: "Waiting for the folder choice and checkout verification…",
        readOnce: "Waiting for folder selection and confirmation in macOS…",
        register: "Verifying HEAD and saving the registration…", forget: "Removing local registration…",
        paged: "Checking the full object store…", page: "Verifying the selected page…", dismiss: "Closing…",
      }[this.pending]);
      status.setAttribute("role", "status");
      panel.append(status);
    } else if (error) {
      const message = managerNode("div", "mgr-alert", error);
      message.setAttribute("role", "alert");
      panel.append(message);
    } else if (log) {
      const body = managerNode("div", "mgr-body");
      const side = managerNode("aside", "mgr-side");
      side.append(primarySummary(log.item));
      const rows = managerNode("section", "mgr-panel");
      const mode = log.mode === "paged" ? "Full verification per page" : "In-memory index";
      const status = managerNode("span", "mgr-muted", this.once
        ? "Read once · HEAD only · " + mode + " · Expires five minutes after confirmation"
        : "HEAD only · " + mode + " · Expires after five minutes");
      if (this.once) {
        status.id = "main-only-ready";
        status.setAttribute("role", "status");
      }
      rows.append(status);
      primaryPage(rows, log, (label, direction) => button(direction, label, () =>
        this.run({ kind: "page", ticket: log.ticket, direction })));
      body.append(side, rows);
      panel.append(body);
    } else {
      const actions = managerNode("div", "mgr-actions");
      if (offer) {
        panel.append(managerNode("p", "", offer.total.toLocaleString("en-US") +
          " commits exceed the 10,000-row index. Each page copies and verifies the full store again. " +
          "This is slower. The 128 MiB limit still applies."), primarySummary(offer.item));
        actions.append(button("paged", "Read 100 at a time", () => this.run({ kind: "paged", token: offer.token })));
      } else if (this.once) {
        const cancelled = managerNode("p", "mgr-note", "Cancelled. No history was opened.");
        cancelled.id = "main-only-cancelled";
        cancelled.setAttribute("role", "status");
        panel.append(cancelled);
      } else if (review) {
        panel.append(managerNode("p", "", "Register only this main checkout and open its HEAD history. " +
          "Linked folders remain unverified. This does not add a Work tab or change the Work Target."),
          primarySummary(review.item));
        actions.append(button("register", "Register Main Only", () =>
          this.run({ kind: "register", token: review.token })));
      } else {
        panel.append(managerNode("p", "", "Choose one main checkout and approve reading its local Git metadata " +
          "and objects. Only HEAD history opens here. Linked folders stay outside this review."));
        if (saved) {
          const notice = this.state?.expired
            ? "Registration saved. The reading session expired. Choose Reopen Main Folder to verify it again."
            : "Saved snapshot · Choose the same folder to verify it again.";
          const summary = managerNode("p", this.state?.expired ? "mgr-review" : "mgr-muted", notice);
          summary.setAttribute("role", "status");
          panel.append(summary, primarySummary(saved),
            managerNode("p", "mgr-muted", "Forgetting only removes this local record. Files stay on disk."));
          actions.append(button("forget", "Forget main-only entry", () => this.run({kind: "forget"})));
        }
        actions.append(button("pick", saved ? "Reopen Main Folder…" : "Choose Main Folder…", () => this.run({kind: "pick"})));
      }
      panel.append(actions);
    }
    this.dialog.replaceChildren(heading, panel);
    const focus = this.dialog.querySelector<HTMLElement>(".primary-list, #main-only-pick");
    if (!document.hidden) (focus ?? close).focus();
  }
}
