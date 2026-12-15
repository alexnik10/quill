//! Interest categories picker for the Newsfeed (`getNewsfeedInterestCategories`
//! / `setNewsfeedInterestCategories`), rendered both inline when
//! `NewsfeedItem::InterestCategories` appears and from the header Interests button.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::newsfeed_state::CompactInterestsDrawer;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::state::InterestSave;
use quill::state::fetch::Fetch;
use std::collections::HashSet;

impl QuillApp {
    /// Current effective selection: draft edits if the user clicked a chip,
    /// otherwise TDLib's saved `selected_category_ids`.
    pub(super) fn selected_newsfeed_interests(&self) -> HashSet<i32> {
        if let Some(draft) = self.newsfeed.draft_interests.as_ref() {
            return draft.clone();
        }
        self.session()
            .and_then(|s| s.newsfeed.interests.data())
            .map(|cats| cats.selected_category_ids.iter().copied().collect())
            .unwrap_or_default()
    }

    pub(super) fn toggle_newsfeed_interest(&mut self, category_id: i32, cx: &mut Context<Self>) {
        let mut selected = self.selected_newsfeed_interests();
        if !selected.remove(&category_id) {
            selected.insert(category_id);
        }
        self.newsfeed.draft_interests = Some(selected);
        self.notify_sidebar(cx);
        cx.notify();
    }

    pub(super) fn save_newsfeed_interests(&mut self, cx: &mut Context<Self>) {
        let mut ids: Vec<i32> = self.selected_newsfeed_interests().into_iter().collect();
        ids.sort_unstable();
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.set_newsfeed_interest_categories(ids);
        } else if let Some(session) = self.demo_session.as_mut()
            && let Some(cats) = session.newsfeed.interests.data_mut()
        {
            cats.selected_category_ids = ids;
        }
        self.newsfeed.draft_interests = None;
        self.newsfeed.compact_interests = CompactInterestsDrawer::Closed;
        self.set_note(StatusNote::info(tr(keys::Q_NEWSFEED_INTERESTS_SAVED)));
        self.notify_sidebar(cx);
        cx.notify();
    }

    /// Renders the Interest Categories card (inline or header drawer).
    pub(super) fn render_newsfeed_interests_card(
        &self,
        id_prefix: &'static str,
        closable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let interests = self.session().map(|s| &s.newsfeed.interests);
        let save_stage = self
            .session()
            .map(|s| &s.newsfeed.interest_save)
            .cloned()
            .unwrap_or_default();
        let saving = matches!(save_stage, InterestSave::Saving { .. });
        let selected = self.selected_newsfeed_interests();

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(theme.foreground)
                            .child(tr(keys::Q_NEWSFEED_INTERESTS_TITLE)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr(keys::Q_NEWSFEED_INTERESTS_SUBTITLE)),
                    ),
            )
            .when(closable, |this| {
                this.child(
                    Button::new(format!("{id_prefix}-close"))
                        .icon(IconName::X)
                        .small()
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if id_prefix == "newsfeed-compact-interests-panel" {
                                this.toggle_compact_newsfeed_interests(cx);
                            } else {
                                this.dismiss_inline_newsfeed_interests(cx);
                            }
                        })),
                )
            });

        let body: AnyElement = match interests {
            Some(Fetch::Ready(data))
            | Some(Fetch::Loading {
                stale: Some(data), ..
            }) => {
                let mut chips = div().flex().flex_wrap().gap_1p5();
                for cat in &data.categories {
                    let cat_id = cat.id;
                    let is_selected = selected.contains(&cat_id);
                    let label = if cat.emoji.is_empty() {
                        cat.title.clone()
                    } else {
                        format!("{} {}", cat.emoji, cat.title)
                    };
                    let mut btn = Button::new(format!("{id_prefix}-chip-{cat_id}"))
                        .label(label)
                        .small()
                        .rounded_full();
                    btn = if is_selected {
                        btn.primary()
                    } else {
                        btn.outline()
                    };
                    chips = chips.child(btn.on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_newsfeed_interest(cat_id, cx);
                    })));
                }
                chips.into_any_element()
            }
            Some(Fetch::Failed { error, .. }) => div()
                .text_xs()
                .text_color(theme.danger)
                .child(error.clone())
                .into_any_element(),
            _ => div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(keys::Q_NEWSFEED_LOADING))
                .into_any_element(),
        };

        let mut card = div()
            .id(id_prefix)
            .debug_selector(move || id_prefix.into())
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .rounded_lg()
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .child(header)
            .child(body);

        if let InterestSave::Failed(err) = save_stage {
            card = card.child(div().text_xs().text_color(theme.danger).child(err));
        }

        let footer = div().flex().justify_end().gap_2().child(
            Button::new(format!("{id_prefix}-save"))
                .label(tr(keys::SETTINGS_SAVE))
                .small()
                .primary()
                .loading(saving)
                .disabled(saving)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_newsfeed_interests(cx);
                })),
        );

        card.child(footer).into_any_element()
    }
}
