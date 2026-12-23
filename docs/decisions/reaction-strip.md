# The menu's reaction strip: animations and keys

## What tdesktop does

- `history/view/reactions/history_view_reactions_strip.cpp`: each emoji is
  its `appear_animation`, played once as the strip shows (the first one
  shows `select_animation`'s first frame at once), then rests on
  `select_animation`'s first frame. Under the pointer it grows to
  `kHoverScale` 1.24 over `kHoverScaleDuration` 200ms (`sineInOut`) and
  plays `select_animation` once (`Strip::setSelected`). Images are 26px
  (`reactStripImage`).
- `history_view_reactions_selector_keyboard.cpp`
  (`Selector::handleMenuKey`): Up from the menu's first row (or none) and
  Down from its last enter the strip; Left and Right move and stop at the
  ends, Home and End jump, Up and Down leave, Enter, Return and Space pick.

## Decision

- `src/ui/reaction_strip.rs` follows both. The strip stays inside the menu
  (owner decision).
- What the strip plays and selects is one `StripState` on the open menu: it
  goes with the menu.
- Reduced motion, "Animated emoji" in chats off and power saving for
  reactions: pictures only, no growth. A window out of focus shows the end
  at once, since it gets no ticks. At rest the strip asks for no frames.

## Deliberate differences

- Tab also walks the strip: the menu keeps Tab inside itself.
- The expanded grid is Quill's (tdesktop opens the emoji list); the keys
  move in it by cell and row, and its pictures stay still.
- A cell keeps Quill's 34px hover fill.
