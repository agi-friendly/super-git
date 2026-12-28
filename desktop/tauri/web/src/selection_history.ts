interface SelectionHistory {
  groups: { revision: string; lines: string; indices: number[] }[];
  matches: Map<number, string>;
}

function selectionHistory(view: BlameView | TraceView, edges: readonly RevisionEdge[]): SelectionHistory {
  const groups: SelectionHistory["groups"] = [];
  if ("kind" in view) {
    // A trace follows earlier edits. Today's line numbers need not exist in those revisions.
    for (const { revision } of view.changes) groups.push({ revision, lines: "", indices: [] });
  } else {
    const rows = new Map<string, number[]>();
    for (const { revision, line } of view.lines) {
      const lines = rows.get(revision);
      if (lines) lines.push(line);
      else rows.set(revision, [line]);
    }
    for (const [revision, lines] of rows) {
      groups.push({ revision, lines: selectionLineRanges(lines), indices: [] });
    }
  }

  // Keep native comparison indices. Blame identifies a commit, while each
  // validated trace step identifies a particular parent, including the root.
  const positions = new Map(groups.map((group, i) => [group.revision, i]));
  const matches = new Map<number, string>();
  for (const [index, edge] of edges.entries()) {
    const position = positions.get(edge.revision);
    if (position === undefined) continue;
    if ("kind" in view && view.changes[position].parent !== edge.parent) continue;
    const group = groups[position];
    group.indices.push(index);
    matches.set(index, group.lines);
  }
  return { groups, matches };
}

// Validated attribution rows arrive in selected-file order. Never label
// an intervening line as belonging to the same origin.
function selectionLineRanges(lines: readonly number[]): string {
  const ranges: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const first = lines[i];
    while (lines[i + 1] === lines[i] + 1) i++;
    ranges.push(first === lines[i] ? String(first) : first + "–" + lines[i]);
  }
  return ranges.join(", ");
}
