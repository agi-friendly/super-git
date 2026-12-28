interface UnifiedPatch {
  lines: UnifiedLine[];
  hunks: number[];
  files: number[];
  fallback: string | null;
}

interface UnifiedLine {
  text: string;
  kind: "file" | "meta" | "hunk" | "context" | "add" | "remove" | "note";
  old: number | null;
  next: number | null;
}

// A display projection only. The caller keeps the original patch for raw
// viewing, including when even one section cannot be numbered reliably.
function parseUnifiedPatch(patch: string): UnifiedPatch {
  function raw(fallback: string): UnifiedPatch {
    return { lines: [], hunks: [], files: [], fallback };
  }

  if (!patch.startsWith("diff --git ")) return raw("No standard Git patch header.");
  if (patch.length > 1024 * 1024) return raw("Patch is too large for numbered rows.");
  const lines: UnifiedLine[] = [], files: number[] = [], hunks: number[] = [];
  for (let start = 0; start < patch.length;) {
    if (lines.length === 8000) return raw("Patch exceeds the 8,000 row view limit.");
    const lf = patch.indexOf("\n", start);
    if (lf < 0) return raw("Incomplete final patch line.");
    const text = patch.slice(start, lf + 1);
    if (text.length > 16384) return raw("A patch line exceeds 16,384 characters.");
    // Git counts LF. A second visual line break in one row would make the
    // gutter misleading. Preserve an ordinary CRLF pair on the original row.
    if (/\0|\r(?!\n)|[\u2028\u2029]/.test(text)) return raw("Unsupported line separator in patch.");
    const file = text.startsWith("diff --git ");
    if (file) files.push(lines.length);
    lines.push({ text, kind: file ? "file" : "meta", old: null, next: null });
    start = lf + 1;
  }

  for (let i = 0; i < files.length; i++) {
    const end = files[i + 1] ?? lines.length;
    const start = unifiedBody(lines, files[i], end);
    if (start === null) return raw("Unsupported or incomplete Git file section.");
    if (start < end && !unifiedHunks(lines, start, end, hunks)) {
      return raw("Incomplete or inconsistent hunk ranges.");
    }
  }
  return { lines, hunks, files, fallback: null };
}

function unifiedText(line: UnifiedLine): string {
  return line.text.slice(0, line.text.endsWith("\r\n") ? -2 : -1);
}

// File names can contain spaces and quoted escapes. Never split or decode
// them to infer a path. Only the native reader can identify the selected file.
function unifiedBody(lines: UnifiedLine[], start: number, end: number): number | null {
  let i = start;
  function take(pattern: RegExp): boolean {
    if (i === end || !pattern.test(unifiedText(lines[i]))) return false;
    i++;
    return true;
  }

  if (!take(/^diff --git "?a\/.+ "?b\/.+$/)) return null;
  const create = take(/^new file mode [0-7]{6}$/);
  const remove = !create && take(/^deleted file mode [0-7]{6}$/);
  const mode = !create && !remove && take(/^old mode [0-7]{6}$/);
  if (mode && !take(/^new mode [0-7]{6}$/)) return null;
  const exact = take(/^similarity index 100%$/);
  const similar = exact || take(/^similarity index [0-9]{1,2}%$/);
  const rename = take(/^rename from .+$/);
  const copy = !rename && take(/^copy from .+$/);
  if (similar && !(rename || copy)) return null;
  if ((rename || copy) && (create || remove)) return null;
  if (rename && !take(/^rename to .+$/)) return null;
  if (copy && !take(/^copy to .+$/)) return null;
  const index = take(/^index [0-9a-f]{4,64}\.\.[0-9a-f]{4,64}(?: [0-7]{6})?$/);
  if (i === end) {
    if (create || remove) return index ? end : null;
    if (index || (similar && !exact)) return null;
    return mode || rename || copy ? end : null;
  }
  if (exact) return null;
  if (take(/^Binary files .+ and .+ differ$/)) return i === end ? end : null;
  if (!take(create ? /^--- \/dev\/null$/ : /^--- "?a\/.+$/) ||
      !take(remove ? /^\+\+\+ \/dev\/null$/ : /^\+\+\+ "?b\/.+$/) || i === end) return null;
  return i;
}

function unifiedHunks(lines: UnifiedLine[], start: number, end: number, hunks: number[]): boolean {
  const create = unifiedText(lines[start - 2]) === "--- /dev/null";
  const remove = unifiedText(lines[start - 1]) === "+++ /dev/null";
  let old = 0, next = 0;
  let i = start;
  while (i < end) {
    const range = /^@@ -(\d{1,10})(?:,(\d{1,10}))? \+(\d{1,10})(?:,(\d{1,10}))? @@(?: .*)?$/
      .exec(unifiedText(lines[i]));
    if (!range) return false;
    const oldCount = Number(range[2] ?? 1), nextCount = Number(range[4] ?? 1);
    // A zero-length range identifies the preceding line. The unshown gap
    // must be unchanged on both sides, including before the first hunk.
    const before = Number(range[1]) - (oldCount ? 1 : 0);
    const after = Number(range[3]) - (nextCount ? 1 : 0);
    if (before < old || before - old !== after - next) return false;
    old = before;
    next = after;
    const oldEnd = old + oldCount, nextEnd = next + nextCount;
    if ((create && oldEnd !== 0) || (remove && nextEnd !== 0)) return false;
    if (oldEnd > 2147483647 || nextEnd > 2147483647) return false;
    hunks.push(i);
    lines[i++].kind = "hunk";

    let changed = false, final = false;
    while (i < end && !lines[i].text.startsWith("@@")) {
      const line = lines[i++];
      const prefix = line.text[0];
      if (prefix !== " " && prefix !== "+" && prefix !== "-") return false;
      line.kind = prefix === "+" ? "add" : prefix === "-" ? "remove" : "context";
      if (prefix !== " ") changed = true;
      if (prefix !== "+") line.old = ++old;
      if (prefix !== "-") line.next = ++next;
      if (old > oldEnd || next > nextEnd) return false;

      // The note belongs to the preceding side(s), not a source line.
      // Removed and added last lines can each have their own note.
      if (i < end && unifiedText(lines[i]) === "\\ No newline at end of file") {
        if ((line.old !== null && old !== oldEnd) || (line.next !== null && next !== nextEnd)) return false;
        lines[i++].kind = "note";
        final = true;
      }
    }
    if (!changed || old !== oldEnd || next !== nextEnd || (final && i !== end)) return false;
  }
  return true;
}
