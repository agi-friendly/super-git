// These are private references to a saved draft. A pin never changes its
// message, moves the Work Target or authorizes loading a different checkout.
interface DraftPinItem extends BookmarkItem {
  target: number;
  attached: boolean;
  duration: "24h";
  expires: number;
}

interface DraftPinBinding {
  revision: number;
  layout: number;
  target: number;
  token: string;
  row: BookmarkRow;
}

type DraftPinRequest =
  | { kind: "pins" }
  | { kind: "removePin"; revision: number; id: string }
  | ({ kind: "attach" } & DraftPinBinding)
  | ({ kind: "visitPin"; id: string } & DraftPinBinding);

interface DraftPinReply {
  revision: number;
  observed: number;
  result: "listed" | "saved" | "exists" | "removed" | "located";
  pins: DraftPinItem[];
}

function draftPinCheckout(state: WorkspaceSnapshot, id: number, title: string) {
  const entry = state.entries.find(row => row.id === id);
  const label = [title, entry?.alias, entry?.name, "#" + id].filter(Boolean).join(" · ");
  const block = revisionNode("div");
  block.append(revisionNode("bdi", draftLabel(label)),
    revisionNode("code", entry?.path ? draftLabel(entry.path) : "Folder unavailable"));
  return block;
}

function draftPinSource(state: WorkspaceSnapshot, source: Pick<BookmarkItem, "repo" | "scope" | "branch" | "sha">) {
  const block = draftPinCheckout(state, source.repo, "Source");
  block.append(revisionNode("bdi", "View · " + draftLabel(source.scope) +
    " · Checkout · " + draftLabel(source.branch ?? "detached")), revisionNode("code", source.sha));
  return block;
}

function draftPinTarget(state: WorkspaceSnapshot, id: number) {
  const note = state.target !== id ? "Other target" : state.tabs.includes(id) ? "Work Target" : "Work Target · Outside tabs";
  return draftPinCheckout(state, id, note);
}

function draftPinAvailable(state: WorkspaceSnapshot, id: number | null): id is number {
  return state.entries.some(entry => entry.id === id && entry.available && !!entry.path);
}

function draftPinStatus(pin: DraftPinItem, observed: number, elapsed: number) {
  if (pin.duration !== "24h" || !Number.isSafeInteger(pin.expires)) return "unavailable";
  const status = bookmarkStatus(pin, observed, elapsed);
  return status === "saved" && !pin.attached ? "unavailable" : status;
}

class DraftPins {
  private readonly save = revisionButton("Pin to Draft…", () => this.open(true), "draft-pin-save");
  private readonly list = revisionButton("Draft Pins…", () => this.open(false), "draft-pin-list");
  private readonly dialog = revisionNode("dialog", "", "draft-pin-dialog");
  private readonly title = revisionNode("strong", "", "draft-pin-title");
  private readonly message = revisionNode("div", "", "draft-pin-message");
  private readonly rows = revisionNode("fieldset", "", "draft-pin-rows");
  private readonly dismiss = revisionButton("Close", () => this.close(), "draft-pin-close");
  private task = Promise.resolve();
  private pending?: AbortController;
  private current?: () => boolean;
  private timer?: number;
  private checkEditor?: () => void;

  constructor(private log: LogHistory, private workspace: () => WorkspaceSnapshot | null,
              private send: (request: DraftPinRequest, signal: AbortSignal) => Promise<DraftPinReply>,
              private draft: (intent: DraftRequest) => Promise<DraftReply>,
              private reveal: (index: number) => void) {
    this.save.title = "Review a local reference for the Work Target's saved draft";
    for (const button of [this.save, this.list]) button.setAttribute("aria-haspopup", "dialog");
    ui("revision-controls").append(this.save, this.list);
    const bar = revisionNode("div", "", "draft-pin-bar");
    bar.append(this.title, this.dismiss);
    this.message.setAttribute("role", "status");
    this.dialog.setAttribute("aria-labelledby", this.title.id);
    this.dialog.append(bar, this.message, this.rows);
    // A native IME cancel must not close the preview or activate a button.
    const ime = new SearchImeGuard();
    let composing = false;
    this.dialog.addEventListener("compositionstart", () => { composing = true; ime.start(); });
    this.dialog.addEventListener("compositionend", () => { composing = false; });
    this.dialog.oncancel = event => event.preventDefault();
    this.dialog.onkeydown = event => {
      event.stopPropagation();
      const key = ime.keyDown(event, composing);
      if (key === "consume" || (key === "native" && ["Enter", "Escape"].includes(event.key))) event.preventDefault();
      if (key === "normal" && event.key === "Escape" && !event.defaultPrevented) {
        event.preventDefault();
        this.close();
      }
    };
    this.dialog.onkeyup = event => ime.keyUp(event, composing);
    this.dialog.onclose = () => { composing = false; ime.reset(); };
    document.body.append(this.dialog);
    this.refresh();
  }

  settled() { return this.task; }

  private inWork() {
    return !this.save.closest("[hidden],[inert]") && !ui<HTMLButtonElement>("manager-toggle").disabled &&
      !document.querySelector("dialog[open]:not(#draft-pin-dialog):not([data-space])");
  }

  refresh() {
    this.checkEditor?.();
    if (this.current && !this.current()) this.reset();
    const state = this.workspace();
    this.list.disabled = !!this.pending || !state || this.log.busy;
    this.save.disabled = this.list.disabled || !state || !draftPinAvailable(state, state.target) ||
      !draftPinAvailable(state, state.viewing) || !bookmarkSelection(this.log, state);
    this.rows.disabled = !!this.pending;
    this.dialog.setAttribute("aria-busy", String(!!this.pending));
  }

  private reset() {
    window.clearTimeout(this.timer);
    this.current = undefined;
    this.pending?.abort();
    this.pending = undefined;
    this.dismiss.disabled = false;
    this.rows.replaceChildren();
    this.message.textContent = "";
    if (this.dialog.open) this.dialog.close();
  }

  private close() {
    if (this.dismiss.disabled) return;
    this.reset();
    this.refresh();
  }

  private open(preview: boolean) {
    this.refresh();
    const state = this.workspace();
    if (!state || (preview ? this.save : this.list).disabled || this.dialog.open || !this.inWork()) return;
    const target = state.target;
    const bound = bindBookmarkContext(this.log, state, this.workspace, () => this.inWork());
    this.current = () => state.target === target && bound();
    this.title.textContent = preview ? "Pin to Draft" : "Draft Pins";
    this.dialog.showModal();
    this.run(false, async (signal, current) => {
      const elapsed = bookmarkTimer();
      const reply = await this.send({kind: "pins"}, signal);
      if (!current()) return;
      if (reply.result !== "listed" || !Number.isSafeInteger(reply.revision) || reply.pins.length > 64) throw Error();
      if (!preview) return this.render(state, reply, elapsed);
      const view = await this.editable(state);
      if (current()) this.preview(state, reply, view);
    });
  }

  private async editable(state: WorkspaceSnapshot) {
    const view = await this.draft({kind: "open"});
    if (view.target !== state.target || !draftPinAvailable(state, view.target) ||
        view.mode !== "editable" || !view.saved || !view.message.trim() || !view.token ||
        !view.current || !view.basis || view.current.branch !== view.basis.branch ||
        view.current.head !== view.basis.head) throw Error();
    return view;
  }

  // The editor may contain unsaved text. Validate its original saved version
  // on both sides of the local list read without replacing the editor's view.
  async references(view: DraftReply, signal: AbortSignal, invalidate: () => void) {
    const state = this.workspace();
    if (!state || signal.aborted || this.dialog.open || this.checkEditor) throw Error();
    const revision = state.revision;
    const valid = () => !signal.aborted && this.workspace() === state && state.revision === revision &&
      state.target === view.target && draftPinAvailable(state, view.target);
    this.checkEditor = () => { if (!valid()) invalidate(); };
    signal.addEventListener("abort", () => { this.checkEditor = undefined; }, {once: true});
    const verify = async () => {
      if (!valid() || (await this.editable(state)).token !== view.token || !valid()) throw Error();
    };
    await verify();
    const elapsed = bookmarkTimer();
    const reply = await this.send({kind: "pins"}, signal);
    if (reply.result !== "listed" || reply.pins.length > 64) throw Error();
    await verify();
    const ms = elapsed();
    const pins = reply.pins.filter(pin => pin.target === view.target && pin.attached &&
      draftPinAvailable(state, pin.repo) && draftPinStatus(pin, reply.observed, ms) === "saved");
    const deadline = Math.min(...pins.map(pin => pin.expires));
    const rows = pins.map(pin => {
      const entry = state.entries.find(entry => entry.id === pin.repo)!;
      const label = [entry.alias, entry.name, "#" + entry.id, pin.scope,
        "Checkout · " + (pin.branch ?? "detached")].filter(Boolean).join(" · ");
      const row = revisionNode("div");
      row.className = "draft-reference";
      row.append(revisionNode("bdi", draftLabel(label)), revisionNode("code", pin.sha));
      return row;
    });
    // Hide the entire snapshot at its earliest deadline. Refresh is explicit.
    return {rows, remaining: () => valid() ? deadline - reply.observed - elapsed() : 0};
  }

  private run(writing: boolean, operation: (signal: AbortSignal, current: () => boolean) => Promise<void>) {
    const binding = this.current;
    if (this.pending || !this.dialog.open || !binding?.()) return;
    const controller = new AbortController();
    this.pending = controller;
    const current = () => this.dialog.open && this.pending === controller && binding === this.current && binding();
    this.dismiss.disabled = writing;
    this.message.textContent = writing ? "Saving locally…" : "Checking draft pins…";
    this.refresh();
    this.task = operation(controller.signal, current).catch(() => {
      if (!current()) return;
      window.clearTimeout(this.timer);
      this.rows.replaceChildren();
      this.message.textContent = writing ? "Update unconfirmed. Reopen Draft Pins to check." :
        "Unavailable. Check the loaded commit and saved draft. If a previous check is finishing, reopen in a moment.";
    }).finally(() => {
      if (this.pending === controller) {
        this.pending = undefined;
        this.dismiss.disabled = false;
        this.refresh();
      }
    });
  }

  private preview(state: WorkspaceSnapshot, before: DraftPinReply, view: DraftReply) {
    const selection = bookmarkSelection(this.log, state);
    if (!selection || !view.basis || !draftPinAvailable(state, state.viewing)) throw Error();
    const source = {repo: state.viewing, scope: selection.scope, branch: selection.branch, sha: selection.rows[0].sha};
    const target = draftPinTarget(state, view.target);
    const excerpt = [...view.message].slice(0, 120).join("");
    target.append(revisionNode("code", draftBasis("Saved", view.basis)),
      revisionNode("bdi", "Draft · " + draftLabel(excerpt) + (view.message.length > excerpt.length ? "…" : "")));
    const confirm = revisionButton("Pin for 24 hours", () => {
      if (!this.rows.contains(confirm) || !bookmarkSelection(this.log, state) ||
          source.sha !== this.log.rows[this.log.active].sha ||
          !draftPinAvailable(state, view.target) || !draftPinAvailable(state, source.repo)) return;
      this.run(true, async (signal, current) => {
        const elapsed = bookmarkTimer();
        const reply = await this.send({kind: "attach", revision: before.revision, layout: state.revision,
          target: view.target, token: view.token, row: bookmarkRow(this.log, this.log.active)}, signal);
        if (!current()) return;
        if (reply.result === "listed") {
          this.render(state, reply, elapsed, "Update unconfirmed. Check the saved pin and its expiry.");
          return;
        }
        if (!["saved", "exists"].includes(reply.result) || reply.observed < before.observed ||
            reply.revision !== before.revision + (reply.result === "saved" ? 1 : 0) ||
            !reply.pins.some(pin => pin.target === view.target && pin.sha === source.sha && bookmarkMatch(pin, this.log) &&
              draftPinStatus(pin, reply.observed, elapsed()) === "saved")) throw Error();
        this.render(state, reply, elapsed, reply.result === "exists" ? "Already pinned · expiry unchanged." :
          "Pinned for 24 hours. Draft text unchanged.");
      });
    }, "draft-pin-confirm");
    this.rows.replaceChildren(draftPinSource(state, source), target, confirm);
    this.message.textContent = "Local reference only. The draft text stays unchanged. Bookmark preferences do not affect pins.";
  }

  private render(state: WorkspaceSnapshot, reply: DraftPinReply, elapsed: () => number, message = "") {
    if (!Number.isSafeInteger(reply.revision) || reply.pins.length > 64) throw Error();
    window.clearTimeout(this.timer);
    this.rows.replaceChildren();
    this.title.textContent = "Draft Pins";
    this.message.textContent = message || (reply.pins.length === 64 ? "64 pins. Remove one to make room." :
      reply.pins.length ? "Local references · 24 hours from pinning" : "No draft pins.");
    const binding = this.current;
    const updates = reply.pins.map(pin => {
      const card = revisionNode("article");
      card.className = "draft-pin-row";
      card.dataset.id = pin.id;
      const hint = revisionNode("span");
      const loaded = () => draftPinAvailable(state, pin.repo) && draftPinAvailable(state, pin.target) &&
        pin.target === state.target && bookmarkIndex(pin, this.log, state) >= 0;
      const active = () => this.current === binding && !!binding?.() && this.rows.contains(card);
      const eligible = () => loaded() && draftPinStatus(pin, reply.observed, elapsed()) === "saved";
      const go = revisionButton("Verify & Go", () => {
        if (!active() || !eligible()) return;
        this.run(false, async (signal, current) => {
          const view = await this.editable(state);
          if (!current()) return;
          if (!eligible()) throw Error();
          const index = bookmarkIndex(pin, this.log, state);
          const timer = bookmarkTimer();
          const result = await this.send({kind: "visitPin", revision: reply.revision, id: pin.id,
            layout: state.revision, target: view.target, token: view.token, row: bookmarkRow(this.log, index)}, signal);
          if (!current()) return;
          if (result.result === "listed") {
            this.render(state, result, timer, "Unavailable. Check the saved pin and its expiry.");
            return;
          }
          const verified = result.pins.find(item => item.id === pin.id);
          const fresh = () => eligible() && !!verified && verified.target === pin.target && verified.sha === pin.sha &&
            verified.created === pin.created && bookmarkMatch(verified, this.log) &&
            draftPinStatus(verified, result.observed, timer()) === "saved";
          if (result.result !== "located" || result.revision !== reply.revision ||
              result.observed < reply.observed || !fresh()) throw Error();
          // Closing can synchronously run focus handlers. Recheck before moving the log.
          this.close();
          if (!this.current && !this.dialog.open && binding?.() && fresh() &&
              index === bookmarkIndex(pin, this.log, this.workspace())) this.reveal(index);
        });
      });
      go.className = "draft-pin-go";
      const remove = revisionButton("Remove", () => {
        if (!active()) return;
        this.run(true, async (signal, current) => {
          const timer = bookmarkTimer();
          const result = await this.send({kind: "removePin", revision: reply.revision, id: pin.id}, signal);
          if (!current()) return;
          if (result.result !== "removed" || result.revision !== reply.revision + 1 ||
              result.observed < reply.observed || result.pins.some(item => item.id === pin.id)) throw Error();
          this.render(state, result, timer, "Pin removed. Draft text unchanged.");
        });
      });
      remove.className = "draft-pin-remove";
      card.append(draftPinSource(state, pin), draftPinTarget(state, pin.target), hint, go, remove);
      this.rows.append(card);
      return (ms: number) => {
        const status = draftPinStatus(pin, reply.observed, ms);
        card.dataset.status = status;
        go.disabled = status !== "saved" || !loaded();
        hint.textContent = status === "expired" ? "Expired · " + bookmarkUTC(pin.expires) :
          status === "clock" ? "Unavailable · check the system clock" :
          !pin.attached ? "Unavailable · saved draft no longer attached" :
          status === "unavailable" ? "Unavailable · check the original checkout and draft" :
          "Expires " + bookmarkUTC(pin.expires) + (go.disabled ? " · Requires the original target and loaded source view" : "");
        return status === "saved" ? pin.expires : Infinity;
      };
    });
    const refresh = () => {
      if (binding !== this.current || !binding?.()) return;
      const ms = elapsed();
      const next = Math.min(...updates.map(update => update(ms)));
      if (Number.isFinite(next)) this.timer = window.setTimeout(refresh, Math.max(1, next - reply.observed - ms));
    };
    refresh();
  }
}
