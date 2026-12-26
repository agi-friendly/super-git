# ADR 0010: Reviewed HTTPS fetch with a one-time credential

## Status

Accepted for the macOS trial. Extends [local origin fetch](0009-reviewed-space-fetch.md).
The default overview still reads only local data. The public CLI is unchanged.

## Context

A remote configured in a checkout can select external commands, credential
helpers, proxies, broad refspecs or a different destination. A credential
for one repository must not be reused for its neighbor, even on the same
host. A successful observation for an old URL must not become evidence
about a new origin using the same branch names.

## Decision

Keep the existing group and approval rules. Validate a narrow HTTPS URL
grammar without decoding or rewriting it. Display the destination before
approval. Bind it, the trust anchors, configuration and exact tracking
scope to the review. Preview performs no DNS, HTTP or authentication.
A separate digest identifies the destination for previous observations
without retaining its URL. The offline overview labels earlier attempts
as origin unchecked. Review can distinguish a different origin.

Start anonymous. An explicit action can attach a username and read token to
one reviewed group. Carry the credential through anonymous input pipes.
Do not put it in the URL, command arguments, environment, disk configuration,
session, trace, result or journal. Discard the attachment when it is removed,
unchecked, cancelled, consumed, skipped or reviewed again. A 401 or 403 ends
that operation. Do not prompt automatically or try another credential.
The user must start a new review. This limits lifetime and exposure, without
promising physical erasure of every transient memory copy.

## Transport

Use the system curl executable with a fixed argument list, a cleared
environment, a private directory and an explicit CA bundle. Disable curlrc,
netrc, proxy use and redirects. Require HTTPS, TLS 1.2 or newer and normal
certificate and hostname verification. In ordinary mode resolve the approved
hostname after confirmation, reject non-public IPv4 answers, and pin one
address for both requests while keeping the host for TLS. Only port 443
is supported. The dedicated test mode instead binds the exact loopback
origin and a disposable CA beneath the demo directory. Test trust cannot
be applied to a public host.

Request a Smart HTTP v0 branch advertisement, match the exact approved
heads and revalidate the review before requesting their Git pack. Both
requests use the same repository URL and authentication choice. Never
forward credentials to a redirect. Accept only the expected HTTP status
and media type. Keep response text and subprocess diagnostics out of errors.

Send no local object IDs or negotiation history. Receive complete selected
histories. Use Git to validate and index a self-contained SHA-1 pack in
an empty private receiver. Verify the requested tips and reject unrelated
objects before using the existing import and compare-and-swap publication
path. The same local branch guards, partial outcomes, interruption policy
and no-replay rule still apply.

## Consequences

- This is a bounded subset of Smart HTTP. The trial does not negotiate
  incremental packs, protocol v2, shallow or partial clones, arbitrary
  URLs, custom CAs in normal mode, enterprise proxies or private addresses.
- The advertisement limit is 4 MiB and 65,536 refs. The pack response is
  limited to 64 MiB and one million objects. Network transfers and individual
  pack checks have separate time limits. DNS and total expanded object size
  are outside those limits. Only use trusted servers and bounded repositories.
- Authentication is explicit HTTP Basic over verified TLS. There is no SSH,
  saved login, OAuth, keychain integration, background refresh, pull or push.
- The [walkthrough](../desktop.md#try-https-fetch) exercises an isolated
  local server with temporary credentials. It does not establish compatibility
  with any specific hosted service or organizational authentication policy.
