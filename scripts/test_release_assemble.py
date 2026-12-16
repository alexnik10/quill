"""Offline unit tests for scripts/release-assemble.py (run: python3 -m unittest discover -s scripts -p 'test_release_assemble.py')."""
import importlib.util
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("release_assemble", os.path.join(HERE, "release-assemble.py"))
ra = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ra)


class DefuseMentions(unittest.TestCase):
    def test_bare_username_becomes_code(self):
        self.assertEqual(
            ra.defuse_mentions("- Inline @gif results download as soon as they arrive."),
            "- Inline `@gif` results download as soon as they arrive.",
        )
        self.assertEqual(ra.defuse_mentions("(@vote, @bing)"), "(`@vote`, `@bing`)")

    def test_leaves_code_emails_and_urls(self):
        for text in (
            "Run `@gif` in the composer",
            "mail idan@example.com",
            "https://t.me/@gif and https://github.com/@x",
            "```\n@gif\n```",
        ):
            self.assertEqual(ra.defuse_mentions(text), text)

    def test_keeps_changelog_credit(self):
        line = "* Inline @gif results load at once by @shinycake in https://github.com/shinycake/quill/pull/880"
        self.assertEqual(
            ra.defuse_mentions(line),
            "* Inline `@gif` results load at once by @shinycake in https://github.com/shinycake/quill/pull/880",
        )

        first = "* @shinycake made their first contribution in https://github.com/shinycake/quill/pull/1"
        self.assertEqual(ra.defuse_mentions(first), first)

    def test_keeps_curated_contributor_credits(self):
        unchanged = (
            "- Shift+Insert pastes (#1614, #1619). Thanks to @pgiacome.",
            "- Feature (#1620). Thanks to @alice, @bob and @carol.",
            "- Feature (#1620). Thanks to @alice, @bob, and @carol.",
            "- Smooth wheel (#1517). Reported by @lowngly in #1507.",
            "- Smooth wheel (#1517). Reported by @lowngly in #1507. Thanks to @tomerbasat10-debug.",
        )
        for line in unchanged:
            self.assertEqual(ra.defuse_mentions(line), line)

        self.assertEqual(
            ra.defuse_mentions("- Inline @gif results (#1614). Thanks to @alice and @bob."),
            "- Inline `@gif` results (#1614). Thanks to @alice and @bob.",
        )


class ChangesSection(unittest.TestCase):
    def test_drops_owner_credit_and_keeps_contributors(self):
        changes = (
            "## What's Changed\n"
            "* Story editor by @shinycake in https://github.com/shinycake/quill/pull/1532\n"
            "* Add *BSDs support by @twiligion in https://github.com/shinycake/quill/pull/1552\n"
            "\n## New Contributors\n"
            "* @twiligion made their first contribution in https://github.com/shinycake/quill/pull/1552"
        )
        self.assertEqual(
            ra.changes_section(changes, "v1"),
            "* Story editor in https://github.com/shinycake/quill/pull/1532\n"
            "* Add *BSDs support by @twiligion in https://github.com/shinycake/quill/pull/1552\n"
            "\n## New Contributors\n"
            "* @twiligion made their first contribution in https://github.com/shinycake/quill/pull/1552",
        )


if __name__ == "__main__":
    unittest.main()
