#!/usr/bin/env python3
"""Bring main's changes to every other branch on GitHub.

    python3 scripts/sync_branches.py --dry-run    # show what would happen
    python3 scripts/sync_branches.py              # do it

Each branch is fast-forwarded to main if it has no commits of its own, and gets
a merge commit if it has. A branch that conflicts with main is left alone and
listed at the end. Nothing is force-pushed, and your local branches and working
files are not touched. Needs Python 3.8+ and git 2.38+.
"""

import argparse
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def git(*args, ok=(0,)):
    result = subprocess.run(["git", *args], cwd=ROOT, text=True, capture_output=True)
    if result.returncode not in ok:
        sys.exit(f"git {args[0]} failed:\n{result.stderr.strip()}")
    return result.returncode, result.stdout.strip()


def main():
    parser = argparse.ArgumentParser(description="Bring main's changes to every other branch.")
    parser.add_argument("--dry-run", action="store_true", help="show the plan, push nothing")
    parser.add_argument("--remote", default="origin")
    parser.add_argument("--source", default="main", help="branch to copy from (default: main)")
    args = parser.parse_args()

    refs = f"refs/remotes/{args.remote}/"
    # Name the refspec, because a single-branch clone fetches only that branch.
    git("fetch", "--prune", args.remote, f"+refs/heads/*:{refs}*")
    source = git("rev-parse", "--verify", refs + args.source)[1]
    listing = git("for-each-ref", "--format=%(objectname) %(symref) %(refname)", refs)[1]

    failed = []
    for line in listing.splitlines():
        old, symref, ref = line.split(" ", 2)
        branch = ref[len(refs):]
        if symref or branch == args.source:
            continue

        if git("merge-base", "--is-ancestor", source, old, ok=(0, 1))[0] == 0:
            print(f"up to date    {branch}")
            continue
        if git("merge-base", "--is-ancestor", old, source, ok=(0, 1))[0] == 0:
            new, action = source, "fast-forward"
        else:
            code, tree = git("merge-tree", "--write-tree", old, source, ok=(0, 1))
            if code == 1:
                print(f"CONFLICT      {branch}")
                failed.append(branch)
                continue
            new, action = None, "merge"

        if not args.dry_run:
            if new is None:
                new = git("commit-tree", tree, "-p", old, "-p", source,
                          "-m", f"Merge branch '{args.source}' into {branch}")[1]
            push = subprocess.run(
                ["git", "push", "--quiet", args.remote, f"{new}:refs/heads/{branch}"],
                cwd=ROOT, text=True, capture_output=True)
            if push.returncode:
                print(f"PUSH FAILED   {branch}\n{push.stderr.strip()}")
                failed.append(branch)
                continue
        print(f"{action:<13} {branch}")

    if args.dry_run:
        print("\nDry run: nothing was pushed.")
    if failed:
        sys.exit(f"\nNot updated, merge {args.source} by hand: " + ", ".join(failed))


if __name__ == "__main__":
    main()
