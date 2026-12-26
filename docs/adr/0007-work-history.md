# ADR 0007: Read-only work history and commit evidence

## Status

Accepted for the macOS prototype. This extends [Work Commit](0006-work-commit.md)
with a local history browser. It introduces no new Git write action.

## Context

The final result of a run can hide an earlier refusal, a retry or a lost
response. A developer may need to find that work a week later, inspect
the actual patch and understand which commands ran. A historical result
and an interrupted writer pose different verification questions.

## Decision

Keep a timestamped sequence in the existing work journal. Record preparation,
preview results, execution intent and result, recovery and link publication.
Approvals still exist only in memory. Existing journals without events
remain readable. Do not reconstruct dates, steps or command output for them.

The private commit helper optionally collects fixed Git operation labels,
process exit codes and elapsed milliseconds for Work Commit preview,
execution and reconciliation. The trace flag lives outside the operation
input. It cannot change the plan ID. Do not save shell text, arbitrary
arguments, output, path values or environment variables in command events.
Trace results cover observed Git child processes. A lost response cannot
supply the missing results. Process times can overlap.

The browser reads the current journal and regular, UUID-named archives.
It checks names, structure and event consistency. One unreadable archive
does not hide the rest. A record describes what the local app recorded.
It is not an authenticated audit log. The only continuation route is to
the current Work Commit screen when the active UUID matches. No history
action can reuse an approval or replay a command.

## Commit verification

For a successful work row, the read-only helper checks the full commit
ID, checkout identity, local instance, work UUID, saved plan and binding,
receipt, object type, parent and tree. The app also compares the recorded
message and selected paths to the committed result. A mismatch prevents a
verified view and log jump. Inspecting an ordinary log row carries no work
proof and is labeled as a Git object only.

A later commit on the branch can leave an older receipt valid for history
if the original object remains reachable from this checkout. An active
uncertain operation still requires the precise current tip under
[the existing recovery rules](../safety-model.md#work-commit-and-interrupted-operations).
History checks cannot mark an uncertain operation successful.

## Consequences

- History, draft text, paths and work names stay in the private desktop
  directory. No service, export, telemetry or automatic pruning is added.
- The list reads local metadata on demand. Git verification and patch
  reading happen only for the selected item. A large archive may need
  indexing later.
- Date filters use local calendar boundaries and match any recorded event.
  No date is inferred from a file's modification time.
- A merge compares against its first parent. A root compares against the
  empty tree. Renames appear as a deletion and an addition. The reader
  refuses incomplete, oversized or unreadable evidence.
- Work on another machine, Git commands in other applications and historical
  operations predating instrumentation are outside this record.
