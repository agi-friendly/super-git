// Reusable committed attribution view. Call only after the native revision
// ticket/generation matches the pending request. No raw token, command or
// revision-expression accepts user input here.
interface BlameRange { first: number; last: number }
interface BlameLine {
  line: number;
  origin_line: number;
  revision: string;
  origin_label: string;
  author: string;
  authored_at: number;
  text: string;
}
interface BlameView {
  selection: string;
  label: string;
  range: BlameRange | null;
  total_lines: number | null;
  lines: BlameLine[];
  notice: string | null;
}

const traceBoundaries = {
  root_commit: "Reached the root commit.",
  path_introduction: "The parent lacks this exact path. Creation, rename and copy cannot be distinguished here.",
  type_change: "The parent has a different file type at this path. Earlier history was not followed.",
  git_stopped_earlier: "Git stopped before the verified path boundary. Earlier changes are unknown.",
};
interface TraceView {
  kind: "trace";
  label: string;
  range: BlameRange;
  total_lines: number;
  changes: {revision: string; parent: string | null}[];
  boundary: keyof typeof traceBoundaries | null;
  notice: string;
}
type TraceAction = (range: BlameRange) => void;

function traceMatches(view: TraceView, selection: string, range: BlameRange,
    blob: {label: string; total: number}): boolean {
  if (view.label !== blob.label || view.total_lines !== blob.total || blob.total > 2000 ||
      !blameRange(range.first, range.last, blob.total) || !view.notice ||
      range.first !== view.range.first || range.last !== view.range.last) return false;
  if (view.boundary === null) return view.changes.length === 0;
  if (!Object.prototype.hasOwnProperty.call(traceBoundaries, view.boundary) ||
      view.changes.length === 0 || view.changes.length > 200) return false;
  const id = (value: string) => value.length === selection.length &&
    /^[a-f0-9]+$/.test(value) && !/^0+$/.test(value);
  const seen = new Set<string>();
  return view.changes.every(({revision, parent}, i) => {
    if (!id(revision) || seen.has(revision)) return false;
    seen.add(revision);
    const root = i === view.changes.length - 1 && view.boundary === "root_commit";
    return root ? parent === null : parent !== null && id(parent) && !seen.has(parent);
  });
}

function blameRange(first: number, last: number, total: number): BlameRange | null {
  return Number.isSafeInteger(first) && Number.isSafeInteger(last) &&
    Number.isSafeInteger(total) && first >= 1 && last >= first && last <= total
    ? { first, last } : null;
}

function blameMatches(view: BlameView, selection: string, requested: BlameRange | null): boolean {
  if (view.selection !== selection) return false;
  if (!view.range) return view.lines.length === 0 && !!view.notice;
  const total = view.total_lines;
  if (total === null || total > 2000 || view.notice !== null ||
      !blameRange(view.range.first, view.range.last, total)) return false;
  const range = requested ?? { first: 1, last: total };
  return view.range.first === range.first && view.range.last === range.last &&
    view.lines.length === range.last - range.first + 1 &&
    view.lines.every((line, i) => line.line === range.first + i &&
      Number.isSafeInteger(line.origin_line) && line.origin_line > 0 &&
      line.revision.length === selection.length && /^[a-f0-9]+$/.test(line.revision) &&
      !/^0+$/.test(line.revision) && Number.isSafeInteger(line.authored_at));
}

// Offer a small range before the first read too. A whole file may exceed
// the attribution output budget even when its plain text fits in Preview.
function blameControls(total: number, current: BlameRange | null,
    chooseRange: (range: BlameRange | null) => void, trace?: TraceAction): HTMLElement {
  const controls = revisionNode("div", "", "blame-controls");
  const first = revisionNode("input", "", "blame-first");
  const last = revisionNode("input", "", "blame-last");
  for (const [input, title, value] of [
    [first, "First line", current?.first ?? 1],
    [last, "Last line", current?.last ?? total],
  ] as const) {
    input.type = "number"; input.min = "1"; input.max = String(total);
    input.step = "1"; input.value = String(value); input.setAttribute("aria-label", title);
  }
  const error = revisionNode("span", "", "blame-error");
  error.setAttribute("role", "alert");
  function request(read: TraceAction) {
    const bounds = blameRange(first.valueAsNumber, last.valueAsNumber, total);
    if (!bounds) {
      error.textContent = `Choose lines from 1 to ${total}, first through last.`;
      return;
    }
    read(bounds);
  }
  const show = revisionButton(current ? "Show line range" : "Blame range", () => request(chooseRange), "blame-range");
  const all = revisionButton(current ? "Show all lines" : "Blame", () => chooseRange(null),
    current ? "blame-all" : "revision-blame");
  all.title = "Show the last change for each committed line";
  controls.append(all, revisionNode("span", "Lines"), first, revisionNode("span", "to"), last, show);
  if (trace) {
    const button = revisionButton("Trace changes", () => request(trace), "trace-range");
    button.title = "Find changes to these lines at the same path in up to 200 single-parent commits";
    controls.append(button);
  }
  controls.append(error);
  return controls;
}

// Text-only, no HTML interpolation. The SHA is deliberately a label, not a
// browser command or a new grant. The callback receives line bounds only.
function renderBlame(container: HTMLElement, view: BlameView,
    chooseRange: (range: BlameRange | null) => void, trace?: TraceAction): void {
  const node = <K extends keyof HTMLElementTagNameMap>(tag: K, text = "") => {
    const element = document.createElement(tag);
    element.textContent = text;
    return element;
  };
  const header = node("p", `Blame · ${view.label} · ${view.selection.slice(0, 12)}`);
  const help = node("p", "Each line shows its last change at this revision. Use Preview to return to the file.");
  container.replaceChildren(header, help);
  if (view.notice) container.append(node("p", view.notice));
  if (!view.range || !view.total_lines) return;
  container.append(blameControls(view.total_lines, view.range, chooseRange, trace));
  const table = node("table");
  const headerRow = node("tr");
  for (const title of ["Line", "Revision", "Author", "Origin", "Code"]) headerRow.append(node("th", title));
  table.append(headerRow);
  for (const line of view.lines) {
    const row = node("tr");
    const revision = node("td", line.revision.slice(0, 12));
    revision.title = line.revision;
    const author = node("td", line.author);
    const date = new Date(line.authored_at * 1000);
    if (!Number.isNaN(date.valueOf())) author.title = date.toISOString();
    const origin = node("td", `${line.origin_label}:${line.origin_line}`);
    const code = node("td");
    const text = node("code", line.text);
    code.append(text);
    row.append(node("td", String(line.line)), revision, author, origin, code);
    table.append(row);
  }
  container.append(table);
}

function renderTrace(container: HTMLElement, view: TraceView, rows: Commit[],
    chooseRange: (range: BlameRange | null) => void, trace: TraceAction): void {
  const {first, last} = view.range;
  const summary = revisionNode("strong", "Line changes · " + view.label + " · " + first + "–" + last);
  container.replaceChildren(summary, blameControls(view.total_lines, view.range, chooseRange, trace),
    revisionNode("p", view.notice, "trace-notice"));
  if (view.boundary === null) return;
  container.append(revisionNode("p", traceBoundaries[view.boundary], "trace-boundary"));
  // Supply optional subjects from this checkout's loaded log only. A listed
  // commit or parent is never a navigation ticket or a new read request.
  const subjects = new Map(rows.map(row => [row.sha, row.subject]));
  const table = revisionNode("table", "", "trace-results");
  const header = revisionNode("tr");
  for (const title of ["Change commit", "Actual parent", "Subject in loaded log"]) header.append(revisionNode("th", title));
  table.append(header);
  for (const {revision, parent} of view.changes) {
    const tr = revisionNode("tr");
    for (const id of [revision, parent]) {
      const cell = revisionNode("td", id?.slice(0, 12) ?? "Root");
      if (id) cell.title = id;
      tr.append(cell);
    }
    tr.append(revisionNode("td", subjects.get(revision) ?? "Outside loaded log"));
    table.append(tr);
  }
  container.append(table);
}
