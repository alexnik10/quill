//! Where a widget is shown and what lies over it (widget-sandbox's
//! `WidgetSurface`, `WidgetContentSafeArea` and `WidgetSafeArea`): a bubble
//! in a chat, or the bot's profile page. The runtime gets it in
//! `qw_create`'s options ([`Surface::write_options`]) and keeps it for its
//! life; the safe areas and a page's viewport change later through the
//! runtime's setters.

use super::MAX_HEIGHT;
use serde_json::{Value, json};

/// A profile page's greatest height, CSS px (widget-sandbox's
/// `surface::kPageMaxHeight`).
pub const PAGE_MAX_HEIGHT: f32 = 4000.0;

/// What the client draws over the widget, CSS px: in a bubble the band of
/// the message time and its corner, on a profile page the native header
/// (top) and the Start button (bottom). `qw_content_safe_area`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ContentSafeArea {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
    pub corner_left: f64,
    pub corner_right: f64,
}

/// The device's edges over a profile page, CSS px (the window's insets);
/// the runtime keeps 0 in a bubble whatever it is given. `qw_safe_area`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SafeArea {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// Where a widget is shown, fixed for its runtime's life.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Surface {
    /// A bubble in a chat: 50 to [`MAX_HEIGHT`] high, in the chat it was
    /// sent to.
    Message,
    /// The bot's profile page: in no chat, at least `viewport_height` (the
    /// page edge to edge, CSS px) and at most [`PAGE_MAX_HEIGHT`] high,
    /// under the device's `safe_area`.
    Profile {
        safe_area: SafeArea,
        viewport_height: f64,
    },
}

impl Surface {
    /// The most the widget may grow to, CSS px.
    pub fn max_height(self) -> f32 {
        match self {
            Self::Message => MAX_HEIGHT,
            Self::Profile { .. } => PAGE_MAX_HEIGHT,
        }
    }

    /// Puts the place into `options`, the JSON object `qw_create` takes:
    /// `surface`, `maxHeight` and `contentSafeArea`, and on a profile page
    /// `safeArea` and `viewportHeight`. Anything but an object is left as it is.
    pub fn write_options(self, content: ContentSafeArea, options: &mut Value) {
        let Some(map) = options.as_object_mut() else {
            return;
        };
        let content = json!({
            "top": content.top,
            "right": content.right,
            "bottom": content.bottom,
            "left": content.left,
            "cornerLeft": content.corner_left,
            "cornerRight": content.corner_right,
        });
        map.insert("maxHeight".into(), json!(self.max_height()));
        map.insert("contentSafeArea".into(), content);
        match self {
            Self::Message => {
                map.insert("surface".into(), json!("message"));
            }
            Self::Profile {
                safe_area,
                viewport_height,
            } => {
                map.insert("surface".into(), json!("profile"));
                map.insert(
                    "safeArea".into(),
                    json!({
                        "top": safe_area.top,
                        "right": safe_area.right,
                        "bottom": safe_area.bottom,
                        "left": safe_area.left,
                    }),
                );
                map.insert("viewportHeight".into(), json!(viewport_height));
            }
        }
    }
}

/// Viewer identity passed to a bot profile widget once the user has started
/// the bot (`context.viewer` in `qw_create`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetViewer {
    pub id: i64,
    pub first_name: String,
    pub last_name: String,
    pub username: String,
    pub is_premium: bool,
}

/// Build the `context` JSON object for a bot profile widget (`qw_create`).
///
/// Security invariants:
/// - `wallet` is never exposed (`false` unconditionally, omitted from JSON).
/// - When `!widget.is_bot_started`, `viewer` is omitted (`None`), `canQuery`
///   is `false`, and `backgroundQuery` is `false`.
pub fn bot_profile_context_json(
    widget: &crate::telegram::envelope::BotProfileWidget,
    viewer: Option<&WidgetViewer>,
) -> Value {
    if !widget.is_bot_started {
        return json!({
            "isCopy": false,
            "canQuery": false,
            "backgroundQuery": false,
            "chatType": "",
        });
    }
    let mut ctx = json!({
        "isCopy": false,
        "canQuery": widget.can_send_queries,
        "backgroundQuery": widget.can_send_background_queries,
        "chatType": "",
    });
    if let Some(viewer) = viewer
        && let Some(map) = ctx.as_object_mut()
    {
        let opt_str = |s: &str| {
            if s.is_empty() {
                Value::Null
            } else {
                Value::String(s.to_owned())
            }
        };
        map.insert(
            "viewer".into(),
            json!({
                "id": viewer.id,
                "firstName": opt_str(&viewer.first_name),
                "lastName": opt_str(&viewer.last_name),
                "username": opt_str(&viewer.username),
                "isPremium": viewer.is_premium,
            }),
        );
    }
    ctx
}
