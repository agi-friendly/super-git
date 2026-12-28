// A page offset becomes a window-local native ticket in the bridge. No
// renderer-provided commit IDs, Git roots or saved records enter a query.
type SignalRequest =
  | { kind: "paths"; offset: number; prefixes: string[] }
  | { kind: "compare"; offset: number }
  | { kind: "mark" | "forget"; offset: number; review: string };

interface SignalMatch {
  sha: string;
  error: string | null;
  matches: string[];
  matched_count: number;
}

interface SignalRoot {
  name: string;
  object: string;
  tip: string;
  symbolic: string | null;
}

interface SignalReview {
  kind: "review";
  state: "current" | "new" | "empty" | "unset" | "unverified";
  roots: SignalRoot[];
  previous: SignalRoot[];
  new_ids: string[];
  reason: string | null;
  saved: number | null;
  review: string | null;
}

type SignalReply = SignalReview | { kind: "paths"; rows: SignalMatch[] };

interface SignalHost {
  nativeSignals: boolean;
  checkpoints: "profile" | "window" | "off";
  family?(repo: number): number | undefined;
  composing?(): boolean;
  reveal(index: number): void;
}

interface SignalRules {
  authors: string[];
  titles: string[];
  noKey: boolean;
  paths: string[];
}

function signalRules(authors: string, titles: string, noKey: boolean, lines: string): SignalRules {
  const bytes = (text: string) => new TextEncoder().encode(text).length;
  function terms(field: string) {
    const fragments = field.split(",").map(raw => raw.trim()).filter(Boolean);
    if (fragments.length > 16 || bytes(field) > 1024 || /\p{Cc}/u.test(field)) {
      throw new Error("Use up to 16 comma-separated fragments per field, within 1,024 UTF-8 bytes.");
    }
    return fragments;
  }
  // Preserve the original Git spelling. Human text and Git path bytes
  // intentionally have different normalization and comparison rules.
  const paths = [...new Set(lines.split("\n").filter(Boolean).map(raw => {
    const path = raw.replace(/\/$/, "");
    if (raw !== raw.trim() || bytes(raw) > 256 || /[\\:*?\[\]{}^$|\p{Cc}]/u.test(path) ||
        path.split("/").some(part => !part || part === "." || part === "..")) {
      throw new Error("Use literal relative paths, one per line, up to 256 UTF-8 bytes. No wildcards.");
    }
    return path;
  }))];
  if (paths.length > 16) throw new Error("Use up to 16 paths in this checkout.");
  return { authors: terms(authors), titles: terms(titles), noKey, paths };
}

function signalIssueKey(text: string) {
  // Keep Unicode letters on either side in the same word, including Hangul.
  return /(?:^|[^\p{L}\p{N}\p{M}_])[A-Za-z][A-Za-z0-9_]*-\d+(?![\p{L}\p{N}\p{M}_])|#\d+(?![\p{L}\p{N}\p{M}_])/u.test(text);
}

function signalSpelling(value: string) {
  // Keep bidi controls and line separators from impersonating a second
  // path or another root in the confirmation. Do not change stored bytes.
  return JSON.stringify(value).replace(/[\p{Bidi_Control}\u2028\u2029]/gu,
    char => "\\u" + char.charCodeAt(0).toString(16).padStart(4, "0"));
}

function signalEvidence(row: Commit, rules: SignalRules, result?: SignalMatch) {
  const kinds: string[] = [];
  const reasons: string[] = [];
  function include(kind: string, reason: string) {
    kinds.push(kind);
    reasons.push(reason);
  }
  for (const [kind, terms, value] of [
    ["Author", rules.authors, row.author], ["Title", rules.titles, row.subject],
  ] as const) {
    if (!terms.length) continue;
    const key = logSearchKey(value);
    const term = terms.find(t => key.includes(logSearchKey(t)));
    if (term) include(kind, kind + " contains “" + term + "”");
  }
  if (rules.noKey && !signalIssueKey(row.subject)) include("No key", "No issue key in the title");
  let unknown = false;
  const pending = !!rules.paths.length && !result;
  if (pending) reasons.push("Checking paths…");
  else if (rules.paths.length && result) {
    if (result.sha !== row.sha || result.error !== null || result.matches.length !== Math.min(4, result.matched_count)) {
      unknown = true;
      reasons.push("Paths unverified. " + (result.error || "Reload the log."));
    } else if (result.matched_count) {
      const names = result.matches.map(signalSpelling).join(", ");
      const remaining = result.matched_count - result.matches.length;
      include("Path", "Changed " + names + (remaining ? " and " + remaining + " more" : ""));
    }
  }
  return { kinds, reasons, unknown, pending };
}

function signalStatus(review: SignalReview) {
  switch (review.state) {
    case "new": return review.new_ids.length.toLocaleString() + " new in this scope";
    case "current": return "No new commits in this snapshot";
    case "unverified": return "Unverified · " + (review.reason || "Reload the log.");
    case "unset": return "No checkpoint for this checkout and scope";
    case "empty": return "No commits in this scope";
  }
}

function signalTargets(kind: string, rows: Commit[], evidence: Map<string, ReturnType<typeof signalEvidence>>,
                       added: Set<string>) {
  const hits: number[] = [];
  rows.forEach((row, i) => {
    const cue = evidence.get(row.sha);
    const any = !!cue?.kinds.length;
    const match = kind === "Any cue" ? any : kind === "Unverified paths" ? cue?.unknown :
      kind === "New" ? added.has(row.sha) : kind === "New with cues" ? added.has(row.sha) && any :
      cue?.kinds.includes(kind);
    if (match) hits.push(i);
  });
  return hits;
}

function signalNode<T extends keyof HTMLElementTagNameMap>(tag: T, text = "", id = "") {
  const node = document.createElement(tag);
  if (id) node.id = id;
  node.textContent = text;
  return node;
}

function signalButton(id: string, label: string, action: () => void) {
  const button = signalNode("button", label, id);
  button.type = "button";
  button.onclick = action;
  return button;
}

class LogSignals {
  private readonly opener = signalButton("signals-open", "Cues & Review…", () => this.open());
  private readonly bar = signalNode("div", "", "signals-bar");
  private readonly reason = signalNode("span", "", "signals-reason");
  private readonly kind = signalNode("select", "", "signals-kind");
  private readonly prior = signalButton("signals-previous", "Previous", () => this.move(-1));
  private readonly next = signalButton("signals-next", "Next", () => this.move(1));
  private readonly dialog = signalNode("dialog", "", "signals-dialog");
  private readonly title = signalNode("h2", "", "signals-title");
  private readonly authors = signalNode("input", "", "signals-authors");
  private readonly titles = signalNode("input", "", "signals-titles");
  private readonly paths = signalNode("textarea", "", "signals-paths");
  private readonly noKey = signalNode("input", "", "signals-no-key");
  private readonly error = signalNode("div", "", "signals-error");
  private readonly reviewArea = signalNode("div", "", "signals-review");
  private readonly compare = signalButton("signals-compare", "Compare checkpoint", () => void this.check("compare"));
  private readonly apply = signalButton("signals-apply", "Apply cues", () => this.configure());
  private readonly dismiss = signalButton("signals-dismiss", "Close", () => this.dialog.close());
  private rules = signalRules("", "", false, "");
  private readonly pathsByScope = new Map<string, string[]>();
  private selectedScope = "";
  private rows: Commit[] = [];
  private generation = 0;
  private active: SignalRequest["kind"] | null = null;
  private cache = new WeakMap<Commit, SignalMatch>();
  private evidence = new Map<string, ReturnType<typeof signalEvidence>>();
  private review?: SignalReview;
  private added = new Set<string>();
  private previous = new Set<string>();
  private targets: number[] = [];

  constructor(private history: LogHistory, private host: SignalHost) {
    this.opener.title = "Highlight independent cues and review this local history";
    document.querySelector(".jumps")!.prepend(this.opener);
    this.kind.setAttribute("aria-label", "Navigate matching loaded commits");
    this.kind.onchange = () => this.update();
    this.bar.hidden = true;
    this.bar.append(this.reason, this.kind, this.prior, this.next);
    const grid = document.getElementById("history")!;
    grid.before(this.bar);
    grid.addEventListener("keydown", event => {
      if (event.defaultPrevented || event.target !== grid || this.bar.hidden || !this.ready ||
          this.host.composing?.() || event.isComposing || event.keyCode === 229 ||
          event.altKey || event.shiftKey || event.ctrlKey === event.metaKey) return;
      if (event.key !== "[" && event.key !== "]") return;
      event.preventDefault();
      this.move(event.key === "[" ? -1 : 1);
    });
    this.prior.title = "Previous matching loaded commit (Command/Ctrl + [)";
    this.next.title = "Next matching loaded commit (Command/Ctrl + ])";
    this.dialog.setAttribute("aria-labelledby", this.title.id);
    this.dialog.addEventListener("cancel", event => {
      if (this.saving) event.preventDefault();
    });
    this.dialog.onclose = () => {
      this.stop();
      this.reviewArea.replaceChildren();
      this.scan();
    };
    document.body.append(this.dialog);
    const label = (text: string, field: HTMLElement) => {
      const label = signalNode("label", text);
      label.append(field);
      return label;
    };
    this.noKey.type = "checkbox";
    this.paths.rows = 3;
    this.paths.spellcheck = false;
    this.error.setAttribute("role", "alert");
    this.dialog.append(this.title,
      signalNode("p", "Cues stay in this window and never filter or reorder commits. Separate fragments with commas."),
      label("Author contains", this.authors), label("Title contains", this.titles),
      label("Title has no issue key", this.noKey));
    if (host.nativeSignals) {
      this.dialog.append(label("Changed paths · literal, one per line", this.paths),
        signalNode("p", "Case-sensitive. Merges compare to their first parent.", "signals-path-policy"));
    } else {
      this.opener.textContent = "Cues…";
      this.dialog.append(signalNode("p", "Changed-path cues and checkpoints are unavailable on this platform."));
    }
    this.dialog.append(this.apply);
    if (host.nativeSignals && host.checkpoints !== "off") {
      this.dialog.append(signalNode("h3", "Review checkpoint"),
        signalNode("p", "Compare this entire local scope. Checkpoints stay " +
          (host.checkpoints === "profile" ? "in this profile." : "in this window only, until it closes.")),
        this.compare, this.reviewArea);
    }
    this.dialog.append(this.error, this.dismiss);
  }

  // Workspace families represent a specific local instance. A new clone
  // with the same display name must never inherit these path preferences.
  private get pathScope() {
    const repo = this.history.repo;
    if (!repo?.identity) return "";
    const family = this.host.family?.(repo.id);
    return family === undefined ? "checkout:" + repo.identity : "family:" + family;
  }

  private get saving() { return this.active === "mark" || this.active === "forget"; }
  private get ready() { return !!this.history.snapshot && !this.history.busy && !this.history.error && !!this.history.rows.length; }

  private stop() {
    if (this.active) {
      const old = this.generation++;
      this.active = null;
      void window.sg.cancelSignals(old).catch(() => {});
    }
  }

  close() {
    this.stop();
    this.dialog.close();
    this.selectedScope = "";
    this.rows = [];
    this.cache = new WeakMap();
    this.evidence.clear();
    this.review = undefined;
    this.added.clear();
    this.previous.clear();
    this.pathsByScope.clear();
    this.rules = signalRules("", "", false, "");
    this.bar.hidden = true;
  }

  refresh() {
    const h = this.history;
    const scope = h.repo && h.snapshot ? JSON.stringify([h.repo.id, h.repo.identity, h.scope, h.snapshot]) : "";
    this.opener.disabled = !this.ready;
    const changed = scope !== this.selectedScope;
    if (changed || this.rows !== h.rows || h.error) {
      this.stop();
      if (this.dialog.open) this.dialog.close();
      if (changed || h.error) {
        this.selectedScope = scope;
        this.review = undefined;
        this.added.clear();
        this.previous.clear();
        this.cache = new WeakMap();
        this.rules.paths = this.pathsByScope.get(this.pathScope) ?? [];
      }
      this.rows = h.rows;
      this.update();
    } else this.describe();
    this.scan();
  }

  private open() {
    if (!this.ready) return;
    this.stop();
    this.title.textContent = this.history.repo!.name + " · " + this.history.scope;
    this.authors.value = this.rules.authors.join(", ");
    this.titles.value = this.rules.titles.join(", ");
    this.noKey.checked = this.rules.noKey;
    this.paths.value = this.rules.paths.join("\n");
    if (this.host.nativeSignals) {
      const scope = this.pathScope.startsWith("family:") ? "this local repository family" : "this checkout";
      document.getElementById("signals-path-policy")!.textContent =
        "Case-sensitive in " + scope + ". Merges compare to their first parent.";
    }
    this.error.textContent = "";
    this.setBusy();
    this.reviewArea.replaceChildren();
    this.dialog.showModal();
  }

  private configure() {
    try {
      const rules = signalRules(this.authors.value, this.titles.value, this.noKey.checked, this.paths.value);
      const identity = this.pathScope;
      if (!this.ready || !identity) return;
      if (rules.paths.length) this.pathsByScope.set(identity, rules.paths);
      else this.pathsByScope.delete(identity);
      this.rules = rules;
      this.cache = new WeakMap();
      this.update("Any cue");
      this.dialog.close();
    } catch (error) {
      this.error.textContent = String(error);
    }
  }

  private scan() {
    // One page at a time, only for the currently loaded, bounded log window.
    if (!this.ready || !this.host.nativeSignals || !this.rules.paths.length || this.active || this.dialog.open) return;
    const first = this.rows.findIndex(row => !this.cache.has(row));
    if (first < 0) return;
    const start = Math.floor(first / 100) * 100;
    const rows = this.rows.slice(start, start + 100);
    const generation = ++this.generation;
    this.active = "paths";
    const request: SignalRequest = { kind: "paths", offset: this.history.offset + start, prefixes: this.rules.paths };
    void window.sg.signals(generation, request).then(reply => {
      if (generation !== this.generation) return;
      if (reply.kind !== "paths" || reply.rows.length !== rows.length ||
          reply.rows.some((r, i) => r.sha !== rows[i].sha)) throw new Error("Unverified page");
      reply.rows.forEach((r, i) => this.cache.set(rows[i], r));
    }).catch(() => {
      if (generation !== this.generation) return;
      for (const row of rows) this.cache.set(row, {
        sha: row.sha, error: "Reload the log or reapply the cues to retry.", matches: [], matched_count: 0,
      });
    }).finally(() => {
      if (generation !== this.generation) return;
      this.active = null;
      this.update();
      this.scan();
    });
  }

  private setBusy() {
    this.apply.disabled = this.compare.disabled = this.active !== null;
    this.dismiss.disabled = this.saving;
  }

  private async check(kind: "compare" | "mark" | "forget") {
    if (!this.ready || !this.dialog.open || this.active) return;
    const offset = this.history.offset;
    const token = this.review?.review;
    if (kind !== "compare" && !token) return;
    const request: SignalRequest = kind === "compare" ? { kind, offset } : { kind, offset, review: token! };
    const generation = ++this.generation;
    this.active = kind;
    this.setBusy();
    this.error.textContent = "";
    this.reviewArea.textContent = "Verifying the complete local scope…";
    try {
      const reply = await window.sg.signals(generation, request);
      if (generation !== this.generation) return;
      if (reply.kind !== "review") throw new Error("Cannot verify the checkpoint.");
      this.review = reply;
      const verified = reply.state === "current" || reply.state === "new";
      this.added = new Set(verified ? reply.new_ids : []);
      this.previous = new Set(verified ? reply.previous.map(root => root.tip) : []);
      this.showReview(reply);
    } catch {
      if (generation !== this.generation) return;
      this.review = undefined;
      this.previous.clear();
      this.added.clear();
      this.reviewArea.textContent = "Checkpoint unverified. Compare again before continuing.";
      this.error.textContent = kind === "compare"
        ? "Reload this log or try a narrower scope."
        : "Saving could not be confirmed. Check the profile and compare again.";
    } finally {
      if (generation === this.generation) {
        this.active = null;
        this.setBusy();
        this.update("New");
      }
    }
  }

  private showReview(review: SignalReview) {
    this.reviewArea.replaceChildren(signalNode("strong", signalStatus(review)));
    if (review.saved !== null) {
      this.reviewArea.append(signalNode("span", " · Saved " + new Date(review.saved * 1000).toLocaleString()));
    }
    for (const [label, roots] of [["Current", review.roots], ["Saved", review.previous]] as const) {
      if (!roots.length) continue;
      const list = signalNode("pre");
      list.textContent = roots.map(r => signalSpelling(r.name) + (r.symbolic ? " → " + signalSpelling(r.symbolic) : "") +
        " · " + r.tip + (r.tip === r.object ? "" : " · object " + r.object)).join("\n");
      this.reviewArea.append(signalNode("h4", label + " local roots"), list);
    }
    if (!review.review) return;
    const acknowledge = signalNode("input", "", "signals-acknowledge");
    acknowledge.type = "checkbox";
    const note = signalNode("label", "I understand this covers every ancestor of the shown roots, including unloaded commits.");
    note.prepend(acknowledge);
    const save = signalButton("signals-mark", review.saved === null ? "Set checkpoint" : "Replace checkpoint", () => {
      if (acknowledge.checked) void this.check("mark");
    });
    const forget = signalButton("signals-forget", "Forget this checkpoint", () => {
      if (acknowledge.checked) void this.check("forget");
    });
    save.disabled = forget.disabled = true;
    acknowledge.onchange = () => { save.disabled = forget.disabled = !acknowledge.checked; };
    this.reviewArea.append(note);
    if (review.roots.length) this.reviewArea.append(save);
    if (review.saved !== null) this.reviewArea.append(forget);
  }

  private update(choice = this.kind.value) {
    const enabled = !!(this.rules.authors.length || this.rules.titles.length || this.rules.noKey || this.rules.paths.length);
    this.bar.hidden = !this.rows.length || (!enabled && !this.review);
    this.evidence.clear();
    if (enabled) {
      for (const row of this.rows) {
        const match = this.history.error ? {
          sha: row.sha, matches: [], matched_count: 0, error: "Reload the log.",
        } : this.cache.get(row);
        this.evidence.set(row.sha, signalEvidence(row, this.rules, match));
      }
    }
    const options = enabled ? ["Any cue", "Author", "Title", "No key"] : [];
    if (this.rules.paths.length) options.push("Path", "Unverified paths");
    if (this.review?.state === "new" || this.review?.state === "current") {
      options.push("New");
      if (enabled) options.push("New with cues");
    }
    this.prior.hidden = this.next.hidden = this.kind.hidden = !options.length;
    this.kind.replaceChildren(...options.map(value => signalNode("option", value)));
    if (options.includes(choice)) this.kind.value = choice;
    this.targets = signalTargets(this.kind.value, this.rows, this.evidence, this.added);
    for (const item of document.querySelectorAll<HTMLElement>("#space .commit")) {
      const row = this.rows[Number(item.dataset.index) - this.history.offset];
      if (row && row.sha === item.dataset.sha) this.decorate(item, row);
    }
    this.describe();
  }

  private describe() {
    if (this.bar.hidden) return;
    const disabled = !this.ready || !this.targets.length;
    this.prior.disabled = this.next.disabled = disabled;
    const text = [];
    if (this.review) text.push(signalStatus(this.review));
    if (this.evidence.size) {
      const rows = [...this.evidence.values()];
      const unknown = rows.filter(e => e.unknown).length;
      if (unknown) text.push(unknown + " unverified");
      if (rows.some(e => e.pending)) text.push("Checking paths…");
    }
    if (!this.kind.hidden) text.push(this.targets.length + " of " + this.rows.length + " loaded");
    const selected = this.rows[this.history.active];
    if (selected && this.history.selected.size === 1) {
      const evidence = this.evidence.get(selected.sha);
      if (this.added.has(selected.sha)) text.push("New since checkpoint");
      if (this.previous.has(selected.sha)) text.push("Saved tip");
      if (evidence) text.push(evidence.reasons.join(" · ") || "No cues matched");
    }
    this.reason.textContent = this.reason.title = text.join(" · ");
  }

  decorate(item: HTMLElement, row: Commit) {
    item.querySelector(".signal-badge")?.remove();
    const evidence = this.evidence.get(row.sha);
    const labels = evidence ? [...evidence.kinds] : [];
    if (evidence?.unknown) labels.push("Path ?");
    if (evidence?.pending) labels.push("Path…");
    if (this.added.has(row.sha)) labels.unshift("New");
    if (this.previous.has(row.sha)) labels.unshift("Saved tip");
    item.classList.toggle("signal-hit", !!labels.length);
    if (!labels.length) return;
    const badge = signalNode("span", labels.join(" · "));
    badge.className = "signal-badge";
    badge.title = [...labels, ...(evidence?.reasons ?? [])].join("\n");
    item.querySelector(".summary")?.parentElement?.prepend(badge);
  }

  private move(direction: number) {
    if (!this.ready || !this.targets.length) return;
    const current = this.history.active;
    const index = direction > 0 ? this.targets.find(i => i > current) ?? this.targets[0] :
      this.targets.slice().reverse().find(i => i < current) ?? this.targets[this.targets.length - 1];
    this.host.reveal(index);
  }
}
