# ADR 0015: One desktop trial and isolated example data

## Status

Accepted for local macOS trials. Updates the launch and storage choices in
[the first desktop trial](0002-desktop-history.md). The CLI and desktop
approval contracts are unchanged.

## Context

A developer can open the whole source tree as one IDE project. Disposable Git
checkouts inside build output can then appear as unrelated project roots.
Moving old checkouts would also break absolute worktree pointers, saved
identities and review evidence. Separate walkthroughs are useful for tests
but make it hard to return to an ongoing draft in a single application.

## Decision

Build one **Super Git Trial** app. A normal launch asks which profile to open
before it loads any repository or acquires a session lock. An explicit folder
or workspace shortcut opens the personal profile. It starts empty and uses
only the user's chosen folders and saved local session. The example profile
uses packaged Python modules to create real local Git data on first use.
It has a dedicated home, pinned target, tabs, checkpoint and verified pair of
example links. It never imports personal folders, writes a fake receipt,
opens a server or performs a startup fetch. Only reviewed actions can stage,
commit or update tracking refs. Quit and reopen to change profiles.

The Python resolver accepts an explicit environment setting, then a
checkout-local ignored preference, then a per-user default. A copied bundle
uses the environment or default. Reject an unsafe setting rather than
creating the example somewhere unexpected. Reuse requires the original
profile and checkout identities. Preserve partial or unrecognized data for
inspection. Never move, reset, delete or silently adopt a previous trial.

Existing walkthrough names share this policy. Each retains its own state
outside the project. A legacy relative QA argument under `target/` maps to
the external QA directory. Repeated QA must choose a new output directory.
The Rust test suite can use an external temporary directory independently.

## Consequences

The app needs local developer tools, compatible Git and Python for examples.
It is a development build for the local architecture. No installation,
distribution signing, migration, background polling or system trust changes
are part of the trial. The first example setup takes longer than resume.
Local state is private plaintext. Directory ownership and identity checks
help prevent accidental reuse or redirection. They cannot defend against a
malicious process with the same user's privileges. Keep the profile on a
trusted local filesystem and avoid concurrent external edits.

See the [launch and verification guide](../desktop.md) for the storage
layout, mode shortcuts and checks against disposable repositories.
