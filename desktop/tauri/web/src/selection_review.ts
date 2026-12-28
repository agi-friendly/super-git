// Local context for a single viewer. Never put it into a revision request:
// the host accepts only the current ticket, line bounds and native row index.
interface SelectionFocus {
  entry: RevisionEntry;
  index: number;
  label: string;
  total: number;
  range: BlameRange;
  view: BlameView | TraceView | null;
}

function selectionSummary(focus: SelectionFocus, result: SelectionHistory, partial: boolean) {
  const { first, last } = focus.range;
  const trace = focus.view && "kind" in focus.view;
  const missing = result.groups.filter(group => !group.indices.length);
  const span = first === last ? "Line " + first : "Lines " + first + "–" + last;
  const count = (n: number, label: string) => n + " " + label + (n === 1 ? "" : "s");
  const title = (trace ? "Trace" : "Last edits") + " · " + span +
    " · " + count(result.groups.length, "commit") +
    " · " + count(result.matches.size, "comparison");
  const note = trace ? "Exact commit and parent matches only." :
    "Last change per line. Earlier edits can be missing. Each comparison covers the whole file, including at merges.";
  const gaps = partial || missing.length ?
    " " + (partial ? "Partial file history. " : "") + (missing.length ? missing.length + " unmatched." : "") : "";
  return { title, missing, note: note + gaps };
}

// Filtering changes visibility only. Do not renumber the native edges or
// silently pick a parent, and never leave a previously hidden patch on screen.
function showSelectionHistory(body: HTMLElement, edges: HTMLElement, files: RevisionFiles,
    focus: SelectionFocus, current: () => boolean, back: () => void) {
  const view = focus.view;
  if (!view) throw Error();
  const result = selectionHistory(view, files.history);
  const summary = selectionSummary(focus, result, files.partial);
  const rows = Array.from(edges.querySelectorAll<HTMLButtonElement>("button[data-revision-edge]"));
  if (rows.length !== files.history.length) throw Error();
  for (const [index, lines] of result.matches) {
    const row = rows[index];
    row.dataset.originMatch = "true";
    const badge = revisionNode("strong", lines ? "Origin commit · selected lines " + lines : "Trace match · commit and parent");
    badge.title = badge.textContent!;
    row.prepend(badge);
  }
  const bar = revisionNode("div", "", "selection-bar");
  const backButton = revisionButton("Back to lines", () => { if (current()) back(); }, "selection-back");
  const status = revisionNode("strong", summary.title, "selection-summary");
  status.setAttribute("role", "status");
  const all = revisionNode("input", "", "selection-all");
  all.type = "checkbox";
  const label = revisionNode("label", "All file comparisons");
  label.prepend(all);
  label.hidden = result.matches.size === rows.length;
  bar.append(backButton, status, label);

  const notice = revisionNode("div", "", "selection-scope");
  notice.append(revisionNode("p", summary.note));
  if ("kind" in view && view.boundary) {
    notice.append(revisionNode("p", traceBoundaries[view.boundary] + " " + view.notice));
  }
  if (summary.missing.length) {
    const missing = revisionNode("details", "", "selection-unmatched");
    const text = summary.missing.map(group => group.revision +
      (group.lines ? " · lines " + group.lines : "")).join("\n");
    missing.append(revisionNode("summary", "Not verified in this file history"),
      revisionNode("pre", text));
    notice.append(missing);
  }
  body.prepend(bar, notice);
  const update = () => {
    if (!current()) return;
    // Drop the previous comparison's patch and its local controls together.
    const patch = revisionNode("pre", "", "revision-diff");
    ui("revision-comparison").replaceChildren(patch);
    rows.forEach((row, index) => {
      row.hidden = !all.checked && !result.matches.has(index);
      row.setAttribute("aria-pressed", "false");
    });
    edges.scrollTop = 0;
    if (!result.matches.size && !all.checked) {
      patch.textContent = "No comparison could be verified for this selection. An earlier path or commit may be outside the available history.";
    } else {
      patch.textContent = "Choose a parent comparison to see the whole file patch.";
    }
  };
  all.onchange = update;
  update();
  body.scrollTop = body.scrollLeft = 0;
  (rows.find(row => !row.hidden) ?? backButton).focus({ preventScroll: true });
}
