interface Window {
  __TAURI_INTERNALS__: {
    invoke(command: "snapshot"): Promise<Snapshot>;
    invoke(command: "report", data: { ok: boolean }): Promise<void>;
  };
}

const columns: [Column, string][] = [
  ["branch", "Local branch"], ["subject", "Last commit"], ["committedAt", "Committer date"],
  ["authoredAt", "Author date"], ["status", "Worktree"], ["sha", "Tip SHA"],
  ["merged", "Tip in base"], ["upstream", "Tracking ref"], ["path", "Folder"],
];
const modes: Mode[] = ["all", "worktrees", "branches"];

function el(id: string): HTMLElement {
  return document.getElementById(id)!;
}

function cellValue(row: Row, column: Column): string {
  switch (column) {
    case "branch": return row.branch || "Detached HEAD";
    case "subject": return row.subject || "(no subject)";
    case "status": return statusText(row);
    case "path": return row.path?.split("/").pop() || "—";
    case "sha": return row.sha.slice(0, 12) || "Unknown";
    case "authoredAt":
    case "committedAt": return utc(row[column]);
    case "merged": return reachability(row);
    default: return row[column] || "—";
  }
}

function showDetails(row: Row | undefined): void {
  const details = el("details");
  details.replaceChildren();
  if (!row) return;
  const add = (name: string, value: string) => {
    const label = document.createElement("dt");
    const text = document.createElement("dd");
    label.textContent = name;
    text.textContent = value;
    details.append(label, text);
  };
  add("Branch", cellValue(row, "branch"));
  add("Tip SHA", row.sha || "Unknown");
  add("Subject", cellValue(row, "subject"));
  add("Tracking ref", row.upstream || "—");
  add("Worktree", row.path ?? "No worktree");
  const kind = row.main ? "Main · " : row.path !== null ? "Linked · " : "";
  add("Status", kind + statusText(row));
  add("Author date", row.authoredAt || "Unknown");
  add("Committer date", row.committedAt || "Unknown");
  add("Tip in base", reachability(row));
}

function display(snapshot: Snapshot): void {
  const search = el("search") as HTMLInputElement;
  const tbody = el("rows") as HTMLTableSectionElement;
  const base = el("base");
  base.textContent = "Base · " + snapshot.base + " · " + (snapshot.baseSha.slice(0, 12) || "Unknown");
  base.title = snapshot.base + " · " + (snapshot.baseSha || "Unknown");
  let mode: Mode = "all";
  let order: Order = { column: "committedAt", descending: true };
  // A detached checkout and multiple branches can share both SHA and subject.
  // Keep the original snapshot row identity across every local sort and filter.
  let selected: Row | undefined;
  let current: HTMLTableRowElement | undefined;
  let picked = false;

  function select(row: Row | undefined, tr?: HTMLTableRowElement): void {
    if (current) {
      current.tabIndex = -1;
      current.removeAttribute("aria-current");
    }
    selected = row;
    current = tr;
    if (tr) {
      tr.tabIndex = 0;
      tr.setAttribute("aria-current", "true");
    }
    showDetails(row);
  }

  function render(): void {
    const visible = visibleRows(snapshot.rows, mode, search.value, order);
    const fragment = document.createDocumentFragment();
    for (const row of visible) {
      const tr = document.createElement("tr");
      tr.tabIndex = -1;
      for (const [column] of columns) {
        const cell = tr.insertCell();
        cell.className = column;
        cell.textContent = cellValue(row, column);
        cell.title = column === "sha" || column === "path" || dateColumn(column) ? row[column] || "" : cell.textContent;
        if (column === "status") cell.dataset.state = row.status;
      }
      tr.onclick = () => {
        picked = true;
        select(row, tr);
        tr.focus({ preventScroll: true });
      };
      tr.onkeydown = event => {
        if (event.isComposing || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        let index = tr.sectionRowIndex;
        switch (event.key) {
          case "ArrowUp": index--; break;
          case "ArrowDown": index++; break;
          case "Home": index = 0; break;
          case "End": index = visible.length - 1; break;
          default: return;
        }
        event.preventDefault();
        const next = tbody.rows[index];
        if (next) {
          picked = true;
          select(visible[index], next);
          next.focus({ preventScroll: true });
          next.scrollIntoView({ block: "nearest", inline: "nearest" });
        }
      };
      fragment.append(tr);
    }
    tbody.replaceChildren(fragment);
    // Keep an explicit selection visible through a sort. With only the
    // default highlight, start at the new first row so the order is clear.
    const previous = picked && selected ? visible.indexOf(selected) : -1;
    picked = previous >= 0;
    const index = Math.max(0, previous);
    select(visible[index], tbody.rows[index]);
    if (picked) current?.scrollIntoView({ block: "nearest", inline: "nearest" });
    else document.querySelector("main")!.scrollTop = 0;
    el("empty").hidden = visible.length > 0;
    el("count").textContent = visible.length + " of " + snapshot.rows.length;
    for (const item of modes) el(item).setAttribute("aria-pressed", String(item === mode));
    for (const [column] of columns) {
      const header = el(column);
      if (column !== order.column) header.removeAttribute("aria-sort");
      else header.setAttribute("aria-sort", order.descending ? "descending" : "ascending");
    }
  }

  for (const [column, label] of columns) {
    const header = document.createElement("th");
    header.id = column;
    header.scope = "col";
    const button = document.createElement("button");
    button.textContent = label;
    if (column === "upstream") button.title = "Configured upstream name only. No remote contact or freshness check.";
    if (column === "merged") button.title = "Is this tip reachable from the displayed local base?";
    button.onclick = () => {
      order = { column, descending: column === order.column ? !order.descending : dateColumn(column) };
      render();
    };
    header.append(button);
    el("columns").append(header);
  }
  for (const item of modes) el(item).onclick = () => { mode = item; render(); };
  search.oninput = event => {
    if (!(event instanceof InputEvent && event.isComposing)) render();
  };
  search.addEventListener("compositionend", render);
  render();
}

window.addEventListener("DOMContentLoaded", async () => {
  let check = false;
  let ok = false;
  try {
    const snapshot = await window.__TAURI_INTERNALS__.invoke("snapshot");
    check = snapshot.check;
    display(snapshot);
    if (check) checkDisplay(snapshot);
    ok = true;
  } catch {
    el("rows").replaceChildren();
    el("details").replaceChildren();
    el("failure").hidden = false;
    el("count").textContent = "Unavailable";
  }
  if (check) await window.__TAURI_INTERNALS__.invoke("report", { ok });
});
