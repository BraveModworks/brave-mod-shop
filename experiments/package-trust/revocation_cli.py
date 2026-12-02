"""Offline maintainer helper. Never fetch, sign, install, or publish anything."""
import argparse
import sys
from pathlib import Path

from catalog_reference import MAX_INDEX, MAX_JSON, read, regular
from catalog_revocation import MAX_PLAN, prepare_revocation_plan, verify_reviewed_revocation_plan
from trust_reference import POLICY_LIMIT


def _parser():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    for name in ("plan", "extract"):
        command = sub.add_parser(name)
        for key in ("index", "policy", "known-policy", "decision", "output"):
            command.add_argument("--" + key, required=True, type=Path)
        if name == "extract":
            command.add_argument("--plan", required=True, type=Path)
            command.add_argument("--approval", required=True, type=Path)
            command.add_argument("--target", required=True, choices=("index", "policy"))
    return parser


def _inputs(args):
    return {
        "index_bytes": read(args.index, MAX_INDEX),
        "policy_bytes": read(args.policy, POLICY_LIMIT),
        "known_policy_bytes": read(args.known_policy, POLICY_LIMIT),
        "decision_bytes": read(args.decision, MAX_JSON),
    }


def _write_new(path, data):
    # Explicit absolute, ordinary parent path; exclusive creation cannot replace
    # an earlier plan, signed target, symlink, or unrelated maintainer file.
    regular(path.parent, True)
    with path.open("xb") as stream:
        stream.write(data)


def main(argv=None):
    args = _parser().parse_args(argv)
    try:
        inputs = _inputs(args)
        if args.command == "plan":
            data = prepare_revocation_plan(**inputs).serialize()
        else:
            plan = verify_reviewed_revocation_plan(
                plan_bytes=read(args.plan, MAX_PLAN), approval_bytes=read(args.approval, MAX_JSON),
                **inputs,
            )
            data = getattr(plan, args.target)
        _write_new(args.output, data)
    except (OSError, ValueError):
        # Do not echo report evidence, source paths, or untrusted JSON fields.
        print("Revocation candidate refused; verify trusted inputs and new output path.",
              file=sys.stderr)
        return 1
    print("Unsigned test candidate written; no signing or publishing authority.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
