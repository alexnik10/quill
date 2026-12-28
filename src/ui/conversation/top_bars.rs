//! The header and the bars above a chat's history: one list, so the
//! stacked history and the Header slice (Floating) show the same bars in
//! the same order (docs/decisions/floating-layout.md).

use super::*;
use crate::ui::chrome::frame::ConversationFrame;

impl QuillApp {
    /// The history shows a reply thread's list (`history_body`).
    fn thread_shown(&self) -> bool {
        let Some(session) = self.session() else {
            return false;
        };
        !session.thread_unavailable()
            && session.open_chat_id().is_some_and(|id| {
                session.thread_for_chat(id).is_some_and(|thread| {
                    !matches!(thread.status, quill::state::ThreadStatus::Failed(_))
                })
            })
    }

    /// The header slice's content when the bars float: one card with the
    /// header on top and every bar over the history under it, an inset
    /// hairline apart (the player, call and capture bars first, then the
    /// chat's own). With no bars it is the header pill. It blocks clicks
    /// to the rows under it.
    #[inline(never)]
    pub(super) fn floating_bars(
        &mut self,
        mode: PaneMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (header, bars) = match mode {
            PaneMode::Ready => {
                let (header, bars) = self.history_bars(cx);
                (Some(header), bars)
            }
            PaneMode::Synthetic | PaneMode::Connecting => (None, Vec::new()),
        };
        let rows: Vec<AnyElement> = header
            .into_iter()
            .chain(self.call_rows(window, cx))
            .chain(bars)
            .collect();
        if rows.is_empty() {
            return Empty.into_any_element();
        }
        let inset = px(self.shape().header_side_padding);
        let mut card = div()
            .id("conversation-bars-card")
            .debug_selector(|| "conversation-bars-card".into())
            .test_support()
            .flex()
            .flex_col()
            .block_mouse_except_scroll()
            .map(|this| self.stack_card(this, cx))
            .map(crate::ui::chrome::frames::card_clip);
        for (ix, row) in rows.into_iter().enumerate() {
            if ix > 0 {
                card = card.child(crate::ui::chrome::bars::card_divider(inset, cx.theme()));
            }
            card = card.child(row);
        }
        card.into_any_element()
    }

    /// A reply thread's root bar and, when shown, its info card: over the
    /// thread's list, or in the header card when the bars float.
    pub(super) fn thread_bars(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let card = self.thread_info_card_slot(cx);
        self.thread_root_bar(cx).into_iter().chain(card).collect()
    }

    /// In-chat search bar (`Cmd+F`), sliding open and shut cleanly.
    fn chat_search_bar_slot(&self, open: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = crate::ui::surface_reveal::now_in(cx);
        let animate = crate::ui::surface_reveal::animate(cx);
        let scope = self.open_chat_id().map_or(0, |chat| chat.0 as u64);
        let (drawn, moving) = {
            let Ok(mut presence) = self.frame.surfaces.chat_search_bar.try_borrow_mut() else {
                return None;
            };
            let drawn = presence.follow(open.then_some(()), scope, animate, now);
            (drawn, presence.moving(now))
        };
        if moving {
            self.request_animation_tick(60, cx);
        }
        let drawn = drawn?;
        let bar = self.chat_search_bar(cx).into_any_element();
        let content = if drawn.leaving() {
            div()
                .block_mouse_except_scroll()
                .child(bar)
                .into_any_element()
        } else {
            bar
        };
        Some(crate::ui::surface_reveal::slide_open(
            content,
            drawn.shown,
            self.frame.surfaces.chat_search_bar_size.height.clone(),
            px(92.),
            px(0.),
            crate::ui::surface_reveal::Attached::Top,
        ))
    }

    fn topic_info_card_slot(
        &self,
        chat_id: ChatId,
        topic_info: Option<&quill::telegram::envelope::ForumTopic>,
        open: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let now = crate::ui::surface_reveal::now_in(cx);
        let can_draw = topic_info.is_some();
        let animate = crate::ui::surface_reveal::animate(cx) && can_draw;
        let topic_id = topic_info.map_or(0, |topic| topic.forum_topic_id as u64);
        let scope = (chat_id.0 as u64).wrapping_mul(31) ^ topic_id;
        let (drawn, moving) = {
            let Ok(mut presence) = self.frame.surfaces.topic_info_card.try_borrow_mut() else {
                return None;
            };
            let drawn = presence.follow((can_draw && open).then_some(()), scope, animate, now);
            (drawn, presence.moving(now))
        };
        if moving {
            self.request_animation_tick(60, cx);
        }
        let drawn = drawn?;
        let info = topic_info?;
        let content = self.topic_info_card(info, cx);
        Some(crate::ui::surface_reveal::slide_open(
            content,
            drawn.shown,
            self.frame.surfaces.topic_info_card_size.height.clone(),
            px(72.),
            px(0.),
            crate::ui::surface_reveal::Attached::Top,
        ))
    }

    fn thread_info_card_slot(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = crate::ui::surface_reveal::now_in(cx);
        let open = self.chat_ui.info_card.thread();
        let card = self.thread_info_card(cx);
        let animate = crate::ui::surface_reveal::animate(cx) && card.is_some();
        let scope = self.open_chat_id().map_or(0, |chat| chat.0 as u64);
        let (drawn, moving) = {
            let Ok(mut presence) = self.frame.surfaces.thread_info_card.try_borrow_mut() else {
                return None;
            };
            let drawn =
                presence.follow((card.is_some() && open).then_some(()), scope, animate, now);
            (drawn, presence.moving(now))
        };
        if moving {
            self.request_animation_tick(60, cx);
        }
        let drawn = drawn?;
        let content = card?;
        Some(crate::ui::surface_reveal::slide_open(
            content,
            drawn.shown,
            self.frame.surfaces.thread_info_card_size.height.clone(),
            px(72.),
            px(0.),
            crate::ui::surface_reveal::Attached::Top,
        ))
    }

    /// The header, and every other bar above the history's body, top to
    /// bottom.
    #[inline(never)]
    pub(in crate::ui) fn history_bars(
        &self,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<AnyElement>) {
        if let Some(chat_id) = self.open_pinned_view_chat() {
            return (self.pinned_messages_header(chat_id, cx), Vec::new());
        }
        let session = self.session();
        let open = session.and_then(|s| s.open_chat_id());
        let chat = open.and_then(|id| session.and_then(|s| s.chats.get(&id.0)));
        let title = chat
            .map(|c| c.title.clone())
            .unwrap_or_else(|| tr(keys::Q_CHAT_NO_CHAT_SELECTED).into());
        let chat_actions = chat.and_then(|chat| {
            chat.supported().then_some((
                chat.id,
                session.is_some_and(|s| s.effective_muted(chat)),
                session.is_some_and(|s| s.effective_muted_forever(chat)),
                chat.in_archive(),
            ))
        });
        let peer_typing = chat.is_some_and(|c| c.is_peer_typing());
        let tabs_used =
            open.is_some_and(|id| session.is_some_and(|s| s.subsection_tabs_used_for(id)));
        let topic_info = open.and_then(|id| session.and_then(|s| s.open_topic_info(id)));
        let chat_search_open = session.is_some_and(|s| s.search.chat_search.is_open());
        let header = self
            .conversation_header(&title, chat_actions, peer_typing, cx)
            .into_any_element();
        let mut bars = Vec::new();
        if let Some(info) = topic_info.as_ref().filter(|_| !tabs_used) {
            bars.push(self.forum_topic_strip(info, cx).into_any_element());
        }
        if let Some(chat_id) = open {
            bars.extend(self.topic_info_card_slot(
                chat_id,
                topic_info.as_ref(),
                self.chat_ui.info_card.topic(),
                cx,
            ));
        }
        bars.extend(self.subsection_tabs_strip(SubsectionTabsMode::Top, cx));
        bars.extend(self.saved_tags_bar(cx));
        bars.extend(self.bot_info_panel(cx));
        if let Some(chat_id) = open {
            bars.extend(self.chat_top_bars(chat_id, cx));
            bars.extend(self.pinned_message_banner(chat_id, cx));
        }
        bars.extend(self.pending_bot_reply(cx));
        bars.extend(self.chat_search_bar_slot(chat_search_open, cx));
        // A reply thread's root bar and info card sit over its list
        // (`thread_history_pane`); floating, they join the bars.
        if let (ConversationFrame::Floating(_), true) =
            (self.conversation_frame(), self.thread_shown())
        {
            bars.extend(self.thread_bars(cx));
        }
        (header, bars)
    }
}
