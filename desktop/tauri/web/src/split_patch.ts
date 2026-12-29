interface SplitRow {
  wide: number | null;
  before: number | null;
  after: number | null;
}

// Git prints a synthetic LF before a missing-newline marker. If a file
// ends with a lone CR, stripping a supposed CRLF would lose source data.
function ambiguousFinalCR(patch: UnifiedPatch): boolean {
  return patch.lines.some((line, i) => line.kind === "note" && patch.lines[i - 1]?.text.endsWith("\r\n"));
}

// All indexes refer to the numbered patch. Presentation never guesses which
// removed line became which addition, or renumbers either side of a gap.
function splitPatch(patch: UnifiedPatch): SplitRow[] | null {
  const { lines } = patch;
  if (patch.fallback !== null || !patch.hunks.length || lines.length > 8000 || ambiguousFinalCR(patch)) return null;

  const rows: SplitRow[] = [];
  const removed: number[] = [], added: number[] = [];

  function note(index: number | null): number | null {
    return index !== null && lines[index + 1]?.kind === "note" ? index + 1 : null;
  }

  function append(before: number | null, after: number | null): void {
    rows.push({ wide: null, before, after });
    // A no-LF note belongs to the preceding side, even if the opposite
    // side still has source lines. It must not displace a numbered line.
    const left = note(before), right = note(after);
    if (left !== null || right !== null) rows.push({ wide: null, before: left, after: right });
  }

  function flush(): void {
    for (let i = 0; i < Math.max(removed.length, added.length); i++) {
      append(removed[i] ?? null, added[i] ?? null);
    }
    removed.length = added.length = 0;
  }

  for (let i = 0; i < lines.length; i++) {
    switch (lines[i].kind) {
      case "file":
      case "meta":
      case "hunk":
        flush();
        rows.push({ wide: i, before: null, after: null });
        continue;
      case "context":
        flush();
        append(i, i);
        break;
      case "remove":
        // Only align a run of removals with additions that follow it.
        if (added.length) flush();
        removed.push(i);
        break;
      case "add":
        added.push(i);
        break;
      default:
        return null;
    }
    if (note(i) !== null) i++;
  }
  flush();
  return rows;
}
