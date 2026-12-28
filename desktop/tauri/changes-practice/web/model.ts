type Side = "staged" | "unstaged";
interface ChangeRow {
  path: string;
  original: string | null;
  index: string;
  worktree: string;
  conflict: false;
}
interface CheckoutStatus {
  check: boolean;
  snapshot: string;
  head: string;
  branch: string;
  rows: ChangeRow[];
}
interface CompareRequest {
  snapshot: string;
  row: number;
  side: Side;
}
type Comparison = CompareRequest & { patch: string };

function validStatus(list: CheckoutStatus): boolean {
  if (!list || typeof list.check !== "boolean" || list.branch !== "main" ||
      typeof list.head !== "string" || !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(list.head) ||
      typeof list.snapshot !== "string" || !list.snapshot || !Array.isArray(list.rows)) return false;
  // This fixture is never clean. Don't turn an absent or partial response
  // into an assurance that its index and working tree agree.
  if (list.rows.length !== 8) return false;
  const seen = new Set<string>();
  for (const file of list.rows) {
    if (!file || file.conflict !== false || typeof file.path !== "string" || !file.path ||
        seen.has(file.path) || typeof file.index !== "string" || typeof file.worktree !== "string" ||
        file.index.length !== 1 || file.worktree.length !== 1 ||
        !["M ", " M", "MM", " D", "R ", "??"].includes(file.index + file.worktree)) return false;
    if (file.index === "R" ? typeof file.original !== "string" || !file.original : file.original !== null) return false;
    seen.add(file.path);
  }
  return true;
}

function hasSide(file: ChangeRow, side: Side) {
  return side === "staged" ? file.index !== " " && file.index !== "?" : file.worktree !== " ";
}

function matches(file: ChangeRow, filter: string, search: string): boolean {
  if ((filter === "staged" || filter === "unstaged") && !hasSide(file, filter)) return false;
  const query = search.normalize("NFC").toLowerCase();
  return [file.path, file.original ?? ""].some(path => path.normalize("NFC").toLowerCase().includes(query));
}

function stateLabel(file: ChangeRow): string {
  if (file.index === "?") return "Untracked";
  if (file.index === "R") return "Renamed";
  if (file.worktree === "D") return "Deleted";
  if (file.index === "M" && file.worktree === "M") return "MM · Staged + unstaged";
  return file.index === "M" ? "Staged" : "Unstaged";
}

function pathLabel(path: string): string {
  return path.replace(/[\\\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/gu,
    ch => ch === "\\" ? "\\\\" : "\\u" + ch.charCodeAt(0).toString(16).padStart(4, "0"));
}

function fileTitle(file: ChangeRow) {
  return (file.original ? pathLabel(file.original) + " → " : "") + pathLabel(file.path);
}

class Comparisons {
  private active?: CompareRequest;

  clear() {
    this.active = undefined;
  }

  // Even two requests for the same file and side may finish out of order.
  // The current request object gates both successful and refused responses.
  async read(request: CompareRequest, load: (request: CompareRequest) => Promise<Comparison>,
             publish: (patch: string | null) => void) {
    this.active = request;
    let patch: string | null = null;
    try {
      const result = await load(request);
      if (result.snapshot === request.snapshot && result.row === request.row &&
          result.side === request.side && typeof result.patch === "string" && result.patch) {
        patch = result.patch;
      }
    } catch {
      // Native diagnostics are not display data.
    }
    if (request === this.active) publish(patch);
  }
}
