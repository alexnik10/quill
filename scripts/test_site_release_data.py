#!/usr/bin/env python3
"""site-release-data.py writes the star count beside the release, or leaves
it out when GitHub doesn't give one."""
import contextlib
import importlib.util
import io
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SPEC = importlib.util.spec_from_file_location(
    "site_release_data", Path(__file__).resolve().parent / "site-release-data.py"
)
site = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(site)


def reply(code, out=""):
    return subprocess.CompletedProcess([], code, stdout=out, stderr="Not Found")


class Stars(unittest.TestCase):
    def build(self, repo_reply):
        """release.json from a repository with no release."""

        def gh(*args, stdin=None):
            return repo_reply if args == (f"repos/{site.REPO}",) else reply(1)

        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "release.json"
            with (
                mock.patch.object(site, "gh", gh),
                mock.patch.object(site, "OUT", str(out)),
                mock.patch.object(site.release_verify, "release_key", lambda: None),
                mock.patch.object(site.release_verify, "gh_json", lambda _: []),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                site.main()
            return json.loads(out.read_text())

    def test_count_is_written(self):
        data = self.build(reply(0, '{"stargazers_count": 12}'))
        self.assertEqual(data, {"release": None, "stars": 12})

    def test_failed_lookup_leaves_the_count_out(self):
        self.assertEqual(self.build(reply(1)), {"release": None})

    def test_unexpected_reply_leaves_the_count_out(self):
        for body in ("not json", "{}", "[]", '{"stargazers_count": "12"}'):
            self.assertEqual(self.build(reply(0, body)), {"release": None}, body)


if __name__ == "__main__":
    unittest.main()
