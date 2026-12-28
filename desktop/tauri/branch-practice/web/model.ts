type Status = "clean" | "dirty" | "unknown" | "unavailable" | "none";
interface Row {
  branch: string;
  upstream: string | null;
  sha: string;
  subject: string;
  authoredAt: string;
  committedAt: string;
  path: string | null;
  status: Status;
  merged: boolean | null;
  main: boolean;
  locked: boolean;
}

interface Snapshot { check: boolean; rows: Row[]; base: string; baseSha: string }
type Mode = "all" | "branches" | "worktrees";
type Column = Exclude<keyof Row, "main" | "locked">;
type Order = { column: Column; descending: boolean };

const statuses: Record<Status, string> = {
  clean: "Clean", dirty: "Dirty", unknown: "Unknown", unavailable: "Unavailable", none: "No worktree",
};
function statusText(row: Row): string {
  return statuses[row.status] + (row.locked ? " · Locked" : "");
}

function reachability(row: Row): string {
  return row.merged === null ? "Unknown" : row.merged ? "Yes" : "No";
}

function dateColumn(column: Column): column is "authoredAt" | "committedAt" {
  return column === "authoredAt" || column === "committedAt";
}

function utc(value: string): string {
  const time = Date.parse(value);
  return Number.isFinite(time) ? new Date(time).toISOString().slice(0, 19).replace("T", " ") : "Unknown";
}

function sortValue(row: Row, column: Column): number | string | null {
  switch (column) {
    case "authoredAt":
    case "committedAt": {
      const time = Date.parse(row[column]);
      return Number.isFinite(time) ? time : null;
    }
    case "status": return statusText(row);
    case "merged": return row.merged === null ? null : Number(row.merged);
    default: return row[column] || null;
  }
}

function searchKey(text: string): string {
  return text.normalize("NFC").toLowerCase();
}

function visibleRows(rows: Row[], mode: Mode, query: string, order: Order): Row[] {
  const key = searchKey(query.trim());
  const result = rows.filter(row => {
    if (mode === "branches" && !row.branch) return false;
    if (mode === "worktrees" && row.path === null) return false;
    return !key || [row.branch || "Detached HEAD", row.upstream, row.subject, row.sha, row.path]
      .some(value => value !== null && searchKey(value).includes(key));
  });
  // Equal instants keep the snapshot order. Missing values always follow verified ones.
  return result.sort((a, b) => {
    const left = sortValue(a, order.column);
    const right = sortValue(b, order.column);
    if (left === right) return 0;
    if (left === null) return 1;
    if (right === null) return -1;
    return (left < right ? -1 : 1) * (order.descending ? -1 : 1);
  });
}
