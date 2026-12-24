import contextlib
import importlib.util
import io
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

spec = importlib.util.spec_from_file_location(
    "ci_changes", Path(__file__).with_name("ci-changes.py")
)
ci_changes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_changes)

TABLE = [
    ([], True),
    (["docs/decisions/a.md", "release-notes/v1.md", "AGENTS.md"], False),
    (["site/index.html", "site/app.js", "site/assets/hero.mp4"], False),
    (["docs/screenshots/flatpak/main.png"], False),
    (["parity-fragments/x.md", ".claude/skills/verify/SKILL.md"], False),
    (["docs/a.md", "src/main.rs"], True),
    ([".github/workflows/ci.yml"], True),
    ([".github/workflows/pages.yml"], True),
    (["scripts/check-lang.py"], True),
    ([".claude/hooks/session-start.sh"], True),
    (["build.rs"], True),
    (["Cargo.lock"], True),
    (["rust-toolchain.toml"], True),
    (["README.md"], True),
    (["THIRD_PARTY.md"], True),
    (["THIRD_PARTY_LICENSES.md"], True),
    (["docs/screenshots/fixtures/demo-thumb.png"], True),
    (["src/agent/guide.md"], True),
    (["third_party/gpui/README.md"], True),
    (["docs/tool.py"], True),
    (["site/build.sh"], True),
    (["LICENSE"], True),
    (["new-dir/notes.md"], True),
]


class Decision(unittest.TestCase):
    def test_table(self):
        for paths, expected in TABLE:
            with self.subTest(paths=paths):
                self.assertIs(ci_changes.code_changed(paths), expected)


class FromGit(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name)
        self.git("init", "-q")
        self.write("src/a.rs", "fn a() {}\n" * 20)
        self.write("docs/a.md", "a\n")
        self.base = self.commit()

    def git(self, *args):
        env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        return subprocess.run(
            ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
            cwd=self.repo,
            env=env,
            check=True,
            stdout=subprocess.PIPE,
            text=True,
        ).stdout.strip()

    def write(self, path, text):
        file = self.repo / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)

    def commit(self):
        self.git("add", "-A")
        self.git("commit", "-qm", "c", "--allow-empty")
        return self.git("rev-parse", "HEAD")

    def paths(self):
        self.commit()
        return ci_changes.changed_paths(self.base, cwd=self.repo)

    def test_no_change(self):
        self.assertEqual(self.paths(), [])
        self.assertTrue(ci_changes.code_changed([]))

    def test_docs_only(self):
        self.write("docs/a.md", "b\n")
        self.assertFalse(ci_changes.code_changed(self.paths()))

    def test_deleted_code_file(self):
        (self.repo / "src/a.rs").unlink()
        self.assertTrue(ci_changes.code_changed(self.paths()))

    def test_deleted_doc(self):
        (self.repo / "docs/a.md").unlink()
        self.assertFalse(ci_changes.code_changed(self.paths()))

    def test_code_renamed_into_docs(self):
        (self.repo / "src/a.rs").rename(self.repo / "docs/a-rs.md")
        paths = self.paths()
        self.assertIn("src/a.rs", paths)
        self.assertTrue(ci_changes.code_changed(paths))

    def test_git_error_writes_no_verdict(self):
        out = self.repo / "out"
        previous = os.getcwd()
        self.addCleanup(os.chdir, previous)
        os.chdir(self.repo)
        with mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(out)}):
            with contextlib.redirect_stdout(io.StringIO()):
                with self.assertRaises(subprocess.CalledProcessError):
                    ci_changes.main(["ci-changes.py", "0" * 40])
        self.assertFalse(out.exists())


if __name__ == "__main__":
    unittest.main()
