# The buttons beside the hovered message

Owner decision (#1793): bigger buttons, in one column beside the bubble as in
Telegram Desktop, never outside the chat.

## The problem

The buttons (AI summary, share, reply, "…") were 20 px across, in one row up
to 146 px long. The row was hung off the bubble's side at a fixed distance and
nothing looked at the room there. Beside a wide bubble, or in a narrow chat, it
ran under the scrollbar and off the window.

## Decision

- Each button takes the pointer in 28x28 px, with a 16 px icon.
- `quill::corner_buttons::place` is the one place that decides where they
  stand: a pure function of the bubble, of what a reader sees of the history
  less the scrollbar, and of the reaction button. `history/corner_column.rs`
  calls it when the row is placed, because only then are the bubble's bounds
  known.
- They stand in a column from the bubble's top: right of an incoming message,
  left of one on the right. They keep stepping past the reaction button on the
  bubble's lower corner (reaction-hover-button.md).
- Scrolled partly out of sight, a long message keeps its buttons in sight.

## When a column does not fit

In this order:

1. The bubble is shorter than the column. The buttons take as many columns as
   keep them within the bubble's height, while there is room beside it. A
   one-line message has them side by side, off the rows above and below.
2. There is no room for that either (a wide line in a narrow chat). They reach
   up over the row above. Up, not down, because a later row is drawn over an
   earlier one. The part over the other row belongs to the hovered message
   (`RowHover::reach`), so the pointer can go there without losing it.
3. No room above (the top of the chat), or none beside the bubble (plain
   messages fill the column). They come in over the message's own edge, on the
   inner side of the reaction button.

## Screen readers

Every row has the buttons in the accessibility tree, unseen. "React" lies over
"…", which opens the same menu, whether or not the row is hovered.
