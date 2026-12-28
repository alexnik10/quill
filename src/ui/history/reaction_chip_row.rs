//! The row of reaction chips (or Saved Messages tags) under a message.

use super::chip_copy::{ChipColors, ChipCopies, ChipOnPicture, ChipTail, GlyphCopy, glyph_copy};
use super::reaction_chip_art::{ReactionChipArt, chip_glyph};
use super::reaction_userpics::userpics;
use super::*;
use quill::lang::{keys, tr_with};
use quill::telegram::envelope::ChatKind;
use quill::telegram::envelope::MessageReaction;

/// Whether `message` shows reaction chips (or a paid reaction).
pub(in crate::ui) fn has_reactions(message: &HistoryMessage) -> bool {
    !message.reaction_chips().is_empty() || message.paid_reaction().is_some()
}

/// The album item whose reactions show under the album. Telegram Desktop
/// draws the reactions of the group's first item (`GroupedMedia` lives on
/// `group->items.front()`); other apps can react to any item, so the first
/// item that has reactions wins.
pub(super) fn album_reactions_owner<'a>(
    messages: &[&'a HistoryMessage],
) -> Option<&'a HistoryMessage> {
    messages
        .iter()
        .copied()
        .find(|message| has_reactions(message))
}

/// Reactions under edge-to-edge media inside a bubble (a photo, an
/// album): the caption's side inset and tdesktop's `msgPadding.bottom`
/// below, so they sit off the picture and the bubble's edge. Outside a
/// bubble they stay flush with the media.
pub(in crate::ui) fn under_media(
    chips: Stateful<Div>,
    sizes: &quill::style::BubbleSizes,
) -> Stateful<Div> {
    chips.px(px(sizes.beside_picture())).pb_2()
}

/// Where a reaction row stands.
#[derive(Clone, Copy)]
pub(in crate::ui) enum ChipPlace<'a> {
    /// Inside the bubble, closing it: the time rides on the row's line.
    /// With the bubble's fill when it is your own; `None` when message
    /// bubbles are off.
    InBubble(&'a super::super::message_text::FooterMeta, Option<Rgba>),
    /// On the chat background, under bubble-less media or a service
    /// message: the chips take the service pill colors and the time stays
    /// elsewhere (tdesktop reactions without `Flag::InBubble`).
    Outside,
    /// On the picture itself, looking as outside a bubble. A clip playing
    /// under them is drawn over the row, with these copies above it.
    OnPicture(&'a ChipCopies),
}

/// Telegram Desktop's chip (`reactionInlinePadding` 5 2 7 2 around an 18px
/// glyph: 22px high), its 1px border counted in. Photos sit 1px from the
/// glyph and from the edge (`reactionInlineUserpicsPadding`), a count 3px
/// from the glyph (`reactionInlineSkip`).
pub(in crate::ui) fn chip_box<E: Styled>(chip: E, tag: bool, photos: bool) -> E {
    let chip = chip
        .flex()
        .items_center()
        .h(px(22.))
        .pl(px(4.))
        .rounded_full()
        .border_1();
    if tag {
        chip.pr(px(4.))
    } else if photos {
        chip.gap(px(1.))
    } else {
        chip.gap(px(3.)).pr(px(6.))
    }
}

/// The reaction row under `message`, `None` when it has no reactions.
pub(in crate::ui) fn message_reactions_row(
    message: &HistoryMessage,
    place: ChipPlace,
    session: Option<&Session>,
    files: &quill::state::FileMap,
    media_roots: &[PathBuf],
    art: &ReactionChipArt,
    cx: &mut Context<QuillApp>,
) -> Option<Stateful<Div>> {
    if !has_reactions(message) {
        return None;
    }
    let mut chips = message.reaction_chips();
    // Telegram Desktop shows who reacted (small avatars) instead of a
    // count when there are at most three known reactors, outside channels.
    let in_channel = session
        .and_then(|s| s.chats.get(&message.chat_id.0))
        .is_some_and(|chat| {
            matches!(
                chat.kind,
                ChatKind::Supergroup {
                    is_channel: true,
                    ..
                }
            )
        });
    let reactions = message
        .interaction_info
        .as_ref()
        .and_then(|info| info.reactions.as_ref());
    // Saved Messages reactions are tags: Telegram Desktop shows just the
    // tag's emoji, without a count or who reacted.
    let are_tags = reactions.is_some_and(|reactions| reactions.are_tags);
    let can_list_reactors = reactions.is_some_and(|reactions| reactions.can_get_added_reactions);
    // Tags keep TDLib's order.
    if !are_tags {
        let known = session.map_or(&[][..], |s| &s.stickers.active_reactions);
        quill::reaction_order::sort_chips(&mut chips, known);
    }
    Some(reaction_chip_row(
        message,
        &chips,
        are_tags,
        can_list_reactors,
        in_channel,
        session,
        files,
        media_roots,
        place,
        art,
        cx,
    ))
}

/// A standard reaction as its emoji, while its sticker is not there.
fn emoji_glyph(emoji: &str) -> AnyElement {
    let emoji = super::super::reactions::emoji_presentation(emoji);
    super::super::emoji_sprites::glyph(&emoji, px(16.)).unwrap_or_else(|| {
        div()
            .text_size(px(15.))
            .line_height(px(18.))
            .child(emoji)
            .into_any_element()
    })
}

#[allow(clippy::too_many_arguments)]
fn reaction_chip_row(
    message: &HistoryMessage,
    chips: &[&MessageReaction],
    are_tags: bool,
    can_list_reactors: bool,
    in_channel: bool,
    session: Option<&Session>,
    files: &quill::state::FileMap,
    media_roots: &[PathBuf],
    place: ChipPlace,
    art: &ReactionChipArt,
    cx: &mut Context<QuillApp>,
) -> Stateful<Div> {
    let outside = !matches!(place, ChipPlace::InBubble(..));
    let copies = match place {
        ChipPlace::OnPicture(copies) => Some(copies),
        ChipPlace::InBubble(..) | ChipPlace::Outside => None,
    };
    let outside_bg = super::super::chat_palette::service_bg(cx.theme().secondary.opacity(0.85));
    let unchosen_bg = if outside {
        outside_bg
    } else {
        bg_subtle().into()
    };
    let message_id = message.id;
    let chat_id = message.chat_id;
    let mut row = div()
        .id(("reaction-chips", message_id.0 as u64))
        .debug_selector(move || format!("reaction-chips-{}", message_id.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .mt_1()
        .children(copies.map(ChipCopies::row_place));
    // The Star reaction leads the row (tdesktop sorts it first).
    if let Some(paid) =
        super::super::paid_reaction_chip::row_paid_reaction(message, session, !chips.is_empty())
    {
        row = row.child(super::super::paid_reaction_chip::paid_reaction_chip(
            message,
            &paid,
            art.star.as_ref(),
            copies,
            cx,
        ));
    }
    // Where your chosen chip and its border are both the color of your own
    // bubble, it has no edge.
    let ringed = message.is_outgoing
        && matches!(place, ChipPlace::InBubble(_, Some(fill))
            if fill == accent_strong() && fill == accent());
    // A private chat knows both who could have reacted.
    let private = session.and_then(|s| {
        match s.chats.get(&chat_id.0)?.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => Some(user_id.0),
            _ => None,
        }
        .zip(s.my_user_id)
    });
    let photos = quill::reaction_photos::chip_photos(
        chips,
        private,
        in_channel,
        message.paid_reaction().is_some(),
    );
    for (index, chip) in chips.iter().enumerate() {
        let Some(choice) = quill::state::ReactionChoice::from_type(&chip.reaction_type) else {
            continue;
        };
        let count = chip.total_count;
        // Telegram Desktop `InlineList::setButtonCount`.
        let count_text = quill::lang::format::short_count(i64::from(count));
        let chosen = chip.is_chosen;
        let reactors: Vec<(String, Option<PathBuf>)> = photos
            .get(index)
            .and_then(Option::as_ref)
            .into_iter()
            .flatten()
            .map(|sender| reactor_avatar(sender, session, media_roots))
            .collect();
        let glyph = chip_glyph(
            format!("reaction-art-{}-{index}", message_id.0),
            art.get(&choice),
            || match &choice {
                quill::state::ReactionChoice::Emoji(emoji) => emoji_glyph(emoji),
                quill::state::ReactionChoice::CustomEmoji(id) => {
                    custom_emoji_chip_glyph(*id, session, files, media_roots)()
                }
            },
        );
        let label = match &choice {
            quill::state::ReactionChoice::Emoji(emoji) => format!("{emoji} {count}"),
            quill::state::ReactionChoice::CustomEmoji(_) => {
                tr_with(keys::Q_MEDIA_CUSTOM_EMOJI, &[("count", &count.to_string())])
            }
        };
        let tag_type = chip.reaction_type.clone();
        let clicked_tag = chip.reaction_type.clone();
        // Hover names who reacted; right-click opens the full list.
        let hover_text = (!are_tags).then(|| {
            let names: Vec<String> = chip
                .recent_senders
                .iter()
                .map(|sender| reactor_avatar(sender, session, media_roots).0)
                .collect();
            quill::reaction_who::tooltip_text(&names, count)
        });
        let list_type = quill::reaction_who::chip_opens_list(can_list_reactors, are_tags)
            .then(|| chip.reaction_type.clone());
        let chip_el = div()
            .id((
                "reaction-chip",
                (message_id.0 as u64)
                    .wrapping_mul(64)
                    .wrapping_add(index as u64),
            ))
            .when_some(hover_text.filter(|text| !text.is_empty()), |this, text| {
                this.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
                })
            })
            .when_some(list_type, |this, reaction| {
                this.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_reactors_menu(
                            MessageMenuState {
                                chat_id,
                                message_id,
                                position: event.position,
                            },
                            reaction.clone(),
                            window,
                            cx,
                        );
                    }),
                )
            })
            .debug_selector(move || format!("reaction-chip-{}-{index}", message_id.0))
            .map(|this| chip_box(this, are_tags, !reactors.is_empty()))
            // A reaction that is yours alone is still on its way: no empty
            // pill. It keeps its place, and shows as the emoji lands.
            .when(
                art.get(&choice).is_some_and(|art| art.awaited_alone()),
                |this| this.opacity(0.),
            )
            .text_xs()
            .role(gpui_kit::Role::Button)
            .aria_label(label)
            .tab_index(0)
            .cursor_pointer()
            .pressable(cx.theme())
            .when(chosen, |this| {
                this.bg(accent_strong())
                    .text_color(text_on_fill())
                    .border_color(accent())
            })
            .when(!chosen && !outside, |this| {
                this.bg(unchosen_bg)
                    .text_color(text_primary())
                    .border_color(border())
            })
            .when(!chosen && outside, |this| {
                this.bg(unchosen_bg)
                    .text_color(cx.theme().secondary_foreground)
                    .border_color(gpui_kit::transparent_black())
            })
            .when(chosen && ringed, |this| {
                this.border_color(text_on_fill().opacity(0.75)).child(
                    // Says so to the tests, which cannot read a color.
                    div().absolute().debug_selector(move || {
                        format!("reaction-chip-ring-{}-{index}", message_id.0)
                    }),
                )
            })
            .on_click(cx.listener({
                let choice = choice.clone();
                move |this, _, _, cx| {
                    if are_tags {
                        this.open_saved_tag(clicked_tag.clone(), cx);
                    } else {
                        this.toggle_reaction(chat_id, message_id, choice.clone(), cx);
                    }
                }
            }))
            .child(glyph)
            .map(|this| {
                if are_tags {
                    this
                } else if reactors.is_empty() {
                    this.child(count_text.clone())
                } else {
                    let fill = if chosen {
                        accent_strong().into()
                    } else {
                        unchosen_bg
                    };
                    this.child(userpics(
                        format!("reaction-userpics-{}-{index}", message_id.0),
                        &reactors,
                        fill,
                    ))
                }
            });
        // A Saved Messages tag has its own menu (Filter by Tag, Add or
        // Edit Name, Remove Tag).
        let menu = are_tags.then(|| {
            let named = session.is_some_and(|s| {
                s.threads
                    .saved
                    .tag_list()
                    .iter()
                    .any(|entry| entry.tag == tag_type && !entry.label.is_empty())
            });
            let premium = session
                .and_then(|s| s.my_user_id.and_then(|id| s.user(id)))
                .is_some_and(|user| user.is_premium);
            super::super::saved_sublists::TagChipMenu {
                owner: cx.entity().downgrade(),
                tag: tag_type,
                choice: quill::state::ReactionChoice::from_type(&chip.reaction_type),
                chat_id,
                message_id,
                named,
                premium,
            }
        });
        // One that is still on its way shows nothing, and its copy neither.
        let awaited = art.get(&choice).is_some_and(|art| art.awaited_alone());
        let copied = copies.filter(|_| !awaited).map(|copies| {
            let fallback: GlyphCopy = match &choice {
                quill::state::ReactionChoice::Emoji(emoji) => {
                    let emoji = emoji.clone();
                    std::rc::Rc::new(move || emoji_glyph(&emoji))
                }
                quill::state::ReactionChoice::CustomEmoji(id) => {
                    std::rc::Rc::new(custom_emoji_chip_glyph(*id, session, files, media_roots))
                }
            };
            let fill: Hsla = if chosen {
                accent_strong().into()
            } else {
                unchosen_bg
            };
            copies.add(
                format!("reaction-chip-{}-{index}", message_id.0),
                ChipColors {
                    fill,
                    line: match chosen {
                        true => accent().into(),
                        false => gpui_kit::transparent_black(),
                    },
                    text: match chosen {
                        true => text_on_fill().into(),
                        false => cx.theme().secondary_foreground,
                    },
                },
                if are_tags {
                    ChipTail::Nothing
                } else if reactors.is_empty() {
                    ChipTail::Count(count_text)
                } else {
                    ChipTail::Photos(reactors, fill)
                },
                glyph_copy(art.get(&choice), fallback),
                cx,
            )
        });
        row = row.child(match (copies, menu) {
            (Some(_), menu) => ChipOnPicture::new(
                chip_el,
                format!("reaction-chip-focus-{}-{index}", message_id.0),
                copied.unwrap_or_default(),
                menu,
            )
            .into_any_element(),
            (None, Some(menu)) => super::super::saved_sublists::tag_chip_menu(chip_el, menu),
            (None, None) => chip_el.into_any_element(),
        });
    }
    // Telegram Desktop keeps the time on the reactions' line.
    if let ChipPlace::InBubble(footer_meta, _) = place
        && let Some(footer) = message_footer_meta(footer_meta)
    {
        row = row.child(div().ml_auto().pl_2().child(footer));
    }
    row
}

impl QuillApp {
    /// A click on a message's tag (tdesktop `Element::refreshReactions`):
    /// it searches Saved Messages for the tag, or offers Premium. It never
    /// takes the tag off; the chip's menu does that.
    fn open_saved_tag(
        &mut self,
        tag: quill::telegram::envelope::ReactionType,
        cx: &mut Context<Self>,
    ) {
        if self.session().is_some_and(|s| s.my_is_premium()) {
            self.filter_saved_tag_ui(Some(tag), cx);
            cx.notify();
        } else {
            self.show_saved_tags_preview(cx);
        }
    }
}
