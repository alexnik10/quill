//! global + in-chat search UI and shared-media browser UI.
#![deny(clippy::indexing_slicing)]

/// A search-row preview is one elided line, like tdesktop's dialog rows:
/// every line break (and other control whitespace) becomes a space. GPUI
/// lays a literal `\n` out as a second line even under `truncate()`. What
/// message text drops before shaping goes too (`quill::display_text`), so a
/// highlight is found in the text that is drawn.
pub(super) fn one_line_preview(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect();
    quill::display_text::filtered(&spaced).into_owned()
}

use super::app::{PaneMode, QuillApp};
use super::chat_row::{RowTextStyle, text_column};
use super::pressable::PressableDiv;
use crate::ui::line_room::LineRoom;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::connect::{ChatSearchQueryOutcome, SEARCH_DEBOUNCE, SearchQueryOutcome};
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::search_filters::{
    SearchChatType, SearchDateRange, SearchMediaKind, SearchScope, tag_query,
};
use quill::search_tabs::SearchTab;
use quill::state::{
    ChatSearchJump, FromPicker, RequestPurpose, SearchConfirm, SearchStateView, Session,
};
use quill::style::Shape;
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::MessageSender;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
/// A search hit's element id. Message ids are per chat in supergroups and
/// channels, so the chat is part of it: two hits that share a message id
/// must not share GPUI element state (the first row's click capture would
/// take the other's mouse-down).
pub(super) fn search_hit_id(prefix: &str, chat: ChatId, message: MessageId) -> ElementId {
    ElementId::Name(format!("{prefix}-{}-{}", chat.0, message.0).into())
}

/// One search hit: avatar, title with the date (message hits), and the
/// preview with the query's matches highlighted — the chat-row anatomy, at
/// the density's sizes.
#[allow(clippy::too_many_arguments)]
pub(super) fn search_result_row(
    id: impl Into<ElementId>,
    title: String,
    preview: String,
    date: Option<i32>,
    query: &str,
    photo: Option<std::path::PathBuf>,
    saved: bool,
    corners: Pixels,
    m: &Shape,
    cx: &mut Context<QuillApp>,
    on_pick: impl Fn(&mut QuillApp, &mut Window, &mut Context<QuillApp>) + 'static,
) -> gpui_kit::Stateful<Div> {
    let sizes = m.result_sizes();
    let preview = one_line_preview(&preview);
    let stamp = date.filter(|date| *date > 0).map(|date| {
        let now = quill::local_time::civil_local(quill::local_time::now_unix());
        quill::local_time::chat_list_stamp(&quill::local_time::civil_local(i64::from(date)), &now)
    });
    let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = match_ranges(&preview, query)
        .into_iter()
        .map(|range| {
            (
                range,
                HighlightStyle {
                    color: Some(cx.theme().foreground),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                },
            )
        })
        .collect();
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(m.chat_row_gap))
        .px(px(m.chat_row_side_padding))
        .py(px(m.search_result_vertical_padding))
        .rounded(corners)
        .cursor_pointer()
        .pressable(cx.theme())
        .on_click(cx.listener(move |this, _, window, cx| {
            if !this.sidebar_overlay_blocked(window, cx) {
                on_pick(this, window, cx);
            }
        }))
        .child(if saved {
            super::chat_row::saved_messages_avatar(m.search_result_photo)
        } else {
            super::chat_row::chat_avatar(&title, photo.as_deref(), m.search_result_photo)
                .into_any_element()
        })
        .child(
            text_column(&sizes)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .row_text(sizes.name)
                                .line_room(sizes.name.size, sizes.line)
                                .child(super::bidi_line::name_line(title)),
                        )
                        .when_some(stamp, |this, stamp| {
                            this.child(
                                div()
                                    .flex_none()
                                    .row_text(sizes.time)
                                    .text_color(cx.theme().muted_foreground)
                                    .child(stamp),
                            )
                        }),
                )
                .child(
                    div()
                        .row_text(sizes.preview)
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(super::bidi_line::one_line(preview, highlights, Vec::new())),
                ),
        )
}

/// One in-chat search hit: the message snippet with matches highlighted
/// and its date; the selected hit (the one the history jumped to) is
/// tinted. Click jumps to it.
fn chat_search_hit_row(
    message_id: MessageId,
    preview: String,
    date: i32,
    query: &str,
    selected: bool,
    cx: &mut Context<QuillApp>,
) -> impl IntoElement {
    let preview = one_line_preview(&preview);
    let stamp = (date > 0).then(|| {
        let now = quill::local_time::civil_local(quill::local_time::now_unix());
        quill::local_time::chat_list_stamp(&quill::local_time::civil_local(i64::from(date)), &now)
    });
    let highlights: Vec<(std::ops::Range<usize>, HighlightStyle)> = match_ranges(&preview, query)
        .into_iter()
        .map(|range| {
            (
                range,
                HighlightStyle {
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                },
            )
        })
        .collect();
    let owner = cx.entity().downgrade();
    let row = div()
        .id(("chat-search-hit", message_id.0 as u64))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded_md()
        .role(gpui_kit::Role::Button)
        .aria_label(preview.clone())
        .aria_selected(selected)
        .tab_index(0)
        .cursor_pointer()
        .pressable(cx.theme())
        .when(selected, |this| this.bg(cx.theme().selection))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.jump_chat_search_message(message_id, cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .truncate()
                .child(super::bidi_line::one_line(preview, highlights, Vec::new())),
        )
        .when_some(stamp, |this, stamp| {
            this.child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(stamp),
            )
        });
    // Telegram Desktop's "Go To Message" on a result.
    div()
        .w_full()
        .child(row)
        .context_menu(move |menu, _, _| {
            let owner = owner.clone();
            menu.item(
                gpui_kit::component::menu::PopupMenuItem::new(tr(keys::Q_CHAT_GO_TO_MESSAGE))
                    .icon(gpui_kit::assets::IconName::MessageSquare)
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.jump_chat_search_message(message_id, cx);
                        });
                    }),
            )
        })
        .occlude(true)
}

/// Byte ranges in `text` matching `query` case-insensitively and whatever
/// the points: Hebrew niqqud and Arabic harakat (nonspacing marks) are
/// skipped on both sides, so "שלום" finds "שָׁלוֹם", and a match takes the
/// marks of its last letter with it.
fn match_ranges(text: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
    let is_mark = |c: char| c.general_category() == GeneralCategory::NonspacingMark;
    let needle: String = query
        .trim()
        .chars()
        .filter(|c| !is_mark(*c))
        .flat_map(char::to_lowercase)
        .collect();
    if needle.is_empty() {
        return Vec::new();
    }
    // The folded text, and for each of its bytes the source character's range.
    let mut folded = String::new();
    let mut source: Vec<std::ops::Range<usize>> = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if is_mark(c) {
            continue;
        }
        let mut end = at + c.len_utf8();
        while let Some((mark_at, mark)) = chars.peek().copied().filter(|(_, m)| is_mark(*m)) {
            end = mark_at + mark.len_utf8();
            chars.next();
        }
        for lower in c.to_lowercase() {
            folded.push(lower);
            source.extend(std::iter::repeat_n(at..end, lower.len_utf8()));
        }
    }
    folded
        .match_indices(&needle)
        .filter_map(|(start, matched)| {
            let first = source.get(start)?;
            let last = source.get(start + matched.len() - 1)?;
            Some(first.start..last.end)
        })
        .collect()
}

pub(super) fn chat_search_jump_note(session: &Session) -> StatusNote {
    match session.search.chat_search.jump {
        ChatSearchJump::None | ChatSearchJump::Ready { .. } => StatusNote::silent(""),
        ChatSearchJump::Loading { .. }
        | ChatSearchJump::Locating { .. }
        | ChatSearchJump::Move { .. } => StatusNote::silent(tr(keys::Q_CHAT_LOADING_MESSAGE)),
        ChatSearchJump::Missing { .. } => {
            StatusNote::error(tr(keys::Q_CHAT_THIS_MESSAGE_IS_UNAVAILABLE))
        }
    }
}

pub(super) fn apply_ready_search(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    session.open_search();
    session.search.search.begin_query("hello");
    let chats_extra = session.request_search(RequestPurpose::SearchChats);
    let messages_extra = session.request_search(RequestPurpose::SearchMessages);
    let jsons = [
        format!(
            r#"{{"@type":"chats","@extra":"{}","total_count":1,"chat_ids":[11]}}"#,
            chats_extra.0
        ),
        format!(
            r#"{{"@type":"foundMessages","@extra":"{}","total_count":1,"next_offset":"","messages":[{{"id":101,"chat_id":11,"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Hello from injected JSON.","entities":[]}}}}}}]}}"#,
            messages_extra.0
        ),
    ];
    for json in jsons {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

pub(super) fn apply_ready_search_in_chat(
    session: &mut Session,
    sink: &Arc<MemorySink>,
    seq: &AtomicU64,
) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    if !session.open_chat_search() {
        return;
    }
    session.search.chat_search.begin_query("hello");
    let extra = session.request_chat_search(RequestPurpose::SearchChatMessages, ChatId(11));
    session.search.chat_search.searching(extra);
    let json = format!(
        r#"{{"@type":"foundChatMessages","@extra":"{}","total_count":2,"next_from_message_id":90,"messages":[{{"id":101,"chat_id":11,"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Hello from injected JSON.","entities":[]}}}}}},{{"id":103,"chat_id":11,"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Two more waiting.","entities":[]}}}}}}]}}"#,
        extra.0
    );
    if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
        session.apply(owned);
    }
    let _ = session.begin_chat_search_jump(MessageId(101));
}

impl QuillApp {
    pub(super) fn search_is_open(&self) -> bool {
        self.session()
            .is_some_and(|session| session.search.search.is_open())
    }

    pub(super) fn chat_search_is_open(&self) -> bool {
        self.session()
            .is_some_and(|session| session.search.chat_search.is_open())
    }

    /// Open the global search. It lives in the main window's sidebar
    /// (its field is the main window's own), so asked from a chat window
    /// (Cmd+K in an empty composer, a hashtag, a search chip) it opens
    /// there and that window comes forward: opened in place, the hidden
    /// main window switched to results and the chat window's typing went
    /// to a field it does not draw.
    pub(super) fn open_search_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hand_to_main_window(cx, |app, window, cx| app.open_search_ui(window, cx)) {
            return;
        }
        if self.pane_mode() != PaneMode::Ready {
            return;
        }
        // The results take the place of the rows.
        self.chat_list.leave_rows();
        self.chat_list.keys.clear_search();
        self.search_ui.tabs_revealed.set(None);
        if let Some(live) = self.live.as_mut() {
            match live.driver.open_search() {
                Ok(Some(_)) => self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCHING_2))),
                Ok(None) => self.set_note(StatusNote::silent(tr(
                    keys::Q_CHAT_SEARCH_CHATS_AND_MESSAGES,
                ))),
                Err(_) => self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH))),
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.open_search();
            self.set_note(StatusNote::silent(tr(
                keys::Q_CHAT_SEARCH_CHATS_AND_MESSAGES,
            )));
        }
        self.search_ui
            .input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(in crate::ui) fn close_search_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_list.keys.clear_search();
        self.search_ui.tabs_revealed.set(None);
        if let Some(live) = self.live.as_mut() {
            live.driver.close_search();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.close_search();
        }
        if let Some(live) = self.live.as_mut() {
            live.driver.session.clear_story_search();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.clear_story_search();
        }
        self.search_ui
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.focus_chat_list(window, cx);
        self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCH_CLOSED)));
        cx.notify();
    }

    /// Escape: closes the topmost open layer (see `esc_stack`); with none
    /// open, steps back in Settings when it is open, else moves between the chat and the chat list
    /// (`chat_list_keys::escape_to_chat_list`). The lock screen ignores it.
    pub(super) fn cancel_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.open() && self.preferences.keybinding.waiting().is_none() {
            self.settings_escape(window, cx);
        } else if !self.dismiss_topmost_layer(window, cx) {
            self.escape_to_chat_list(window, cx);
        }
    }

    /// Slice CL2: "Clear" on the Recent searches heading —
    /// `clearRecentlyFoundChats` (schema 1.8.67, line 11671); the
    /// recents clear optimistically (TGX `SearchManager` clears
    /// locally too, lines 788-796).
    pub(super) fn clear_search_recents(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.clear_recently_found_chats() {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_CLEAR_RECENTS,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.search.search.clear_recents();
        }
        cx.notify();
    }

    /// "Remove from Recent" on one recent search (`removeRecentlyFoundChat`).
    pub(super) fn remove_recent_search(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.remove_recent_search(chat_id) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_REMOVE_RECENT,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.search.search.remove_recent(chat_id);
        }
        cx.notify();
    }

    /// "Remove from Recent" on a frequent contact (`removeTopChat`).
    pub(in crate::ui) fn remove_top_chat(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.remove_top_chat(chat_id) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_REMOVE_CONTACT,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.search.search.remove_top_chat(chat_id);
        }
        cx.notify();
    }

    /// "Suggest frequent contacts" (Privacy) and "Remove all & Disable".
    pub(crate) fn set_top_chats_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.set_top_chats_disabled(disabled) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_FREQUENT_CONTACTS,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.search.search.top_chats_disabled = disabled;
            if disabled {
                session.search.search.top_chats = Default::default();
            }
        }
        cx.notify();
    }

    /// Show (or dismiss) the search confirmation dialog (`DialogKind::SearchConfirm`).
    pub(in crate::ui) fn set_search_prompt(
        &mut self,
        confirm: Option<SearchConfirm>,
        cx: &mut Context<Self>,
    ) {
        if let Some(ref current) = confirm {
            self.search_ui.last_confirm = Some(current.clone());
            self.open_box(crate::ui::shell::DialogKind::SearchConfirm);
        }
        let search = if let Some(live) = self.live.as_mut() {
            Some(&mut live.driver.session.search.search)
        } else {
            self.demo_session.as_mut().map(|s| &mut s.search.search)
        };
        if let Some(search) = search {
            search.confirm = confirm;
        }
        cx.notify();
    }

    /// Clear any open search confirmation (dialog close and account switch farewell).
    pub(in crate::ui) fn dismiss_search_confirm(&mut self, cx: &mut Context<Self>) {
        self.set_search_prompt(None, cx);
    }

    /// The user accepted the pending confirmation.
    pub(in crate::ui) fn accept_search_confirm(&mut self, cx: &mut Context<Self>) {
        let confirm = self.session().and_then(|s| s.search.search.confirm.clone());
        self.set_search_prompt(None, cx);
        match confirm {
            Some(SearchConfirm::ClearRecents) => self.clear_search_recents(cx),
            Some(SearchConfirm::DisableTopChats) => self.set_top_chats_disabled(true, cx),
            Some(SearchConfirm::PaidPostSearch { query, price }) => {
                if quill::agent::ui_driver::guard::refuse_if_injecting(
                    "pay for a public post search",
                ) {
                    return;
                }
                self.search_public_posts_paid_ui(&query, price, cx);
            }
            None => {}
        }
    }

    /// Hashtag in another scope (tdesktop's My Messages / This Chat / Public
    /// Posts tabs): leaves the in-chat search for the global panel.
    pub(super) fn search_tag_in_scope(
        &mut self,
        tag: &str,
        scope: SearchScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_search_is_open() {
            self.close_chat_search_ui(window, cx);
        }
        // The rest is the global search's, which the main window shows.
        let asked = tag.to_string();
        if self.hand_to_main_window(cx, move |app, window, cx| {
            app.global_tag_search(&asked, scope, window, cx)
        }) {
            return;
        }
        self.global_tag_search(tag, scope, window, cx);
    }

    /// `tag` in the global search, in `scope`, in the main window.
    fn global_tag_search(
        &mut self,
        tag: &str,
        scope: SearchScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_search_ui(window, cx);
        let query = tag.to_string();
        self.search_ui
            .input
            .update(cx, |input, cx| input.set_value(&query, window, cx));
        if let Some(live) = self.live.as_mut() {
            match live.driver.search_hashtag(tag, scope) {
                Ok(_) => self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCHING_2))),
                Err(_) => self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH))),
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            let filters = session.search.search.filters;
            session.search.search.filters = filters.in_scope(scope);
            session.apply_local_search_filter(tag);
        }
        cx.notify();
    }

    /// "This chat" tab of the global search: the same query, inside the
    /// open chat.
    pub(super) fn search_query_in_this_chat(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_search_ui(window, cx);
        self.open_chat_search_ui(window, cx);
        let text = query.to_string();
        self.search_ui
            .chat_input
            .update(cx, |input, cx| input.set_value(&text, window, cx));
        self.sync_chat_search_query(query, cx);
    }

    /// Slice (communities-search-filter): route a community-filter chip click
    /// to the driver (re-runs the current query with the new filter); in demo
    /// mode just records the selection for the panel to display.
    pub(super) fn set_search_community_filter(
        &mut self,
        community_id: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        self.chat_list.keys.clear_search();
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.set_search_community_filter(community_id) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_COMMUNITY_FILTER,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.search.search.community_filter = community_id;
        }
        cx.notify();
    }

    pub(super) fn open_chat_search_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane_mode() != PaneMode::Ready {
            return;
        }
        let fresh = !self.session().is_some_and(|s| {
            s.search.chat_search.is_open()
                && s.search.chat_search.chat_id() == s.open_chat_id()
                && !s.chat_search_left_its_topic()
        });
        let opened = if let Some(live) = self.live.as_mut() {
            match live.driver.open_chat_search() {
                Ok(true) => {
                    self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCH_IN_CHAT)));
                    true
                }
                Ok(false) => {
                    self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SELECT_A_CHAT_TO_SEARCH)));
                    false
                }
                Err(_) => {
                    self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH_IN_CHAT)));
                    false
                }
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            if session.open_chat_search() {
                self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCH_IN_CHAT)));
                true
            } else {
                self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SELECT_A_CHAT_TO_SEARCH)));
                false
            }
        } else {
            false
        };
        if opened {
            // A fresh search starts empty: a chat change closed the last
            // chat's search but left its text in the field.
            self.search_ui.chat_input.update(cx, |input, cx| {
                if fresh {
                    input.set_value("", window, cx);
                }
                input.focus(window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn close_chat_search_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.close_chat_search();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.close_chat_search();
        }
        self.search_ui
            .chat_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.focus_opened_chat(window, cx);
        self.set_note(StatusNote::silent(tr(keys::Q_CHAT_IN_CHAT_SEARCH_CLOSED)));
        cx.notify();
    }

    /// The "From:" picker's own field changed: filter the members. With no
    /// picker open nothing is asked.
    pub(super) fn sync_chat_search_members(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.pane_mode() != PaneMode::Ready || !self.chat_search_is_open() {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.search_from_members(query.trim());
        }
        cx.notify();
    }

    pub(super) fn sync_chat_search_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.pane_mode() != PaneMode::Ready || !self.chat_search_is_open() {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            match live.driver.set_chat_search_query(query) {
                Ok(ChatSearchQueryOutcome::Sent(_)) => {
                    self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCHING_IN_CHAT)))
                }
                Ok(ChatSearchQueryOutcome::Debounced { token }) => {
                    self.schedule_chat_search_commit(token, cx);
                }
                Ok(ChatSearchQueryOutcome::Unchanged) if query.trim().is_empty() => {
                    self.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCH_IN_CHAT)));
                }
                Ok(ChatSearchQueryOutcome::Unchanged) => {}
                Err(_) => {
                    self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH_IN_CHAT)))
                }
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            let trimmed = query.trim();
            if session.search.chat_search.is_open()
                && session.search.chat_search.query() == trimmed
                && !matches!(session.search.chat_search.status(), SearchStateView::Closed)
            {
                cx.notify();
                return;
            }
            session.apply_local_chat_search_filter(query);
        }
        cx.notify();
    }

    pub(super) fn schedule_chat_search_commit(&mut self, token: u64, cx: &mut Context<Self>) {
        self.search_ui.debounce.chat = self.spawn_scoped(cx, async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            this.update(cx, |this, cx| {
                if let Some(live) = this.live.as_mut() {
                    match live.driver.commit_debounced_chat_search(token) {
                        Ok(Some(_)) => {
                            this.set_note(StatusNote::silent(tr(keys::Q_CHAT_SEARCHING_IN_CHAT)))
                        }
                        Ok(None) => {}
                        Err(_) => this
                            .set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH_IN_CHAT))),
                    }
                }
                cx.notify();
            })
            .ok();
        });
    }

    pub(super) fn jump_selected_chat_search_hit(&mut self, cx: &mut Context<Self>) {
        self.fold_list_for_jump();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.jump_selected_chat_search_hit() {
                    Ok(_) => chat_search_jump_note(&live.driver.session),
                    Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_JUMP_TO_MESSAGE)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            if let Some(id) = session
                .search
                .chat_search
                .selected_hit()
                .map(|hit| hit.message_id)
            {
                let _ = session.begin_chat_search_jump(id);
            }
            self.screen
                .connection
                .set_note_for(&self.screen.windows, chat_search_jump_note(session));
        }
        cx.notify();
    }

    pub(super) fn jump_chat_search_message(
        &mut self,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        self.fold_list_for_jump();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.jump_to_chat_search_message(message_id) {
                    Ok(_) => chat_search_jump_note(&live.driver.session),
                    Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_JUMP_TO_MESSAGE)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            let _ = session.begin_chat_search_jump(message_id);
            self.screen
                .connection
                .set_note_for(&self.screen.windows, chat_search_jump_note(session));
        }
        cx.notify();
    }

    /// The "N of M" counter: fold or unfold the hits list.
    pub(super) fn toggle_chat_search_list(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.session_mut() {
            session.search.chat_search.toggle_list();
        }
        cx.notify();
    }

    /// The user jumps to a hit (a click, Go to message, Enter, the
    /// arrows): the hits list folds so the chat is in view, as tdesktop's
    /// `ComposeSearch` hides its list on every activation. The first hit
    /// a new search lands on is not the user's pick and keeps the list.
    fn fold_list_for_jump(&mut self) {
        if let Some(session) = self.session_mut() {
            session.search.chat_search.fold_list();
        }
    }

    /// Escape over a shown list folds it before closing the search
    /// (tdesktop `TopBar::cancelRequests`).
    pub(super) fn fold_chat_search_list(&mut self, cx: &mut Context<Self>) {
        self.fold_list_for_jump();
        cx.notify();
    }

    pub(super) fn chat_search_newer(&mut self, cx: &mut Context<Self>) {
        self.fold_list_for_jump();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.chat_search_newer() {
                    Ok(_) => chat_search_jump_note(&live.driver.session),
                    Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_JUMP_TO_MESSAGE)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            if let Some(id) = session.search.chat_search.select_newer() {
                let _ = session.begin_chat_search_jump(id);
            }
            self.screen
                .connection
                .set_note_for(&self.screen.windows, chat_search_jump_note(session));
        }
        cx.notify();
    }

    /// The Retry strip under a failed older page of results.
    pub(super) fn chat_search_retry_more(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && live.driver.load_more_chat_search().is_err()
        {
            self.set_note(StatusNote::error(tr(keys::Q_CHAT_SEARCH_IN_CHAT_FAILED)));
        }
        cx.notify();
    }

    pub(super) fn chat_search_older(&mut self, cx: &mut Context<Self>) {
        self.fold_list_for_jump();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.chat_search_older() {
                    Ok(_) => chat_search_jump_note(&live.driver.session),
                    Err(_) => StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_JUMP_TO_MESSAGE)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            if let Some(id) = session.search.chat_search.select_older() {
                let _ = session.begin_chat_search_jump(id);
            }
            self.screen
                .connection
                .set_note_for(&self.screen.windows, chat_search_jump_note(session));
        }
        cx.notify();
    }

    pub(super) fn chat_search_pick_sender(
        &mut self,
        sender: Option<MessageSender>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            if live.driver.set_chat_search_sender(sender).is_err() {
                self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH_IN_CHAT)));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.search.chat_search.set_sender(sender);
            session.close_from_picker();
        }
        // The message field was never touched by the picker: it still holds
        // the query the new sender narrows.
        self.search_ui
            .chat_input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(super) fn chat_search_pick_media(
        &mut self,
        media: SearchMediaKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            if live.driver.set_chat_search_media(media).is_err() {
                self.set_note(StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEARCH_IN_CHAT)));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.search.chat_search.set_media(media);
        }
        cx.notify();
    }

    pub(super) fn toggle_chat_search_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self
            .session()
            .is_some_and(|s| s.search.chat_search.from_picker().is_some());
        if open {
            if let Some(live) = self.live.as_mut() {
                live.driver.session.close_from_picker();
            } else if let Some(session) = self.demo_session.as_mut() {
                session.close_from_picker();
            }
        } else if let Some(live) = self.live.as_mut() {
            if live.driver.open_chat_search_from_picker().is_err() {
                self.set_note(StatusNote::info(tr(
                    keys::Q_CHAT_MEMBERS_ARE_NOT_AVAILABLE_HERE,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.open_from_picker();
        }
        // The member field starts empty each time the picker opens; the
        // message field keeps its text.
        let input = if open {
            &self.search_ui.chat_input
        } else {
            &self.search_ui.member_input
        };
        input.update(cx, |input, cx| {
            if !open {
                input.set_value("", window, cx);
            }
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn set_search_filters(
        &mut self,
        filters: quill::search_filters::GlobalSearchFilters,
        cx: &mut Context<Self>,
    ) {
        self.chat_list.keys.clear_search();
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.set_search_filters(filters) {
                self.screen.connection.set_note_for(
                    &self.screen.windows,
                    StatusNote::error(user_error_for(keys::Q_NOTES_FAILED_SEARCH_FILTERS, &err)),
                );
            }
            if filters.scope() == SearchScope::Apps {
                let _ = live.driver.fetch_grossing_web_app_bots();
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.search.search.filters = filters;
        }
        cx.notify();
    }
}

impl QuillApp {
    /// A chat's downloaded photo, sandboxed for display (search rows).
    pub(super) fn chat_photo_for_row(&self, chat_id: ChatId) -> Option<std::path::PathBuf> {
        self.session()
            .and_then(|s| s.chat_photo_path(chat_id))
            .and_then(|path| {
                quill::local_path::sandboxed_display_path(path, &self.media_display_roots())
            })
    }
}

mod a11y;
pub(in crate::ui) use a11y::SearchNavButton;
mod chat_search_bar;
mod filter_menus;
mod global_search_for;
mod search_results;
mod tab_results;
mod tab_strip;
pub(in crate::ui) use tab_strip::SEARCH_TABS_CONTEXT;
mod top_people;
mod top_people_demo;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "a11y_tests.rs"]
mod a11y_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "member_field_tests.rs"]
mod member_field_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "chat_search_list_tests.rs"]
mod chat_search_list_tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "saved_messages_search_tests.rs"]
mod saved_messages_search_tests;

#[cfg(test)]
mod match_tests {
    use super::match_ranges;

    #[test]
    fn matches_case_insensitively_and_skips_unsafe_text() {
        assert_eq!(match_ranges("Hello hello", "HELLO"), vec![0..5, 6..11]);
        assert!(match_ranges("Hello", "").is_empty());
        // Lowercasing İ changes its length; the match still lands on "hello".
        assert_eq!(match_ranges("İstanbul hello", "hello"), vec![10..15]);
    }

    #[test]
    fn hebrew_points_do_not_stop_a_match() {
        let text = "אמר שָׁלוֹם לכולם";
        let ranges = match_ranges(text, "שלום");
        assert_eq!(ranges.len(), 1);
        assert_eq!(text.get(ranges[0].clone()), Some("שָׁלוֹם"));
        assert_eq!(match_ranges("שלום", "שָׁלוֹם"), vec![0..8]);
    }
}

#[cfg(test)]
mod one_line_tests {
    use super::one_line_preview;

    #[test]
    fn line_breaks_become_spaces() {
        assert_eq!(one_line_preview("a\nb\r\nc\u{2028}d"), "a b  c d");
        assert_eq!(one_line_preview("🫠 Galaxy\nSamsung"), "🫠 Galaxy Samsung");
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod topic_search_tests;
