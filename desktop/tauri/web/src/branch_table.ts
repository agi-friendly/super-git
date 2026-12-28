// The same branch order and search rules apply to both read-only views.
namespace BranchTable {
  export type Status = "clean" | "dirty" | "unknown" | "unavailable" | "none";
  export interface Row {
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

  export interface Snapshot { check: boolean; rows: Row[]; base: string; baseSha: string }
  export type Mode = "all" | "branches" | "worktrees";
  export type Column = Exclude<keyof Row, "main" | "locked">;
  export type Order = { column: Column; descending: boolean };

  export const statuses: Record<Status, string> = {
    clean: "Clean", dirty: "Dirty", unknown: "Unknown", unavailable: "Unavailable", none: "No worktree",
  };
  export function statusText(row: Row): string {
    return statuses[row.status] + (row.locked ? " · Locked" : "");
  }

  export function reachability(row: Row): string {
    return row.merged === null ? "Unknown" : row.merged ? "Yes" : "No";
  }

  export function dateColumn(column: Column): column is "authoredAt" | "committedAt" {
    return column === "authoredAt" || column === "committedAt";
  }

  export function utc(value: string): string {
    const time = Date.parse(value);
    return Number.isFinite(time) ? new Date(time).toISOString().slice(0, 19).replace("T", " ") : "Unknown";
  }

  export function sortValue(row: Row, column: Column): number | string | null {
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

  export function searchKey(text: string): string {
    return text.normalize("NFC").toLowerCase();
  }

  export function visibleRows(rows: Row[], mode: Mode, query: string, order: Order): Row[] {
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
}
