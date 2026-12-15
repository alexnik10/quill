//! Newsfeed Navigator sidebar: replaces the unrelated DM chat list whenever
//! Newsfeed is active, keeping the top chrome and folder strip/rail intact.
//! Provides Search posts, Feeds (`For You`, `Channels`, and user Folders),
//! compact Interests chips with Save, and Channels in News.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::chat_row::chat_avatar;
use super::super::chat_theme::accent_strong;
use super::super::newsfeed_state::NewsfeedTab;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::state::InterestSave;
use quill::state::fetch::Fetch;
use quill::telegram::envelope::ChatKind;
use std::path::PathBuf;

struct SidebarChannelRow {
    id: ChatId,
    title: String,
    avatar_path: Option<PathBuf>,
    news_only: bool,
}

impl QuillApp {
    /// Renders the Newsfeed Navigator inside the left sidebar below the top
    /// chrome and folder strip.
    pub(in crate::ui) fn newsfeed_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let active_tab = self.newsfeed.active_tab();

        let search_row = self.render_newsfeed_sidebar_search(cx);
        let feeds_section = self.render_newsfeed_sidebar_feeds(active_tab, &theme, cx);
        let folders_section = self.render_newsfeed_sidebar_folders(active_tab, &theme, cx);
        let interests_section = self.render_newsfeed_sidebar_interests(&theme, cx);
        let channels_section = self.render_newsfeed_sidebar_channels(&theme, cx);

        div()
            .id("newsfeed-navigator")
            .debug_selector(|| "newsfeed-navigator".into())
            .test_support()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_2p5()
            .child(search_row)
            .child(
                div()
                    .id("newsfeed-navigator-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.newsfeed.sidebar_scroll)
                    .flex()
                    .flex_col()
                    .gap_4()
                    .pb_3()
                    .child(feeds_section)
                    .children(folders_section)
                    .child(interests_section)
                    .child(channels_section),
            )
            .into_any_element()
    }

    fn render_newsfeed_sidebar_search(&self, cx: &mut Context<Self>) -> AnyElement {
        let search_value = self.newsfeed.search_input.read(cx).value().to_string();
        let search_has_text = !search_value.trim().is_empty();
        let submit_text = search_value.clone();

        div()
            .id("newsfeed-sidebar-search")
            .debug_selector(|| "newsfeed-sidebar-search".into())
            .test_support()
            .flex()
            .items_center()
            .gap_1p5()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.newsfeed.search_input).cleanable(true)),
            )
            .child(
                Button::new("newsfeed-sidebar-search-submit")
                    .icon(IconName::Search)
                    .small()
                    .ghost()
                    .disabled(!search_has_text)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.submit_newsfeed_search(&submit_text, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_newsfeed_sidebar_feeds(
        &self,
        active_tab: NewsfeedTab,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let for_you_active = active_tab == NewsfeedTab::ForYou;
        let channels_active = active_tab == (NewsfeedTab::Channels { folder_id: 0 });

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_heading(tr(keys::Q_NEWSFEED_SECTION_FEEDS), theme))
            .child(
                nav_item_row(
                    "newsfeed-nav-for-you",
                    IconName::Sparkles,
                    tr(keys::Q_NEWSFEED_TAB_FOR_YOU).to_string(),
                    for_you_active,
                    theme,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.switch_newsfeed_tab(NewsfeedTab::ForYou, cx);
                }))
                .test_support(),
            )
            .child(
                nav_item_row(
                    "newsfeed-nav-channels",
                    IconName::List,
                    tr(keys::FILTERS_TYPE_CHANNELS).to_string(),
                    channels_active,
                    theme,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.switch_newsfeed_tab(NewsfeedTab::Channels { folder_id: 0 }, cx);
                }))
                .test_support(),
            )
            .into_any_element()
    }

    fn render_newsfeed_sidebar_folders(
        &self,
        active_tab: NewsfeedTab,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let folders: Vec<(i32, String)> = self
            .session()
            .map(|s| {
                s.chat_list
                    .chat_folders
                    .iter()
                    .map(|f| (f.id, f.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if folders.is_empty() {
            return None;
        }
        let mut col = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_heading(tr(keys::SETTINGS_SECTION_FILTERS), theme));

        for (fid, name) in folders {
            let active = active_tab == (NewsfeedTab::Channels { folder_id: fid });
            let row_id = format!("newsfeed-nav-folder-{fid}");
            col = col.child(
                nav_item_row(row_id, IconName::Folder, name, active, theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_newsfeed_folder(fid, cx);
                    }))
                    .test_support(),
            );
        }
        Some(col.into_any_element())
    }

    fn render_newsfeed_sidebar_interests(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let interests = self.session().map(|s| &s.newsfeed.interests);
        let save_stage = self
            .session()
            .map(|s| &s.newsfeed.interest_save)
            .cloned()
            .unwrap_or_default();
        let saving = matches!(save_stage, InterestSave::Saving { .. });
        let has_draft = self.newsfeed.draft_interests.is_some();
        let selected = self.selected_newsfeed_interests();

        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_1()
            .child(section_heading(tr(keys::Q_NEWSFEED_INTERESTS), theme));
        if has_draft {
            header = header.child(
                div()
                    .id("newsfeed-sidebar-interests-save-wrap")
                    .debug_selector(|| "newsfeed-sidebar-interests-save".into())
                    .test_support()
                    .child(
                        Button::new("newsfeed-sidebar-interests-save")
                            .label(tr(keys::SETTINGS_SAVE))
                            .xsmall()
                            .primary()
                            .loading(saving)
                            .disabled(saving)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_newsfeed_interests(cx);
                            })),
                    ),
            );
        }

        let body: AnyElement = match interests {
            Some(Fetch::Ready(data))
            | Some(Fetch::Loading {
                stale: Some(data), ..
            }) => {
                let mut chips = div().flex().flex_wrap().gap_1();
                for cat in &data.categories {
                    let cat_id = cat.id;
                    let is_selected = selected.contains(&cat_id);
                    let label = if cat.emoji.is_empty() {
                        cat.title.clone()
                    } else {
                        format!("{} {}", cat.emoji, cat.title)
                    };
                    let mut btn = Button::new(format!("newsfeed-sidebar-interest-{cat_id}"))
                        .label(label)
                        .xsmall()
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
                .px_1p5()
                .text_xs()
                .text_color(theme.danger)
                .child(error.clone())
                .into_any_element(),
            _ => div()
                .px_1p5()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(tr(keys::Q_NEWSFEED_LOADING))
                .into_any_element(),
        };

        let mut col = div()
            .id("newsfeed-sidebar-interests")
            .debug_selector(|| "newsfeed-sidebar-interests".into())
            .test_support()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(header)
            .child(body);

        if let InterestSave::Failed(err) = save_stage {
            col = col.child(div().px_1p5().text_xs().text_color(theme.danger).child(err));
        }

        col.into_any_element()
    }

    fn render_newsfeed_sidebar_channels(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let media_roots = self.media_display_roots();
        let mut channels: Vec<SidebarChannelRow> = self
            .session()
            .map(|session| {
                session
                    .chats
                    .values()
                    .filter(|chat| {
                        matches!(
                            chat.kind,
                            ChatKind::Supergroup {
                                is_channel: true,
                                ..
                            }
                        )
                    })
                    .map(|chat| {
                        let avatar_path = chat
                            .photo_file_id
                            .and_then(|fid| session.media.files.get(&fid))
                            .and_then(|f| sandboxed_display_path(f.local.path(), &media_roots));
                        let news_only = session.chat_is_hidden_from_chat_lists(chat.id);
                        SidebarChannelRow {
                            id: chat.id,
                            title: chat.title.clone(),
                            avatar_path,
                            news_only,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        // Sort News-only channels first, then alphabetically by title.
        channels.sort_by(|a, b| {
            b.news_only
                .cmp(&a.news_only)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });

        let mut col = div()
            .id("newsfeed-sidebar-channels")
            .debug_selector(|| "newsfeed-sidebar-channels".into())
            .test_support()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_heading(
                tr(keys::Q_NEWSFEED_SECTION_CHANNELS),
                theme,
            ));

        if channels.is_empty() {
            col = col.child(
                div()
                    .px_1p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(keys::Q_NEWSFEED_NO_CHANNELS_FOLLOWED)),
            );
            return col.into_any_element();
        }

        for ch in channels.into_iter().take(24) {
            let chat_id = ch.id;
            let mut row = div()
                .id(("newsfeed-sidebar-channel", chat_id.0 as u64))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(theme.muted))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.newsfeed_open_chat(chat_id, 0, None, window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .child(chat_avatar(&ch.title, ch.avatar_path.as_deref(), 22.))
                        .child(
                            div()
                                .text_xs()
                                .font_medium()
                                .truncate()
                                .text_color(theme.foreground)
                                .child(ch.title),
                        ),
                );
            if ch.news_only {
                let accent = accent_strong();
                row = row.child(
                    div()
                        .flex_none()
                        .px_1p5()
                        .py(px(1.))
                        .rounded_sm()
                        .bg(accent.opacity(0.16))
                        .text_size(px(10.))
                        .font_medium()
                        .text_color(accent)
                        .child(tr(keys::Q_NEWSFEED_NEWS_ONLY)),
                );
            }
            col = col.child(row);
        }

        col.into_any_element()
    }
}

fn section_heading(title: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .px_2()
        .text_xs()
        .font_semibold()
        .text_color(theme.muted_foreground)
        .child(title.into())
}

fn nav_item_row(
    id: impl Into<String>,
    icon: IconName,
    label: String,
    active: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let id_str = id.into();
    let selector = id_str.clone();
    let accent: Hsla = accent_strong().into();
    let fg = if active { accent } else { theme.foreground };
    let mut row = div()
        .id(SharedString::from(id_str))
        .debug_selector(move || selector.clone())
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded_md()
        .cursor_pointer();
    row = if active {
        row.bg(accent.opacity(0.15))
    } else {
        row.hover(|s| s.bg(theme.muted))
    };
    row.child(Icon::new(icon).size(px(15.)).text_color(fg))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .truncate()
                .text_color(fg)
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .child(label),
        )
}
