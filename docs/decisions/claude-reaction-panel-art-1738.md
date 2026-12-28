# Reaction pictures in the opened selector (#1738)

The message menu's strip drew Telegram's `emojiReaction` pictures. The panel
behind its arrow, the grid of a chat without custom emoji and the quick
reaction picker drew the same reactions with the emoji set, so they changed
their look when opened.

## Telegram Desktop (history_view_reactions_selector.cpp, emoji_list_widget.cpp)

- `UnifiedFactoryOwner` puts each reaction's `select_animation` in the opened
  list, as a custom emoji. It loops (lib_ui `CustomEmoji::Cache`) until
  power saving for reactions pauses it. The same for chats that allow only
  some reactions, tags in Saved Messages and stories.
- Quick reaction (reactions_settings_box.cpp): the list is the same
  `select_animation` documents.
- The hover button on a message has no expanded panel (`Button::Expand` is
  commented out); its column is the strip.

## Decisions

- One picture for every place (`src/ui/reaction_picture.rs`), loaded like
  the strip's and drawn 26 points, `reactStripImage`.
- The panel and the grid loop; reduced motion, "Animated emoji" off and power
  saving for reactions hold the first frame, as in the strip.
- The settings picker is part of one scrolling column, not a box that opens,
  so it does not loop. Scrolled out of view it asks for no file, no stickers
  and no tick; in view its pictures rest, and only the one under the pointer
  or the keys moves. Its cells became tab stops for that. The selector behind
  "Show all reactions" loops.
- Only visible cells download, ask for stickers or move. Before the panel's
  list has laid out, only the rows that fit it count as visible.
- A failed `getEmojiReaction` is tried again each time a selector opens (the
  menu, the panel, the story picker, Settings > Chats). A lost one is asked
  again when its cell is drawn.
- Saved Messages' tag bar draws what a chip rests on (`center_animation`,
  else `select_animation` at half size), still, in an 18 point cell with a
  32 point picture (`reactionInlineSize`, `reactionInlineImage`).
- Windows draws the stand-in emoji with Segoe UI Emoji, so "✍" is in color.
- The story picker already played the pictures; with motion off it now rests
  on them instead of falling back to the font.

## Left out

- Custom emoji tags in the tag bar keep their icon.
- The grid has no animation layer, so its loops redraw the window while open.
