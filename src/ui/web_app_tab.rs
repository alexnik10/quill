//! The Apps tab of the global search (tdesktop `dialogs_suggestions.cpp`:
//! "Apps you use", then "Grossing apps" from `getGrossingWebAppBots`).
//! A row opens the bot's main app in the mini app window.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_list_keys::SearchRow;
use super::search_ui::search_result_row;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::chat_row_a11y::format_search_app_label;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use std::collections::HashSet;

/// One row of the tab.
struct AppRow {
    bot_id: i64,
    title: String,
    subtitle: String,
}

impl QuillApp {
    fn app_row(&self, bot_id: i64) -> Option<AppRow> {
        let session = self.session()?;
        let user = session.users.get(&bot_id)?;
        let subtitle = session
            .bots
            .bot_info
            .get(&bot_id)
            .and_then(|info| info.as_ref())
            .map(|info| info.short_description.clone())
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| {
                if user.username.is_empty() {
                    tr(keys::Q_MEDIA_MINI_APP).to_string()
                } else {
                    format!("@{}", user.username)
                }
            });
        Some(AppRow {
            bot_id,
            title: user.display_name(),
            subtitle,
        })
    }

    fn rows_matching(&self, ids: &[i64], query: &str) -> Vec<AppRow> {
        let needle = query.trim().to_lowercase();
        ids.iter()
            .filter_map(|id| self.app_row(*id))
            .filter(|row| {
                needle.is_empty()
                    || row.title.to_lowercase().contains(&needle)
                    || row.subtitle.to_lowercase().contains(&needle)
            })
            .collect()
    }

    fn apps_tab_sources(&self) -> (Vec<i64>, quill::state::fetch::Fetch<Vec<i64>>) {
        self.session()
            .map(|session| {
                let used: Vec<i64> = session
                    .bots
                    .web_apps
                    .attachment_menu_bots
                    .iter()
                    .filter(|bot| bot.is_added)
                    .map(|bot| bot.bot_user_id)
                    .collect();
                (used, session.bots.web_apps.grossing.clone())
            })
            .unwrap_or((Vec::new(), Default::default()))
    }

    /// Retry of the failed Apps list.
    pub(super) fn retry_grossing_apps(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.fetch_grossing_web_app_bots();
        }
        cx.notify();
    }

    /// The tab's body.
    pub(super) fn apps_tab_block(
        &self,
        query: &str,
        seen: &mut HashSet<SearchRow>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (used, grossing) = self.apps_tab_sources();
        let used_rows: Vec<AppRow> = self
            .rows_matching(&used, query)
            .into_iter()
            .filter(|row| seen.insert(SearchRow::App(row.bot_id)))
            .collect();
        let grossing_rows: Vec<AppRow> = grossing
            .data()
            .map(|ids| self.rows_matching(ids, query))
            .unwrap_or_default()
            .into_iter()
            .filter(|row| seen.insert(SearchRow::App(row.bot_id)))
            .collect();
        let mut block = div()
            .id("search-apps")
            .flex()
            .flex_col()
            .gap(px(self.shape().sidebar_gap));
        let section = |id: &'static str,
                       heading_id: &'static str,
                       list_id: &'static str,
                       heading: &'static str,
                       rows: Vec<AppRow>,
                       prefix: &'static str,
                       cx: &mut Context<Self>| {
            let keys: Vec<SearchRow> = rows.iter().map(|row| SearchRow::App(row.bot_id)).collect();
            let first_key = keys.first().copied();
            let count = rows.len();
            let shape = self.shape();
            let gap = px(shape.search_result_gap);
            let mut list = div()
                .on_children_prepainted(self.chat_list.keys.tiles_bounds_recorder(keys))
                .id(list_id)
                .role(gpui_kit::Role::ListBox)
                .aria_label(heading)
                .aria_size_of_set(count)
                .flex()
                .flex_col()
                .gap(gap);
            for (index, row) in rows.into_iter().enumerate() {
                let bot_id = row.bot_id;
                let open = self.mini_app_open_for(bot_id);
                let photo = self.chat_photo_for_row(ChatId(bot_id));
                let subtitle = if open {
                    tr(keys::Q_MEDIA_OPEN_NOW).to_string()
                } else {
                    row.subtitle
                };
                let a11y_label = format_search_app_label(&row.title, &subtitle);
                let item = search_result_row(
                    (prefix, bot_id as u64),
                    row.title,
                    subtitle,
                    None,
                    query,
                    photo,
                    false,
                    self.list_row_corners(cx),
                    &shape,
                    cx,
                    move |this, _, cx| this.open_main_web_app(bot_id, "", cx),
                )
                .aria_label(a11y_label)
                // A bot's chat id is its user id.
                .a11y_tag(quill::agent::ui_driver::redact::chat_tag(bot_id));
                list = list.child(self.chat_search_nav_row(
                    item,
                    SearchRow::App(bot_id),
                    index + 1,
                    window,
                    cx,
                ));
            }
            div()
                .when_some(first_key, |section, first| {
                    section
                        .on_children_prepainted(self.chat_list.keys.heading_bounds_recorder(first))
                })
                .id(id)
                .flex()
                .flex_col()
                .gap(gap)
                .child(
                    div()
                        .id(heading_id)
                        .role(gpui_kit::Role::Heading)
                        .aria_label(heading)
                        .text_xs()
                        .font_semibold()
                        .child(heading),
                )
                .child(list)
        };
        if !used_rows.is_empty() {
            block = block.child(section(
                "search-apps-used-section",
                "search-apps-used-heading",
                "search-apps-used-list",
                tr(keys::Q_MEDIA_APPS_YOU_USE),
                used_rows,
                "search-app-used",
                cx,
            ));
        }
        if !grossing_rows.is_empty() {
            block = block.child(section(
                "search-apps-top-section",
                "search-apps-top-heading",
                "search-apps-top-list",
                tr(keys::Q_MEDIA_GROSSING_APPS),
                grossing_rows,
                "search-app-top",
                cx,
            ));
        } else {
            let note = if grossing.error().is_some() {
                tr(keys::Q_MEDIA_COULD_NOT_LOAD_APPS).to_string()
            } else if grossing.data().is_none() || grossing.is_loading() {
                tr(keys::Q_MEDIA_LOADING_APPS).to_string()
            } else if query.trim().is_empty() {
                tr(keys::Q_MEDIA_NO_APPS_TO_SHOW_RIGHT).to_string()
            } else {
                tr_with(keys::Q_MEDIA_NO_APPS_MATCH, &[("trim", (query.trim()))])
            };
            block = block.child(div().text_xs().text_color(muted).child(note));
            if grossing.error().is_some() && seen.insert(SearchRow::AppsRetry) {
                let retry = self.chat_search_nav_button(
                    crate::ui::search_ui::SearchNavButton::new(
                        "search-apps-retry",
                        tr(keys::Q_MEDIA_RETRY),
                        SearchRow::AppsRetry,
                    ),
                    |this, _, _, cx| this.retry_grossing_apps(cx),
                    window,
                    cx,
                );
                block = block.child(
                    div()
                        .on_children_prepainted(
                            self.chat_list
                                .keys
                                .tiles_bounds_recorder(vec![SearchRow::AppsRetry]),
                        )
                        .id("search-apps-retry-controls")
                        .flex()
                        .role(gpui_kit::Role::Group)
                        .a11y_tag(quill::agent::ui_driver::redact::CONTROLS)
                        .child(retry),
                );
            }
        }
        block
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::Q_MEDIA_MINI_APPS_OPEN_IN_THEIR)),
            )
            .into_any_element()
    }
}
