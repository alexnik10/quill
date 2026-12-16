# Curated release notes

Before tagging `vX.Y.Z`, add `release-notes/vX.Y.Z.md` with the highlights you
want at the top of the release. `.github/workflows/release.yml` puts its
Markdown under "What's new", above the generated list of merged pull requests
since the previous tag, and copies the same text into `latest.json`
(`notes_markdown`) for the product page. Without the file, the release has
only the generated list.

Write plain Markdown without a top-level heading; the workflow adds the headings.

## Credit community contributors

Thank community contributors by name on every item they worked on. A
contributor is anyone other than shinycake and bots (github-actions,
dependabot, antigravity-google-bot and the like) who authored or co-authored
a pull request or commit behind the item. A follow-up fix by shinycake to a
contributor's pull request still credits the contributor on that item.

- End each bullet they worked on with `Thanks to <login>.`, for example
  `... (#1614, #1619). Thanks to pgiacome.` Name several people as
  `Thanks to alice and bob.`
- Write the GitHub login without `@`. Never write `@` in curated notes:
  GitHub would turn it into a mention and notify the person on every edit.
- Before tagging, list the authors of the merged pull requests in the
  release range (`gh pr list --state merged --json number,author`) and the
  commit authors and `Co-authored-by` trailers, and check every bullet that
  covers their work.

In the generated list of merged pull requests, `scripts/release-assemble.py`
drops ` by @shinycake` and keeps every other ` by @login` credit and the
"made their first contribution" lines.
