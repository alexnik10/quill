//! The wallpaper and group emoji pack rows of the chat Appearance box
//! (tdesktop `edit_peer_color_box.cpp`: the "Wallpaper" button with a level
//! badge, and `CreateEmojiPackButton` for supergroups), plus the boost check
//! in front of a boosted chat's wallpaper (`BackgroundPreviewBox::
//! checkLevelForChannel`). The wallpaper itself is picked in the chat look
//! dialog (`chat_look_ui`), which serves channels and supergroups too.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_look_ui::LookChange;
use crate::ui::scroll_bar::ScrollBarred as _;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::chat_appearance::{ChatAppearanceKind, FeatureLevels, WallpaperGate, WallpaperLevels};
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// Whether the chat look dialog may open for a channel or supergroup the
    /// viewer can edit (a "boosted" chat).
    pub(super) fn boosted_look_allowed(&self, chat_id: i64) -> bool {
        self.session().is_some_and(|s| {
            s.chat_supergroup(ChatId(chat_id)).is_some() && s.chat_can_change_info(ChatId(chat_id))
        })
    }

    pub(super) fn is_boosted_look(&self, chat_id: i64) -> bool {
        self.session()
            .is_some_and(|s| s.chat_supergroup(ChatId(chat_id)).is_some())
    }

    fn wallpaper_levels(&self, chat_id: i64) -> WallpaperLevels {
        WallpaperLevels::from_features(
            self.session()
                .and_then(|s| s.groups.chat_boost_features.get(&chat_id)),
        )
    }

    /// The boost check before a boosted chat's wallpaper is sent. Returns
    /// the reason when Apply must stop; it shows in the dialog's error
    /// line. A gallery wallpaper or file is a custom background; a chat
    /// theme is a theme background; removing a wallpaper is free.
    pub(super) fn boosted_look_blocked(
        &mut self,
        chat_id: i64,
        changes: &[LookChange],
    ) -> Option<String> {
        let custom = changes.iter().any(|change| {
            matches!(
                change,
                LookChange::Wallpaper { .. } | LookChange::WallpaperFile { .. }
            )
        });
        let theme = changes
            .iter()
            .any(|change| matches!(change, LookChange::Theme(_)));
        if !custom && !theme {
            return None;
        }
        let level = self.session().and_then(|s| s.groups.boost_level(chat_id));
        let levels = self.wallpaper_levels(chat_id);
        let gate = match (custom, levels.gate(true, level), levels.gate(false, level)) {
            (true, gate, _) => gate,
            (false, _, gate) => gate,
        };
        let message = match gate {
            WallpaperGate::Allowed => return None,
            WallpaperGate::LevelUnknown => {
                if let Some(live) = self.live.as_mut() {
                    let _ = live.driver.refresh_chat_boost_level(ChatId(chat_id));
                }
                tr(keys::Q_MISC_CHECKING_THE_BOOST_LEVEL_PRESS).to_string()
            }
            WallpaperGate::NeedsBoosts { required, have } => tr_with(
                keys::Q_MISC_LEVEL_REQUIRED_THIS_CHAT_IS,
                &[
                    ("required", &required.to_string()),
                    ("have", &have.to_string()),
                ],
            ),
        };
        Some(message)
    }

    /// "Wallpaper" row: opens the chat look dialog for this chat.
    pub(super) fn chat_appearance_wallpaper_section(
        &self,
        chat_id: ChatId,
        kind: ChatAppearanceKind,
        level: Option<i32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let levels = self.wallpaper_levels(chat_id.0);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().font_semibold().child(match kind {
                ChatAppearanceKind::Channel => tr(keys::Q_MISC_CHANNEL_WALLPAPER),
                ChatAppearanceKind::Supergroup => tr(keys::Q_MISC_GROUP_WALLPAPER),
            }))
            .children(Self::chat_appearance_lock_note(
                levels.custom_background,
                level,
                muted,
            ))
            .child(
                div().flex().child(
                    Button::new("chat-appearance-wallpaper")
                        .label(tr(keys::Q_MISC_CHOOSE_WALLPAPER_2))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_chat_look_dialog(chat_id.0, cx);
                        })),
                ),
            )
            .child(div().text_xs().text_color(muted).child(tr_with(
                kind.pick(
                    keys::Q_MISC_CHOOSE_A_CHAT_THEME_OR_CHANNEL,
                    keys::Q_MISC_CHOOSE_A_CHAT_THEME_OR_GROUP,
                ),
                &[("theme_background", &levels.theme_background.to_string())],
            )))
            .into_any_element()
    }

    /// "Group emoji pack" (supergroups): the installed emoji packs.
    pub(super) fn chat_appearance_pack_section(
        &self,
        features: FeatureLevels,
        level: Option<i32>,
        selected: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (sets, loaded): (Vec<(i64, String)>, bool) = self
            .session()
            .map(|s| {
                let emoji = &s.stickers.emoji;
                let sets = emoji
                    .lists
                    .installed
                    .items()
                    .iter()
                    .map(|set| (set.id, set.title.clone()))
                    .collect();
                (
                    sets,
                    matches!(emoji.lists.installed, quill::state::fetch::Fetch::Ready(_)),
                )
            })
            .unwrap_or_default();
        let empty = sets.is_empty();
        let empty_note = if loaded {
            keys::Q_MISC_YOU_HAVE_NO_EMOJI_PACKS
        } else {
            keys::Q_MISC_LOADING_YOUR_EMOJI_PACKS
        };
        let mut choices = div()
            .id("chat-appearance-packs")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(160.))
            .overflow_y_scroll()
            .with_scrollbar();
        for (id, label) in std::iter::once((0, tr(keys::Q_MISC_NO_PACK).to_string())).chain(sets) {
            choices = choices.child(
                Button::new(format!("chat-appearance-pack-{id}"))
                    .label(label)
                    .ghost()
                    .selected(id == selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_chat_appearance(cx, |draft, _| draft.emoji_pack_id = id);
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .font_semibold()
                    .child(tr(keys::Q_MISC_GROUP_EMOJI_PACK)),
            )
            .children(Self::chat_appearance_lock_note(
                features.emoji_pack,
                level,
                muted,
            ))
            .child(choices)
            .when(empty, |this| {
                this.child(div().text_xs().text_color(muted).child(tr(empty_note)))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::Q_MISC_MEMBERS_CAN_USE_THESE_EMOJI)),
            )
            .into_any_element()
    }
}
