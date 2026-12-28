interface GraphRow {
  node: number;
  incoming: number;
  outgoing: number;
  parents: number[];
}

// Match refs/window.rs and AppKit. A lane waits for one exact parent SHA.
// A new tip starts on the right. Shared parents keep their existing lanes.
function graphFrontier(commits: readonly Commit[], lanes: string[]): GraphRow[] {
  const pending = lanes.slice();
  const rows: GraphRow[] = [];
  const limit = 256;
  if (pending.length > limit || new Set(pending).size !== pending.length) {
    throw new Error("Invalid graph frontier. Reload the log.");
  }
  for (const commit of commits) {
    const incoming = pending.length;
    const match = pending.indexOf(commit.sha);
    const node = match === -1 ? incoming : match;
    if (match !== -1) pending.splice(match, 1);
    let insertAt = node;
    for (const parent of commit.parents) {
      if (pending.includes(parent)) continue;
      if (pending.length === limit) {
        throw new Error("The graph exceeds 256 lanes. Choose a narrower branch or tag.");
      }
      pending.splice(insertAt++, 0, parent);
    }
    // Earlier positions can shift until every new parent has been inserted.
    const parents = commit.parents.map(parent => pending.indexOf(parent));
    rows.push({ node, incoming, outgoing: pending.length, parents });
  }
  // Never advance the caller's page boundary after a rejected row.
  lanes.splice(0, lanes.length, ...pending);
  return rows;
}

const GRAPH_NS = "http://www.w3.org/2000/svg";
const GRAPH_COLORS = ["#3678da", "#008871", "#ad6f10", "#a264cf"];

function renderGraph(row: GraphRow, filtered = false): SVGSVGElement {
  const svg = document.createElementNS(GRAPH_NS, "svg");
  svg.setAttribute("width", "88");
  svg.setAttribute("height", "30");
  svg.setAttribute("role", "img");
  const width = Math.max(row.incoming, row.outgoing, row.node + 1);
  const wide = width > 8;
  const count = row.parents.length;
  const label = count === 1 ? "1 parent" : count + " parents";
  const title = document.createElementNS(GRAPH_NS, "title");
  title.textContent = label + (wide ? " · " + width + " lanes, edges hidden" : "");
  svg.setAttribute("aria-label", title.textContent);
  svg.append(title);

  function x(column: number) { return 9 + 10 * column; }
  function color(column: number) { return GRAPH_COLORS[column % GRAPH_COLORS.length]!; }
  function line(path: string, column: number) {
    const edge = document.createElementNS(GRAPH_NS, "path");
    edge.setAttribute("d", path);
    edge.setAttribute("stroke", color(column));
    edge.setAttribute("stroke-width", "2");
    edge.setAttribute("fill", "none");
    svg.append(edge);
  }
  function connect(from: number, to: number) {
    line(`M${x(from)} 15 C${x(from)} 23 ${x(to)} 22 ${x(to)} 30`, to);
  }

  // Never join nonadjacent search hits or collapse multiple lanes onto one.
  if (!filtered && !wide) {
    for (let from = 0; from < row.incoming; from++) {
      line(`M${x(from)} 0V15`, from);
      // Only the node's slot changed. Lanes on its right shift as a group.
      if (from < row.node) connect(from, from);
      if (from > row.node) connect(from, from + row.outgoing - row.incoming);
    }
    for (const parent of row.parents) connect(row.node, parent);
  }
  if (wide) {
    const summary = document.createElementNS(GRAPH_NS, "text");
    summary.setAttribute("x", "20");
    summary.setAttribute("y", "19");
    summary.setAttribute("fill", "currentColor");
    summary.setAttribute("font-size", "11");
    summary.textContent = width + " lanes";
    svg.append(summary);
  }
  const node = document.createElementNS(GRAPH_NS, "circle");
  node.setAttribute("cx", String(x(filtered || wide ? 0 : row.node)));
  node.setAttribute("cy", "15");
  node.setAttribute("r", count > 1 ? "4.5" : "3");
  node.setAttribute("fill", count > 1 ? "white" : color(row.node));
  node.setAttribute("stroke", color(row.node));
  node.setAttribute("stroke-width", "2");
  svg.append(node);
  return svg;
}
