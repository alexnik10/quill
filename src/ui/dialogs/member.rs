use super::super::admin_state::TypingSearch;
use super::super::app::QuillApp;
use super::super::group_search::SearchBox;
use gpui_kit::component::input::TextareaState;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::state::MemberListFilter;
/// Slice G1: member-management dialog tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberTab {
    All,
    Administrators,
    Restricted,
    Banned,
}

impl MemberTab {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => tr(keys::Q_OPS_MEMBERS),
            Self::Administrators => tr(keys::Q_OPS_ADMINS),
            Self::Restricted => tr(keys::Q_OPS_RESTRICTED),
            Self::Banned => tr(keys::Q_OPS_BANNED),
        }
    }

    pub(crate) fn filter(self) -> Option<MemberListFilter> {
        match self {
            Self::All => None,
            Self::Administrators => Some(MemberListFilter::Administrators),
            Self::Restricted => Some(MemberListFilter::Restricted),
            Self::Banned => Some(MemberListFilter::Banned),
        }
    }
}

/// Slice G1: member-management dialog for a basic group or
/// supergroup. `All` browses Recent/Search pages (basic groups read
/// their full member list from `getBasicGroupFullInfo`); the other
/// tabs read the matching `getSupergroupMembers` filter. The add
/// section at the bottom picks contacts to add via `addChatMember`
/// (basic groups) / `addChatMembers` (supergroups).
pub struct MemberDialog {
    pub(crate) chat_id: ChatId,
    pub(crate) is_basic_group: bool,
    pub(crate) tab: MemberTab,
    pub(crate) search_input: Entity<TextareaState>,
    /// Typing in `search_input` searches once it pauses.
    pub(crate) typing: TypingSearch,
    /// The query the list was last asked for (Search, a tab change). The
    /// list shows that query's results while the field is edited, never
    /// "Loading" for a query nothing was sent for.
    pub(crate) searched: String,
    pub(crate) add_open: bool,
    pub(crate) add_search: Entity<TextareaState>,
    pub(crate) add_selected: Vec<i64>,
    /// The member list; scrolling near its end loads the next page.
    pub(crate) scroll: ScrollHandle,
}

impl MemberDialog {
    pub(crate) fn new(
        window: &mut Window,
        cx: &mut Context<QuillApp>,
        chat_id: ChatId,
        is_basic_group: bool,
    ) -> Self {
        let search_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::Q_OPS_SEARCH_MEMBERS))
                .auto_grow(1, 1)
                .submit_on_enter(false)
        });
        let add_search = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::Q_OPS_SEARCH_CONTACTS_TO_ADD))
                .auto_grow(1, 1)
                .submit_on_enter(false)
        });
        Self {
            chat_id,
            is_basic_group,
            tab: MemberTab::All,
            typing: QuillApp::typing_search(&search_input, SearchBox::Members, window, cx),
            search_input,
            searched: String::new(),
            add_open: false,
            add_search,
            add_selected: Vec::new(),
            scroll: ScrollHandle::new(),
        }
    }
}
