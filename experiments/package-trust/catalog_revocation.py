"""Prepare an exact, unsigned catalog revocation candidate for trusted review.

A report is not a revocation decision. The caller must independently obtain
the authenticated current index/policy and the publisher's cumulative floor,
and provide a separate, trusted maintainer decision. No keys or publishing I/O.
"""
from dataclasses import dataclass

from catalog_reference import (
    MAX_INDEX, MAX_JSON, build_index, canonical, decode, digest, exact, integer,
    parse_index, require, sha,
)
from trust_reference import POLICY_LIMIT, _revocations

MAX_ACTIONS = 64
MAX_REVISION = (1 << 53) - 1
MAX_PLAN = MAX_INDEX + POLICY_LIMIT + MAX_JSON
REASONS = {"security", "privacy", "license", "publisher-compromise", "integrity"}


@dataclass(frozen=True)
class RevocationPlan:
    manifest: bytes
    index: bytes
    policy: bytes

    def serialize(self):
        return canonical({
            "manifest": decode(self.manifest),
            "index": parse_index(self.index),
            "policy": decode(self.policy, POLICY_LIMIT),
        })


def _policy(raw):
    # The established trust parser owns the exact policy format and count bound.
    # decode also rejects oversized and deeply malformed input before parsing.
    decode(raw, POLICY_LIMIT)
    return _revocations(raw)


def _base(index_bytes, policy_bytes, floor_bytes):
    index = parse_index(index_bytes)
    existing = _policy(policy_bytes)
    floor = _policy(floor_bytes)
    require(floor <= existing, "Current policy dropped a known publisher revocation")
    require(index["revision"] < MAX_REVISION, "Catalog revision exhausted")
    base = {
        "revision": index["revision"],
        "indexSha256": sha(index_bytes),
        "policySha256": sha(policy_bytes),
        "knownPolicySha256": sha(floor_bytes),
    }
    return index, existing, base


def _actions(raw, base, existing):
    decision = decode(raw)
    exact(decision, {"schemaVersion", "kind", "base", "actions"})
    require(integer(decision["schemaVersion"], 1, 1)
            and decision["kind"] == "synthetic-revocation-decision"
            and canonical(decision["base"]) == canonical(base)
            and canonical(decision) == raw,
            "Revocation decision is not bound to the current publisher state")
    actions = decision["actions"]
    require(type(actions) is list and 0 < len(actions) <= MAX_ACTIONS,
            "Invalid revocation action count")
    added = set()
    for action in actions:
        exact(action, {"packageSha256", "reason", "evidenceSha256"})
        checksum = action["packageSha256"]
        require(digest(checksum) and checksum != "0" * 64
                and digest(action["evidenceSha256"]) and action["evidenceSha256"] != "0" * 64
                and type(action["reason"]) is str and action["reason"] in REASONS,
                "Invalid reviewed digest, reason or evidence reference")
        require(checksum not in added and checksum not in existing,
                "Duplicate or previously revoked digest")
        added.add(checksum)
    require(len(existing | added) <= 2048, "Revocation policy capacity exhausted")
    return added


def _filter_entries(index, revoked):
    kept, removed = [], []
    for entry in index["entries"]:
        checksum = entry["preview"]["artifact"]["sha256"]
        if checksum in revoked:
            removed.append({
                "packageTarget": entry["packageTarget"],
                "packageSha256": checksum,
                "entrySha256": sha(canonical(entry)),
            })
        else:
            kept.append(entry)
    return kept, removed


def prepare_revocation_plan(*, index_bytes, policy_bytes, known_policy_bytes, decision_bytes):
    """Compute the next exact index and monotonic policy, not a signing decision."""
    index, existing, base = _base(index_bytes, policy_bytes, known_policy_bytes)
    added = _actions(decision_bytes, base, existing)
    revoked = existing | added
    kept, removed = _filter_entries(index, revoked)
    revision = index["revision"] + 1
    next_index = build_index(revision, kept)
    next_policy = canonical({"schema_version": 1, "revoked_sha256": sorted(revoked)})
    require(_policy(next_policy) == revoked, "Generated policy differs from reviewed revocations")
    manifest = canonical({
        "schemaVersion": 1,
        "kind": "unsigned-test-revocation-plan",
        "base": base,
        "nextRevision": revision,
        "decisionSha256": sha(decision_bytes),
        "indexSha256": sha(next_index),
        "policySha256": sha(next_policy),
        "addedSha256": sorted(added),
        "removedEntries": removed,
        "signatureVerified": False,
        "activationAuthorized": False,
    })
    result = RevocationPlan(manifest, next_index, next_policy)
    require(len(result.serialize()) <= MAX_PLAN, "Revocation plan exceeds byte limit")
    return result


def verify_reviewed_revocation_plan(*, plan_bytes, approval_bytes, index_bytes,
                                    policy_bytes, known_policy_bytes, decision_bytes):
    """Recompute against the current trusted base, then verify exact review pins.

    The approval is a trusted test reviewer input, not a signature or a
    substitute for separation of duties. Even a valid result is unsigned.
    """
    require(type(plan_bytes) is bytes and 0 < len(plan_bytes) <= MAX_PLAN,
            "Invalid candidate plan size")
    expected = prepare_revocation_plan(
        index_bytes=index_bytes, policy_bytes=policy_bytes,
        known_policy_bytes=known_policy_bytes, decision_bytes=decision_bytes,
    )
    require(plan_bytes == expected.serialize(), "Candidate differs from recomputed plan")
    approval = decode(approval_bytes)
    exact(approval, {"schemaVersion", "kind", "decisionSha256", "planSha256", "decision"})
    require(integer(approval["schemaVersion"], 1, 1)
            and approval["kind"] == "synthetic-revocation-approval"
            and approval["decision"] == "accept-test-only"
            and approval["decisionSha256"] == sha(decision_bytes)
            and approval["planSha256"] == sha(plan_bytes)
            and approval_bytes == canonical(approval),
            "Separate reviewer did not approve this exact revocation candidate")
    return expected
