//! The reaction selector's rows: the emoji panel in reaction mode.

use super::*;
use crate::ui::reaction_picture::CellView;

/// `st::reactStripImage`, the side of a reaction's picture in the selector.
const REACTION_PICTURE: f32 = 26.;

impl QuillApp {
    pub(super) fn render_panel_header_row(
        &self,
        label: SharedString,
        set_id: Option<i64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // tdesktop's "edit" badge next to a set the user created.
        let owned =
            set_id.is_some_and(|id| self.session().is_some_and(|s| s.is_owned_sticker_set(id)));
        let locked = set_id.filter(|_| self.reaction_pack_locked(set_id));
        let tail = self.reaction_header_tail(set_id, &label, cx);
        div()
            .w_full()
            .px_3()
            .pt_3()
            .pb_1()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .when(locked.is_some(), |row| {
                row.child(Icon::new(gpui_kit::assets::IconName::Lock).xsmall())
            })
            .child(div().truncate().child(label))
            .when(owned, |row| {
                row.child(
                    gpui_kit::component::tag::Tag::secondary()
                        .xsmall()
                        .child(tr(keys::CONTEXT_EDIT_MSG)),
                )
            })
            .children(tail)
            .into_any_element()
    }

    /// Telegram Desktop's full reaction selector: every reaction the
    /// message allows, then (when the chat allows custom emoji) the
    /// installed custom emoji packs. The search filters both.
    pub(super) fn build_reaction_rows(&self, query: &str) -> (Vec<PanelRow>, Vec<PanelSection>) {
        use quill::state::ReactionChoice;
        let mut rows = Vec::new();
        let mut sections = Vec::new();
        let (Some(session), Some(target)) = (self.session(), self.pickers.media_panel.reaction())
        else {
            return (rows, sections);
        };
        let Some(options) = session
            .stickers
            .message_reaction_options
            .ready_for(target.chat_id, target.message_id)
        else {
            return (rows, sections);
        };
        let matches = matching_emoji(session, query);
        let wanted = |emoji: &str| {
            matches
                .as_ref()
                .is_none_or(|set| set.contains(&emoji.replace('\u{fe0f}', "")))
        };
        let to_cell = |choice: &ReactionChoice| match choice {
            ReactionChoice::Emoji(emoji) => {
                wanted(emoji).then(|| PanelCell::Reaction(emoji.clone().into()))
            }
            ReactionChoice::CustomEmoji(id) => {
                let (ix, sticker) = session
                    .stickers
                    .emoji
                    .custom_emoji_stickers
                    .iter()
                    .enumerate()
                    .find(|(_, item)| item.custom_emoji_id == Some(*id))?;
                wanted(&sticker.emoji).then_some(PanelCell::Custom {
                    source: StickerSource::CustomEmoji,
                    ix,
                })
            }
        };
        if query.is_empty() && !options.recent.is_empty() {
            let recent_cells: Vec<PanelCell> = options.recent.iter().filter_map(to_cell).collect();
            if !recent_cells.is_empty() {
                sections.push(PanelSection {
                    label: tr(keys::Q_MISC_RECENTLY_USED).into(),
                    icon: SectionIcon::Glyph(gpui_kit::assets::IconName::Clock),
                    first_row: rows.len(),
                });
                rows.push(PanelRow::Header {
                    label: tr(keys::Q_MISC_RECENTLY_USED).into(),
                    set_id: None,
                });
                push_grid(&mut rows, recent_cells, self.emoji_cells(), false);
            }
            let mut rest = Vec::new();
            for choice in options.top.iter().chain(&options.popular) {
                if !options.recent.contains(choice) && !rest.contains(choice) {
                    rest.push(choice.clone());
                }
            }
            let rest_cells: Vec<PanelCell> = rest.iter().filter_map(to_cell).collect();
            if !rest_cells.is_empty() {
                sections.push(PanelSection {
                    label: tr(keys::Q_MISC_REACTIONS).into(),
                    icon: SectionIcon::Glyph(gpui_kit::assets::IconName::Heart),
                    first_row: rows.len(),
                });
                rows.push(PanelRow::Header {
                    label: tr(keys::Q_MISC_REACTIONS).into(),
                    set_id: None,
                });
                push_grid(&mut rows, rest_cells, self.emoji_cells(), false);
            }
        } else {
            let cells: Vec<PanelCell> = options.all().iter().filter_map(to_cell).collect();
            if !cells.is_empty() {
                sections.push(PanelSection {
                    label: tr(keys::Q_MISC_REACTIONS).into(),
                    icon: SectionIcon::Glyph(gpui_kit::assets::IconName::Heart),
                    first_row: rows.len(),
                });
                push_grid(&mut rows, cells, self.emoji_cells(), false);
            }
        }
        if options.allow_custom_emoji {
            push_custom_packs(
                self.emoji_cells(),
                &mut rows,
                &mut sections,
                session,
                matches.as_ref(),
            );
        }
        (rows, sections)
    }

    /// The quick reaction's selector: the standard reactions, then the
    /// installed custom emoji packs. The search filters both.
    pub(super) fn build_quick_reaction_rows(
        &self,
        query: &str,
    ) -> (Vec<PanelRow>, Vec<PanelSection>) {
        let mut rows = Vec::new();
        let mut sections = Vec::new();
        let Some(session) = self.session() else {
            return (rows, sections);
        };
        let matches = matching_emoji(session, query);
        let cells: Vec<PanelCell> = crate::ui::reactions::standard_reactions(session)
            .iter()
            .filter(|emoji| {
                matches
                    .as_ref()
                    .is_none_or(|set| set.contains(&emoji.replace('\u{fe0f}', "")))
            })
            .map(|emoji| PanelCell::Reaction(emoji.clone().into()))
            .collect();
        if !cells.is_empty() {
            sections.push(PanelSection {
                label: tr(keys::Q_MISC_REACTIONS).into(),
                icon: SectionIcon::Glyph(gpui_kit::assets::IconName::Heart),
                first_row: rows.len(),
            });
            rows.push(PanelRow::Header {
                label: tr(keys::Q_MISC_REACTIONS).into(),
                set_id: None,
            });
            push_grid(&mut rows, cells, self.emoji_cells(), false);
        }
        push_custom_packs(
            self.emoji_cells(),
            &mut rows,
            &mut sections,
            session,
            matches.as_ref(),
        );
        (rows, sections)
    }

    /// One standard reaction of a selector: the emoji panel's cell, with
    /// Telegram's picture in it.
    pub(super) fn reaction_emoji_cell(
        &self,
        id: u64,
        name: &str,
        on_screen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown: SharedString = crate::ui::reactions::emoji_presentation(name).into();
        let edge = crate::ui::emoji_sprites::edge_for(px(26.));
        let fallback = crate::ui::emoji_sprites::glyph(&shown, edge).unwrap_or_else(|| {
            crate::ui::reaction_picture::color_emoji(div())
                .child(shown.clone())
                .into_any_element()
        });
        // Only a row on screen draws through the panel's animation layer.
        let layer = self.panel_layer().filter(|_| on_screen);
        let view = if on_screen {
            CellView::Moving
        } else {
            CellView::OutOfView
        };
        let picture = self.selector_reaction_picture(
            name,
            REACTION_PICTURE,
            view,
            layer.as_ref(),
            fallback,
            cx,
        );
        let pressed = crate::ui::history::PressedCell::default();
        let probe = crate::ui::history::press_probe(&pressed);
        let selector = shown.replace('\u{fe0f}', "");
        let picked = shown.clone();
        div()
            .id(("panel-emoji", id))
            .debug_selector(move || format!("panel-emoji-{selector}"))
            .relative()
            .size(px(EMOJI_CELL))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_size(px(26.))
            .hover(|style| style.bg(cx.theme().accent))
            .role(gpui_kit::Role::Button)
            .aria_label(shown)
            .on_click(cx.listener(move |this, _, window, cx| {
                let from = pressed.get().unwrap_or_else(|| window.mouse_position());
                this.insert_panel_emoji(picked.clone(), from, window, cx)
            }))
            .child(probe)
            .child(picture)
            .into_any_element()
    }

    pub(super) fn has_recent_reactions(&self) -> bool {
        self.session()
            .is_some_and(|s| s.stickers.message_reaction_options.has_recent())
    }

    /// Trailing button inside a reaction-selector header row: either "Restore"
    /// on a locked custom pack, or "Clear" on "Recently used".
    pub(super) fn reaction_header_tail(
        &self,
        set_id: Option<i64>,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(id) = set_id.filter(|_| self.reaction_pack_locked(set_id)) {
            return Some(self.reaction_pack_restore(id, cx));
        }
        if set_id.is_none()
            && self.pickers.media_panel.reaction().is_some()
            && label == tr(keys::Q_MISC_RECENTLY_USED)
            && self.has_recent_reactions()
        {
            return Some(self.clear_recent_reactions_button("reaction-panel-clear-recent", cx));
        }
        None
    }

    /// Small trailing "Clear" action triggering confirmed `clearRecentReactions`.
    pub(in crate::ui) fn clear_recent_reactions_button(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .ml_auto()
            .child(
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .label(tr(keys::LOCAL_STORAGE_CLEAR_SOME))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.confirm_clear_recent_reactions(window, cx);
                    })),
            )
            .into_any_element()
    }

    /// Confirm then call `clearRecentReactions` (live) or clear demo recent lists.
    pub(in crate::ui) fn confirm_clear_recent_reactions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let app = app.clone();
            alert
                .title(tr(keys::Q_MEDIA_CLEAR_RECENT_REACTIONS))
                .description(tr(keys::Q_MEDIA_CLEAR_RECENT_REACTIONS_CONFIRM))
                .ok_text(tr(keys::LOCAL_STORAGE_CLEAR_SOME))
                .cancel_text(tr(keys::CANCEL))
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let _ = app.update(cx, |this, cx| {
                        this.clear_recent_reactions_now(cx);
                    });
                    true
                })
        });
    }

    pub(in crate::ui) fn clear_recent_reactions_now(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            match live.driver.clear_recent_reactions() {
                Ok(_) => {
                    self.pickers.media_panel.key = None;
                    self.set_note(crate::ui::status_note::StatusNote::silent(tr(
                        keys::Q_MEDIA_RECENT_REACTIONS_CLEARED,
                    )));
                }
                Err(_) => {
                    self.set_note(crate::ui::status_note::StatusNote::error(tr(
                        keys::Q_MEDIA_COULD_NOT_CLEAR_RECENT_REACTIONS,
                    )));
                }
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.stickers.message_reaction_options.clear_recent();
            self.pickers.media_panel.key = None;
            self.set_note(crate::ui::status_note::StatusNote::info(tr(
                keys::Q_MEDIA_RECENT_REACTIONS_CLEARED,
            )));
        }
        cx.notify();
    }

    /// A custom emoji pack in the reaction selector of an account that can
    /// buy Premium: its header carries a lock and "Restore" (tdesktop
    /// `EmojiListWidget`, `premiumRequired`).
    pub(super) fn reaction_pack_locked(&self, set_id: Option<i64>) -> bool {
        set_id.is_some()
            && self.pickers.media_panel.reaction().is_some()
            && self
                .session()
                .is_some_and(|s| !s.my_is_premium() && s.premium_possible())
    }

    /// The header's "Restore": the Premium dialog on reactions, the
    /// selector closed (tdesktop `_jumpedToPremium`, `infinite_reactions`).
    pub(super) fn reaction_pack_restore(&self, set_id: i64, cx: &mut Context<Self>) -> AnyElement {
        div()
            .ml_auto()
            .child(
                Button::new(SharedString::from(format!(
                    "reaction-pack-restore-{set_id}"
                )))
                .primary()
                .xsmall()
                .label(tr(keys::EMOJI_PREMIUM_RESTORE))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_media_panel(cx);
                    this.open_premium_at(quill::premium_hub::PremiumFeature::UniqueReactions, cx);
                })),
            )
            .into_any_element()
    }
}

/// The emoji matching `query` (variation selectors ignored); `None` with no
/// query.
fn matching_emoji(
    session: &quill::state::Session,
    query: &str,
) -> Option<std::collections::HashSet<String>> {
    let strip = |e: &str| e.replace('\u{fe0f}', "");
    (!query.is_empty()).then(|| {
        quill::emoji_catalog::search(None, query)
            .map(|entry| strip(entry.emoji))
            .chain(
                session
                    .stickers
                    .emoji
                    .keyword_emojis
                    .for_query(query)
                    .iter()
                    .map(|e| strip(e)),
            )
            .collect()
    })
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "reaction_rows_tests.rs"]
mod tests;
