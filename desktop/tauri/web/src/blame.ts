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
    chooseRange: (range: BlameRange | null) => void): HTMLElement {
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
  const show = revisionButton(current ? "Show line range" : "Blame range", () => {
    const bounds = blameRange(first.valueAsNumber, last.valueAsNumber, total);
    if (!bounds) {
      error.textContent = `Choose lines from 1 to ${total}, first through last.`;
      return;
    }
    chooseRange(bounds);
  }, "blame-range");
  const all = revisionButton(current ? "Show all lines" : "Blame", () => chooseRange(null),
    current ? "blame-all" : "revision-blame");
  all.title = "Show the last change for each committed line";
  controls.append(all, revisionNode("span", "Lines"), first, revisionNode("span", "to"), last, show, error);
  return controls;
}

// Text-only, no HTML interpolation. The SHA is deliberately a label, not a
// browser command or a new grant. The callback receives line bounds only.
function renderBlame(container: HTMLElement, view: BlameView,
    chooseRange: (range: BlameRange | null) => void): void {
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
  container.append(blameControls(view.total_lines, view.range, chooseRange));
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
