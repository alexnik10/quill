# Selecting code blocks, and dragging out of a message

Issue 1689: in a code block a drag selected nothing.

- `pre_block` drew plain text. Its code is now a `SelectableRichText`, ordered
  with the message's paragraphs, so a drag selects it and runs into the text
  around it.
- A click on the block's language line copies the block (tdesktop
  `PreClickHandler`, on the quote header). A click on the code does nothing;
  a click on inline code copies it, as before.
- A drag that starts on text and reaches another message selects whole
  messages, and gives the text back when it returns (tdesktop
  `HistoryInner::mouseActionUpdate`, `selectingText`). This supersedes the
  "stays inside one message" paragraph of `codex-selectable-text.md`.

- Whether a press was on text is read once, as it goes down. A press beside
  the text only ever selects messages.
- At the history's edge one scroll runs. The message drag's takes over from
  the text layer's, and its synthetic moves keep the left button held. A text
  drag that comes back after scrolling keeps the text it had and no longer
  follows the pointer.
- A copy is in document order, counted as the texts are painted, and keeps
  the message's line breaks around quotes and code.

Not covered: the title and description of a link preview card are still not
selectable, unlike tdesktop's.
