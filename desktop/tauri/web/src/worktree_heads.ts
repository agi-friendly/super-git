// A point-in-time display of approved catalog slots. No picker, Git read,
// persistent cache or navigation capability belongs to this projection.
interface WorktreeRow {
  id: number;
  name: string;
  alias: string | null;
  path: string | null;
  main: boolean;
  viewing: boolean;
  target: boolean;
  branch: string | null;
  sha: string | null;
  subject: string | null;
  timestamp: number | null;
  state: "checked" | "unborn" | "unchecked" | "unavailable";
  evidence: "log" | "ref" | "none";
}

interface WorktreeTip {
  branch: string | null;
  sha: string | null;
}

interface SeenCommit {
  subject: string | null;
  timestamp: number | null;
}

function validWorktreeTip(tip: WorktreeTip): boolean {
  return (tip.sha === null || (/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(tip.sha) && !/^0+$/.test(tip.sha))) &&
    (tip.branch === null ? tip.sha !== null : tip.branch.length > 0 && !/\p{Cc}/u.test(tip.branch));
}

function seenCommit(row: Pick<Commit, "subject"> & {timestamp: number | null}): SeenCommit {
  // A giant subject must not keep an entire history page alive.
  return {
    subject: row.subject.length <= 1024 ? row.subject : null,
    timestamp: row.timestamp !== null && Number.isSafeInteger(row.timestamp) &&
      Math.abs(row.timestamp) <= 8_640_000_000_000 ? row.timestamp : null,
  };
}

interface HeadObservation {
  path: string;
  family: number;
  head: WorktreeTip;
  commit?: SeenCommit;
}

// A family can share a branch tip, never evidence that a particular
// worktree is on that branch. The latter needs its own observation.
interface FamilyTip extends SeenCommit {
  from: number;
  branch: string;
  sha: string;
}

class WorktreeHeads {
  private readonly observations = new Map<number, HeadObservation>();
  private readonly refs = new Map<number, FamilyTip>();
  // Only an open source tab can have supplied family metadata. A
  // catalog refresh may replace thousands of other slots in one pass.
  private readonly providers = new Set<number>();
  private generation = 0;

  private forget(id: number) {
    this.observations.delete(id);
    this.dropTips(id);
  }

  private dropTips(id: number) {
    if (!this.providers.delete(id)) return;
    for (const [member, tip] of this.refs) if (tip.from === id) this.refs.delete(member);
  }

  clear() {
    ++this.generation;
    this.observations.clear();
    this.refs.clear();
    this.providers.clear();
  }

  // Only explicit checks can replace a Work reload. A layout response
  // (e.g. starring a family) can contain older labels for unrelated rows.
  reconcile(state: WorkspaceSnapshot, request?: OrganizerRequest, previous = state.viewing) {
    if (request?.kind === "register") return this.clear();
    ++this.generation;
    const live = new Map(state.entries.filter(entry => entry.available && entry.path).map(entry => [entry.id, entry]));
    for (const [id, seen] of this.observations) {
      const entry = live.get(id);
      if (!entry || seen.path !== entry.path || seen.family !== entry.family) this.forget(id);
      else if (!state.tabs.includes(id)) {
        delete seen.commit;
        this.dropTips(id);
      }
    }
    for (const id of this.refs.keys()) if (!live.has(id)) this.refs.delete(id);

    const action = request?.kind === "layout" ? request.action : undefined;
    const checked = action && (action.kind === "open" || action.kind === "select" || action.kind === "pin")
      ? action.repo : state.viewing !== previous ? state.viewing : null;
    for (const [id, entry] of live) {
      if (request?.kind !== "verify" && id !== checked) continue;
      const tip = entry.checkedHead;
      const seen = this.observations.get(id);
      if (seen && tip && seen.head.sha === tip.sha && seen.head.branch === tip.branch) continue;
      this.forget(id);
      if (entry.path && tip && validWorktreeTip(tip)) {
        this.observations.set(id, {family: entry.family, path: entry.path, head: tip});
      }
    }
  }

  reject(request: OrganizerRequest) {
    if (request.kind === "layout") {
      const action = request.action;
      if (action.kind === "open" || action.kind === "select" || action.kind === "pin") {
        ++this.generation;
        this.forget(action.repo);
      } else if (action.kind === "close" || action.kind === "reopen" || action.kind === "openSpace") {
        // Without a successful layout response the next viewed slot is unknown.
        this.clear();
      }
    } else if (request.kind === "verify" || request.kind === "register") this.clear();
  }

  opening(state: WorkspaceSnapshot, id: number, current: () => WorkspaceSnapshot | null) {
    const generation = ++this.generation;
    this.forget(id);
    const entry = state.entries.find(row => row.id === id);
    return (page: Page) => {
      const head = {sha: page.head, branch: page.branch};
      if (generation !== this.generation || current() !== state || state.viewing !== id ||
          !state.tabs.includes(id) || !entry?.available || !entry.path ||
          page.repo !== id || page.identity !== "checkout-" + id || !page.snapshot ||
          page.offset !== 0 || !validWorktreeTip(head)) return;

      // A selected tag, remote tip, restored row or first ALL row may
      // differ from the checkout. Match immutable object IDs only.
      const commit = page.commits.find(row => row.sha === page.head);
      this.observations.set(id, {family: entry.family, path: entry.path, head, commit: commit && seenCommit(commit)});
      this.providers.add(id);
      const local = new Map<string, Reference>();
      for (const ref of page.refs) {
        if (ref.kind === "local" && !ref.symbolic && ref.tip && ref.object === ref.tip) local.set(ref.name, ref);
      }
      for (const member of state.entries) {
        if (member.family !== entry.family || !member.available || !member.path) continue;
        // Keep only a registered local branch's metadata. Never retain
        // the complete ref catalog or match a remote or tag by short name.
        this.refs.delete(member.id);
        const observed = this.observations.get(member.id);
        const branch = observed ? observed.head.branch : member.branch;
        const ref = branch && local.get("refs/heads/" + branch);
        if (branch && ref && ref.tip) this.refs.set(member.id,
          {from: id, branch, sha: ref.tip, ...seenCommit(ref)});
      }
    };
  }

  rows(state: WorkspaceSnapshot): WorktreeRow[] {
    return state.entries.map(entry => {
      const {id, name, alias, path, main} = entry;
      const row: WorktreeRow = {
        id, name, alias, path, main, viewing: id === state.viewing, target: id === state.target,
        branch: null, sha: null, subject: null, timestamp: null,
        state: entry.available && path ? "unchecked" : "unavailable", evidence: "none",
      };
      if (row.state === "unavailable") return row;
      const observation = this.observations.get(id);
      const seen = observation?.path === path && observation.family === entry.family ? observation : undefined;
      const tip = seen?.head;
      if (!tip || !validWorktreeTip(tip)) return row;
      row.branch = tip.branch;
      row.sha = tip.sha;
      row.state = tip.sha ? "checked" : "unborn";
      if (!tip.sha) return row;
      if (seen?.commit && state.tabs.includes(id)) {
        return {...row, ...seen.commit, evidence: "log"};
      }
      const ref = this.refs.get(id);
      if (ref && ref.sha === tip.sha && ref.branch === tip.branch && state.tabs.includes(ref.from) &&
          this.observations.get(ref.from)?.family === entry.family) {
        return {...row, subject: ref.subject, timestamp: ref.timestamp, evidence: "ref"};
      }
      return row;
    });
  }
}
