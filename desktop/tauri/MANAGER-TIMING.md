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
