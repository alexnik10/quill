# Reaction chips: Telegram Desktop's art, sizes and photos

## What tdesktop does

- `history/view/reactions/history_view_reactions.cpp` (`InlineList`): a chip
  is `reactionInlinePadding` (5 2 7 2) around an 18px glyph
  (`reactionInlineSize`). A standard reaction is the first frame of its
  `center_animation` at `reactionInlineImage` (32px) over that box
  (`data/data_message_reactions.cpp` `resolveImageFor`); without one,
  `select_animation` at half size. A custom emoji is drawn at
  `AdjustCustomEmojiSize(18)` = 20px and keeps animating unless paused or
  "Animated emoji" is saved (`paintCustomFrame`).
- `history/view/history_view_element.cpp` (`refreshReactions`,
  `animateUnreadReactions`), `history/history_inner_widget.cpp`
  (`reactionChosen`), `data/data_session.cpp`
  (`requestUnreadReactionsAnimation`): the center animation runs once when
  the account adds the reaction, or when someone else's arrives unread.
  Nothing plays on hover, and a reaction already there stays still when
  scrolled into view.
- Photos: `reactionInlineUserpics` is 20px with 7px overlap, the first on
  top. `GenerateUserpicsInRow` cuts a 1px transparent ring, so it shows only
  between photos, in the chip's color.

## Decision

- `getEmojiReaction` is asked once per emoji shown (`quill::reaction_art`).
  The same store records which chips are due to play.
- A chip at rest is its first frame as a plain picture, kept for the session
  per account, file and pixel size (256 at most; tdesktop
  `Reactions::_images`). It has no layer item, so it asks for no tick.
  `PlayMode::At` cannot be used for this: its view reports the clip's frame
  rate.
- A moving chip (a one-time play, a looping custom emoji) draws through the
  sticker player and the history's animation layer, so a tick redraws the
  layer, not the history. A play counts as seen once painted and never
  starts over.
- A failed `getEmojiReaction` is asked again when
  `updateActiveEmojiReactions` arrives.
- Reduced motion, and "Animated emoji" in chats off, keep chips still.
- The chip keeps Quill's colors and 1px border (deliberate, see the app-theme
  work); the border is inside the 22px height.
- Photos are drawn without the kit `Avatar`, whose own border made a second
  ring.

## The effect around an add

A standard reaction's `around_animation` plays once over the chip at twice
the center animation's size (`ReactionFlyAnimation`), and is gone when it
ends. Its file is fetched when the chip is first shown. Reduced motion,
"Animated emoji" in chats off and "Effects in messages" off leave it out. Whether an add has the effect is decided at
its first paint. A play is finished for good once its parts are over (ten
seconds at most), so nothing plays it again.

## The flight from a pick

Picking a reaction in the menu strip or the emoji panel sends the emoji to its
chip: 300 ms (`kFlyDuration`) on the parabola of `ComputeFlyParabola`, peaking
`reactionFlyUp` (50px) above, the picked emoji fading out as the chip's
picture fades in. The chip stays empty until it lands, then plays. The flight
is one value with stages (aimed, flying, over) in `ui/history/reaction_flight.rs`,
is drawn outside the history so the messages are not redrawn while it moves,
and belongs to the window it was picked in. It starts at the pressed cell and
heads for where the chip is, scrolling included. A chip hidden behind the
header or the composer is no landing place, a window out of focus ends the
flight at once (it gets no ticks), and one whose chip is not seen within a
second is dropped. Taking a reaction
back, reduced motion, "Animated emoji" in chats off and "Effects in messages"
off fly nothing. This replaces the earlier rise-and-fade over the message.

## Custom emoji

The chip's emoji loops as before. An add also bursts an effect around it and
throws seven small copies of the emoji (`paintMiniCopies`: 0.6 to 0.9 of its
size, 700 to 1400 ms each, growing and shrinking over 200 ms). The effect is
`chooseGenericAnimation`: the `around_animation` of the standard reaction the
emoji stands for when that is there, else one of
`getCustomEmojiReactionAnimations`, asked for once when a custom reaction is on
screen. Which way each copy goes, and which generic effect, come from a seed of
the message, the emoji and the add, so a redraw finds them where they were.
The copies are painted from the chip's own clip, so they open and decode
nothing of their own. Reduced motion, "Animated emoji" in chats off and
"Effects in messages" off leave both out.

## Out of focus

The frame clock gives no ticks while no Quill window is active, so the effect
and the copies end at once instead of stopping in mid-air, and do not come
back with the focus. Moving between two Quill windows is not losing it. The
copies' element covers all they reach, so what floats over the history covers
them as it covers the history.

The effect a custom reaction would use (its own emoji's, and the first generic
one) is downloaded while its chip rests, so the first add has it; with effects
or animated emoji off nothing is fetched.

## Not done here

The Star reaction's animation, and which chips show photos instead of a count.
