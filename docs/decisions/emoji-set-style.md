# Emoji set style picker

Parity item `emoji-set-style`, marked blocked in `docs/decisions/
codex-emoji-set-style.md` ("needs bitmap-sprite emoji glyphs in GPUI text
layout"). Architecture pass 2026-10-14: the blocker is gone, because Quill
now draws custom emoji as inline images over an invisible placeholder
glyph in the same `StyledText` paragraph (`src/ui/selectable_text.rs`
`InlineEmoji`, `EMOJI_PLACEHOLDER`; `src/ui/message_text/
rich_text_reserving.rs` `inline_paragraph`). Standard emoji can use the
same path. Copy to `docs/decisions/emoji-set-style.md` on the build
branch; fill in "How verified".

## What tdesktop does

- Settings → Chat Settings → "Choose emoji set" (`lng_emoji_manage_sets`,
  `chat_helpers/emoji_sets_manager.cpp` `ManageSetsBox`): four rows with a
  preview strip of six emoji each: "Mac" (built in, id 0), "Android"
  (7.9 MB), "Twemoji" (6.1 MB), "JoyPixels" (7.8 MB). Row state text:
  "Download {size}" → "{percent}, {progress}" while loading → "Downloaded"
  → "Current set" (`lng_emoji_set_*`). Clicking a downloaded set switches
  immediately; every emoji in the app re-renders from the sprites.
- A set is a zip (`storage/storage_cloud_blob.cpp` `UnpackBlob`) holding
  `config.json` and `emoji_N.webp` sprite sheets (`lib_ui/ui/
  emoji_config.cpp` `LoadSprites`, `SetIsReady`), fetched over MTProto
  from the `@tdhbcfiles` channel posts 3223–3225 with a dedicated loader.
  The emoji → (sheet, cell) index is tdesktop's generated emoji table.

## Decisions

1. **Quill ships its own sprite packs**, built by a script in `quill-tools/
   emoji-sets/` from openly licensed art and published as release assets of
   `shinycake/quill` (`emoji-set-<name>-<version>.zip`): "Noto" (Google Noto
   Color Emoji, Apache-2.0; tdesktop calls it "Android") and "Twemoji"
   (CC-BY 4.0, attribution in `THIRD_PARTY.md` and in the box's
   footnote). Each zip's `LICENSE.txt` carries the full license text
   (Apache-2.0 plus the region-flags notice, or CC-BY 4.0) and says what
   Quill changed (resized, recompressed, packed into sheets), as Apache-2.0
   §4 and CC-BY 4.0 §3 require. JoyPixels is not free for redistribution and is left out
   (documented deviation). The system set stays the default and is named
   after the platform: "Apple" on macOS, "Segoe" on Windows, "System" on
   Linux. Fetching tdesktop's blobs from `@tdhbcfiles` is not used: the post
   ids are tdesktop's private update infrastructure and the index order
   inside them is tdesktop's GPL table.
2. **Pack format** (ours, versioned in `config.json`): `{ "version": 1,
   "cell": 72, "columns": 32, "sheets": N, "unicode": "17.0", "index":
   { "<emoji without FE0F>": [sheet, cell] } }` plus `emoji_1.webp` …
   `emoji_N.webp` (lossless WebP, 32×32 cells of 72 px, ≈ 6 MB per set).
   The index is keyed by the emoji string from Quill's own catalog
   (`assets/emoji/emoji-17.tsv`, Unicode data license), so no tdesktop
   order is needed. Skin-tone and ZWJ sequences are entries of their own;
   a missing entry falls back to the system glyph.
3. **Rendering** reuses `InlineEmoji`: when a non-system set is active,
   text runs are split at emoji grapheme boundaries (the same segmenter as
   `emoji_catalog::big_emoji_count`, `unicode-segmentation`) and each
   emoji becomes an `EMOJI_PLACEHOLDER` with an `InlineEmojiVisual::Sprite
   { sheet, cell }` painted from the sheet texture (one `RenderImage` per
   sheet, cached in the image budget as an app-wide entry; the cell is a
   sub-rect through `img(..).object_fit(..)` is not enough, so paint the
   sheet with a content mask over the cell box, as the layered custom
   emoji clip already does). Copy and selection keep the real characters
   (`with_emoji_fallbacks` already maps placeholders back).

## Coverage

Where sprites show, in this order of implementation:

1. Message text and captions, reply quotes, link-preview text
   (`message_text/`), reactions (`ui/reactions.rs`), chat-list last message
   and titles (`ui/chat_row/`), the emoji panel (`ui/media_panel/` emoji
   tab, where it also serves as the set preview), big-emoji messages
   (scaled cell, same as custom emoji "large" path).
2. The composer: the kit `Input`/rich input renders glyphs itself and has
   no inline-image hook (`src/rich/input.rs` treats custom emoji as plain
   text today). The composer keeps system emoji. This is a documented
   deviation; it also matches what the composer already does for custom
   emoji.
3. Titles in dialogs, toasts and settings stay system glyphs (tdesktop
   replaces them too; low value, documented).

(2 and 3 were the first build. Both ended with #1758, see "Every other text".)

## Design for Quill

### Core (`src/emoji_sets_style/`, lib crate; each file < 1000 lines)

- `catalog.rs`: `EmojiSetId { System, Noto, Twemoji }`, display names per
  platform, sizes, download URL = `https://github.com/shinycake/quill/
  releases/download/emoji-sets-v1/emoji-set-<name>.zip` (pinned tag
  constant like `spell_catalog::CATALOG_REV`), SHA-256 per pack (constants
  checked after download; a mismatch deletes the file).
- `pack.rs`: `SpritePack { cell, columns, sheets, index: HashMap<Box<str>,
  (u8, u16)> }` parsed from `config.json` (serde, `deny_unknown_fields`
  off, version check), `lookup(grapheme) -> Option<(sheet, cell)>` that
  strips `\u{fe0f}`; zip unpack with the `zip` crate (already in the lock
  through other deps? if not, add `zip` with default features off,
  deflate only) into `<app data>/emoji-sets/<name>/`, path-traversal
  guard like tdesktop's `cleanPath` check; `is_ready(name)`.
- `state.rs`: `EmojiStyleState { current: EmojiSetId, downloads:
  HashMap<EmojiSetId, DownloadState { Available(bytes) | Loading
  { done, total } | Ready | Failed(String) } }`, persisted in
  `settings::MediaPrefs` (`emoji_set: String`), loaded at startup; the
  active pack is parsed on a background thread and handed to the UI as
  `Arc<SpritePack>`.
- `download.rs`: HTTP download through the same mechanism the spell
  dictionaries use (`spell_dict.rs` warm path: `thread_guard::
  spawn_guarded` + the existing HTTPS client), with progress callbacks
  for "{percent}, {progress}"; cancel on box close like tdesktop's
  `Loader` destructor.

### UI

- `ui/emoji_style_ui.rs` (`register_dialogs!`): "Choose emoji set" box
  mirroring `ManageSetsBox` with kit components: a `Dialog`, one row per
  set with a six-emoji preview strip (😀 😂 🥰 😎 🤔 🚀 rendered from the
  set's own sprites once downloaded, system glyphs otherwise, as tdesktop
  draws its `PreviewPath` images), the state line ("Download 6.1 MB",
  "42%, 2.5 MB / 6.1 MB", "Downloaded", "Current set"), a `Progress` bar
  while loading, `IconName::Check` on the current set, Escape closes.
  Entry: Settings → Chat Settings row "Choose emoji set" next to
  "Replace emoji automatically".
- `ui/emoji_sprites.rs`: `SpriteAtlas` (one `Arc<RenderImage>` per sheet,
  decoded lazily from the WebP via the existing `image` webp feature,
  retired through `image_budget::retire_all` on set change) and
  `InlineEmojiVisual::Sprite` painting in `selectable_text.rs` (cell
  sub-rect via content mask; `EMOJI_SCALE` reused).
- Splitting plain runs into emoji runs happens once per message in the
  text-run builder (`message_text/mod.rs` run construction), guarded by
  `current != System` so the system path costs nothing.
- Set change: swap the `Arc<SpritePack>` in app state, retire old sheet
  images, `cx.refresh()`; chat-list and history caches that hold laid-out
  text are invalidated by bumping the existing text cache generation.

### Tests

- Unit: `config.json` parse + version check; `lookup` with and without
  FE0F, skin tones, ZWJ; zip unpack rejects `../` names; SHA mismatch
  deletes; run splitting at emoji graphemes (mixed text, flags, keycaps).
- Driver-free (no TDLib involved). Download tested with a local file URL
  / mocked fetch like `spell_dict` tests.
- UI: the box lists three sets with the system one current; selecting a
  ready set re-renders a demo message with `InlineEmojiVisual::Sprite`
  (assert placeholders in the laid-out text); copy of a sprite message
  yields the original characters.
- Visual: captures of the box (three states) and a chat with Twemoji,
  light and dark.

### Tooling (`quill-tools/emoji-sets/build.py`)

Reads `assets/emoji/emoji-17.tsv`, pulls Noto (`googlefonts/noto-emoji`
PNG 72 px) and Twemoji (`jdecked/twemoji` SVG → raster at 72 px with
`resvg`), writes sheets + `config.json`, prints coverage (entries missing
in the art), zips, and prints the SHA-256 for `catalog.rs`. Idan uploads
the zips to the `emoji-sets-v1` release (the design notes that the first
build is blocked on that upload; until then the box shows "Download"
failing with the real HTTP error).

## Build plan and model

One PR, Opus 5.5 medium (text-run splitting and sprite painting touch
the shared text pipeline; needs care). ~3,500 lines. Prerequisite: the
release assets exist (tooling first, in the same PR, run locally; the
upload is Idan's step).

## Deviations

- JoyPixels omitted (license); set names follow the art ("Noto" rather
  than "Android").
- Packs come from Quill's GitHub release, not Telegram's channel.
- "Install from file…" in the box (Quill-only): installs either an official
  pack zip (identified by SHA-256, for machines that can't reach GitHub
  releases) or any user-supplied sprite-pack zip into a local `Custom` slot
  (`<app data>/emoji-sets/custom/`).

## Custom local emoji packs

Users can build and load their own sprite packs through Settings → Chats →
"Choose emoji set" → "Install from file…".

- **Archive layout:** A `.zip` archive (stored or deflated, up to 32 MB)
  containing `config.json`, `emoji_0.webp` … `emoji_<sheets-1>.webp`, and an
  optional `LICENSE.txt`. Entries may sit at the archive root or inside one
  top-level folder (macOS `__MACOSX/` metadata is ignored; traversal paths
  and other filenames are skipped).
- **`config.json` schema:**
  ```json
  {
    "version": 1,
    "name": "My Emoji Pack",
    "cell": 72,
    "columns": 16,
    "rows": 16,
    "sheets": 1,
    "index": { "😀": [0, 0], "👍🏽": [0, 1] }
  }
  ```
  - `version` must be `1`.
  - `name` is optional (trimmed, control characters stripped, capped at 48
    characters; defaults to "Custom").
  - `cell` is in `16..=256`; `columns`, `rows`, and `sheets` are in `1..=64`.
  - `index` maps each emoji (without U+FE0F) to `[sheet, cell_index]`
    (row-major) and must contain at least one valid entry.
- **Validation & limits:** Unpacked files are capped at 16 MB per entry and
  64 MB total; every sheet must be a valid WebP within 4096×4096 pixels.
  The row's 2×2 preview is decoded from the pack's own `😃 😉 😔 😰` cells
  (falling back per cell to the system glyph), and a trash button on the
  custom row removes the pack and reverts to the system set if active.

## What the build changed from this design

- The row preview is tdesktop's 2×2 grid of four faces (😃 😉 😔 😰, the
  same faces as its `setN_preview.webp`), not a six-emoji strip. The
  previews of the packs are bundled PNGs (`assets/emoji/sets/`), so a set
  shows its art before it is downloaded, as in tdesktop.
- The choice is app-wide, like tdesktop's, in `<app data>/emoji-sets/current`
  rather than in the per-account `MediaPrefs`.
- A download keeps going when the box closes (tdesktop's loader is global;
  only starting another set's download replaces it).
- Sheets are 16×16 cells of 72 px (16 sheets per pack), and the atlas keeps
  one small image per emoji of a decoded sheet, so the GPU only gets what
  is painted. A sheet is decoded on first use, on the background executor;
  until then its emoji keep the system glyph.
- Memory: a decoded sheet costs about 5 MB of CPU memory (256 cells of
  72 px), and sheets stay decoded until the set changes. Everyday text
  touches two or three sheets; scrolling the whole emoji panel decodes all
  16 (about 80 MB). tdesktop also keeps its sprite sheets in memory. If
  this shows up in profiles, the next step is evicting sheets nothing drew
  for a while.
- Characters that are text by default (Unicode `Emoji_Presentation=No`:
  ©, ®, ™, ↔, ❤…) stay text unless U+FE0F follows them.
- Covered: message text and captions (with big emoji), reply strips, the
  chat-list preview line and titles, reaction chips, the reaction picker
  and quick-reaction strip, and the emoji panel. Everything else is covered
  at paint time (next section). On Windows the system glyphs include flags from Quill's flag
  font (`windows-flags.md`).
- Packs are stored zips (WebP is already compressed), so the `zip` crate
  is used without compression features.

## Every other text (#1758)

The field, header, pinned bar, folder names, dialogs, toasts and the rest
draw through GPUI's shaped lines, so the set is put in there, once, instead
of in each view. GPUI (vendored) asks the app's `TextPictures` for every
line it paints, skips the glyphs of those emoji and paints the picture
centred on the room the glyphs take
(`third_party/gpui/src/text_system/pictures.rs`).

- Shaping is untouched: widths, row heights, wrapping, truncation,
  direction, hit testing, the caret, selection, clipboard, undo, input
  methods, drafts, what is sent and screen readers are as with the system
  set. The kit input needed no change. Right-to-left lines get the set too.
- A side effect: around an emoji the field and these labels keep the system
  font's advance, a little wider than the em a sent message gives it. The
  picture is the same size (1.1 em).
- With the system set the global is not installed, so nothing changes.
- A sheet still loading leaves the system glyph, and its arrival redraws.
- `emoji_sprites::system_emoji` keeps a subtree on the system font (the set
  picker's own previews).
- Message text, the chat list, reactions and the panel still draw their own
  pictures as before. Where they keep the characters, this step draws the set
  too: emoji in code and code blocks, and right-to-left names.
- A picture is never wider than the room its glyphs take, so a narrow text
  glyph (©️ in some fonts) gets a smaller one.
- In fully transparent text (a covered spoiler) no emoji is painted, with any
  set: colour glyphs take no text colour, so the system set showed them too.

Not covered:

- What the system draws: notifications, native menus, window and taskbar
  titles.
- Pictures and files Quill writes. This includes the story editor's text,
  also while editing, since it is rasterized with cosmic-text.
- Message widgets, which have their own HTML renderer and rasterizer.
- Text painted from a bare `LineLayout` or with `paint_glyph` (no such use
  in Quill today; the kit's unused `Shimmer` is one).
- Characters that are text by default, without U+FE0F, stay text.

## How verified

- Packs: `quill-tools/emoji-sets` built both from Noto Emoji
  (googlefonts/noto-emoji `e20cbc2b`, flags from region-flags rendered with
  resvg) and Twemoji (jdecked/twemoji `b6b55fef`): 3,944 emoji each, none
  missing, 4,464,013 and 3,107,720 bytes. The ignored test
  `built_packs_match_the_catalog_and_install` (`QUILL_EMOJI_PACKS=<out>`)
  checked size, hash, unpacking and lookups of flags, keycaps, skin tones
  and ZWJ families against the real zips.
- Unit tests: catalog states and strings, saved choice, pack parsing and
  version check, unpacking (traversal names skipped, incomplete packs
  refused, old pack kept), hash mismatch, URL policy, text splitting.
- GPUI test `switching_sets_draws_emoji_from_sprites`: switching to an
  installed fixture pack saves the choice and makes message emoji pictures
  once the sheet decodes; switching back returns to the system font.
- Demo captures (`ready-emoji-sets`, `ready-emoji-set-chat`, `ready-reactions`
  with `QUILL_DEMO_EMOJI_PACKS`/`QUILL_DEMO_EMOJI_SET`) in light and dark,
  with the system font, Noto and Twemoji.
- Not verified: the real download from GitHub, because the release assets
  are not uploaded yet. Until they are, a download shows "This emoji set
  isn't available yet."; Linux and Windows were only built by CI.
