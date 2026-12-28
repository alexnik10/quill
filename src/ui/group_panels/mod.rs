//! info panels (user/supergroup/community).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_row::initials_avatar;
use super::chat_row::{chat_avatar, compact_count};
use super::pressable::action_row;
use super::profile_panels::{CopyAction, copy_menu};
use super::*;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with, trn, trn_with};
use quill::local_path::sandboxed_display_path;
use quill::state::{InfoPanelTarget, SupergroupMembersFetch};
use quill::state::{ProfileChatsKind, Session};
use quill::telegram::envelope::ChatKind;
use std::path::PathBuf;
/// Parity slice: data for the channel/supergroup conversation header —
/// primary @username, subscriber/member count, and the linked discussion
/// chat id (`linked_chat_id`, 0 = none).
pub(super) struct SupergroupHeaderExtras {
    pub(super) is_channel: bool,
    pub(super) username: Option<String>,
    pub(super) member_count: Option<i32>,
    /// Members online (groups, while open); 0 when unknown.
    pub(super) online_count: i32,
}

impl QuillApp {
    /// Slice G2: the info panel's Boost button opens the boost box, where
    /// the boost itself needs one more click.
    pub(super) fn boost_channel(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        self.open_boost_box_for(chat_id, cx);
    }

    /// Slice G10: community info panel body (delegates to
    /// dialogs/community.rs so this file only holds the thin method).
    pub(super) fn community_info_panel(
        &self,
        community_id: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        community::render_community_info_panel(self, community_id, cx)
    }

    pub(super) fn open_user_panel(
        &mut self,
        user_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_info_panel_target(InfoPanelTarget::User(user_id), window, cx);
    }

    /// Open an info panel: set the target, then fetch its data on the live
    /// path (full info + profile photo for users, full info for
    /// supergroups). The demo path only sets the target — the fixture
    /// pre-seeds the data.
    pub(super) fn open_info_panel_target(
        &mut self,
        target: InfoPanelTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only the main window draws the info column (chat windows leave
        // it out): asked from a chat window (View Profile, Statistics, a
        // viewer's sender name), it opens there, brought forward, and its
        // search fields are built with the main window. It stays about the
        // chat and topic that window shows.
        let subject = self.panel_subject_here();
        if self.hand_to_main_window(cx, move |app, window, cx| {
            app.open_info_panel_for(target, subject, window, cx);
        }) {
            return;
        }
        self.open_info_panel_for(target, None, window, cx);
    }

    /// What a panel opened from this window is about: a chat window's chat
    /// and topic, or (in the main window) whatever the view shows.
    pub(super) fn panel_subject_here(&self) -> Option<(ChatId, quill::ids::TopicId)> {
        self.windows.scope?;
        let session = self.session()?;
        let chat_id = session.open_chat_id()?;
        Some((chat_id, session.open_topic_scope(chat_id)))
    }

    /// [`Self::open_info_panel_target`], in the main window.
    pub(super) fn open_info_panel_for(
        &mut self,
        target: InfoPanelTarget,
        subject: Option<(ChatId, quill::ids::TopicId)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.profile_modal_replaced_by(target);
        self.forget_emoji_access_shown();
        if let InfoPanelTarget::User(user_id) = target {
            self.reset_common_groups_search(user_id, window, cx);
        }
        // Phase D3a: resolve the chat for a supergroup info-panel target
        // before the live driver is borrowed mutably below.
        let invite_panel_chat_id = match target {
            InfoPanelTarget::Supergroup(supergroup_id) => self.session().and_then(|session| {
                session.chats.values().find_map(|chat| match chat.kind {
                    ChatKind::Supergroup {
                        supergroup_id: id, ..
                    } if id == supergroup_id => Some(chat.id),
                    _ => None,
                })
            }),
            _ => None,
        };
        // Slice G1: resolve the basic-group chat before the driver
        // borrow below.
        let g1_basic_chat = match target {
            InfoPanelTarget::BasicGroup(basic_group_id) => self.session().and_then(|session| {
                session.chats.values().find_map(|chat| match chat.kind {
                    ChatKind::BasicGroup { basic_group_id: id } if id == basic_group_id => {
                        Some(chat.id)
                    }
                    _ => None,
                })
            }),
            _ => None,
        };
        if let Some(live) = self.live.as_mut() {
            live.driver.set_info_panel(Some(target));
            live.driver.session.users_state.panel_subject = subject;
            // The Fragment address and number prefixes come from the app config.
            let _ = live.driver.ensure_earn_app_config();
            // Shared-media counts for the open chat (Telegram Desktop's
            // "N photos · N videos …" rows).
            if !matches!(
                target,
                InfoPanelTarget::Statistics(_)
                    | InfoPanelTarget::Community(_)
                    | InfoPanelTarget::Earn(_)
            ) && let Some(chat_id) = live.driver.session.panel_chat()
            {
                let _ = live.driver.fetch_chat_media_counts(chat_id);
            }
            let stats_dark = super::chat_theme::is_dark_palette();
            let fetch = match target {
                InfoPanelTarget::User(user_id) => {
                    // The saved music behind the profile's music button.
                    let _ = live.driver.fetch_playlist(user_id, false);
                    let _ = live.driver.fetch_user_ton_wallet_address(user_id);
                    let _ = live.driver.ensure_private_chat(user_id);
                    // B10: the groups you share with the user, listed under
                    // the media counts (yourself has none).
                    if live.driver.session.my_user_id != Some(user_id) {
                        let _ = live.driver.fetch_groups_in_common(user_id);
                    }
                    // The cover's story ring, for someone outside the story
                    // lists TDLib keeps current.
                    if !live.driver.session.stories.tray.contains_key(&user_id) {
                        let _ = live.driver.get_chat_active_stories(ChatId(user_id));
                    }
                    live.driver.fetch_user_full_info(user_id).map(|_| ())
                }
                // The Saved Messages cover counts its chats.
                InfoPanelTarget::SavedMessages => live.driver.load_saved_topics().map(|_| ()),
                InfoPanelTarget::Supergroup(supergroup_id) => {
                    let mut result = live
                        .driver
                        .fetch_supergroup_full_info(supergroup_id)
                        .map(|_| ());
                    if let Some(chat_id) = invite_panel_chat_id {
                        // Phase D3a: invite-link / join-request lists for
                        // admins; the driver no-ops when the
                        // `can_invite_users` gate is closed.
                        // Phase D3b: administrator list, ahead of its use
                        // only for a viewer who may change it; the
                        // Administrators page asks for itself.
                        let admins = if live.driver.session.chat_can_manage_admins(chat_id) {
                            live.driver.fetch_chat_administrators(chat_id).map(|_| ())
                        } else {
                            Ok(())
                        };
                        for fetch in [
                            live.driver.fetch_chat_invite_links(chat_id).map(|_| ()),
                            live.driver.fetch_chat_join_requests(chat_id).map(|_| ()),
                            // B8: other admins' link counts (owner only).
                            live.driver
                                .fetch_chat_invite_link_counts(chat_id)
                                .map(|_| ()),
                            admins,
                        ] {
                            if fetch.is_err() {
                                result = fetch;
                            }
                        }
                        // Slice G2: channel boost status (channels only;
                        // cached and deduped by the driver).
                        let is_channel =
                            live.driver
                                .session
                                .chats
                                .get(&chat_id.0)
                                .is_some_and(|chat| {
                                    matches!(
                                        chat.kind,
                                        ChatKind::Supergroup {
                                            is_channel: true,
                                            ..
                                        }
                                    )
                                });
                        if is_channel && let Err(err) = live.driver.fetch_chat_boost_status(chat_id)
                        {
                            result = Err(err);
                        }
                        // B10: similar channels (cached and deduped by the
                        // driver; best-effort, the section just stays out).
                        if is_channel {
                            let _ = live.driver.fetch_similar_chats(chat_id);
                        }
                        // Slice G2: welcome-message pack for admins who may
                        // send them (the driver dedupes on a cached pack).
                        if live.driver.session.chat_can_send_welcome_messages(chat_id)
                            && let Err(err) = live.driver.load_chat_welcome_messages(chat_id)
                        {
                            result = Err(err);
                        }
                    }
                    result
                }
                // The graphs' colors follow the theme (`is_dark`).
                InfoPanelTarget::Statistics(chat_id) => live
                    .driver
                    .fetch_chat_statistics(ChatId(chat_id), stats_dark)
                    .map(|_| ()),
                // Slice G1: basic-group member list; the chat lookup
                // happened before the driver borrow.
                InfoPanelTarget::BasicGroup(_) => match g1_basic_chat {
                    Some(chat_id) => live.driver.fetch_basic_group_members(chat_id).map(|_| ()),
                    None => Ok(()),
                },
                // Slice G10: community full info (cached + deduped by
                // the driver); the answer is the `communityFullInfo` pack.
                InfoPanelTarget::Community(community_id) => live
                    .driver
                    .get_community_full_info(community_id)
                    .map(|_| ()),
                // Loaded below, once the driver borrow ends.
                InfoPanelTarget::Earn(_) => Ok(()),
            };
            if let Err(err) = fetch {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_GROUP_INFO,
                    &err,
                )));
            } else if let InfoPanelTarget::User(user_id) = target
                && let Err(err) = live.driver.download_user_photo(user_id)
            {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_GROUP_PHOTO,
                    &err,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.set_open_info_panel(Some(target));
        }
        if let InfoPanelTarget::Earn(panel) = target {
            self.load_earn_panel(panel, super::chat_theme::is_dark_palette());
        }
        // Slice G2: the event-log section's search box (created lazily;
        // its value syncs to the panel chat's stored query). The per-admin
        // filter lives in the session and follows the chat.
        if let Some(chat_id) = invite_panel_chat_id {
            self.ensure_event_log_search(chat_id, window, cx);
        }
        self.inline_members_opened(target, window, cx);
        cx.notify();
    }

    pub(super) fn close_info_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.set_info_panel(None);
        } else if let Some(session) = self.demo_session.as_mut() {
            session.users_state.open_info_panel = None;
        }
        self.common_groups.close();
        self.forget_emoji_access_shown();
        self.reset_bot_widget_standard_info();
        // The members block belongs to the panel that closed.
        self.inline_members.reset();
        cx.notify();
    }

    /// Right-side info panel for the open `InfoPanelTarget` (user profile
    /// or group info). Rendered next to the conversation in the shell.
    /// Telegram Desktop's shared-media rows ("161 photos", "10 videos" …,
    /// "6 groups in common") for the open chat; a row opens that tab of
    /// the shared-media gallery. `None` until a count arrives.
    pub(super) fn media_counts_section(
        &self,
        groups_in_common: i32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use quill::state::SharedMediaTab;
        let session = self.session()?;
        // The counts belong to the open chat: they describe the panel's
        // peer only when the panel is that chat's own (not a group
        // member's profile opened from a sender avatar).
        let counts = session
            .panel_chat()
            .filter(|chat_id| {
                let open = self.shown_info_target();
                session.chat_info_target(*chat_id) == open
                    || session.info_panel_target_for_chat(*chat_id) == open
            })
            .and_then(|chat_id| {
                let scope = session.media_scope(chat_id);
                session.media.chat_media_counts.get(&(chat_id.0, scope))
            });
        let icons = [
            IconName::Image,
            IconName::Video,
            IconName::File,
            IconName::AudioLines,
            IconName::Link,
            IconName::Mic,
            IconName::Film,
        ];
        let tabs = [
            SharedMediaTab::Photos,
            SharedMediaTab::Videos,
            SharedMediaTab::Files,
            SharedMediaTab::Music,
            SharedMediaTab::Links,
            SharedMediaTab::Voice,
            SharedMediaTab::Gifs,
        ];
        let mut rows: Vec<AnyElement> = Vec::new();
        for (index, (_, key)) in quill::telegram::requests::MEDIA_COUNT_FILTERS
            .iter()
            .enumerate()
        {
            let Some(&count) = counts
                .and_then(|counts| counts.get(&(index as u8)))
                .filter(|count| **count > 0)
            else {
                continue;
            };
            let (Some(&tab), Some(&icon)) = (tabs.get(index), icons.get(index)) else {
                continue;
            };
            rows.push(
                action_row(
                    ("info-media-count", index as u64),
                    Some(icon),
                    trn_with(*key, count, &[("count", &compact_count(count))]),
                    false,
                    cx,
                )
                .debug_selector(move || format!("info-media-count-{index}"))
                .on_click(cx.listener(move |this, _, _, cx| this.open_shared_media_tab(tab, cx)))
                .into_any_element(),
            );
        }
        if groups_in_common > 0 {
            rows.push(
                action_row(
                    "info-groups-in-common",
                    Some(IconName::Users),
                    quill::lang::trn(keys::PROFILE_COMMON_GROUPS, groups_in_common),
                    false,
                    cx,
                )
                .into_any_element(),
            );
        }
        (!rows.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap_0p5()
                .pt_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .children(rows)
                .into_any_element()
        })
    }

    /// Open the shared-media gallery on `tab`.
    pub(super) fn open_shared_media_tab(
        &mut self,
        tab: quill::state::SharedMediaTab,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            if let Err(err) = live.driver.open_panel_media(tab) {
                let _ = err;
                self.set_note(StatusNote::error(tr(
                    keys::Q_OPS_COULD_NOT_OPEN_SHARED_MEDIA,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut()
            && let Some(chat_id) = session.panel_chat()
        {
            let topic = session.media_scope(chat_id);
            session.media.shared_media.open_scoped(chat_id, topic, tab);
            session.media.shared_media.select_tab_dropping_search(tab);
        }
        cx.notify();
    }

    /// The info panel is in the right column.
    pub(super) fn info_panel_open(&self) -> bool {
        !self.profile_modal_active()
            && !self.earn_layer_open()
            && self
                .session()
                .is_some_and(|s| s.users_state.open_info_panel.is_some())
    }

    /// The info panel target on screen: the open one, or the one sliding
    /// out with the side column after it closed (`panel_reveal`).
    pub(super) fn shown_info_target(&self) -> Option<InfoPanelTarget> {
        self.session()?
            .users_state
            .open_info_panel
            .or_else(|| self.drawn_panels().info)
    }

    pub(super) fn info_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.drawn_panels().info?;
        self.info_panel_body(cx)
    }

    /// `info_panel` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    /// The outer function repeats this body's first check; keep the two in step.
    #[inline(never)]
    fn info_panel_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // A profile opened from a sender avatar is presented as a modal
        // layer (`profile_modal_overlay`), not in the right column.
        // Earn pages open in their own layer (`earn_layer`).
        self.drawn_panels().info?;
        let (title, content) = self.info_panel_parts(cx)?;
        // Its width is the shell's (`shell_layout`).
        Some(
            div()
                .id("info-panel")
                .flex_1()
                .min_w_0()
                .h_full()
                .map(|this| {
                    crate::ui::chrome::frames::panel_frame(
                        this,
                        &self.chrome(),
                        cx.theme(),
                        self.card_glass(cx).as_ref(),
                    )
                })
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_2()
                        .map(|this| {
                            crate::ui::chrome::frames::panel_header_rule(
                                this,
                                &self.chrome(),
                                cx.theme(),
                            )
                        })
                        .child(div().font_semibold().child(title))
                        .child(
                            Button::new("info-panel-close")
                                .accessibility_label(tr(keys::Q_PEOPLE_CLOSE_INFORMATION_PANEL))
                                .icon(IconName::X)
                                .ghost()
                                .tooltip(tr(keys::Q_PEOPLE_CLOSE_PANEL))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_info_panel(cx);
                                })),
                        ),
                )
                // Phase B2: the content scrolls — the encryption-key
                // section can push a contact panel past the window
                // height. Bot profile widget pages manage their own scroll
                // area so the sticky Start bar stays pinned at the bottom.
                .child(if self.showing_bot_widget_page() {
                    div()
                        .id("info-panel-body")
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(content)
                        .into_any_element()
                } else {
                    div()
                        .id("info-panel-body")
                        .debug_selector(|| "info-panel-body".into())
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .with_scrollbar()
                        .child(content)
                        .into_any_element()
                })
                .into_any_element(),
        )
    }

    /// Title and content of the open info panel, shared by the right
    /// column and the profile modal.
    pub(super) fn info_panel_parts(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(&'static str, AnyElement)> {
        let target = self.shown_info_target()?;
        if let Some(content) = self.topic_info_panel(target, cx) {
            return Some((tr(keys::Q_PEOPLE_TOPIC_INFO), content));
        }
        let (title, content) = match target {
            InfoPanelTarget::User(user_id) => (
                tr(person_info_title(self.session()?, user_id)),
                self.user_info_panel(user_id, cx),
            ),
            InfoPanelTarget::SavedMessages => (
                tr(keys::SAVED_MESSAGES),
                self.saved_messages_cover(cx)
                    .children(self.media_counts_section(0, cx))
                    .into_any_element(),
            ),
            InfoPanelTarget::Supergroup(supergroup_id) => (
                tr(supergroup_info_title(self.session()?, supergroup_id)),
                self.supergroup_info_panel(supergroup_id, cx),
            ),
            // Slice G1: basic-group info panel (members, permissions,
            // invite link, leave/delete).
            InfoPanelTarget::BasicGroup(basic_group_id) => (
                tr(keys::INFO_GROUP_TITLE),
                self.basic_group_info_panel(basic_group_id, cx),
            ),
            // Phase D2: channel/group statistics view.
            InfoPanelTarget::Statistics(chat_id) => (
                tr(keys::Q_PEOPLE_STATISTICS),
                self.chat_statistics_panel(chat_id, cx),
            ),
            // Slice G10: community info (name edit, counts, chats).
            InfoPanelTarget::Community(community_id) => (
                tr(keys::Q_PEOPLE_COMMUNITY_INFO),
                self.community_info_panel(community_id, cx),
            ),
            InfoPanelTarget::Earn(panel) => (
                panel.title(),
                div()
                    .children(self.earn_panel(panel, cx))
                    .into_any_element(),
            ),
        };
        let content = match self.back_to_topic_row(target, cx) {
            Some(back) => div()
                .flex()
                .flex_col()
                .w_full()
                .child(back)
                .child(content)
                .into_any_element(),
            None => content,
        };
        Some((title, content))
    }
}

/// `+15550101031` → `+1 555 010 1031`-style grouping for readability;
/// numbers that don't look like E.164 pass through unchanged.
pub(in crate::ui) fn format_phone(raw: &str) -> String {
    // Grouping by country code, as Telegram's phone formatter does for the
    // common ones; other codes keep their digits.
    const PATTERNS: [(&str, &[usize]); 14] = [
        ("1", &[3, 3, 4]),
        ("7", &[3, 3, 2, 2]),
        ("20", &[2, 4, 4]),
        ("33", &[1, 2, 2, 2, 2]),
        ("34", &[3, 3, 3]),
        ("39", &[3, 3, 4]),
        ("44", &[4, 6]),
        ("49", &[3, 4, 4]),
        ("55", &[2, 5, 4]),
        ("61", &[1, 4, 4]),
        ("86", &[3, 4, 4]),
        ("91", &[5, 5]),
        ("380", &[2, 3, 2, 2]),
        ("972", &[2, 3, 4]),
    ];
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 7 || digits.len() > 15 {
        return raw.to_string();
    }
    for (code, groups) in PATTERNS {
        let rest = match digits.strip_prefix(code) {
            Some(rest) if rest.len() == groups.iter().sum::<usize>() => rest,
            _ => continue,
        };
        let mut out = format!("+{code}");
        let mut at = 0;
        for len in groups {
            out.push(' ');
            out.push_str(rest.get(at..at + len).unwrap_or_default());
            at += len;
        }
        return out;
    }
    format!("+{digits}")
}

/// "July 30, 1965 (61 years old)" — Telegram Desktop's birthday row.
pub(super) fn format_birthday(date: quill::telegram::envelope::Birthdate) -> String {
    let month = quill::local_time::month_name(date.month);
    match date.year {
        Some(year) => {
            let today = quill::local_time::civil_local(quill::local_time::now_unix());
            let mut age = today.year as i32 - year;
            if (today.month, today.day) < (date.month, date.day) {
                age -= 1;
            }
            let age = trn(keys::Q_PEOPLE_AGE_YEARS, age);
            tr_with(
                keys::Q_PEOPLE_YEARS_OLD,
                &[
                    ("month", month),
                    ("day", &date.day.to_string()),
                    ("year", &year.to_string()),
                    ("age", &age),
                ],
            )
        }
        None => tr_with(
            keys::MONTH_DAY,
            &[("month", month), ("day", &date.day.to_string())],
        ),
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod info_title_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod invite_disclosure_tests;
mod link_rows;
mod topic_panel;
mod user_info_panel;

/// The info panel title of a person (`Info::Profile::Widget::title`):
/// Bot Info for a bot, else User Info, yourself included (Saved Messages
/// titles only the Saved Messages chat's info).
pub(super) fn person_info_title(session: &Session, user_id: i64) -> quill::lang::Key {
    if session
        .user(user_id)
        .is_some_and(|u| u.is_bot && !u.is_support)
    {
        keys::INFO_BOT_TITLE
    } else {
        keys::INFO_USER_TITLE
    }
}

/// Group Info for a supergroup, Channel Info for a broadcast channel.
pub(super) fn supergroup_info_title(session: &Session, supergroup_id: i64) -> quill::lang::Key {
    if session.supergroup_is_channel(supergroup_id) {
        keys::INFO_CHANNEL_TITLE
    } else {
        keys::INFO_GROUP_TITLE
    }
}

#[cfg(test)]
mod tests {
    use super::{format_birthday, format_phone};

    #[test]
    fn a_birthday_reads_with_and_without_a_year() {
        let yearless = quill::telegram::envelope::Birthdate {
            day: 1,
            month: 1,
            year: None,
        };
        assert_eq!(format_birthday(yearless), "January 1");
        let dated = quill::telegram::envelope::Birthdate {
            day: 1,
            month: 1,
            year: Some(2000),
        };
        let text = format_birthday(dated);
        assert!(text.starts_with("January 1, 2000 ("), "{text}");
        assert!(text.ends_with(')'), "{text}");
    }

    #[test]
    fn phone_numbers_group_for_reading() {
        assert_eq!(format_phone("15550101031"), "+1 555 010 1031");
        assert_eq!(format_phone("+15550101031"), "+1 555 010 1031");
        assert_eq!(format_phone("+972502002287"), "+972 50 200 2287");
        assert_eq!(format_phone("442071838750"), "+44 2071 838750");
        // Unknown country codes keep their digits rather than guessing groups.
        assert_eq!(format_phone("3530861234567"), "+3530861234567");
        assert_eq!(format_phone("12"), "12");
    }
}
