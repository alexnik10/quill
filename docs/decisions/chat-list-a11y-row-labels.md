# Flat screen-reader labels for chat, archive, and community rows (2026-12-18)

## Why these changes are needed

Chat-list rows previously emitted minimal `"Title — preview"` labels that
omitted chat type, verification/premium identity, online status, active video
calls, pinned state, unread/mention/reaction counts, effective mute status,
forum topic state, delivery receipts, and readable dates, while leaking secret
chat previews into `aria_label`. Meanwhile, `archive-bar` lacked its
`redact::ARCHIVE` tag, `community-mode-clear` announced its raw `"✕"` glyph,
and several non-roled inner badges carried dead `.aria_label(...)` calls.

## Changes

### 1. Readable audio date/time formatter (`src/local_time.rs`)

- Added `format_date_audio_civil(&CivilTime, &CivilTime) -> String`,
  `format_date_audio(unix_secs: i64, now_unix_secs: i64) -> String`, and
  `list_audio_stamp(date: i32) -> Option<String>`.
- Reuses 100% existing `lng_*` keys (`lng_mediaview_today`,
  `lng_mediaview_yesterday`, `lng_mediaview_date_time`, `lng_month_day`,
  `lng_month_day_year`, `lng_month_day1..12`) and `hhmm` (`ClockStyle::current()`),
  so Telegram/TDLib translates every supported language with zero new keys.
- Resolves local civil offsets separately for each instant to preserve
  yesterday/today boundaries across DST transitions and returns `""` / `None`
  for non-positive timestamps.

### 2. Core row label formatter (`src/chat_row_a11y.rs`)

- Added a pure, UI-free `--no-default-features` module (`pub mod chat_row_a11y;`
  in `src/lib.rs`, mirroring `src/message_a11y.rs`) with
  `#![deny(clippy::indexing_slicing)]`.
- Implemented `IdentityBadge::resolve` in Unigram priority
  (`FAKE > SCAM > Premium > Verified`) instead of reusing visual
  `peer_badge::TitleBadge`, and masked `is_premium` to private/secret users so
  channel emoji statuses are not announced as `"Premium account"`.
- Implemented `format_chat_row_label(&ChatRowA11yInput)` following Unigram's
  exact 9-segment order:
  1. Secret chat (`"Secret chat. "` period separator) / promotion label
  2. Kind (`bot` / `Channel` / `Forum` via `chat.is_forum_chat()` / `Group`),
     title (`"Saved Messages"` when `saved`), identity badge (omitted on Saved
     Messages), `Online` (for private and secret non-bot peers) / `Video chat active`
  3. `Pinned` (checking `archive_is_pinned()` when inside the Archive list)
  4. Mutually exclusive unread (`{count} unread topic(s)` > `{count} new message(s)`
     > `Marked as unread`)
  5. Unread mentions (`{count} mention(s)`)
  6. Unread reactions (singular `"New reaction"`)
  7. `Muted` from `ChatRowInput.muted` (`Session::effective_muted`, never raw
     `chat.is_muted()`)
  8. Mutually exclusive preview (promo announcement, unsupported gate, live
     activity, draft with colon-free empty variants, secret-chat privacy
     omission, forum `Loading`/`Failed`/`No topics` states, `"History cleared"`,
     or active forum `"Topic {topic}, "` + localized sender + media-enriched
     message summary without `"Photo, Photo"` duplication)
  9. Delivery status and readable audio date/time (`Sending` without date,
     `Failed to send, {date}`, `Read {date}` / `Seen`, `Sent {date}`,
     `Received {date}`), suppressed whenever draft, activity, promotion,
     unsupported gate, or empty chat is shown.
- Implemented `format_archive_row_label` and `format_community_row_label`.

### 3. Localization (`lang/en/chatlist.strings` and dead-key pruning)

- Added all 20 new `qll_chatlist_a11y_*` base keys (using CLDR `#one`/`#other`
  plurals, `{tag}` placeholders, and Unicode `…`) exclusively to
  `lang/en/chatlist.strings`, adding zero new translations to language overlays.
- Reused `qll_chatlist_marked_as_unread_2` and `qll_chatlist_failed_to_send`
  inside `src/chat_row_a11y.rs` so all four existing translations stay active.
- Pruned only the two obsolete non-plural keys (`qll_chatlist_unread_chats` and
  `qll_chatlist_unread_chats_2`, replaced by CLDR `PluralKey`
  `qll_chatlist_a11y_unread_chats`) from `lang/{en,it,ru,zh-hans,zh-hant}/chatlist.strings`
  (matching upstream precedent `7d187e1e2d`) so both `scripts/check-lang.py`
  (`unused_keys`) and `lang::tests::overlays_match_english` pass cleanly.

### 4. UI integration, dead badge cleanup, and `archive-bar` tag

- Exposed `Session::chat_badge_inputs` as `pub` in-place in
  `src/state/session_chat_caps.rs` (0 added lines).
- Added explicit unanimated `online` (`Private | Secret`), `is_bot`, and
  `identity` fields to `ChatRowInput` (`src/ui/chat_row/row_input.rs`,
  `folder_tag_context.rs`), keeping visual `fx.online` and `chat_peer_online`
  invariant.
- Extracted `src/ui/chat_row/a11y.rs` so `src/ui/chat_row/mod.rs` stays well
  below the 1,000-line limit while keeping `Role::Button`, `.a11y_tag`,
  `.test_support()`, and `.aria_selected`.
- Wired `format_archive_row_label` into `archive-row` and `archive-bar`
  (`src/ui/archive_row.rs`) and added the missing `.a11y_tag(redact::ARCHIVE)`
  to `archive-bar`.
- Wired `format_community_row_label` into `community-row`
  (`src/ui/communities/row.rs`) and added `.accessibility_label(tr(keys::Q_CHATLIST_SHOW_ALL_CHATS))`
  to `community-mode-clear` (`src/ui/chat_list/mod.rs`), where M1's tooltip
  deduplication suppresses duplicate `aria_description`.
- Removed dead `.aria_label(...)` calls from non-roled inner badges
  (`row-send-failed`, `unread-pill`, `archive-unread`, `community-unread`,
  `folder-badge`), preserving `.id(...)` and `.test_support()` on `unread-pill`.

## Considered and deliberately left out

- Switching chat/archive/community rows from `Role::Button` to
  `Role::ListBoxOption` / `Role::CheckBox` (deferred to `chat-list-a11y-focus-nav`,
  when `#chat-rows` becomes `Role::ListBox` / `Role::List`).
- Announcing story rings or folder-tag chips inside chat-row labels (excluded
  per Unigram and spec §3.1 to keep row reading concise).
- Reading last-message previews on secret chats (omitted for privacy).
- Translating new `qll_chatlist_a11y_*` keys into non-English overlay files
  (deferred outside this English-source PR stack).

## Follow-up

Stacked branches `chat-list-a11y-focus-nav`, `chat-list-a11y-folders-stories`,
and `chat-list-a11y-search-combobox` build on `quill::chat_row_a11y` and
`quill::local_time::format_date_audio`.

## Tests

- `src/local_time.rs` (`local_time::tests`): today, yesterday, same-year,
  prior-year, year rollover, future dates, zero/negative timestamps, DST offset
  shift, and 12-hour clock (`cargo test --no-default-features --locked --lib local_time::tests`).
- `src/chat_row_a11y_tests.rs` (`chat_row_a11y::tests`): identity badge
  priority, full 9-segment group, media caption deduplication, secret chat
  privacy and period separator, drafts suppressing status/date, Saved Messages,
  bot/channel/video-chat/archive-pinned, forum topics and empty/loading/failed
  states, outgoing delivery statuses, activity, promotion, empty chat, archive
  rows, and community rows (`cargo test --no-default-features --locked --lib chat_row_a11y::tests`).
- `src/ui/chat_row/a11y_tests.rs` (`chat_row::a11y_tests`): headless GPUI
  AccessKit tree checks across scope-muted channel, secret chat, draft chat,
  9-segment group, Saved Messages, expanded/collapsed archive rows, collapsed
  community row + `community-mode-clear` tooltip dedup, and forum rows with no
  dead inner badge nodes (`cargo test --features demo-capture --locked --bin quill -- chat_row::a11y_tests`).
