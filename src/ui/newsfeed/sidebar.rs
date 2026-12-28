//! Newsfeed Navigator sidebar: replaces the unrelated DM chat list whenever
//! Newsfeed is active, keeping the top chrome and folder strip/rail intact.
//! Provides Search posts, Feeds (`For You`, `Channels`, and user Folders),
//! compact Interests chips with Save, and Channels in News.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::chat_row::chat_avatar;
use super::super::chat_theme::accent_strong;
use super::super::newsfeed_state::NewsfeedTab;
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::state::fetch::Fetch;
use quill::state::{ChatSummary, InterestSave, Session};
use quill::telegram::envelope::ChatKind;
use std::path::PathBuf;

pub(super) struct SidebarChannelRow {
    pub id: ChatId,
    pub title: String,
    pub avatar_path: Option<PathBuf>,
    pub news_only: bool,
}

/// Returns true only for channels the user actually follows (joined membership,
/// present in main/archive chat lists, or explicitly kept as News-only via
/// `is_hidden_from_chat_lists`). Excludes unfollowed For You recommendations,
/// search hits, link previews, and left/banned channels.
pub(super) fn is_followed_channel(session: &Session, chat: &ChatSummary) -> bool {
    let ChatKind::Supergroup {
        supergroup_id,
        is_channel: true,
    } = chat.kind
    else {
        return false;
    };
    if let Some(status) = session
        .supergroup_own_status(supergroup_id)
        .or_else(|| chat.member_status())
    {
        return status.is_joined();
    }
    session.chat_is_hidden_from_chat_lists(chat.id) || chat.main.is_some() || chat.archive.is_some()
}

/// Filters to followed / News-only channels and sorts News-only first, then
/// case-insensitively by title without repeated lowercase allocations.
pub(super) fn followed_newsfeed_channels(
    session: &Session,
    media_roots: &[PathBuf],
) -> Vec<SidebarChannelRow> {
    let mut channels: Vec<SidebarChannelRow> = session
        .chats
        .values()
        .filter(|chat| is_followed_channel(session, chat))
        .map(|chat| {
            let avatar_path = chat
                .photo_file_id
                .and_then(|fid| session.media.files.get(&fid))
                .and_then(|f| sandboxed_display_path(f.local.path(), media_roots));
            let news_only = session.chat_is_hidden_from_chat_lists(chat.id);
            SidebarChannelRow {
                id: chat.id,
                title: chat.title.clone(),
                avatar_path,
                news_only,
            }
        })
        .collect();
    channels.sort_by_cached_key(|ch| (!ch.news_only, ch.title.to_lowercase()));
    channels
}

impl QuillApp {
    /// Renders the Newsfeed Navigator inside the left sidebar below the top
    /// chrome and folder strip.
    pub(in crate::ui) fn newsfeed_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let m = self.shape();
        let active_tab = self.newsfeed.active_tab();

        let search_row = self.render_newsfeed_sidebar_search(cx);
        let feeds_section = self.render_newsfeed_sidebar_feeds(active_tab, &theme, cx);
        let folders_section = self.render_newsfeed_sidebar_folders(active_tab, &theme, cx);
        let interests_section = self.render_newsfeed_sidebar_interests(&theme, cx);
        let channels_section = self.render_newsfeed_sidebar_channels(&theme, cx);
        let section_gap = px((m.sidebar_gap * 1.6).max(10.));

        div()
            .id("newsfeed-navigator")
            .debug_selector(|| "newsfeed-navigator".into())
            .test_support()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap(px(m.sidebar_gap.max(6.)))
            .child(search_row)
            .child(
                div()
                    .id("newsfeed-navigator-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .scrollbar_for(&self.newsfeed.sidebar_scroll)
                    .flex()
                    .flex_col()
                    .gap(section_gap)
                    .pb(px(m.sidebar_bottom_padding.max(8.)))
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

        let m = self.shape();
        let row_px = px(m.chat_row_gap.clamp(6., 10.));
        let row_py = px(m.search_result_vertical_padding.clamp(4., 7.));
        let icon_size = px((m.controls.icon_button() * 0.5).clamp(13., 16.));

        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_heading(
                tr(keys::Q_NEWSFEED_SECTION_FEEDS),
                row_px,
                theme,
            ))
            .child(
                nav_item_row(
                    "newsfeed-nav-for-you",
                    IconName::Sparkles,
                    tr(keys::Q_NEWSFEED_TAB_FOR_YOU).to_string(),
                    for_you_active,
                    row_px,
                    row_py,
                    icon_size,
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
                    row_px,
                    row_py,
                    icon_size,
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
        let m = self.shape();
        let row_px = px(m.chat_row_gap.clamp(6., 10.));
        let row_py = px(m.search_result_vertical_padding.clamp(4., 7.));
        let icon_size = px((m.controls.icon_button() * 0.5).clamp(13., 16.));
        let mut col = div().flex().flex_col().gap_1().child(section_heading(
            tr(keys::SETTINGS_SECTION_FILTERS),
            row_px,
            theme,
        ));

        for (fid, name) in folders {
            let active = active_tab == (NewsfeedTab::Channels { folder_id: fid });
            let row_id = format!("newsfeed-nav-folder-{fid}");
            col = col.child(
                nav_item_row(
                    row_id,
                    IconName::Folder,
                    name,
                    active,
                    row_px,
                    row_py,
                    icon_size,
                    theme,
                )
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

        let row_px = px(self.shape().chat_row_gap.clamp(6., 10.));
        let mut header =
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(section_heading(
                    tr(keys::Q_NEWSFEED_INTERESTS),
                    row_px,
                    theme,
                ));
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
        let channels = self
            .session()
            .map(|session| followed_newsfeed_channels(session, &media_roots))
            .unwrap_or_default();

        let m = self.shape();
        let row_px = px(m.chat_row_gap.clamp(6., 10.));
        let row_py = px(m.search_result_vertical_padding.clamp(4., 7.));
        let avatar_size = (m.chat_row_photo * 0.55).clamp(18., 24.);

        let mut col = div()
            .id("newsfeed-sidebar-channels")
            .debug_selector(|| "newsfeed-sidebar-channels".into())
            .test_support()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_heading(
                tr(keys::Q_NEWSFEED_SECTION_CHANNELS),
                row_px,
                theme,
            ));

        if channels.is_empty() {
            col = col.child(
                div()
                    .px(row_px)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(tr(keys::Q_NEWSFEED_NO_CHANNELS_FOLLOWED)),
            );
            return col.into_any_element();
        }

        for ch in channels {
            let chat_id = ch.id;
            let row_id = format!("newsfeed-sidebar-channel-{}", chat_id.0);
            let mut row = div()
                .id(SharedString::from(row_id))
                .test_support()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(m.chat_row_gap.clamp(6., 10.)))
                .px(row_px)
                .py(row_py)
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
                        .gap(px(m.chat_row_gap.clamp(6., 10.)))
                        .flex_1()
                        .min_w_0()
                        .child(chat_avatar(
                            &ch.title,
                            ch.avatar_path.as_deref(),
                            avatar_size,
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .font_medium()
                                .truncate()
                                .text_color(theme.foreground)
                                .child(super::super::bidi_line::name_line(ch.title)),
                        ),
                );
            if ch.news_only {
                row = row.child(
                    div()
                        .flex_none()
                        .px_1p5()
                        .py(px(1.))
                        .rounded_sm()
                        .bg(theme.muted)
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(10.))
                        .font_semibold()
                        .text_color(theme.foreground)
                        .child(tr(keys::Q_NEWSFEED_NEWS_ONLY)),
                );
            }
            col = col.child(row);
        }

        col.into_any_element()
    }
}

fn section_heading(title: impl Into<SharedString>, inset_x: Pixels, theme: &Theme) -> Div {
    div()
        .px(inset_x)
        .text_xs()
        .font_semibold()
        .text_color(theme.muted_foreground)
        .child(title.into())
}

#[allow(clippy::too_many_arguments)]
fn nav_item_row(
    id: impl Into<String>,
    icon: IconName,
    label: String,
    active: bool,
    inset_x: Pixels,
    inset_y: Pixels,
    icon_size: Pixels,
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
        .gap(inset_x)
        .px(inset_x)
        .py(inset_y)
        .rounded_md()
        .cursor_pointer();
    row = if active {
        row.bg(accent.opacity(0.15))
    } else {
        row.hover(|s| s.bg(theme.muted))
    };
    row.child(Icon::new(icon).size(icon_size).text_color(fg))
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
                .child(super::super::bidi_line::name_line(label)),
        )
}
