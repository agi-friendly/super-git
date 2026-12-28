# Documentation

This directory contains the current product documentation for `super-git`.

## Recommended Reading Order

1. [Getting started](getting-started.md)
2. [Command reference](command-reference.md)
3. [Safety model](safety-model.md)
4. [Architecture](architecture.md)
5. [Roadmap](roadmap.md)
6. [ADR 0001: CLI First](adr/0001-cli-first.md)
7. [ADR 0002: Read-only desktop history](adr/0002-desktop-history.md)
8. [ADR 0003: Reviewed local commit](adr/0003-local-commit.md)
9. [ADR 0004: Selective staging and commit](adr/0004-selective-staging.md)
10. [ADR 0005: Explicit local links](adr/0005-linked-work.md)
11. [ADR 0006: Work Commit](adr/0006-work-commit.md)
12. [ADR 0007: Work History](adr/0007-work-history.md)
13. [ADR 0008: Local Repo Space overview](adr/0008-space-overview.md)
14. [ADR 0009: Reviewed Space Fetch](adr/0009-reviewed-space-fetch.md)
15. [ADR 0010: Reviewed HTTPS fetch](adr/0010-reviewed-https-fetch.md)
16. [ADR 0011: Incremental fetch](adr/0011-incremental-fetch.md)
17. [ADR 0012: Interest cues](adr/0012-interest-cues.md)
18. [ADR 0013: Reference history](adr/0013-reference-history.md)
19. [ADR 0014: Review checkpoints](adr/0014-review-checkpoints.md)
20. [ADR 0015: Unified trial and external examples](adr/0015-unified-trial.md)
21. [ADR 0016: Repo Manager and named spaces](adr/0016-repo-manager.md)
22. [ADR 0017: Work and Manager navigation](adr/0017-manager-navigation.md)
23. [ADR 0018: Repository discovery](adr/0018-repository-discovery.md)
24. [ADR 0019: Work log selection and copying](adr/0019-log-selection.md)
25. [ADR 0020: Manager usability](adr/0020-manager-usability.md)
26. [ADR 0021: Desktop filter safety](adr/0021-desktop-filter-safety.md)
27. [ADR 0022: Checkout verification](adr/0022-checkout-verification.md)
28. [ADR 0023: Work navigation](adr/0023-work-navigation.md)
29. [ADR 0024: Responsive Manager](adr/0024-responsive-manager.md)
30. [ADR 0025: Family catalog](adr/0025-family-catalog.md)
31. [ADR 0026: Changes](adr/0026-changes.md)
32. [ADR 0027: Revision files](adr/0027-revision-files.md)
33. [ADR 0028: Read-only Tauri log](adr/0028-tauri-log.md)
34. [Desktop setup, tabs, log selection, discovery, Repo Manager and verification](desktop.md)
35. [Commit messages](contributing/commit-messages.md)

36. [ADR 0029: Local Tauri workspace](adr/0029-tauri-workspace.md)

## Desktop migration

Use the [feature and verification matrix](desktop-parity.md) to compare the AppKit baseline with the shared desktop. Each release needs separate evidence for both supported platforms.

## Current Source Of Truth

- `README.md` introduces the project for humans discovering it on GitHub.
- `AGENTS.md` tells new coding-agent sessions how to work safely in this repo.
- `docs/safety-model.md` defines the active safety contract.
- `docs/command-reference.md` describes the current CLI behavior.
- `docs/roadmap.md` tracks planned direction.
- `docs/contributing/commit-messages.md` defines the commit history standard.

## Internal Planning

Implementation plans and design checkpoints live under:

- [internal/plans](internal/plans/)
- [Single-worktree commit preview proposal](internal/plans/2026-12-26-commit-preview.md)
- [Global config and saved repositories design](internal/plans/2026-06-06-global-config-and-saved-repositories.md)
- [Worktree create preview contract](internal/plans/2026-06-07-c6-0-worktree-create-preview-contract.md)
- [Worktree remove preview contract](internal/plans/2026-06-07-c7-0-worktree-remove-preview-contract.md)
- [Worktree remove confirmation contract](internal/plans/2026-06-07-c7-c-worktree-remove-confirmation-contract.md)
- [History edit preview contract](internal/plans/2026-06-10-c8-0-history-edit-preview-contract.md)
- [History edit drop contract](internal/plans/2026-06-12-c8-drop-history-edit-contract.md)
- [History edit reorder contract](internal/plans/2026-06-13-c8-reorder-history-edit-contract.md)
- [Conflict prediction contract](internal/plans/2026-06-12-c9-0-conflict-prediction-contract.md)

These files are useful for project history and implementation context, but the
public-facing contract should be reflected in the main docs listed above.

## Reviews

Point-in-time review reports (snapshots, not active contracts) live under:

- [internal/reviews](internal/reviews/)
- [2026-06-10 full project review](internal/reviews/2026-06-10-full-project-review.md)

## Archive

Original research and dual-brain notes moved to:

- [archive/original-notes](archive/original-notes/README.md)

ADRs 0002 through 0029 record the desktop trials and their boundaries. The
archived notes remain historical. The CLI still guards supported writes through
the following lifecycle.

```text
inspect -> preview -> execute -> undo
```

Undo is action-specific. Destructive flows that cannot honestly prove
reversibility use explicit confirmation and recovery hints instead of an
automatic undo token.
