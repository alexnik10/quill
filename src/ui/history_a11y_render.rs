//! Rendering helpers for message-history accessibility:
//! - Per-frame 1-based set position lookup (`RowA11yPositions`,
//!   `HistoryA11yPositions`) and stable element IDs (`row_element_id`,
//!   `day_element_id`).
//! - Strict `Role::List` viewport customizer (`MessageScroller::with_viewport`).
//! - `Role::ListItem` wrappers for message rows, inline day separators, and the
//!   "Unread messages" divider, with `.skip_tab_stops`, quiet LMB focus
//!   anchoring, keyboard-only inset focus rings, and AccessKit actions.
//! - Unified empty/error/loading `Role::List` placeholders.
//! - Accessible row names (`history_row_a11y_name`, delegating directly to
//!   `quill::message_a11y`). Stage 3 attaches `Role::Document` opt-in at text
//!   and `RichMessage` mount points (never on the whole row wrapper).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::history_a11y::{
    A11yFocus, HistoryFocus, a11y_items, default_focus, find_focus, focus_for_item, reconcile_focus,
};
use super::history_row::HistoryRow;
use super::on_screen::ScreenEpoch;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use quill::ids::{ChatId, FileId, MessageId, UserId};
use quill::lang::{keys, tr_with};
use quill::message_a11y::{
    ChatA11yKind, ForwardA11y, MessageA11yContext, ReplyA11yView, TextTransform,
    TranscriptA11yView, album_accessibility_name, message_accessibility_name, single_album_caption,
};
use quill::state::{
    DownloadStatusView, ForwardLink, HistoryMessage, ReplyTargetView, Session, TranscriptFixStage,
    TranscriptView, Translation, message_time_hhmm,
};
use quill::telegram::envelope::{ChatKind, ParsedFile};
use std::cell::Cell;
use std::rc::Rc;

/// 1-based `aria_position_in_set` values for one `HistoryRow`'s accessibility
/// items, precomputed once per frame before `MessageScroller` renders rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowA11yPositions {
    pub(crate) day: Option<usize>,
    pub(crate) bar: Option<usize>,
    pub(crate) row: usize,
}

/// Per-frame lookup table of 1-based set positions for every row.
#[derive(Debug, Default)]
pub(crate) struct HistoryA11yPositions {
    pub(crate) total: usize,
    pub(crate) by_row: Vec<RowA11yPositions>,
}

impl HistoryA11yPositions {
    pub(crate) fn compute(rows: &[HistoryRow]) -> Self {
        let mut by_row = Vec::with_capacity(rows.len());
        let mut next = 1usize;
        for row in rows {
            let day = (row.day_label().is_some() && row.day_number().is_some()).then(|| {
                let pos = next;
                next = next.saturating_add(1);
                pos
            });
            let bar = row.unread_divider().then(|| {
                let pos = next;
                next = next.saturating_add(1);
                pos
            });
            let row_pos = next;
            next = next.saturating_add(1);
            by_row.push(RowA11yPositions {
                day,
                bar,
                row: row_pos,
            });
        }
        Self {
            total: next.saturating_sub(1),
            by_row,
        }
    }
}

/// Message ids are only unique within a chat: the row's stable element id.
pub(crate) fn row_element_id(message: MessageId) -> ElementId {
    ElementId::from(("history-a11y-row", message.0 as u64))
}

/// Stable element id for an inline day separator, keyed by `civil.day_number()`.
pub(crate) fn day_element_id(day_number: i64) -> ElementId {
    ElementId::from(("history-a11y-day", day_number as u64))
}

/// Layout mode for an empty/error/loading history `Role::List` placeholder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlaceholderLayout {
    /// Fills the history pane (`flex_1`).
    Fill,
    /// Sits inline beside a sibling action button (e.g. "Retry") with constant
    /// horizontal padding so focusing it causes zero layout shift.
    Inline,
}

/// Attach a lock-, screen-epoch-, and window-scope-guarded AccessKit action to
/// a history list item element.
fn attach_scoped_a11y_action(
    el: Stateful<Div>,
    action: AccessibleAction,
    app: WeakEntity<QuillApp>,
    screen: ScreenEpoch,
    window_chat: Option<ChatId>,
    handler: impl Fn(&mut QuillApp, &mut Window, &mut Context<QuillApp>) + 'static,
) -> Stateful<Div> {
    el.on_a11y_action(action, move |_, window, cx| {
        let _ = app.update(cx, |this, cx| {
            if this.account.passcode.is_locked() {
                return;
            }
            this.in_screen_scope(screen, cx, |this, cx| {
                this.in_window_scope(window_chat, cx, |this, cx| {
                    handler(this, window, cx);
                });
            });
        });
    })
}

/// Attach the standard `Focus` and `ScrollIntoView` AccessKit actions for a
/// history `Role::ListItem`.
fn attach_history_item_actions(
    el: Stateful<Div>,
    target: A11yFocus,
    screen: ScreenEpoch,
    window_chat: Option<ChatId>,
    cx: &Context<QuillApp>,
) -> Stateful<Div> {
    let el = attach_scoped_a11y_action(
        el,
        AccessibleAction::Focus,
        cx.weak_entity(),
        screen,
        window_chat,
        move |this, window, cx| this.a11y_focus_history_item(target, window, cx),
    );
    attach_scoped_a11y_action(
        el,
        AccessibleAction::ScrollIntoView,
        cx.weak_entity(),
        screen,
        window_chat,
        move |this, window, cx| this.a11y_scroll_history_item(target, window, cx),
    )
}

impl QuillApp {
    /// Prepare per-frame accessibility positions and reset the active
    /// descendant claim guard. Called once per frame at the top of
    /// `history_message_list` before `MessageScroller`.
    pub(super) fn begin_history_a11y_frame(&mut self, window: &Window) {
        self.message_ui.a11y.active_descendant_claimed.set(false);
        self.message_ui.a11y.positions = HistoryA11yPositions::compute(&self.history.rows);
        self.anchor_history_a11y_entry(window);
    }

    /// The history has keyboard focus that `history_a11y_focus_sync` has not
    /// seen yet: give it the item that handler would. The frame that shows the
    /// focus must hold the row's tab stops, or the next `Tab` leaves the
    /// history. Runs every frame until the sync does, so a cursor that names
    /// an item stays, and with it a selection's range anchor.
    fn anchor_history_a11y_entry(&mut self, window: &Window) {
        if self.message_ui.a11y.focus != HistoryFocus::Away
            || !self.message_ui.history_focus.is_focused(window)
            || !(window.last_input_was_keyboard() || self.screen_reader_on(window))
        {
            return;
        }
        let target = {
            let rows = self.current_history_rows();
            let items = a11y_items(rows);
            let cursor = self.chat_ui.focus;
            if find_focus(rows, &items, cursor.focus()).is_some() {
                return;
            }
            let kept = reconcile_focus(rows, &items, cursor);
            kept.or_else(|| default_focus(&items)).and_then(|at| {
                let &item = items.get(at)?;
                Some((item, at, focus_for_item(rows, item)?, kept.is_some()))
            })
        };
        // As `history_a11y_focus_in`: a neighbour of a vanished item takes
        // focus alone, a first pick also anchors the selection.
        match target {
            Some((_, at, focus, true)) => self.chat_ui.focus.set(focus, at),
            Some((item, at, _, false)) => {
                self.anchor_history_a11y_cursor(item, at);
            }
            None => {}
        }
    }

    /// Returns `true` for the first `ListItem` in this frame to claim
    /// `aria_active_descendant`, preventing duplicate claims.
    pub(super) fn claim_history_active_descendant(&self) -> bool {
        !self.message_ui.a11y.active_descendant_claimed.replace(true)
    }

    /// Build the `MessageScroller::with_viewport` customizer that turns the
    /// inner list viewport into the strict `Role::List` focus/keyboard/context
    /// menu boundary (leaving jump-to-latest, corner buttons, and the floating
    /// date pill as siblings outside `Role::List`).
    pub(super) fn history_viewport_builder(
        &self,
        sender_name: &str,
        cx: &mut Context<Self>,
    ) -> impl FnOnce(Stateful<Div>) -> Stateful<Div> + 'static {
        let total = self.message_ui.a11y.positions.total;
        let label = tr_with(
            keys::Q_CHAT_MESSAGE_HISTORY_2,
            &[("sender_name", sender_name)],
        );
        let focus = self.message_ui.history_focus.clone();
        let on_key = cx.listener(|this, event: &KeyDownEvent, window, cx| {
            this.history_key_down(event, window, cx);
        });
        let on_menu = cx.listener(
            |this, _: &gpui_kit::component::menu::ShowContextMenu, window, cx| {
                this.history_show_context_menu(window, cx);
            },
        );
        move |viewport: Stateful<Div>| {
            viewport
                .role(Role::List)
                .aria_label(label)
                .aria_size_of_set(total)
                .track_focus(&focus)
                .on_key_down(on_key)
                .on_action(on_menu)
        }
    }

    /// Logical focus flags for the row at `ix`: `(day_focused, bar_focused,
    /// row_focused)`. Computed unconditionally (never gated on `a11y_active`)
    /// because both the keyboard focus ring and `.skip_tab_stops(...)` depend
    /// on it.
    pub(super) fn history_a11y_row_focus(&self, ix: usize) -> (bool, bool, bool) {
        let Some(row) = self.history.rows.get(ix) else {
            return (false, false, false);
        };
        match self.chat_ui.focus.focus() {
            A11yFocus::None => (false, false, false),
            A11yFocus::Day(day) => (
                row.day_label().is_some() && row.day_number() == Some(day),
                false,
                false,
            ),
            A11yFocus::Bar => (false, row.unread_divider(), false),
            A11yFocus::Row(id) => (false, false, row.contains(id)),
        }
    }

    /// Wrap a rendered message row body with strict `Role::ListItem` semantics,
    /// `.skip_tab_stops(...)` isolation, quiet LMB focus anchoring, keyboard
    /// focus ring, and AccessKit `Focus`/`ScrollIntoView` actions.
    ///
    /// `row_focused` is also passed to row content builders so Stage 3 can
    /// mount opt-in `Role::Document` subtrees and inline synthetic children on
    /// the focused row's text or article body (never on this row wrapper).
    pub(super) fn wrap_history_row_a11y(
        &self,
        ix: usize,
        row: &HistoryRow,
        row_focused: bool,
        element: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(id) = row.first_id() else {
            return element;
        };
        let in_history = self.message_ui.history_focus.contains_focused(window, cx);
        let direct_focus = self.message_ui.history_focus.is_focused(window);
        let focus_visible = self.history_focus_visible(window);
        let tree_wanted = self.a11y_tree_wanted(window);
        let pos_row = self.message_ui.a11y.positions.by_row.get(ix).map(|p| p.row);
        let selecting = self
            .viewed_chat()
            .is_some_and(|chat| self.selecting_in(chat));
        // In multi-select mode, report aria_selected on message rows; an album
        // counts as selected when all of its messages are selected (matching
        // `selection_row` / `isSelectedAsGroup` and `toggle_select_group`).
        let aria_selected = (tree_wanted && selecting).then(|| {
            self.viewed_chat().is_some_and(|chat| {
                let ids = row.message_ids();
                !ids.is_empty() && ids.iter().all(|msg_id| self.selection_shown(chat, *msg_id))
            })
        });
        let active_desc =
            tree_wanted && row_focused && direct_focus && self.claim_history_active_descendant();
        let skip_tabs = !(row_focused && in_history);
        let ring = super::pressable::focus_ring(cx.theme());
        let screen = self.screen_epoch();
        let window_chat = self.windows.scope;

        let mut wrapper = div()
            .id(row_element_id(id))
            .flex()
            .flex_col()
            .skip_tab_stops(skip_tabs)
            .when(row_focused && focus_visible && !selecting, |this| {
                this.rounded_md().shadow(vec![ring])
            })
            // Quietly anchor the row on left mouse down without moving window
            // focus or stopping propagation, so subsequent Tab walks this row's
            // controls and Up/Down start from it. Middle and right clicks leave
            // focus untouched.
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                if event.button != MouseButton::Left {
                    return;
                }
                if this.chat_ui.focus.focus() != A11yFocus::Row(id) {
                    let next_index = pos_row.and_then(|pos| pos.checked_sub(1));
                    match next_index {
                        Some(idx) => this.chat_ui.focus.set(A11yFocus::Row(id), idx),
                        None => this.chat_ui.focus.set_focus(A11yFocus::Row(id)),
                    }
                    this.notify_conversation(cx);
                }
            }));

        if tree_wanted {
            let name = self.history_row_a11y_name(row);
            wrapper = wrapper
                .role(Role::ListItem)
                .aria_label(name)
                .when_some(pos_row, |this, pos| this.aria_position_in_set(pos))
                .when(active_desc, |this| this.aria_active_descendant())
                .when_some(aria_selected, |this, selected| this.aria_selected(selected));
            wrapper =
                attach_history_item_actions(wrapper, A11yFocus::Row(id), screen, window_chat, cx);
        }

        wrapper.child(element).into_any_element()
    }

    /// Build an inline history day separator as a `Role::ListItem` with stable
    /// `day_number` identity, keyboard focus ring, and AccessKit actions.
    pub(super) fn history_day_separator_a11y(
        &self,
        ix: usize,
        day_number: i64,
        label: &str,
        day_focused: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let direct_focus = self.message_ui.history_focus.is_focused(window);
        let focus_visible = self.history_focus_visible(window);
        let tree_wanted = self.a11y_tree_wanted(window);
        let pos_day = self
            .message_ui
            .a11y
            .positions
            .by_row
            .get(ix)
            .and_then(|p| p.day);
        let active_desc =
            tree_wanted && day_focused && direct_focus && self.claim_history_active_descendant();
        let ring = super::pressable::focus_ring(cx.theme());
        let screen = self.screen_epoch();
        let window_chat = self.windows.scope;

        let mut pill = super::conversation::pill_label(label, cx)
            .id(day_element_id(day_number))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.open_jump_date_ui(cx)))
            .when(day_focused && focus_visible, |this| {
                this.rounded_full().shadow(vec![ring])
            });

        if tree_wanted {
            pill = pill
                .role(Role::ListItem)
                .aria_label(SharedString::from(label.to_string()))
                .when_some(pos_day, |this, pos| this.aria_position_in_set(pos))
                .when(active_desc, |this| this.aria_active_descendant());
            pill = attach_history_item_actions(
                pill,
                A11yFocus::Day(day_number),
                screen,
                window_chat,
                cx,
            );
            pill = attach_scoped_a11y_action(
                pill,
                AccessibleAction::Click,
                cx.weak_entity(),
                screen,
                window_chat,
                |this, window, cx| {
                    if !this.history_overlay_blocked(window, cx) {
                        this.open_jump_date_ui(cx);
                    }
                },
            );
        }

        div()
            .w_full()
            .flex()
            .justify_center()
            .pt_3()
            .pb_1()
            .child(pill)
            .into_any_element()
    }

    /// Build the "Unread messages" bar as a `Role::ListItem` with position in
    /// set, keyboard focus ring, and AccessKit `Focus`/`ScrollIntoView`
    /// actions.
    pub(super) fn history_unread_divider_a11y(
        &self,
        ix: usize,
        wide: bool,
        bar_focused: bool,
        probe: Rc<Cell<Option<Bounds<Pixels>>>>,
        metrics: &quill::style::Shape,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let direct_focus = self.message_ui.history_focus.is_focused(window);
        let focus_visible = self.history_focus_visible(window);
        let tree_wanted = self.a11y_tree_wanted(window);
        let pos_bar = self
            .message_ui
            .a11y
            .positions
            .by_row
            .get(ix)
            .and_then(|p| p.bar);
        let active_desc =
            tree_wanted && bar_focused && direct_focus && self.claim_history_active_descendant();
        let ring = super::pressable::focus_ring(cx.theme());
        let screen = self.screen_epoch();
        let window_chat = self.windows.scope;

        let mut row =
            super::conversation::unread_divider_shell(wide, probe, metrics, cx, move |mut el| {
                el = el.when(bar_focused && focus_visible, |this| {
                    this.rounded_md().shadow(vec![ring])
                });
                if tree_wanted {
                    el = el
                        .role(Role::ListItem)
                        .when_some(pos_bar, |this, pos| this.aria_position_in_set(pos))
                        .when(active_desc, |this| this.aria_active_descendant());
                }
                el
            });

        if tree_wanted {
            row = attach_history_item_actions(row, A11yFocus::Bar, screen, window_chat, cx);
        }

        row.into_any_element()
    }

    fn placeholder_list(
        &self,
        layout: PlaceholderLayout,
        id: &'static str,
        sender_name: &str,
        description: impl Into<SharedString>,
        content: AnyElement,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        let ring = super::pressable::focus_ring(cx.theme());
        div()
            .id(id)
            .when(layout == PlaceholderLayout::Fill, |this| {
                this.flex().flex_col().flex_1().min_h_0().min_w_0()
            })
            .when(layout == PlaceholderLayout::Inline, |this| this.px_1())
            .track_focus(&self.message_ui.history_focus)
            .role(Role::List)
            .aria_label(tr_with(
                keys::Q_CHAT_MESSAGE_HISTORY_2,
                &[("sender_name", sender_name)],
            ))
            .aria_size_of_set(0)
            .aria_description(description)
            .when(self.history_focus_visible(window), |this| {
                this.rounded_md().shadow(vec![ring])
            })
            .child(content)
    }

    /// Empty/error/loading history placeholder carrying `history_focus`,
    /// `Role::List`, `aria_size_of_set(0)`, and `aria_description` (without a
    /// duplicate `Role::Status`).
    pub(super) fn history_placeholder_list(
        &self,
        id: &'static str,
        sender_name: &str,
        description: impl Into<SharedString>,
        content: AnyElement,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        self.placeholder_list(
            PlaceholderLayout::Fill,
            id,
            sender_name,
            description,
            content,
            window,
            cx,
        )
    }

    /// Inline empty `Role::List` for load-failed panes where the "Retry"
    /// button sits as a sibling beside the list (never a child of `Role::List`)
    /// while preserving centered row layout with zero focus layout shift.
    pub(super) fn history_placeholder_list_inline(
        &self,
        id: &'static str,
        sender_name: &str,
        description: impl Into<SharedString>,
        content: AnyElement,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        self.placeholder_list(
            PlaceholderLayout::Inline,
            id,
            sender_name,
            description,
            content,
            window,
            cx,
        )
    }

    /// The row's accessible name (`quill::message_a11y`): single messages read
    /// directly from their effective content; multi-item albums aggregate media
    /// counts, single caption, reactions, and reply counts across the group.
    ///
    /// Called only when `self.a11y_tree_wanted(window)` is true.
    pub(super) fn history_row_a11y_name(&self, row: &HistoryRow) -> String {
        let messages = row.messages();
        let Some(first) = messages.first() else {
            return String::new();
        };
        let chrome = row.chrome();
        let session = self.session();
        let chat_kind = match session {
            Some(s) if s.is_saved_messages(first.chat_id) => ChatA11yKind::SavedMessages,
            Some(s)
                if s.chats
                    .get(&first.chat_id.0)
                    .is_some_and(|chat| chat.is_channel()) =>
            {
                ChatA11yKind::Channel
            }
            _ => ChatA11yKind::DirectOrGroup,
        };
        let sender_name = (chat_kind == ChatA11yKind::DirectOrGroup && !first.is_outgoing)
            .then(|| {
                session
                    .and_then(|s| s.sender_name_and_accent(first.sender).0)
                    .or_else(|| {
                        session
                            .and_then(|s| s.chats.get(&first.chat_id.0))
                            .filter(|chat| {
                                matches!(
                                    chat.kind,
                                    ChatKind::Private { .. } | ChatKind::Secret { .. }
                                )
                            })
                            .map(|chat| chat.title.clone())
                    })
            })
            .flatten();
        let reply = chrome.reply_header.as_ref().map(|header| {
            if header.story.is_some() {
                ReplyA11yView::Story(header.name.clone().filter(|name| !name.is_empty()))
            } else {
                match header.state {
                    ReplyTargetView::Ready => {
                        ReplyA11yView::Message(header.name_line().filter(|name| !name.is_empty()))
                    }
                    ReplyTargetView::Deleted => ReplyA11yView::Deleted,
                    ReplyTargetView::Loading => ReplyA11yView::Loading,
                }
            }
        });
        let lift_saved_forward = chat_kind == ChatA11yKind::SavedMessages
            && session.is_some_and(|s| s.threads.saved.sublist.is_none());
        let my_user_id = session.and_then(|s| s.my_user_id);
        let forward = chrome.forward_header.as_ref().map(|header| {
            let is_self = my_user_id.is_some_and(|me| header.link == ForwardLink::User(UserId(me)));
            ForwardA11y {
                name: if header.name.is_empty() {
                    String::new()
                } else {
                    header.display_name()
                },
                imported: header.imported,
                lift_as_sender: lift_saved_forward && !header.name.is_empty() && !is_self,
            }
        });
        let shows_translations = self
            .history
            .rows_key
            .as_ref()
            .is_some_and(|key| key.shows_translations());
        let text_transform = if messages.len() > 1 {
            single_album_caption(messages)
                .map(|(captioned, _, _)| {
                    message_text_transform(captioned, shows_translations, session)
                })
                .unwrap_or(TextTransform::Original)
        } else {
            message_text_transform(first, shows_translations, session)
        };
        let transcript = if messages.len() == 1 {
            message_transcript_a11y(first, session)
        } else {
            TranscriptA11yView::FromMessage
        };
        let reply_count = messages.iter().find_map(|message| {
            let (kind, info) = super::history::reply_bar_kind(message, session)?;
            (kind == super::threads::ReplyBarKind::Replies && info.reply_count > 0)
                .then_some(info.reply_count)
        });
        let context = MessageA11yContext {
            chat_kind,
            sender_name,
            receipt: chrome.receipt,
            via_bot: chrome.via_bot.clone(),
            reply,
            forward,
            text_transform,
            transcript,
            time: message_time_hhmm(first.date),
            reply_count,
        };
        let file_status = |id: FileId| -> (DownloadStatusView, Option<i64>) {
            let Some(s) = session else {
                return (DownloadStatusView::Idle, None);
            };
            let status = if super::message_media::file_is_ready(
                id,
                &s.media.files,
                Some(&s.media.folder_saves),
            ) {
                DownloadStatusView::Done
            } else {
                s.media.downloads.status(id.0, &s.media.files)
            };
            let size = s
                .file(id)
                .map(ParsedFile::display_size)
                .filter(|&size| size > 0);
            (status, size)
        };
        if messages.len() > 1 {
            album_accessibility_name(messages, &context, &self.message_ui.revealed, &file_status)
        } else {
            message_accessibility_name(first, &context, &self.message_ui.revealed, &file_status)
        }
    }
}

/// Active AI summary or chat translation for `message`, matching
/// `apply_chat_translation` when `shows_translations` is set on the rows cache.
fn message_text_transform(
    message: &HistoryMessage,
    shows_translations: bool,
    session: Option<&Session>,
) -> TextTransform {
    if !shows_translations {
        return TextTransform::Original;
    }
    let Some(session) = session else {
        return TextTransform::Original;
    };
    if session.shown_summary(message.chat_id, message.id).is_some() {
        return TextTransform::AiSummary;
    }
    let Some(to) = session
        .chat_translated_to(message.chat_id)
        .filter(|_| session.chat_auto_translate(message.chat_id) || !message.is_outgoing)
    else {
        return TextTransform::Original;
    };
    match session.message_translation(message.chat_id, message.id, to) {
        Some(Translation::Done { .. } | Translation::DoneRich(_)) => TextTransform::Translated,
        _ => TextTransform::Original,
    }
}

/// Transcript override for `message`: closed state or AI-cleaned view (never
/// applied in secret chats, matching `transcription_row` in `audio.rs`).
fn message_transcript_a11y(
    message: &HistoryMessage,
    session: Option<&Session>,
) -> TranscriptA11yView {
    let Some(session) = session else {
        return TranscriptA11yView::FromMessage;
    };
    if session
        .messages
        .ai_compose
        .transcript_closed(message.chat_id, message.id)
    {
        return TranscriptA11yView::Closed;
    }
    let is_secret = session
        .chats
        .get(&message.chat_id.0)
        .is_some_and(|chat| matches!(chat.kind, ChatKind::Secret { .. }));
    if !is_secret
        && let Some(TranscriptFixStage::Fixed {
            cleaned,
            entities,
            view: TranscriptView::Cleaned,
            ..
        }) = session
            .messages
            .ai_compose
            .transcript_fix(message.chat_id, message.id)
    {
        return TranscriptA11yView::Cleaned {
            text: cleaned.clone(),
            entities: entities.clone(),
        };
    }
    TranscriptA11yView::FromMessage
}
