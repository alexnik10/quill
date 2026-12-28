//! Newsfeed sponsored messages: deterministic interleaving planner honoring
//! `messages_before_first`, `messages_between`, and at-least-two-screens
//! spacing, plus display/click/report wiring.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::chat_row::chat_avatar;
use super::super::chat_theme::{accent_strong, text_on_fill};
use super::super::newsfeed_state::{NewsfeedItemKey, NewsfeedReportSheet};
use super::media::{
    clamp_collapsed_preview, content_body_with_entities, extract_media_preview,
    render_collapsed_media_thumb, render_expanded_media_preview, resolve_photo_path,
};
use super::transition::{TransitionSample, lerp};
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::settings::NewsfeedViewMode;
use quill::state::NewsfeedAds;
use quill::state::fetch::Fetch;
use quill::telegram::envelope::{ReportSponsoredResult, SponsoredMessage};

/// One entry in the interleaved Newsfeed list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InterleavedSlot {
    FeedItem(usize),
    Sponsored(usize),
}

/// Minimum feed items between two ads to guarantee at least two screens of
/// posts between consecutive ads (assuming ~2 posts per screen).
pub(super) const MIN_POSTS_PER_TWO_SCREENS: usize = 4;

/// Interleaves `ads` into `feed_len` posts honoring `messages_before_first`,
/// `messages_between`, and at-least-two-screens spacing (`two_screen_posts`).
pub(super) fn interleave_sponsored(
    feed_len: usize,
    ads: Option<&NewsfeedAds>,
    two_screen_posts: usize,
) -> Vec<InterleavedSlot> {
    let mut out = Vec::with_capacity(feed_len + ads.map_or(0, |a| a.messages.len()));
    let Some(ads) = ads.filter(|a| !a.messages.is_empty()) else {
        for i in 0..feed_len {
            out.push(InterleavedSlot::FeedItem(i));
        }
        return out;
    };
    let before_first = usize::try_from(ads.messages_before_first.max(0)).unwrap_or(0);
    let between = usize::try_from(ads.messages_between.max(0))
        .unwrap_or(0)
        .max(two_screen_posts);
    let mut next_ad = 0usize;
    let mut posts_since_ad = 0usize;

    for i in 0..feed_len {
        if next_ad < ads.messages.len() {
            let due = if next_ad == 0 {
                i >= before_first
            } else {
                posts_since_ad >= between
            };
            if due {
                out.push(InterleavedSlot::Sponsored(next_ad));
                next_ad += 1;
                posts_since_ad = 0;
            }
        }
        out.push(InterleavedSlot::FeedItem(i));
        posts_since_ad += 1;
    }
    // If the feed had exactly `before_first` posts, still allow the first ad at end.
    if next_ad == 0 && feed_len >= before_first && !ads.messages.is_empty() {
        out.push(InterleavedSlot::Sponsored(0));
    }
    out
}

impl QuillApp {
    /// Marks a Newsfeed sponsored message as viewed once per Newsfeed session.
    pub(super) fn mark_newsfeed_sponsored_viewed(&mut self, message_id: i64) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.view_newsfeed_sponsored_message(message_id);
        } else if let Some(session) = self.demo_session.as_mut() {
            session.newsfeed.viewed_ads.insert(message_id);
        }
    }

    /// Reports a click on a Newsfeed sponsored message and opens its URL.
    pub(super) fn click_newsfeed_sponsored(
        &mut self,
        message_id: i64,
        url: &str,
        is_media_click: bool,
        cx: &mut Context<Self>,
    ) {
        self.record_newsfeed_activity();
        if let Some(live) = self.live.as_mut() {
            let _ = live
                .driver
                .click_newsfeed_sponsored_message(message_id, is_media_click, false);
        }
        if !url.is_empty() {
            self.open_link(url, cx);
        }
        cx.notify();
    }

    /// Starts or advances `reportNewsfeedSponsoredMessage`.
    pub(super) fn report_newsfeed_sponsored(
        &mut self,
        message_id: i64,
        option_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.newsfeed.report_sheet = NewsfeedReportSheet::Open { message_id };
        if let Some(live) = self.live.as_mut() {
            let _ = live
                .driver
                .report_newsfeed_sponsored_message(message_id, option_id);
        } else if let Some(session) = self.demo_session.as_mut() {
            if option_id.is_empty() {
                session.newsfeed.reports.insert(
                    message_id,
                    Fetch::Ready(ReportSponsoredResult::OptionRequired {
                        title: tr(keys::Q_NEWSFEED_REPORT_AD_TITLE).into(),
                        options: vec![
                            quill::telegram::envelope::ReportOption {
                                id: "spam".into(),
                                text: "Spam".into(),
                            },
                            quill::telegram::envelope::ReportOption {
                                id: "misleading".into(),
                                text: "Misleading".into(),
                            },
                        ],
                    }),
                );
            } else {
                session
                    .newsfeed
                    .reports
                    .insert(message_id, Fetch::Ready(ReportSponsoredResult::Ok));
                self.newsfeed.report_sheet = NewsfeedReportSheet::Closed;
                self.set_note(StatusNote::info(tr(keys::Q_NEWSFEED_REPORT_SENT)));
            }
        }
        cx.notify();
    }

    /// Renders one Newsfeed sponsored message card adapted to the active
    /// `NewsfeedViewMode` (compact row in Collapsed, full card in Expanded),
    /// wrapped for smooth height transitions and scroll-anchor tracking.
    pub(super) fn render_newsfeed_sponsored_card(
        &self,
        message: &SponsoredMessage,
        sample: &TransitionSample,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = NewsfeedItemKey::Sponsored {
            message_id: message.message_id,
        };
        let card = match sample.target {
            NewsfeedViewMode::Collapsed => {
                self.render_collapsed_sponsored_row(message, sample.expansion, cx)
            }
            NewsfeedViewMode::Expanded => {
                self.render_expanded_sponsored_card(message, sample.expansion, cx)
            }
        };
        self.wrap_animated_newsfeed_card(key, sample.target, sample, card)
    }

    fn build_sponsored_menu_button(
        &self,
        message: &SponsoredMessage,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ad_id = message.message_id;
        let can_report = message.can_be_reported;
        let owner = cx.entity().downgrade();
        let about_msg = message.clone();
        Button::new(format!("newsfeed-ad-menu-{ad_id}"))
            .icon(IconName::Ellipsis)
            .xsmall()
            .ghost()
            .dropdown_menu(move |menu, _, _| {
                let about = owner.clone();
                let about_msg = about_msg.clone();
                let report = owner.clone();
                let mut menu = menu.item(
                    PopupMenuItem::new(tr(keys::Q_OPS_ABOUT_THIS_AD)).on_click(move |_, _, cx| {
                        let _ = about.update(cx, |this, cx| {
                            this.open_sponsored_about(&about_msg, cx);
                        });
                    }),
                );
                if can_report {
                    menu = menu.item(
                        PopupMenuItem::new(tr(keys::SPONSORED_MENU_REVENUED_REPORT)).on_click(
                            move |_, _, cx| {
                                let _ = report.update(cx, |this, cx| {
                                    this.report_newsfeed_sponsored(ad_id, "", cx);
                                });
                            },
                        ),
                    );
                }
                menu
            })
    }

    fn render_collapsed_sponsored_row(
        &self,
        message: &SponsoredMessage,
        expansion: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let ad_id = message.message_id;
        let url = message.sponsor.url.clone();
        let button_label = if message.button_text.is_empty() {
            tr(keys::Q_NEWSFEED_OPEN_CHANNEL).to_string()
        } else {
            message.button_text.clone()
        };
        let media_roots = self.media_display_roots();
        let avatar_path = message
            .sponsor
            .photo
            .as_ref()
            .and_then(|p| resolve_photo_path(p, self.session(), &media_roots, false).0);
        let media = extract_media_preview(&message.content, self.session(), &media_roots, false);
        let (body, _) = content_body_with_entities(&message.content);
        let snippet = clamp_collapsed_preview(&body, media.is_some());

        let header_line = div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .child(chat_avatar(&message.title, avatar_path.as_deref(), 20.))
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .font_semibold()
                    .truncate()
                    .text_color(theme.foreground)
                    .child(super::super::bidi_line::name_line(message.title.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(10.))
                    .font_medium()
                    .px_1p5()
                    .py(px(1.))
                    .rounded_sm()
                    .bg(accent_strong())
                    .text_color(text_on_fill())
                    .child(message.badge_label()),
            );

        let mut left_col = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(header_line);
        if !snippet.is_empty() {
            let click_url = url.clone();
            left_col = left_col.child(
                div()
                    .id(("newsfeed-ad-collapsed-open", ad_id as u64))
                    .w_full()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.click_newsfeed_sponsored(ad_id, &click_url, false, cx);
                    }))
                    .child(super::super::bidi_line::aligned_block(snippet).w_full()),
            );
        }

        let mut right_side = div().flex().items_center().gap_1p5().flex_none();
        let m = self.shape();
        let thumb_side = px((m.chat_row_photo + 12.).clamp(44., 56.));
        if let Some(ref preview) = media {
            let media_url = url.clone();
            right_side = right_side.child(
                render_collapsed_media_thumb(
                    ("newsfeed-ad-collapsed-thumb", ad_id as u64),
                    preview,
                    1,
                    thumb_side,
                    &theme,
                )
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.click_newsfeed_sponsored(ad_id, &media_url, true, cx);
                })),
            );
        }
        let cta_url = url.clone();
        right_side = right_side
            .child(
                Button::new(format!("newsfeed-ad-cta-{ad_id}"))
                    .label(button_label)
                    .xsmall()
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.click_newsfeed_sponsored(ad_id, &cta_url, false, cx);
                    })),
            )
            .child(self.build_sponsored_menu_button(message, cx));

        let row_selector = format!("newsfeed-ad-collapsed-{ad_id}");
        let pad_x = px(m.chat_row_side_padding.max(10.));
        let pad_y = px(lerp(
            (m.chat_row_side_padding * 0.75).max(8.),
            m.chat_row_side_padding.max(10.),
            expansion,
        ));
        let card_bg = if self.card_glass(cx).is_some() {
            theme.secondary.opacity(0.84)
        } else {
            theme.secondary
        };
        let mut container = div()
            .id(("newsfeed-ad-card", ad_id as u64))
            .debug_selector(move || row_selector.clone())
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .px(pad_x)
            .py(pad_y)
            .rounded_lg()
            .bg(card_bg)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(left_col)
                    .child(right_side),
            );

        if self.newsfeed.report_sheet == (NewsfeedReportSheet::Open { message_id: ad_id })
            && let Some(report_panel) = self.render_newsfeed_report_sheet(ad_id, cx)
        {
            container = container.child(report_panel);
        }
        container.into_any_element()
    }

    fn render_expanded_sponsored_card(
        &self,
        message: &SponsoredMessage,
        expansion: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let ad_id = message.message_id;
        let url = message.sponsor.url.clone();
        let button_label = if message.button_text.is_empty() {
            tr(keys::Q_NEWSFEED_OPEN_CHANNEL).to_string()
        } else {
            message.button_text.clone()
        };
        let (preview, preview_entities) = content_body_with_entities(&message.content);
        let media_roots = self.media_display_roots();
        let avatar_path = message
            .sponsor
            .photo
            .as_ref()
            .and_then(|p| resolve_photo_path(p, self.session(), &media_roots, false).0);
        let media = extract_media_preview(&message.content, self.session(), &media_roots, true);

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(chat_avatar(&message.title, avatar_path.as_deref(), 32.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .text_sm()
                                    .font_semibold()
                                    .truncate()
                                    .text_color(theme.foreground)
                                    .child(super::super::bidi_line::name_line(
                                        message.title.clone(),
                                    )),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(accent_strong())
                                    .text_color(text_on_fill())
                                    .child(message.badge_label()),
                            ),
                    ),
            )
            .child(self.build_sponsored_menu_button(message, cx));

        let card_selector = format!("newsfeed-ad-expanded-{ad_id}");
        let m = self.shape();
        let pad_x = px(m.chat_row_side_padding.max(10.));
        let pad_y = px(lerp(
            (m.chat_row_side_padding * 0.75).max(8.),
            m.chat_row_side_padding.max(10.),
            expansion,
        ));
        let card_bg = if self.card_glass(cx).is_some() {
            theme.secondary.opacity(0.84)
        } else {
            theme.secondary
        };
        let mut card = div()
            .id(("newsfeed-ad-card", ad_id as u64))
            .debug_selector(move || card_selector.clone())
            .test_support()
            .flex()
            .flex_col()
            .gap(px(m.chat_row_gap.max(8.)))
            .px(pad_x)
            .py(pad_y)
            .rounded_lg()
            .bg(card_bg)
            .border_1()
            .border_color(theme.border)
            .child(header);

        if !preview.is_empty() {
            let rich_el = super::super::message_text::rich_text_full_width(
                &preview,
                &preview_entities,
                (0, ad_id as u64),
                &self.message_ui.revealed,
                px(14.),
                &Default::default(),
                &Default::default(),
                cx,
            );
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(rich_el),
            );
        }

        if let Some(media_preview) = media
            && let Some(media_el) = render_expanded_media_preview(
                format!("newsfeed-ad-exp-{ad_id}"),
                std::slice::from_ref(&media_preview),
                1,
                &theme,
            )
        {
            let media_url = url.clone();
            card = card.child(media_el.cursor_pointer().on_click(cx.listener(
                move |this, _, _, cx| {
                    this.click_newsfeed_sponsored(ad_id, &media_url, true, cx);
                },
            )));
        }

        if !message.additional_info.is_empty() {
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        super::super::bidi_line::aligned_block(message.additional_info.clone())
                            .w_full(),
                    ),
            );
        }

        let click_url = url.clone();
        card = card.child(
            div().flex().justify_end().child(
                Button::new(format!("newsfeed-ad-cta-{ad_id}"))
                    .label(button_label)
                    .small()
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.click_newsfeed_sponsored(ad_id, &click_url, false, cx);
                    })),
            ),
        );

        // Inline report options when reporting this sponsored post.
        if self.newsfeed.report_sheet == (NewsfeedReportSheet::Open { message_id: ad_id })
            && let Some(report_panel) = self.render_newsfeed_report_sheet(ad_id, cx)
        {
            card = card.child(report_panel);
        }

        card.into_any_element()
    }

    fn render_newsfeed_report_sheet(
        &self,
        ad_id: i64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = cx.theme();
        let fetch = self.session()?.newsfeed.reports.get(&ad_id)?;
        let mut sheet = div()
            .id(("newsfeed-ad-report", ad_id as u64))
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .rounded_md()
            .bg(theme.background)
            .border_1()
            .border_color(theme.border);

        match fetch {
            Fetch::Ready(ReportSponsoredResult::OptionRequired { title, options }) => {
                sheet = sheet.child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(theme.foreground)
                        .child(title.clone()),
                );
                let mut row = div().flex().flex_wrap().gap_1p5();
                for opt in options {
                    let opt_id = opt.id.clone();
                    row = row.child(
                        Button::new(format!("newsfeed-report-opt-{ad_id}-{opt_id}"))
                            .label(opt.text.clone())
                            .xsmall()
                            .outline()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.report_newsfeed_sponsored(ad_id, &opt_id, cx);
                            })),
                    );
                }
                sheet = sheet.child(row);
            }
            Fetch::Ready(ReportSponsoredResult::Ok) => {
                sheet = sheet.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(keys::Q_NEWSFEED_REPORT_SENT)),
                );
            }
            Fetch::Failed { error, .. } => {
                sheet = sheet.child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error.clone()),
                );
            }
            _ => {
                sheet = sheet.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr(keys::Q_NEWSFEED_LOADING)),
                );
            }
        }

        sheet = sheet.child(
            div().flex().justify_end().child(
                Button::new(format!("newsfeed-report-cancel-{ad_id}"))
                    .label(tr(keys::CANCEL))
                    .xsmall()
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.newsfeed.report_sheet = NewsfeedReportSheet::Closed;
                        cx.notify();
                    })),
            ),
        );
        Some(sheet.into_any_element())
    }
}
