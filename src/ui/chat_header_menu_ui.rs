//! The open chat's header menu (the vertical ellipsis). Which entries show,
//! and in which order, is decided in `quill::chat_header_menu`; this maps each
//! entry to its label and the existing flow it opens.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::navigation::NavigationAction;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::*;
use quill::chat_header_menu::{HeaderEntry, HeaderFacts, header_entries};
use quill::chatlist_menu::{ExitEntry, exit_entry};
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::state::InfoPanelTarget;
use quill::telegram::envelope::{ChannelMemberStatus, ChatKind};
use quill::ton_wallet::WalletSurface;

impl QuillApp {
    pub(super) fn chat_navigation_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let session = self.session();
        let chat = session.and_then(|s| s.open_chat_id().and_then(|id| s.chats.get(&id.0)));
        let muted = session.is_some_and(|s| chat.is_some_and(|c| s.effective_muted(c)));
        let archived = chat.is_some_and(|c| c.in_archive());
        let live = self.live.is_some();
        let owner = cx.entity().downgrade();
        let chat_id = chat.map(|c| c.id);
        // What the entries were built for: a click acts on that chat on
        // that screen, or not at all.
        let epoch = self.screen_epoch();
        let is_secret = chat.is_some_and(|c| matches!(c.kind, ChatKind::Secret { .. }));
        let ttl_ready = chat.is_some_and(|c| {
            if is_secret {
                c.can_post()
            } else {
                // tdesktop's "Auto-Delete" item: private chats, basic groups
                // and supergroups/channels where the user can change info.
                quill::auto_delete::can_edit_regular_ttl(quill::auto_delete::TtlFacts {
                    kind: &c.kind,
                    can_change_info: c.can_change_info(),
                }) && c.supported()
            }
        });
        let discussion = chat_id.and_then(|id| session?.discussion_chat_id(id));
        // tdesktop hides "Export chat history" for chats with protected content.
        let exportable = live
            && chat_id.is_some_and(|id| session.is_some_and(|s| !s.chat_has_protected_content(id)));
        // "View as Topics" / "View as Messages" for a forum without tabs
        // (tdesktop `addViewAsTopics`), and "View as Chats" / "View as
        // Messages" for Saved Messages.
        let view_toggle: Option<&'static str> = chat_id.and_then(|id| {
            let session = session?;
            let as_topics = session.chat_views_as_topics(id);
            if session.is_saved_messages(id) {
                return Some(if as_topics {
                    tr(keys::Q_CHAT_VIEW_AS_MESSAGES)
                } else {
                    tr(keys::Q_CHAT_VIEW_AS_CHATS)
                });
            }
            (chat?.is_forum_chat()
                && !session.subsection_tabs_used_for(id)
                && session.open_forum_topic().is_none())
            .then_some(if as_topics {
                tr(keys::Q_CHAT_VIEW_AS_MESSAGES)
            } else {
                tr(keys::Q_CHAT_VIEW_AS_TOPICS)
            })
        });
        let supergroup_stats = chat.is_some_and(|c| match c.kind {
            ChatKind::Supergroup { supergroup_id, .. } => session
                .and_then(|s| s.supergroup_full_info(supergroup_id))
                .is_some_and(|info| info.can_get_statistics),
            _ => false,
        });
        let can_view_revenue = chat.is_some_and(|c| match c.kind {
            ChatKind::Supergroup { supergroup_id, .. } => session
                .and_then(|s| s.supergroup_full_info(supergroup_id))
                .is_some_and(|info| {
                    info.admin.can_get_revenue_statistics
                        || info.admin.can_get_star_revenue_statistics
                }),
            _ => false,
        });
        let private_user = chat_id.and_then(|id| session?.private_chat_user_id(id));
        let is_direct_messages =
            chat_id.is_some_and(|id| session.is_some_and(|s| s.direct_messages_role(id).is_some()));
        let can_clear_history =
            chat.is_some_and(|c| c.can_be_deleted_only_for_self || c.can_be_deleted_for_all_users);
        let still_in = chat.is_some_and(|c| {
            !matches!(
                c.member_status(),
                Some(ChannelMemberStatus::Left | ChannelMemberStatus::Banned)
            )
        });
        let exit_entry = chat.and_then(|c| {
            if is_direct_messages {
                return None;
            }
            let entry = exit_entry(&c.kind, still_in)?;
            match entry {
                ExitEntry::DeleteChat | ExitEntry::DeleteAndLeave if !can_clear_history => None,
                _ => Some(entry),
            }
        });
        let entries = chat
            .map(|c| {
                header_entries(&HeaderFacts {
                    kind: &c.kind,
                    is_self: private_user.is_some()
                        && private_user == session.and_then(|s| s.my_user_id),
                    is_bot: private_user.is_some_and(|u| session.is_some_and(|s| s.is_bot_user(u))),
                    live,
                    can_post: c.can_post(),
                    polls_allowed: session
                        .is_some_and(|s| s.chat_takes_polls(c) && s.may_send_polls(c)),
                    can_be_reported: c.can_be_reported && live,
                    can_get_statistics: supergroup_stats,
                    can_view_revenue,
                    exportable,
                    can_translate: self.chat_translate_menu_offered(c.id),
                    has_view_toggle: view_toggle.is_some(),
                    can_create_topic: live
                        && c.is_forum_chat()
                        && session.is_some_and(|s| s.chat_can_manage_topics(c.id)),
                    has_discussion: discussion.is_some(),
                    auto_delete_ready: ttl_ready,
                    can_delete_by_date: self.delete_by_date_plan_for(c).is_some(),
                    gifts_ok: live
                        && (matches!(c.kind, ChatKind::Private { user_id } if user_id.0 > 0)
                            || matches!(
                                c.kind,
                                ChatKind::Supergroup {
                                    is_channel: true,
                                    ..
                                }
                            )),
                    can_send_money: private_user.is_some_and(|user| {
                        session.is_some_and(|s| s.ton_wallet.profile_address(user).is_some())
                    }),
                    new_window: self.can_open_chat_window(c),
                    agent_access: crate::ui::agent_state::sees_agents(),
                    is_direct_messages,
                    can_clear_history,
                    exit_entry,
                })
            })
            .unwrap_or_default();
        let anchor = self.header_menu_anchor();
        let icons = entries
            .iter()
            .map(|entry| self.header_menu_icon(entry_icon(*entry, muted, archived)))
            .collect::<Vec<_>>();
        Button::new("chat-more-menu")
            .icon(gpui_kit::assets::IconName::EllipsisVertical)
            .ghost()
            .accessibility_label(tr(keys::Q_CHAT_CHAT_ACTIONS))
            .on_click(|event, window, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) {
                    window.dispatch_action(
                        Box::new(gpui_kit::base::actions::Confirm { secondary: false }),
                        cx,
                    );
                }
            })
            .dropdown_menu_with_anchor(anchor, move |mut menu, _, _| {
                for (entry, icon) in entries.iter().zip(icons.iter().copied()) {
                    let (label, action) =
                        entry_label(*entry, muted, archived, view_toggle, is_secret);
                    let owner = owner.clone();
                    let entry = *entry;
                    let item = PopupMenuItem::new(label);
                    let item = match icon {
                        Some(icon) => item.icon(icon),
                        None => item,
                    };
                    let item = if matches!(entry, HeaderEntry::ExitChat(_)) {
                        item.danger()
                    } else {
                        item
                    };
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            let Some(chat_id) = chat_id else {
                                return;
                            };
                            // Another chat opened (a notification, Alt+Down,
                            // a link) or the account switched while the
                            // popup was up: its entries are not for this one.
                            if this.screen_epoch() != epoch
                                || this.session().and_then(|s| s.open_chat_id()) != Some(chat_id)
                            {
                                return;
                            }
                            match action {
                                Some(action) => this.navigate(action, window, cx),
                                None => {
                                    this.run_header_entry(entry, chat_id, discussion, window, cx)
                                }
                            }
                        });
                    }));
                }
                menu
            })
            .into_any_element()
    }

    /// The entries that are not a plain `NavigationAction`.
    fn run_header_entry(
        &mut self,
        entry: HeaderEntry,
        chat_id: ChatId,
        discussion: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match entry {
            HeaderEntry::ViewProfile(_) => {
                if let Some(target) = self.session().and_then(|s| s.chat_info_target(chat_id)) {
                    self.open_info_panel_target(target, window, cx);
                }
            }
            HeaderEntry::Boost(_) => self.open_boost_box_for(chat_id, cx),
            HeaderEntry::Statistics => {
                self.open_info_panel_target(InfoPanelTarget::Statistics(chat_id.0), window, cx);
            }
            HeaderEntry::Monetization => self.open_earn(
                quill::earn::EarnPanel::Revenue {
                    peer: quill::earn::EarnPeer::Chat(chat_id.0),
                    screen: quill::earn::EarnScreen::Monetization,
                },
                window,
                cx,
            ),
            HeaderEntry::CreatePoll => self.open_poll_dialog(window, cx),
            HeaderEntry::Wallpaper => self.open_chat_look_dialog(chat_id.0, cx),
            HeaderEntry::Report => self.open_message_report(chat_id, Vec::new(), cx),
            HeaderEntry::ViewDiscussion => {
                if let Some(discussion) = discussion {
                    self.select_listed_chat(ChatId(discussion), window, cx);
                }
            }
            HeaderEntry::AutoDelete => self.open_ttl_picker(chat_id, cx),
            HeaderEntry::DeleteByDate => self.open_delete_by_date_calendar(chat_id, cx),
            HeaderEntry::Translate => {
                // Shown again: the Hide's answer no longer matters.
                self.forget_hide();
                self.set_translate_bar_hidden(chat_id, false, cx);
            }
            HeaderEntry::SendMoney => self.show_wallet_notice(WalletSurface::SendMoney, cx),
            HeaderEntry::CloseSecretChat => self.open_close_secret_chat_confirm(chat_id, cx),
            HeaderEntry::AgentAccess => self.open_agent_access_for_chat(chat_id.0, cx),
            HeaderEntry::ClearHistory => self.open_clear_history_box(chat_id, window, cx),
            HeaderEntry::ExitChat(ExitEntry::Leave { .. }) => {
                self.open_leave_chat_confirm(chat_id, cx)
            }
            HeaderEntry::ExitChat(ExitEntry::DeleteChat | ExitEntry::DeleteAndLeave) => {
                self.open_delete_chat_confirm(chat_id, cx)
            }
            _ => {}
        }
        cx.notify();
    }
}

/// The label of an entry and, when an existing `NavigationAction` handles
/// it, that action.
/// Each entry's icon, as the chat row's and the message's menus carry
/// theirs (Telegram Desktop's top bar menu has one on every row).
fn entry_icon(entry: HeaderEntry, muted: bool, archived: bool) -> IconName {
    match entry {
        HeaderEntry::Mute if muted => IconName::Bell,
        HeaderEntry::Mute => IconName::BellOff,
        HeaderEntry::NewTopic => IconName::MessageCirclePlus,
        HeaderEntry::ViewProfile(_) => IconName::CircleUser,
        HeaderEntry::ViewAsTopics => IconName::List,
        HeaderEntry::Boost(_) => IconName::Gem,
        HeaderEntry::CreatePoll => IconName::ChartBar,
        HeaderEntry::Wallpaper => IconName::Image,
        HeaderEntry::ViewDiscussion => IconName::MessagesSquare,
        HeaderEntry::Export => IconName::Download,
        HeaderEntry::Translate => IconName::Languages,
        HeaderEntry::Report => IconName::Flag,
        HeaderEntry::Archive if archived => IconName::ArchiveRestore,
        HeaderEntry::Archive => IconName::Archive,
        HeaderEntry::Folders => IconName::Folder,
        HeaderEntry::SharedMedia => IconName::Images,
        HeaderEntry::Statistics => IconName::ChartColumn,
        HeaderEntry::Monetization => IconName::CircleDollarSign,
        HeaderEntry::AutoDelete => IconName::Clock,
        HeaderEntry::DeleteByDate => IconName::Calendar,
        HeaderEntry::ReceivedGifts | HeaderEntry::Gift => IconName::Gift,
        HeaderEntry::SendMoney => IconName::Coins,
        HeaderEntry::NewWindow => IconName::ExternalLink,
        HeaderEntry::AgentAccess => IconName::Bot,
        HeaderEntry::CloseSecretChat => IconName::Lock,
        HeaderEntry::ClearHistory => IconName::Eraser,
        HeaderEntry::ExitChat(ExitEntry::Leave { .. }) => IconName::LogOut,
        HeaderEntry::ExitChat(ExitEntry::DeleteChat | ExitEntry::DeleteAndLeave) => IconName::Trash,
    }
}

fn entry_label(
    entry: HeaderEntry,
    muted: bool,
    archived: bool,
    view_toggle: Option<&'static str>,
    _is_secret: bool,
) -> (&'static str, Option<NavigationAction>) {
    use NavigationAction as N;
    match entry {
        HeaderEntry::Mute => (
            if muted {
                tr(keys::Q_CHAT_UNMUTE_NOTIFICATIONS)
            } else {
                tr(keys::Q_CHAT_MUTE_NOTIFICATIONS)
            },
            Some(N::ChatMute),
        ),
        HeaderEntry::NewTopic => (tr(keys::Q_CHAT_NEW_TOPIC), Some(N::NewTopic)),
        HeaderEntry::ViewProfile(label) => (label, None),
        HeaderEntry::ViewAsTopics => (
            view_toggle.unwrap_or(tr(keys::Q_CHAT_VIEW_AS_TOPICS)),
            Some(N::ViewAsTopics),
        ),
        HeaderEntry::Boost(label) => (label, None),
        HeaderEntry::CreatePoll => (tr(keys::Q_CHAT_CREATE_POLL), None),
        HeaderEntry::Wallpaper => (tr(keys::CHAT_THEME_WALLPAPER), None),
        HeaderEntry::ViewDiscussion => (tr(keys::Q_CHAT_VIEW_DISCUSSION), None),
        HeaderEntry::Export => (tr(keys::PROFILE_EXPORT_CHAT), Some(N::ExportChat)),
        HeaderEntry::Translate => (tr(keys::CONTEXT_TRANSLATE), None),
        HeaderEntry::Report => (tr(keys::Q_CHAT_REPORT), None),
        HeaderEntry::Archive => (
            if archived {
                tr(keys::Q_CHAT_UNARCHIVE_CHAT)
            } else {
                tr(keys::SHORTCUTS_ARCHIVE_CHAT)
            },
            Some(N::ChatArchive),
        ),
        HeaderEntry::Folders => (tr(keys::FILTERS_MENU_ADD), Some(N::ChatFolders)),
        HeaderEntry::SharedMedia => (tr(keys::Q_CHAT_SHARED_MEDIA), Some(N::SharedMedia)),
        HeaderEntry::Statistics => (tr(keys::Q_CHAT_STATISTICS), None),
        HeaderEntry::Monetization => (tr(keys::Q_CHAT_MONETIZATION), None),
        HeaderEntry::AutoDelete => (tr(keys::MANAGE_MESSAGES_TTL_MENU), None),
        HeaderEntry::DeleteByDate => (tr(keys::Q_CHAT_CLEAR_HISTORY_BY_DATE), None),
        HeaderEntry::ReceivedGifts => (tr(keys::Q_CHAT_RECEIVED_GIFTS), Some(N::ChatGifts)),
        HeaderEntry::Gift => (tr(keys::Q_CHAT_SEND_A_GIFT), Some(N::SendGift)),
        HeaderEntry::SendMoney => (tr(keys::WALLET_PROFILE_SEND_MONEY), None),
        HeaderEntry::NewWindow => (tr(keys::CONTEXT_NEW_WINDOW), Some(N::NewWindow)),
        HeaderEntry::AgentAccess => (tr(keys::Q_AGENT_ACCESS), None),
        HeaderEntry::CloseSecretChat => (tr(keys::Q_CHAT_CLOSE_SECRET_CHAT), None),
        HeaderEntry::ClearHistory => (tr(keys::Q_CHAT_CLEAR_HISTORY), None),
        HeaderEntry::ExitChat(ExitEntry::DeleteChat) => (tr(keys::Q_CHAT_DELETE_CHAT), None),
        HeaderEntry::ExitChat(ExitEntry::DeleteAndLeave) => {
            (tr(keys::PROFILE_CLEAR_AND_EXIT), None)
        }
        HeaderEntry::ExitChat(ExitEntry::Leave { channel: true }) => {
            (tr(keys::PROFILE_LEAVE_CHANNEL), None)
        }
        HeaderEntry::ExitChat(ExitEntry::Leave { channel: false }) => {
            (tr(keys::PROFILE_LEAVE_GROUP), None)
        }
    }
}
