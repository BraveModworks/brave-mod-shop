# GitHub release provenance reference

Status: a read-only reviewer preflight for public GitHub-hosted declarative
developer bundles. No production importer, publisher badge, author verification,
signing, download or installation is enabled.

The [author listing contract](mod-listing.md) distinguishes public author
credits from repository/publisher identity. An author-provided GitHub name is
not proof of control. A trusted reviewer must record the canonical repository
name, numeric repository and owner-account IDs, exact reviewed commit,
release ID, asset ID, stable manifest version, tag, package filename, byte
length and SHA-256 in a separate review-owned record. Never populate approval
fields or publisher pins solely from the submitted listing.

## Verification

The reference implementation uses the Python standard library and
GitHub's versioned REST API. It requires an active public repository with
exactly the reviewed canonical name and numeric IDs. A rename, transfer,
deletion/recreation, nonpublic or archived status, missing metadata or
inconsistent provider response refuses the review rather than silently
updating identity. Review an intentional transfer as a new explicit decision.

Only a published, non-prerelease, **immutable** GitHub release is accepted.
The tag must be the exact stable manifest version or that version prefixed
with v. Resolve the actual Git reference, not target_commitish (which may
be a branch). Peel at most four annotated tags, reject cycles and non-commit
objects, and require the reviewed full commit SHA. Require the exact asset to
occur uniquely in the release inventory and independently match the asset
metadata endpoint: ID, filename, uploaded state, length and SHA-256 digest.
A missing digest or immutable flag fails closed.

The provider documentation defines
[immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases),
[Git references](https://docs.github.com/en/rest/git/refs),
[annotated tags](https://docs.github.com/en/rest/git/tags),
[releases](https://docs.github.com/en/rest/releases/releases) and
[release assets](https://docs.github.com/en/rest/releases/assets).

The resolver rechecks the reference, release and repository after collecting
the evidence; multiple requests are not an atomic authorization snapshot.
Even immutable releases can be withdrawn. Recheck identity, trust, review and
revocations at each later authorization boundary. Release title/notes are
mutable and must never become trusted release notes without review.

## Reviewer usage

From the repository root, run the following using reviewer-owned pins
(the values below are synthetic and will not resolve to a real mod):

~~~sh
python -B experiments/package-trust/github_provenance.py \
  --repository sample-owner/compact-tabs \
  --repository-id 100 --publisher-id 200 \
  --commit aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa \
  --version 1.2.3 --tag v1.2.3 \
  --release-id 300 --asset-id 400 --asset-name compact.bmsdev \
  --package-bytes 128 \
  --package-sha256 cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc
~~~

Success emits a versioned evidence object with the pinned identity, canonical
source/release URLs, package length/digest and explicit false values for
artifact-byte verification, source review, signature verification and
activation authorization. Nonzero exit refuses provenance. This checks
provider metadata, not a cryptographic release attestation, the bytes of
a package, the source snapshot, individual author attribution, or legal rights.
The current synthetic catalog reference must continue to treat all review
decisions as test-only. Do not convert this evidence to a signed production
catalog or a verified badge automatically.

## Transport and tests

HTTPS uses normal system certificate and hostname validation against the
fixed api.github.com host. No authentication, cookies, external URLs,
redirects, proxy configuration, binary asset downloads or author-controlled
scripts. Only bounded JSON responses, bounded request count, per-connection
timeouts and fixed endpoint paths; duplicate keys, malformed/oversized
responses, unavailable resources, redirects and rate limits refuse the
operation. No automatic retry, monitoring, telemetry or personal browser data.
Anonymous public API rate limits apply; use a deliberately reviewed future
credential strategy if higher volume is needed.

The existing Windows/Linux offline package-trust CI discovers the synthetic
provider tests without any network calls or new dependencies:

~~~sh
python -B -m unittest discover -s experiments/package-trust -p test_github_provenance.py -v
~~~

Remaining integration: obtain the actual immutable source snapshot and
artifact bytes in an isolated review environment, compare all digests,
rebuild with the authoritative SDK, validate author attribution and license,
verify provider release attestations if required, and bind review, evidence,
catalog, TUF state and manager staging in a protected transaction. Until
these are implemented, the tool is only a manual read-only preflight.
