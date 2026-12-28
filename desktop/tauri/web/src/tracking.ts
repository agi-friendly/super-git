// Only the native host knows the approved parent identities and member
// generations. Display paths must never come back as a request for access.
type TrackingRequest = { repo: number; revision: number } & (
  { kind: "preview" | "refresh" | "stop" } | { kind: "confirm"; token: string });
interface TrackingRow {
  path: string;
  branch: string;
  main: boolean;
  status: string;
  available: boolean;
  locked: boolean;
  detached: boolean;
  prunable: boolean;
}
interface TrackingResult {
  repo: number;
  token: string | null;
  parents: string[];
  entries: TrackingRow[];
  excluded: number;
  workspace: WorkspaceSnapshot | null;
}
type TrackingSend = (request: TrackingRequest, signal: AbortSignal) => Promise<TrackingResult>;

function trackingStatus(row: TrackingRow) {
  switch (row.status) {
    case "ready": return row.available ? "Verified" : "Unavailable";
    case "new": return row.available ? "New · Review separately to register" : "Unavailable";
    case "changed": return "Identity changed";
    case "missing": return "Missing";
    case "blocked": return "Blocked";
    case "prunable": return "Prunable";
    default: return "Unavailable";
  }
}

function trackingReport(report: TrackingResult, tracked: boolean) {
  const list = managerNode("div", "tracking-report");
  list.tabIndex = 0;
  list.setAttribute("role", "region");
  list.setAttribute("aria-label", "Family scope and worktrees");
  list.append(managerNode("strong", "", tracked ? "Saved parent folders" : "Proposed parent folders"));
  for (const path of report.parents) list.append(managerNode("div", "mgr-path tracking-parent", path));
  list.append(managerNode("strong", "", "Worktrees in scope"));
  for (const entry of report.entries) {
    const row = managerNode("div", "tracking-row");
    const heading = managerNode("div", "mgr-line");
    heading.append(managerNode("strong", "", entry.main ? "Main" : "Linked"));
    if (entry.branch) heading.append(managerNode("span", "mgr-branch", entry.branch));
    heading.append(managerNode("span", entry.available ? "mgr-muted" : "mgr-unavailable", trackingStatus(entry)));
    if (entry.locked) heading.append(managerNode("span", "mgr-badge", "Locked"));
    if (entry.detached) heading.append(managerNode("span", "mgr-badge", "Detached"));
    if (entry.prunable && entry.status !== "prunable") heading.append(managerNode("span", "mgr-badge", "Prunable"));
    row.append(heading, managerNode("span", "mgr-path", entry.path));
    list.append(row);
  }
  return list;
}

class TrackingPane {
  private job = Promise.resolve();

  constructor(
    private readonly workspace: () => WorkspaceSnapshot,
    private readonly send: TrackingSend,
    private readonly publish: (snapshot: WorkspaceSnapshot) => void,
  ) {}

  settled() { return this.job; }

  button(entry: WorkspaceEntry) {
    // Keep Stop available even if a tracked main has disappeared.
    const tracked = entry.tracking === "on";
    if (!entry.main || !(tracked || (entry.available && entry.tracking === "off"))) return;
    const button = managerButton(tracked ? "Tracked…" : "Track Family…", () => this.open(entry),
      (tracked ? "Manage family tracking" : "Preview family tracking") + " · " + entry.name);
    button.dataset.track = String(entry.id);
    button.setAttribute("aria-haspopup", "dialog");
    return button;
  }

  private open(entry: WorkspaceEntry) {
    const initial = this.workspace();
    if (document.querySelector("dialog[open]:not([data-space])") || !initial.entries.includes(entry)) return;
    const tracked = entry.tracking === "on";
    const repo = entry.id;
    const revision = initial.revision;
    const dialog = managerNode("dialog", "mgr-dialog");
    const title = managerNode("h2", "", (tracked ? "Tracked family" : "Track family") + " · " + entry.name);
    const text = managerNode("p", "", tracked ?
      "Recheck this family within its saved folders. Stopping removes only its tracking rule." :
      "Save these parent folders for manual checks of this family. Only direct children are in scope.");
    const hint = managerNode("p", "mgr-muted", "Tracking never adds worktrees, opens tabs or changes Git.");
    const status = managerNode("div");
    const report = managerNode("div", "tracking-scroll");
    const actions = managerNode("div", "mgr-actions");
    const cancel = managerButton(tracked ? "Close" : "Cancel", close, "", "tracking-close");
    const check = managerButton(tracked ? "Recheck" : "Preview Again", read, "", "tracking-check");
    const submit = managerButton(tracked ? "Stop Tracking" : "Confirm Tracking", save, "", "tracking-save");
    const host = this;
    let pending: AbortController | undefined;
    let preview: AbortController | undefined;
    let saving = false;
    let token: string | null = null;

    dialog.id = "tracking-dialog";
    title.id = "tracking-title";
    dialog.setAttribute("aria-labelledby", title.id);
    status.id = "tracking-status";
    status.setAttribute("role", "status");
    actions.append(cancel, check, submit);
    submit.disabled = !tracked;
    dialog.append(title, managerNode("span", "mgr-path", entry.path || ""), text, hint, status, report, actions);
    dialog.oncancel = event => { event.preventDefault(); close(); };
    document.body.append(dialog);
    dialog.showModal();
    if (!tracked) read();

    function close() {
      if (saving) return;
      pending?.abort();
      preview?.abort();
      token = null;
      dialog.close();
      dialog.remove();
    }

    function read() {
      request({kind: tracked ? "refresh" : "preview", repo, revision});
    }

    function save() {
      if (tracked) request({kind: "stop", repo, revision});
      else if (token) request({kind: "confirm", repo, revision, token});
    }

    function request(action: TrackingRequest) {
      if (!dialog.open || pending) return;
      if (host.workspace().revision !== revision) {
        status.textContent = "The catalog changed. Close this review and reopen it.";
        check.disabled = submit.disabled = true;
        return;
      }
      // Each approval consumes one exact preview, including a failed save.
      if (action.kind !== "confirm") preview?.abort();
      preview = undefined;
      token = null;
      saving = action.kind === "confirm" || action.kind === "stop";
      cancel.disabled = saving;
      check.disabled = submit.disabled = true;
      report.replaceChildren();
      status.className = "mgr-muted";
      status.textContent = saving ? "Saving tracking settings…" : "Checking local worktrees…";
      pending = new AbortController();
      const { signal } = pending;
      host.job = host.send(action, signal).then(result => {
        if (signal.aborted || !dialog.open) return;
        if (result.repo !== repo || host.workspace().revision !== revision) throw Error();
        if (saving) {
          const snapshot = result.workspace;
          const saved = snapshot?.entries.find(row => row.id === repo);
          if (!snapshot || snapshot.revision <= revision || saved?.tracking !== (tracked ? "off" : "on")) throw Error();
          pending = undefined;
          saving = false;
          close();
          host.publish(snapshot);
          document.querySelector<HTMLButtonElement>('button[data-track="' + repo + '"]')?.focus({preventScroll: true});
          return;
        }
        const main = result.entries.filter(row => row.main);
        if (!result.parents.length || main.length !== 1 || !main[0].available || main[0].path !== entry.path ||
            (!tracked && !result.token)) throw Error();
        report.append(trackingReport(result, tracked));
        status.textContent = result.entries.length + " in scope · " + result.excluded + " excluded";
        // Closing an already loaded preview also revokes its native ticket.
        if (!tracked) {
          token = result.token;
          preview = pending;
        }
      }).catch(() => {
        if (signal.aborted || !dialog.open) return;
        if (action.kind === "preview") pending?.abort();
        status.className = "mgr-unavailable";
        status.textContent = saving ? "Could not confirm the save. Close and review the family again." :
          "Cannot verify the family. Check the registered folders and try again.";
      }).finally(() => {
        if (!dialog.open) return;
        pending = undefined;
        saving = cancel.disabled = false;
        check.disabled = host.workspace().revision !== revision;
        submit.disabled = check.disabled || (!tracked && !token);
      });
    }
  }
}
