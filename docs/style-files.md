# Styles from files

A style file sets the shape of Quill: sizes, spacing, corners. It has no
colors; those come from the theme, and any theme works with any style.

**This is experimental.** A later Quill may read a file differently.

## Use a style

Open **Settings > Appearance** and go to **Layout**. Behind Classic and Floating
stand the styles you have.

- **Import a style** asks for a file. Quill checks it, keeps a copy of its own and
  uses it at once. The file you chose stays where it is and is no longer needed. If
  something is wrong with the file, nothing changes and the reason stands there.
- **Choose another tile** to change the style, or go back to Classic or Floating.
- **Remove the style** deletes Quill's copy of the chosen one. The layout it is based
  on is left.

If you import a file whose name you already have, you get a second style, such as
"Flat 2", as with color themes. To change a style, you do not import it again:

## Change a style or make your own

1. Choose the style. To begin a new one, press **New style from Classic** or **New
   style from Floating**: it looks the same as that layout and has every value in it,
   each with a line that says what it does.
2. Press **Show the file**. (For a new style this happens by itself.) Your file
   manager opens on Quill's copy.
3. Open the file with a text editor. On Windows that can be Notepad, on a Mac
   TextEdit: with a right click, "Open with".
4. Change something, save, and go back to Quill. The change shows.

The name on the tile is the name of the file. To give the style to someone else, copy
the file from that folder.

If you save something Quill cannot read, it keeps the style as it was and says why.
Under the chosen style also stand notes about single lines: a name Quill does not know,
a value outside its limits. The rest of the file still counts.

## When a style makes Quill hard to use

Start Quill with Classic. Your style is kept, and Settings offers to use it again.

- **Windows and macOS:** hold **Shift** while Quill starts, until its window is there.
- **Linux:** right-click Quill's icon in the list of apps and choose **Start with
  Classic**. This also works while Quill is running. With X11, holding Shift works too;
  with Wayland, programs cannot see a key before they have a window.
  An entry that is already in your list of apps from an older Quill may not have the
  line: Quill does not change entries that exist. A new install or a new package brings
  it. Until then, use the next way.
- **On every system,** in a terminal: start Quill with `--start-classic`. If Quill is
  running, its windows change to Classic.

If the file of your style is gone or damaged when Quill starts, you see the layout it is
based on and the reason in Settings. Your choice is kept: once the file is back, so is the
style.

# Writing a style

An AI agent such as Claude Code can write one for you from a description or a picture. Give
it the skill [`skills/quill-style`](../skills/quill-style/SKILL.md): for Claude Code, copy
that folder to `.claude/skills/` in your home folder.

## An example

Save this as `mine.quill-style`, a plain text file, and import it:

```text
format: 1;
name: "Mine";
base: classic;

// The chat list
chat_list.side_padding: 0;
chat_row.height: 62;
chat_row.photo: 46;
chat_row.side_padding: 10;
search.height: 35;

/* The bars of a chat */
pinned_bar.height: 49;
composer.height: 46;
composer.height@compact: 38;

// The same height as a chat's row
topic_row.height: chat_row.height;
```

## A chat list

This one has flat rows from edge to edge, the open chat in the accent color, and
each line of text at its own place. It works the same with `base: floating;`.

```text
format: 1;
name: "Flat list";
base: classic;

// Rows from edge to edge, with square corners
chat_list.side_padding: 0;
chat_row.corner: 0;
chat_row.height: 62;
chat_row.photo: 46;
chat_row.side_padding: 10;
chat_row.gap: 12;
chat_row.open.fill: solid;

// Each line of text at its own distance from the top
chat_row.lines: fixed;
chat_row.name.top: 10;
chat_row.preview.top: 34;
chat_row.extra_line: 22;

chat_row.name.text.size: 13;
chat_row.name.text.weight: 600;
chat_row.preview.text.size: 13;
chat_row.preview.text.weight: 400;
chat_row.time.text.size: 13;

chat_row.counter.height: 19;
chat_row.counter.text.size: 12;
chat_row.counter.text.weight: 700;
chat_row.counter.side_padding: 5;
chat_row.online.size: 10;
chat_row.call.size: 16;
chat_row.mention.size: 18;

// Half the height or more is fully round
search.height: 35;
search.corner: 18;
search.fill: filled;
```

The corner of the search field is a number here and not `round`, because `round`
is what Floating has already, and a value the base has changes nothing: a narrow
Floating window would keep Classic's corner (see below).

## Messages and their menu

Bubbles with tails, small corners only where two bubbles join, and a menu with
rows from edge to edge. It works on either base; for Floating, write
`base: floating;`.

```text
format: 1;
name: "Messages";
base: classic;

// Text. The setting "Message text size" makes it larger or smaller.
message.text.size: 13;
message.text.line_height: 18;
message.name.text.size: 13;
message.name.text.weight: 600;
message.time.text.size: 13;

// Bubbles
bubble.side_padding: 11;
bubble.vertical_padding: 8;
bubble.corner: 16;
bubble.small_corner: 6;
bubble.small_corner.where: where_joined;
bubble.tail: last_in_run;
bubble.tail.width: 6;
bubble.tail.height: 10;

// 2 between the bubbles of a run, 8 between two runs
message.vertical_padding: 1;
message.gap: 0;
message.run_gap: 6;
message.side_margin: 16;

// The strip of a reply
reply.line.width: 3;
reply.corner: 5;
reply.padding: 2 4 2 10;
reply.text.size: 13;

// The menu of a message
menu.corner: 8;
menu.side_padding: 0;
menu.vertical_padding: 8;
menu.row.height: 33;
menu.row.corner: 0;
menu.row.text.size: 13;
menu.row.icon.left: 15;
menu.row.text.left: 54;
menu.divider.gap: 5;
```

A tail stands outside the last bubble of a run, on the sender's side. It takes
no room of its own, so the margin grows where it is too narrow for the tail.

## The bars and the folders

A header of one height, round buttons, folders as tiles or with a mark under
their name, and a message field with Send as a picture. It works on either base;
for Floating, write `base: floating;`.

```text
format: 1;
name: "Bars";
base: classic;

// The bar above a chat
header.height: 54;
header.side_padding: 17;
header.name.text.size: 13;
header.name.text.weight: 600;
header.status.text.size: 13;
header.button.width: 40;
header.button.press_area: 40;
header.button.corner: round;
header.gap: 0;

// The pinned message
pinned_bar.height: 49;
pinned_bar.label.text.size: 13;
pinned_bar.label.text.weight: 600;
pinned_bar.preview.text.size: 13;
pinned_bar.button.press_area: 40;
pinned_bar.button.corner: round;

// Folders beside the chat list
folder_rail.width: 72;
folder_rail.item.height: 62;
folder_rail.item.text.size: 11;
folder_rail.item.text.weight: 600;
folder_rail.mark: tile;
folder_rail.counter.ring: 2;
folder_counter.height: 17;
folder_counter.text.size: 12;
folder_counter.text.weight: 600;

// Folders over the chat list
folder_tabs.height: 33;
folder_tabs.text.size: 13;
folder_tabs.text.weight: 600;
folder_tabs.mark: line;
folder_tabs.mark.width: label;
folder_tabs.mark.height: 3;
folder_tabs.mark.corner: round;

// The message field
composer.height: 46;
composer.side_padding: 0;
composer.gap: 0;
composer.button.width: 44;
composer.button.press_area: 40;
composer.button.corner: round;
composer.emoji.place: last;
composer.format.button: hidden;
composer.send.shape: picture;
composer_bar.height: 49;

// The bars in its place
channel_bar.height: 46;
bottom_bar.height: 46;
bottom_bar.action: bar;
```

Without the Aa button the formats are in the menu of the message field, under
Formatting, and on the keyboard. The heights of the header, of the bar over the
field, of the folders and of the bottom bar count for Compact only when the file
has them for Compact, such as `header.height@compact: 44;`.

## Buttons, dialogs and the smaller parts

Round buttons and fields, dialogs whose buttons are words, and a thin scrollbar.
These are the same in every window and work on either base.

```text
format: 1;
name: "Parts";
base: classic;

button.corner: round;
button.height: 34;
button.side_padding: 14;
button.text.weight: 600;
field.corner: round;
field.height: 36;
field.side_padding: 14;

switch.width: 34;
switch.height: 20;
check.size: 18;
check.corner: 3;
radio.size: 18;
slider.track.height: 3;
slider.thumb.size: 14;

dialog.corner: 10;
dialog.padding: 20;
dialog.title.text.size: 17;
dialog.buttons: text;

tooltip.corner: 4;
tooltip.text.size: 13;
scrollbar.width: 4;
scrollbar.inset: 2;
scrollbar.corner: round;

// The menus a button opens
dropdown.corner: 8;
dropdown.padding: 6;
dropdown.row.height: 32;
dropdown.row.text.size: 13;
```

A dialog keeps its width; the padding only changes how much of it is left for what
is inside. Buttons that already have a small size keep that size, and so do the
buttons in the bars around a chat, which have values of their own.

## Pictures, colors of the time and other choices

A style has no colors of its own, but it can choose among those of the theme. Quill
makes such a color darker or lighter where it could not be read otherwise, so a style
works with every theme, in dark and with high contrast.

```text
format: 1;
name: "Choices";
base: classic;

// The chat list
sidebar.bottom_padding: 0;
avatar.line: hidden;
chat_row.label.color: accent;
chat_row.album: three;
chat_row.muted.bell: hidden;
chat_row.name.emoji.size: 18;
menu.new_window.line: shown;

// Messages
message.time.color: quiet;
message.checks.color: green;
message.media.time: beside;
message.media.reactions: on_picture;
message.album.edge: to_edge;
message.code.fill: none;
message.link_preview.fill: bubble;

// The pinned message, and the header while only the chat is on screen
pinned_bar.picture: shown;
pinned_bar.preview.color: muted;
header.narrow_photo: shown;
```

Where a picture has no room for its reactions, or no room beside it for the time, they
stay where they usually are.

An album in the chat list shows what Quill has of it: all of it when it came while
Quill was running or when you have opened the chat, and the last picture alone
otherwise. Quill asks Telegram for nothing more.

## Font, presses, shadows and movement

```text
format: 1;
name: "Lively";
base: classic;

font.family: "Open Sans";
press.effect: ripple;
bubble.shadow: soft;
bubble.shadow.size: 2;
bubble.shadow.strength: 0.2;
menu.opening: pop;
motion.length: 0.8;
```

**The font** is for the whole of Quill. Its name stands in quotes. It can be any font on
your computer, and Open Sans, which Quill brings along. A font you choose yourself, in
Settings > Appearance, wins over the one in the style. If someone else opens your style and
does not have the font, Quill uses its usual one and says so in Settings. Letters a font
does not have come from another font of your computer. Open Sans has Latin, Greek, Cyrillic
and Hebrew ones; Arabic and Chinese, for example, look as they do now. A style file cannot contain a font.

**A ripple** is a wave that starts where you press and fills the button or the row. It is
there for buttons, chats, rows of menus and most other things you can press.

**A shadow** under messages is a soft line below each bubble. Messages without a bubble,
such as stickers, have none.

**Movement.** `menu.opening` says how a menu appears, and `motion.length` how long the
short movements take that Quill has anyway: 0.5 is half as long as usual, 2 twice as long. If
your computer asks for less motion, or you turned interface animations off in Settings >
Battery and Animations, there is no ripple and nothing slides, whatever the style says.

## Icons

```text
format: 1;
name: "Filled";
base: floating;

icon.set: filled;
```

`outlined` are Quill's usual icons, drawn in lines. `filled` are solid ones, from Google's
Material Symbols. They mean the same, are as large and stand in the same places, in all of
Quill: lists, bars, menus, dialogs, Settings, the media viewer and calls. A few stay as they
are, because no filled icon says the same or because the shape shows a state, such as the
wheel that turns while something loads. On a Mac with a Touch Bar, the pictures of its sticker
and emoji buttons stay outlined too. The icon in the tray and the app's own icon do not
change either. A style file cannot contain icons of its own.

## Another way: name the file at the start

You can also tell Quill at the start which file to use, wherever the file is. This is
handy while you write one. Close Quill first, also in the tray. Then:

Windows, in PowerShell:

```text
$env:QUILL_STYLE_FILE = "$HOME\Documents\mine.quill-style"
& "C:\path\to\quill.exe"
```

macOS, in Terminal:

```text
QUILL_STYLE_FILE="$HOME/Documents/mine.quill-style" /Applications/Quill.app/Contents/MacOS/quill
```

Linux, in a terminal:

```text
QUILL_STYLE_FILE="$HOME/Documents/mine.quill-style" quill
```

Use the place where Quill is on your computer. This file wins over the choice in
Settings, which says so and keeps what you chose there for a start without it. Here too,
save the file and go back to a Quill window to see a change.

## When something does not work

Quill tells you which line it is about:

- in Settings, under the chosen style;
- in the terminal you started it from. On Windows this works from PowerShell
  and from the Command Prompt; Quill's lines appear between the prompt's own.
- in the file `style.log`, in every case. It is written only when there is
  something to say:

| System | Where |
| --- | --- |
| Windows | `%APPDATA%\shinycake\Quill\data\logs\style.log` |
| macOS | `~/Library/Application Support/org.shinycake.Quill/logs/style.log` |
| Linux | `~/.local/share/quill/logs/style.log` |

You can also check a file without opening Quill. This prints the same notes, and says so when
the file cannot be used:

```text
quill agent check-style mine.quill-style
```

On Windows it is `quill-cli.exe`, next to `quill.exe`. On macOS, if the terminal does not know
`quill`, write `/Applications/Quill.app/Contents/MacOS/quill`.

If you report a problem, first try with Classic or Floating.

## How a file is written

- It begins with `format: 1;`. Then come `name`, `author` (both in quotes) and
  `base`, if you want them. The base is `classic` or `floating`, and
  `classic` if you leave it out.
- Each value is `name: value;`. Everything after `//`, and everything between
  `/*` and `*/`, is a comment.
- What you leave out stays as it is in the base.
- A value can be the name of another value of the same kind. It is then always
  the same as that one. This works over at most 8 names and not in a circle.
- `@compact` after a name gives the value for Compact mode. Without it, Compact
  uses the smaller of your value and the base's Compact value, so it never makes
  anything larger. Where the table shows one value for both, that one is the
  base's Compact value too: with `dropdown.row.height: 32;` Compact stays at 26.
  Where it is `auto`, as for `menu.row.height`, Compact takes your number, unless
  the line in the table says it is auto in Compact. Corners and weights are not
  sizes: Compact takes yours, unless the table shows a Compact value of their
  own.
- A value that is the same as the base's changes nothing. The base's own values
  for Compact mode and for narrow Floating windows stay with it. For example, rows
  in Floating are 72 high, and 64 in a narrow window. `chat_row.height: 72;` leaves
  it so, while 71 or 73 count in a narrow window too.
- Outside its limits, the nearest allowed value is used.
- If something does not fit, what is around it grows: a row grows with its
  picture and its text, a bar with what it holds. A line of text with a fixed place
  moves down when the line over it needs the room, and the row grows with it.
- Contacts, search results and the chats in Saved Messages have some sizes of their
  own. Where a file changes a `chat_row.` value, they take the new one too.
- Lengths are pixels at an interface scale of 100 %. On your screen they become
  whole pixels, halves down, and never less than one unless you wrote 0.
- A file has at most 256 KB and 4,000 values, `format`, `name`, `author` and
  `base` included.

In a Floating window 600 wide or less, Quill draws one column without cards. The
`card.` values do nothing there.

## Every value

<!-- values begin -->
| Name | Takes | Classic | Floating | What it is |
| --- | --- | --- | --- | --- |
| `controls.size` | One of: medium, small | medium, compact small | medium, compact small | Buttons, tabs and fields of the side bar, the title bar and the message field. |
| `title_bar.height` | A number, 24 to 48 | 34, compact 26 | 34, compact 26 | Height of every window's title bar. |
| `sidebar.side_padding` | A number, 4 to 20 | 12, compact 8 | 12, compact 8 | Space left and right of everything in the side bar but the chats. |
| `sidebar.vertical_padding` | A number, 0 to 24 | 12, compact 8 | 12, compact 8 | Space above and below everything in the side bar. |
| `sidebar.bottom_padding` | A number, 0 to 24 | 12, compact 8 | 12, compact 8 | Space under everything in the side bar; as `sidebar.vertical_padding` unless the file sets it. At 0 the list goes down to the edge. |
| `sidebar.gap` | A number, 0 to 24 | 8, compact 4 | 8, compact 4 | Space between the side bar's header, folder tabs, search field and list. |
| `chat_list.side_padding` | A number, 0 to 20 | 12, compact 8 | 12, compact 8 | Space left and right of the chats' rows; at 0 they run from edge to edge. |
| `chat_row.height` | A number, 32 to 120 | 64, compact 40 | 72, compact 40 | Height of a chat's row with two lines of text. |
| `chat_row.extra_line` | A number, 12 to 40 | 16, compact 20 | 16, compact 20 | What each line of text past the second adds to the row. |
| `chat_row.tags` | A number, 24 to 48 | 24 | 24 | What the strip of folder tags adds to the row. |
| `chat_row.photo` | A number, 24 to 72 | 46, compact 32 | 54, compact 32 | The chat's picture in its row. |
| `avatar.line` | One of: shown, hidden | shown | shown | The thin line around profile pictures, here and everywhere. |
| `chat_row.side_padding` | A number, 0 to 20 | 8, compact 4 | 8, compact 4 | Space left and right inside a row. |
| `chat_row.gap` | A number, 4 to 20 | 12, compact 8 | 12, compact 8 | Space between the picture and the text. |
| `chat_row.text.gap` | A number, 0 to 12 | 2, compact 0 | 2, compact 0 | Space between the title and the line under it. |
| `chat_row.text.line_height` | A number, 16 to 32, or auto | auto, compact 18 | auto, compact 18 | Height of one line of a row's text; auto is the font's own. |
| `chat_row.corner` | A number, 0 to 36, or auto or round | auto | auto | Corners of the rows in the chat list, in Contacts, in search results and in Saved Messages; auto is the theme's in Classic and follows the card in Floating. |
| `chat_row.open.fill` | One of: tint, solid | tint | solid | The open chat's row: a tint of the accent, or the accent itself. On glass cards the open row is glass. |
| `chat_row.lines` | One of: centred, fixed | centred | centred | Where a row's lines of text stand: together in its middle, or each at its own place from the top. |
| `chat_row.name.top` | A number, 0 to 60 | 10, compact 2 | 14, compact 2 | From the top of the row to the top of the name's line, when the lines are fixed. |
| `chat_row.preview.top` | A number, 12 to 100 | 34, compact 21 | 38, compact 21 | From the top of the row to the top of the second line, when the lines are fixed. A third line stands `chat_row.extra_line` under it. |
| `chat_row.name.text.size` | A number, 10 to 18 | 14 | 14 | Size of the name. |
| `chat_row.name.text.weight` | A font weight, 100 to 900 | 600 | 600 | Weight of the name; 400 is regular, 600 semibold, 700 bold. |
| `chat_row.name.emoji.size` | A number, 10 to 24 | 14 | 14 | Size of the emoji a person has set behind their name. |
| `chat_row.muted.bell` | One of: shown, hidden | shown | shown | The bell behind the name of a muted chat. Without it a screen reader still says that the chat is muted. |
| `chat_row.preview.text.size` | A number, 10 to 18 | 12 | 12 | Size of the lines under the name: message, draft, typing, topics. |
| `chat_row.preview.text.weight` | A font weight, 100 to 900 | 400 | 400 | Weight of the lines under the name. |
| `chat_row.label.color` | One of: muted, accent | muted | muted | Color of the word that stands for a picture or file without a text, such as Photo. |
| `chat_row.album` | One of: one, three | one | one | An album under the name: the picture of its last message, or up to three pictures and its caption. Quill shows those that came while it was running or are in a chat you opened. |
| `chat_row.time.text.size` | A number, 10 to 16 | 12 | 12 | Size of the time. |
| `chat_row.time.text.weight` | A font weight, 100 to 900 | 400 | 400 | Weight of the time. |
| `chat_row.counter.height` | A number, 14 to 28 | 20 | 20 | Height of the unread counter, and its least width. The dot of a chat marked as unread is 0.6 of it. |
| `chat_row.counter.side_padding` | A number, 0 to 12 | 6 | 6 | Space left and right of the number in the counter. |
| `chat_row.counter.text.size` | A number, 8 to 16 | 12 | 12 | Size of the number in the counter. |
| `chat_row.counter.text.weight` | A font weight, 100 to 900 | 600 | 600 | Weight of the number in the counter. |
| `chat_row.online.size` | A number, 5 to 20 | 9 | 9 | The green dot of someone who is online, without the ring around it. |
| `chat_row.call.size` | A number, 10 to 20 | 14 | 14 | The mark of a running voice chat on the picture, without the ring around it. |
| `chat_row.mention.size` | A number, 10 to 24 | 16 | 16 | The @ of an unread mention beside the counter. |
| `archive_row.photo` | A number, 24 to 72 | 46, compact 32 | 46, compact 32 | The picture of the Archived chats row and of a community shown as one chat. |
| `topic_row.height` | A number, 32 to 120 | 64, compact 40 | 64, compact 40 | Height of a topic's row in a forum's list of topics. |
| `topic_row.photo` | A number, 24 to 72 | 46, compact 32 | 46, compact 32 | The topic's icon in its row. |
| `header.side_padding` | A number, 0 to 40 | 16, compact 12 | 16, compact 12 | Space left and right in the bar above a chat. |
| `header.vertical_padding` | A number, 0 to 24 | 8, compact 4 | 8, compact 4 | Space above and below the title and buttons in that bar. |
| `header.text.line_height` | A number, 16 to 32, or auto | auto, compact 18 | auto, compact 18 | Height of one line of the title and status; auto is the font's own. |
| `header.height` | A number, 36 to 96, or auto | auto | auto | Height of the bar above a chat, with the line under it; auto fits the title and the status with header.vertical_padding around them. In Compact it is auto unless the file has a value for Compact. |
| `header.name.text.size` | A number, 10 to 20 | 14 | 14 | Size of the title in that bar. |
| `header.name.text.weight` | A font weight, 100 to 900 | 600 | 600 | Weight of the title; 400 is regular, 600 semibold, 700 bold. |
| `header.status.text.size` | A number, 10 to 18 | 12 | 12 | Size of the status under the title. |
| `header.button.width` | A number, 24 to 56 | 32 | 32 | Width of each button in that bar. |
| `header.button.press_area` | A number, 24 to 56 | 32 | 32 | The square in such a button that lights under the pointer and takes the click. |
| `header.button.corner` | A number, 0 to 28, or auto or round | auto | auto | Corners of that square; auto is the theme's, round makes it a circle. |
| `header.gap` | A number, 0 to 16 | 4 | 4 | Space between these buttons. |
| `header.narrow_photo` | One of: shown, hidden | hidden | hidden | The chat's picture before its title while the window shows one column, the list or the chat. |
| `pinned_bar.height` | A number, 33 to 80 | 55, compact 37 | 55, compact 37 | Height of the pinned message bar, with the line under it. In Floating it has no line and 4 more under the text. |
| `pinned_bar.stripe` | A number, 16 to 64 | 34, compact 32 | 34, compact 32 | Height of the stripe that shows which pinned message is on. |
| `pinned_bar.text.line_height` | A number, 16 to 32, or auto | auto, compact 16 | auto, compact 16 | Height of one line of text in the pinned bar; auto is the font's own. |
| `pinned_bar.label.text.size` | A number, 10 to 18 | 12 | 12 | Size of the label in the pinned bar. |
| `pinned_bar.label.text.weight` | A font weight, 100 to 900 | 500 | 500 | Weight of the label; 400 is regular, 500 medium, 600 semibold. |
| `pinned_bar.preview.text.size` | A number, 10 to 18 | 14 | 14 | Size of the message under the label. |
| `pinned_bar.preview.color` | One of: text, muted | text | text | Color of that message. |
| `pinned_bar.picture` | One of: shown, hidden | hidden | hidden | A small picture before the text when the pinned message has one. |
| `pinned_bar.button.press_area` | A number, 24 to 56 | 24 | 24 | The square of the pinned bar's button that lights under the pointer and takes the click. |
| `pinned_bar.button.corner` | A number, 0 to 28, or auto or round | auto | auto | Corners of that square; auto is the theme's, round makes it a circle. |
| `folder_rail.width` | A number, 60 to 120 | 68 | 68 | Width of the column of folders beside the chat list. |
| `folder_rail.icons.width` | A number, 44 to 120 | 52 | 52 | Width of that column when it shows the folders' pictures alone. |
| `folder_rail.item.height` | A number, 32 to 120, or auto | auto | auto | Least height of a folder in the column; auto fits its picture and name with 8 above and below. A long name makes it higher. In Compact it is auto unless the file has a value for Compact. |
| `folder_rail.item.text.size` | A number, 10 to 16 | 10 | 10 | Size of the folders' names in the column. |
| `folder_rail.item.text.weight` | A font weight, 100 to 900 | 400 | 400 | Weight of these names; 400 is regular, 600 semibold. |
| `folder_rail.mark` | One of: bar, tile | bar | bar | The open folder in the column: a bar at its edge, or a tint behind all of it. |
| `folder_rail.counter.ring` | A number, 0 to 4 | 0 | 0 | The ring in the column's color around a counter, which counts for nothing in its height. |
| `folder_tabs.height` | A number, 24 to 56, or auto | auto | auto | Height of a folder in the strip over the chat list; auto is the strip's own. In Compact it is auto unless the file has a value for Compact. |
| `folder_tabs.text.size` | A number, 10 to 18 | 14 | 14 | Size of the folders' names in the strip. |
| `folder_tabs.text.weight` | A font weight, 100 to 900 | 400 | 400 | Weight of these names; 400 is regular, 600 semibold. |
| `folder_tabs.mark` | One of: line, pill | line | pill | The open folder in the strip: a line under it, or a pill in the accent behind it. |
| `folder_tabs.mark.width` | One of: tab, label | tab | tab | The line is as wide as the folder with its picture and counter, or as its name. |
| `folder_tabs.mark.height` | A number, 1 to 6 | 2 | 2 | Height of the line. |
| `folder_tabs.mark.corner` | A number, 0 to 3, or auto or round | 0 | 0 | Ends of the line; round makes them half circles. |
| `folder_counter.height` | A number, 12 to 24 | 16 | 16 | Height of the unread counter on a folder, in the column and in the strip, and its least width. |
| `folder_counter.side_padding` | A number, 0 to 10 | 4 | 4 | Space left and right of the number in that counter. |
| `folder_counter.text.size` | A number, 8 to 16 | 10 | 10 | Size of the number. |
| `folder_counter.text.weight` | A font weight, 100 to 900 | 600 | 600 | Weight of the number. |
| `composer.height` | A number, 32 to 80 | 56, compact 40 | 56, compact 40 | Height of the message field's bar while the message has one line, without the line above it. |
| `composer.gap` | A number, 0 to 24 | 8, compact 4 | 8, compact 4 | Space between the message field and the buttons beside it. |
| `composer.side_padding` | A number, 0 to 40 | 12 | 12 | Space left and right in the message field's bar. |
| `composer.button.width` | A number, 24 to 56 | 32 | 32 | Width of each button beside the message field. |
| `composer.button.press_area` | A number, 24 to 56 | 32 | 32 | The square in such a button that lights under the pointer and takes the click; for Send it is the size of the circle. |
| `composer.button.corner` | A number, 0 to 28, or auto or round | auto | auto | Corners of that square; auto is the theme's, round makes it a circle. Send and the microphone are always round. |
| `composer.emoji.place` | One of: first, last | first | first | The emoji button stands before the message field, or after it beside Send. |
| `composer.format.button` | One of: shown, hidden | shown | shown | The Aa button with the text formats. Without it they are in the field's own menu under Formatting and on the keyboard. |
| `composer.send.shape` | One of: circle, picture | circle | circle | Send as a picture on a filled circle, or as the picture alone in the accent. |
| `composer_bar.height` | A number, 46 to 80, or auto | auto | auto | Height of the bar over the message field for a reply, an edit or a forward; auto fits its text. With a height the options of a forward are in a menu on that bar. In Compact it is auto unless the file has a value for Compact. |
| `channel_bar.height` | A number, 32 to 80 | 52, compact 36 | 52, compact 36 | Height of a channel's bar with Mute in place of the message field, with the line above it. The bar with Join has the same height. |
| `bottom_bar.height` | A number, 36 to 80, or auto | auto | auto | Height of the bar with Start, Join, Unblock or Restart in place of the message field, with the line above it; auto is the button with 12 around it. In Compact it is auto unless the file has a value for Compact. |
| `bottom_bar.action` | One of: button, bar | button | button | The bars with Join, Start, Unblock and the like hold a button, or are one from edge to edge. |
| `message.gap` | A number, 0 to 24 | 4, compact 0 | 4, compact 0 | Space under each message. |
| `message.run_gap` | A number, 0 to 40 | 8, compact 4 | 8, compact 4 | Extra space above the first message of another sender. |
| `message.vertical_padding` | A number, 0 to 12 | 2 | 2 | Space above and below each bubble in its row. Two bubbles are twice this and `message.gap` apart. |
| `message.side_margin` | A number, 4 to 24 | 12 | 12 | From the edge of the chat to the bubbles, or to the pictures beside them. |
| `message.text.size` | A number, 12 to 20 | 14 | 14 | Size of the messages' text while Message text size in Settings is 14; other sizes there make it larger or smaller by as much. |
| `message.text.line_height` | A number, 14 to 40, or auto | auto | auto | Height of one line of the messages' text at that size; auto is 1.4 times the size. |
| `message.name.text.size` | A number, 10 to 20 | 13.02 | 13.02 | Size of the sender's name in a bubble. It follows Message text size in Settings as the text does. |
| `message.name.text.weight` | A font weight, 100 to 900 | 600 | 600 | Weight of the sender's name; 400 is regular, 600 semibold, 700 bold. |
| `message.time.text.size` | A number, 10 to 16 | 12 | 12 | Size of the time in a bubble and of what stands beside it. |
| `message.time.color` | One of: quiet, text, accent, green | quiet | quiet | Color of the time in a bubble and of what stands beside it. Where a color of the theme could not be read on a bubble it is made darker or lighter. |
| `message.checks.color` | One of: quiet, text, accent, green | quiet | quiet | Color of the checks that say a message was sent and read; quiet is the time's own. |
| `message.media.time` | One of: on_picture, beside | on_picture | on_picture | The time of a photo, video or sticker without a bubble: on it, or beside it. |
| `message.media.reactions` | One of: under, on_picture | under | under | The reactions to a photo or video: under it, or on it where there is room. |
| `message.album.edge` | One of: padded, to_edge | padded | padded | An album under a reply or a forward: inside the bubble's paddings, or from edge to edge. |
| `message.code.fill` | One of: filled, none | filled | filled | Code in a message, on a fill of its own or on the bubble. |
| `message.link_preview.fill` | One of: own, bubble | own | own | What is behind a link's preview: one color for all, or a tint of the bubble. |
| `bubble.side_padding` | A number, 4 to 24 | 13 | 13 | From the bubble's edge to its text, left and right. |
| `bubble.vertical_padding` | A number, 3 to 20 | 9 | 9 | From the bubble's edge to its text, above and below. |
| `bubble.corner` | A number, 0 to 30, or auto or round | auto | auto | Corners of a bubble; auto is the theme's, round is half the height of a bubble with one line. The paddings grow so that text stays inside a number or round, but not for auto. |
| `bubble.small_corner` | A number, 0 to 30, or auto or round | 5 | 5 | The small corners, on the side the bubble hangs on. |
| `bubble.small_corner.where` | One of: always_below, where_joined | always_below | always_below | Which corners are small: the lower one always and the upper one where a bubble joins the one above, or both only where bubbles join. |
| `bubble.tail` | One of: none, last_in_run | none | none | A tail outside the last bubble of a run, at the sender's side. Pictures and stickers without a bubble have none. |
| `bubble.tail.width` | A number, 2 to 16 | 6 | 6 | How far the tail reaches out of the bubble. |
| `bubble.tail.height` | A number, 4 to 20 | 10 | 10 | Height of the tail. |
| `reply.line.width` | A number, 1 to 6 | 2 | 2 | Width of the line at the left of a reply's strip. |
| `reply.corner` | A number, 0 to 24, or auto or round | 6 | 6 | Corners of a reply's strip; auto is the theme's, round makes its ends half circles. |
| `reply.padding` | One number for every side or four (top right bottom left), each 0 to 24 | 4 8 4 10 | 4 8 4 10 | From the edge of a reply's strip to its text; the line at its left counts. |
| `reply.text.size` | A number, 10 to 18 | 14 | 14 | Size of the name and the text in a reply's strip. |
| `bubble.shadow` | One of: none, soft | none | none | Under a message bubble: nothing, or a soft line below it. High contrast has none. |
| `bubble.shadow.size` | A number, 1 to 6 | 2 | 2 | How far that line reaches below the bubble. |
| `bubble.shadow.strength` | A factor, 0.05 to 0.5 | 0.2 | 0.2 | How dark it is: 0.05 can hardly be seen, 0.5 is strong. |
| `menu.corner` | A number, 0 to 24, or auto or round | auto | 16 | Corners of the menus of messages, chats and links; auto is the theme's, round is the largest corner a file can write. |
| `menu.side_padding` | A number, 0 to 16 | 4 | 4 | Space left and right of a menu's rows; at 0 they run from edge to edge. |
| `menu.vertical_padding` | A number, 0 to 24 | 4 | 4 | Space above the first and below the last row of a menu. |
| `menu.row.height` | A number, 24 to 56, or auto | auto | auto | Height of a menu's row; auto is its text with 6 above and below. A row with more lines is higher. |
| `menu.row.corner` | A number, 0 to 24, or auto or round | auto | auto | Corners of a row's fill under the pointer; auto fits the menu's corners. |
| `menu.row.text.size` | A number, 10 to 18 | 14 | 14 | Size of a row's text. |
| `menu.row.icon.left` | A number, 4 to 40 | 16 | 16 | From the menu's edge to a row's icon. |
| `menu.row.text.left` | A number, 24 to 90 | 44 | 44 | From the menu's edge to a row's text. |
| `menu.divider.gap` | A number, 0 to 16 | 4 | 4 | Space above and below a dividing line. |
| `menu.opening` | One of: rise, pop, at_once | rise | pop | How the menus of messages, chats and links open, and the lists of choices: rising a little, growing out of their corner, or at once. |
| `menu.new_window.line` | One of: shown, hidden | hidden | hidden | A line under Open in new window in a chat's menu. |
| `font.family` | The name of an installed font in quotes | "" | "" | The font of the whole interface, by its name in quotes: one that is installed, or "Open Sans", which Quill brings along. "" is Quill's usual one. A font chosen in Settings wins. |
| `icon.set` | One of: outlined, filled | outlined | outlined | The icons: Quill's usual ones, drawn in lines, or filled ones. Each means the same in both and is as large. |
| `press.effect` | One of: fill, ripple | fill | fill | What a press on a button, a chat or a row of a menu shows: a fill, or a wave that starts at the pointer. |
| `motion.length` | A factor, 0.5 to 2 | 1 | 1 | How long short movements take, against the usual: 0.5 is half as long, 2 twice. Menus, bars, buttons that come and go, new messages. |
| `button.corner` | A number, 0 to 24, or auto or round | auto | auto | Corners of buttons; auto is the theme's, round is half the height. Buttons in the bars around a chat have their own. |
| `button.height` | A number, 24 to 48 | 32 | 32 | Height of a button with a text, in dialogs and Settings. Small ones keep theirs. |
| `button.side_padding` | A number, 4 to 20 | 10 | 10 | Space left and right of that text. At the foot of a narrow dialog it is less. |
| `button.text.size` | A number, 10 to 16 | 14 | 14 | Size of that text. |
| `button.text.weight` | A font weight, 100 to 900 | 400 | 400 | Weight of the text of buttons; 400 is regular, 600 semibold. |
| `field.corner` | A number, 0 to 24, or auto or round | auto | auto | Corners of fields with one line; auto is the theme's, round is half the height. Search fields have their own, `search.corner`; no value is the message field's own, though in Floating the card it stands in follows `card.corner`. |
| `field.height` | A number, 24 to 48 | 32 | 32 | Height of these fields. |
| `field.side_padding` | A number, 4 to 24 | 10 | 10 | Space left and right of the text in them. |
| `switch.width` | A number, 28 to 52 | 36 | 36 | Width of a switch. |
| `switch.height` | A number, 16 to 28 | 20 | 20 | Height of a switch. |
| `check.size` | A number, 14 to 24 | 16 | 16 | The square of a check mark. |
| `check.corner` | A number, 0 to 8, or auto | auto | auto | Corners of that square; auto is the theme's, at most 4. |
| `radio.size` | A number, 14 to 24 | 16 | 16 | The circle of a radio button. |
| `slider.track.height` | A number, 2 to 12 | 6 | 6 | Height of a slider's line. |
| `slider.thumb.size` | A number, 12 to 28 | 16 | 16 | The knob of a slider. |
| `dialog.corner` | A number, 0 to 36, or auto | auto | auto | Corners of dialogs; auto is the theme's in Classic and the cards' in Floating. |
| `dialog.padding` | A number, 8 to 24 | 16 | 16 | Space between a dialog's edge and what is in it. |
| `dialog.title.text.size` | A number, 12 to 22 | 16 | 16 | Size of a dialog's title. |
| `dialog.title.text.weight` | A font weight, 100 to 900 | 600 | 600 | Weight of a dialog's title. |
| `dialog.buttons` | One of: filled, text | filled | filled | The buttons at the foot of a dialog: with a fill, or words alone. With high contrast they keep the fill. |
| `tooltip.corner` | A number, 0 to 16, or auto | auto | auto | Corners of the note that names what is under the pointer; auto is the theme's. |
| `tooltip.side_padding` | A number, 2 to 20 | 8 | 8 | Space left and right in that note. |
| `tooltip.vertical_padding` | A number, 0 to 12 | 2 | 2 | Space above and below its text. |
| `tooltip.text.size` | A number, 10 to 18 | 14 | 14 | Size of its text. |
| `scrollbar.width` | A number, 2 to 14 | 6 | 6 | Width of the bar that shows how far a list is scrolled. Under the pointer it is 2 wider. |
| `scrollbar.inset` | A number, 0 to 8 | 4 | 4 | Space between that bar and the edge. |
| `scrollbar.corner` | A number, 0 to 8, or auto or round | auto | auto | Ends of that bar; auto is the theme's. |
| `dropdown.corner` | A number, 0 to 24, or auto | auto | auto | Corners of the menus a button opens, such as the one beside the message field; auto is the theme's in Classic and 16 in Floating. The menus of chats and messages are `menu`. |
| `dropdown.padding` | A number, 0 to 16 | 4 | 4 | Space between the edge of such a menu and its rows. |
| `dropdown.row.height` | A number, 24 to 56 | 26 | 26 | Height of its rows. |
| `dropdown.row.corner` | A number, 0 to 24, or auto | auto | auto | Corners of a row under the pointer; auto fits the menu's. |
| `dropdown.row.text.size` | A number, 10 to 18 | 14 | 14 | Size of the text in its rows. |
| `search.height` | A number, 24 to 56 | 40, compact 24 | 44, compact 24 | Height of the search field over the chat list. |
| `search.corner` | A number, 0 to 36, or auto or round | auto | round | Corners of the search fields over the chat list, in a chat, in Settings, and over forwards, emoji and stickers; auto is the theme's, round makes the ends half circles. The field in Contacts keeps the theme's. |
| `search.fill` | One of: outlined, filled | outlined | outlined | The look of the same search fields: a line around it, or a neutral fill without a line until it has the focus. High contrast keeps the line. |
| `search_result.photo` | A number, 24 to 64 | 40, compact 32 | 40, compact 32 | The picture of a search result. |
| `search_result.vertical_padding` | A number, 0 to 16 | 6, compact 2 | 6, compact 2 | Space above and below in a search result. |
| `search_result.gap` | A number, 0 to 16 | 4, compact 0 | 4, compact 0 | Space between search results. |
| `frequent_contact.photo` | A number, 24 to 64 | 46, compact 32 | 46, compact 32 | The picture of a frequent contact in the empty search. |
| `card.margin` | A number, 4 to 32 | not used | 16 | Space around the cards. |
| `card.gap` | A number, 0 to 24 | not used | 8 | Space between bars that float one over another. |
| `card.corner` | A factor, 0 to 6 | not used | 4 | Roundness of cards and bars, in multiples of the theme's own corner. |
<!-- values end -->
