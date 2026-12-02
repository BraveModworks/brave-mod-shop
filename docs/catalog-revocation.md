# Catalog reporting and permanent digest revocation

This is the maintainer workflow for the current offline test catalog. It does
not authorize public distribution, a production signing service, or runtime
activation. There is no Mod Shop account, report API, activity tracking, browser
upload, or automatic revocation based on a user report.

## Intake and triage

- Public [catalog listing reports](../.github/ISSUE_TEMPLATE/catalog-listing.yml)
  are for ordinary incorrect descriptions, broken documentation and other
  non-sensitive listing defects. A mod ID, version and optional package SHA-256
  are sufficient to locate the release. Report with a disposable profile;
  never attach browser data, credentials, full diagnostics or personal files.
- Suspected malware, exploit details, private information exposure, compromised
  publishers, or sensitive licensing/abuse allegations belong in the private
  maintainer channel described in [SECURITY.md](../SECURITY.md), not a public
  issue. If private reporting is unavailable, do not submit sensitive evidence
  publicly. Confirm an actual private maintainer channel before opening the
  marketplace.
- A maintainer independently reproduces or verifies the claim and resolves
  affected exact package digests against authenticated current or historical
  releases. A reporter's digest, name, accusation, screenshot or URL is not a
  trusted decision. Avoid opening or executing submitted artifacts on the
  reviewer workstation. Use synthetic reproduction and isolated analysis.
- Keep confidential evidence in access-controlled case storage, outside source
  repositories, signed metadata, telemetry and public issue comments. Minimize
  the evidence, limit it to authorized reviewers, and retain only as necessary
  for investigation, appeal and applicable obligations. Store no report
  identities or browser state in the catalog. Define and review an operational
  retention/access policy and an appeal contact before beta.
- Correct metadata-only defects through ordinary reviewed publication. Use
  permanent digest revocation for confirmed security, privacy, licensing,
  integrity or publisher-compromise decisions. A temporary listing withdrawal
  is not equivalent to revoking an installed package. Do not silently undo a
  permanent revocation; a corrected release needs distinct verified bytes
  and a new reviewed version. For publisher compromise, remove or rotate the
  affected delegation and enumerate all affected historical digests.

## Prepare and independently review an exact candidate

The trusted publishing operator obtains the **current authenticated raw** index
and revocation policy (not a filtered UI listing or reserialized copy) from
the top-level targets role. The current catalog revision must match that role.
Also obtain a separately protected cumulative publisher revocation floor,
covering all previously published permanent revocations. Verify that the
current policy contains that floor. Do not infer the floor from the candidate,
the author, a client cache, or an older, potentially rolled-back snapshot.

`experiments/package-trust/catalog_revocation.py` and its local CLI generate
only unsigned test candidates. Inputs must come from the trusted review
workflow, not directly from a report form. The canonical JSON decision is:

```json
{
  "schemaVersion": 1,
  "kind": "synthetic-revocation-decision",
  "base": {
    "revision": 5,
    "indexSha256": "<SHA-256 of current raw index>",
    "policySha256": "<SHA-256 of current raw policy>",
    "knownPolicySha256": "<SHA-256 of protected cumulative floor>"
  },
  "actions": [
    {
      "packageSha256": "<independently verified affected package SHA-256>",
      "reason": "security",
      "evidenceSha256": "<digest of private reviewed case evidence>"
    }
  ]
}
```

Use the existing `catalog_reference.canonical` serializer to write the actual
decision bytes (UTF-8, sorted keys, no whitespace or trailing newline). The
reason is one of `security`, `privacy`, `license`, `publisher-compromise` or
`integrity`. Include 1–64 unique exact new digests; no wildcards, path-based
revocation, version ranges, free-form allegations or report data. Historical
digests can be revoked even when not in the current index; their independent
verification is a prerequisite of the maintainer decision. The compiler
refuses stale input hashes, a missing prior floor, duplicate/previously revoked
actions, oversized policy, and unsupported catalog entries. It preserves all
other entries exactly and increments the revision once. It never automatically
removes an old digest from the 2,048-entry policy or truncates the denylist.

With the existing hash-locked test dependencies available on `PYTHONPATH`,
invoke from the repository root, using explicit absolute paths for all inputs
and a new output file in a private scratch directory:

```sh
python -B -S experiments/package-trust/revocation_cli.py plan \
  --index /review/current-index.json --policy /review/current-policy.json \
  --known-policy /review/publisher-floor.json --decision /review/decision.json \
  --output /review/candidate.json
```

The candidate contains a manifest and the exact next index and policy,
including base/decision/output digests and removed entry identities. Keep the
candidate private: it is not signed and not an authorization to publish. The
separate reviewer checks the underlying affected digests, the actual diff and
the complete resulting policy. The independent trusted approval record must
pin the exact canonical candidate and decision bytes:

```json
{
  "schemaVersion": 1,
  "kind": "synthetic-revocation-approval",
  "decisionSha256": "<SHA-256 of decision.json>",
  "planSha256": "<SHA-256 of candidate.json>",
  "decision": "accept-test-only"
}
```

Serialize with the same canonical helper. Then recompute and extract each
exact candidate target using the current inputs again:

```sh
python -B -S experiments/package-trust/revocation_cli.py extract \
  --index /review/current-index.json --policy /review/current-policy.json \
  --known-policy /review/publisher-floor.json --decision /review/decision.json \
  --plan /review/candidate.json --approval /review/approval.json \
  --target policy --output /review/next-policy.json
```

Use `--target index` and a different new path for the index. Files are created
exclusively; existing paths are never overwritten. A failed or interrupted
write is not a verified candidate; discard only its task-owned incomplete
output. The helper has no keys, network, upload, report database or signing
authority. The separate approval is a test-only assertion supplied by the
trusted caller, not cryptographic proof of an independent human decision.

## Trusted publication and client recovery

A future authorized publisher must hold an exclusive protected release
transaction and recheck current authenticated raw base bytes and cumulative
floor immediately before publication. Publish the exact reviewed index and
policy under top-level TUF targets at the next revision, update snapshot and
timestamp atomically, and advance the durable floor only in that transaction.
Remove every revoked digest from reachable package targets (including
historical versions), remove the presentation sidecar for each removed entry,
and rebuild retained sidecar envelopes for the new revision only from already
reviewed derivative bytes and their required approval. Never publish the
private decisions, approvals, case records or candidate manifest. Do not
collect browser profiles or contact details to deliver remediation.

The existing TUF client verifies signed policy first and remembers revoked
digests, even when a later signed catalog or policy accidentally reintroduces
them. Signed revocation is not instantaneous while offline; the native
manager must enforce expiry, disable/quarantine affected installations, restore
stock Brave, and clear previously displayed withdrawn media. A signed policy
does not imply that the native recovery path has been qualified.

The test suite uses disposable keys and an actual SDK package to prove that
the exact generated policy removes the listing and denies both catalog
selection and direct staging even if a delegated target remains. The
reference does not perform actual publication, independent human review,
protected publisher state, native recovery, legal determination or public
incident notification. These remain separate pre-beta gates.
