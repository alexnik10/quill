# The reaction button on the hovered message

Owner decision: it works as in Telegram Desktop.

## What tdesktop does

`history/view/reactions/history_view_reactions_button.cpp` and its callers:

- Appears once the pointer rests 300ms on a message (`kButtonShowDelay`,
  restarted by movement). Leaving the message hides it after 300ms, at once
  if it was open; another message replaces it.
- Sits at the bubble's lower corner, 7px outside and 9px up: right of an
  incoming message (flush when the share button is there), left of a
  message on the right (`Message::reactionButtonParameters`,
  history_view_message.cpp).
- 36x32 with a 22px image, two thirds size until the pointer is within
  10px. 25ms on it, it grows into a column (`STEP` 28px, at most 100px
  more, scrolled by the wheel, faded at an end that goes on), upwards
  unless only downwards fits.
- A click takes the item under the pointer; on the closed button that is the
  first: the quick reaction, then the chat's others
  (`LookupPossibleReactions`). Tags in Saved Messages keep their own order.
- The column has no way into the full picker: `applyList` leaves
  `AddedButton::Expand` commented out.
- No button for a message that cannot take reactions (`canReact`), an empty
  list, while dragging or selecting, or with "Reaction button on messages"
  off (`HistoryInner::reactionButtonParameters`).

## Decision

- `src/ui/hover_reaction.rs`: one `HoverReaction` stage per window
  (resting, shown, leaving), drawn over the window and clipped to what is
  readable of the history, under every menu and box.
- The list is `getMessageAvailableReactions`, asked when the button is due.
- Reply and "…" stay beside the bubble (quick-action-column.md), stepped out
  past the button. The old "React" button there remains only for screen
  readers, and opens the menu, whose strip the keys reach.
- Reduced motion, "Animated emoji" off and power saving: no growth, no
  motion. A window out of focus shows the end of a motion at once.

## Differences

- Quill asks TDLib per message, so the button waits for that answer
  (local, milliseconds); tdesktop reads its cache.
- No "Set as quick reaction" on a right-click of an item; the setting is in
  Settings.
- Service messages get no button, though tdesktop gives one to a few that
  allow reactions.
- A bubble-less sticker's button sits at the edge of its content, which
  includes its time.
- The column does not ease closed when the pointer leaves it for good; it
  fades with the button.
