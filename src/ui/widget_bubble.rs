//! A widget message's card in its bubble, drawn from `WidgetsUi` alone:
//! the runtime's last frame at its CSS size, a placeholder of the height
//! it will take until the first frame, the "Widget stopped" pill over the
//! last frame once it stopped, and the fallback card when it never drew.
//! The card fills the bubble edge to edge and takes the bubble's rounded
//! corners, as a photo does; the time sits on a pill over its bottom
//! corner unless a caption or other rows follow it ([`time_over_widget`]).
//! No band is kept clear under the pill: a widget whose background stops
//! above a band leaves a strip of bubble under it, and Telegram's own apps
//! draw widgets to the bubble's bottom edge with the time over them.
//! The mouse over it goes to the runtime (`widgets_ui.rs`); the wheel
//! scrolls the history, and a right-click opens the message menu unless
//! the widget holds the press for a menu of its own.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::message_media::MediaCorners;
use super::widget_runtime::Input;
use super::widgets_state::Contact;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::message_widget::{Lifecycle, WidgetKey};
use quill::state::HistoryMessage;
use quill::telegram::envelope::MessageContent;
use std::sync::Arc;

/// What the card shows.
enum Look {
    Placeholder,
    Frame { stopped: bool },
    Fallback,
}

/// A widget's card, waiting for the bubble's corners: the bubble row
/// knows what sits around it (`session_history_row`).
pub(in crate::ui) struct WidgetCard(Box<dyn FnOnce(MediaCorners) -> AnyElement>);

impl WidgetCard {
    pub(in crate::ui) fn build(self, corners: MediaCorners) -> AnyElement {
        (self.0)(corners)
    }
}

/// The widget's time sits on a pill over its bottom corner, as over a
/// photo: nothing follows the widget in its bubble (a caption below,
/// reactions, a keyboard, badges, the comments bar, a fact check) and the
/// footer needs no line of its own (Telegram Desktop `customInfoLayout`).
pub(in crate::ui) fn time_over_widget(message: &HistoryMessage, bottom_bar: bool) -> bool {
    let MessageContent::Widget(content) = &message.content else {
        return false;
    };
    let tail = super::history::bubble_width::caption_tail(
        message,
        bottom_bar,
        // Reactions to a widget stay under it.
        Default::default(),
        quill::state::unix_ms_now(),
    );
    let caption_below = !content.caption.is_empty() && !tail.above_media;
    tail.dated
        && !caption_below
        && !tail.rows_after
        && !tail.footer_own_line
        && message.extras.fact_check.is_none()
}

/// The width of a widget message's card in a bubble with `room`, whose
/// widget leads it (`led`, no header above); `None` for other content.
pub(in crate::ui) fn widget_width(
    content: &MessageContent,
    room: super::history::bubble_width::BubbleRoom,
    led: bool,
) -> Option<Pixels> {
    let MessageContent::Widget(widget) = content else {
        return None;
    };
    Some(px(QuillApp::widget_card_width(
        widget,
        room.widget(led) as f32,
    )))
}

impl QuillApp {
    /// The card of the widget message `message` in a bubble that leaves it
    /// at most `room` CSS px; `None` for other messages.
    pub(super) fn widget_bubble(
        &self,
        message: &HistoryMessage,
        room: f32,
        cx: &mut Context<Self>,
    ) -> Option<WidgetCard> {
        let MessageContent::Widget(content) = &message.content else {
            return None;
        };
        let key = WidgetKey::Message {
            chat_id: message.chat_id,
            message_id: message.id,
        };
        let width = Self::widget_card_width(content, room);
        if !self.widgets_allowed() {
            // Never noted: no runtime starts for a card nobody turned on.
            return Some(WidgetCard(self.widgets_off_card(
                message.id.0 as u64,
                width,
                cx,
            )));
        }
        self.note_widget(key, width);
        let entry = self.widgets.entries.get(&key);
        let id = message.id.0 as u64;
        let look = match entry {
            None => Look::Placeholder,
            Some(entry) => match (&entry.lifecycle, entry.frame.is_some()) {
                (Lifecycle::Failed { .. }, _) => Look::Fallback,
                (Lifecycle::Stopped { .. }, true) => Look::Frame { stopped: true },
                (Lifecycle::Stopped { .. }, false) => Look::Fallback,
                (_, true) => Look::Frame { stopped: false },
                (_, false) => Look::Placeholder,
            },
        };
        let height = entry.map_or_else(
            || quill::message_widget::initial_height(content.height, None),
            |entry| entry.height * frame_scale(entry.presence.width(), width),
        );
        let app = cx.weak_entity();
        let card: Box<dyn FnOnce(MediaCorners) -> AnyElement> =
            match (look, entry.and_then(|entry| entry.frame.as_ref())) {
                (Look::Frame { stopped }, Some((image, w, h))) => {
                    // The frame is laid out at the owner window's width: a
                    // narrower card here draws it scaled down to fit.
                    let scale = frame_scale(*w, width);
                    let (w, h) = (*w * scale, *h * scale);
                    let image: Arc<RenderImage> = (**image).clone();
                    let cursor = entry
                        .and_then(|e| e.live())
                        .map(|live| live.cursor.as_str())
                        .and_then(cursor_style);
                    Box::new(move |corners: MediaCorners| {
                        div()
                            .id(("widget-frame", id))
                            .relative()
                            .w(px(w))
                            .h(px(h))
                            .child(corners.round(img(ImageSource::Render(image)).w(px(w)).h(px(h))))
                            .when(!stopped, |card| {
                                card.child(widget_input_layer(app, key, cursor, scale))
                            })
                            .when(stopped, |card| card.child(stopped_pill()))
                            .into_any_element()
                    })
                }
                (Look::Fallback, _) => Box::new(move |_| fallback_card(id)),
                _ => Box::new(move |_| {
                    div()
                        .id(("widget-placeholder", id))
                        .w(px(width))
                        .h(px(height))
                        .role(Role::Label)
                        .aria_label(tr(keys::IN_DLG_WIDGET))
                        .into_any_element()
                }),
            };
        Some(WidgetCard(card))
    }

    /// A press on a widget: the primary button always goes to it, the
    /// secondary only while it holds presses. True when the press is the
    /// widget's alone.
    fn widget_pointer_down(
        &mut self,
        key: WidgetKey,
        button: MouseButton,
        x: f64,
        y: f64,
        modifiers: i32,
    ) -> bool {
        let window = self.windows.scope;
        let Some(entry) = self.widgets.entries.get_mut(&key) else {
            return false;
        };
        let Some(live) = entry.lifecycle.runtime_mut() else {
            return false;
        };
        let button = match button {
            MouseButton::Left => 0,
            MouseButton::Right if live.pointer.hold => 2,
            _ => return false,
        };
        live.pointer.contact = Contact::Pressed(button);
        // What this press opens (a link, a copy) shows in this window.
        entry.input_window = window;
        live.runtime.input(Input::Pointer {
            action: 0,
            x,
            y,
            modifiers,
            button,
        });
        button == 2
    }

    fn widget_pointer_move(&mut self, key: WidgetKey, over: bool, x: f64, y: f64, modifiers: i32) {
        let Some(entry) = self.widgets.entries.get_mut(&key) else {
            return;
        };
        let Some(live) = entry.lifecycle.runtime_mut() else {
            return;
        };
        if let Contact::Pressed(button) = live.pointer.contact {
            live.runtime.input(Input::Pointer {
                action: 1,
                x,
                y,
                modifiers,
                button,
            });
        } else if over {
            live.pointer.contact = Contact::Over;
            live.runtime.input(Input::Hover {
                action: 0,
                x,
                y,
                modifiers,
            });
        } else if live.pointer.contact == Contact::Over {
            live.pointer.contact = Contact::Away;
            live.runtime.input(Input::Hover {
                action: 1,
                x,
                y,
                modifiers,
            });
        }
    }

    /// The release of the press the widget took, whichever button it was.
    fn widget_pointer_up(
        &mut self,
        key: WidgetKey,
        button: MouseButton,
        x: f64,
        y: f64,
        modifiers: i32,
    ) {
        let Some(entry) = self.widgets.entries.get_mut(&key) else {
            return;
        };
        let Some(live) = entry.lifecycle.runtime_mut() else {
            return;
        };
        let released = match button {
            MouseButton::Left => 0,
            MouseButton::Right => 2,
            _ => return,
        };
        if live.pointer.contact != Contact::Pressed(released) {
            return;
        }
        live.pointer.contact = Contact::Over;
        live.runtime.input(Input::Pointer {
            action: 2,
            x,
            y,
            modifiers,
            button: released,
        });
        if released == 0 {
            // What the press selected, for the message menu's copy.
            live.runtime.selection(false);
        }
    }
}

/// The layer over a running widget's frame that hands it the mouse.
pub(in crate::ui) fn widget_input_layer(
    app: WeakEntity<QuillApp>,
    key: WidgetKey,
    cursor: Option<CursorStyle>,
    scale: f32,
) -> AnyElement {
    canvas(
        move |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            if let Some(cursor) = cursor {
                window.set_cursor_style(cursor, &hitbox);
            }
            // CSS px of the frame as the runtime laid it out.
            let at = move |position: Point<Pixels>| {
                (
                    f64::from(f32::from(position.x - bounds.origin.x) / scale),
                    f64::from(f32::from(position.y - bounds.origin.y) / scale),
                )
            };
            let down = (app.clone(), hitbox.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !down.1.is_hovered(window) {
                    return;
                }
                let (x, y) = at(event.position);
                let modifiers = modifier_bits(event.modifiers);
                let mut taken = false;
                let _ = down.0.update(cx, |this, _| {
                    taken = this.widget_pointer_down(key, event.button, x, y, modifiers);
                });
                if taken {
                    cx.stop_propagation();
                }
            });
            let moved = (app.clone(), hitbox.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let (x, y) = at(event.position);
                let over = moved.1.is_hovered(window);
                let modifiers = modifier_bits(event.modifiers);
                let _ = moved.0.update(cx, |this, _| {
                    this.widget_pointer_move(key, over, x, y, modifiers)
                });
            });
            let up = app.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let (x, y) = at(event.position);
                let modifiers = modifier_bits(event.modifiers);
                let button = event.button;
                let _ = up.update(cx, |this, _| {
                    this.widget_pointer_up(key, button, x, y, modifiers)
                });
            });
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// twidget's modifier bits: alt 1, ctrl 2, meta 4, shift 8.
fn modifier_bits(modifiers: Modifiers) -> i32 {
    i32::from(modifiers.alt)
        | i32::from(modifiers.control) << 1
        | i32::from(modifiers.platform) << 2
        | i32::from(modifiers.shift) << 3
}

/// How much a frame laid out `frame_width` CSS px wide shrinks to fit a
/// card `card_width` wide: 1 when it fits (it is never drawn larger).
/// Another window showing the same widget is narrower than its owner.
pub(super) fn frame_scale(frame_width: f32, card_width: f32) -> f32 {
    if frame_width > 0.0 && card_width > 0.0 && card_width < frame_width {
        card_width / frame_width
    } else {
        1.0
    }
}

/// A CSS cursor as GPUI's; `None` leaves the history's.
pub(in crate::ui) fn cursor_style(css: &str) -> Option<CursorStyle> {
    Some(match css {
        "pointer" => CursorStyle::PointingHand,
        "text" => CursorStyle::IBeam,
        "vertical-text" => CursorStyle::IBeamCursorForVerticalLayout,
        "crosshair" => CursorStyle::Crosshair,
        "grab" => CursorStyle::OpenHand,
        "grabbing" => CursorStyle::ClosedHand,
        "not-allowed" | "no-drop" => CursorStyle::OperationNotAllowed,
        "ew-resize" | "e-resize" | "w-resize" => CursorStyle::ResizeLeftRight,
        "ns-resize" | "n-resize" | "s-resize" => CursorStyle::ResizeUpDown,
        "col-resize" => CursorStyle::ResizeColumn,
        "row-resize" => CursorStyle::ResizeRow,
        "nwse-resize" => CursorStyle::ResizeUpLeftDownRight,
        "nesw-resize" => CursorStyle::ResizeUpRightDownLeft,
        "default" => CursorStyle::Arrow,
        _ => return None,
    })
}

/// "Widget stopped", centered over the last frame on the dark backing
/// the time takes over a picture (Telegram Desktop `drawStopped`).
pub(in crate::ui) fn stopped_pill() -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .px_3()
                .py_1()
                .rounded_full()
                .bg(gpui_kit::black().opacity(0.45))
                .text_color(gpui_kit::white())
                .text_sm()
                .child(tr(keys::TGW_STOPPED)),
        )
        .into_any_element()
}

/// The card of a widget that never drew: its name and that it could not start.
pub(in crate::ui) fn fallback_card(id: u64) -> AnyElement {
    div()
        .id(("widget-card", id))
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .role(Role::Label)
        .aria_label(tr(keys::Q_CHAT_WIDGET_FAILED))
        .child(div().font_semibold().child(tr(keys::IN_DLG_WIDGET)))
        .child(
            div()
                .text_sm()
                .opacity(0.8)
                .child(tr(keys::Q_CHAT_WIDGET_FAILED)),
        )
        .into_any_element()
}

impl QuillApp {
    /// The widget's theme (`WidgetTheme` JSON) on its bubble or profile page,
    /// and the surface background color, from Quill's theme (every color
    /// flattened onto the surface).
    pub(super) fn widget_theme_for(
        &self,
        outgoing: bool,
        is_profile: bool,
        cx: &App,
    ) -> (String, [u8; 3]) {
        use super::chat_theme as t;
        let look = self.bubble_look(cx);
        let bg = if is_profile {
            t::bg_canvas()
        } else if outgoing {
            look.outgoing_fill()
        } else {
            t::bg_bubble_incoming()
        };
        let text: Rgba = if outgoing && !is_profile {
            look.outgoing_text().into()
        } else {
            t::text_primary()
        };
        let flat = |c: Rgba, alpha: f32| -> Rgba {
            let a = c.a * alpha;
            Rgba {
                r: c.r * a + bg.r * (1.0 - a),
                g: c.g * a + bg.g * (1.0 - a),
                b: c.b * a + bg.b * (1.0 - a),
                a: 1.0,
            }
        };
        let hex = |c: Rgba| {
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
        };
        let (hint, accent, button, button_text) = if outgoing && !is_profile {
            (flat(text, 0.7), text, text, bg)
        } else {
            (
                t::text_muted(),
                t::accent(),
                t::accent_strong(),
                t::text_on_fill(),
            )
        };
        let luminance = |c: Rgba| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        let dark = luminance(bg) < 0.45;
        let font = f32::from(look.font).clamp(8.0, 64.0);
        let theme = serde_json::json!({
            "colorScheme": if dark { "dark" } else { "light" },
            "params": {
                "bg_color": hex(bg),
                "text_color": hex(flat(text, 1.0)),
                "hint_color": hex(flat(hint, 1.0)),
                "link_color": hex(flat(accent, 1.0)),
                "button_color": hex(flat(button, 1.0)),
                "button_text_color": hex(flat(button_text, 1.0)),
                "secondary_bg_color": hex(flat(accent, 0.12)),
                "accent_text_color": hex(flat(accent, 1.0)),
                "subtitle_text_color": hex(flat(hint, 1.0)),
                "destructive_text_color": hex(flat(t::danger(), 1.0)),
                "section_bg_color": hex(flat(t::bg_subtle(), 1.0)),
                "section_header_text_color": hex(flat(accent, 1.0)),
                "section_separator_color": hex(flat(hint, 0.3)),
                "header_bg_color": hex(flat(t::bg_subtle(), 1.0)),
                "bottom_bar_bg_color": hex(flat(t::bg_subtle(), 1.0)),
            },
            "button": {
                "bg": hex(flat(button, 1.0)),
                "text": hex(flat(button_text, 1.0)),
                "radius": format!("{}px", f32::from(gpui_kit::component::theme::ActiveTheme::theme(cx).radius).round()),
                "padding": "8px 16px",
                "height": "36px",
                "pressedOpacity": 0.8,
                "disabledOpacity": 0.5,
            },
            "text": {"fontSize": font, "lineHeight": 1.35, "padding": "8px 12px"},
        });
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        (theme.to_string(), [byte(bg.r), byte(bg.g), byte(bg.b)])
    }

    pub(super) fn widget_theme(&self, outgoing: bool, cx: &App) -> (String, [u8; 3]) {
        self.widget_theme_for(outgoing, false, cx)
    }

    pub(super) fn widget_profile_theme(&self, cx: &App) -> (String, [u8; 3]) {
        self.widget_theme_for(false, true, cx)
    }
}
