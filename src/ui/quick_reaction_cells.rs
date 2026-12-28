//! The settings page's quick reaction cells: where the picker was last laid
//! out on the page, and which cell may move. The picker is part of one
//! scrolling column, so it is built while scrolled away too; then it costs
//! nothing. Telegram Desktop loops these only in the box that opens; here
//! they rest, but for the one under the pointer or the keys.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::reaction_picture::CellView;
use gpui_kit::*;
use quill::settings_catalog::Page;
use std::cell::Cell;
use std::rc::Rc;

/// The picker on the page's content, as last laid out.
#[derive(Clone, Copy, Default, PartialEq)]
enum Place {
    #[default]
    Unlaid,
    At {
        top: Pixels,
        height: Pixels,
    },
}

impl Place {
    /// Whether it shows at the page's scroll position of now.
    fn in_view(self, scroll: &ScrollHandle) -> bool {
        let Self::At { top, height } = self else {
            return false;
        };
        let view = scroll.bounds();
        let at = view.top() + scroll.offset().y + top;
        at < view.bottom() && at + height > view.top()
    }
}

#[derive(Default)]
pub(super) struct QuickReactionCells {
    place: Rc<Cell<Place>>,
    over: Cell<Option<usize>>,
    /// The cell the keys are on, read as each frame starts.
    focused: Cell<Option<usize>>,
    handles: Cell<Vec<FocusHandle>>,
}

impl QuickReactionCells {
    fn with_handles<R>(&self, f: impl FnOnce(&mut Vec<FocusHandle>) -> R) -> R {
        let mut handles = self.handles.take();
        let result = f(&mut handles);
        self.handles.set(handles);
        result
    }

    /// The tab stop of cell `ix`.
    pub(super) fn handle(&self, ix: usize, cx: &App) -> Option<FocusHandle> {
        self.with_handles(|handles| {
            while handles.len() <= ix {
                handles.push(cx.focus_handle().tab_stop(true));
            }
            handles.get(ix).cloned()
        })
    }

    /// The page was left or entered: no cell is pointed at. One that goes
    /// under the pointer hears no hover-out.
    pub(super) fn forget_pointer(&self) {
        self.over.set(None);
    }

    pub(super) fn hover(&self, ix: usize, over: bool) {
        if over {
            self.over.set(Some(ix));
        } else if self.over.get() == Some(ix) {
            self.over.set(None);
        }
    }

    /// What cell `ix` of a picker that is `shown` may do.
    pub(super) fn view(&self, ix: usize, shown: bool) -> CellView {
        if !shown {
            CellView::OutOfView
        } else if self.over.get().or(self.focused.get()) == Some(ix) {
            CellView::Moving
        } else {
            CellView::Still
        }
    }

    fn follow_focus(&self, window: &Window) {
        let focused = window
            .last_input_was_keyboard()
            .then(|| {
                self.with_handles(|handles| {
                    handles.iter().position(|handle| handle.is_focused(window))
                })
            })
            .flatten();
        self.focused.set(focused);
    }
}

impl QuillApp {
    /// Run at the top of each window's frame.
    pub(super) fn follow_quick_reaction_focus(&self, window: &Window) {
        self.settings.quick_reactions.follow_focus(window);
    }

    /// Whether the picker shows, and the probe that keeps that true: laid
    /// over the picker, it redraws once when the answer changes.
    pub(super) fn quick_reaction_place(&self, app: EntityId) -> (bool, AnyElement) {
        let place = self.settings.quick_reactions.place.clone();
        let scroll = self.settings_scroll(Page::Chats).clone();
        let shown = place.get().in_view(&scroll);
        let probe = canvas(
            move |bounds, _, cx| {
                place.set(Place::At {
                    top: bounds.top() - scroll.bounds().top() - scroll.offset().y,
                    height: bounds.size.height,
                });
                if place.get().in_view(&scroll) != shown {
                    cx.defer(move |cx| cx.notify(app));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element();
        (shown, probe)
    }
}
