//! Sticker collection picker and set management.
#![deny(clippy::indexing_slicing)]
use super::app::QuillApp;
use super::pressable::PressableDiv;
use super::sticker_player::{HeadId, Part, panel_sticker_head};
use super::*;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::FileId;
use quill::lang::{keys, tr, tr_with, trn};
use quill::local_path::sandboxed_display_path;
use quill::state::StickerTab;
use quill::sticker_suggest::suggest_emoji_for;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "sticker_suggest_send_tests.rs"]
mod send_tests;

impl QuillApp {
    pub(super) fn sync_sticker_suggestions(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut()
            && live.driver.update_sticker_suggestions(text).is_err()
        {
            self.set_note(StatusNote::error(tr(
                keys::Q_MEDIA_COULD_NOT_LOAD_STICKER_SUGGESTIONS,
            )));
            cx.notify();
        }
        // The suggestions row is part of the composer.
        self.notify_composer(cx);
    }

    /// A keystroke's sticker and animated-emoji suggestions: the driver is
    /// asked only when the text ends in an emoji or something is still held
    /// to clear, and the composer is notified once.
    pub(super) fn sync_composer_suggestions(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.stickers_dismissed_for(text) {
            self.composer_ui.suggest.stickers_dismissed = None;
        }
        if let Some(live) = self.live.as_mut()
            && !live.driver.composer_suggestions_idle(text)
        {
            if live.driver.update_sticker_suggestions(text).is_err() {
                self.set_note(StatusNote::error(tr(
                    keys::Q_MEDIA_COULD_NOT_LOAD_STICKER_SUGGESTIONS,
                )));
                cx.notify();
            }
            if let Some(live) = self.live.as_mut()
                && live.driver.update_animated_emoji_suggestion(text).is_err()
            {
                self.set_note(StatusNote::error(tr(
                    keys::Q_MEDIA_COULD_NOT_LOAD_ANIMATED_EMOJI,
                )));
                cx.notify();
            }
        }
        self.notify_composer(cx);
    }

    /// Whether suggestions held for `emoji` belong to the composer's text
    /// now. Suggestions follow the field (tdesktop `updateStickersByEmoji`
    /// runs on every field change, a clear included), and a clear such as
    /// the one after Send sets the field without a change event.
    fn composer_suggests(&self, emoji: Option<&str>, cx: &Context<Self>) -> bool {
        let text = self.composer.read(cx).value();
        // In an edit only a field that is one emoji suggests, as tdesktop's
        // does: a pick would send a message out of the middle of the edit.
        let lone = !self.chat_ui.is_editing() || emoji == Some(text.trim());
        emoji.is_some()
            && lone
            && suggest_emoji_for(&text) == emoji
            && !self.stickers_dismissed_for(&text)
    }

    /// Whether the user closed the sticker suggestions of `text` in the
    /// open chat.
    fn stickers_dismissed_for(&self, text: &str) -> bool {
        self.composer_ui
            .suggest
            .stickers_dismissed
            .as_ref()
            .is_some_and(|(chat, closed)| *chat == self.open_chat_id() && closed == text)
    }

    /// Close the suggestion rows for the text in the field.
    fn close_sticker_suggestions(&mut self, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().to_string();
        self.composer_ui.suggest.stickers_dismissed = Some((self.open_chat_id(), text));
        self.notify_composer(cx);
    }

    /// Esc in the composer while a suggestion row shows. True when consumed.
    pub(super) fn dismiss_sticker_suggestions(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.suggestion_rows_shown(cx)
            || !self.composer.read(cx).focus_handle(cx).is_focused(window)
        {
            return false;
        }
        self.close_sticker_suggestions(cx);
        true
    }

    pub(super) fn animated_emoji_suggestion(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let emoji = &session.stickers.emoji;
        if !self.composer_suggests(emoji.animated.emoji_for(), cx) {
            return None;
        }
        let sticker = emoji.animated.sticker()?;
        let row = div()
            .id("animated-emoji-suggestion")
            .flex()
            .gap_2()
            .child(self.sticker_cell(
                sticker,
                "animated-emoji",
                panel_sticker_head(sticker.file_id),
                cx,
            ));
        Some(row.into_any_element())
    }

    pub(super) fn set_sticker_suggest_mode(
        &mut self,
        mode: quill::sticker_suggest::StickerSuggestMode,
        cx: &mut Context<Self>,
    ) {
        self.set_media_pref(|prefs| prefs.sticker_suggest_mode = mode, cx);
        if let Some(live) = self.live.as_mut() {
            live.driver.session.cancel_sticker_suggestions();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.clear_sticker_suggestions();
        }
        let text = self.composer.read(cx).value().to_string();
        self.sync_sticker_suggestions(&text, cx);
    }

    /// Whether the sticker or animated-emoji suggestion row shows.
    fn suggestion_rows_shown(&self, cx: &Context<Self>) -> bool {
        self.sticker_suggestions_shown(cx)
            || self.session().is_some_and(|session| {
                let emoji = &session.stickers.emoji;
                emoji.animated.sticker().is_some()
                    && self.composer_suggests(emoji.animated.emoji_for(), cx)
            })
    }

    /// Whether the sticker suggestions row shows above the composer.
    fn sticker_suggestions_shown(&self, cx: &Context<Self>) -> bool {
        self.session().is_some_and(|session| {
            let stickers = &session.stickers.stickers;
            !stickers.suggestions.is_empty()
                && self.composer_suggests(stickers.suggest_for.emoji(), cx)
        })
    }

    /// Drop the emoji the sticker suggestions were for: tdesktop
    /// `sendExistingDocument` clears the field when `stickersShown()`. Its
    /// field suggests only for a lone emoji; ours also suggests for a
    /// trailing one, so only that emoji goes.
    fn clear_suggested_emoji(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().to_string();
        let Some(emoji) = suggest_emoji_for(&text) else {
            return;
        };
        let start = if text.trim() == emoji {
            0
        } else {
            text.rfind(emoji).unwrap_or(text.len())
        };
        self.replace_composer_text(start..text.len(), "", window, cx);
    }

    pub(super) fn sticker_suggestions_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.sticker_suggestions_shown(cx) {
            return None;
        }
        let session = self.session()?;
        let row = div()
            .id("sticker-suggestions")
            .flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .overflow_x_scroll()
            .children(session.stickers.stickers.suggestions.iter().map(|sticker| {
                self.sticker_cell(sticker, "suggest", panel_sticker_head(sticker.file_id), cx)
            }));
        let close = Button::new("sticker-suggestions-close")
            .icon(IconName::Close)
            .xsmall()
            .ghost()
            .accessibility_label(tr(keys::Q_CHAT_STICKER_SUGGESTIONS_CLOSE))
            .tooltip(tr(keys::Q_CHAT_STICKER_SUGGESTIONS_CLOSE))
            .on_click(cx.listener(|this, _, _, cx| this.close_sticker_suggestions(cx)));
        Some(
            div()
                .flex()
                .items_start()
                .gap_1()
                .child(row)
                .child(close)
                .into_any_element(),
        )
    }

    /// A sticker's cell, animated on `head` (a panel's, a suggestion's, or
    /// one of the open chat's).
    pub(super) fn sticker_cell(
        &self,
        sticker: &quill::telegram::envelope::StickerItem,
        prefix: &str,
        head: HeadId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let roots = self.media_display_roots();
        let metrics = self.shape();
        let file_id = sticker.file_id;
        let emoji = sticker.emoji.clone();
        let display_id = sticker.display_file_id();
        let path = [display_id, sticker.thumb_file_id]
            .into_iter()
            .flatten()
            .filter_map(|id| self.session()?.media.files.get(&id.0)?.usable_path())
            .find_map(|path| sandboxed_display_path(path, &roots));
        let label = if emoji.is_empty() {
            tr(keys::Q_MEDIA_STICKER).to_string()
        } else {
            emoji.clone()
        };
        let cell_id = format!("sticker-{prefix}-{}-{}", sticker.set_id, sticker.id);
        let animated = self.sticker_image(file_id, sticker.format, head, 72., cx);
        let source = animated
            .map(ImageSource::Render)
            .or_else(|| path.map(ImageSource::from));
        let cell = if let Some(source) = source {
            img(source)
                .id(SharedString::from(cell_id.clone()))
                .w(px(72.))
                .h(px(72.))
                .aspect_ratio(px(72.) / px(72.))
                .map(|this| crate::ui::chrome::dropdown::sticker_tile(this, &metrics))
                .object_fit(ObjectFit::Contain)
                .with_fallback({
                    let (label, metrics) = (label.clone(), metrics.clone());
                    move || {
                        div()
                            .w(px(72.))
                            .h(px(72.))
                            .map(|this| crate::ui::chrome::dropdown::sticker_tile(this, &metrics))
                            .bg(fill_muted())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(label.clone())
                            .into_any_element()
                    }
                })
                .into_any_element()
        } else {
            div()
                .id(SharedString::from(cell_id))
                .w(px(72.))
                .h(px(72.))
                .map(|this| crate::ui::chrome::dropdown::sticker_tile(this, &metrics))
                .bg(bg_subtle())
                .border_1()
                .border_color(text_muted())
                .flex()
                .items_center()
                .justify_center()
                .child(label)
                .into_any_element()
        };
        let premium_mark = self
            .session()
            .filter(|s| sticker.requires_premium() && s.premium_badges_shown())
            .map(|s| crate::ui::premium_mark::premium_mark(s.my_is_premium()));
        let cell = div()
            .id(SharedString::from(format!(
                "sticker-button-{prefix}-{}-{}",
                sticker.set_id, sticker.id
            )))
            .relative()
            .w(px(72.))
            .h(px(72.))
            .map(|this| crate::ui::chrome::dropdown::sticker_tile(this, &metrics))
            .pressable(cx.theme())
            .role(gpui_kit::Role::Button)
            .aria_label(tr_with(
                keys::Q_MEDIA_SEND_STICKER,
                &[("emoji", &emoji.to_string())],
            ))
            .tab_index(0)
            .cursor_pointer()
            .on_click({
                let sticker = sticker.clone();
                cx.listener(move |this, _, window, cx| this.send_sticker_cell(&sticker, window, cx))
            })
            .child(cell)
            .children(premium_mark);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(cell)
            .into_any_element()
    }

    /// A sticker cell's click. A sticker sent while suggestions show (a
    /// suggested sticker or the animated emoji) takes the emoji's place.
    pub(super) fn send_sticker_cell(
        &mut self,
        sticker: &quill::telegram::envelope::StickerItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let thumb = sticker
            .thumb_file_id
            .filter(|id| id.0 != 0)
            .map(|id| (id, sticker.thumb_width, sticker.thumb_height));
        let suggested = self.suggestion_rows_shown(cx);
        let sent = self.send_sticker_pick(
            sticker.file_id,
            sticker.emoji.clone(),
            sticker.width,
            sticker.height,
            thumb,
            cx,
        );
        if sent && suggested {
            self.clear_suggested_emoji(window, cx);
        }
    }

    /// Telegram Desktop's start page of an empty private chat: "No
    /// messages here yet..." with a random hello sticker
    /// (`getGreetingStickers`) that sends itself when clicked
    /// (`history_view_about_view.cpp`, `GenerateChatIntro`). `None` for
    /// groups, bots, Saved Messages and while no greeting is known.
    pub(super) fn greeting_intro(
        &mut self,
        chat: Option<&quill::state::ChatSummary>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let chat = chat?;
        let quill::telegram::envelope::ChatKind::Private { user_id } = chat.kind else {
            return None;
        };
        let session = self.session()?;
        if session.my_user_id == Some(user_id.0) || session.is_bot_user(user_id.0) {
            return None;
        }
        if let Some(intro) = self.business_start_page_intro(user_id.0, cx) {
            return Some(intro);
        }
        let session = self.session()?;
        if session.stickers.stickers.greeting.is_idle() {
            self.defer_screen(cx, move |this, cx| {
                if let Some(live) = this.live.as_mut() {
                    let _ = live.driver.fetch_greeting_stickers();
                    cx.notify();
                }
            });
        }
        let sticker = greeting_pick(session.stickers.stickers.greeting.data()?, chat.id.0)?.clone();
        if let Some(file) = sticker.display_file_id()
            && let Some(live) = self.live.as_mut()
        {
            let _ = live.driver.ensure_media_files(&[file]);
        }
        let head = greeting_head(chat.id, sticker.file_id);
        let cell = self.sticker_cell(&sticker, "greeting", head, cx);
        Some(
            div()
                .id("greeting-intro")
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .rounded_lg()
                        .bg(bg_subtle())
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(tr(keys::CHAT_INTRO_DEFAULT_TITLE)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(text_muted())
                                .child(tr(keys::CHAT_INTRO_DEFAULT_MESSAGE)),
                        )
                        .child(cell),
                )
                .into_any_element(),
        )
    }

    fn select_sticker_tab(&mut self, tab: StickerTab, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.select_sticker_tab(tab) {
                    Ok(_) => StatusNote::silent(tr(keys::Q_LEFTOVERS_STICKERS)),
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_LOAD_STICKER_TAB)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            session.stickers.stickers.tab = tab;
        }
        cx.notify();
    }

    fn more_trending_stickers(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.fetch_trending_stickers(true) {
                    Ok(_) => StatusNote::silent(tr(keys::Q_MEDIA_LOADING_MORE_TRENDING_STICKERS)),
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_LOAD_MORE_TRENDING)),
                },
            );
        }
        cx.notify();
    }

    fn favorite_sticker(&mut self, id: FileId, favorite: bool, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            let sent = live.driver.set_favorite_sticker(id, favorite);
            self.set_note(match sent {
                Ok(_) => StatusNote::silent(tr(keys::Q_MEDIA_UPDATING_FAVORITE_STICKERS)),
                Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_UPDATE_FAVORITE_STICKER)),
            });
            if favorite && sent.is_ok() {
                self.note_faved_replaced(id, cx);
            }
        }
        cx.notify();
    }

    fn clear_recent_stickers(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.clear_recent_stickers() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_MEDIA_CLEARING_RECENT_STICKERS)),
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_CLEAR_RECENT_STICKERS)),
                },
            );
        }
        cx.notify();
    }

    fn search_sticker_picker(&mut self, cx: &mut Context<Self>) {
        let query = self
            .pickers
            .sticker_search_input
            .read(cx)
            .value()
            .to_string();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.search_sticker_picker(&query) {
                    Ok(_) => StatusNote::silent(tr(keys::Q_MEDIA_SEARCHING_STICKERS)),
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_SEARCH_STICKERS)),
                },
            );
        }
        cx.notify();
    }

    fn more_sticker_search_results(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.more_sticker_search_results() {
                    Ok(_) => StatusNote::silent(tr(keys::Q_MEDIA_LOADING_MORE_STICKERS)),
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_LOAD_MORE_STICKERS)),
                },
            );
        }
        cx.notify();
    }

    pub(super) fn install_sticker_set(&mut self, set_id: i64, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.manage_sticker_set(set_id, true, false) {
                    Ok(Some(_)) => StatusNote::silent(tr(keys::Q_MEDIA_INSTALLING_STICKER_SET)),
                    Ok(None) => StatusNote::silent(tr(keys::Q_MEDIA_STICKER_SET_UPDATE_ALREADY_IN)),
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_INSTALL_STICKER_SET)),
                },
            );
        }
        cx.notify();
    }

    fn sticker_set_action(
        &self,
        set: &quill::telegram::envelope::StickerSetInfo,
        prefix: &str,
        cx: &mut Context<Self>,
    ) -> Button {
        let set_id = set.id;
        let pending = self
            .session()
            .is_some_and(|session| session.sticker_set_change_pending(set_id));
        let button = Button::new(format!("sticker-{prefix}-action-{set_id}"))
            .disabled(pending)
            .ghost();
        button
            .label(if pending {
                tr(keys::Q_MEDIA_INSTALLING)
            } else {
                tr(keys::Q_MEDIA_INSTALL)
            })
            .on_click(cx.listener(move |this, _, _, cx| this.install_sticker_set(set_id, cx)))
    }

    pub(super) fn sticker_picker_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self
            .session()
            .map(|session| session.stickers.stickers.clone())
            .unwrap_or_default();
        let mut sets = div()
            .id("sticker-set-row")
            .flex()
            .flex_wrap()
            .gap_1()
            .max_h(px(96.))
            .overflow_y_scroll()
            .with_scrollbar();
        let mut tabs = div().flex().flex_wrap().items_center().gap_1();
        for (tab, label) in [
            (StickerTab::Installed, tr(keys::Q_MEDIA_INSTALLED)),
            (StickerTab::Recent, tr(keys::Q_MEDIA_RECENT)),
            (StickerTab::Favorites, tr(keys::Q_MEDIA_FAVORITES)),
            (StickerTab::Trending, tr(keys::STICKERS_FEATURED_TAB)),
            (StickerTab::Search, tr(keys::Q_MEDIA_SEARCH)),
        ] {
            tabs = tabs.child(
                Button::new(format!("sticker-tab-{tab:?}"))
                    .label(label)
                    .ghost()
                    .small()
                    .selected(panel.tab == tab)
                    .on_click(cx.listener(move |this, _, _, cx| this.select_sticker_tab(tab, cx))),
            );
        }
        let on_recent = panel.tab == StickerTab::Recent && !panel.recent.is_empty();
        let clear_recent = Button::new("clear-recent-stickers")
            .label(tr(keys::Q_MEDIA_CLEAR_RECENT_STICKERS))
            .ghost()
            .small()
            .on_click(cx.listener(|this, _, _, cx| this.clear_recent_stickers(cx)));
        let query = panel.search.query.typed().to_lowercase();
        let mut seen = std::collections::HashSet::new();
        let visible_sets: Vec<_> = match panel.tab {
            StickerTab::Installed => panel.sets.iter().collect(),
            StickerTab::Trending => panel.trending.sets.iter().collect(),
            StickerTab::Search => panel
                .search
                .sets
                .iter()
                .chain(panel.sets.iter().filter(|set| {
                    !query.is_empty()
                        && (set.title.to_lowercase().contains(&query)
                            || set.name.to_lowercase().contains(&query))
                }))
                .filter(|set| seen.insert(set.id))
                .collect(),
            _ => vec![],
        };
        for set in &visible_sets {
            let set_id = set.id;
            let selected = panel.selection.set_id() == Some(set_id);
            let title = if set.title.is_empty() {
                set.name.clone()
            } else {
                set.title.clone()
            };
            sets = sets.child(
                Button::new(format!("sticker-set-{set_id}"))
                    .label(title)
                    .ghost()
                    .small()
                    .selected(selected)
                    .tooltip(trn(keys::STICKERS_COUNT, set.size))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.select_sticker_set(set_id, cx)),
                    ),
            );
        }
        if panel.tab == StickerTab::Trending && panel.trending.has_more() {
            sets = sets.child(
                Button::new("sticker-trending-more")
                    .label(tr(keys::Q_MEDIA_MORE_TRENDING_SETS))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.more_trending_stickers(cx))),
            );
        }
        let mut grid = div().id("sticker-grid").flex().flex_wrap().gap_2();
        for sticker in panel.visible_stickers() {
            let file_id = sticker.file_id;
            let cell = self.sticker_cell(sticker, "pick", panel_sticker_head(file_id), cx);
            let favorite = panel.favorites.iter().any(|item| item.file_id == file_id);
            let in_recent = panel.tab == StickerTab::Recent
                && panel.recent.iter().any(|item| item.file_id == file_id);
            let owner = cx.entity().downgrade();
            grid = grid.child(
                div()
                    .id(format!("sticker-cell-{}-{}", sticker.set_id, sticker.id))
                    .child(cell)
                    .context_menu(move |menu, _, _| {
                        let favorite_owner = owner.clone();
                        let recent_owner = owner.clone();
                        let menu = menu.item(
                            PopupMenuItem::new(if favorite {
                                tr(keys::FAVED_STICKERS_REMOVE)
                            } else {
                                tr(keys::FAVED_STICKERS_ADD)
                            })
                            .on_click(move |_, _, cx| {
                                let _ = favorite_owner.update(cx, |this, cx| {
                                    this.favorite_sticker(file_id, !favorite, cx)
                                });
                            }),
                        );
                        if in_recent {
                            menu.item(PopupMenuItem::new(tr(keys::EMOJI_REMOVE_RECENT)).on_click(
                                move |_, _, cx| {
                                    let _ = recent_owner.update(cx, |this, cx| {
                                        if let Some(live) = this.live.as_mut() {
                                            let _ = live.driver.remove_recent_sticker(file_id);
                                        }
                                        cx.notify();
                                    });
                                },
                            ))
                        } else {
                            menu
                        }
                    })
                    .occlude(true),
            );
        }
        if panel.tab == StickerTab::Search
            && panel.search.has_more
            && panel.selection.set_id().is_none()
        {
            grid = grid.child(
                Button::new("sticker-search-more")
                    .label(tr(keys::Q_MEDIA_MORE_STICKERS))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.more_sticker_search_results(cx))),
            );
        }
        let mut preview = div().flex().items_center().justify_between().gap_2();
        if let Some(set) = visible_sets
            .iter()
            .find(|set| Some(set.id) == panel.selection.set_id())
        {
            preview = preview
                .child(div().font_semibold().child(tr_with(
                    keys::Q_MEDIA_STICKERS,
                    &[
                        ("title", &set.title.to_string()),
                        ("size", &set.size.to_string()),
                    ],
                )))
                .when(!set.is_installed, |row| {
                    row.child(self.sticker_set_action(set, "preview", cx))
                });
            if panel.tab == StickerTab::Search {
                preview = preview.child(
                    Button::new("sticker-search-back")
                        .label(tr(keys::Q_MEDIA_BACK_TO_RESULTS))
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.select_sticker_tab(StickerTab::Search, cx)
                        })),
                );
            }
        }
        let loading_tab = panel.lists.tab_loading(panel.tab);
        // Only states worth reading: loading, failure, and empty views.
        let status: Option<String> = if loading_tab || panel.selection.stage.is_loading() {
            Some(tr(keys::Q_MEDIA_LOADING_STICKERS).into())
        } else if panel.lists.tab_error(panel.tab).is_some() || panel.selection.stage.is_failed() {
            Some(tr(keys::Q_MEDIA_COULDNT_UPDATE_STICKERS_TRY_AGAIN).into())
        } else {
            match panel.tab {
                StickerTab::Installed if panel.sets.is_empty() => {
                    Some(tr(keys::Q_MEDIA_NO_STICKER_SETS_YET).into())
                }
                StickerTab::Archived if panel.archived.sets.is_empty() => {
                    Some(tr(keys::Q_MEDIA_NO_ARCHIVED_STICKER_SETS).into())
                }
                StickerTab::Recent if panel.recent.is_empty() => {
                    Some(tr(keys::Q_MEDIA_STICKERS_YOU_SEND_APPEAR_HERE).into())
                }
                StickerTab::Favorites if panel.favorites.is_empty() => {
                    Some(tr(keys::Q_MEDIA_RIGHT_CLICK_A_STICKER_TO).into())
                }
                StickerTab::Trending if panel.trending.sets.is_empty() => {
                    Some(tr(keys::Q_MEDIA_NO_TRENDING_STICKER_SETS).into())
                }
                StickerTab::Search if panel.search.query.typed().is_empty() => {
                    Some(tr(keys::Q_MEDIA_SEARCH_BY_EMOJI_TITLE_OR).into())
                }
                StickerTab::Search
                    if panel.search.stickers.is_empty() && visible_sets.is_empty() =>
                {
                    Some(tr(keys::Q_MEDIA_NO_STICKERS_FOUND).into())
                }
                _ => None,
            }
        };
        div()
            .id("sticker-picker")
            .max_h(px(420.))
            .overflow_y_scroll()
            .with_scrollbar()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(tabs)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .children(on_recent.then_some(clear_recent))
                            .child(
                                Button::new("close-sticker-picker")
                                    .icon(gpui_kit::assets::IconName::X)
                                    .ghost()
                                    .small()
                                    .tooltip(tr(keys::Q_MEDIA_CLOSE_STICKERS))
                                    .accessibility_label(tr(keys::Q_MEDIA_CLOSE_STICKERS))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_sticker_panel(cx);
                                    })),
                            ),
                    ),
            )
            .when_some(status, |body, status| {
                body.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(status),
                )
            })
            .when(panel.tab == StickerTab::Search, |body| {
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div().flex_1().min_w_0().child(
                                Textarea::new(&self.pickers.sticker_search_input)
                                    .aria_label(tr(keys::Q_MEDIA_SEARCH_STICKERS))
                                    .h(px(36.)),
                            ),
                        )
                        .child(
                            Button::new("sticker-search-submit")
                                .label(tr(keys::Q_MEDIA_SEARCH))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.search_sticker_picker(cx)),
                                ),
                        ),
                )
            })
            .child(sets)
            .child(preview)
            .child(
                div()
                    .id("sticker-scroll")
                    .max_h(px(240.))
                    .overflow_y_scroll()
                    .with_scrollbar()
                    .child(grid),
            )
    }
}

/// The head of an empty chat's greeting sticker: the chat's own, so it
/// plays again when the chat opens again (tdesktop builds its empty-history
/// greeting for each visit).
pub(super) fn greeting_head(chat: quill::ids::ChatId, file: quill::ids::FileId) -> HeadId {
    HeadId::of(Part::Chat, ("greeting", chat.0, file.0))
}

/// The greeting a chat shows: stable per chat (tdesktop picks at random
/// once per intro; keeping it by chat id avoids flicker on re-render).
fn greeting_pick(
    list: &[quill::telegram::envelope::StickerItem],
    chat_id: i64,
) -> Option<&quill::telegram::envelope::StickerItem> {
    if list.is_empty() {
        return None;
    }
    list.get(chat_id.unsigned_abs() as usize % list.len())
}

#[cfg(test)]
mod greeting_tests {
    use super::greeting_pick;

    #[test]
    fn no_greeting_without_stickers() {
        assert!(greeting_pick(&[], 5).is_none());
    }
}
