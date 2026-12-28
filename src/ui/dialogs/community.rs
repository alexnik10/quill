use super::super::app::QuillApp;
use super::super::pressable::action_row;
use super::super::shell::{DialogKind, QuillShell};
use super::super::status_note::StatusNote;
use super::super::user_error::user_error_for;
use super::super::*;
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::state::{InfoPanelTarget, Session};
use std::cell::Cell;
use std::rc::Rc;
/// Slice G10: communities create + hub + info UI
/// (`parity:communities-create/hub/info`). Backend landed earlier —
/// `create_community` / `get_community_full_info` / `set_community_name`
/// drivers in connect.rs plus state sync in state.rs — this module is
/// the UI layer only: the create dialog, the owned-communities hub
/// dialog, and the info-panel body. Name edits reuse `UsernameDialog`
/// with `TextPromptKind::CommunityName`; the panel target is
/// `InfoPanelTarget::Community`. Dialog state bundles into
/// `CommunityUi` (one field on `QuillApp`) instead of one field per
/// dialog.
#[derive(Default)]
pub struct CommunityUi {
    pub(crate) create_dialog: Option<CreateCommunityDialog>,
    pub(crate) hub_open: bool,
    /// The TDLib 1.8.70 community boxes and the collapsed row's menu.
    pub(crate) flow: crate::ui::communities::CommunitiesUi,
}

/// Slice G10: "New community" dialog (side-menu entry). `createCommunity`
/// (schema 1.8.67, line 11806) upgrades an existing chat into a
/// community: the picker is single-select over the chat list, and
/// `is_chat_hidden` (line 11805: the chat is visible only to
/// community administrators) is a creation-time checkbox — there is no
/// TDLib method to toggle it afterwards
/// (`parity:communities-chat-visibility` stays blocked).
pub struct CreateCommunityDialog {
    pub(crate) name_input: Entity<TextareaState>,
    pub(crate) search_input: Entity<TextareaState>,
    pub(crate) chat_id: Option<i64>,
    pub(crate) hide_chat: bool,
    /// The last Create: the box closes on its answer, stays on its error.
    pub(crate) submit: quill::state::Submit,
}

impl CreateCommunityDialog {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<QuillApp>) -> Self {
        let name_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::COMMUNITY_CREATE_NAME))
                .auto_grow(1, 1)
                .submit_on_enter(false)
        });
        let search_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::Q_OPS_SEARCH_CHATS))
                .auto_grow(1, 1)
                .submit_on_enter(false)
        });
        Self {
            name_input,
            search_input,
            chat_id: None,
            hide_chat: false,
            submit: Default::default(),
        }
    }
}

/// Slice G10: (chat_id, title) rows for the base-chat picker, filtered
/// by the search query and sorted by title.
pub(crate) fn community_chat_rows(session: &Session, query: &str) -> Vec<(i64, String)> {
    let query = query.trim().to_lowercase();
    let mut rows: Vec<(i64, String)> = session
        .chats
        .values()
        .filter(|chat| query.is_empty() || chat.title.to_lowercase().contains(&query))
        .map(|chat| (chat.id.0, chat.title.clone()))
        .collect();
    rows.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.0.cmp(&b.0))
    });
    rows
}

/// Slice G10: kit dialog builder for the create-community dialog (see
/// `build_create_chat_dialog` for the kit `window.open_dialog` hosting
/// pattern).
pub fn build_create_community_dialog(
    app: &Entity<QuillApp>,
    shell: &Entity<QuillShell>,
    dialog: Dialog,
    cx: &mut App,
) -> Dialog {
    let on_close =
        QuillShell::on_close_kind(app, shell, DialogKind::CommunityCreate, |this, _, cx| {
            this.close_create_community_dialog(cx);
        });
    app.update(cx, |this, cx| {
        let dialog = dialog.overlay(true);
        let Some(dialog_state) = this.admin.community.create_dialog.as_ref() else {
            return dialog
                .title(crate::ui::shell::dialog_title(tr(
                    keys::COMMUNITY_CREATE_TITLE,
                )))
                .on_close(on_close);
        };
        let query = EditProfileDialog::text(&dialog_state.search_input, cx);
        let rows = this
            .session()
            .map(|session| community_chat_rows(session, &query))
            .unwrap_or_default();
        let selected = dialog_state.chat_id;
        let hide_chat = dialog_state.hide_chat;
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex_1().child(
                    Textarea::new(&dialog_state.name_input)
                        .aria_label(tr(keys::COMMUNITY_CREATE_NAME))
                        .h(px(40.)),
                ),
            )
            .child(
                div().flex_1().child(
                    Textarea::new(&dialog_state.search_input)
                        .aria_label(tr(keys::Q_OPS_SEARCH_CHATS_TO_ADD_TO))
                        .h(px(40.)),
                ),
            );
        let mut list = div()
            .id("g10-create-chats")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(220.))
            .overflow_y_scroll()
            .with_scrollbar();
        if rows.is_empty() {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_OPS_NO_CHATS_FOUND)),
            );
        }
        for (chat_id, title) in rows.iter().take(50) {
            let chat_id = *chat_id;
            let is_selected = selected == Some(chat_id);
            let title = title.clone();
            list = list.child(
                div()
                    .id(format!("g10-create-chat-{chat_id}"))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        // Single-select: clicking a picked chat clears it.
                        Checkbox::new(format!("g10-create-toggle-{chat_id}"))
                            .checked(is_selected)
                            .label(title)
                            .on_click(cx.listener(move |this, &on, _, cx| {
                                if on != is_selected {
                                    this.toggle_create_community_chat(chat_id, cx);
                                }
                            })),
                    ),
            );
        }
        body = body.child(list);
        if let quill::state::Submit::Failed(reason) = &dialog_state.submit {
            body = body.child(
                div()
                    .id("g10-create-refused")
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(quill::lang::tr_with(
                        keys::Q_PEOPLE_COULDNT_SAVE_REASON,
                        &[("reason", reason)],
                    )),
            );
        }
        let sending = dialog_state
            .submit
            .is_sending(this.session().map(|session| &session.requests));
        body = body.child(
            div()
                .id("g10-create-hide")
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Checkbox::new("g10-create-hide-toggle")
                        .checked(hide_chat)
                        .label(tr(keys::Q_OPS_HIDE_THE_COMMUNITY_CHAT_VISIBLE))
                        .on_click(cx.listener(|this, &on, _, cx| {
                            if let Some(dialog) = this.admin.community.create_dialog.as_mut() {
                                dialog.hide_chat = on;
                            }
                            cx.notify();
                        })),
                ),
        );
        let footer = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("g10-create-cancel")
                    .label(tr(keys::CANCEL))
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_create_community_dialog(cx);
                        this.close_kit_dialog_if_done(DialogKind::CommunityCreate, window, cx);
                    })),
            )
            .child(
                Button::new("g10-create-submit")
                    .label(tr(keys::COMMUNITY_CREATE))
                    .loading(sending)
                    .disabled(sending)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.submit_create_community_dialog(cx);
                        this.close_kit_dialog_if_done(DialogKind::CommunityCreate, window, cx);
                    })),
            );
        let body = body.into_any_element();
        dialog
            .title(crate::ui::shell::dialog_title(tr(
                keys::COMMUNITY_CREATE_TITLE,
            )))
            .content(crate::ui::shell::scrollable_dialog_content({
                // `content` needs an `Fn` closure, but the body is built once
                // per dialog render — hand it over through a one-shot cell.
                let body = Rc::new(Cell::new(Some(body)));
                move |content, _, _| {
                    let body = body.take().unwrap_or_else(|| div().into_any_element());
                    content.child(body)
                }
            }))
            .footer(footer)
            .on_close(on_close)
    })
}

/// Slice G10: kit dialog builder for the communities hub — the owned
/// communities from `session.groups.communities` with per-row "Info" buttons
/// opening the info panel. No per-row state, so the hub is a bare
/// `hub_open` flag.
pub fn build_community_hub_dialog(
    app: &Entity<QuillApp>,
    shell: &Entity<QuillShell>,
    dialog: Dialog,
    cx: &mut App,
) -> Dialog {
    let on_close =
        QuillShell::on_close_kind(app, shell, DialogKind::CommunityHub, |this, _, cx| {
            this.close_community_hub(cx);
        });
    app.update(cx, |this, cx| {
        let dialog = dialog.overlay(true);
        let communities: Vec<(i64, String)> = this
            .session()
            .map(|session| {
                // An inaccessible community (`have_access = false`, e.g.
                // right after `deleteCommunity`) can't be passed to any
                // method, so it has no place in the hub.
                let mut rows: Vec<(i64, String)> = session
                    .groups
                    .communities
                    .values()
                    .filter(|community| community.have_access)
                    .map(|community| (community.id, community.name.clone()))
                    .collect();
                rows.sort_by_key(|a| a.1.to_lowercase());
                rows
            })
            .unwrap_or_default();
        let mut body = div().flex().flex_col().gap_1();
        if communities.is_empty() {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_OPS_NO_COMMUNITIES_YET_CREATE_ONE)),
            );
        }
        for (community_id, name) in communities {
            body = body.child(
                div()
                    .id(format!("g10-hub-row-{community_id}"))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().flex_1().text_sm().font_semibold().child(name))
                    .child(
                        // Parity slice `parity:communities-chatlist-mode`:
                        // enter chat-list mode for this community — closes
                        // the hub, filters the main chat list to the
                        // community's chats, and fires
                        // `getCommunityFullInfo` so membership resolves.
                        Button::new(format!("cm-hub-view-chats-{community_id}"))
                            .label(tr(keys::Q_OPS_VIEW_CHATS))
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_community_hub(cx);
                                this.enter_community_chat_list_mode(community_id, cx);
                                this.close_kit_dialog_if_done(DialogKind::CommunityHub, window, cx);
                            })),
                    )
                    .child(
                        Button::new(format!("g10-hub-info-{community_id}"))
                            .label(tr(keys::Q_OPS_INFO_2))
                            .ghost()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_community_hub(cx);
                                this.open_info_panel_target(
                                    InfoPanelTarget::Community(community_id),
                                    window,
                                    cx,
                                );
                                this.close_kit_dialog_if_done(DialogKind::CommunityHub, window, cx);
                            })),
                    ),
            );
        }
        let body = body.into_any_element();
        dialog
            .title(crate::ui::shell::dialog_title(tr(keys::Q_OPS_COMMUNITIES)))
            .content(crate::ui::shell::scrollable_dialog_content({
                let body = Rc::new(Cell::new(Some(body)));
                move |content, _, _| {
                    let body = body.take().unwrap_or_else(|| div().into_any_element());
                    content.child(body)
                }
            }))
            // The one place a community is made (the main menu shows only
            // the hub).
            .footer(
                div().flex().justify_end().child(
                    Button::new("g10-hub-create")
                        .label(tr(keys::COMMUNITY_CREATE_TITLE))
                        .icon(gpui_kit::assets::IconName::Plus)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_community_hub(cx);
                            this.close_kit_dialog_if_done(DialogKind::CommunityHub, window, cx);
                            this.open_create_community_dialog(window, cx);
                        })),
                ),
            )
            .on_close(on_close)
    })
}

/// Slice G10: the community info panel body for
/// `InfoPanelTarget::Community` — name with an edit button (opens the
/// `CommunityName` text prompt; shown with `can_change_info`), full-info
/// counts, the member chats with hidden badges, and the TDLib 1.8.68
/// management controls: the member chat-list permission switch
/// (`can_ban_members`) and "Delete community" (owner). `getCommunityFullInfo` is kicked off by
/// `open_info_panel_target`; a missing pack renders "Loading…" while its
/// ask is out and the error with a Retry when it failed.
pub fn render_community_info_panel(
    app: &QuillApp,
    community_id: i64,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let session = app.session();
    let Some(community) = session.and_then(|s| s.groups.communities.get(&community_id).cloned())
    else {
        return div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(tr(keys::Q_OPS_COMMUNITY_NOT_FOUND))
            .into_any_element();
    };
    let full_info = session
        .and_then(|s| s.groups.community_full_infos.get(&community_id))
        .cloned();
    // A failed ask is drawn with its error and a Retry, not as "Loading".
    let failed = session
        .and_then(|s| s.groups.community_full_infos.fetch(community_id))
        .and_then(|fetch| fetch.error())
        .map(str::to_string);
    let mut body = div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .p_4()
        .child(app.community_userpic_centered(community_id, 72., cx))
        .child(
            div()
                .text_lg()
                .font_semibold()
                .child(community.name.clone()),
        )
        .when_some(full_info.as_ref(), |body, info| {
            body.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(quill::lang::trn(keys::COMMUNITY_CHATS, info.chats.len())),
            )
        })
        .when(community.can_change_info, |body| {
            body.child(
                Button::new(format!("g10-info-edit-name-{community_id}"))
                    .label(tr(keys::Q_OPS_EDIT_NAME))
                    .ghost()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_community_name_dialog(community_id, window, cx);
                    })),
            )
        });
    body = body.child(match full_info {
        Some(info) => {
            let muted = cx.theme().muted_foreground;
            let mut section = div().flex().flex_col().gap_2().w_full();
            if community.is_administrator {
                section = section.child(
                    action_row(
                        format!("community-info-admins-{community_id}"),
                        Some(gpui_kit::assets::IconName::Shield),
                        tr(keys::MANAGE_PEER_ADMINISTRATORS),
                        false,
                        cx,
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(info.administrator_count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_community_administrators(community_id, cx);
                    })),
                );
            }
            if community.can_ban_members {
                section = section.child(
                    action_row(
                        format!("community-info-banned-{community_id}"),
                        Some(gpui_kit::assets::IconName::UserX),
                        tr(keys::MANAGE_PEER_REMOVED_USERS),
                        false,
                        cx,
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(info.banned_count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_community_banned_members(community_id, window, cx);
                    })),
                );
            }
            section.child(app.community_info_sections(community_id, cx))
        }
        None => match failed {
            Some(error) => div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(div().text_sm().text_color(cx.theme().danger).child(error))
                .child(
                    Button::new(format!("community-info-retry-{community_id}"))
                        .debug_selector(|| "community-info-retry".into())
                        .label(tr(keys::Q_PEOPLE_RETRY))
                        .outline()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.retry_community_full_info(community_id, cx);
                        })),
                ),
            None => div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(tr(keys::COMMUNITY_CHAT_LOADING)),
        },
    });
    // TDLib 1.8.68 `setCommunityPermissions` (needs `can_ban_members`):
    // the community's single member permission. Not optimistic — the
    // switch follows `updateCommunity`.
    if community.can_ban_members {
        let allowed = community.members_can_edit_chat_list;
        body = body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .child(tr(keys::Q_OPS_MEMBERS_CAN_EDIT_THE_CHAT)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::Q_OPS_LET_MEMBERS_ADD_AND_REMOVE)),
                        ),
                )
                .child(
                    div().flex_none().child(
                        Switch::new(format!("community-members-edit-chats-{community_id}"))
                            .checked(allowed)
                            .accessibility_label(tr(keys::Q_OPS_MEMBERS_CAN_EDIT_THE_CHAT))
                            .on_click(cx.listener(move |this, &on, _, cx| {
                                this.set_community_members_can_edit_chat_list(community_id, on, cx);
                            })),
                    ),
                ),
        );
    }
    // TDLib 1.8.68 `deleteCommunity` — owner only, behind a confirm.
    if community.is_owner {
        body = body.child(
            action_row(
                format!("community-delete-{community_id}"),
                Some(gpui_kit::assets::IconName::Trash),
                tr(keys::COMMUNITY_DELETE),
                true,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_group_confirm(GroupConfirmAction::DeleteCommunity { community_id }, cx);
            })),
        );
    }
    body.into_any_element()
}

crate::ui::shell::register_dialogs! {
    /// Slice G10: communities create dialog.
    CommunityCreate => DialogSpec::new(
        // Slice G10: communities dialogs render last (lowest priority).
        6800,
        |app| app.admin.community.create_dialog.is_some(),
        build_create_community_dialog,
    )
    .close(|app, _, cx| app.close_create_community_dialog(cx)),

    /// Slice G10: communities hub dialog.
    CommunityHub => DialogSpec::new(
        6900,
        |app| app.admin.community.hub_open,
        build_community_hub_dialog,
    )
    .close(|app, _, cx| app.close_community_hub(cx)),
}

impl QuillApp {
    /// Retry of the community info panel after its ask failed.
    fn retry_community_full_info(&mut self, community_id: i64, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && let Err(err) = live.driver.get_community_full_info(community_id)
        {
            self.set_note(StatusNote::error(user_error_for(
                keys::Q_NOTES_FAILED_GROUP_INFO,
                &err,
            )));
        }
        cx.notify();
    }
}
