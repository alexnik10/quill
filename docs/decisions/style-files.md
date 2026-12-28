# Style files

Issue #1749. A style file sets the shape of Quill: sizes, spacing, corners.
Colors stay in theme files, and any theme works with any style. This record
grows with the work; each section names the step that landed it.

## One style object (step 1)

Quill had two tables of sizes: `layout_style::ChromeMetrics` (Classic and
Floating) and `density::DensityMetrics` (Standard, Compact, and Standard with
Floating's rows). Drawing code took some numbers from one and some from the
other. Both are gone. `src/style/` holds one:

- `Shape` is what drawing code reads: a plain field for each value, finished
  for one look and one density. `QuillApp::shape()` gives the one of the
  window being drawn. It is a shared pointer: reading costs one counter step
  and no lookup by name.
- `Style` is a whole style: its base and a `Shape` for each look and density.
  It never changes once made. Classic and Floating are the two built-in ones.
- `src/style/tokens.rs` is the one table. An entry gives a value's name,
  help, and Classic and Floating values, each for Standard and Compact.
- The frame is not in it: lines or cards, the drawer, the widest chat column
  (`layout_style::Look::frame`). It comes only with the base.

A Floating window at 600 px or under draws lines, and with them Classic's
values, as before. That is why each style has shapes for both looks.

Where the old tables differ from what is drawn, or gave one number two
meanings, the new one follows what a person sees:

- **Pinned bar.** The old table said 48. That was only the guess for the frame
  before the bar was laid out; it is drawn 55 high (42 of text, 6 above and
  below, 1 of line). The value is now that height, 55 (Compact 37), and the
  padding follows from it. The guess is kept as it was.
- **Message field.** The value is the bar's height with one line of text, 56
  (Compact 40), not the padding around it.
- **Archive, community and topic rows** kept a 46 picture in Floating while
  chat rows had 54, because they read the other table. They have values of
  their own now, so nothing moves.
- Icon button size and tab padding belong to the kit's control size and are
  derived from it.

## The file and its loader (step 2)

**Why typed values and not a style language.** Rules with selectors ("every
button in a menu") would tie styles to how our elements are nested, and any
change inside Quill could break them. Here a file only gives values to names. It
can still go far: more freedom is another value in the table.

**One table.** An entry in `src/style/tokens.rs` has the field, its name in a
file, kind, limits, help, the version it came in, and its built-in values. The
loader, the checks, the notes, the written-out file and the list in
`docs/style-files.md` are made from it, and a test keeps that list current.
Adding a value is one entry and the place that draws it. The compiler then asks
for one more line, in `built_in_tests.rs`: what the value was before.

**How a file becomes a style.** `name_value.rs` reads `name: value;` pairs, for
color themes too. `style/file.rs` checks the head and splits the values;
`style/resolve.rs` turns them into finished shapes. All kinds the later steps
need are there (length, line height, ratio, time, weight, four paddings, text
style, font, choice). Those nothing draws yet are tested with a table made for
the tests, not offered to people.

- *References.* A value can be another value's name. It follows that value in
  every case, Compact too. At most 8 steps; a circle gives each its base value.
- *`@compact`.* What follows `@` is a `resolve::Qualifier`. Another case, such as
  narrow windows, is one variant with its rule; the syntax stays.
- *Without `@compact`* the smaller of the file's value and the base's Compact value
  counts. A choice follows the base where the base itself changes in Compact.
- *A value equal to the base's is the base's.* So a written-out Classic or
  Floating loads as the same object, with its own Compact and narrow values.
- *Rules between values* (`style/rules.rs`) only make containers grow. The rule
  that header, bars and a few messages fit into 380 x 480 needs no code: the
  limits already guarantee it, and a test holds that.

**The rows of the chat list have their own side padding.** With one value for
the whole side bar, rows from edge to edge would also put the tabs and the
menu button on the window's edge.

**Topic rows.** A topic list scrolls and its rows keep the declared height, so
a height from a file needs nothing of its own
(`claude-forum-topics-scroll.md`).

**Whole device pixels.** GPUI already rounds each written length to device pixels
when it lays out, and so does the virtual list. What it cannot round is arithmetic
of ours: the list's scroll and drag add up row heights from the unrounded number.
So `Style::shape_at_scale` rounds once, and everything reads the rounded number.
The result is kept per window, because two monitors can differ and the interface
scale counts.

- *The rule is GPUI's:* halves go down. At 125 % a row of 62 is 77.5 device pixels
  and drawn 77 high, wherever it is rounded. Unlike GPUI's, ours never makes
  something nothing.
- *Only values that differ from the base's are rounded.* Classic and Floating stay
  as they are at every scale.
- *Values that are added up are rounded together* (`sum` in the table). A row with
  three lines and folder tags is three values; if a file changes one, all three are
  whole.
- *What the rules raise is whole too*, to the next pixel up, so the content fits.

The title bar's height is one kit value for all windows, so GPUI alone rounds it.

**Loading.** `QUILL_STYLE_FILE` names the file. It is read off the interface
thread: once early, so the first frame usually has it, and again whenever a main
or chat window comes to the front (`wake::STYLE_FILE`). Nothing waits for it.
The reader is the task in `StyleFileWatch::Watching`; unchanged bytes are not
read twice into a style. A new style takes the same step as `set_appearance`,
which lays the lists out again where they are, but it saves nothing: a style
file's values are no setting, and a damaged settings file must not be replaced with
defaults. A refused file changes nothing: the last good style stays, or the
layout chosen in Settings when there was none.

**Strangers' files.** At most 256 KB, 4,000 entries with the head, 64 characters for a name, 8
reference steps. No expressions, imports, addresses or paths. Only a regular file
is opened. Names are cleaned like theme names before they are shown.

**Notes** carry the line. They go to stderr and to `logs/style.log` in Quill's
data folder. A Windows release build has no console of its own, but attaches to
the one it is started from. The always-on `platform.log` was no place for them:
it keeps one line per source line and minute, so a second save would be silent.

## The chat list (step 3)

**Names.** `part.element.property`, with one word for each property wherever it
comes back: `corner`, `fill`, and `text.` before `size`, `weight` and
`line_height`. `open` is a state of the row (`chat_row.open.fill`). Messages, menus
and the message field take the same words.

**Size and weight are two values, not one text style.** A row already had
`chat_row.text.line_height` for all of its lines. With a line height in each text
style there would be two answers.

**`corner` is a kind of its own:** pixels, `auto` or `round`. Classic's rows take the
theme's corner and Floating's one that fits the card, so no number can stand for
"as before". `card.corner` stays a factor of the theme's.

**One source of truth.** `SelectedRow` and `Look::selected_row` are gone; the open
row's fill is `chat_row.open.fill`, also for the keyboard selection, the video
userpics and the layout picker. The search field's pill is `search.corner`, for all
the fields one function decided it for: the chat list's, the in-chat search's,
Settings', and those over forwards, emoji and stickers.

**Fixed lines.** The place is the top of the line's box, not of its letters. Each line
is placed absolutely in a box one line high, and what is taller (a counter, a label)
is centred on it, so nothing beside the text can move it. A third line stands
`chat_row.extra_line` lower. When a line needs more room, `rules.rs` moves the next
one down and then grows the row, with a note.

**What needs room.** The old constants for a title of 14, a line of 12 and a counter of
20 are now worked out from the values (`src/style/rows.rs`). The same numbers come
out for the built-in styles. A written line height is at least 8/7 of the text in
it, which is what 16 for 14 was already allowed to be.

**Compact** keeps a file's weights, corners and choices. They have no "smaller".

**Rows of other sizes.** Contacts and the chats inside Saved Messages are drawn in
sizes of their own, and results have lighter names. They keep those until a file
changes the chat rows' value from its base's, and then take it
(`Shape::contact_sizes`, `saved_sizes`, `result_sizes`). A line height too low for
their larger text grows for them alone. Values of their own would have been about
twenty more names for what should look alike.

**Marks on the solid row.** Checks, the clock, the failed mark, the verified,
Premium and scam marks, the lock, the draft's lead, the heart, the folder tags,
the selection circle and the ring of unread stories had their own colours on the
accent; a blue check on blue could not be seen. They take the row's one text
colour there (`BadgeInk::on_fill`). This also changes built-in Floating, where the
same row was drawn; a style file on Floating cannot be told from it. On glass the
open row is glass, whatever `chat_row.open.fill` says, and marks keep their
colours.

**A filled search field** has the foreground at 6 % and no line until it has the
focus. High contrast keeps the line: a fill that faint is no edge there.

## Messages and menus (step 4 and part of 7)

**One home for a bubble's sizes.** The padding was known to the kit, to a constant
for widths and to the media layout; the small corner stood in two files; the room for
the time was a guess of 46 or 62. `BubbleSizes` (`src/style/bubble.rs`) holds them now,
made once a frame from the table and the user's text size, and both what draws and what
measures read it. A menu's are in `MenuSizes`.

**Paddings count from the bubble's edge.** The kit draws a clear line of 1 around a
bubble's content. `bubble.side_padding: 11` is 11 from the edge to the text, that line
included, because the edge is what an author sees.

**The text size setting and the file's size.** `message.text.size` is the size at the
setting's 14; the setting scales it, its line height and the sender's name by as much.
So a style of 13 is 18.6 at 20, and the setting always does something. Text is never
under 12. The time and the text of a reply do not scale, as before. The line height is
a number for that size and is drawn as a factor, so headings and lines of large emoji
keep their proportion.

**The room for the time is measured** from the time's real width, with the icons beside
it. Without a file's text or time size the old number is used wherever the time fits in
it, so lines break where they always did, and only a longer time gets more. With such a
value it is the measured width, never less than the old number.

**Corners.** `bubble.small_corner.where` is `always_below` in both bases: the lower
corner on the sender's side is small in every bubble. `where_joined` makes it small only
between two bubbles. Pictures that fill a bubble and albums take the bubble's corners
from one function (`BubbleLook::corners`), and so does a theme's gradient.

**The tail** stands outside the bubble, so it takes no part in the layout: rows are as
high as before and nothing in it can be clicked. The corner over it is square, and it
is painted from the bubble's own pixel edge, so there is no seam. It has the bubble's
fill; under a gradient, the slice at its height.

- The last thing in the bubble is a picture, inline buttons or a comments row: the tail
  stands at the bubble's foot all the same. A picture that fills the bubble has the
  square corner there, too.
- Stickers, large emoji and round videos have no bubble and so no tail.
- Selection, the highlight of a jump and the swipe to reply move or cover the row, and
  the tail with it.
- Posts in a channel form runs like any other messages.
- With "Adaptive layout for wide screens" all bubbles hang on the left, and so do
  the tails.
- `message.side_margin` grows to the tail's width and 2. A sender's photo moves away
  when the tail does not fit between the two.

**Whether a bubble is the last of its run** is asked of the next row when a row is
drawn, not kept: a new message would otherwise have to rebuild the one before it
(`Joins`). A date ends a run, and so does every line without a bubble, for the bubbles
on both sides: service lines, community notices and invitations to a call
(`service_row::has_no_bubble`). With `always_below` the upper corner under such a line
stays small, as it was.

**Three old faults of the built-in styles** were left as they were in this step and
repaired in step 6. With the marks on the solid row (step 3) and the tick on selected
chats (step 4) these are the only places where a Quill without a style file looks
different from before:

- The room for the time was a fixed number, so a long "edited" or "imported", a long
  view count, a long name in a signature or a wide font met the text.
- A small picture was narrower than a long time on it, so the time was cut off or stood
  beside the picture. The picture is now as wide as its time, the way a caption widens it.
- A theme's gradient had its small corners on the right, also where the wide layout
  hangs the bubble on the left. (Floating's column is never wide enough for that layout.)

One place answers where the time of a picture stands (`history/picture_row.rs`), for the
picture's width, its bubble's and the player that decodes a clip. Under the picture, as
with a signature under a caption, over comments or over buttons, the widths are what they
always were: only a time on the picture widens it. That includes one old unevenness: with
the time under a small picture, a very long time line (edited, pinned, with views, in the
12-hour clock) makes the bubble slightly wider than the picture.

An album narrower than a very long time keeps the second one.

**Without bubbles** ("Message bubbles" off) no padding applies, and the time keeps the
base's place whatever a file writes.

**Beside a picture.** Captions, reactions and buttons under a picture that fills its
bubble stand 8 from its side in the bases, not 13. They keep that until a file changes
`bubble.side_padding`, and then line up with other text.

**The time under an album** stands at the bubble's very edge in the bases. In a bubble
whose padding or corner a file changes it stands where it does under text, or a round
corner would cut into it.

**Menus.** The message menu shares its surface and rows with the menus of chats,
folders, stories, the archive, communities, playlists, top people and links, and with
all their submenus. They follow the same values; a second path would have been a copy.
The emoji and mention lists over the message field only follow `menu.corner`. The
reaction strip over the message menu and the column of reactions beside a bubble have
corners of their own and follow none. The kit's own popovers, drop-downs, dialogs and tooltips stay.

**`menu.row.icon.left` and `menu.row.text.left` count from the menu's edge**, not from
the row's, so they stay where they are when the rows get a side padding.

**What the rules hold.** A line is at least 1.2 times its text and its time; paddings
keep the text inside the curve of a corner written as a number or `round`, for `round`
at the largest text size setting. `auto` is the theme's corner, which the rules do not
know. A menu's row is as high as its text, and
its text stands beside the icon.

**Reload.** The history of each window and the open list of pinned messages measure
their rows again around the row at the top.

## Bars, folders and the message field (step 5)

**One home.** The sizes are in `src/style/bars.rs`, made from the table: `HeaderSizes`,
`PinnedSizes`, `RailSizes`, `TabSizes`, `CounterSizes` and `BarButton`.

**A height or `auto`.** The header, the bar over the message field, the bottom bar, a folder
in the strip and one in the column had no height of their own: they fit what is in them.
`auto` is that. There is no second value for "constant or not". In Compact `auto` is
the lower one, so a number counts there only when the file names it for Compact
(`standard_only` in the table).

**What a height counts.** As `pinned_bar.height` did: with the bar's line for the bars
above a chat, `channel_bar.height` and `bottom_bar.height`; without it for
`composer.height`. More lines of a message grow the bar.

**A button has a width and a press area.** The press area is the square that lights and
takes the click; the width is the room it takes. The space between them is part of no
button. Both are at least 24.

**The message field's own row** takes `composer.side_padding`. The rows over it (chips,
notices, a recording) keep 12, and so does the text when no button stands before it, as
in an edit.

**The emoji button's place** is its place in the row, so Tab and screen readers follow.
Its panel stands at the same end. Where the window has no room for the panel it starts
at the left edge, as before.

**Without the Aa button** every format is on the keyboard or in the field's menu under
Formatting. One was in neither: a code block within a single line, since the shortcut
makes one only of several lines. The field's menu has "Code block" while the button is
hidden, and three backticks work as always. With the button shown the menu is as it was.

**A forward with a height** is one line like a reply. Its two checkboxes and "Change
recipient" do not fit in that and are in a menu on the bar, "Options". Of the pictures it
shows the first.

**Bars in the message field's place** (a note why nothing can be sent, a channel's
footer, the pinned messages' footer) have none of the field's buttons, so
`composer.button.press_area` does not count for them. They are as high as
`composer.height` where that is not the base's; the base leaves one line of text lower than
the field, and that stays.

**A given line height** of the header and the pinned bar grows to hold the larger text of
its bar, as `chat_row.text.line_height` does, before the bars grow to hold their lines.

**`folder_rail.mark: tile`** is a tint of the accent behind the whole entry, with the name
in the theme's text color, as the accent on its own tint is too faint for text. High
contrast adds a line around it. It does not glide, as the bar does.

**`folder_tabs.mark`** is the one place that says whether the open folder is a pill. The
line under a label needs the label's place, which the kit's tabs now report.

**`folder_counter.*`** is for the column and the strip, which draw the same counter; the ring
is the column's alone, where the counter stands on a picture.

**`bottom_bar.action: bar`** makes Join, Start, Unblock, Restart and Add to Chats fill their
bar. Mute did already. A sentence over such a button (only Premium users may write) has
12 around it, or as much as the card's corner cuts into it.

**Bars that do not follow.** The bars between the header and the history (report or add
a contact, join requests, a group call, translate, the player) hold several controls
each, or a color of their own, and have no value yet. The search bar of a chat and the
strip of a topic neither. The buttons over a selection fill the header's height and keep
their size.

**Faults left for step 7**, which repairs them: the bot's Menu button stood 4 lower than
the buttons beside it, the emoji panel was cut in windows narrower than itself, and the
attach menu opened over its own button.

## The setting (step 6)

**What is stored.** `style_name` in `appearance_prefs.json`, the name of a file in
`styles/` next to `themes/`. `layout` is set to the layout the style names, and follows
when an edit changes that. So whoever does not know or cannot use the style shows its
base: an older Quill, which ignores a field it does not know, and this one when the file is
gone. An older Quill that saves its settings drops the field; the file stays.

**The picker** shows one choice: Classic, Floating or a style. A chosen style has "Based
on Floating" under its name; neither of the two layouts is marked beside it. The
onboarding card keeps its two tiles.

**The store** is the themes' (`named_files.rs`): names, "name 2", the list. The same file
again therefore becomes a second style, as a theme does. Styles add what a file from a
stranger needs and themes do not have today:

- The name comes from the file's head, or else from the file's own name. It never becomes a
  path: names Windows keeps for devices get "Style" in front, and names are at most 56
  characters and 120 bytes, so that a number and the ending still fit.
- Only a regular file is read, by itself: a link or a pipe is refused, also one that takes
  the file's place meanwhile.
- The copy is written beside its place and renamed, so it is whole or not there. It is the
  file byte for byte, with its comments and with names this Quill does not know.

**Editing is done on Quill's copy.** "Show the file" opens the folder; what is saved there
shows when a Quill window comes to the front, by the same reader as before. That is one
step on every system and needs no second import. The alternatives were worse: an export and
an import under the same name need a question ("replace?"), and following the imported file
where it was, as themes do, breaks when it lay in a download folder that is emptied, and on
Linux in a sandbox. A new style is therefore a file in the folder too, not one saved
elsewhere that then has to be imported.

**Removing asks first**, unlike for themes, because the copy may hold work that is nowhere
else.

**One place decides which file counts** (`StyleSource::of`): started with Classic, none;
else the one `QUILL_STYLE_FILE` names; else the stored one. Every change of a setting goes
through it, and the reader is replaced when its answer changes. The folder is read when
Settings first shows it, and again with every window that comes to the front.

**Before the first frame.** A stored style is read as early as a named one: on a thread, while
the window is being made. Nothing waits for it.

**Starting with Classic** changes nothing that is stored. Three ways:

- `--start-classic`. A second start with it reaches a Quill that is already running, which
  matters most: with a style that hides half of the window, quitting first is hard, too.
- Shift held at the start, on macOS (`CGEventSourceFlagsState`, which needs no permission),
  Windows (`GetAsyncKeyState`) and X11 (`QueryPointer`). It counts only when a style is in
  use and not for a start in the tray, so a Shift held by chance changes nothing for anyone
  else.
- Wayland tells a program about keys only while its window has the focus, so a held key
  cannot be read there. The app icon's menu has "Start with Classic" instead, on every Linux
  desktop that shows such menus.

**The sentences** about a file were English text in the loader. They are in the language
files now (`style/words.rs`); the log stays in English.

**The preview** draws the style's rows, corners, bars and spacing. Classic's and
Floating's previews are as they were.

## Dialogs, controls and choices (step 7)

**One object in the kit's theme.** The kit draws buttons, fields, switches, marks,
sliders, dialogs, tooltips, scrollbars and its own menus. They read their sizes from
`Theme::shape` (`PartShape`), where every field is empty by default: the kit then draws
what it always drew. Quill fills it in one place (`appearance/part_shape.rs`), beside the
title bar's height, from the shape all windows share. A value that is the base's too stays
empty, so a style that changes one of them changes nothing else, and without a style no
part takes another path than before.

**Normal size only.** The kit has four sizes of most parts. A value is for the normal one;
small buttons in rows and bars keep their size, because the rows around them were made for
it. A button that is a picture alone takes only the corner: its size belongs to its bar.

**Menus have two families.** `menu` is the menus of chats and messages, as before.
`dropdown` is the menus a button opens. They could not share names: files that set `menu`
today would have changed the other menus too.

**Dialogs keep their width.** `dialog.padding` goes to 24 and no further, so that what a
dialog holds still fits in the narrowest one. It grows with `dialog.corner`, as a bubble's
does, so nothing stands in the curve.

**A dialog's buttons as words.** The dialog marks what is built inside its foot, and a
button built there draws itself as a word: the main one in the accent, one that removes something in red, the
others as plain text.
Buttons elsewhere are not touched. High contrast keeps the fills.

**Colors stay the theme's.** A style names a role (text, accent, green), never a color.
`bubble_ink.rs` moves it towards the bubble's own text until it has a contrast of 4.5 to
the bubble. On a
picture the time is always white on dark.

**Around a picture.** `RowParts` decides, as it does for the time, so the row and the
inline player agree. A choice holds only where there is room: a picture beside its time is
at least 120 wide, and reactions take at most half of its height. Else they stay where they
were. That is a rule on the picture's frame and the number of reactions, not on what was
drawn, so measured and drawn sizes are the same.

**Reactions on a picture** take only their own clicks. Between them the pointer is on the
message, and the wheel goes to the history everywhere. A clip that plays is drawn by the
animation layer, over all the row paints. An occluder would make the whole history draw
at the clip's rate, so the layer draws the reactions again above the clip
(`history/chip_copy.rs`, `anim_layer::mirror_above`). Unlike the time's pill, which the row
leaves out then, the row keeps its own reactions under the clip: only what is painted takes
clicks and the focus. They tell the copies where they stand and whether the pointer or the
keyboard is on them. What moves in a reaction is the layer's already and is not copied.

**The scrollbar's track** is what takes the pointer. It is as wide as the bar reaches under
the pointer, and never narrower than the kit's.

**The version a value came with** is not known before its release is built: it has that
day's date and the count of commits. So a value that is in no release yet says `after` the
last release without it. That stays true whenever the next one is built, and nothing has
to be changed for it.

**Albums in the chat list** come from the messages Quill holds (`Session::last_album`).
TDLib gives a chat's last message only, and asking for the others would be a request for
each such chat. So an album from before the start shows its last picture until the chat is
opened. A screen reader hears the caption the row shows.

**Repaired in the built-in styles:**

- *Profile pictures were soft.* A picture of 46 with a line of 1 around it is 44 wide, but
  was decoded at 46, and one decoded up to half larger for another place was used too. Now
  it is decoded for exactly the device pixels it covers, by GPUI's own rounding, at every
  scale (`image_budget/profile_picture.rs`). Photos in messages still share sizes: their
  frames change with the window. A picture whose size moves, with a voice in a call or with
  the pull to the next chat, uses the one for the size it comes to rest at
  (`kit_avatar_moving`): decoding every size on the way would keep dozens of them.
- *The ring of a story was uneven.* The ring itself was drawn evenly. The picture in it
  stands on whole device pixels, and at 125% or 150% the space around it is often an odd
  number of them, so it stood one off the middle: one pixel on the left, three on the
  right. The ring is now laid out around the picture and not around the box of both. Its
  arcs are also curves; as a line with corners it had nicks at some of them.
- *The bot's Menu button* is level with the buttons beside it. The "send as" picture in the same
  place stands 2 higher for the same reason.
- *The emoji panel* is no wider than its chat and has fewer cells in a row there.
- *The attach menu* opens over its button and not on it.

## Press, shadow and motion (step 8)

**The ripple is part of the vendored GPUI** (`elements/press.rs`), because only the element
itself knows all it needs: where the press is, its corners, a click from the keyboard,
reduced motion. An element drawn on top by Quill would have to be told each of them at more
than 60 places. A place asks for a ripple through the theme (`PartShape::press`), so without a
style nothing is asked for and nothing is drawn.

**It costs frames only while it moves.** A press is one stage: still, held, leaving. Held and
fully grown it waits without a frame; when it has faded the stage is still again. The click is
not touched: it comes at the release, as before, and the wave goes on beside it. The row
of a chat keeps the wave after the click that opens it.

**What turns it off** is `App::reduce_motion`, which already holds the system's setting,
"Interface animations" in Battery and Animations, and the battery saver. The pressed fill is
then drawn as in the built-in styles, so a press always shows.

**The shadow of a bubble** lies below it and not around it: a line that reaches `size` down.
It is drawn outside the bubble's box, so nothing is measured differently. A tail goes on with
it: blurring is a sum, so a few boxes in the tail's shape, with the same blur, and the bubble's
own shadow make one shadow with no edge between them. High contrast has none.

**Openings are the ones Quill had**: Classic's rise, Floating's growing out of the corner,
and none. A glass menu does not grow, since its lens would not scale; it rises instead, as
before. `motion.length` is a factor and not a time, because the movements have different
times that belong together. It counts for menus, bars and buttons that come and go, new
messages, selection, and the kit's own movements. Pages that change (chats, folders), the
highlight after a jump and effects such as stickers keep their time.

## Open Sans (step 9)

**License.** Version 3.003 carries the SIL Open Font License 1.1 in the license field of each
file, and in the project's `OFL.txt`. It may be shipped inside a program of any license as
long as the copyright and the license go with it, and it must not be sold by itself. It
reserves no name. `THIRD_PARTY.md` has source, version and license; the text is in
`licenses/`.

**Which files.** The weights a style can ask for that the project publishes (300, 400, 600,
700, 800), and the two slants a message can have. There is no file for 500; the nearest one is
drawn. Together they are 1.05 MB in the program and about 0.4 to 0.6 MB in a download. The
website's demo has none.

**Not before it is used.** The files are part of the program, which the system reads page by
page, and go to the text system when something is first drawn in them: the interface, or their
own line in the font list. If Open Sans is installed, that one is used.

**Its letters** are Latin, Greek, Cyrillic and Hebrew. Arabic and the Asian scripts come from
the system's fonts, chosen by the text system as for any font, and are measured as they are
drawn.

**Room for its letters.** Open Sans asks for 1.36 of the text's size and a Compact line has as
little as 1.14. A line that is cut to its box therefore gets a taller box, which takes the same
room back from around it (`src/ui/line_room.rs`): the letters are whole and nothing moves.

**Which font counts:** the person's, then the style's, then the system's. A name that is not
there is skipped, and one from a style leaves a note.

## Icons (step 10)

**One place.** An icon's name becomes a drawing in the kit's `Icon`, which asks one hook for
the path to draw (`set_icon_resolver`). `appearance/part_shape.rs` sets it when a style asks
for filled icons and takes it away again (`clear_icon_resolver`), so without a style no icon
asks anything. No place that shows an icon knows about the set. An icon has to be drawn
through `Icon` for this: the name alone, as a child of an element, draws its own path.

**The set** is Google's Material Symbols: Rounded, filled, weight 400, 24 px, Apache 2.0,
from commit `10ecc14790612ca8fd164e3f4ffe9c16fc50d5b7`. Only the files that are used are in
`assets/icons/material-symbols/`, unchanged. The website's demo has none.

**As large as before.** The table (`src/filled_icons/table.rs`) has a square for each symbol:
the part of Google's drawing that is shown in the icon's box. It makes the two equally large
around the same middle. Icons that take turns in one place, such as a bell and a struck one,
share a scale, so nothing jumps. The box, the color and the spoken name belong to the place
that shows the icon and are not touched.

**Direction.** Quill mirrors no icon by turning its picture. For right-to-left it picks the
opposite one (the chevron to the left for the one to the right), and each of the two has its
own symbol.

**What stays** is in `src/filled_icons/stays.rs`, each with its reason. A test compares both
lists with the icons Quill has, so a new icon cannot be forgotten.

## A skill for agents

`skills/quill-style/SKILL.md` takes an AI agent from a wish to a style file. It is for people
who use Quill, so it stands beside the guide and not among the skills for working on Quill. It
points to the generated list of values and has none of its own, so it cannot fall behind; a
test loads its examples and looks up each value it names.

An agent must not open the person's Quill to check a file. `quill agent check-style` reads one
as "Import a style" does (`style::read_itself`), so a link is refused there too, and prints the
notes. It is under `quill agent`
because that is the command line Quill has, with its exit codes and, on Windows, its console
program; it needs neither Agent access nor a running Quill. It cannot know which fonts the
computer has, and says so.

## Left out

- Icons and fonts inside style files. A font is named; Quill has one of its own to name.
- A file watcher on Windows and macOS.
