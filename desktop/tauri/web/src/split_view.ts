// Materialize only after the user asks for Split. Both sides share one
// scrolling surface so a wrapped line cannot shift subsequent pairs.
function renderSplit(patch: UnifiedPatch, rows: SplitRow[], prefix: string) {
  const scroll = patchElement("div");
  scroll.className = "split-scroll";
  scroll.tabIndex = 0;
  scroll.setAttribute("role", "region");
  scroll.setAttribute("aria-label", "Before and after. Changed lines aligned by position only.");
  const heading = patchElement("div");
  heading.className = "split-heading";
  heading.append(patchElement("strong", "Before"), patchElement("strong", "After"));
  heading.title = "Changed lines align by position only. Matching rows do not imply related edits.";
  const fragment = document.createDocumentFragment();
  if (prefix) fragment.append(patchElement("div", prefix));
  // The two sides can reference the same context. File jumps, hunk
  // highlights and viewport anchors still refer to the original line.
  const anchors: HTMLElement[] = [];
  const visual: HTMLElement[] = [];
  for (const {wide, before, after} of rows) {
    const row = patchElement("div");
    if (wide !== null) {
      const line = patch.lines[wide];
      row.className = "split-wide";
      row.dataset.kind = line.kind;
      row.dataset.index = String(wide);
      row.textContent = unifiedText(line);
      anchors[wide] = row;
    } else {
      row.className = "split-pair";
      for (const side of ["before", "after"] as const) {
        const index = side === "before" ? before : after;
        const cell = patchElement("span");
        cell.className = "split-cell";
        cell.dataset.side = side;
        row.append(cell);
        if (index === null) {
          cell.dataset.kind = "gap";
          cell.setAttribute("aria-hidden", "true");
          continue;
        }
        const line = patch.lines[index];
        const number = side === "before" ? line.old : line.next;
        cell.dataset.index = String(index);
        cell.dataset.kind = line.kind;
        // Keep Git's marker in the gutter. Leading source spaces, tabs
        // and header-like content must survive exactly.
        const text = unifiedText(line);
        cell.textContent = line.kind === "note" ? text : text.slice(1);
        if (number !== null) {
          cell.dataset.line = String(number);
          cell.dataset.marker = line.text[0];
          if (line.text.endsWith("\r\n")) {
            cell.dataset.crlf = "true";
            cell.title = "CRLF in patch text";
          }
        }
        anchors[index] = row;
      }
    }
    fragment.append(row);
    visual.push(row);
  }
  scroll.append(fragment);
  return {scroll, heading, anchors, visual};
}

function patchTop(view: HTMLElement) {
  return view.getBoundingClientRect().top + view.clientTop + parseFloat(getComputedStyle(view).paddingTop);
}

// Keep a source coordinate rather than a scroll fraction. A removal and
// an addition can share one visual row with two different coordinates.
function patchPosition(view: HTMLElement, visual: HTMLElement[], rows?: SplitRow[]) {
  const top = patchTop(view);
  let i = 0, end = visual.length;
  while (i < end) {
    const mid = (i + end) >>> 1;
    if (visual[mid].getBoundingClientRect().bottom <= top) i = mid + 1;
    else end = mid;
  }
  const row = rows?.[i];
  const index = row ? row.wide ?? row.before ?? row.after : i;
  if (!visual[i] || index === null || view.scrollTop === 0) return {index: 0, offset: 0, start: true};
  return {index, offset: visual[i].getBoundingClientRect().top - top, start: false};
}

function restorePatchPosition(view: HTMLElement, anchor: HTMLElement, point: ReturnType<typeof patchPosition>) {
  if (point.start) {
    view.scrollTop = 0;
    return;
  }
  const top = patchTop(view);
  // A very long wrapped line can be taller than its unified representation.
  const offset = Math.max(point.offset, 1 - anchor.getBoundingClientRect().height);
  view.scrollTop += anchor.getBoundingClientRect().top - top - offset;
}
