//! The conversation header's elements: the identity block and the action
//! buttons. `conversation_header` decides what they show; these build it,
//! each in its own function, so no single frame holds every builder step
//! in a debug build (docs/decisions/main-thread-stack.md).

use super::super::pressable::PressableDiv;
use super::*;
use crate::ui::line_room::LineRoom;
use quill::style::{BarButton, Shown};

/// What the header's identity block shows.
pub(super) struct HeaderIdentity {
    /// The chat's picture before its title (`header.narrow_photo`).
    pub(super) photo: Option<AnyElement>,
    pub(super) title: String,
    pub(super) verify_icon: Option<PathBuf>,
    pub(super) badges: Vec<quill::peer_badge::TitleBadge>,
    /// The chat whose emoji status the badges draw.
    pub(super) status_owner: i64,
    pub(super) status_line: Option<String>,
    pub(super) status_accent: bool,
    pub(super) status_indicator: Option<quill::state::ActivityIndicator>,
    /// The info panel a click on the block opens.
    pub(super) info_target: Option<InfoPanelTarget>,
    /// A lost connection, said in the status line's place
    /// (`ui/connection_pill.rs`).
    pub(super) connection: Option<quill::state::ConnectionIndicator>,
}

impl QuillApp {
    /// Avatar-less identity: the title with its badges over one status
    /// line; a click opens the chat's info when it has one.
    #[inline(never)]
    pub(super) fn conversation_identity(
        &self,
        identity: HeaderIdentity,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let HeaderIdentity {
            photo,
            title,
            verify_icon,
            badges,
            status_owner,
            status_line,
            status_accent,
            status_indicator,
            info_target,
            connection,
        } = identity;
        // A chat with no status line gains one while the connection is
        // lost. The block keeps the title's height and the two lines
        // centre on it, so the header and all under it stay put.
        let sizes = self.shape().header_sizes();
        let adds_line = connection.is_some() && status_line.is_none();
        let status = match (connection, status_line) {
            (Some(lost), _) => Some(connection_status_line(lost, adds_line, sizes.status, cx)),
            (None, line) => line.map(|line| {
                conversation_status_line(line, status_accent, status_indicator, sizes.status, cx)
            }),
        };
        let title_row = div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .when_some(verify_icon, |this, path| {
                this.child(super::super::bot_verify_icon::bot_verify_icon(path))
            })
            .child(
                div()
                    .text_size(px(sizes.name.size))
                    .font_weight(FontWeight(sizes.name.weight))
                    .truncate()
                    .line_room(sizes.name.size, sizes.line_height)
                    .child(super::super::bidi_line::name_line(title)),
            )
            .children(badges.into_iter().map(|badge| {
                let emoji = match badge {
                    quill::peer_badge::TitleBadge::EmojiStatus(id) => self.status_glyph(
                        super::super::status_emoji::StatusSurface::Header,
                        status_owner,
                        id,
                        cx,
                    ),
                    _ => None,
                };
                super::super::chat_row::title_badge_element(
                    badge,
                    emoji,
                    None,
                    crate::ui::status_emoji::STATUS_SIZE,
                    cx,
                )
            }));
        div()
            .id("conversation-identity")
            .debug_selector(|| "conversation-identity".into())
            .flex()
            .items_center()
            .gap_3()
            .min_w_0()
            .children(photo)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .when(adds_line, |this| this.my(px(-ADDED_LINE / 2.)))
                    .when_some(sizes.line_height, |identity, line| {
                        identity.line_height(px(line))
                    })
                    .child(title_row)
                    .children(status),
            )
            .when_some(info_target, |this, target| {
                this.role(gpui_kit::Role::Button)
                    .aria_label(tr(keys::Q_CHAT_OPEN_CONVERSATION_INFORMATION))
                    .tab_index(0)
                    .cursor_pointer()
                    .rounded_md()
                    .pressable(cx.theme())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_info_panel_target(target, window, cx);
                    }))
            })
            .test_support()
            .into_any_element()
    }

    /// The picture of `chat_id` for a header with no list beside it, where
    /// the style shows it. A bar of any height has room for it: it holds a
    /// button as high.
    pub(super) fn header_photo(&self, chat_id: ChatId, title: &str) -> Option<AnyElement> {
        if self.shape().header_narrow_photo == Shown::Hidden
            || self.windows.scope.is_some()
            || !self.shell_layout().chat_back()
        {
            return None;
        }
        let session = self.session()?;
        let photo = if session.is_saved_messages(chat_id) {
            super::super::chat_row::saved_messages_avatar(HEADER_PHOTO)
        } else {
            let path = session
                .chat_photo_path(chat_id)
                .and_then(|path| sandboxed_display_path(path, &self.history.shared.media_roots));
            super::super::chat_row::chat_avatar(title, path.as_deref(), HEADER_PHOTO)
                .into_any_element()
        };
        Some(
            div()
                .debug_selector(|| "header-photo".into())
                .flex_none()
                .child(photo)
                .into_any_element(),
        )
    }

    /// The buttons at the header's end: View in Chat, call, search, voice
    /// chat, the info column toggle and the chat menu.
    #[inline(never)]
    pub(super) fn conversation_header_actions(
        &self,
        chat_id: ChatId,
        thread_header: Option<&(String, String, bool)>,
        call_user: Option<i64>,
        info_target: Option<InfoPanelTarget>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Phase C3a: voice-chat affordance for groups/channels — join the
        // live voice chat, or start one when none is live. Signaling only
        // (no audio transport yet).
        let (voice_ok, call) = self
            .session()
            .and_then(|s| s.chats.get(&chat_id.0))
            .map(|c| {
                let kind_ok = matches!(
                    c.kind,
                    ChatKind::BasicGroup { .. } | ChatKind::Supergroup { .. }
                );
                (kind_ok, quill::state::ChatCall::of(c.video_chat.as_ref()))
            })
            .unwrap_or((false, quill::state::ChatCall::None));
        let voice_ok =
            voice_ok && thread_header.is_none() && self.chat_call_button_visible(chat_id);
        let view_in_chat = thread_header.is_some_and(|(_, _, comments)| *comments);
        let chat_search_open = self.chat_search_is_open();
        let sizes = self.shape().header_sizes();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(sizes.gap))
            .when(view_in_chat, |this| {
                this.child(thread_view_in_chat_button(cx))
            })
            .when(thread_header.is_some(), |this| {
                this.child(thread_info_button(sizes.button, cx))
            })
            .when_some(call_user, |this, user_id| {
                this.child(chat_call_button(user_id, sizes.button, cx))
            })
            .child(chat_find_button(chat_search_open, sizes.button, cx))
            .when(voice_ok, |this| {
                this.child(self.chat_voice_chat_button(chat_id, call, cx))
            })
            // Telegram Desktop's third-column toggle: shows or hides the
            // chat's info panel.
            .when_some(info_target, |this, target| {
                let open = self
                    .session()
                    .is_some_and(|s| s.users_state.open_info_panel == Some(target));
                this.child(chat_info_toggle(target, open, sizes.button, cx))
            })
            .children(self.header_menu(cx))
            .into_any_element()
    }
}

/// The height of a status line added under a title that had none: short
/// enough for both to fit the compact header.
const ADDED_LINE: f32 = 16.;

/// The chat's picture in the header.
const HEADER_PHOTO: f32 = 32.;

/// The connection in the status line's place: a spinner and the state
/// (tdesktop `TopBarWidget::paintConnectingState`).
#[inline(never)]
fn connection_status_line(
    lost: quill::state::ConnectionIndicator,
    added: bool,
    text: f32,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    div()
        .id("header-connection")
        .debug_selector(|| "header-connection".into())
        .when(added, |this| {
            this.h(px(ADDED_LINE)).line_height(px(ADDED_LINE))
        })
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(text))
        .text_color(cx.theme().muted_foreground)
        .child(
            gpui_kit::component::spinner::Spinner::new()
                .xsmall()
                .color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(gpui_kit::component::live_region::LiveRegion::new(
                    "header-connection-text",
                    lost.label(),
                )),
        )
        .into_any_element()
}

/// The status line under the title: activity, presence or a note.
#[inline(never)]
fn conversation_status_line(
    line: String,
    accent: bool,
    indicator: Option<quill::state::ActivityIndicator>,
    text: f32,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    div()
        .id("conversation-status")
        .flex()
        .items_center()
        .text_size(px(text))
        .text_color(if accent {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .when_some(indicator, |this, indicator| {
            this.child(super::super::activity_indicator::activity_indicator(
                indicator,
                cx.theme().primary,
                "header-activity".into(),
            ))
        })
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(super::super::bidi_line::one_line_plain(line)),
        )
        .into_any_element()
}

/// The thread's info card. In the header, as the root post's bar is only
/// there while the post is off screen.
#[inline(never)]
fn thread_info_button(sizes: BarButton, cx: &mut Context<QuillApp>) -> AnyElement {
    let button = Button::new("thread-info-toggle")
        .icon(IconName::Info)
        .ghost()
        .tooltip(tr(keys::Q_OPS_THREAD_INFO))
        .accessibility_label(tr(keys::Q_OPS_THREAD_INFO))
        .on_click(cx.listener(|this, _, _, cx| {
            this.chat_ui.info_card.toggle_thread();
            cx.notify();
        }));
    bar_button(button, sizes).into_any_element()
}

#[inline(never)]
fn thread_view_in_chat_button(cx: &mut Context<QuillApp>) -> AnyElement {
    Button::new("thread-view-in-chat")
        .label(tr(keys::Q_CHAT_VIEW_IN_CHAT))
        .ghost()
        .tooltip(tr(keys::Q_CHAT_SHOW_THE_POST_IN_THE))
        .accessibility_label(tr(keys::Q_CHAT_VIEW_IN_CHAT))
        .on_click(cx.listener(|this, _, _, cx| {
            this.view_thread_in_chat(cx);
        }))
        .into_any_element()
}

#[inline(never)]
fn chat_call_button(user_id: i64, sizes: BarButton, cx: &mut Context<QuillApp>) -> AnyElement {
    let button = Button::new("chat-call")
        .icon(IconName::Phone)
        .ghost()
        .tooltip(tr(keys::Q_CHAT_CALL))
        .accessibility_label(tr(keys::Q_CHAT_CALL))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.start_call_for_user(user_id, false, cx);
        }));
    bar_button(button, sizes).into_any_element()
}

#[inline(never)]
fn chat_find_button(open: bool, sizes: BarButton, cx: &mut Context<QuillApp>) -> AnyElement {
    let button = Button::new("chat-find")
        .icon(if open { IconName::X } else { IconName::Search })
        .ghost()
        .tooltip(if open {
            tr(keys::Q_CHAT_CLOSE_SEARCH)
        } else {
            tr(keys::Q_CHAT_SEARCH_THIS_CHAT)
        })
        .accessibility_label(tr(keys::Q_CHAT_SEARCH_THIS_CHAT))
        .on_click(cx.listener(|this, _, window, cx| {
            if this.chat_search_is_open() {
                this.close_chat_search_ui(window, cx);
            } else {
                this.open_chat_search_ui(window, cx);
            }
        }));
    bar_button(button, sizes).into_any_element()
}

#[inline(never)]
fn chat_info_toggle(
    target: InfoPanelTarget,
    open: bool,
    sizes: BarButton,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let button = Button::new("chat-info-toggle")
        .icon(IconName::PanelRight)
        .ghost()
        .selected(open)
        .tooltip(if open {
            tr(keys::Q_CHAT_HIDE_INFO)
        } else {
            tr(keys::Q_CHAT_SHOW_INFO)
        })
        .accessibility_label(tr(keys::Q_CHAT_TOGGLE_CHAT_INFO))
        .on_click(cx.listener(move |this, _, window, cx| {
            if open {
                this.close_info_panel(cx);
            } else {
                this.open_info_panel_target(target, window, cx);
            }
        }));
    bar_button(button, sizes).into_any_element()
}
