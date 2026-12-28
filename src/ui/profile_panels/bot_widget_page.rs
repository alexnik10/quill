//! Bot Profile Widget page (TDLib 1.8.72 `botInfo.profile_widget`):
//! - Reconciles the active `WidgetKey::BotProfile` with `WidgetsUi` on the
//!   main window, forwarding `Surface::Profile` (`viewportHeight`,
//!   `contentSafeArea`) changes to the live runtime.
//! - Renders the interactive profile widget page with a top bar (bot name +
//!   actions menu for Copy Link / Share, View standard info, Report, Stop /
//!   Restart Bot), scrollable widget canvas, and a sticky bottom **Start** bar
//!   when `!profile_widget.is_bot_started` (which calls `sendBotStartMessage`).
//! - When `ChatPrefs::message_widgets` is `Off`, renders an opt-in banner card
//!   inside the standard bot profile opening the existing widget consent dialog.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::profile_modal::MODAL_WIDTH;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::shell_layout::INFO_PANEL_WIDTH;
use crate::ui::widget_bubble::{
    cursor_style, fallback_card, frame_scale, stopped_pill, widget_input_layer,
};
use crate::ui::widgets_state::{
    Identity, Poll, PresenceChange, ProfileHost, ProfileNoted, ProfilePass, ProfileViewport,
    Showing, WidgetEntry,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::message_widget::storage;
use quill::message_widget::surface::{
    ContentSafeArea, PAGE_MAX_HEIGHT, SafeArea, Surface, WidgetViewer, bot_profile_context_json,
};
use quill::message_widget::{Lifecycle, MIN_HEIGHT, PLACEHOLDER_HEIGHT, WidgetKey};
use quill::state::InfoPanelTarget;
use quill::telegram::envelope::BotProfileWidget;
use std::sync::Arc;

/// Default viewport height (CSS px) passed to `Surface::Profile` before the
/// viewport paint probe reports the container's measured height.
const DEFAULT_VIEWPORT_HEIGHT: f64 = 480.0;
/// Height of the bot widget page top bar (CSS px), reported as
/// `contentSafeArea.top`.
const HEADER_SAFE_TOP: f64 = 44.0;
/// Height of the sticky Start Bot bottom bar (CSS px), reported as
/// `contentSafeArea.bottom` while `!is_bot_started`.
const START_BAR_SAFE_BOTTOM: f64 = 56.0;

impl QuillApp {
    /// Eligible bot profile widget for `bot_user_id`: the user must be an
    /// unrestricted bot whose `botInfo.profile_widget` carries non-empty HTML.
    pub(in crate::ui) fn bot_profile_widget(&self, bot_user_id: i64) -> Option<&BotProfileWidget> {
        let session = self.session()?;
        let user = session.user(bot_user_id)?;
        if !user.is_bot || !user.restriction_reason.is_empty() {
            return None;
        }
        session
            .bots
            .bot_info
            .get(&bot_user_id)?
            .as_ref()?
            .profile_widget
            .as_ref()
            .filter(|w| !w.html.is_empty())
    }

    /// True when `user_id` should render the Bot Profile Widget page instead
    /// of the standard bot info layout.
    pub(in crate::ui) fn should_show_bot_widget_page(&self, user_id: i64) -> bool {
        self.widgets_allowed()
            && self.bot_profile_widget(user_id).is_some()
            && self.widgets.standard_info_bot != Some(user_id)
    }

    /// True when the currently shown info panel target is rendering a Bot
    /// Profile Widget page.
    pub(in crate::ui) fn showing_bot_widget_page(&self) -> bool {
        matches!(
            self.shown_info_target(),
            Some(InfoPanelTarget::User(user_id)) if self.should_show_bot_widget_page(user_id)
        )
    }

    /// Clear any per-bot "View standard info" fallback override.
    pub(in crate::ui) fn reset_bot_widget_standard_info(&mut self) {
        self.widgets.standard_info_bot = None;
    }

    /// Launch parameters for a `WidgetKey::BotProfile` runtime.
    #[allow(clippy::type_complexity)]
    pub(in crate::ui) fn bot_profile_launch_parts(
        &self,
        key: WidgetKey,
        bot_user_id: i64,
        cx: &App,
    ) -> Option<(
        String,
        String,
        String,
        serde_json::Value,
        Surface,
        ContentSafeArea,
        String,
        [u8; 3],
        Option<(f64, ContentSafeArea)>,
    )> {
        let widget = self.bot_profile_widget(bot_user_id)?.clone();
        let (theme, background) = self.widget_profile_theme(cx);
        let viewer = self.session().and_then(|s| {
            let me = s.user(s.my_user_id?)?;
            Some(WidgetViewer {
                id: me.id,
                first_name: me.first_name.clone(),
                last_name: me.last_name.clone(),
                username: me.username.clone(),
                is_premium: me.is_premium,
            })
        });
        let ctx = bot_profile_context_json(&widget, viewer.as_ref());
        let (viewport_height, content_safe_area) = self
            .widgets
            .entries
            .get(&key)
            .and_then(|e| e.profile_layout)
            .unwrap_or((DEFAULT_VIEWPORT_HEIGHT, ContentSafeArea::default()));
        let surface = Surface::Profile {
            safe_area: SafeArea::default(),
            viewport_height,
        };
        Some((
            widget.html,
            widget.chat_data,
            widget.public_data,
            ctx,
            surface,
            content_safe_area,
            theme,
            background,
            Some((viewport_height, content_safe_area)),
        ))
    }

    /// A main-window render pass begins: any bot profile widget drawn during
    /// this render notes itself via [`Self::note_profile_widget`], and once the
    /// frame finishes [`Self::reconcile_profile_widgets`] hides any profile
    /// widget that is no longer shown.
    pub(in crate::ui) fn begin_profile_widget_pass(&self, cx: &mut Context<Self>) {
        let has_shown_profile = self
            .widgets
            .entries
            .iter()
            .any(|(key, entry)| key.is_profile() && entry.presence.drawn_in(None));
        if !has_shown_profile && self.widgets.profile_pass.get() == ProfilePass::Idle {
            return;
        }
        let was_idle = self.widgets.profile_pass.get() == ProfilePass::Idle;
        self.widgets.profile_pass.set(ProfilePass::Queued(None));
        if was_idle {
            self.defer_screen(cx, |this, cx| this.reconcile_profile_widgets(cx));
        }
    }

    /// A bot profile widget rendered in the main window with `noted` geometry.
    pub(in crate::ui) fn note_profile_widget(
        &self,
        key: WidgetKey,
        noted: ProfileNoted,
        cx: &mut Context<Self>,
    ) {
        let was_idle = self.widgets.profile_pass.get() == ProfilePass::Idle;
        self.widgets
            .profile_pass
            .set(ProfilePass::Queued(Some((key, noted))));
        if was_idle {
            self.defer_screen(cx, |this, cx| this.reconcile_profile_widgets(cx));
        }
    }

    /// Reconcile the bot profile widget shown (or no longer shown) in the main
    /// window.
    fn reconcile_profile_widgets(&mut self, cx: &mut Context<Self>) {
        let seen = match self.widgets.profile_pass.replace(ProfilePass::Idle) {
            ProfilePass::Queued(seen) => seen,
            ProfilePass::Idle => None,
        };
        let seen_key = seen.map(|(key, _)| key);
        let left: Vec<WidgetKey> = self
            .widgets
            .entries
            .iter()
            .filter(|(key, entry)| {
                key.is_profile() && entry.presence.drawn_in(None) && Some(**key) != seen_key
            })
            .map(|(key, _)| *key)
            .collect();
        for key in left {
            self.widget_left(key, None);
        }
        self.prune_hidden_widgets();
        let mut redraw = false;
        let mut resume = false;
        if let Some((key, noted)) = seen
            && let WidgetKey::BotProfile { bot_user_id } = key
            && let Some(widget) = self.bot_profile_widget(bot_user_id).cloned()
        {
            let identity = Identity {
                html: widget.html.clone(),
                is_copy: false,
                can_send_queries: widget.is_bot_started && widget.can_send_queries,
                can_send_background_queries: widget.is_bot_started
                    && widget.can_send_background_queries,
                has_viewer: widget.is_bot_started,
            };
            let dir = self.widget_dir();
            let theme = self.widget_profile_theme(cx);
            let default_h =
                (noted.viewport_height as f32).clamp(PLACEHOLDER_HEIGHT, PAGE_MAX_HEIGHT);
            let entry = self.widgets.entries.entry(key).or_insert_with(|| {
                let stored = dir
                    .as_deref()
                    .map(|dir| storage::load(dir, key))
                    .unwrap_or_default();
                let height = stored
                    .height
                    .filter(|h| (MIN_HEIGHT..=PAGE_MAX_HEIGHT).contains(h))
                    .unwrap_or(default_h);
                WidgetEntry::new(stored, height)
            });
            entry.profile_layout = Some((noted.viewport_height, noted.content_safe_area));
            if entry.identity.as_ref() != Some(&identity) {
                entry.replace_content(identity, default_h);
            }
            let change = entry.presence.show(
                None,
                Showing {
                    width: noted.width,
                    view: None,
                },
            );
            let came_back = change == PresenceChange::CameBack;
            if came_back {
                entry.input_window = None;
                resume |= entry.ticks();
            }
            if let PresenceChange::Width(width) = change
                && let Some(runtime) = entry.runtime()
            {
                runtime.set_width(f64::from(width));
            }
            if let Some(live) = entry.live_mut() {
                if came_back {
                    live.runtime.set_visible(true);
                    live.runtime.set_width(f64::from(noted.width));
                }
                if live.theme != theme {
                    live.runtime.set_theme(theme.0.clone(), theme.1);
                    live.theme = theme;
                }
                let next_layout = (noted.viewport_height, noted.content_safe_area);
                if live.surface_layout != Some(next_layout) {
                    if live
                        .surface_layout
                        .is_none_or(|(vh, _)| (vh - next_layout.0).abs() > 0.5)
                    {
                        live.runtime.set_viewport_height(next_layout.0);
                    }
                    if live
                        .surface_layout
                        .is_none_or(|(_, csa)| csa != next_layout.1)
                    {
                        live.runtime.set_content_safe_area(next_layout.1);
                    }
                    live.surface_layout = Some(next_layout);
                }
            }
            if came_back && let Poll::Due(at) = entry.poll {
                entry.poll = Poll::Due(at.min(Instant::now()));
            }
            let restart = match &entry.lifecycle {
                Lifecycle::Due { .. }
                | Lifecycle::Loading { .. }
                | Lifecycle::Running(_)
                | Lifecycle::Failed { .. } => None,
                Lifecycle::Stopped { .. } if !came_back => None,
                other => other.restarts_on_return(),
            };
            if let Some(streak) = restart {
                redraw |= entry.lifecycle.is_stopped();
                entry.lifecycle = Lifecycle::Due { streak };
            }
        }
        if resume {
            self.request_animation_tick_for(None, 60, cx);
        }
        self.sync_widget_data();
        self.start_waiting_widgets(cx);
        self.schedule_widget_polls(cx);
        if redraw {
            cx.notify();
        }
    }

    /// Opt-in banner shown on the standard bot profile when the bot has a
    /// profile widget and widgets are currently `Off` (or a switch-back button
    /// when the user opted into standard info while widgets are `On`).
    pub(in crate::ui) fn bot_profile_widget_banner(
        &self,
        bot_user_id: i64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.bot_profile_widget(bot_user_id)?;
        if self.widgets_allowed() {
            if self.widgets.standard_info_bot != Some(bot_user_id) {
                return None;
            }
            let show_btn = Button::new(("bot-widget-show-again", bot_user_id as u64))
                .label(tr(keys::Q_PEOPLE_BOT_WIDGET_SHOW))
                .outline()
                .small()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.widgets.standard_info_bot = None;
                    cx.notify();
                }));
            return Some(
                div()
                    .id(("bot-widget-standard-banner", bot_user_id as u64))
                    .debug_selector(|| "bot-widget-standard-banner".to_string())
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(tr(keys::Q_PEOPLE_BOT_WIDGET_OFF_TITLE)),
                    )
                    .child(show_btn)
                    .into_any_element(),
            );
        }
        let enable_btn = Button::new(("bot-widget-opt-in-btn", bot_user_id as u64))
            .label(tr(keys::Q_CHAT_WIDGETS_TURN_ON))
            .outline()
            .small()
            .on_click(cx.listener(|this, _, _, cx| this.ask_to_allow_widgets(cx)));
        Some(
            div()
                .id(("bot-widget-opt-in-card", bot_user_id as u64))
                .debug_selector(|| "bot-widget-opt-in-card".to_string())
                .w_full()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .role(Role::Group)
                .aria_label(tr(keys::Q_PEOPLE_BOT_WIDGET_OFF_TITLE))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(IconName::TriangleAlert).small())
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(tr(keys::Q_PEOPLE_BOT_WIDGET_OFF_TITLE)),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(keys::Q_PEOPLE_BOT_WIDGET_OFF_TEXT)),
                )
                .child(
                    div().flex().child(
                        div()
                            .debug_selector(|| "bot-widget-opt-in-btn".to_string())
                            .child(enable_btn),
                    ),
                )
                .into_any_element(),
        )
    }

    /// Start the bot from the sticky bottom bar of its profile widget page.
    fn start_bot_from_profile_widget(&mut self, bot_user_id: i64, cx: &mut Context<Self>) {
        let chat_id = self
            .listed_private_chat(bot_user_id)
            .unwrap_or(ChatId(bot_user_id));
        self.press_bot_start(chat_id, bot_user_id, String::new(), cx);
    }

    /// Current presenter of the bot profile widget (`InfoPanel` vs `Modal`)
    /// and its best-known inner `(width, viewport_height)` in CSS px: the
    /// paint probe's measurement once painted for this host, otherwise a
    /// conservative fallback that fits inside the host without clipping.
    fn profile_widget_viewport(&self) -> (ProfileHost, f32, f64) {
        let host = if self.profile_modal_active() {
            ProfileHost::Modal
        } else {
            ProfileHost::InfoPanel
        };
        if let Some(measured) = self.widgets.profile_viewport.get()
            && measured.host == host
        {
            return (host, measured.width, f64::from(measured.height));
        }
        let fallback_width = match host {
            // Info panel is `INFO_PANEL_WIDTH` wide minus 1–2px chrome border.
            ProfileHost::InfoPanel => (INFO_PANEL_WIDTH - 2.0).max(1.0),
            // Profile modal is `MODAL_WIDTH` wide minus 2px `border_1()`.
            ProfileHost::Modal => (MODAL_WIDTH - 2.0).max(1.0),
        };
        (host, fallback_width, DEFAULT_VIEWPORT_HEIGHT)
    }

    /// Measures the actual inner bounds of the bot profile widget viewport
    /// during paint and requests a redraw when width or height changes (on
    /// first paint, panel/window resize, Start bar toggle, or modal switch).
    fn profile_widget_viewport_probe(
        &self,
        host: ProfileHost,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let viewport = self.widgets.profile_viewport.clone();
        let app = cx.weak_entity();
        let screen = self.screen_epoch();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let raw_width = f32::from(bounds.size.width);
                let raw_height = f32::from(bounds.size.height);
                if raw_width < 1.0 || raw_height < 1.0 {
                    return;
                }
                let next = ProfileViewport {
                    host,
                    width: raw_width.floor().max(1.0),
                    height: raw_height.floor().clamp(MIN_HEIGHT, PAGE_MAX_HEIGHT),
                };
                let changed = match viewport.get() {
                    Some(prev) => {
                        prev.host != next.host
                            || (prev.width - next.width).abs() > 0.5
                            || (prev.height - next.height).abs() > 0.5
                    }
                    None => true,
                };
                if changed {
                    viewport.set(Some(next));
                    let app = app.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = app.update(cx, |this, cx| {
                            this.in_screen_scope(screen, cx, |_, cx| {
                                cx.notify();
                            });
                        });
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }

    /// Interactive Bot Profile Widget page: top bar (bot name + actions menu),
    /// scrollable widget canvas, and sticky bottom **Start** bar when
    /// `!profile_widget.is_bot_started`.
    pub(in crate::ui) fn bot_widget_page(
        &self,
        user_id: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let session = self.session();
        let user = session.and_then(|s| s.user(user_id)).cloned();
        let info = session.and_then(|s| s.user_full_info(user_id)).cloned();
        let widget = self.bot_profile_widget(user_id).cloned();
        let is_bot_started = widget.as_ref().is_some_and(|w| w.is_bot_started);
        let name = user
            .as_ref()
            .map(|u| u.display_name())
            .unwrap_or_else(|| tr_with(keys::Q_PEOPLE_USER, &[("user_id", &user_id.to_string())]));
        let share_link = user
            .as_ref()
            .filter(|u| !u.username.is_empty())
            .map(|u| format!("https://t.me/{}", u.username));
        let blocked = info.as_ref().is_some_and(|i| i.blocked);
        let report_chat = self.listed_private_chat(user_id).filter(|id| {
            session.is_some_and(|s| s.chats.get(&id.0).is_some_and(|c| c.can_be_reported))
        });

        let owner = cx.weak_entity();
        let actions_btn = Button::new(("bot-widget-actions", user_id as u64))
            .icon(IconName::Ellipsis)
            .ghost()
            .small()
            .accessibility_label(tr(keys::Q_PEOPLE_BOT_WIDGET_ACTIONS))
            .dropdown_menu(move |mut menu, _, _| {
                if let Some(link) = share_link.clone() {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(tr(keys::CONTEXT_COPY_LINK))
                            .icon(IconName::Share2)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.copy_profile_text(
                                        &link,
                                        tr(keys::STAR_REF_LINK_COPIED_TITLE),
                                        cx,
                                    );
                                });
                            }),
                    );
                }
                {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(tr(keys::Q_PEOPLE_BOT_WIDGET_STANDARD_INFO))
                            .icon(IconName::Info)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.widgets.standard_info_bot = Some(user_id);
                                    cx.notify();
                                });
                            }),
                    );
                }
                if let Some(chat_id) = report_chat {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(tr(keys::PROFILE_REPORT))
                            .icon(IconName::Flag)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.open_message_report(chat_id, Vec::new(), cx);
                                });
                            }),
                    );
                }
                {
                    let owner = owner.clone();
                    let label = if blocked {
                        tr(keys::PROFILE_RESTART_BOT)
                    } else {
                        tr(keys::PROFILE_BLOCK_BOT)
                    };
                    menu = menu.item(PopupMenuItem::new(label).icon(IconName::Ban).on_click(
                        move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.toggle_bot_block(user_id, blocked, window, cx);
                            });
                        },
                    ));
                }
                menu
            });

        let header = div()
            .id(("bot-widget-page-header", user_id as u64))
            .debug_selector(|| "bot-widget-page-header".to_string())
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .font_semibold()
                    .truncate()
                    .child(name),
            )
            .child(
                div()
                    .debug_selector(|| "bot-widget-page-actions".to_string())
                    .child(actions_btn),
            );

        let key = WidgetKey::bot_profile(user_id);
        let (host, width, viewport_height) = self.profile_widget_viewport();
        let content_safe_area = ContentSafeArea {
            top: HEADER_SAFE_TOP,
            bottom: if is_bot_started {
                0.0
            } else {
                START_BAR_SAFE_BOTTOM
            },
            ..ContentSafeArea::default()
        };
        self.note_profile_widget(
            key,
            ProfileNoted {
                width,
                viewport_height,
                content_safe_area,
            },
            cx,
        );

        let entry = self.widgets.entries.get(&key);
        let id = user_id as u64;
        let app = cx.weak_entity();
        let canvas_el: AnyElement = match entry {
            Some(entry) if matches!(entry.lifecycle, Lifecycle::Failed { .. }) => fallback_card(id),
            Some(entry)
                if matches!(entry.lifecycle, Lifecycle::Stopped { .. })
                    && entry.frame.is_none() =>
            {
                fallback_card(id)
            }
            Some(entry) if entry.frame.is_some() => {
                if let Some((image, w, h)) = entry.frame.as_ref() {
                    let stopped = matches!(entry.lifecycle, Lifecycle::Stopped { .. });
                    let scale = frame_scale(*w, width);
                    let (w, h) = (*w * scale, *h * scale);
                    let image: Arc<RenderImage> = (**image).clone();
                    let cursor = entry
                        .live()
                        .map(|live| live.cursor.as_str())
                        .and_then(cursor_style);
                    div()
                        .id(("bot-widget-frame", id))
                        .debug_selector(|| "bot-widget-frame".to_string())
                        .relative()
                        .w(px(w))
                        .h(px(h))
                        .child(img(ImageSource::Render(image)).w(px(w)).h(px(h)))
                        .when(!stopped, |card| {
                            card.child(widget_input_layer(app, key, cursor, scale))
                        })
                        .when(stopped, |card| card.child(stopped_pill()))
                        .into_any_element()
                } else {
                    fallback_card(id)
                }
            }
            _ => {
                let h = entry.map_or(viewport_height as f32, |e| e.height);
                div()
                    .id(("bot-widget-placeholder", id))
                    .debug_selector(|| "bot-widget-placeholder".to_string())
                    .w(px(width))
                    .h(px(h))
                    .role(Role::Label)
                    .aria_label(tr(keys::IN_DLG_WIDGET))
                    .into_any_element()
            }
        };

        let mut page = div()
            .id(("bot-widget-page", id))
            .debug_selector(|| "bot-widget-page".to_string())
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id(("bot-widget-page-viewport", id))
                    .debug_selector(|| "bot-widget-page-viewport".to_string())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(self.profile_widget_viewport_probe(host, cx))
                    .child(
                        div()
                            .id(("bot-widget-page-scroll", id))
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .w_full()
                            .overflow_y_scroll()
                            .with_scrollbar()
                            .child(canvas_el),
                    ),
            );

        if !is_bot_started {
            let start_btn = Button::new(("bot-widget-start-btn", id))
                .label(tr(keys::Q_OPS_BOT_START))
                .primary()
                .w_full()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.start_bot_from_profile_widget(user_id, cx);
                }));
            page = page.child(
                div()
                    .id(("bot-widget-start-bar", id))
                    .debug_selector(|| "bot-widget-start-bar".to_string())
                    .flex_none()
                    .w_full()
                    .p_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .debug_selector(|| "bot-widget-start-btn".to_string())
                            .child(start_btn),
                    ),
            );
        }

        page.into_any_element()
    }
}
