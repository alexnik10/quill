//! The `@` suggestions above the message field: group members, and the
//! recent inline bots over a lone "@".
#![deny(clippy::indexing_slicing)]

use super::*;

impl QuillApp {
    /// The composer's `@` suggestions as `(user_id, name, username)`:
    /// group members matching the `@query` being typed.
    pub(in crate::ui) fn mention_menu_items(
        &self,
        cx: &Context<Self>,
    ) -> Vec<(i64, String, String)> {
        let text = self.composer.read(cx).value().to_string();
        let Some((_, typed)) = self.mention_trigger(cx) else {
            return Vec::new();
        };
        if self.chat_ui.mention_dismissed.as_deref() == Some(text.as_str()) {
            return Vec::new();
        }
        let Some(session) = self.session() else {
            return Vec::new();
        };
        // A lone "@" in an empty message offers the recent inline bots
        // first (tdesktop `FieldAutocomplete`, `getRecentInlineBots`).
        let mut items: Vec<(i64, String, String)> = Vec::new();
        if text.trim() == "@" {
            items.extend(
                session
                    .recent_inline_bots()
                    .iter()
                    .filter_map(|id| session.user(*id))
                    .filter(|user| !user.username.is_empty())
                    .map(|user| (user.id, user.display_name(), user.username.clone())),
            );
        }
        if let Some(search) = session
            .messages
            .mention_search
            .as_ref()
            .filter(|search| Some(search.chat_id) == session.open_chat_id())
        {
            // The answer for what is typed is the server's to judge; rows
            // still shown from an earlier query must match it here
            // (tdesktop filters its members as the name grows).
            let current = search.query == typed
                && matches!(search.members, quill::state::fetch::Fetch::Ready(_));
            let wanted = typed.to_lowercase();
            for user in search.user_ids().iter().filter_map(|id| session.user(*id)) {
                let matches = current
                    || user.username.to_lowercase().starts_with(&wanted)
                    || user
                        .display_name()
                        .to_lowercase()
                        .split_whitespace()
                        .any(|word| word.starts_with(&wanted));
                if matches && !items.iter().any(|(id, _, _)| *id == user.id) {
                    items.push((user.id, user.display_name(), user.username.clone()));
                }
            }
        }
        items.truncate(8);
        items
    }

    /// The `@name` token before the caret: its byte range and the name
    /// typed after the `@`. Not over a selection.
    pub(in crate::ui) fn mention_trigger(
        &self,
        cx: &App,
    ) -> Option<(std::ops::Range<usize>, String)> {
        let input = self.composer.read(cx);
        let caret = input.selected_range();
        if !caret.is_empty() {
            return None;
        }
        let text = input.value();
        let token = quill::composer::mention_trigger(&text, caret.start)?;
        Some((token.range, token.query.to_string()))
    }

    /// Track the `@query` before the caret: search the open group's
    /// members for it, or drop the suggestions when there is none.
    pub(in crate::ui) fn sync_mention_menu(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value();
        let query = self.mention_trigger(cx).map(|(_, query)| query);
        if self
            .chat_ui
            .mention_dismissed
            .as_ref()
            .is_some_and(|held| *held != text)
        {
            self.chat_ui.mention_dismissed = None;
        }
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let before = live
            .driver
            .session
            .messages
            .mention_search
            .as_ref()
            .map(|s| s.query.clone());
        let _ = live.driver.search_mentions(query.as_deref());
        if text.trim() == "@" {
            let _ = live.driver.maybe_fetch_recent_inline_bots();
        }
        if before != query {
            self.composer_ui.mention_selected = 0;
            cx.notify();
        }
    }

    /// Esc: close the list and keep it closed while the field holds this
    /// text. A blur only closes it: the input also blurs when another app
    /// comes to the front.
    pub(in crate::ui) fn dismiss_mention_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let text = self.composer.read(cx).value();
        let showing = self.close_mention_menu(cx);
        if showing {
            self.chat_ui.mention_dismissed = Some(text);
        }
        showing
    }

    /// Drop the suggestions. True when they were showing.
    pub(in crate::ui) fn close_mention_menu(&mut self, cx: &mut Context<Self>) -> bool {
        let showing = !self.mention_menu_items(cx).is_empty();
        if let Some(live) = self.live.as_mut() {
            live.driver.end_mention_search();
        }
        if showing {
            cx.notify();
        }
        showing
    }

    /// Up/Down through the suggestions (wrapping). True when consumed.
    pub(in crate::ui) fn step_mention_menu(&mut self, delta: i32, cx: &mut Context<Self>) -> bool {
        let rows = self.mention_menu_items(cx).len();
        if rows == 0 {
            return false;
        }
        self.composer_ui.mention_selected =
            (self.composer_ui.mention_selected as i32 + delta).rem_euclid(rows as i32) as usize;
        cx.notify();
        true
    }

    /// Enter / Tab: complete the highlighted suggestion. True when consumed.
    pub(in crate::ui) fn pick_mention_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let items = self.mention_menu_items(cx);
        if items.is_empty() {
            return false;
        }
        let index = self.composer_ui.mention_selected.min(items.len() - 1);
        self.pick_mention_index(index, window, cx);
        true
    }

    pub(in crate::ui) fn pick_mention_index(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((user_id, name, username)) = self.mention_menu_items(cx).into_iter().nth(index)
        else {
            return;
        };
        // A user without a username becomes a mention tag over their first
        // name (codex:composer-input), sent as a mention-name entity.
        let first = self
            .session()
            .and_then(|s| s.user(user_id))
            .map(|user| user.first_name.clone())
            .unwrap_or_default();
        let shown = super::composer_field::mention_name(&first, &name);
        self.insert_composer_mention(user_id, &shown, &username, window, cx);
        self.composer
            .update(cx, |input, cx| input.focus(window, cx));
        if let Some(live) = self.live.as_mut() {
            live.driver.end_mention_search();
        }
        let completed = self.composer.read(cx).value().to_string();
        self.sync_composer_typing(&completed);
        self.composer_ui.mention_selected = 0;
        cx.notify();
    }
}
