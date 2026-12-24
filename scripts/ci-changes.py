#!/usr/bin/env python3
"""Did a change touch code? ci.yml skips the jobs that compile when it did not,
and packaging.yml skips packaging.

Usage: scripts/ci-changes.py BASE

Looks at BASE...HEAD and writes code=true or code=false to $GITHUB_OUTPUT (or
stdout). A git error exits non-zero and writes nothing.

A path is code unless it is listed here. When in doubt, leave it out.
"""
import os
import subprocess
import sys

PICTURES = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg"}
# Directory -> the suffixes in it that nothing compiles or runs as CI.
NOT_CODE = {
    "docs/": PICTURES | {".md", ".txt"},
    "release-notes/": {".md"},
    "site/": PICTURES
    | {".md", ".txt", ".html", ".css", ".js", ".json", ".xml", ".woff2", ".mp4", ".webm"},
    "parity-fragments/": {".md"},
    "audit-fragments/": {".md"},
    ".claude/skills/": {".md"},
}
# Compiled or tested, although it looks like documentation.
CODE_ANYWAY = (
    "docs/screenshots/fixtures/",  # include_bytes! and tests read these
    "README.md",  # a gpui-base test includes it
    "THIRD_PARTY.md",  # the packages ship these two
    "THIRD_PARTY_LICENSES.md",
)


def is_code(path):
    if any(path == p or (p.endswith("/") and path.startswith(p)) for p in CODE_ANYWAY):
        return True
    suffix = os.path.splitext(path)[1].lower()
    if "/" not in path:
        return suffix != ".md"
    return not any(path.startswith(d) and suffix in s for d, s in NOT_CODE.items())


def code_changed(paths):
    # An empty list says nothing about the change, so it counts as code.
    return not paths or any(is_code(p) for p in paths)


def changed_paths(base, cwd=None):
    # --no-renames: a rename lists the old path too, so moving code into docs/
    # is still a code change.
    out = subprocess.run(
        ["git", "diff", "--no-renames", "--name-only", "-z", f"{base}...HEAD", "--"],
        cwd=cwd,
        check=True,
        stdout=subprocess.PIPE,
    ).stdout
    return [os.fsdecode(p) for p in out.split(b"\0") if p]


def main(argv):
    if len(argv) != 2 or not argv[1]:
        print("usage: ci-changes.py BASE", file=sys.stderr)
        return 2
    paths = changed_paths(argv[1])
    line = f"code={'true' if code_changed(paths) else 'false'}"
    print(f"{len(paths)} changed paths, {line}")
    for path in [p for p in paths if is_code(p)][:20]:
        print(f"  code: {path}")
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
            out.write(line + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
