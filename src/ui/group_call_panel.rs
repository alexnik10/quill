//! The voice / video chat window (tdesktop `Calls::Group::Panel`): a dark
//! 380 × 520 window of its own (wider when there's video).
//! - The title and participant count sit at the top.
//! - The members list sits on #2c333d: avatars, "speaking" in green,
//!   "listening" in blue, mic icons. Click a member for their actions.
//! - Video tiles go above the list.
//! - Along the bottom: Video, the big mute button and Leave. The mute
//!   button is a gradient disc that breathes while you're live: green
//!   when live, blue when muted, purple-red when an admin muted you.
//!
//! The window itself is `group_call_window.rs`; a live stream (RTMP) gets
//! the wide layout of `group_call_stream_layout.rs` instead of this one.
//! The window renders a body the app builds (elements are window-agnostic),
//! so every existing action and helper works from here.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::format_helpers::format_starts_in;
use super::group_call_members_view::{GroupCallMembers, ROW_HEIGHT, RowsPlace};
use super::nested_click::SwallowPress;
use super::pressable::PressableDiv;
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::state::ActiveGroupCall;

use crate::ui::app_theme::call_chrome;
use quill::lang::{Key, keys, tr, tr_with, trn};

/// lib_ui `colors.palette`.
pub(super) const BG: u32 = call_chrome::GROUP_SURFACE;
pub(super) const MEMBERS_BG: u32 = call_chrome::GROUP_RAISED;
pub(super) const MEMBERS_BG_OVER: u32 = call_chrome::GROUP_RAISED_OVER;
pub(super) const ACTIVE_FG: u32 = 0x4db8ff;
pub(super) const MEMBER_ACTIVE: u32 = 0x8deb90;
pub(super) const MEMBER_INACTIVE_ICON: u32 = 0x84888f;
pub(super) const MEMBER_INACTIVE_STATUS: u32 = 0x61c0ff;
pub(super) const LEAVE_BG: u32 = 0xf75c5c7f;
pub(super) const MEMBER_MUTED_ICON: u32 = 0xed7372;
pub(super) const MEMBER_NOT_JOINED: u32 = call_chrome::GROUP_MUTED;

const CARD_PADDING: f32 = 4.;
const INVITE_ROW_HEIGHT: f32 = 48.;

/// A member menu entry's effect.
pub(super) type MemberAction = Box<dyn Fn(&mut QuillApp, &mut Context<QuillApp>)>;

/// What the big button says and does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MuteButtonView {
    /// Not in the call yet.
    Join,
    Connecting,
    Live,
    Muted,
    /// An admin muted you; a click raises your hand.
    ForceMuted,
    HandRaised,
    /// A scheduled chat that hasn't started.
    Scheduled,
}

impl MuteButtonView {
    /// tdesktop's button gradients (`groupCallLive*`, `groupCallMuted*`,
    /// `groupCallForceMuted*`).
    fn colors(self) -> (u32, u32) {
        match self {
            MuteButtonView::Live => (0x0dcc39, 0x0bb6bd),
            MuteButtonView::Muted | MuteButtonView::Join | MuteButtonView::Scheduled => {
                (0x0992ef, 0x16ccfb)
            }
            MuteButtonView::ForceMuted | MuteButtonView::HandRaised => (0x9b52e9, 0xeb5353),
            MuteButtonView::Connecting => (0x5b6570, 0x6f7a86),
        }
    }

    fn label(self) -> &'static str {
        match self {
            MuteButtonView::Join => tr(keys::GROUP_CALL_JOIN),
            MuteButtonView::Connecting => tr(keys::GROUP_CALL_CONNECTING),
            MuteButtonView::Live => tr(keys::GROUP_CALL_YOU_ARE_LIVE),
            MuteButtonView::Muted => tr(keys::GROUP_CALL_UNMUTE),
            MuteButtonView::ForceMuted => tr(keys::GROUP_CALL_FORCE_MUTED),
            MuteButtonView::HandRaised => tr(keys::GROUP_CALL_RAISED_HAND),
            MuteButtonView::Scheduled => tr(keys::Q_AV_STARTS_SOON),
        }
    }

    fn sublabel(self) -> Option<&'static str> {
        match self {
            MuteButtonView::ForceMuted => Some(tr(keys::GROUP_CALL_FORCE_MUTED_SUB)),
            MuteButtonView::HandRaised => Some(tr(keys::Q_AV_WE_LET_THE_SPEAKERS_KNOW)),
            _ => None,
        }
    }

    fn icon(self) -> IconName {
        match self {
            MuteButtonView::Live => IconName::Mic,
            MuteButtonView::ForceMuted | MuteButtonView::HandRaised => IconName::Hand,
            MuteButtonView::Join | MuteButtonView::Scheduled => IconName::Phone,
            _ => IconName::MicOff,
        }
    }
}

/// `joining`: the join request is out (the Join press was taken), so the
/// button reads Connecting instead of inviting another press.
fn mute_state(call: &ActiveGroupCall, joining: bool) -> MuteButtonView {
    if call.scheduled_start_date > 0 && !call.is_joined {
        return MuteButtonView::Scheduled;
    }
    if !call.is_joined {
        return if joining {
            MuteButtonView::Connecting
        } else {
            MuteButtonView::Join
        };
    }
    let me = call.participants.iter().find(|p| p.is_current_user);
    let Some(me) = me.filter(|_| !call.reconnecting()) else {
        return MuteButtonView::Connecting;
    };
    if me.is_muted_for_all_users && !me.can_unmute_self {
        return if me.is_hand_raised {
            MuteButtonView::HandRaised
        } else {
            MuteButtonView::ForceMuted
        };
    }
    if call.is_muted_self {
        MuteButtonView::Muted
    } else {
        MuteButtonView::Live
    }
}

/// How far the mute button's halo has breathed out at `now_ms`, 0 to 1.
fn breath_at(now_ms: u64, state: MuteButtonView) -> f32 {
    let period = if state == MuteButtonView::Live {
        1100
    } else {
        2600
    };
    pulsating_between(0.0, 1.0)((now_ms % period) as f32 / period as f32)
}

impl QuillApp {
    /// The group call window's content, built with the app's context.
    pub(super) fn group_call_panel_body(
        &mut self,
        panel: EntityId,
        members: &Entity<GroupCallMembers>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(call) = self
            .session()
            .and_then(|s| s.calls.active_group_call.clone())
        else {
            return div()
                .size_full()
                .bg(call_chrome::group_surface())
                .into_any_element();
        };
        let state = mute_state(&call, call.transport.joining());
        let now = self.group_call_now_ms();
        let still = quill::power_saving::on(quill::power_saving::Flag::Calls);
        if !still {
            self.request_window_view_tick(panel, window, 30, cx);
        }
        let breath = (!still).then(|| breath_at(now, state));
        // Your own microphone: the ring follows the level while live.
        let (self_level, _) = self.group_call_self_level();
        let level_reach = (state == MuteButtonView::Live).then(|| {
            // Aimed again each frame: an unchanged target is not a new move.
            self.group_call
                .level_anim
                .retarget(self_level.clamp(0.0, 1.0), now);
            quill::calls::audio_level::halo_reach(self.group_call.level_anim.value(now))
        });
        let title = if call.title.is_empty() {
            if call.is_conference() {
                tr(keys::CONFCALL_JOIN_TITLE)
            } else if call.is_video_chat {
                tr(keys::MENU_START_GROUP_CALL_OPTIONS)
            } else {
                tr(keys::Q_AV_VOICE_CHAT_2)
            }
            .to_string()
        } else {
            call.title.clone()
        };
        let mut subtitle = match call.participant_count {
            1 => tr(keys::Q_AV_1_PARTICIPANT).to_string(),
            n => trn(keys::Q_AV_PARTICIPANTS, n),
        };
        if call.record_duration > 0 {
            subtitle.push_str(&tr_with(
                keys::Q_AV_RECORDING,
                &[(
                    "record_duration",
                    &(super::format_helpers::format_record_duration(call.record_duration))
                        .to_string(),
                )],
            ));
        }
        if state == MuteButtonView::Scheduled {
            subtitle = tr_with(
                keys::GROUP_CALL_STARTS_SHORT,
                &[(
                    "when",
                    &(format_starts_in(call.scheduled_start_date as i64)).to_string(),
                )],
            );
        }

        // Video tiles: every stream, yours included; one can be pinned.
        let tiles = self.group_call_tiles(&call, cx);

        let can_invite = call.is_joined && self.group_call_invite_row(&call).is_some();
        let invite_row = can_invite.then(|| {
            div()
                .id("group-call-invite")
                .role(Role::Button)
                .aria_label(tr(keys::GROUP_CALL_INVITE))
                .tab_index(0)
                .h(px(INVITE_ROW_HEIGHT))
                .flex_none()
                .px(px(14.))
                .flex()
                .items_center()
                .gap(px(14.))
                .cursor_pointer()
                .text_color(rgb(ACTIVE_FG))
                .hover(|style| style.bg(call_chrome::group_raised_over()))
                .on_click(cx.listener(|this, _, _, cx| this.group_call_invite_row_clicked(cx)))
                .child(
                    div()
                        .size(px(40.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::UserPlus).with_size(px(20.))),
                )
                .child(div().text_size(px(14.)).child(tr(keys::GROUP_CALL_INVITE)))
        });

        self.group_call.rows_place = RowsPlace {
            card_child: usize::from(tiles.is_some()),
            rows_top: CARD_PADDING + if can_invite { INVITE_ROW_HEIGHT } else { 0. },
        };
        let rows_height = call.participants.len() as f32 * ROW_HEIGHT;

        let members = div()
            .id("group-call-members")
            .flex_1()
            .min_h_0()
            .mx(px(16.))
            .overflow_y_scroll()
            .scrollbar_for(&self.group_call.panel_scroll)
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(tiles)
            .child(
                div()
                    .flex_shrink_0()
                    .rounded(px(12.))
                    .bg(call_chrome::group_raised())
                    .overflow_hidden()
                    .py(px(CARD_PADDING))
                    .children(invite_row)
                    .child(
                        members
                            .clone()
                            .cached(StyleRefinement::default().w_full().h(px(rows_height))),
                    )
                    .when(
                        !call.loaded_all_participants && call.participants.len() >= 100,
                        |this| {
                            this.child(
                                div()
                                    .id("group-call-more")
                                    // A page is on its way: a click asks for nothing more.
                                    .when(
                                        matches!(
                                            call.paging,
                                            quill::state::ParticipantPaging::Loading(_)
                                        ),
                                        |this| this.opacity(0.5),
                                    )
                                    .h(px(40.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .role(Role::Button)
                                    .tab_index(0)
                                    .pressable(cx.theme())
                                    .text_color(rgb(ACTIVE_FG))
                                    .text_size(px(13.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.load_more_group_call_participants(cx)
                                    }))
                                    .child(tr(keys::Q_AV_SHOW_MORE)),
                            )
                        },
                    ),
            )
            .when(
                self.call_view().is_some_and(|view| view.chat_shown),
                |this| {
                    this.child(
                        self.group_call_messages_section(div().id("group-call-chat"), &call, cx)
                            .rounded(px(12.))
                            .bg(call_chrome::group_raised())
                            .p(px(10.)),
                    )
                },
            );

        let header = div()
            .relative()
            .pt(px(10.))
            .pb(px(10.))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(white())
                    .max_w(px(260.))
                    .truncate()
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(call_chrome::group_muted())
                    .child(subtitle),
            )
            .children(super::call_conference_ui::e2e_badge(&call))
            .child(
                div()
                    .absolute()
                    .right(px(10.))
                    .top(px(10.))
                    .child(self.group_call_menu(&call, cx)),
            );

        // A request that failed (invite, ban, volume, rejoin…).
        let error = self
            .session()
            .and_then(|s| s.calls.group_call_error.clone())
            .map(|error| {
                div()
                    .id("group-call-error")
                    .mx(px(16.))
                    .mb(px(8.))
                    .p(px(10.))
                    .rounded(px(10.))
                    .bg(call_chrome::danger_tint())
                    .text_size(px(13.))
                    .cursor_pointer()
                    .role(Role::Button)
                    .tab_index(0)
                    .pressable(cx.theme())
                    .on_click(cx.listener(|this, _, _, cx| this.dismiss_group_call_error(cx)))
                    .child(error)
            });
        let banner = call.offers_rejoin().then(|| {
            div()
                .id("group-call-rejoin")
                .mx(px(16.))
                .mb(px(8.))
                .p(px(10.))
                .rounded(px(10.))
                .bg(call_chrome::danger_tint())
                .text_size(px(13.))
                .text_color(white())
                .cursor_pointer()
                .role(Role::Button)
                .tab_index(0)
                .pressable(cx.theme())
                .on_click(cx.listener(|this, _, _, cx| this.rejoin_active_group_call(cx)))
                .child(tr(keys::Q_AV_CONNECTION_LOST_CLICK_TO_REJOIN))
        });

        // A conference made with "Create Call Link" opens on its link.
        let link_open = call.conference.as_ref().is_some_and(|c| c.link_open());
        let invite = ((self.invite_open() || link_open) && !self.account.passcode.is_locked())
            .then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .bg(call_chrome::scrim())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(340.))
                            .max_h(relative(0.85))
                            .rounded(px(12.))
                            .bg(cx.theme().background)
                            .p(px(12.))
                            .child(self.group_call_invite_panel(&call, cx)),
                    )
            });

        // Rename (`setVideoChatTitle`).
        let rename = self.group_call_rename_overlay(tr(keys::Q_AV_EDIT_TITLE).into(), cx);
        // Streaming with an external app: the server URL and key.
        // The stream key is a secret: not drawn under the lock.
        let stream = call
            .rtmp
            .clone()
            .filter(|_| !self.refused_while_locked())
            .map(|quill::calls::rtmp_start::RtmpInfo { url, key }| {
                let copy = |id: &'static str, label: &'static str, copied: Key, value: String| {
                    Button::new(id)
                        .label(label)
                        .ghost()
                        .xsmall()
                        .text_color(rgb(ACTIVE_FG))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_rtmp_value(copied, &value, cx)
                        }))
                };
                div()
                    .mx(px(16.))
                    .mb(px(8.))
                    .p(px(10.))
                    .rounded(px(10.))
                    .bg(call_chrome::group_raised())
                    .text_size(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr(keys::Q_AV_STREAM_WITH_ANOTHER_APP)),
                    )
                    .child(
                        div()
                            .text_color(call_chrome::group_muted())
                            .truncate()
                            .child(url.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(4.))
                            .child(copy(
                                "group-call-rtmp-url",
                                tr(keys::GROUP_CALL_RTMP_URL_COPY),
                                keys::Q_AV_RTMP_URL_COPIED,
                                url,
                            ))
                            .child(copy(
                                "group-call-rtmp-key",
                                tr(keys::GROUP_CALL_RTMP_KEY_COPY),
                                keys::Q_AV_RTMP_KEY_COPIED,
                                key,
                            ))
                            .child(
                                Button::new("group-call-rtmp-revoke")
                                    .label(tr(keys::Q_AV_REVOKE_KEY))
                                    .ghost()
                                    .xsmall()
                                    .text_color(rgb(MEMBER_MUTED_ICON))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.replace_video_chat_rtmp_url(cx)
                                    })),
                            ),
                    )
            });
        div()
            .id("group-call-panel")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(call_chrome::group_surface())
            .text_color(white())
            .child(header)
            .children(banner)
            .children(error)
            .children(self.conference_invite_toast(cx))
            .children(stream)
            .children(self.group_call_join_as_row(&call, cx))
            .child(members)
            .child(self.group_call_controls(&call, state, level_reach, breath, cx))
            .children(invite)
            .children(self.group_call_share_overlay(&call, cx))
            .children(self.group_call_leave_overlay(&call, cx))
            .children(rename)
            .children(self.group_call_settings_overlay(cx))
            .children(self.screen_privacy_overlay(true, cx))
            .into_any_element()
    }

    /// The rename box (`setVideoChatTitle`) over the call window, with
    /// `heading` on top ("Edit live stream title" for a channel).
    pub(super) fn group_call_rename_overlay(
        &self,
        heading: SharedString,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.title_dialog()?;
        Some(
            div()
                .absolute()
                .inset_0()
                .bg(call_chrome::scrim())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(320.))
                        .rounded(px(12.))
                        .bg(cx.theme().background)
                        .text_color(cx.theme().foreground)
                        .p(px(16.))
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
                        .child(gpui_kit::component::input::Textarea::new(
                            &dialog.title_input,
                        ))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    Button::new("group-call-title-cancel")
                                        .label(tr(keys::CALL_CANCEL))
                                        .ghost()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_group_call_title_dialog(cx)
                                        })),
                                )
                                .child(
                                    Button::new("group-call-title-save")
                                        .label(tr(keys::SETTINGS_SAVE))
                                        .primary()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_group_call_title(cx)
                                        })),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Video · the big mute button · Leave.
    fn group_call_controls(
        &self,
        call: &ActiveGroupCall,
        state: MuteButtonView,
        level_reach: Option<f32>,
        breath: Option<f32>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (from, to) = state.colors();
        let joined = call.is_joined;
        let ring = super::pressable::focus_ring(cx.theme());
        let side = |id: &'static str, icon: IconName, label: &'static str, bg: Hsla| {
            let ring = ring.clone();
            div()
                .id(id)
                .w(px(68.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label)
                .tab_index(0)
                .focus_visible(move |style| style.shadow(vec![ring]))
                .child(
                    div()
                        .size(px(44.))
                        .rounded_full()
                        .bg(bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|style| style.opacity(0.85))
                        .child(Icon::new(icon).with_size(px(22.)).text_color(white())),
                )
                .child(div().text_size(px(11.)).child(label))
        };
        let video_on = call.my_video.is_enabled();
        let left = (joined && call.can_enable_video).then(|| {
            side(
                "group-call-video",
                if video_on {
                    IconName::Video
                } else {
                    IconName::VideoOff
                },
                tr(keys::GROUP_CALL_VIDEO),
                if video_on {
                    call_chrome::wash()
                } else {
                    call_chrome::active()
                },
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_group_call_video(cx)))
        });
        let leave = side(
            "group-call-leave",
            IconName::Close,
            if joined {
                tr(keys::GROUP_CALL_LEAVE)
            } else {
                tr(keys::GROUP_CALL_CLOSE)
            },
            call_chrome::danger_fill(),
        )
        .debug_selector(|| "group-call-leave".into())
        .on_click(cx.listener(move |this, _, _, cx| {
            this.group_call_leave_clicked(cx);
        }));
        let scheduled_admin = state == MuteButtonView::Scheduled && call.can_be_managed;
        let muted_hint = (state == MuteButtonView::Muted && self.group_call_muted_hint_shown())
            .then(|| {
                div()
                    .absolute()
                    .bottom(px(104.))
                    .left(px(-160.))
                    .right(px(-160.))
                    .flex()
                    .justify_center()
                    .child(super::group_call_speaker::muted_speech_hint(cx.listener(
                        |this, _, _, cx| {
                            cx.stop_propagation();
                            this.dismiss_group_call_muted_hint(cx);
                        },
                    )))
            });
        let notify_on = call.enabled_start_notification;
        let mute = div()
            .id("group-call-mute")
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(state.label())
            .tab_index(0)
            .focus_ring_visible(cx.theme())
            .on_click(cx.listener(move |this, _, _, cx| match state {
                MuteButtonView::Join => this.join_active_group_call(cx),
                MuteButtonView::Live | MuteButtonView::Muted => {
                    this.toggle_group_call_self_mute(cx)
                }
                MuteButtonView::ForceMuted => this.toggle_group_call_self_hand(true, cx),
                MuteButtonView::Scheduled if scheduled_admin => this.start_scheduled_video_chat(cx),
                MuteButtonView::Scheduled => this.toggle_video_chat_start_notification(cx),
                _ => {}
            }))
            .child(
                div()
                    .relative()
                    .size(px(104.))
                    .flex()
                    .items_center()
                    .justify_center()
                    // Your voice: a ring that grows with the level
                    // (tdesktop's blobs follow `setLevel`).
                    .children(level_reach.map(|reach| {
                        div()
                            .absolute()
                            .inset(px(-reach))
                            .rounded_full()
                            .bg(rgb(to))
                            .opacity(0.22)
                    }))
                    // The breathing halo (tdesktop's blobs).
                    .child({
                        let halo = div().absolute().inset_0().rounded_full().bg(rgb(to));
                        // Battery and animations: a still halo.
                        match breath {
                            None => halo.opacity(0.24),
                            Some(delta) => {
                                let reach = if state == MuteButtonView::Live {
                                    14.
                                } else {
                                    6.
                                };
                                halo.opacity(0.18 + 0.12 * delta).inset(px(-reach * delta))
                            }
                        }
                    })
                    .children(muted_hint)
                    .child(
                        div()
                            .size(px(84.))
                            .rounded_full()
                            .bg(linear_gradient(
                                135.,
                                linear_color_stop(rgb(from), 0.),
                                linear_color_stop(rgb(to), 1.),
                            ))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(state.icon())
                                    .with_size(px(36.))
                                    .text_color(white()),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(match state {
                        MuteButtonView::Scheduled if scheduled_admin => {
                            tr(keys::GROUP_CALL_START_NOW)
                        }
                        MuteButtonView::Scheduled if notify_on => {
                            tr(keys::GROUP_CALL_CANCEL_REMINDER)
                        }
                        MuteButtonView::Scheduled => tr(keys::Q_AV_NOTIFY_ME),
                        _ => state.label(),
                    }),
            )
            .children(state.sublabel().map(|sub| {
                div()
                    .text_size(px(12.))
                    .text_color(call_chrome::group_muted())
                    .child(sub)
            }))
            .children(
                matches!(state, MuteButtonView::Live | MuteButtonView::Muted)
                    .then(|| self.ptt_hint())
                    .flatten()
                    .map(|hint| {
                        div()
                            .text_size(px(12.))
                            .text_color(call_chrome::group_muted())
                            .child(hint)
                    }),
            );
        div()
            .flex_none()
            .h(px(190.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(36.))
            .child(div().w(px(68.)).children(left))
            .child(mute)
            .child(leave)
    }

    /// The main window's bar for a joined voice chat: mute, the chat's
    /// title and count, leave; a click brings the window back.
    pub(super) fn group_call_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.session()?.calls.active_group_call.as_ref()?;
        self.group_call_bar_body(cx)
    }

    /// `group_call_bar` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    /// The outer function repeats this body's first check; keep the two in step.
    #[inline(never)]
    fn group_call_bar_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let call = self.session()?.calls.active_group_call.as_ref()?;
        // A live story plays in the story viewer, without the call bar.
        if !call.is_joined || call.is_live_story {
            return None;
        }
        let state = mute_state(call, false);
        let (from, to) = state.colors();
        let title = if call.title.is_empty() {
            tr(keys::MENU_START_GROUP_CALL_OPTIONS).to_string()
        } else {
            call.title.clone()
        };
        let muted = call.is_muted_self;
        let mute_label = if muted {
            tr(keys::GROUP_CALL_UNMUTE)
        } else {
            tr(keys::CALL_MUTE_AUDIO)
        };
        // A live stream's viewer has no microphone (tdesktop's top bar
        // hides the mute button for RTMP); a spacer keeps the title
        // centered.
        let stream = super::group_call_stream_layout::uses_stream_layout(call);
        let count = if stream {
            let viewers = i64::from(call.viewer_count.max(1));
            quill::lang::trn_with(
                quill::lang::keys::GROUP_CALL_RTMP_VIEWERS,
                viewers,
                &[("count", &quill::premium_hub::group_digits(viewers))],
            )
        } else {
            trn(keys::Q_AV_PARTICIPANTS, call.participant_count)
        };
        Some(
            div()
                .id("group-call-bar")
                .h(px(38.))
                .map(|this| self.tinted_tile_frame(this, cx))
                .flex_none()
                .flex()
                .items_center()
                .text_color(white())
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(rgb(from), 0.),
                    linear_color_stop(rgb(to), 1.),
                ))
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| this.show_group_call_window(cx)))
                .when(stream, |this| this.child(div().w(px(41.)).flex_none()))
                .when(!stream, |this| {
                    this.child(
                        div()
                            .id("group-call-bar-mute")
                            .role(Role::Button)
                            .aria_label(mute_label)
                            .tab_index(0)
                            .cursor_pointer()
                            .tooltip(move |window, cx| Tooltip::new(mute_label).build(window, cx))
                            .w(px(41.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|style| style.bg(call_chrome::wash()))
                            .swallow_press()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_group_call_self_mute(cx);
                            }))
                            .child(
                                Icon::new(if muted {
                                    IconName::MicOff
                                } else {
                                    IconName::Mic
                                })
                                .with_size(px(18.)),
                            ),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .justify_center()
                        .gap(px(8.))
                        .text_size(px(13.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(title),
                        )
                        .child(div().opacity(0.85).child(count)),
                )
                .child(
                    div()
                        .id("group-call-bar-leave")
                        .role(Role::Button)
                        .aria_label(tr(keys::GROUP_CALL_LEAVE))
                        .tab_index(0)
                        .cursor_pointer()
                        .tooltip(move |window, cx| {
                            Tooltip::new(tr(keys::GROUP_CALL_LEAVE)).build(window, cx)
                        })
                        .w(px(41.))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|style| style.bg(call_chrome::wash()))
                        .swallow_press()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.leave_active_group_call(cx);
                        }))
                        .child(Icon::new(IconName::Close).with_size(px(18.))),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{MuteButtonView, mute_state};
    use crate::ui::group_call_members::{member_look, member_status};
    use gpui_kit::assets::IconName;
    use quill::state::ActiveGroupCall;
    use quill::telegram::envelope::{MessageSender, ParsedGroupCallParticipant};

    fn me(muted_by_admin: bool, can_unmute: bool, hand: bool) -> ParsedGroupCallParticipant {
        ParsedGroupCallParticipant {
            participant_id: MessageSender::User { user_id: 1 },
            audio_source_id: 0,
            screen_sharing_audio_source_id: 0,
            is_current_user: true,
            is_speaking: false,
            is_hand_raised: hand,
            can_be_muted_for_all_users: false,
            can_be_unmuted_for_all_users: false,
            can_be_muted_for_current_user: false,
            can_be_unmuted_for_current_user: false,
            is_muted_for_all_users: muted_by_admin,
            is_muted_for_current_user: false,
            can_unmute_self: can_unmute,
            volume_level: 10000,
            order: String::new(),
            video_info: None,
            screen_sharing_video_info: None,
        }
    }

    #[test]
    fn the_big_button_follows_tdesktop_states() {
        let mut call = ActiveGroupCall::fresh(1);
        assert!(mute_state(&call, false) == MuteButtonView::Join);
        assert!(
            mute_state(&call, true) == MuteButtonView::Connecting,
            "the join is out: no second invitation to press"
        );
        call.is_joined = true;
        assert!(mute_state(&call, false) == MuteButtonView::Connecting);
        call.participants = vec![me(false, true, false)].into();
        assert!(mute_state(&call, false) == MuteButtonView::Muted);
        call.is_muted_self = false;
        assert!(mute_state(&call, false) == MuteButtonView::Live);
        call.is_muted_self = true;
        assert!(mute_state(&call, false) == MuteButtonView::Muted);
        call.participants = vec![me(true, false, false)].into();
        assert!(mute_state(&call, false) == MuteButtonView::ForceMuted);
        call.participants = vec![me(true, false, true)].into();
        assert!(mute_state(&call, false) == MuteButtonView::HandRaised);
        call.is_joined = false;
        call.scheduled_start_date = 2_000_000_000;
        assert!(mute_state(&call, false) == MuteButtonView::Scheduled);
    }

    #[test]
    fn member_statuses_read_like_tdesktop() {
        let mut p = me(false, true, false);
        assert_eq!(member_status(&p, p.is_speaking).0, "listening");
        p.is_hand_raised = true;
        assert_eq!(member_status(&p, p.is_speaking).0, "wants to speak");
        p.is_speaking = true;
        assert_eq!(member_status(&p, p.is_speaking).0, "speaking");
    }

    /// Your own row reads the call's `is_muted_self`, the same flag as the
    /// call bar and the big button, not the participant's server fields.
    #[test]
    fn own_row_follows_the_call_mute_flag() {
        let p = me(false, true, false);
        let (status, _, mic, _) = member_look(&p, false, true);
        assert_eq!(status, "muted");
        assert!(matches!(mic, IconName::MicOff));
        let (status, _, mic, _) = member_look(&p, false, false);
        assert_eq!(status, "listening");
        assert!(matches!(mic, IconName::Mic));
        // Muted wins over the level tap; unmuted shows it.
        assert_eq!(member_look(&p, true, true).0, "muted");
        assert_eq!(member_look(&p, true, false).0, "speaking");
        // An admin hold and a raised hand outrank your own flag.
        let held = me(true, false, false);
        assert_eq!(member_look(&held, false, false).0, "Muted by admin");
        let raised = me(true, false, true);
        assert!(matches!(
            member_look(&raised, false, true).2,
            IconName::Hand
        ));
        // Other members still come from their own fields.
        let mut other = me(true, true, false);
        other.is_current_user = false;
        assert_eq!(member_look(&other, false, false).0, "listening");
        assert!(matches!(
            member_look(&other, false, false).2,
            IconName::MicOff
        ));
    }
}
