//! The sheet's choices, in the order they are made: who posts it, the
//! caption, who can see it, how long it stays, the stickers of media that
//! did not come from the editor, and the two switches.
#![deny(clippy::indexing_slicing)]

use super::{QuillApp, section};
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr, trn, trn_with};
use quill::story_composer::{StoryExpiry, StoryPrivacy};

/// The contacts list under Selected Users, before it scrolls.
const USERS_MAX_HEIGHT: f32 = 200.;

fn privacy_icon(privacy: StoryPrivacy) -> IconName {
    match privacy {
        StoryPrivacy::Everyone => IconName::Globe,
        StoryPrivacy::Contacts => IconName::Users,
        StoryPrivacy::CloseFriends => IconName::Star,
        StoryPrivacy::SelectedUsers => IconName::UserCheck,
    }
}

fn expiry_hours(expiry: StoryExpiry) -> i32 {
    expiry.seconds() / 3600
}

impl QuillApp {
    /// Every section the composer's mode has, top to bottom.
    pub(super) fn story_sheet_choices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let composer = &self.stories.composer;
        let is_edit = composer.is_edit();
        // Privacy is the server's to ignore for a channel or group post
        // (`postStory`, td_api.tl:13715), and `editStory` has no field for
        // it, nor for the period or the switches.
        let show_privacy = !is_edit && composer.post_as().is_none();
        // Areas change only with new media (td_api.tl:13732), and the
        // editor's canvas places its own.
        let areas_editable =
            (!is_edit || composer.media.is_some()) && !composer.areas_from_editor();
        let mut choices: Vec<AnyElement> = Vec::new();
        choices.extend(self.story_sheet_post_as(cx));
        choices.push(self.story_sheet_caption(cx));
        if show_privacy {
            choices.push(self.story_sheet_privacy(cx));
        }
        if !is_edit {
            choices.push(self.story_sheet_expiry(cx));
        }
        if areas_editable {
            choices.push(self.story_sheet_stickers(cx));
        }
        if !is_edit {
            choices.push(self.story_sheet_switches(cx));
        }
        choices
    }

    fn story_sheet_caption(&self, cx: &mut Context<Self>) -> AnyElement {
        section(
            tr(keys::Q_MEDIA_CAPTION),
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    Textarea::new(&self.stories.composer_caption)
                        .aria_label(tr(keys::Q_MEDIA_STORY_CAPTION))
                        .h(px(60.)),
                )
                .children(self.story_music_row(cx)),
            cx,
        )
        .into_any_element()
    }

    /// The four audiences as a two-by-two choice, each with its mark, and
    /// the contacts to pick from under Selected Users.
    fn story_sheet_privacy(&self, cx: &mut Context<Self>) -> AnyElement {
        let composer = &self.stories.composer;
        let current = composer.privacy;
        let busy = composer.stage.busy();
        let picked = composer.selected_user_ids.len();
        // The chosen audience in the accent, washed, as a picked segment.
        let accent = cx.theme().primary;
        let chosen = ButtonCustomVariant::new(cx)
            .color(accent.opacity(0.14))
            .foreground(accent)
            .hover(accent.opacity(0.18))
            .hover_foreground(accent)
            .active(accent.opacity(0.22));
        let options = StoryPrivacy::ALL.into_iter().map(|privacy| {
            let selected = privacy == current;
            let label = if privacy == StoryPrivacy::SelectedUsers && picked > 0 {
                format!(
                    "{} · {}",
                    privacy.label(),
                    trn(keys::STORY_PRIVACY_PEOPLE, picked)
                )
            } else {
                privacy.label().to_string()
            };
            Button::new(("story-sheet-privacy", privacy as u64))
                .role(gpui_kit::Role::RadioButton)
                .selected(selected)
                .map(|this| {
                    if selected {
                        this.custom(chosen)
                    } else {
                        this.outline()
                    }
                })
                .w_full()
                .justify_start()
                .icon(privacy_icon(privacy))
                .label(label)
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.stories.composer.privacy = privacy;
                    this.stories.composer.clear_error();
                    cx.notify();
                }))
        });
        let grid = div()
            .id("story-sheet-privacy")
            .debug_selector(|| "story-sheet-privacy".to_string())
            .role(gpui_kit::Role::RadioGroup)
            .aria_label(tr(keys::Q_MEDIA_WHO_CAN_SEE_IT))
            .grid()
            .grid_cols(2)
            .gap_2()
            .children(options);
        section(
            tr(keys::Q_MEDIA_WHO_CAN_SEE_IT),
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(grid)
                .when(current == StoryPrivacy::SelectedUsers, |this| {
                    this.child(self.story_sheet_users(cx))
                }),
            cx,
        )
        .into_any_element()
    }

    /// Selected Users: a search field over the contacts, each with a box.
    fn story_sheet_users(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.stories.composer_user_search.read(cx).value();
        let rows = self.g1_contact_rows(&query, cx);
        let selected = self.stories.composer.selected_user_ids.clone();
        let mut list = div()
            .id("story-composer-users")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(USERS_MAX_HEIGHT))
            .overflow_y_scroll()
            .with_scrollbar();
        if rows.is_empty() {
            list = list.child(
                div()
                    .py_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_MEDIA_NO_CONTACTS_FOUND)),
            );
        }
        for row in rows.iter().take(50) {
            list = list.child(self.g1_contact_checkbox(
                "story-composer".to_string(),
                row,
                selected.contains(&row.user_id),
                row.user_id,
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Textarea::new(&self.stories.composer_user_search)
                    .aria_label(tr(keys::Q_MEDIA_SEARCH_STORY_RECIPIENTS))
                    .h(px(32.)),
            )
            .child(list)
            .into_any_element()
    }

    /// How long the story stays, as one segmented control. Without Premium
    /// only a day is open; the others carry a lock and say why when chosen
    /// (tdesktop `FillPeriodMenu`, as the editor's period menu does).
    fn story_sheet_expiry(&self, cx: &mut Context<Self>) -> AnyElement {
        let premium = self.session().is_some_and(|s| s.my_is_premium());
        let current = self.stories.composer.expiry;
        let busy = self.stories.composer.stage.busy();
        let selected = StoryExpiry::ALL
            .iter()
            .position(|expiry| *expiry == current)
            .unwrap_or_default();
        let tabs = StoryExpiry::ALL.into_iter().map(|expiry| {
            let open = premium || expiry == StoryExpiry::Day;
            Tab::new()
                .label(trn(keys::HOURS, expiry_hours(expiry)))
                .flex_1()
                .disabled(busy)
                .when(!open, |tab| tab.prefix(Icon::new(IconName::Lock).xsmall()))
        });
        let bar = TabBar::new("story-sheet-expiry")
            .segmented()
            .w_full()
            .children(tabs)
            .selected_index(selected)
            .on_click(cx.listener(move |this, index: &usize, _, cx| {
                let Some(&expiry) = StoryExpiry::ALL.get(*index) else {
                    return;
                };
                if premium || expiry == StoryExpiry::Day {
                    this.stories.composer.expiry = expiry;
                    this.stories.composer.clear_error();
                } else {
                    this.set_note(StatusNote::info(trn_with(
                        keys::STORY_PERIOD_PREMIUM,
                        expiry_hours(expiry),
                        &[("link", tr(keys::STORY_PERIOD_PREMIUM_LINK))],
                    )));
                }
                cx.notify();
            }));
        section(tr(keys::Q_MEDIA_EXPIRES_AFTER), bar, cx).into_any_element()
    }

    /// The link and reaction stickers of media picked straight into the
    /// sheet (the editor places its own on the canvas).
    fn story_sheet_stickers(&self, cx: &mut Context<Self>) -> AnyElement {
        // One row: the fields' own placeholders say which is which.
        section(
            tr(keys::Q_MEDIA_STORY_STICKERS),
            div()
                .flex()
                .gap_2()
                .child(
                    div().flex_grow(3.).flex_basis(px(0.)).min_w_0().child(
                        Textarea::new(&self.stories.composer_link)
                            .aria_label(tr(keys::Q_MEDIA_LINK_STICKER_URL))
                            .h(px(32.)),
                    ),
                )
                .child(
                    div().flex_grow(2.).flex_basis(px(0.)).min_w_0().child(
                        Textarea::new(&self.stories.composer_reaction)
                            .aria_label(tr(keys::Q_MEDIA_REACTION_STICKERS_EMOJI_SPACE_SEPARATED))
                            .h(px(32.)),
                    ),
                ),
            cx,
        )
        .into_any_element()
    }

    /// Keep on the profile (or the channel's or group's page) after it
    /// expires, and Allow Screenshots, which is the post's
    /// `protect_content` the other way round (tdesktop `SetupOptions`).
    fn story_sheet_switches(&self, cx: &mut Context<Self>) -> AnyElement {
        let composer = &self.stories.composer;
        let hours = expiry_hours(composer.expiry);
        let page = composer.post_as().map(|chat| {
            self.session()
                .and_then(|session| session.chats.get(&chat))
                .is_some_and(|chat| chat.is_channel())
        });
        let (keep, keep_about) = match page {
            None => (keys::STORY_KEEP, keys::STORY_KEEP_ABOUT),
            Some(true) => (keys::STORY_KEEP_CHANNEL, keys::STORY_KEEP_CHANNEL_ABOUT),
            Some(false) => (keys::STORY_KEEP_GROUP, keys::STORY_KEEP_GROUP_ABOUT),
        };
        let busy = composer.stage.busy();
        let keep_row = switch_row(
            Switch::new("story-composer-post-to-chat-page")
                .checked(composer.post_to_chat_page)
                .disabled(busy)
                .on_click(cx.listener(|this, &on: &bool, _, cx| {
                    this.stories.composer.post_to_chat_page = on;
                    this.stories.composer.clear_error();
                    cx.notify();
                })),
            tr(keep),
            Some(trn(keep_about, hours)),
            cx,
        );
        let screenshots_row = switch_row(
            Switch::new("story-composer-allow-screenshots")
                .checked(!composer.protect_content)
                .disabled(busy)
                .on_click(cx.listener(|this, &on: &bool, _, cx| {
                    this.stories.composer.protect_content = !on;
                    this.stories.composer.clear_error();
                    cx.notify();
                })),
            tr(keys::STORY_SCREENSHOTS),
            None,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(keep_row)
            .child(screenshots_row)
            .into_any_element()
    }
}

/// A switch's row: what it does (and what that means) leading, the switch
/// trailing.
fn switch_row(switch: Switch, label: &'static str, about: Option<String>, cx: &App) -> Div {
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().foreground)
                        .child(label),
                )
                .children(about.map(|about| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(about)
                })),
        )
        .child(switch.accessibility_label(label))
}
