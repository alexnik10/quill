# Flat screen-reader labels for chat, archive, and community rows (2026-12-18)

## Why these changes are needed

Chat-list rows previously emitted minimal `"Title — preview"` labels that
omitted chat type, verification/premium badges, online status, active video
calls, pinned state, unread/mention/reaction state, effective mute status,
forum topic state, delivery receipts, and readable dates. Meanwhile,
`archive-bar` lacked its `redact::ARCHIVE` tag, `community-mode-clear`
announced its raw `"✕"` glyph, and several non-roled inner badges carried dead
`.aria_label(...)` calls.

## Decisions

- **Readable audio timestamps (`src/local_time.rs`).** Reuse existing `lng_*`
  keys and `ClockStyle::current()` so dates localize across languages with no
  new translation keys, resolving each instant's local UTC offset separately
  for DST safety.
- **9-segment flat label order (`src/chat_row_a11y.rs`).** Follow Unigram's
  general order (secret/promo, kind + title + badge + online/call, pinned,
  unread, mentions, reactions, effective mute, preview, delivery status +
  readable date) because it surfaces identity and status before content and
  timestamps when users arrow rapidly through the list.
- **Match Quill's visual badge, reaction, online, and empty-chat semantics.**
  - Reuse visual `peer_badge::TitleBadge` (`Scam > Fake > Verified >
    EmojiStatus / PremiumStar`) directly. Channel emoji statuses are not
    announced as `"Premium account"`.
  - Keep unread reactions as a count-free `"New reaction"` indicator, matching
    Quill's visual heart icon (`reaction_badge`).
  - Announce secret-chat last-message previews, matching Quill's visual rows
    (`ChatSummary::sidebar_line`). Empty secret chats omit `"No messages yet"`
    because `"Secret chat."` already leads the label.
  - Reuse `Session::chat_peer_online` directly so secret chats do not announce
    `"Online"` without a visible dot.
  - Share `ChatSummary::unread_indicator` and `ChatSummary::is_pinned_in` so
    forums only count unread topics, single-unread chats with mentions defer to
    the `@` mention badge, and empty non-secret chats announce `"No messages yet"`.
- **English-only new keys + dead-key pruning.** Add `qll_chatlist_a11y_*` keys
  only to `lang/en/chatlist.strings` (reusing existing `lng_contacts_loading`,
  `lng_filters_no_chats`, `qll_chatlist_marked_as_unread_2`, and
  `qll_chatlist_failed_to_send`) and remove obsolete
  `qll_chatlist_unread_chats{,_2}` across overlays so `check-lang.py` and
  `overlays_match_english` pass.
- **Keep `Role::Button` and preserve dead-badge DOM hooks.** Remove dead
  `.aria_label(...)` calls from non-roled inner badges while preserving `.id(...)`
  and `.test_support()`; add missing `redact::ARCHIVE` on `archive-bar` and an
  accessible label on `community-mode-clear`.

## Deliberately left out

- Switching rows from `Role::Button` to `Role::ListBoxOption` /
  `Role::CheckBox` and deduplicating button tooltip descriptions (deferred to
  `chat-list-a11y-focus-nav`).
- Story rings and folder-tag chips inside row labels (kept concise).
- Non-English overlay translations for the new `qll_chatlist_a11y_*` keys.
- Gating label construction on active accessibility tree and deduplicating
  media fallback strings with `MessageContent::preview`.
