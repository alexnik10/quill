"""Offline unit tests for scripts/release-reuse.py and release-reuse-check.sh
(run: python3 -m unittest discover -s scripts -p 'test_release_reuse.py')."""
import hashlib
import importlib.util
import os
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("release_reuse", SCRIPTS / "release-reuse.py")
reuse = importlib.util.module_from_spec(spec)
spec.loader.exec_module(reuse)

REPO = "shinycake/quill"
VERSION = "2026.1222.7500"
SHA = "a" * 40


def good_run(**changes):
    run = {
        "path": ".github/workflows/release.yml",
        "event": "workflow_dispatch",
        "repository": {"full_name": REPO},
        "head_repository": {"full_name": REPO},
        "head_branch": "main",
        "status": "completed",
        "conclusion": "success",
        "head_sha": SHA,
    }
    return run | changes


def good_artifacts(version=VERSION, credentials="embedded", drop=(), expired=()):
    names = [reuse.marker(version, credentials), *reuse.REQUIRED]
    return [{"name": n, "expired": n in expired} for n in names if n not in drop]


class Refusals(unittest.TestCase):
    def why(self, run=None, artifacts=None, *, ancestor=True, changed=("release-notes/v1.md",), **kw):
        args = {"repo": REPO, "branch": "main", "version": VERSION, "credentials": "embedded", "release": True} | kw
        return reuse.refusals(
            run or good_run(),
            good_artifacts() if artifacts is None else artifacts,
            is_ancestor=lambda sha: ancestor,
            changed=lambda sha: list(changed),
            **args,
        )

    def assert_refused(self, text, *args, **kw):
        why = self.why(*args, **kw)
        self.assertTrue(any(text in line for line in why), why)

    def test_a_run_that_meets_every_condition_is_reused(self):
        self.assertEqual(self.why(), [])

    def test_another_workflow(self):
        self.assert_refused("workflow", good_run(path=".github/workflows/ci.yml"))

    def test_another_event(self):
        self.assert_refused("event", good_run(event="push"))

    def test_a_fork(self):
        self.assert_refused("head_repository", good_run(head_repository={"full_name": "someone/quill"}))

    def test_another_repository(self):
        self.assert_refused("its repository", good_run(repository={"full_name": "someone/quill"}))

    def test_a_missing_repository_answer(self):
        self.assert_refused("head_repository", good_run(head_repository=None))

    def test_a_release_takes_only_main(self):
        self.assert_refused("branch", good_run(head_branch="topic"))
        # Nothing the caller passes loosens that.
        self.assert_refused("branch", good_run(head_branch="topic"), branch="topic")

    def test_a_failed_run(self):
        self.assert_refused("success", good_run(conclusion="failure"))

    def test_an_unfinished_run(self):
        self.assert_refused("success", good_run(status="in_progress", conclusion=None))

    def test_not_an_ahead_run(self):
        self.assert_refused("not an ahead run", artifacts=good_artifacts(drop=(reuse.marker(VERSION, "embedded"),)))

    def test_another_version(self):
        self.assert_refused("another version", artifacts=good_artifacts(version="2026.1222.7499"))

    def test_built_without_login_values(self):
        self.assert_refused("login setting", artifacts=good_artifacts(credentials="none"))

    def test_a_release_without_login_values(self):
        self.assert_refused("no login values", artifacts=good_artifacts(credentials="none"), credentials="none")

    def test_commit_that_is_not_an_ancestor(self):
        self.assert_refused("not an ancestor", ancestor=False)

    def test_unknown_commit(self):
        self.assert_refused("commit is unknown", good_run(head_sha="--help"))

    def test_a_changed_code_file(self):
        self.assert_refused("'src/lib.rs'", changed=("release-notes/v1.md", "src/lib.rs"))

    def test_a_file_that_only_looks_like_release_notes(self):
        self.assert_refused("differ", changed=("release-notes.md",))

    def test_each_needed_artifact_must_exist(self):
        for name in reuse.REQUIRED:
            with self.subTest(name):
                self.assert_refused(f"{name} is missing", artifacts=good_artifacts(drop=(name,)))

    def test_an_expired_artifact(self):
        self.assert_refused("quill-macos-native has expired", artifacts=good_artifacts(expired=("quill-macos-native",)))

    def test_an_artifact_that_does_not_say_whether_it_expired(self):
        artifacts = good_artifacts()
        del artifacts[-1]["expired"]
        self.assert_refused("has expired", artifacts=artifacts)


class DryRun(unittest.TestCase):
    def why(self, run, artifacts, branch, credentials="none"):
        return reuse.refusals(
            run, artifacts, repo=REPO, branch=branch, version=VERSION, credentials=credentials,
            release=False, is_ancestor=lambda sha: True, changed=lambda sha: [],
        )

    def test_same_branch_and_login_setting_is_reused(self):
        self.assertEqual(self.why(good_run(head_branch="trial"), good_artifacts(credentials="none"), "trial"), [])

    def test_another_branch(self):
        self.assertTrue(self.why(good_run(head_branch="main"), good_artifacts(credentials="none"), "trial"))

    def test_another_login_setting(self):
        self.assertTrue(self.why(good_run(head_branch="trial"), good_artifacts(), "trial"))


class Decide(unittest.TestCase):
    def api(self, runs, *, total=None):
        def answer(path):
            if "/actions/artifacts?name=" in path:
                return {"artifacts": [
                    {"created_at": f"2026-12-22T0{i}:00:00Z", "workflow_run": {"id": i}} for i in runs
                ]}
            run_id = int(path.split("/runs/")[1].split("/")[0].split("?")[0])
            if "/artifacts" in path:
                listing = good_artifacts()
                return {"total_count": total or len(listing), "artifacts": listing}
            return runs[run_id]

        return answer

    def decide(self, api):
        return reuse.decide(
            api=api, repo=REPO, branch="main", version=VERSION, credentials="embedded", release=True,
            is_ancestor=lambda sha: True, changed=lambda sha: [],
        )

    def test_the_newest_run_that_qualifies_is_chosen(self):
        run_id, _ = self.decide(self.api({1: good_run(), 2: good_run(), 3: good_run(conclusion="failure")}))
        self.assertEqual(run_id, 2)

    def test_no_recorded_run(self):
        run_id, lines = self.decide(self.api({}))
        self.assertIsNone(run_id)
        self.assertIn("no ahead run", lines[0])

    def test_an_incomplete_artifact_list(self):
        run_id, lines = self.decide(self.api({1: good_run()}, total=500))
        self.assertIsNone(run_id)
        self.assertIn("incomplete", lines[0])


class Main(unittest.TestCase):
    """The script as release.yml runs it, against a `gh` that fails."""

    def test_an_api_error_means_a_full_build_with_the_reason_in_the_summary(self):
        with tempfile.TemporaryDirectory() as d:
            gh = Path(d, "gh")
            gh.write_text("#!/bin/sh\nexit 1\n")
            gh.chmod(0o755)
            summary, output = Path(d, "summary"), Path(d, "output")
            output.touch()
            env = os.environ | {
                "PATH": f"{d}{os.pathsep}{os.environ['PATH']}",
                "GITHUB_REPOSITORY": REPO, "GITHUB_STEP_SUMMARY": str(summary), "GITHUB_OUTPUT": str(output),
                "REUSE_VERSION": VERSION, "REUSE_CREDENTIALS": "embedded",
                "REUSE_RELEASE": "true", "REUSE_BRANCH": "main",
            }
            subprocess.run(["python3", "-I", str(SCRIPTS / "release-reuse.py")], env=env, check=True, capture_output=True)
            self.assertEqual(output.read_text(), "")
            self.assertIn("Full build", summary.read_text())
            self.assertIn("could not check", summary.read_text())


class Git(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.old = os.getcwd()
        os.chdir(self.dir.name)
        self.addCleanup(os.chdir, self.old)
        self.git("init", "-q")
        Path("src").mkdir()
        Path("src/a.rs").write_text("fn a() {}\n")
        self.first = self.commit()

    def git(self, *args):
        cmd = ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", *args]
        return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.strip()

    def commit(self):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "c")
        return self.git("rev-parse", "HEAD")

    def test_ancestor_and_changed_files(self):
        Path("release-notes").mkdir()
        Path("release-notes/v1.md").write_text("notes\n")
        self.commit()
        self.assertTrue(reuse.git_is_ancestor(self.first))
        self.assertEqual(reuse.git_changed(self.first), ["release-notes/v1.md"])

    def test_a_file_moved_into_release_notes_still_shows_where_it_left(self):
        Path("release-notes").mkdir()
        Path("src/a.rs").rename("release-notes/a.rs")
        self.commit()
        self.assertIn("src/a.rs", reuse.git_changed(self.first))

    def test_a_commit_on_another_line_is_not_an_ancestor(self):
        self.git("checkout", "-q", "-b", "other")
        Path("src/b.rs").write_text("\n")
        other = self.commit()
        self.git("checkout", "-q", "-")
        self.assertFalse(reuse.git_is_ancestor(other))


class Check(unittest.TestCase):
    """release-reuse-check.sh on a package whose `quill` is a shell script."""

    QUILL = """#!/bin/sh
case "$1" in
  --version) echo "Quill 2026.1222.7500" ;;
  --build-info) echo ui ;;
  --embedded-credentials) echo embedded ;;
  --release-asset-name) echo quill-linux-x86_64 ;;
esac
"""

    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        root = Path(self.dir.name)
        package = root / "build" / "quill-linux-x86_64"
        package.mkdir(parents=True)
        (package / "quill").write_text(self.QUILL)
        (package / "quill").chmod(0o755)
        self.artifact = root / "artifact"
        (self.artifact / "linux").mkdir(parents=True)
        (self.artifact / "update").mkdir()
        (self.artifact / "update" / "quill-linux-x86_64").write_text(self.QUILL)
        tarball = self.artifact / "linux" / "quill-linux-x86_64-bundle.tar.gz"
        with tarfile.open(tarball, "w:gz") as tar:
            tar.add(package, arcname="quill-linux-x86_64")
        digest = hashlib.sha256(tarball.read_bytes()).hexdigest()
        Path(f"{tarball}.sha256").write_text(f"{digest}  {tarball.name}\n")

    def check(self, version="2026.1222.7500", credentials="embedded"):
        env = os.environ | {"WANT_VERSION": version, "WANT_CREDENTIALS": credentials}
        cmd = ["bash", str(SCRIPTS / "release-reuse-check.sh"), "linux", str(self.artifact), "x86_64"]
        return subprocess.run(cmd, env=env, capture_output=True, text=True)

    def test_a_matching_package_passes(self):
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_another_version_fails(self):
        self.assertIn("want 'Quill 2026.1222.7501'", self.check(version="2026.1222.7501").stderr)

    def test_other_login_values_fail(self):
        self.assertIn("want none", self.check(credentials="none").stderr)

    def test_an_extra_file_fails(self):
        (self.artifact / "linux" / "extra").touch()
        self.assertNotEqual(self.check().returncode, 0)

    def test_a_changed_tarball_fails(self):
        with open(self.artifact / "linux" / "quill-linux-x86_64-bundle.tar.gz", "ab") as f:
            f.write(b"x")
        self.assertIn("checksum", self.check().stderr)


if __name__ == "__main__":
    unittest.main()
