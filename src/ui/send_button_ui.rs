//! The composer's round Send / Record / Save / Schedule / slow-mode button,
//! after Telegram Desktop's `Ui::SendButton`: one 32px button whose glyph
//! cross-fades and scales over 120 ms when the state changes, and which
//! shows the remaining slow-mode time as "m:ss" instead of an icon.
//!
//! The state choice and the timeline live in `quill::send_button` (unit
//! tested); this file only draws them. The fade is driven by a timestamp and
//! `request_animation_tick`, which stops asking once the fade has settled,
//! so an idle composer causes no redraws.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::recording::RecordMode;
use crate::ui::composer_sends::SendOnce;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{TestSupportExt, *};
use quill::clock::Instant;
use quill::lang::{keys, tr};
use quill::send_button::{
    SendButtonInputs, SendButtonKind, SendMorph, format_slowmode, morph_layers, send_button_kind,
};
use quill::send_rights::SendKind;
use std::sync::OnceLock;

/// Glyph size at full scale.
const GLYPH_SIZE: f32 = 16.;
/// A record button whose recording the chat refuses is drawn at this
/// opacity (tdesktop `kForbiddenOpacity`); clicking it says why.
const FORBIDDEN_OPACITY: f32 = 0.5;

/// Milliseconds on a monotonic clock shared by every caller.
fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

impl QuillApp {
    /// What the button should be right now.
    pub(super) fn send_button_kind_now(&self, can_record: bool, sendable: bool) -> SendButtonKind {
        send_button_kind(SendButtonInputs {
            editing: self.chat_ui.is_editing(),
            sendable,
            can_record,
            record_video: self.record_mode() == RecordMode::Video,
            scheduled: !matches!(
                self.pending_send().scheduling,
                quill::composer::ComposerScheduling::None
            ),
            slow_mode_wait: self.slow_mode_wait_secs(),
        })
    }

    /// tdesktop's `SendButton::State::forbidden`: the button records, and
    /// the chat refuses that kind of recording.
    pub(super) fn record_forbidden(&self, kind: SendButtonKind) -> bool {
        let SendButtonKind::Record { video } = kind else {
            return false;
        };
        let refused = if video {
            SendKind::VideoMessages
        } else {
            SendKind::VoiceMessages
        };
        self.send_denial(refused).is_some()
    }

    /// Same guard as Enter-to-send: text, or attachments without a caption.
    pub(super) fn submit_from_send_button(
        &mut self,
        once: SendOnce,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.submit_rich_draft(once, window, cx) {
            return;
        }
        let text = self.composer.read(cx).value().to_string();
        if !text.trim().is_empty()
            || !self.pending_attachments().is_empty()
            || self.forward_bar_here()
            || self.chat_ui.is_editing()
        {
            let markup = self.composer_markup(cx);
            self.submit_composer(markup, once, window, cx);
        }
    }

    /// The button for the composer's input row.
    pub(super) fn composer_send_button(
        &self,
        can_record: bool,
        sendable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // While a message records here the button is the recording's Send
        // (tdesktop `SendButton::Type::Send`), with no send menu.
        let recording = self.recording_message_here();
        let kind = match self.send_button_kind_now(can_record, sendable) {
            SendButtonKind::Slowmode => SendButtonKind::Slowmode,
            _ if recording => SendButtonKind::Send,
            kind => kind,
        };
        let wait = self.slow_mode_wait_secs();
        if wait.is_some() {
            // The countdown on the button changes every second, while it
            // is drawn.
            self.request_animation_tick(1, cx);
        }
        let forbidden = self.record_forbidden(kind);

        let now = now_ms();
        let mut morph = self
            .chat_ui
            .send_morph
            .get()
            .unwrap_or(SendMorph::new(kind));
        morph.set(kind, now);
        self.chat_ui.send_morph.set(Some(morph));
        let progress = morph.progress(now);
        let animating = morph.is_animating(now);
        if animating {
            self.request_animation_tick(60, cx);
        }

        let shape = self.shape();
        let sizes = shape.composer_button();
        // Without its circle the button is a picture in the accent.
        let circle = shape.send_filled();
        let filled = kind.filled() && circle;
        let theme = cx.theme();
        let primary = theme.primary;
        let fill = |k: SendButtonKind| if k.filled() && circle { 1.0_f32 } else { 0.0 };
        let fill_alpha =
            fill(morph.source()) + (fill(morph.target()) - fill(morph.source())) * progress;
        let (hover, active) = if filled {
            (theme.primary_hover, theme.primary_active)
        } else {
            (theme.accent, theme.accent)
        };
        let variant = ButtonCustomVariant::new(cx)
            .color(primary.opacity(fill_alpha))
            .foreground(glyph_color(kind, circle, cx))
            .hover(hover)
            .active(active);

        // The glyphs: during the fade both are drawn on top of each other.
        let (outgoing, incoming) = morph_layers(progress);
        let glyphs = div()
            .relative()
            .size_full()
            .when(forbidden, |glyphs| glyphs.opacity(FORBIDDEN_OPACITY))
            .when(animating, |glyphs| {
                glyphs.child(glyph_layer(morph.source(), circle, wait, outgoing, cx))
            })
            .child(glyph_layer(morph.target(), circle, wait, incoming, cx));

        let button = Button::new("composer-send")
            // `custom` washes its fill out 20%, so only the fade itself uses
            // it; settled states use the kit's own solid variants.
            .when(animating, |b| b.custom(variant))
            .when(!animating && filled, |b| b.primary())
            .when(!animating && !filled, |b| b.ghost())
            .rounded_full()
            .w(px(sizes.press))
            .h(px(sizes.press))
            .mx(px(sizes.beside()))
            .my(px(super::chrome::bars::beside_line(sizes)))
            .p_0()
            .tooltip(kind.tooltip(wait))
            .accessibility_label(match kind {
                SendButtonKind::Send => tr(keys::CONTEXT_SEND_MESSAGE),
                SendButtonKind::Save => tr(keys::Q_MONEY_SAVE_MESSAGE),
                SendButtonKind::Schedule => tr(keys::Q_MONEY_SCHEDULE_MESSAGE),
                SendButtonKind::Slowmode => tr(keys::Q_MONEY_SLOW_MODE),
                SendButtonKind::Record { .. } => tr(keys::Q_MONEY_RECORD),
            })
            .child(glyphs)
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.recording_message_here() {
                    this.send_recording(window, cx);
                } else if kind.submits() {
                    this.submit_from_send_button(SendOnce::default(), window, cx);
                } else {
                    this.start_recording(cx);
                }
            }));

        if kind.has_send_menu() && !recording {
            // Right-click: send options (silent, schedule, link preview)
            // and, in a chat with a user, the effect picker
            // (`send_effects`).
            div()
                .id("composer-send-wrap")
                .test_support()
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_send_menu(event.position, sendable, window, cx);
                    }),
                )
                .child(button)
                // The send box draws the menu while it holds the tray.
                .children(
                    (!self.send_box_shown())
                        .then(|| self.send_menu_overlay(cx))
                        .flatten(),
                )
                .into_any_element()
        } else if !kind.submits() {
            // MED2: right-click flips audio/video mode (TGX tap-to-switch,
            // desktop-mapped).
            div()
                .id("record-mode-wrap")
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| this.toggle_record_mode(cx)),
                )
                .child(button)
                .into_any_element()
        } else {
            // Save and the slow-mode counter have no options menu.
            div()
                .id("composer-send-wrap")
                .child(button)
                .into_any_element()
        }
    }
}

/// A glyph's color: the accent's text on the circle, the accent without it.
fn glyph_color(kind: SendButtonKind, circle: bool, cx: &App) -> Hsla {
    match (kind.filled(), circle) {
        (true, true) => cx.theme().primary_foreground,
        (true, false) => super::chat_theme::accent().into(),
        (false, _) => cx.theme().secondary_foreground,
    }
}

/// One glyph centered in the button, at `(opacity, scale)`.
fn glyph_layer(
    kind: SendButtonKind,
    circle: bool,
    wait: Option<u64>,
    (opacity, scale): (f32, f32),
    cx: &App,
) -> impl IntoElement {
    let layer = || {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .opacity(opacity)
    };
    let size = px(GLYPH_SIZE * scale);
    let color = glyph_color(kind, circle, cx);
    let icon = |name| layer().child(Icon::new(name).size(size).text_color(color));
    match kind {
        SendButtonKind::Send => icon(gpui_kit::assets::IconName::Send),
        SendButtonKind::Save => icon(gpui_kit::assets::IconName::Check),
        SendButtonKind::Schedule => icon(gpui_kit::assets::IconName::Clock),
        SendButtonKind::Record { video: false } => icon(gpui_kit::assets::IconName::Mic),
        SendButtonKind::Record { video: true } => icon(gpui_kit::assets::IconName::Video),
        SendButtonKind::Slowmode => layer().child(
            div()
                .text_size(px(11. * scale))
                .text_color(color)
                .child(format_slowmode(wait.unwrap_or(0))),
        ),
    }
}
