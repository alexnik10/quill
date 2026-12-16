#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::shell::{DialogKind, QuillShell};
use super::status_note::StatusNote;
use super::story_viewer::chrome;
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::premium_hub::PremiumFeature;
use quill::state::StoryStealthMode;
use quill::story_stealth::{
    StealthButton, StealthPeriods, StealthPress, StealthToast, about_text, active_left, press,
};
use quill::story_tray_walk::story_to_open;
use quill::story_viewer::StoryOpenScope;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

const TOAST_DURATION: Duration = Duration::from_secs(4);
const COOLDOWN_LABEL_OPACITY: f32 = 0.5;
const BOX_WIDTH: f32 = 364.;
const LOGO: f32 = 88.;
const LOGO_GLYPH: f32 = 45.;
const TOAST_MAX_WIDTH: f32 = 340.;

/// The stealth-mode box. Its cooldown countdown redraws on the frame clock
/// (once a second), asked for by the box's own draw while a countdown shows.
pub(super) struct StealthBox {
    pub(super) open_after: Option<ChatId>,
    pub(super) stage: StealthStage,
}

/// The box's button press. `Activating` leaves with the answer to its own
/// request: stealth mode on (the box closes), or the refusal (`Failed`,
/// whose reason the box shows and whose button asks again); closing the box
/// drops it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum StealthStage {
    Idle,
    Activating(quill::ids::RequestId),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ShownStealthToast {
    pub(super) toast: StealthToast,
    pub(super) until: Instant,
}

struct StealthFacts {
    mode: StoryStealthMode,
    premium: bool,
    periods: StealthPeriods,
    stage: StealthStage,
}

impl StealthFacts {
    fn activating(&self) -> bool {
        matches!(self.stage, StealthStage::Activating(_))
    }

    fn failure(&self) -> Option<&str> {
        match &self.stage {
            StealthStage::Failed(reason) => Some(reason),
            _ => None,
        }
    }
}

impl QuillApp {
    fn stealth_facts(&self) -> StealthFacts {
        let session = self.session();
        StealthFacts {
            mode: session.map(|s| s.stories.stealth).unwrap_or_default(),
            premium: session.is_some_and(|s| s.my_is_premium()),
            periods: session
                .map(|s| s.stories.stealth_periods)
                .unwrap_or_default(),
            stage: self
                .stories
                .stealth_box
                .as_ref()
                .map_or(StealthStage::Idle, |b| b.stage.clone()),
        }
    }

    pub(in crate::ui) fn setup_story_stealth(
        &mut self,
        open_after: Option<ChatId>,
        cx: &mut Context<Self>,
    ) {
        let mode = self.stealth_facts().mode;
        if let Some(left) = active_left(mode, now_unix_secs()) {
            if let Some(chat_id) = open_after {
                self.open_peer_stories(chat_id, cx);
            }
            self.show_stealth_toast(StealthToast::already(left), cx);
        } else {
            self.stories.stealth_box = Some(StealthBox {
                open_after,
                stage: StealthStage::Idle,
            });
            self.open_box(DialogKind::StoryStealth);
        }
        cx.notify();
    }

    fn open_peer_stories(&mut self, chat_id: ChatId, cx: &mut Context<Self>) {
        let story = self
            .session()
            .and_then(|s| s.stories.tray.get(&chat_id.0))
            .and_then(story_to_open);
        if let Some(story) = story {
            self.open_story_viewer(chat_id, story, StoryOpenScope::Tray, cx);
        }
    }

    fn show_stealth_toast(&mut self, toast: StealthToast, cx: &mut Context<Self>) {
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.stealth_toast = Some(ShownStealthToast {
                toast,
                until: Instant::now() + TOAST_DURATION,
            });
            // A held story's tick has ended: it runs again to clear the toast.
            self.ensure_story_tick(cx);
            self.notify_story(cx);
        } else {
            self.set_status_note(StatusNote::info(toast.plain_text()), cx);
        }
    }

    pub(in crate::ui) fn close_stealth_box(&mut self) {
        self.stories.stealth_box = None;
    }

    fn press_story_stealth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stories.stealth_box.is_none() {
            return;
        }
        let facts = self.stealth_facts();
        match press(
            facts.mode,
            now_unix_secs(),
            facts.premium,
            facts.activating(),
        ) {
            StealthPress::EnabledToast => {
                self.close_stealth_box();
                self.show_stealth_toast(StealthToast::activated(facts.periods), cx);
            }
            StealthPress::PremiumPreview => {
                self.open_premium_at(PremiumFeature::UpgradedStories, cx)
            }
            StealthPress::CooldownToast => {
                self.close_stealth_box();
                self.show_stealth_toast(StealthToast::cooldown(), cx);
            }
            StealthPress::Activate => {
                if let Some(live) = self.live.as_mut() {
                    // The stage is entered once the request is out, with its
                    // id: only its answer (or the refusal to it) moves the box.
                    match live.driver.activate_story_stealth_mode() {
                        Ok(request) => {
                            if let Some(stealth_box) = self.stories.stealth_box.as_mut() {
                                stealth_box.stage = StealthStage::Activating(request);
                            }
                        }
                        Err(_) => self.set_note(StatusNote::error(tr(
                            keys::Q_MEDIA_COULD_NOT_ENABLE_STEALTH_MODE,
                        ))),
                    }
                } else if self.demo_session.is_some() {
                    self.set_note(StatusNote::info(tr(
                        keys::Q_MEDIA_DEMO_STEALTH_MODE_NEEDS_LIVE,
                    )));
                }
            }
            StealthPress::Wait => {}
        }
        self.close_kit_dialog_if_done(DialogKind::StoryStealth, window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn drain_story_stealth(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(open_after) = self.stories.stealth_box.as_ref().map(|b| b.open_after) else {
            return false;
        };
        let facts = self.stealth_facts();
        if !facts.mode.is_active(now_unix_secs()) {
            self.take_stealth_refusal(cx);
            return false;
        }
        self.close_stealth_box();
        if let Some(chat_id) = open_after {
            self.open_peer_stories(chat_id, cx);
        }
        self.show_stealth_toast(StealthToast::activated(facts.periods), cx);
        cx.notify();
        true
    }

    /// The activation this box sent ended without stealth mode: the server
    /// refused it, or the request is gone with no answer (the client
    /// restarted, the continuation was dropped). The box shows why, and its
    /// button asks again.
    fn take_stealth_refusal(&mut self, cx: &mut Context<Self>) {
        let Some(StealthStage::Activating(request)) =
            self.stories.stealth_box.as_ref().map(|b| b.stage.clone())
        else {
            return;
        };
        let reason = self
            .session()
            .and_then(|s| s.stories.stealth_refusal.as_ref())
            .filter(|(refused, _)| *refused == request)
            .map(|(_, reason)| reason.clone());
        let reason = reason.or_else(|| {
            (!self.story_request_pending(request))
                .then(|| tr(keys::Q_MEDIA_COULD_NOT_ENABLE_STEALTH_MODE).to_string())
        });
        if let Some(reason) = reason {
            if let Some(stealth_box) = self.stories.stealth_box.as_mut() {
                stealth_box.stage = StealthStage::Failed(reason);
            }
            cx.notify();
        }
    }

    pub(in crate::ui) fn story_stealth_toast(&self) -> Option<AnyElement> {
        let shown = self
            .stories
            .viewer_ui()
            .stealth_toast
            .as_ref()
            .filter(|shown| shown.until > Instant::now())?;
        let (text, bold) = quill::lang::format::split_bold(&shown.toast.text);
        let style = HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let highlights: Vec<_> = bold.into_iter().map(|range| (range, style)).collect();
        let label = match shown.toast.title {
            Some(title) => format!("{title}. {text}"),
            None => text.clone(),
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("story-stealth-toast")
                        .debug_selector(|| "story-stealth-toast".into())
                        .role(gpui_kit::Role::Status)
                        .aria_label(label)
                        .max_w(px(TOAST_MAX_WIDTH))
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .px(px(16.))
                        .py(px(10.))
                        .rounded(px(8.))
                        .bg(hsla(0., 0., 0., 0.7))
                        .text_color(chrome::fg())
                        .text_sm()
                        .children(
                            shown
                                .toast
                                .title
                                .map(|title| div().font_weight(FontWeight::SEMIBOLD).child(title)),
                        )
                        .child(StyledText::new(text).with_highlights(highlights)),
                )
                .into_any_element(),
        )
    }

    pub(in crate::ui) fn build_story_stealth_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::StoryStealth, |this, _, cx| {
                this.close_stealth_box();
                cx.notify();
            });
        app.update(cx, |this, cx| {
            let facts = this.stealth_facts();
            let open_after = this
                .stories
                .stealth_box
                .as_ref()
                .is_some_and(|stealth_box| stealth_box.open_after.is_some());
            let button = StealthButton::of(facts.mode, now_unix_secs(), facts.premium, open_after);
            // The countdown moves once a second: the frame clock redraws the
            // box while it shows one, and stops when the button has none.
            if matches!(button, StealthButton::Cooldown { .. }) {
                this.request_animation_tick(1, cx);
            }
            let body = stealth_box_body(&facts, cx);
            let footer = stealth_box_button(button, cx);
            let body = Rc::new(Cell::new(Some(body)));
            dialog
                .overlay(true)
                .w(px(BOX_WIDTH))
                .content(crate::ui::shell::scrollable_dialog_content(
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    },
                ))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

fn stealth_box_body(facts: &StealthFacts, cx: &mut Context<QuillApp>) -> AnyElement {
    let feature = |id: &'static str, icon: IconName, title: &'static str, about: String| {
        h_flex()
            .id(id)
            .debug_selector(move || id.into())
            .w_full()
            .items_start()
            .gap_4()
            .child(
                Icon::new(icon)
                    .with_size(px(28.))
                    .flex_none()
                    .text_color(cx.theme().primary),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(about),
                    ),
            )
    };
    v_flex()
        .id("story-stealth-box")
        .debug_selector(|| "story-stealth-box".into())
        .w_full()
        .items_center()
        .gap_2()
        .pt_2()
        .pb_1()
        .child(
            div()
                .size(px(LOGO))
                .flex_none()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(cx.theme().primary)
                .child(
                    Icon::new(IconName::HatGlasses)
                        .with_size(px(LOGO_GLYPH))
                        .text_color(cx.theme().primary_foreground),
                ),
        )
        .child(
            div()
                .pt_2()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(tr(keys::STEALTH_MODE_TITLE)),
        )
        .child(
            div()
                .id("story-stealth-about")
                .debug_selector(|| "story-stealth-about".into())
                .pb_2()
                .text_sm()
                .text_center()
                .text_color(cx.theme().muted_foreground)
                .child(about_text(facts.premium)),
        )
        .children(facts.failure().map(str::to_string).map(|reason| {
            div()
                .id("story-stealth-failure")
                .debug_selector(|| "story-stealth-failure".into())
                .role(gpui_kit::Role::Alert)
                .w_full()
                .text_sm()
                .text_center()
                .text_color(cx.theme().danger)
                .child(reason)
        }))
        .child(
            v_flex()
                .w_full()
                .gap_4()
                .child(feature(
                    "story-stealth-past",
                    IconName::RotateCcwClock,
                    tr(keys::STEALTH_MODE_PAST_TITLE),
                    facts.periods.past_about(),
                ))
                .child(feature(
                    "story-stealth-next",
                    IconName::Timer,
                    tr(keys::STEALTH_MODE_NEXT_TITLE),
                    facts.periods.next_about(),
                )),
        )
        .into_any_element()
}

fn stealth_box_button(button: StealthButton, cx: &mut Context<QuillApp>) -> AnyElement {
    let label = button.label();
    let dimmed = matches!(button, StealthButton::Cooldown { .. });
    let locked = matches!(button, StealthButton::Unlock);
    div()
        .w_full()
        .debug_selector(|| "story-stealth-button".into())
        .child(
            Button::new("story-stealth-button")
                .primary()
                .large()
                .w_full()
                .accessibility_label(label.clone())
                .child(
                    div()
                        .font_semibold()
                        .opacity(if dimmed { COOLDOWN_LABEL_OPACITY } else { 1. })
                        .child(label),
                )
                .when(locked, |this| {
                    this.child(Icon::new(IconName::Lock).with_size(px(16.)))
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.press_story_stealth(window, cx);
                })),
        )
        .into_any_element()
}

crate::ui::shell::register_dialogs! {
    StoryStealth => DialogSpec::new(
        4030,
        |app| app.stories.stealth_box.is_some(),
        QuillApp::build_story_stealth_dialog,
    )
    .close(|app, _, cx| {
            app.close_stealth_box();
            cx.notify();
        }),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "story_stealth_ui_tests.rs"]
mod tests;
