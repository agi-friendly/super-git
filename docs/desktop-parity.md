# Desktop migration inventory

This is a comparison at commit `48a89512dc9e14926417e716029cd8f5b03354cc`.
The [AppKit trial](desktop.md) is the behavior reference. The
[Tauri log](../desktop/tauri/README.md) is the starting point on macOS and
Windows. Later deliveries need their own evidence. This inventory maps
source and existing checks. It does not record a test run. For current
release checks, start with the [integration checklist](#next-integration-checks).

**Keep** identifies a usable Tauri behavior to protect. **Partial** names
the remaining difference. **Missing** means no equivalent Tauri user flow
at this revision, even when Rust already has a helper. **Gated** means an
additional platform, storage, write or network contract must pass before
the action can be offered. A disabled control does not count as parity.

## Read surfaces and cutover checks

Use the table below for the integrated baseline `f55be7e`. The historical
inventory remains useful for finding the AppKit entry points. A separately
built example never establishes access to ordinary workspaces.

| AppKit flow | Standard Tauri entry and scope | Remaining gate |
|---|---|---|
| Open and browse history | Workspace reads one exact checkout. Organizer adds local registrations, tabs, spaces, a work target, saved messages and reading positions on both hosts. | Check native pickers and failed saves. The limited macOS copy rehearsal cannot migrate every existing profile. |
| Manager and family approval | Both hosts support direct review. macOS adds parent search and Track Family. | Windows parent search in Manager Practice requires separate direct review. No implicit approval of a sibling. |
| References and investigation | Work → Branches & Tags reads the loaded catalog on both hosts. Combined HEADs, Linked Work, columns, copy and text cues are available. | Branch Manager is a separate macOS example. Path cues, checkpoints and Overview are macOS Organizer features. |
| Commit details and Files | On both hosts one verified revision can open Details, Files, folder history and supported Blame reads. | Modeless exploration across log sources remains open. The selected-files viewer and per-file counts have separate example gates. |
| Working changes | The primary macOS Organizer can inspect supported staged and working versions and review staged sets. | Standard Windows status stays unavailable. Work Changes binds two sealed examples only. |
| Execute and reconcile | Stage, Commit and Work History require the separate macOS Writer Lab and generated inputs. | Ordinary writes, multi-repository recovery and Windows write safety remain open. |
| Transfer | The macOS Organizer can review locally. Fetch Practice has its own examples. | Standard packages cannot transfer. Live accounts and remote operations require separate approval. |

### Windows branch inspection prerequisite

Keep the macOS-only branch role isolated. A Windows port first needs a
fixed-volume equivalent of the registered family proof. Bind the exact
approved root, members, checkout generations and administrative slots.
Reject any unapproved destination **before** opening the endpoint. Keep
handle and identity evidence across the read, then recheck membership and
the base ref and tip before publication. Reject stale tickets, aliases,
junctions, replacement and unsupported layouts. A direct family read
cannot substitute for a scoped proof.

Compare a synthetic family with Git on NTFS, including equal tips,
detached, locked and missing checkouts, different author and committer
times and a changed comparison base. Keep working status unknown until
a separate working reader is verified. Require native role refusals,
cancellation, restart and unchanged profiles and Git data. The existing
ordinary picker uses only one loaded log and cannot certify these cases.

## Run the references

Start at the checkout root with a fresh external `SUPER_GIT_DOGFOOD_ROOT`.
Use dedicated profiles and disposable local repositories for all comparisons.
The launchers have different names, locations and storage rules.

| Surface | Entry points | Check before moving on |
|---|---|---|
| AppKit chooser | `desktop/build.sh` then `desktop/trial.command` or Finder → `target/Super Git Organizer.app` | Open Example Space (⌘1) is bounded to its own checkouts. Open My Workspace (⌘2) can start empty. Quit to switch profiles. Both allow separately reviewed operations. |
| AppKit direct | `desktop/trial.command --example`, `desktop/trial.command --workspace [folder]`, or a plain folder argument | The executable is `target/Super Git Organizer.app/Contents/MacOS/SuperGit`. Separate startup options include `--all`, `--overview`, `--history` and `--tabs` with 1–32 starting paths. Saved tabs take precedence over initial shortcuts. See `Trial.validSession` for argument order. |
| AppKit isolated profiles | `desktop/practice.command`, `desktop/workspace.command` | Practice binds three disposable checkouts and restricts external folders. My Workspace accepts user choices. A fresh Practice run with `--fresh` keeps the old profile. |
| AppKit walkthroughs | `desktop/demo.command`, `desktop/refs.command`, `desktop/cues.command`, `desktop/checkpoints.command` | Mixed file versions and links, branch/tag collisions, independent cues and new reachability. |
| AppKit review and transfer walkthroughs | `desktop/history.command`, `desktop/overview.command`, `desktop/fetch.command`, `desktop/https.command`, `desktop/incremental.command` | Prepared work outcomes, local comparisons, disposable bare origins and isolated loopback HTTPS. Never substitute a live remote. |
| Tauri release | Build using the [locked host instructions](../desktop/tauri/README.md#build). On macOS use `desktop/tauri/Practice.command` or `desktop/tauri/Workspace.command`. On Windows use `desktop/tauri/Practice.cmd` or `desktop/tauri/Workspace.cmd`. | Practice creates three histories. Workspace takes one explicitly selected standalone checkout via a native dialog or `--folder`. A canceled dialog grants nothing. A direct executable invocation without a grant exits. No AppKit import. |

The AppKit shell starts in `main.swift`, `Application.swift` and
`Window.swift`. Follow `applicationDidFinishLaunching`, `startSession`,
`installMenus`, `rebuildSwitcher` and `validateMenuItem` for routing, input
ownership and disabled actions. `Trial.swift` and `TrialChooser.swift`
separate the launch choices. `legacy_launcher.py`, `workspace_launcher.py`
and `dogfood.py` in [desktop/tests](../desktop/tests) isolate the walkthroughs.

### Reading the tables

- **Source** names [desktop/macos](../desktop/macos) files without
  `.swift`. Names starting with `desktop-` refer to Rust
  [example helpers](../crates/super-git-core/examples) without `.rs`.
  The [bundle build](../desktop/build.sh) enumerates all 16 helpers.
- **Checks** names `desktop/tests/verify_<name>.py` by suffix. The base
  reader check is `verify.py`. These are reference scenarios to reproduce
  through Tauri. The Swift probes exercise AppKit only. See the
  [full commands](desktop.md#verify), including measurements and fixtures.
- The Tauri references below are relative to [desktop/tauri](../desktop/tauri).
  Its existing release checks are `tests/verify_ui.py` against the hidden
  Practice report, `tests/verify_reader.py`, Workspace `--check`, nested
  Rust tests and `web/tests/model.cjs`. The Workspace check substitutes a
  fixed choice. It cannot certify the native picker or its cancel button.

## Workspace and Manager

| User flow and acceptance condition | Source | Tauri at baseline | Checks |
|---|---|---|---|
| Launch and restart. Enter Manager before visiting the other Practice tabs, then open 10k and 100k, jump to both ends and return. Retain each verified identity, even on the first visit. Reject switched profiles, broken demo data and invalid options. | Trial, TrialChooser, History, Application | Partial. Separate launch modes exist. No chooser, persistent sessions or example workflows. | `trial_paths`, `trial_ui`, `practice_launch`, `practice_safety` |
| Open Folder (⌘O) from Work. Verify the proposed checkout before clearing selection, search or scroll. Offer another choice or an explicit Find Repositories for ordinary parents. Keep the old log on failure. | OpenFolder, FolderFeedback, Application, desktop-catalog | Partial. Launch-time choice only. | `open_folder`, `manager_catalog` |
| Add Folders in Manager (⇧⌘M). Show per-folder results for mixed input. Review exact available main and linked additions once, then compare a second snapshot. Preserve earlier scoped grants. | SpacePicker, CatalogReview, RepoManagerState, desktop-catalog | Missing. A single launch grant cannot authorize siblings. | `manager_ui`, `polish_ui`, `discovery_parity`, `discovery_parity_ui` |
| Verify layout and settings before Git. Recognize supported Git-generated options and quoted merge refs. Force built-in monitor and untracked cache off. For reviewable descriptive metadata require explicit verification of that one checkout. Keep unsafe settings and broken pointers blocked. | DiscoveryScan, DiscoveryPanel, RepoManagerState, desktop-catalog | Partial. The standalone reader has its own stricter checks. No review flow. | `discovery_settings`, `quoted_ref`, `quoted_ref_ui`, `monitor_settings`, `monitor_operations`, `monitor_ui` |
| Find Repositories, Remember Roots and Rescan. Stop at the first marker, skip hidden, admin, cache and linked filesystem detours. Respect 32 roots, depth 5, 2,000 folders, 20,000 entries and the scan deadline. Show partial coverage, Stop, Back and Restart Search. Never start a watcher. | DiscoveryWalker, DiscoveryScan, DiscoveryPanel | Gated. Scoped discovery needs a supported root and metadata verifier on each OS. | `discovery_ui`, `discovery_scope`, `discovery_limits`, `discovery_upgrade` |
| Continue up to 100 marker checks per step, including skips. New rows start unchecked. Select verified, family, first batch or all. Restore forgotten rows individually. Recheck the original walk, reviewed settings and selected identities. Save up to 100 registrations per approval. Preserve prior successful batches and retry remaining choices only. | DiscoveryPanel, DiscoveryScan, RepoManagerState | Missing. Search continuation and registration are separate decisions. | `discovery_batches`, `discovery_capacity`, `large_catalog` |
| Track Family from a verified main or linked row. Preview direct parents, add or reset linked folders, explicitly exclude outside members or refuse. Confirm again, refresh, pause and resume by review. Distinguish locked, detached, prunable, missing, changed and unverified. New siblings appear in the catalog only. | FamilyCatalog, FamilyReview, SpacePicker, desktop-catalog | Gated. No ongoing family grant. Limit 32 parents and 100 members including exclusions. | `family_safety`, `family_scope`, `family_ui` |
| Browse All Repositories, Favorites, Recent and Open Tabs. Search collapsed children by folder, alias, branch or path. Distinguish duplicate names by full path, show memberships, star, expand, open by row or double-click. Manual family order and Path sort persist separately. | RepositoryList, RepoManagerState, SpacePicker | Missing. Fixed launch buttons only. | `polish_ui`, `manager_usability`, `usability_upgrade` |
| Forget one or several registrations with confirmation. Block the entire set on an active log, tab, pin, draft, favorite or space reference. Keep exclusions across refresh. No deletion of Git data or history. | CatalogReview, SpacePicker, RepoManagerState | Missing | `manager_usability`, `family_scope` |
| Use cached rows while a check runs. Refresh, Stop or leave Manager. Merge only current observations into current order. Late results cannot resurrect a forgotten row, revert edits or transfer the pin. Verify again on open. | SpacePicker, RepoManagerState, FamilyCatalog | Missing | `manager_editing`, `polish_switch`, `measure_manager.py`, `measure_family.py` |
| Create a named Repo Space from tabs or the sidebar. Create Only and Create & Open differ. Support up to 32 ordered members, shared across spaces. Search and change candidate sources without dropping selections. Left Browse leaves an edit resumable. Save a valid name with Return or discard pending edits. | SpacePicker, SpaceRows, RepoManagerState | Missing | `manager_editing`, `manager_ui`, `manager_upgrade`, `polish_upgrade` |
| Drag or use arrows to reorder spaces, members and tabs independently. Rename, remove a member, Apply Tabs, Update Space, Open Space or confirm Delete Space. Keep temporary edits distinct from saved membership. Deleting the active space keeps live tabs, reading position and pin. | SpacePicker, SpaceRows, CatalogReview, Application | Missing | `manager_usability`, `polish_switch`, `manager_editing` |
| Open or switch with + and ⌘T, search verified visits, jump to Manager. Switch Log also lists siblings. Reorder, close by ×, middle click, menu or ⌘W, reopen with ⇧⌘T. Preserve an inactive neighbor's selection. Keep an outside target after the last tab closes. | WorkTabs, TabChooser, Application | Partial. Fixed tabs reopen HEAD. No editable order, recent list or reopen stack. | `tab_chooser`, `work_tabs` |
| Wrap with Control-Tab, Control-Shift-Tab or ⇧⌘[ and ⇧⌘]. ⌘1–9 follow visible order with no missing-position action. Show short family aliases and disambiguate collisions without changing identity. Keep shortcuts out of text, composition, dialogs and other windows. | WorkTabs, RepositoryAliasEditor, Application | Missing for tab management | `numbered_tabs`, `work_tabs`, `work_log` |
| Set as Work Target from eligible HEAD, Show Target Log (⌥⌘T), flag outside tabs or space. Restore the last single selection, viewed scope and pinned editor independently. A missing checkout or unreachable SHA remains unresolved. | History, Application, Draft, ReferenceNavigation | Missing. Baseline explicitly has no pin or draft. | `verify.py`, `drafts`, `generation_ui`, `work_resume` |
| Persist private session data with a stable sibling lock and atomic save. Keep unsaved state visible, Retry Save without repeating Git, guard exit, reconcile only an exact verified receipt and unchanged original draft. Keep damaged state intact. | History, SessionRecovery, Application | Gated. Per-window navigation is memory-only. | `session_failure`, `draft_reset`, `work_resume` |

## Work history browsing and inspection

| User flow and acceptance condition | Source | Tauri at baseline | Checks |
|---|---|---|---|
| Read HEAD, detached or empty checkouts, local branches, cached remote branches, commit-bearing tags and All Commits. Separate actual HEAD from View. Exclude private roots, peel annotated tags, preserve symbolic destinations and reject missing history. | References, ReferenceBar, desktop-reader, desktop-refs | Keep. Local scope picker and labels in `web/src/app.ts`. | `refs`, `refs_ui`, `verify.py` |
| Browse Branches & Tags (⇧⌘B) by type, name, subject or ID. Use the remote default shortcut. Follow full labels from a commit. Rank viewed ref then HEAD, locals, remotes, tags and aliases. Remember one selection per scope. | ReferencePicker, ReferenceNavigation, Timeline, Application | Partial. Grouped picker and up to two badges with a remainder count. No persistent per-scope bookmarks or searchable picker. | `refs_ui`, `work_log` |
| Scroll 100-row pages with graph continuity, move across row 100, jump to oldest local or first, go back, stop, retry and reload. Preserve the visible SHA and offset. Reject changed shallow boundaries, parent mismatches, duplicate pages and stale replies. | Graph, LogPaging, LogViewport, Timeline, desktop-refs | Keep. Bidirectional scroll, End/Home, Return and Cancel. Compare limits below. | `history_boundary`, `history_boundary_ui`, `continuation_scope`, `continuous_log`, `window_recovery` |
| Find (⌘F), continue reading or searching (⌘L), reload (⌘R). Filter by subject, author, committer, SHA, source and labels. Clearing search restores position. | Timeline, Application | Partial. NFC search highlights loaded rows. Find Next or F3 scans up to 1,000 more. No combined source filter. Keep the original strings intact. | `work_log`, `continuous_log` |
| Include target log. Merge two loaded histories by committer time, collapsing only a shared commit of the same family and instance. Keep checkout-specific row keys. Verify both continuations before appending either. | Timeline, Application, desktop-reader | Missing. A second independent log cannot provide a merged list. | `drafts`, `selection_ui`, `history_boundary_ui` |
| Select with keyboard, range, toggle, Select All loaded and context click. Show source counts. Clear stale batches, keep only one saved reading position. Reorder, resize, hide or reset columns including source and both people and timestamps. | LogColumns, LogViewport, LogCopy | Partial. Range and toggle work in the loaded window. Fixed five columns, active metadata and count only. | `selection_ui`, `selection_upgrade`, `work_log` |
| Copy visible TSV in display order without graph, full SHA, plain subject, explicit private path plus SHA or one full message. Discard stale message reads. Enforce output bounds and focused editor ownership. | LogCopy, LogColumns, desktop-history, desktop-ref-detail | Missing. Keep the test destination isolated from the system clipboard. | `selection_ui`, `work_log` |
| Inspect one commit via Return, double-click or Details. Verify membership. Show full message, tree, parents, path filter and patch on demand. Compare a merge to its first parent and a root to the empty tree. Preserve binary and oversized notices. | CommitDetailSheet, HistoryController, desktop-history, desktop-ref-detail | Partial. Active summary, full SHA, ordered parents, people, times and refs only. | `history_reader`, `history_ui`, `refs_ui` |
| Files at one selected row or the viewed checkout HEAD. Keep the independent window anchored during Work navigation. Filter a folder, use breadcrumbs, Up, Open, Preview and Stop. Show stored symlink text, gitlinks and unsupported content without following paths. | FilesViewer, FilesReader, desktop-files | Missing. A second log window is independent of this viewer. | `files`, `files_ui` |
| File or Folder History and Show Diff. Verify exact revision, raw path tokens and each parent separately. Follow only unambiguous, unchanged-content file renames. Report partial walks. | FilesReader, FilesViewer, desktop-files | Missing. Reuse the revision reader independently of working status. | `files`, `files_ui` |
| Configure independent author, title, no-key and family-instance path cues. Navigate or filter cue jumps with ⌘[ and ⌘]. Keep every row, report unverified paths and focus a matching file in Details. | CueBoard, CueSheet, InterestCues, desktop-cues | Missing | `cues`, `cues_ui`, `measure_cues.py` |
| Set, update, replace or forget a checkpoint explicitly. Compare reachability per checkout, branch and scope. Previous New, Next New and Cued only preserve the log. Report rewrites and uncertain comparisons. No automatic advancement or combined checkpoint. | Checkpoint, CheckpointBar, CheckpointController, CheckpointSheet, desktop-checkpoint | Gated. Independent local evidence and platform identity required. | `checkpoints`, `checkpoints_ui` |
| Space Overview (⇧⌘O) reads Open Tabs locally, up to four concurrently. Refresh local status, upstream availability, ahead/behind and reflog observations separately. Compare upstream-only or recent HEAD, all tabs or selected, inspect patches and open a log. Save Watch intersects criteria independently of cues. | Overview, OverviewController, OverviewPanel, desktop-overview, desktop-incoming | Missing. A cached ref label makes no claim about server freshness. | `overview`, `overview_ui`, `cues_ui` |

**Paging differences.** AppKit keeps up to 10,000 loaded commits per source
before offering another single unfiltered window. Filtered and combined
histories stop at the cap. Its jump scan is bounded at 200,000 commits.
Tauri retains up to 1,000 rows plus a temporary return position, clears an
evicted selection with notice and limits offsets to below 200,000. It
shows a count for graphs wider than eight lanes. Preserve its virtualized
grid, second independent window, NFC search across page boundaries and
explicit limits. Check both the graph and the ordered parent IDs against Git.

## Changes, local work and transfers

| User flow and acceptance condition | Source | Tauri at baseline | Checks |
|---|---|---|---|
| Edit a message (⌘D) while reading another checkout. Keep per-checkout drafts, Tree or Flat, folder and Space-key selection, Select All or Matches, Select Staged and whole-file Staged or Working choices. Mark invalid choices for review. On HEAD drift explicitly keep the message and reset choices. | Draft, DraftPanel, DraftRows, History | Missing. Local draft picks never stage a path. | `drafts`, `draft_reset`, `selective_ui` |
| Toggle Changes (⇧⌘D), filter All, Staged or Unstaged, inspect HEAD → Index and Index → Working tree for the pinned file. Refresh or return to the previous log. Keep mixed files staged by default. Reject ambiguous paths and unsupported conversions. | ChangeInspection, ChangesPane, desktop-changes | Gated. Working status unavailable. Preserve separate version selection and comparison. | `changes`, `changes_ui`, `filter_safety`, `filter_ui` |
| Review Stage and Stage Selected Files. Bind exact paths, working bytes, modes and original index. Require explicit staged replacement acknowledgment. Rebuild under index lock, guard refs, retain the original index and receipt. Pending or uncertain results block further writes. | Stage, CommitSheet, Application, desktop-stage | Gated. No hunk selection, implicit unstaging or automatic rollback. | `selective`, `selective_ui`, `stage_identity`, `safety_gates` |
| Review Commit and Commit Locally. Show included staged versions, kept staged paths, later edits, message, parent and checkout. Revalidate under lock. Verify tree and commit before moving the reviewed local branch. Preserve unrelated work and stop on uncertainty. | Commit, CommitSheet, SessionRecovery, desktop-commit | Gated. Staging and committing require distinct approvals. | `commit`, `commit_ui`, `generation_ui`, `session_failure` |
| Mark or clear (⌘K), link two explicit endpoints, search Linked Work (⇧⌘K), add, rename, remove, open related and go back. Bind full IDs and local identities. Offer an explicit same-commit destination change. Distinguish missing from unreachable. | WorkLinks, NewLinkSheet, LinkBrowser, LinkController, desktop-locate, desktop-ref-locate | Missing. No matching by message, ticket or date. | `locate`, `links`, `refs_ui` |
| Work Commit. Prepare 2–4 distinct repositories from tabs with individual or shared messages. Approve each target and run sequentially. Stop on first problem. Preserve success, reopen original tab, verify receipt, review only remaining targets, retry link save independently or confirm archive. | WorkController, WorkDashboard, WorkRun, desktop-commit | Gated. No multi-repository transaction. Never rerun successful or uncertain targets. | `work`, `receipt`, `work_resume`, `session_failure` |
| Work History (⌘Y). Search active and archived work, dates, outcomes, targets and recorded Git labels. Inspect activity and commands. Verify receipt and patch, open exact log or links, continue an active review. Never replay an event. | WorkHistory, HistoryBrowser, HistoryController, desktop-history | Missing. Recorded outcomes, currently verified historical evidence and interrupted-operation recovery require separate proof. | `history_reader`, `history_ui`, `receipt` |
| Review Fetch from Work, History or Overview. Start unchecked. Group Open Tabs by family and remote, up to four worktrees in total. Show blocked reasons, stop after current, inspect incoming changes, retain partial or unknown outcomes and request fresh review. | Fetch, FetchController, FetchSheet, desktop-fetch, desktop-incoming | Gated. Local bare test origins only for this comparison. A selection, saved space or pin never changes the approval scope. | `selection_fetch`, `fetch`, `fetch_ui` |
| HTTPS transfer. Review destination and trust offline. Optional one-group Basic credential, remove before approval, never store. Reject redirects and ambient helpers. Verify server, pack and reviewed tracking refs. | CredentialSheet, FetchController, desktop-fetch | Gated. Use only loopback, disposable credentials and per-process test trust in QA. | `https`, `https_ui` |
| Incremental HTTPS. Disclose only previously verified upstream tips bound to this instance, address and trust. Cover no-op, bounded full receive, missing evidence and invalid acknowledgments without silent retries. | Fetch, desktop-fetch, Rust `git/space_fetch` | Gated. Never advertise arbitrary local commits. | `incremental`, `incremental_ui`, `large_increment` |

For working comparisons use one mixed file whose HEAD is A0/B0, index is
A1/B0 and disk is A2/B1. Staged must show A0 → A1. Unstaged must show
A1 → A2 and B0 → B1. A successful preview grants no write approval.
Exercise the [selective staging and commit refusals](safety-model.md#desktop-selective-staging)
with disposable data. A successful local commit may advance only the
reviewed ref. A successful Fetch may update only approved tracking refs.
Check unrelated staged content, files, HEADs, other refs and other
checkouts against the expected delta.

## Contracts shared across teams

1. **Native authority.** Keep `permissions/log.toml`, `tauri.conf.json`
   and `src/main.rs` restricted to local bundled content and named
   operations. The primary may open one secondary log. Neither receives
   general shell, filesystem, browser, clipboard or network access.
   `report` is for checks. Render untrusted values as text. Return bounded,
   sanitized diagnostics. Avoid client-supplied paths, Git syntax,
   generation proofs and paging cursors.
2. **Read identity.** Follow `src/reader.rs`, `src/reader/guard.rs` and
   `src/navigation.rs`. Bind each grant to the exact checkout, family,
   instance, Git directory, generation and allowed configuration. Recheck
   persisted scopes and discovery proofs before and after a read. Retain
   full ref names, snapshot, position, next SHA and ordered parents.
   Resolve Files and Details against a verified source row. Never identify
   a row across tabs by SHA alone. Preserve byte identity when normalizing
   search text. An observed identity check cannot prevent every concurrent
   filesystem replacement.
3. **Async ownership.** Keep `src/session.rs` and `src/worker.rs`
   window-local for navigation, generation, cancellation and late reply
   checks. Exercise worker and descendant cleanup on abnormal exit.
   Separate persistent profile state from each window's ephemeral cursor,
   query, batch selection and return position. Give one owner responsibility
   for updates so a background read cannot replace newer edits.
4. **Local data.** AppKit uses `session.json`, `session.lock`,
   `linked-work.json`, `review-checkpoints.json`, `fetch.json`,
   `work-run.json` and archived `work-<UUID>.json` alongside separate Git
   receipts. Treat paths, plain-text drafts and stamps as private. Keep
   stores separate by default. Test compatibility only on copies of closed
   synthetic profiles, retaining originals for rollback. Never import an
   execution approval. Reverting a profile cannot undo a Git operation.
5. **Platform gates.** The [Windows reader](safety-model.md#experimental-windows-read-only-adapter)
   binds local fixed NTFS identities using opened handles. Reject uncertain
   aliases, reparse points, device paths and UNC. Preserve canonical spelling.
   Direct core catalog support does not extend the original Tauri standalone
   grant. Check the non-Unix refusals in `git/log/catalog.rs`,
   `git/log/checkpoint.rs`, `git/log/filters.rs`, `git/log/working_diff.rs`
   and the separate generations in `git/log.rs` under
   [super-git-core](../crates/super-git-core/src). Port discovery, tracking,
   working status and write-bound identity independently. Keep unknown
   status distinct from clean on both platforms. Require proven locks,
   atomic replacement, receipt recovery and native tests before enabling
   any Windows mutation. No general read grant permits writes on macOS either.
6. **Approval separation.** Preserve the [safety model](safety-model.md)
   for each operation. No implicit stage, checkout, fetch, sign-in, repair
   or retry. Maintain offline readers and the unused versus active filter
   distinction. Review transport, credentials and pack publication separately.
   Keep authentication material outside renderer state, URLs, logs,
   arguments, environment and persisted profiles.

## Delivery order and retirement gates

| Dependency | Independent work after that dependency | Evidence needed to advance |
|---|---|---|
| Fixed launch grants and verified reader | One owner for native grants, capability checks and profile persistence. In parallel, source-row detail and Files readers can use existing log snapshots. | Refuse same-path, same-SHA replacements, broken metadata and stale scope. Verify cancellation and two windows independently. |
| Durable verified checkout keys | Manager, discovery and tracked-family approval can progress alongside tab layout, space editing, aliasing, reading positions and a separate pin. | Start empty and restart. Include collisions, unavailable and forgotten paths, 127 markers, delayed checks, switched spaces, canceled edits and a failed save. |
| Verified row and window context | Columns and copy, combined history, cues and checkpoints can progress alongside local Overview and Linked Work. | Differentiate equal SHAs across checkouts. Verify per-parent comparisons, snapshot drift and graph continuity. Check large-history position and selection across page seams. |
| Verified pin and supported working reader | Drafts and Changes can progress alongside read-only history inspection. Start independent review of platform locking and recovery. | Check mixed versions, renamed and untracked files, status failure, blocked filters, no sentinel execution and unchanged Git fingerprints. |
| Approved platform-specific execution contract | Selective stage and local commit first. Work Commit depends on a verified local receipt, then link publication and history recovery. Fetch has its own local, TLS and incremental gates. | Verify exact objects and unrelated state, stale review, lost response, restart, partial success, failed storage, unavailable capability and no credential disclosure. |

The [CLI parser](../crates/super-git-cli/src/args.rs) exposes separate
repository and configuration commands, inspection, conflict prediction,
worktree listing, stage, worktree create/remove and history-edit plans,
execution and action-specific undo. Manager registration or Forget never
creates or removes a Git worktree. The desktop matrix grants no CLI
execution surface and adds no checkout, cherry-pick, rebase, push,
line history or editor requirement.

Before retiring AppKit, record each row's candidate commit, release
launcher, native host and result, including refusals and any remaining
difference. Keep AppKit runnable while any row, platform or rollback
decision remains open. Preserve the existing core and example checks.
At the reference commit the Ubuntu push/PR workflow and scheduled or manual
macOS workflow run the root Rust checks. Neither verifies the separate
Tauri package or the Swift UI. Require repeatable packaged checks on both
desktop hosts and explicit review of installer, signing and rollback.
Use synthetic Git oracles, before/after fingerprints and isolated copy
destinations. Compare first usable input and completed refresh separately
with `measure_work_navigation.py`, `measure_manager.py`, `measure_family.py`
and `measure_cues.py`.

### Next integration checks

- **Standard packages.** On both hosts, verify log and Files reads, then
  restore Organizer tabs, spaces, pin and draft independently. Check both
  sides of Changes on a verified primary macOS Organizer pin. Windows and
  the standalone Workspace log must report working status as unavailable.
  Keep macOS [Fetch review](../desktop/tauri/FETCH.md) offline.
- **Manager Practice.** Run [the packaged check](../desktop/tauri/tests/verify_organizer.py)
  on each host. Require first launch and restart within the existing
  120-second watchdog per run, corrupt-profile refusal and unchanged Git
  fingerprints. A timeout fails the check. Record the last completed step
  and pending operation before attributing a cause.
- **Separate macOS builds.** Exercise [Writer Lab](../desktop/tauri/WRITER-LAB.md)
  on generated checkouts and Fetch Practice against disposable local or
  loopback sources. Verify exact changes, cancellation and uncertain
  outcomes. Work History may inspect evidence but cannot replay actions.
  Keep ordinary Git writes and transfers disabled pending separate review
  and explicit approval.
- **Manual checks.** On each host, test the native picker, physical keyboard,
  IME, focus, accessibility and independent windows. With disposable data,
  verify Windows Manager Practice direct review and macOS lab confirmations
  in the owning window, including default cancellation. Automated replay
  cannot establish these results. Keep AppKit until both platforms and the
  [profile fallback](#legacy-profile-handoff-before-retirement) pass.

### Legacy profile handoff before retirement

Restoring a new Tauri session does not prove that an AppKit profile
can be transferred. Repeat the [copy-only rehearsal](desktop.md#try-a-copy-of-a-previous-workspace)
on the same Mac before removing AppKit.

1. Create a disposable profile in the actual AppKit build. Use two synthetic
   worktrees, reorder a saved space and its live tabs, pin a message draft
   to A and select a different history and full commit ID in B. Close the app.
2. Fingerprint the original profile, both worktrees, refs, index and files.
   Import only a private copy into a new Tauri profile. Revalidate checkout
   generations and scopes. Restart and compare the saved order, live order,
   reading position, exact selection, target and draft. Recheck file choices
   before a write. No old approval is transferable.
3. Interrupt import and simulate a failed save. Verify the source files and
   Git fingerprints, reopen the untouched source in AppKit and confirm that
   **Retry Save** only retries local persistence. It must not replay a Git
   action. Preserve the fallback until the recovery rehearsal passes.
4. Test native Windows profile creation, restart and recovery separately.
   Do not translate absolute paths across operating systems.

The optional macOS copy command supports a limited set of closed profiles.
Retirement still requires a successful handoff and fallback.

#### Repeat the limited copy rehearsal on macOS

Use a non-root account with a new private external
`SUPER_GIT_DOGFOOD_ROOT`. Build the AppKit test driver with
`desktop/build.sh --tests` and the [Tauri release](../desktop/tauri/README.md#build).
From the repository root run

```sh
python3 -IB desktop/tauri/tests/verify_legacy_handoff.py
```

The script creates its own disposable family and accepts no profile
arguments. It closes a hidden AppKit session, checks a private copy
against the packaged Tauri reader and runs an opt-in macOS test binary
against the native workspace store. A separate process reopens the
Organizer model. It checks two saved orders, an independent live tab
order, the pinned draft message and three selected history positions.
The mixed file choice stays in AppKit. No approval or tracking scope
transfers. Unsupported fields stop this rehearsal. A second copy verifies
AppKit fallback while the original remains closed.

An interruption before publication and a real temporary-file creation
failure exercise the last good bytes. Retry saves the same prepared state
with a Git sentinel on PATH. This covers native persistence only.

The same script also invokes the [macOS copy command](../desktop/tauri/README.md#copy-a-closed-appkit-profile-on-this-mac)
using a private pseudo-terminal. It answers the two one-time prompts
in the packaged application, checks refusal and cancellation, then
opens the published ID through the native Organizer model in a separate
test process. It compares verified grants, reading positions and layout
against the independently prepared proposal. The terminal driver does
not use the system keyboard. Manual input, visual recovery in the copied
webview, abrupt termination during replacement, other profile shapes
and Windows remain separate retirement checks.

## Tauri follow-up through 337c0ba

Frozen at `337c0ba960203a7da2a606c04b65adbcea62a2cf`. The tables above
remain the original comparison. This update distinguishes features
in the source from the scope of the M5 release checks. **Windows runtime verification
of this exact revision is pending.** A Windows guard or test in the source
does not establish a native result.

| Commit | Added in Tauri | Remaining difference or limit |
|---|---|---|
| `a059804` | Organizer profiles, reviewed main and linked checkout registration, favorites, aliases, refresh, individual Forget, ordered tabs and spaces, separate pin and reading position. macOS adds bounded discovery and Rescan. | One-time family selection. No continuing Track Family approval, bulk Forget or Windows parent scan. The tab add action opens Manager. |
| `71fb792` | Verified Details, Files at selection or viewed HEAD, committed previews and parent-specific file or folder history. Separate staged and working comparisons for the pinned macOS sample. | Files uses a dialog. The independent modeless viewer and working comparisons on ordinary checkouts remain open. |
| `90ace12` | Explicit Save Draft and discard with HEAD drift checks. Configurable columns, loaded-row selection, visible TSV, full IDs, subjects and eligible path copies. | Only the primary Organizer persists the layout. Unsaved text and file picks do not survive exit. The full-message copy action is unwired. |
| `ec3cffd` | Retains the Windows private profile fix from `34b3a97`. Accept OWNER RIGHTS only after verifying ownership and checking the access list. | Windows-only regression in `src/workspace/windows.rs` covers owner versus broad access. This grants no Git write authority. |
| `84f9e51` | Combined HEADs with checked boundaries, explicit Linked Work and verified destination navigation, independent text cues. Primary macOS Organizer adds path evidence and reviewed checkpoints. | Combined paging is explicit. Cue settings last one window and jumps cover loaded rows. Windows lacks path and checkpoint proofs. |
| `9c01cd9` | Search local refs, rank labels and remember up to 32 scopes per checkout. macOS Overview compares open tabs locally and filters recent or incoming rows. | Sequential reads. Working status and server freshness remain unknown. No saved Watch or Windows Overview reader. |
| `337c0ba` | Review Files for pinned Map 1k in macOS Manager Practice. Compare proposed index or staged commit patches, kept paths, replacements, exclusions and saved draft while viewing another tab. | Preview only. Picks expire on close. No execution token, general workspace status or Windows working-file access. |

**M5 verification.** From `desktop/tauri` with a fresh external test root,
use the renderer tests, nested Rust workspace and packaged webview checks.

```sh
(cd web && npm ci --ignore-scripts --no-audit --no-fund && npm test)
cargo fmt --all --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
./package-macos.sh
python3 -I -B tests/manager_fixture.py
python3 -I -B tests/verify_organizer.py
```

`manager_fixture.py` checks isolation and the picker protocol.
`verify_organizer.py` runs the hidden Manager Practice release twice,
checks six checkouts and two spaces against Git and persisted state,
exercises the feature probes above and checks profile refusal, repository
fingerprints and index identity. Retain the [original log and reader
checks](../desktop/tauri/README.md#verify) independently. For manual use,
launch `./ManagerPractice.command` or `./Organizer.command` on macOS,
and `ManagerPractice.cmd` or `Organizer.cmd` on Windows. Verify native
picking, clipboard, dragging, IME and accessibility separately.

**Still gated.** The AppKit profile handoff, ordinary working status,
actual Stage and Commit, multi-repository execution and receipt recovery,
Work History and all Fetch transports remain outside this revision.
Keep AppKit available.

## After the sample review

The family observer in `d66ef71` is an explicit, bounded macOS check.
The [macOS Organizer Changes](../desktop/tauri/README.md#inspect-a-pinned-checkout-on-macos)
reader now covers registered primary and linked checkouts. It preserves
the pin, draft and log selection across separate staged and working views.
Run `./Organizer.command --check-changes` and the packaged
`tests/verify_workspace_changes.py` suite. Test installation-specific
settings separately. The ordinary Workspace single-folder launcher remains
a standalone log. General Git writes, Windows working status and execution
receipts are independent gates. Keep the legacy profile handoff rehearsal
as a condition for retirement.

## Log navigation follow-up

In the shared web UI, moving down near the end of Combined HEADs
requests one verified pair at a time. The explicit continuation action
remains available. The search applies only to loaded rows. Copy Full Message
opens Details for a single selection and needs a second, trusted gesture.
No clipboard permission is added. The packaged Manager Practice check
uses the actual readers and a scripted negative copy event. Verify the
physical clipboard gesture separately on both supported hosts.

## Organizer usability follow-up

Favorites remain a family-level setting. Only a registered main worktree
shows the star control. A linked checkout has neither a star nor a separate
favorite shortcut. Keep the current layout as these flows evolve.

- Check whether the count and existing Expand and Collapse hints are
  discoverable in a large family before changing the disclosure control.
- Verify that **+** in Work opens the searchable list of registered checkouts
  with a direct route to Manager. Opening a tab must leave the pin and draft intact.
- Consider one folder picker with two distinct permissions. **Add Folder**
  reviews a checkout. Only an explicit **Find Repositories** starts a parent scan.
- If a sibling falls outside the approved root, flag only its family for
  review or exclusion. Continue checking unrelated candidates inside the root.
  Never widen access automatically or read the excluded sibling.
- Give Organizer a native launcher independent of the Python broker terminal.
  Handle cancellation and Ctrl+C cleanly, without a traceback or orphaned workers.

## Staged comparison in the primary macOS Organizer

The [read-only staged set](../desktop/tauri/README.md#review-a-set-of-staged-versions)
combines per-row staged diffs with a checked local draft. It uses no
Commit or Stage operation. AppKit retains the reviewed execution flow.
Check the packaged Organizer with a main checkout and a linked checkout,
a hidden selection under a path filter, cancellation, two staged files
and a draft pinned outside the viewed history.

## Committed line attribution

From Files or HEAD Files, preview a regular text blob, then request
Blame or an inclusive subset of its lines. This reuses the current viewer
ticket and never grants free-form revision or path access. Check the
[reader limits](../desktop/tauri/BLAME-INTEGRATION.md) separately from
working changes, executable Git actions and full range history.
