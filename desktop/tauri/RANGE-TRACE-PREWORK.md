# Selected-line change trace (internal only)

This distinct operation is experimentally verified Git line-log, not Blame
attribution and not semantic line ancestry. No IPC, renderer or native route
is activated. The previous Blame integration instructions are unchanged.

Core API:
`git::log::files::blame::range_trace::inspect(TraceRequest { query, member_id, token, range })`.
The query, member ID and raw token come only from native Files state; range
contains inclusive 1-based integer bounds for the selected committed blob.
Never turn a returned commit SHA into a navigation grant.

The trace accepts only a complete linear ancestry of at most 200 commits,
with exact full parent IDs. A merge anywhere in that ancestry is unsupported
rather than silently choosing a parent. This intentionally rejects many real
repositories and is an internal foundation, not IntelliJ parity.

It verifies the exact raw path in each ancestor tree until root, absence,
or a nonregular type; then uses Git `log -L` with `--no-renames`, no patch,
no external diff, no textconv, private bare config and a single full selected
revision. A generated excluded boundary SHA prevents including earlier
nonregular/absent paths. Returned SHA/parent pairs must appear in order in
the already verified linear chain. They are Git's change commits for the
selected line range, not semantic identities for every prior line.

Boundary enum:

- `root_commit`: trace includes the applicable root.
- `path_introduction`: exact path was absent in the preceding commit;
  creation vs rename or copy is not inferred.
- `type_change`: preceding path was not a regular stored file.
- `git_stopped_earlier`: Git stopped tracing before the verified chain/path
  boundary; no invented coordinates or reason.

Repeated lines, delete/replace, and diff algorithm choices can be ambiguous.
The output carries this limitation explicitly. Actual Git fixture evidence
shows default `-L` omits pure rename and merge commits, so neither is silently
presented as fully mapped history.

Resource preflight: whole local object-store declared sizes using bounded
Git cat-file; 16 MiB max historical blob, 4 MiB metadata object, 512 MiB
aggregate declared object bytes, 4 MiB command output. One shared 15s
deadline for declared-size preflight, ancestor walk, exact ancestor tree
checks and line-log. Existing Files/log verification and object namespace
walk add their own deadlines; native worker must enclose the full operation.
This refuses known oversized historical blobs before the line-log. It is
not a hard process address-space limit or a filesystem sandbox. Existing
path-based object namespace checks can detect ordinary drift, not defeat an
adversarial concurrent owner replacing and restoring names. A future
ordinary-repository public gate needs stronger object-store isolation and
native process resource enforcement.

M5 tests cover an actual Unicode/colon path rename, repeated lines, exact
old revision with changed working copy, independent Git line-log comparison,
merge refusal, type change boundary, invalid member/range/change row,
ancestor limit and oversized historical blob refusal. Windows native
execution remains unverified.
