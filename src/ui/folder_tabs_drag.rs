//! Drag a folder tab onto another to reorder the folders, in the strip
//! above the chat list (`TabBar::on_reorder`) and in the folder column
//! (`folder_tab_drag`, tdesktop `ChatsFiltersTabsReorder` and
//! `VerticalLayoutReorder` in `ui/widgets/chat_filters_tabs_strip.cpp` and
//! `window/window_filters_menu.cpp`). "All chats" moves too with Premium;
//! without it, it stays first and nothing can take its slot
//! (`quill::folder_order`). Fixed synthetic tabs (`Newsfeed`, `Unread`,
//! `Archived`) are never reorderable and cannot corrupt folder positions.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::folder_tabs::FolderSlotKind;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use quill::folder_order::{FolderOrder, FolderTab};

#[derive(Clone)]
pub(super) struct FolderTabDrag {
    pub tab: FolderTab,
    pub name: SharedString,
}

impl Render for FolderTabDrag {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(cx.theme().accent.opacity(0.15))
            .text_sm()
            .child(self.name.clone())
    }
}

pub(super) fn slot_tab(kind: FolderSlotKind) -> Option<FolderTab> {
    match kind {
        FolderSlotKind::All => Some(FolderTab::Main),
        FolderSlotKind::Folder(id) => Some(FolderTab::Folder(id)),
        FolderSlotKind::Newsfeed | FolderSlotKind::Unread | FolderSlotKind::Archived => None,
    }
}

/// Whether `kind` can participate in drag-to-reorder on the folder strip.
/// Synthetic tabs (`Newsfeed`, `Unread`, `Archived`) are always fixed; `All`
/// is pinned unless the account has Premium.
pub(super) fn slot_can_reorder(kind: FolderSlotKind, premium: bool) -> bool {
    slot_tab(kind).is_some_and(|tab| FolderOrder::can_drag(tab, premium))
}

/// Resolves a `TabBar::on_reorder(from, to)` event on `slots` into the next
/// TDLib [`FolderOrder`], enforcing non-Premium `All` pinning and fixed
/// synthetic tab protection.
///
/// `to` is the index the moved tab occupies after removal from `from`
/// (`TabBar::on_reorder` semantics). Returns `None` when the drag is not
/// allowed or leaves the folder order unchanged.
pub(super) fn reorder_folder_slots(
    slots: &[FolderSlotKind],
    from: usize,
    to: usize,
    current: &FolderOrder,
    premium: bool,
) -> Option<FolderOrder> {
    if from == to || from >= slots.len() || to >= slots.len() {
        return None;
    }
    let moved_kind = *slots.get(from)?;
    let moved = slot_tab(moved_kind)?;
    if !FolderOrder::can_drag(moved, premium) {
        return None;
    }
    let first_reorderable = slots
        .iter()
        .position(|kind| slot_can_reorder(*kind, premium))?;
    let last_reorderable = slots
        .iter()
        .rposition(|kind| slot_can_reorder(*kind, premium))?;
    if to < first_reorderable || to > last_reorderable {
        return None;
    }
    let mut reordered = slots.to_vec();
    let item = reordered.remove(from);
    reordered.insert(to, item);
    let tabs: Vec<FolderTab> = reordered.into_iter().filter_map(slot_tab).collect();
    let mut next = FolderOrder::from_tabs(&tabs);
    if !premium {
        if current.main_position == 0 && next.main_position != 0 {
            return None;
        }
        next.main_position = 0;
    }
    (next != *current).then_some(next)
}

/// Makes a tab element draggable onto, and a drop target for, the other
/// folder tabs. Without Premium "All chats" is neither.
pub(super) fn folder_tab_drag<E>(
    element: E,
    kind: FolderSlotKind,
    name: SharedString,
    premium: bool,
    weak: &WeakEntity<QuillApp>,
) -> E
where
    E: StatefulInteractiveElement,
{
    let Some(tab) = slot_tab(kind) else {
        return element;
    };
    if !FolderOrder::can_drag(tab, premium) {
        return element;
    }
    let weak = weak.clone();
    element
        .on_drag(
            FolderTabDrag { tab, name },
            |drag: &FolderTabDrag, _, _, cx| cx.new(|_| drag.clone()),
        )
        .drag_over::<FolderTabDrag>(|style, _, _, cx| style.bg(cx.theme().accent.opacity(0.1)))
        .on_drop(move |drag: &FolderTabDrag, _, cx| {
            let moved = drag.tab;
            let _ = weak.update(cx, |this, cx| this.drop_folder_tab(moved, tab, cx));
        })
}

impl QuillApp {
    pub(super) fn drop_folder_tab(
        &mut self,
        moved: FolderTab,
        onto: FolderTab,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session() else {
            return;
        };
        let premium = session.my_is_premium();
        let Some(order) = session.chat_list.folder_order().moved(moved, onto, premium) else {
            return;
        };
        self.send_folder_order(&order, cx);
    }

    pub(super) fn reorder_folder_slot(
        &mut self,
        slots: &[FolderSlotKind],
        from: usize,
        to: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session() else {
            return;
        };
        let premium = session.my_is_premium();
        let current = session.chat_list.folder_order();
        let Some(order) = reorder_folder_slots(slots, from, to, &current, premium) else {
            return;
        };
        self.send_folder_order(&order, cx);
    }

    fn demo_folder_tabs(&mut self) {
        let position = std::env::var("QUILL_DEMO_MAIN_LIST_POSITION")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        if std::env::var_os("QUILL_DEMO_FOLDER_RAIL").is_some() {
            self.appearance.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
        }
        if std::env::var_os("QUILL_DEMO_FOLDER_ICONS").is_some() {
            self.appearance.folder_tabs_mode = quill::folder_icons::FolderTabsMode::TextAndIcons;
        }
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        session.payments.premium_option = Some(true);
        session.chat_list.chat_folders = [
            (1, "Work", "Work"),
            (2, "Family", "Love"),
            (3, "News", "Channels"),
        ]
        .into_iter()
        .map(
            |(id, name, icon)| quill::telegram::envelope::ChatFolderInfo {
                id,
                name: name.into(),
                icon_name: icon.into(),
                color_id: -1,
                is_shareable: false,
                has_my_invite_links: false,
            },
        )
        .collect();
        session.chat_list.main_list_position = position;
        if std::env::var_os("QUILL_DEMO_FOLDER_ICONS").is_some() {
            // Counters on the tabs, one of them on the selected tab.
            let pair = |n| quill::state::UnreadPair { all: n, unmuted: n };
            session.chat_list.unread_totals.main.chats = Some(pair(3));
            session.chat_list.folder_unread_chats.insert(1, pair(12));
        }
    }
}

crate::ui::screenshot_demo::register_demos![
    // `QUILL_DEMO_MAIN_LIST_POSITION` places "All chats" among the folders;
    // `QUILL_DEMO_FOLDER_RAIL=1` shows the folder column,
    // `QUILL_DEMO_FOLDER_ICONS=1` icons beside the tab names.
    crate::ui::screenshot_demo::DemoSpec::chat_list("ready-folder-tabs")
        .setup(|app, _, _| app.demo_folder_tabs()),
];

#[cfg(test)]
mod unit_tests {
    use super::{reorder_folder_slots, slot_can_reorder};
    use crate::ui::folder_tabs::FolderSlotKind;
    use quill::folder_order::FolderOrder;

    fn order(ids: &[i32], main_position: usize) -> FolderOrder {
        FolderOrder {
            folder_ids: ids.to_vec(),
            main_position,
        }
    }

    #[test]
    fn custom_folder_reorder_produces_exact_tdlib_order() {
        use FolderSlotKind::*;
        let slots = [All, Folder(7), Folder(8), Folder(9), Unread, Archived];
        let current = order(&[7, 8, 9], 0);
        let moved = reorder_folder_slots(&slots, 1, 3, &current, false);
        assert_eq!(moved, Some(order(&[8, 9, 7], 0)));
        if let Some(next) = moved {
            let json = quill::telegram::requests::reorder_chat_folders(
                quill::ids::RequestId(1),
                &next.folder_ids,
                next.main_position,
            );
            let payload: serde_json::Value =
                serde_json::from_str(&json).unwrap_or(serde_json::Value::Null);
            assert_eq!(payload["@type"], "reorderChatFolders");
            assert_eq!(payload["chat_folder_ids"], serde_json::json!([8, 9, 7]));
            assert_eq!(payload["main_chat_list_position"], 0);
        }
        assert_eq!(
            reorder_folder_slots(&slots, 3, 1, &current, false),
            Some(order(&[9, 7, 8], 0))
        );
    }

    #[test]
    fn non_premium_pins_all_and_clamps_stale_main_position() {
        use FolderSlotKind::*;
        let slots = [All, Folder(7), Folder(8), Unread, Archived];
        let current = order(&[7, 8], 0);
        assert!(!slot_can_reorder(All, false));
        assert!(slot_can_reorder(Folder(7), false));
        // Dragging All or dropping before All is rejected without firing TDLib.
        assert_eq!(reorder_folder_slots(&slots, 0, 2, &current, false), None);
        assert_eq!(reorder_folder_slots(&slots, 2, 0, &current, false), None);

        // Expired Premium (`main_position > 0`): reordering folders puts All back at 0.
        let expired_slots = [Folder(7), Folder(8), All, Unread, Archived];
        let expired_order = order(&[7, 8], 2);
        assert_eq!(
            reorder_folder_slots(&expired_slots, 1, 0, &expired_order, false),
            Some(order(&[8, 7], 0))
        );
        assert_eq!(
            reorder_folder_slots(&expired_slots, 2, 0, &expired_order, false),
            None
        );
    }

    #[test]
    fn premium_reorders_all_and_updates_main_chat_list_position() {
        use FolderSlotKind::*;
        let slots = [All, Folder(7), Folder(8), Unread, Archived];
        let current = order(&[7, 8], 0);
        assert!(slot_can_reorder(All, true));
        assert_eq!(
            reorder_folder_slots(&slots, 0, 2, &current, true),
            Some(order(&[7, 8], 2))
        );
        assert_eq!(
            reorder_folder_slots(&slots, 0, 1, &current, true),
            Some(order(&[7, 8], 1))
        );
        // Dragging a custom folder before All shifts main_position right.
        assert_eq!(
            reorder_folder_slots(&slots, 2, 0, &current, true),
            Some(order(&[8, 7], 1))
        );
    }

    #[test]
    fn fixed_synthetic_tabs_cannot_move_or_corrupt_folder_indices() {
        use FolderSlotKind::*;
        let slots = [All, Newsfeed, Folder(7), Folder(8), Unread, Archived];
        let current = order(&[7, 8], 0);
        for synthetic in [Newsfeed, Unread, Archived] {
            assert!(!slot_can_reorder(synthetic, false));
            assert!(!slot_can_reorder(synthetic, true));
        }
        // Dragging any synthetic tab is rejected.
        assert_eq!(reorder_folder_slots(&slots, 1, 2, &current, true), None);
        assert_eq!(reorder_folder_slots(&slots, 4, 2, &current, true), None);
        assert_eq!(reorder_folder_slots(&slots, 5, 2, &current, true), None);
        // Dropping onto trailing synthetic tabs is rejected.
        assert_eq!(reorder_folder_slots(&slots, 2, 4, &current, true), None);
        assert_eq!(reorder_folder_slots(&slots, 2, 5, &current, true), None);
        // Non-Premium cannot drop before All or onto Newsfeed.
        assert_eq!(reorder_folder_slots(&slots, 3, 0, &current, false), None);
        assert_eq!(reorder_folder_slots(&slots, 3, 1, &current, false), None);
        // Custom folder reorder skips Newsfeed cleanly.
        assert_eq!(
            reorder_folder_slots(&slots, 2, 3, &current, false),
            Some(order(&[8, 7], 0))
        );
        // Premium All dragged past Newsfeed+Folder(7) sets exact main_position = 1.
        assert_eq!(
            reorder_folder_slots(&slots, 0, 2, &current, true),
            Some(order(&[7, 8], 1))
        );
        // Premium All dragged to Newsfeed's slot is a no-op (order unchanged -> None).
        assert_eq!(reorder_folder_slots(&slots, 0, 1, &current, true), None);
        // Premium Family dropped on All's right half (to = 1, before Newsfeed) moves Family first after All.
        assert_eq!(
            reorder_folder_slots(&slots, 3, 1, &current, true),
            Some(order(&[8, 7], 0))
        );
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "folder_tabs_drag_tests.rs"]
mod tests;
