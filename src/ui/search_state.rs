//! Search fields: global search and search in chat.
#![deny(clippy::indexing_slicing)]

use gpui_kit::component::input::TextareaState;
use gpui_kit::*;

#[path = "search_field_motion.rs"]
mod field_motion;
pub(super) use field_motion::{FieldFrame, FieldMotion};

pub(crate) struct SearchUi {
    pub(super) input: Entity<TextareaState>,
    pub(super) chat_input: Entity<TextareaState>,
    /// The "From:" picker's filter field, shown in place of `chat_input`
    /// while a sender is chosen.
    pub(super) member_input: Entity<TextareaState>,
    /// The Channels tab lists all joined channels, not the first five.
    pub(super) channels_expanded: bool,
    /// Sideways scroll of the tab strip.
    pub(super) tabs_scroll: ScrollHandle,
    /// Vertical scroll of the results under the strip (infinite paging).
    pub(super) results_scroll: ScrollHandle,
    /// The search epoch (`search.epoch`) the results scroll was last reset for.
    pub(super) seen_epoch: std::cell::Cell<u64>,
    /// Sideways scroll of the top-people strip.
    pub(super) top_scroll: ScrollHandle,
    /// When the top-people strip last expanded or collapsed (its
    /// animation runs from here).
    pub(super) top_toggled_at: std::cell::Cell<Option<quill::clock::Instant>>,
    /// A press on the top-people strip: where the pointer and the scroll
    /// started, and whether it has become a drag.
    pub(super) top_drag: std::cell::Cell<Option<TopDrag>>,
    /// The quiet-window timers of the two searches: a newer one replaces
    /// (cancels) the one before it, and both go with the screen.
    pub(super) debounce: Debounce,
    /// The chat-list field's focus fade and close-button slide.
    pub(super) field_motion: FieldMotion,
}

/// The pending commit of a typed query. The driver's token still decides
/// whether a fired timer is the newest.
pub(super) struct Debounce {
    pub(super) global: Task<()>,
    pub(super) chat: Task<()>,
}

/// A drag that scrolls the top-people strip (`stripMouseMoveEvent`).
#[derive(Clone, Copy)]
pub(super) struct TopDrag {
    pub(super) start_x: Pixels,
    pub(super) start_scroll: Pixels,
    pub(super) moved: bool,
}

impl SearchUi {
    pub(super) fn new(
        search_input: Entity<TextareaState>,
        chat_search_input: Entity<TextareaState>,
        member_search_input: Entity<TextareaState>,
    ) -> Self {
        Self {
            input: search_input,
            chat_input: chat_search_input,
            member_input: member_search_input,
            channels_expanded: false,
            tabs_scroll: ScrollHandle::new(),
            results_scroll: ScrollHandle::new(),
            seen_epoch: std::cell::Cell::new(0),
            top_scroll: ScrollHandle::new(),
            top_toggled_at: std::cell::Cell::new(None),
            top_drag: std::cell::Cell::new(None),
            debounce: Debounce {
                global: Task::ready(()),
                chat: Task::ready(()),
            },
            field_motion: Default::default(),
        }
    }
}

/// The "Jump to date" box and a date jump in the making live in the
/// session, which outlives the screen: they close with it, so they do not
/// come back after switching accounts and back.
impl super::on_screen::Farewell for SearchUi {
    fn farewell(
        app: &mut super::app::QuillApp,
        _window: &mut Window,
        _cx: &mut Context<super::app::QuillApp>,
    ) {
        // The in-chat bar closes with the screen, and its typed query
        // waiting out the quiet window goes with it: back on this account
        // the bar must not read "Searching…" for a commit that never comes.
        if let Some(session) = app.session_mut() {
            session.clear_date_jump_ui(None);
            session.close_chat_search();
        }
    }
}
