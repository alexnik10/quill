# Flags on Windows

Issue #1705. Windows' emoji font, Segoe UI Emoji, has no country flags: a
regional indicator pair shows as two letters. Microsoft says that whether flag
sequences show as flags "is dependent on the browser, operating system, and
font" and that on Windows they "might be rendered as letters"
(<https://learn.microsoft.com/en-us/globalization/fonts-layout/emoji>).
`crates/text-conformance/tests/flags.rs` shows it on the Windows CI runner.

Telegram Desktop never meets this: it draws its own emoji art everywhere,
loading sprite sheets bundled in the app (`lib_ui`, `ui/emoji_config.cpp`,
`SpriteFolder` and `LoadSprite`), in text (`ui/text/text_block_parser.cpp`,
`parseEmojiFromCurrent`) and in the input field
(`ui/widgets/fields/input_field.cpp`, `PrepareEmojiFormat`).

## Decision

Only flags change. Quill carries a flags-only color font and sets it on
exactly the flag sequences of the text it lays out. Every other character,
other emoji included, still comes from the system's fonts.

- `crates/flag-font`: the font (233 KB, 130 KB deflated), the sequences it has,
  and `flag_ranges`. Windows builds only.
- The art is Twemoji (CC-BY 4.0) at the commit the Twemoji emoji set uses,
  converted to COLRv0 by `scripts/build-flag-font.py`. 259 region flags and
  England, Scotland and Wales.
- DirectWrite (`third_party/gpui-platform-windows/src/direct_write.rs`): every
  GPUI text, so the input, messages, lists, dialogs, toasts, Quill's own
  notification windows and chat windows.
- cosmic-text (`src/ui/widget_runtime/fonts.rs`, `set_text`): message widgets
  and the story editor's text.
- An avatar with no photo takes a leading flag whole as the initial (Quill's
  circle and the kit's fallback), since half of one is a letter. Windows only.
- The text itself is never changed, so editing, copy and paste are too.
- DirectWrite drops tag characters before shaping, so a subdivision flag can't
  ligate there. The font maps a stand-in to each, the domino tiles U+1F030 to
  U+1F032, and DirectWrite is given it in the black flag's place. A stand-in
  must have the black flag's UTF-16 length, so no position moves, and its bidi
  class (ON), so flags keep their order in right-to-left text; a private-use
  code point is class L and swapped them.
- A flag's range is set regular and upright, so bold or italic text does not
  thicken or slant it.
- If the font fails to load, the log says so and flags show as letters.

## Not chosen

- A sprite set as the default, or for flags only: the input, dialog titles and
  toasts draw glyphs and can't show sprites (`emoji-set-style.md`).
- Replacing all of Segoe UI Emoji with a bundled emoji font: it would change how
  every emoji looks on Windows, and grow the app by megabytes.

## Outside this change

- Text Windows draws itself keeps letters: the taskbar and window titles,
  tray tooltips and system toast notifications.
- Line wrapping in the input measures character by character, so a line of
  flags may wrap early, as a line of joined emoji does on every OS.
