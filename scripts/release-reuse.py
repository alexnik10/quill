#!/usr/bin/env python3
"""Decide whether a release may reuse the packages of an "ahead" run.

release.yml's `ahead` run builds a release's packages before the release
notes are committed. The release run takes them only when every condition in
`refusals` holds. An API error, a missing answer or any other doubt means a
full build (docs/decisions/codex-release-pipeline.md).

Reads from the environment:
    GITHUB_REPOSITORY, GH_TOKEN
    REUSE_VERSION      this release's version
    REUSE_CREDENTIALS  embedded | none: the login values this run would embed
    REUSE_RELEASE      true for a real release, false for a dry run
    REUSE_BRANCH       the branch of this run (dry runs only)

Writes `run_id=<id>` to GITHUB_OUTPUT when a run qualifies and nothing
otherwise, and the reasons to GITHUB_STEP_SUMMARY. Run it in a full-history
checkout of the commit being released. Always exits 0.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import urllib.parse

WORKFLOW = ".github/workflows/release.yml"
NOTES = "release-notes/"
# What the release run takes from the ahead run.
REQUIRED = (
    "quill-linux-x86_64-bundle",
    "quill-linux-aarch64-bundle",
    "quill-windows-x86_64",
    "quill-lgpl-sources",
    "quill-macos-exe",
    "quill-macos-native",
    "quill-calls-macos-arm64",
    "quill-flatpak-x86_64",
    "quill-flatpak-aarch64",
)


def marker(version: str, credentials: str) -> str:
    """The artifact only a finished `ahead` run uploads (job ahead-record)."""
    return f"quill-ahead-{version}-{credentials}"


def refusals(run, artifacts, *, repo, branch, version, credentials, release, is_ancestor, changed) -> list[str]:
    """Why this run's packages cannot be reused. Empty means they can.

    `is_ancestor` and `changed` compare the run's commit with the one being
    released.
    """
    why = []
    if release:
        branch = "main"
        if credentials != "embedded":
            why.append("this release has no login values to embed, so nothing built earlier can be trusted to match")
    if run.get("path") != WORKFLOW:
        why.append(f"its workflow is {run.get('path')!r}, not {WORKFLOW}")
    if run.get("event") != "workflow_dispatch":
        why.append(f"its event is {run.get('event')!r}, not workflow_dispatch")
    for key in ("repository", "head_repository"):
        name = (run.get(key) or {}).get("full_name")
        if name != repo:
            why.append(f"its {key} is {name!r}, not {repo} (a fork or an unknown repository)")
    if run.get("head_branch") != branch:
        why.append(f"it ran on branch {run.get('head_branch')!r}, not {branch!r}")
    if run.get("status") != "completed" or run.get("conclusion") != "success":
        why.append(f"it is {run.get('status')!r} with conclusion {run.get('conclusion')!r}, not a success")

    by_name: dict[str, list] = {}
    for artifact in artifacts:
        by_name.setdefault(artifact.get("name"), []).append(artifact)
    wanted = marker(version, credentials)
    records = sorted(n for n in by_name if str(n).startswith("quill-ahead-"))
    if not records:
        why.append("it was not an ahead run")
    elif records != [wanted]:
        why.append(f"it recorded {', '.join(map(repr, records))}, not {wanted!r} (another version or login setting)")
    for name in (*records, *REQUIRED):
        if name not in by_name:
            why.append(f"artifact {name} is missing")
        elif any(a.get("expired") is not False for a in by_name[name]):
            why.append(f"artifact {name} has expired")

    sha = run.get("head_sha")
    if not isinstance(sha, str) or not re.fullmatch(r"[0-9a-f]{40}", sha):
        why.append("its commit is unknown")
    elif not is_ancestor(sha):
        why.append(f"its commit {sha[:10]} is not an ancestor of this one")
    else:
        other = [p for p in changed(sha) if not p.startswith(NOTES)]
        if other:
            listed = ", ".join(map(repr, other[:10])) + (f" and {len(other) - 10} more" if len(other) > 10 else "")
            why.append(f"files outside {NOTES} differ from its commit: {listed}")
    return why


def gh_api(path: str):
    out = subprocess.run(["gh", "api", path], capture_output=True, text=True, check=True, timeout=60)
    return json.loads(out.stdout)


def git_is_ancestor(sha: str) -> bool:
    code = subprocess.run(["git", "merge-base", "--is-ancestor", sha, "HEAD"], capture_output=True).returncode
    if code not in (0, 1):
        raise RuntimeError(f"git merge-base exited {code}")
    return code == 0


def git_changed(sha: str) -> list[str]:
    # --no-renames: a file moved into release-notes/ must still show where it left.
    out = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", "-z", sha, "HEAD"], capture_output=True, check=True
    ).stdout
    return [p.decode("utf-8", "replace") for p in out.split(b"\0") if p]


def decide(*, api, repo, branch, version, credentials, release, is_ancestor=git_is_ancestor, changed=git_changed):
    """(run id to reuse or None, the lines that explain it)."""
    wanted = marker(version, credentials)
    found = api(f"repos/{repo}/actions/artifacts?name={urllib.parse.quote(wanted, safe='')}&per_page=100")
    ids = []
    for artifact in sorted(found["artifacts"], key=lambda a: a["created_at"], reverse=True):
        run_id = int(artifact["workflow_run"]["id"])
        if run_id not in ids:
            ids.append(run_id)
    if not ids:
        return None, [f"no ahead run has recorded {wanted!r} (this version, these login values)"]
    lines = []
    for run_id in ids:
        run = api(f"repos/{repo}/actions/runs/{run_id}")
        listing = api(f"repos/{repo}/actions/runs/{run_id}/artifacts?per_page=100")
        if listing["total_count"] != len(listing["artifacts"]):
            lines.append(f"run {run_id}: its artifact list is incomplete")
            continue
        why = refusals(
            run, listing["artifacts"], repo=repo, branch=branch, version=version,
            credentials=credentials, release=release, is_ancestor=is_ancestor, changed=changed,
        )
        if not why:
            return run_id, [f"run {run_id} meets every condition (commit {run['head_sha'][:10]})"]
        lines += [f"run {run_id}: {reason}" for reason in why]
    return None, lines


def main() -> None:
    try:
        release = {"true": True, "false": False}[os.environ["REUSE_RELEASE"]]
        run_id, lines = decide(
            api=gh_api,
            repo=os.environ["GITHUB_REPOSITORY"],
            branch=os.environ["REUSE_BRANCH"],
            version=os.environ["REUSE_VERSION"],
            credentials=os.environ["REUSE_CREDENTIALS"],
            release=release,
        )
    except Exception as error:  # any doubt at all means a full build
        run_id, lines = None, [f"could not check: {type(error).__name__}: {str(error)[:300]!r}"]
    title = f"Reusing the packages of ahead run {run_id}" if run_id else "Full build: no ahead run is reused"
    text = "\n".join([title, *(f"- {line}" for line in lines)])
    print(text)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as f:
            f.write(f"### {title}\n\n```\n{text}\n```\n")
    if run_id:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as f:
            f.write(f"run_id={run_id}\n")


if __name__ == "__main__":
    main()
