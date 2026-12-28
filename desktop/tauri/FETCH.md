# Review Fetch in Tauri

## Check an ordinary macOS workspace

Open **Organizer.command**, open the worktrees to compare, then choose
**Review Fetch…** in Work. This reads the actual checkout HEADs and
configured upstreams for **Open Tabs**. A log selection, a historical
tag, a saved space and the Work Target do not add recipients.

The standard app can check local readiness for a narrowly supported
HTTPS `origin`. It does not connect to the server, prompt for a login
or update a ref. A successful review says nothing about server access,
how current the local data is or whether a later fetch would succeed.
A configured local sender is outside the checkout grant. The reader
rejects it before probing that path. The read is scoped to the saved
checkout, its verified Git family and the installed tools and trust
bundle.

Rows group open checkouts by family and local instance. Only one
standard origin is supported. Check the displayed branches, HEAD IDs,
tracking refs and cached tips. A missing local tracking tip can mean
a new ref needs to be created. A missing upstream mapping is a separate
configuration issue. Unsupported Git settings, nonstandard refspecs,
unverified metadata and more than four open members in one family can
block that group. Narrow Open Tabs and review again. Filtering hides
whole groups and never changes their members.

## Practice a real transfer

The separate macOS build can update only disposable tracking refs.
It creates fresh examples on each run. It cannot import a personal
folder, transfer an approval to another run or use an existing login.
Build with the [locked prerequisites](README.md#build) and choose
a new, private, local `SUPER_GIT_DOGFOOD_ROOT` outside all projects.
Run from `desktop/tauri`.

```sh
./package-macos.sh --fetch-practice
./FetchPractice.command
```

1. Open **Review Fetch…**. Check that Atlas and Atlas Review appear
   together. Each workspace starts with four tabs in three families.
2. Select one group. Check its complete membership, including matching
   linked worktrees. Choose **Request System Confirmation…**.
3. The owning primary window presents the exact destination and
   reviewed refs. Cancel is the default. Only a fresh affirmative
   answer may start a transfer. Review again after any cancellation.
4. A verified outcome shows previous and current tracking tips and the
   number of newly reachable commits. Use **Reload** on a local
   tracking branch to inspect its log. No local branch or checkout
   moves. New arrivals may already be present on another branch.
5. Review the other example groups separately. The local Beacon
   example has no source branch. A failure there cannot roll back a
   completed Atlas update. There is no cross-family transaction.

For a local Smart HTTP exercise, start a fresh run with
`./FetchPractice.command --https`. This starts a temporary server
on IPv4 loopback and gives only the practice process its test trust
anchor. No system trust settings change. The setup requires system
Git, curl, Python and OpenSSL.

- Atlas uses a generated one-use login for the approved test repository.
  It travels through a private pipe only after the system decision.
  It is never a web field, CLI argument or stored credential. Start a
  fresh practice session for another authenticated attempt.
- Comet uses anonymous requests. A new explicit review can observe
  unchanged tips with no new pack.
- Beacon redirects to a second local endpoint. The client refuses the
  redirect. No login or request may be forwarded.

Stop Review cancels pending observation. A new decision expires after
five minutes and is consumed before prompting. Another review,
session change, checkout replacement, upstream move or configuration
change invalidates that decision. After dispatch let the operation
finish. An uncertain result blocks further transfers in that session.
Preserve the private evidence directory and inspect tracking refs before
taking any action. No automatic retry, rollback or cleanup of Git
objects is attempted.

## Verification

Build both applications. Keep synthetic repositories, homes and temporary
files in the dedicated external test directory. The hidden windows
review and cancel. A separate Rust test binary supplies decisions for
the disposable Git oracle, including authentication refusal and
redirects. Never use a real token.

```sh
./package-macos.sh
./package-macos.sh --fetch-practice
python3 -I -B tests/verify_fetch_review.py
python3 -I -B tests/verify_fetch_practice.py
python3 -I -B tests/verify_fetch_transactions.py
```

The two release bundles have separate identifiers and build directories.
Windows, public HTTPS transfers, credential entry, user repository
writes and migration of an existing Fetch journal remain outside this
slice. A physical system sheet decision and keyboard handling still need
their own checks. Preserve the existing AppKit client.
