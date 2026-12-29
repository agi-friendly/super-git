// Count only lines in the verified first-parent patch already shown by
// Details. A path that cannot be matched exactly must remain unknown.
function displayedPatchCounts(details: Pick<RevisionDetails, "files" | "patch">):
    Array<{added: number | null; removed: number | null}> {
  const { files, patch } = details;
  const unknown = () => ({added: null, removed: null});
  const parsed = parseUnifiedPatch(patch);
  if (parsed.fallback || !parsed.hunks.length) return files.map(unknown);
  const starts = revisionSections(details);
  if (starts.length !== files.length || new Set(files.map(file => file.path)).size !== files.length) {
    return files.map(unknown);
  }

  // Revision jumps use character offsets. Numbered rows use line indexes.
  // A type change may span two sections, so file and section ordinals differ.
  const sections = new Map<number, number>();
  let offset = 0;
  for (const [i, line] of parsed.lines.entries()) {
    if (line.kind === "file") sections.set(offset, i);
    offset += line.text.length;
  }
  return files.map(({status, path}, i) => {
    const first = sections.get(starts[i]);
    if (first === undefined || !regularPatchHeader(parsed.lines, first, status, path)) return unknown();
    let added = 0, removed = 0;
    for (let j = first + 1; j < parsed.lines.length && parsed.lines[j].kind !== "file"; j++) {
      const line = parsed.lines[j];
      if (line.kind === "add") added++;
      if (line.kind === "remove") removed++;
      if (line.kind === "note" && parsed.lines[j - 1].text.endsWith("\r\n")) return unknown();
    }
    return added || removed ? {added, removed} : unknown();
  });
}

function regularPatchHeader(lines: UnifiedLine[], start: number, status: string, path: string) {
  // Compare complete Git headers, never split filenames at spaces or
  // interpret C-style quoting. A trailing tab can delimit a spaced name.
  if (!path || /["\\\x00-\x1f\x7f]/.test(path) || path.startsWith("/") ||
      (status !== "A" && status !== "D" && status !== "M")) return false;
  let i = start;
  const take = () => i < lines.length ? unifiedText(lines[i++]) : "";
  if (take() !== "diff --git a/" + path + " b/" + path) return false;

  // Git includes a shared mode on the index line only for unchanged modes.
  // Missing mode evidence could turn submodule summary text into line counts.
  let shared = status === "M";
  if (status === "A" && !/^new file mode 100(644|755)$/.test(take())) return false;
  if (status === "D" && !/^deleted file mode 100(644|755)$/.test(take())) return false;
  if (shared && lines[i]?.text.startsWith("old mode ")) {
    const before = take(), after = take();
    if (!(before === "old mode 100644" && after === "new mode 100755") &&
        !(before === "old mode 100755" && after === "new mode 100644")) return false;
    shared = false;
  }
  const index = /^index ([a-f0-9]{40}|[a-f0-9]{64})\.\.([a-f0-9]{40}|[a-f0-9]{64})(?: (100644|100755))?$/.exec(take());
  if (!index || index[1].length !== index[2].length || index[1] === index[2] ||
      !!index[3] !== shared || /^0+$/.test(index[1]) !== (status === "A") ||
      /^0+$/.test(index[2]) !== (status === "D")) return false;
  const matches = (marker: string, expected: string) =>
    marker === expected || (path.includes(" ") && marker === expected + "\t");
  const old = take(), next = take();
  return (status === "A" ? old === "--- /dev/null" : matches(old, "--- a/" + path)) &&
    (status === "D" ? next === "+++ /dev/null" : matches(next, "+++ b/" + path)) &&
    lines[i]?.kind === "hunk";
}
