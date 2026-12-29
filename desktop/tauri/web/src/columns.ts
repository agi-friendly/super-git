// Stable IDs keep per-profile layout independent of translated labels or repo data.
const logFields = {
  Graph:      { title: "Graph",              width: 88,  min: 88 },
  Subject:    { title: "Subject",            width: 410, min: 175 },
  Author:     { title: "Author",             width: 125, min: 75 },
  Commit:     { title: "Commit",             width: 90,  min: 88 },
  Date:       { title: "Commit Date",        width: 105, min: 104 },
  Committer:  { title: "Committer",          width: 140, min: 88 },
  AuthorTime: { title: "Author Date & Time", width: 210, min: 140 },
  CommitTime: { title: "Commit Date & Time", width: 210, min: 140 },
  Source:     { title: "Source",             width: 150, min: 88 },
  Refs:       { title: "Refs",               width: 180, min: 88 },
  FullSha:    { title: "Full SHA",           width: 320, min: 100 },
};

type LogColumnId = keyof typeof logFields;
const logFieldIds = Object.keys(logFields) as LogColumnId[];
interface LogColumnLayout {
  version: 1;
  order: LogColumnId[];
  visible: LogColumnId[];
  widths: Partial<Record<LogColumnId, number>>;
}

interface LogColumnsHost {
  workspace(): WorkspaceSnapshot | null;
  refs(sha: string): Reference[];
  composing(): boolean;
  repaint(): void;
  save(layout: LogColumnLayout | null): void;
  details?(action: "details" | "message"): void;
  pinChangedFiles?(): void;
  pinSingleOnly?: boolean;
  check: boolean;
  contextPreview: boolean;
}

function logWidth(id: LogColumnId, value: number) {
  return Math.max(logFields[id].min, Math.min(id === "Subject" ? 4000 : 1600, Math.round(value)));
}

function informativeLog(ids: readonly LogColumnId[]) {
  return ids.some(id => id !== "Graph" && id !== "Source");
}

function logLayout(saved?: LogColumnLayout | null): LogColumnLayout {
  const fallback: LogColumnLayout = {
    version: 1, order: [...logFieldIds], visible: logFieldIds.slice(0, 5), widths: {},
  };
  // An invalid presentation setting cannot prevent opening a verified log.
  function valid(ids: LogColumnId[]) {
    return Array.isArray(ids) && ids.length <= logFieldIds.length &&
      ids.every(id => logFieldIds.includes(id)) && new Set(ids).size === ids.length;
  }
  if (saved?.version !== 1 || !valid(saved.order) || saved.order.length !== logFieldIds.length ||
      !valid(saved.visible) || !informativeLog(saved.visible)) return fallback;
  const widths: LogColumnLayout["widths"] = {};
  for (const id of logFieldIds) {
    const value = saved.widths?.[id];
    if (typeof value === "number" && logWidth(id, value) === value) widths[id] = value;
  }
  return { version: 1, order: [...saved.order], visible: [...saved.visible], widths };
}

function visibleLogFields(layout: LogColumnLayout) {
  return layout.order.filter(id => layout.visible.includes(id));
}

function logSource(repo: Repository | null, state: WorkspaceSnapshot | null) {
  const entry = state?.entries.find(row => row.id === repo?.id);
  const label = entry?.alias || entry?.name || repo?.name || "";
  if (!entry || !state) return { label, path: null };
  const duplicate = state.entries.some(row => row.id !== entry.id && (row.alias || row.name) === label);
  // A checkout number is unique even if both alias and folder name collide.
  // A label is never a substitute for a missing or unverified exact path.
  return {
    label: duplicate ? label + " · " + entry.name + " (#" + entry.id + ")" : label,
    path: state.viewing === entry.id && entry.available ? entry.path : null,
  };
}

function logBadges(row: Commit, head: string | null, refs: Reference[],
                   scope = "HEAD", branch: string | null = null) {
  return referenceBadges(row.sha, head, refs, scope, branch);
}

function logText(id: LogColumnId, row: Commit, source: string, badges: ReturnType<typeof logBadges>, split: boolean) {
  function labels() {
    const visible = badges.slice(0, 2).map(tag => tag.label);
    if (badges.length > 2) visible.push("+" + (badges.length - 2));
    return visible.join(" ");
  }
  switch (id) {
    case "Graph": return "";
    case "Subject": return (badges.length && !split ? labels() + " " : "") + (row.subject || "(no subject)");
    case "Refs": return labels();
    case "Commit": return row.sha.slice(0, 10);
    case "FullSha": return row.sha;
    case "Source": return source;
    case "Author": return row.author;
    case "Committer": return row.committer;
    case "Date": return row.date;
    case "AuthorTime": return row.authored_at;
    case "CommitTime": return row.committed_at;
  }
}

type LogCopyAction = "rows" | "sha" | "subject" | "paths" | "message";

function logSelection(history: LogHistory) {
  if (!history.repo?.available || !history.snapshot || history.error || history.busy || !history.selected.size) return;
  const rows = history.rows.filter(row => history.selected.has(row.sha));
  if (rows.length !== history.selected.size || new Set(rows.map(row => row.sha)).size !== rows.length ||
      rows.some(row => !/^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(row.sha))) return;
  return {
    repo: history.repo, revision: history.revision, snapshot: history.snapshot,
    scope: history.scope, head: history.head, branch: history.branch, rows,
  };
}

type LogSelection = NonNullable<ReturnType<typeof logSelection>>;
interface LogMessage {
  selection: LogSelection;
  text: string;
}

function sameLogSelection(before: LogSelection, after: LogSelection | undefined) {
  return after && before.repo === after.repo && before.revision === after.revision &&
    before.snapshot === after.snapshot && before.scope === after.scope && before.head === after.head &&
    before.branch === after.branch &&
    before.rows.length === after.rows.length && before.rows.every((row, i) => row === after.rows[i]);
}

function logCopyText(action: LogCopyAction, selection: LogSelection, layout: LogColumnLayout,
                     host: Pick<LogColumnsHost, "refs" | "workspace">, message?: LogMessage): string | null {
  const { rows, repo, head } = selection;
  const source = logSource(repo, host.workspace());
  const fields = visibleLogFields(layout).filter(id => id !== "Graph");
  const split = fields.includes("Refs");
  const lines: string[] = [];
  const encoder = new TextEncoder();
  let bytes = 0;
  for (const row of rows) {
    let line: string;
    switch (action) {
      case "rows": {
        const badges = logBadges(row, head, host.refs(row.sha), selection.scope, selection.branch);
        line = fields.map(id => logText(id, row, source.label, badges, split)
          .replace(/[\t\r\n\v\f\u0085\u2028\u2029]/g, " ")).join("\t");
        break;
      }
      case "sha": line = row.sha; break;
      case "subject": line = row.subject; break;
      case "message":
        if (rows.length !== 1 || !message || !sameLogSelection(message.selection, selection)) return null;
        line = message.text;
        break;
      case "paths":
        // Printable aliases and escaped paths must never be pasted as real paths.
        if (!source.path || /[\t\r\n\v\f\u0085\u2028\u2029]/.test(source.path)) return null;
        line = source.path + "\t" + row.sha;
        break;
    }
    bytes += encoder.encode(line).length + (lines.length ? 1 : 0);
    if (bytes > 8 * 1024 * 1024) return null;
    lines.push(line);
  }
  return lines.join("\n") || null;
}

function columnButton(label: string, invoke: (event: MouseEvent) => void) {
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = label;
  button.onclick = invoke;
  return button;
}

class LogColumns {
  private readonly grid = ui("history");
  private readonly scroll = ui("scroll");
  private readonly header = this.grid.querySelector<HTMLElement>(".columns")!;
  private readonly headings = document.createElement("div");
  private readonly options = document.createElement("dialog");
  private readonly actions = document.createElement("dialog");
  private readonly status = document.createElement("span");
  private readonly copy = columnButton("Copy", event => this.openCopy(event));
  private readonly records = new WeakMap<HTMLElement, Commit>();
  private layout: LogColumnLayout;
  private source = "";
  private readonly preview?: CopyContextPreview;
  private pending?: { selection: LogSelection; text: string; review?: ContextCopy; delivered?: boolean };

  constructor(private history: LogHistory, private host: LogColumnsHost, saved?: LogColumnLayout | null) {
    this.layout = logLayout(saved);
    if (host.contextPreview) {
      this.preview = new CopyContextPreview(history, host, (event, copy) => this.request(event, copy));
    }
    const columns = columnButton("Columns", event => this.openOptions(event));
    columns.id = "log-columns";
    this.copy.id = "log-copy";
    this.copy.disabled = true;
    for (const button of [columns, this.copy]) button.setAttribute("aria-haspopup", "dialog");
    document.querySelector(".jumps")!.prepend(columns, this.copy);
    this.status.id = "log-copy-status";
    this.status.setAttribute("role", "status");
    ui("selection").before(this.status);
    this.headings.className = "log-headings";
    this.headings.setAttribute("role", "presentation");
    this.header.replaceChildren(this.headings);
    this.options.id = "log-column-options";
    this.options.setAttribute("aria-label", "Log columns");
    this.actions.id = "log-copy-actions";
    this.actions.setAttribute("aria-label", "Copy selected commits");
    for (const dialog of [this.options, this.actions]) {
      dialog.className = "log-options";
      dialog.onpointerdown = event => {
        if (event.target !== dialog) return;
        const rect = dialog.getBoundingClientRect();
        if (event.clientX < rect.left || event.clientX > rect.right ||
            event.clientY < rect.top || event.clientY > rect.bottom) dialog.close();
      };
      document.body.append(dialog);
    }
    this.header.oncontextmenu = event => {
      event.preventDefault();
      this.openOptions(event);
    };
    this.scroll.addEventListener("scroll", () => {
      this.header.scrollLeft = this.scroll.scrollLeft;
    }, { passive: true });
    new ResizeObserver(() => this.align()).observe(this.scroll);
    this.grid.addEventListener("contextmenu", event => this.context(event));
    this.grid.addEventListener("keydown", event => this.key(event));
    document.addEventListener("copy", event => this.write(event));
    this.redraw();
  }

  refresh() {
    this.copy.disabled = this.history.busy || !!this.history.error || !this.history.selected.size;
    this.status.textContent = "";
    this.preview?.invalidate();
    const label = logSource(this.history.repo, this.host.workspace()).label;
    if (this.source !== label) {
      this.source = label;
      for (const cell of this.grid.querySelectorAll<HTMLElement>('.commit [data-column="Source"]')) {
        describe(cell, label);
      }
    }
  }

  cells(item: HTMLElement, row: Commit, graph: GraphRow) {
    this.records.set(item, row);
    const refs = this.host.refs(row.sha);
    const badges = logBadges(row, this.history.head, refs, this.history.scope, this.history.branch);
    const split = this.layout.visible.includes("Refs");
    for (const id of visibleLogFields(this.layout)) {
      const cell = document.createElement("span");
      cell.setAttribute("role", "gridcell");
      cell.dataset.column = id;
      if (id === "Graph") cell.append(renderGraph(graph));
      else if (id === "Subject" || id === "Refs") {
        if (id === "Refs" || !split) {
          for (const badge of badges.slice(0, 2)) {
            const tag = document.createElement("span");
            tag.className = "ref " + badge.kind;
            tag.textContent = badge.label;
            cell.append(tag);
          }
          if (badges.length > 2) cell.append("+" + (badges.length - 2) + " ");
          cell.title = refs.map(refDescription).join("\n");
        }
        if (id === "Subject") {
          const summary = document.createElement("span");
          summary.className = "summary";
          summary.textContent = row.subject || "(no subject)";
          cell.append(summary);
          cell.title = [row.subject, cell.title].filter(Boolean).join("\n");
        }
      } else {
        describe(cell, logText(id, row, this.source, badges, split));
        if (id === "Commit") cell.title = row.sha;
        if (id === "Date") cell.title = row.committed_at;
      }
      item.append(cell);
    }
  }

  private align() {
    this.header.style.width = this.scroll.clientWidth + "px";
    this.header.scrollLeft = this.scroll.scrollLeft;
  }

  private sizes() {
    const fields = visibleLogFields(this.layout);
    const tracks = fields.map(id => {
      const width = this.layout.widths[id];
      if (!width && id === "Subject") return "minmax(" + logFields[id].min + "px,1fr)";
      return (width || logFields[id].width) + "px";
    });
    const min = fields.reduce((sum, id) => sum + (this.layout.widths[id] ||
      (id === "Subject" ? logFields[id].min : logFields[id].width)), 24 + (fields.length - 1) * 10);
    this.grid.style.setProperty("--log-tracks", tracks.join(" "));
    this.grid.style.setProperty("--log-min", min + "px");
    this.align();
  }

  private redraw() {
    const fields = visibleLogFields(this.layout);
    this.grid.setAttribute("aria-colcount", String(fields.length));
    this.headings.replaceChildren();
    for (const id of fields) {
      const header = document.createElement("span");
      header.dataset.column = id;
      header.setAttribute("role", "columnheader");
      const title = document.createElement("span");
      title.textContent = logFields[id].title;
      header.append(title);
      header.title = "Drag to move. Drag the divider to resize. Right-click for columns.";
      const divider = document.createElement("span");
      divider.className = "log-divider";
      divider.setAttribute("aria-hidden", "true");
      header.append(divider);
      header.onpointerdown = event => this.drag(event, header, id, event.target === divider);
      this.headings.append(header);
    }
    this.sizes();
  }

  private apply(layout: LogColumnLayout | null) {
    this.layout = logLayout(layout);
    this.redraw();
    this.host.repaint();
    this.host.save(layout && logLayout(layout));
  }

  private move(id: LogColumnId, destination: number) {
    const order = [...this.layout.order];
    const from = order.indexOf(id);
    if (from === destination || destination < 0 || destination >= order.length) return;
    order.splice(from, 1);
    order.splice(destination, 0, id);
    this.apply({ ...this.layout, order });
  }

  private drag(event: PointerEvent, node: HTMLElement, id: LogColumnId, resize: boolean) {
    if (event.button !== 0 || event.ctrlKey || !event.isPrimary) return;
    const width = node.getBoundingClientRect().width;
    const saved = this.layout;
    const pointer = event.pointerId;
    let target: HTMLElement | null = null;
    node.setPointerCapture(pointer);
    node.onpointermove = move => {
      if (move.pointerId !== pointer) return;
      if (resize) {
        const value = logWidth(id, width + move.clientX - event.clientX);
        this.layout = { ...saved, widths: { ...saved.widths, [id]: value } };
        this.sizes();
      } else {
        target?.classList.remove("log-drop");
        target = document.elementFromPoint(move.clientX, move.clientY)?.closest<HTMLElement>(".log-headings [data-column]") ?? null;
        if (target !== node) target?.classList.add("log-drop");
      }
    };
    const finish = (end: PointerEvent) => {
      if (end.pointerId !== pointer) return;
      node.onpointermove = node.onpointerup = node.onlostpointercapture = null;
      target?.classList.remove("log-drop");
      if (end.type !== "pointerup") {
        this.layout = saved;
        this.sizes();
      } else if (resize && this.layout !== saved) this.apply(this.layout);
      else if (target) this.move(id, saved.order.indexOf(target.dataset.column as LogColumnId));
    };
    node.onlostpointercapture = node.onpointerup = finish;
  }

  private popup(dialog: HTMLDialogElement, event: MouseEvent | KeyboardEvent) {
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const x = "clientX" in event && event.type === "contextmenu" && event.clientX ? event.clientX : rect.left;
    const y = "clientX" in event && event.type === "contextmenu" && event.clientY ? event.clientY : rect.bottom;
    dialog.showModal();
    dialog.style.left = Math.max(4, Math.min(innerWidth - dialog.offsetWidth - 4, x)) + "px";
    dialog.style.top = Math.max(4, Math.min(innerHeight - dialog.offsetHeight - 4, y)) + "px";
  }

  private openOptions(event: MouseEvent) {
    const rebuild = () => {
      this.options.replaceChildren();
      this.layout.order.forEach((id, index) => {
        const field = logFields[id];
        const line = document.createElement("div");
        const label = document.createElement("label");
        const check = document.createElement("input");
        check.type = "checkbox";
        check.dataset.field = id;
        check.checked = this.layout.visible.includes(id);
        const other = this.layout.visible.filter(key => key !== id);
        check.disabled = check.checked && !informativeLog(other);
        check.onchange = () => {
          this.apply({ ...this.layout, visible: check.checked ? [...other, id] : other });
          rebuild();
          this.options.querySelector<HTMLElement>('[data-field="' + id + '"]')?.focus();
        };
        label.append(check, field.title);
        const position = (direction: number) => {
          const next = index + direction;
          const button = columnButton(direction < 0 ? "↑" : "↓", () => {
            this.move(id, next);
            rebuild();
            this.options.querySelector<HTMLElement>('[data-field="' + id + '"]')?.focus();
          });
          button.disabled = next < 0 || next >= this.layout.order.length;
          button.setAttribute("aria-label", "Move " + field.title + (direction < 0 ? " up" : " down"));
          return button;
        };
        const size = document.createElement("input");
        size.type = "number";
        size.min = String(field.min);
        size.max = String(logWidth(id, 4000));
        size.value = String(this.layout.widths[id] ?? field.width);
        size.setAttribute("aria-label", field.title + " width in pixels");
        if (id === "Subject" && !this.layout.widths[id]) {
          size.value = "";
          size.placeholder = "Auto";
        }
        size.onchange = () => {
          const widths = { ...this.layout.widths };
          if (Number.isFinite(size.valueAsNumber)) {
            widths[id] = logWidth(id, size.valueAsNumber);
            size.value = String(widths[id]);
          } else {
            delete widths[id];
            if (id !== "Subject") size.value = String(field.width);
          }
          this.apply({ ...this.layout, widths });
        };
        line.append(label, position(-1), position(1), size);
        this.options.append(line);
      });
      const reset = columnButton("Restore Default Columns", () => { this.apply(null); rebuild(); });
      reset.id = "log-column-reset";
      this.options.append(reset, columnButton("Done", () => this.options.close()));
    };
    rebuild();
    this.popup(this.options, event);
  }

  private context(event: MouseEvent) {
    if (event.defaultPrevented || this.host.composing() || this.history.busy || this.history.error) return;
    const item = (event.target as Element).closest<HTMLElement>(".commit");
    if (!item) return;
    const index = Number(item.dataset.index) - this.history.offset;
    const row = this.history.rows[index];
    if (!row || item.dataset.sha !== row.sha || this.records.get(item) !== row) return;
    event.preventDefault();
    this.grid.focus({ preventScroll: true });
    if (!this.history.selected.has(row.sha)) this.history.select(index);
    this.openCopy(event);
  }

  private openCopy(event: MouseEvent | KeyboardEvent) {
    const selected = logSelection(this.history);
    if (!selected || this.host.composing()) return;
    this.actions.replaceChildren();
    const single = selected.rows.length === 1;
    const add = (title: string, action: LogCopyAction | "details") => {
      const button = columnButton(title, click => {
        this.actions.close();
        this.grid.focus({ preventScroll: true });
        if (!sameLogSelection(selected, logSelection(this.history))) {
          this.status.textContent = "Selection changed. Choose the commits again.";
          return;
        }
        if (action === "details" || action === "message") this.host.details?.(action);
        else this.request(click, action);
      });
      button.dataset.copy = action;
      this.actions.append(button);
    };
    add(single ? "Copy Row" : "Copy " + selected.rows.length + " Rows", "rows");
    this.preview?.offer(this.actions, selected);
    add(single ? "Copy Full SHA" : "Copy Full SHAs", "sha");
    add(single ? "Copy Subject" : "Copy Subjects", "subject");
    if (single && this.host.details) add("Copy Full Message…", "message");
    if (logSource(selected.repo, this.host.workspace()).path) {
      add(single ? "Copy Worktree Path & Full SHA" : "Copy Worktree Paths & Full SHAs", "paths");
    }
    if (single && this.host.details) add("Details…", "details");
    const canPin = single ? selected.rows[0] === this.history.rows[this.history.active] :
      !this.host.pinSingleOnly && !this.history.shallow && selected.rows.length <= 32;
    if (this.host.pinChangedFiles && canPin && event.type !== "click") {
      const pin = columnButton("Open in separate viewer", () => {
        this.actions.close();
        this.grid.focus({preventScroll: true});
        if (sameLogSelection(selected, logSelection(this.history))) this.host.pinChangedFiles?.();
        else this.status.textContent = "Selection changed. Choose the commits again.";
      });
      pin.id = "pin-changed-files";
      this.actions.append(pin);
    }
    this.actions.append(columnButton("Cancel", () => this.actions.close()));
    this.popup(this.actions, event);
  }

  private key(event: KeyboardEvent) {
    if (event.defaultPrevented || event.isComposing || event.keyCode === 229 ||
        event.key === "Process" || event.repeat || event.altKey) return;
    if (!event.ctrlKey && !event.metaKey && (event.key === "ContextMenu" ||
        (event.key === "F10" && event.shiftKey)) && this.focused()) {
      event.preventDefault();
      this.openCopy(event);
      return;
    }
    if (event.shiftKey || event.ctrlKey === event.metaKey ||
        !(event.code === "KeyC" || event.key.toLowerCase() === "c") || !this.focused()) return;
    if (!event.isTrusted || this.host.check) return;
    event.preventDefault();
    this.request(event, "rows");
  }

  private focused() {
    return document.activeElement === this.grid && !this.grid.closest("[hidden],[inert]") &&
      !document.querySelector("dialog[open]:not([data-space])") && !this.host.composing() && !window.getSelection()?.toString();
  }

  reviewFiles(selection: LogSelection, files: FileContextSelection) {
    this.preview?.reviewFiles(selection, files);
  }

  copyMessage(event: MouseEvent, message: LogMessage) {
    this.grid.focus({ preventScroll: true });
    this.request(event, "message", message);
  }

  private text(action: LogCopyAction, selected: LogSelection, message?: LogMessage) {
    const value = logCopyText(action, selected, this.layout, this.host, message);
    if (!value) this.status.textContent = action === "paths" ? "Cannot copy this path. Copy full SHAs instead." :
      "Nothing copied. Choose verified, nonempty text up to 8 MiB.";
    return value;
  }

  // A user gesture and its synchronous native copy event must agree. Never
  // request generic clipboard access, read it, or finish a copy asynchronously.
  private request(event: Event, action: LogCopyAction | ContextCopy, message?: LogMessage) {
    if (!event.isTrusted || this.host.check || this.pending) return;
    if (!this.focused() && (typeof action === "string" || !this.preview?.owns(action))) return;
    const selection = logSelection(this.history);
    if (!selection) return;
    if (typeof action === "string") {
      const text = this.text(action, selection, message);
      if (!text) return;
      this.pending = { selection, text };
    } else {
      if (!this.host.contextPreview || !sameLogSelection(action.selection, selection) || !action.current()) {
        this.status.textContent = "Context expired. Nothing copied.";
        return;
      }
      this.pending = { selection, text: action.text, review: action };
    }
    try {
      if (document.execCommand("copy") && this.pending.delivered) return;
    } catch {
      // Some hosts decline scripted copy even inside a trusted gesture.
    } finally {
      this.pending = undefined;
    }
    this.status.textContent = "Copy unavailable. Focus the log and try again.";
  }

  private write(event: ClipboardEvent) {
    if (this.host.check || !event.isTrusted || event.defaultPrevented) return;
    // Suppress the webview's default selection copy even if the reviewed
    // request has expired. It could otherwise contain unreviewed patch text.
    if (this.pending?.review) event.preventDefault();
    if (!event.clipboardData || (!this.focused() && !this.preview?.owns(this.pending?.review))) return;
    // Keep the request installed until execCommand returns. A second event
    // in that gesture must never fall back to the normal (richer) TSV.
    if (this.pending?.delivered) return;
    const current = logSelection(this.history);
    if (!current || (this.pending && !sameLogSelection(this.pending.selection, current))) return;
    if (this.pending?.review && !this.pending.review.current()) return;
    const value = this.pending?.text ?? this.text("rows", current);
    if (!value) return;
    try {
      event.clipboardData.setData("text/plain", value);
      event.preventDefault();
    } catch {
      this.status.textContent = "Copy unavailable. Focus the log and try again.";
      return;
    }
    if (this.pending) this.pending.delivered = true;
    this.status.textContent = this.history.selected.size === 1 ? "Copied from 1 commit" :
      "Copied from " + this.history.selected.size + " commits";
  }
}
