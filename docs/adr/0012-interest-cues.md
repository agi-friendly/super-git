# ADR 0012: Independent interest cues in local history

## Status

Accepted for the macOS trial. Extends the log and [Space Overview](0008-space-overview.md).
It does not change the public CLI, the saved watch predicate or any fetch approval.

## Context

A developer can want to see a familiar author's routine commit, a title
without an issue number, a particular phrase and a change to a shared file.
These are independent observations. Requiring every condition hides relevant
rows. A shared issue key can also describe different work.

## Decision

Keep the displayed log unchanged. Add opt-in author, title, missing issue
key and changed-path cues. Display all matching kinds on each row. Explain
the selected row and let Previous and Next move among a chosen kind without
restricting the list. Keep Save Watch as the explicit intersection of active
filters. A cue carries no priority, risk score, endorsement or relationship.
It never writes a mark, combines commits, triggers a fetch or changes the pin.

Save preferences in the private desktop session. Match author and title
fragments independently of case. Use the existing issue-key expression for
the missing-key option. Scope literal path lists to the local repository
family and instance. Linked checkouts share the rules. Same-name clones
and replacement checkouts have separate identities.

## Evidence

The private reader accepts only full commit IDs in one current HEAD page
or one upstream-only range. Verify the checkout, membership and tips before
and after a batch. Run one NUL-framed Git tree comparison per batch. A root
compares to an empty tree and a merge to its first parent. A move exposes
both paths. Check literal path components byte for byte with no filesystem
walk, external diff, text conversion or checkout. Do not send user path
patterns to Git as executable pathspecs.

Treat incomplete output, missing data, unsupported encodings, shallow
boundaries and parent overrides as unverified. Retain independent author
and title evidence. The regular detail reader revalidates a selected object
on demand. Use the first reported path only as a starting point in the
complete file list and patch.

## Consequences

- The feature is off by default. Author and title checks need no additional
  Git process. Path evidence loads in the background with at most two
  simultaneous page requests per list. Results are kept in memory only.
- Cached rows retain their source page and checkout through search and
  combined-log sorting. A settings edit or reload discards the cached
  answers. A stale asynchronous response cannot replace a newer display.
- Each source page has at most 100 HEAD commits or 50 upstream-only commits.
  A batch has a 16 MiB raw output limit and each commit has a 1 MiB limit.
  The tree comparison has a 15-second deadline. Page revalidation can take
  additional time. Extremely large changes can remain unverified.
- At most four matching paths and a total count are returned per commit.
  The existing patch size and encoding limits still apply. No persistent
  repository index, background service or network call is introduced.
  See the [walkthrough](../desktop.md#spot-interesting-changes).
