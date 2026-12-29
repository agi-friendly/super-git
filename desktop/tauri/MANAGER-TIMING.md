# Hidden Manager check timing

Use this diagnostic only on an isolated, generated Manager Practice
profile. No instrumentation is enabled for a normal launch, a real
workspace, a separate lab or a check without the explicit timing option.
The ordinary packaged release and the [existing checks](README.md#verify)
remain the acceptance baseline.

## Reproduce

Build the standard locked Tauri release and set `SUPER_GIT_DOGFOOD_ROOT`
to a new private external test directory. Run from `desktop/tauri`.
Choose **one** diagnostic entry point. Keep the machine idle.

| Purpose | macOS | Windows |
| --- | --- | --- |
| Single hidden launch | `./ManagerPractice.command --check --timing` | `.\ManagerPractice.cmd --check --timing` |
| Full first launch and restart with the existing Git and corrupt-profile checks | `python3 -IB tests/verify_organizer.py --timing` | `py -3 -I -B tests/verify_organizer.py --timing` |
| Summarize one trace | `python3 -IB manager_timing.py FILE` | `py -3 -I -B manager_timing.py FILE` |
| Pipe tests without an app | `python3 -IB tests/verify_manager_timing.py` | `py -3 -I -B tests/verify_manager_timing.py` |

A single launch uses the private `organizer/v1` directory under the test
root. The full check creates a new `organizer-check-*` subdirectory there
under the test root and uses its own `organizer/v1`. Each process gets a
new `manager-timing-*.jsonl`. The single-launch command prints the filename
on stderr. Look for the first-launch or restart stage inside the trace.
Do not substitute the final UI report or the saved workspace for a trace.

## Interpret the result

- The host timestamps each observation in milliseconds from a single
  monotonic clock. The launch watchdog starts at its own marker after
  profile opening. The budget is still **120 seconds** per app process.
  A watchdog failure keeps a nonzero exit and can precede the final report.
- A stage runs up to the next stage marker. The summary groups repeated
  names, including the six individual tab opens. On failure, inspect
  `stage`, `stage_ms` and `pending` before inferring a cause. A trace read
  while running only measures through its latest received event.
- Invoke spans bracket a webview request and its resolution or rejection.
  A worker span measures the parent's observation of one native operation.
  `start → spawn` includes setup and process creation. `spawn → sent`
  includes attachment and scheduling of the pipe threads. **Sent** says
  dispatch was scheduled. It does not prove the child received the bytes.
  `sent → exit` includes worker execution and waiting. `exit → pipes` and
  the final edge include process, pipe and result handling. Early failures
  may omit intermediate edges. The worker's existing **45-second** I/O
  budget begins after attachment and its dispatch guard.
- The host logs picker and example-verification round trips, wait for
  the history slot and profile save calls. A save call can be a no-op.
  A worker error or cancellation may be a deliberately tested refusal.
  Look at the final assertion result and child exit code. Overlapping
  durations must not be added to estimate wall time. Match IDs only
  within a group. Temporal overlap alone cannot prove causation.
- `complete` describes capture termination. `reported_ok` requires the
  successful app report and exit plus the expected timing groups.
  Inspect pending operations separately. An interrupted trace can still
  show the last work in flight. The summary exits nonzero without a
  successful report. A successful timing summary never replaces the Git,
  saved-state, restart or platform checks.

The probe uses the existing hidden report channel without waiting for
diagnostic acknowledgements. Only dictionary names, small run-local
counters, elapsed times, outcome codes and capture status enter the file.
The launcher drains stderr separately, discards unrelated output and
flushes each validated line. The trace is bounded to 8,192 events plus
its footer. Disk or framing failures invalidate evidence. A normal exit
with incomplete capture cannot pass the timed check. This does not
guarantee power-loss durability or eliminate measurement overhead.

## Inside completed workers

The same opt-in check also measures the synchronous reader. The host
sets a private environment switch only for Manager check requests. The
child consumes that switch before Git is started, verifies the original
offline environment and request boundary, and aggregates fixed categories
on the worker thread. No extra Git commands, command arguments, stdout
data, object IDs, paths or raw diagnostics are written to the timing file.
No new renderer command is involved. The ordinary response limit stays
5 MiB. Only a timed response may carry a separate bounded suffix of up
to 4 KiB on the existing private pipe. Stderr stays closed in workers.

The summary accepts the previous timing format too. Inspect these fields
after checking the terminal result and the outer pending list.

- `child_coverage` counts completed workers with data, missing measurements
  and incomplete workers. A cancellation, early failure or watchdog may
  end a worker without a complete internal report. Missing means unknown.
- `child_by_worker` groups costs by operation and category. Compare
  `calls` per `covered` worker and `sum_us` per call. `child_by_kind` combines
  operation types. All inner times are microseconds. The parent envelope
  remains in milliseconds.
- A child record's timestamp is when the parent received that record.
  Each inner measurement is exclusive of nested observed scopes. For
  instance a Git invocation within a checkout contributes to its Git
  category, leaving the checkout's own time in `checkout`. Do not add the
  host envelope to child times. Unmeasured costs include process startup,
  teardown, transmission of metrics and work on other threads.

`environment`, `input` and `decode` precede dispatch. `bind`, `layout`,
`identity`, `store`, `preflight` and `postflight` cover native reader checks.
`native-pre` and `native-post` include Windows checkout layout checks.
`row-proof` covers selected-row verification. `parsing` covers selected
catalog, log, worktree, attribution and display conversions. Other work
stays in enclosing categories. `serialize` and `output` cover the normal
response. Git counters include attempted launches and time through child
completion, including synchronous pipe work. Unclassified verbs are
`other-git`. The separate commit journal retains its own allowlist.

For a controlled comparison, use an idle machine, identical versions of
Git and the desktop runtime, a fresh private example root per build and
exactly one `--check --timing` invocation per build. Compare matched
operations, not totals for two runs that stopped at different stages.
A timing improvement cannot compensate for a failed assertion or timeout.

## Compare an exact-root read

This candidate also reduces repeated Git launches inside a single
checkout observation. This change is independent of timing. It applies
to eligible reads even when diagnostics are disabled. The caller must
already have the exact normalized checkout root, an absolute admin
directory of the supported main or linked layout, and the corresponding
family ID. First discovery, a subdirectory, an unusual admin layout or
a CR/LF in the known paths retains the original separate lookups.

The combined form requests the top, common directory and worktree admin
directory with one offline `rev-parse`. Require exactly three complete
absolute records with no warnings, NUL or CR. Unix retains non-UTF-8 path
bytes. Windows rejects invalid UTF-8 before native canonicalization. An
ambiguous response fails closed without retry. Never open either admin
location before validating the top. The normal native pre/post checks,
worktree inventory, symbolic HEAD, refs, generation and cancellation
checks remain in place. Each observation still starts a new Git process.

To verify on each host, compare the new binary against its immediate
parent. Run the focused core tests and the unchanged Manager check with
the same locked dependencies and separate private example roots. On
Windows use a native Developer PowerShell and a short local NTFS path.
Stop at a failed check and summarize that trace. Do not automatically
rerun a timed-out check or substitute a smaller test for acceptance.

```sh
# From the repository root in the candidate
cargo test --offline --locked -p super-git-core --lib git::log::coordinates
```

Compare paired worker kinds and coverage. For a completed ordinary
`read` worker with three eligible checkout observations, expect six
fewer `rev-parse` calls. The total can include other preflight commands
that query Git separately. Review output and Git fingerprints as well
as command counts. These numbers do not prove a platform speedup without
native measurements.

## Compare revision boundaries

For a successful Manager member revision, compare child counts for
the same action and profile stage. The worker still binds the member
first. Inside the revision read, one fresh location check precedes the
read and another follows it. Both appear as `preflight` in the trace.
The separate `postflight` counter covers the earlier slot verification
during binding. It is not the final location check.

For each successful `revision-blame` worker, expect two `preflight`
calls instead of five. For each other successful revision worker, expect
two instead of three. Check per-worker records by ID so that canceled
or partially reported requests do not distort the comparison. For a
member Blob or Blame read, require both row proofs, four ref catalog
checks and five checkout observations including the initial binding.
On Windows each checkout must still include both `native-pre` and
`native-post`. The identity walks for a checkout and its Git directory
remain independent. No observation crosses an action boundary.

The Tauri grant check can itself call Git on macOS. A lower count of
those commands need not occur on Windows. Keep the same workload and
budgets, and report the full gate separately from the matched subset.
A partial baseline cannot establish a whole-run speedup.
