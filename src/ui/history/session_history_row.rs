//! Methods moved out of `history.rs` to keep files under 1000 lines.

use super::row_media;
use super::time_corner::{self, TimeHost};
use super::*;
use crate::ui::widget_bubble::widget_width;
use quill::lang::{keys, tr};

pub(in crate::ui) fn session_history_row(
    message: &HistoryMessage,
    files: &quill::state::FileMap,
    downloading: &quill::state::DownloadIntents,
    media_roots: &[PathBuf],
    // kit Phase 4: per-row chrome (sender header / outbox receipt /
    // avatar) computed at row-build time so the virtualized row doesn't
    // carry the chat.
    sender: Option<SenderLabel>,
    // The Premium status or star after the sender's name.
    sender_status: Option<AnyElement>,
    receipt: OutboxReceiptView,
    sender_avatar: Option<SenderAvatar>,
    reply_header: Option<quill::state::ReplyHeader>,
    forward_header: Option<quill::state::ForwardHeader>,
    via_bot: Option<String>,
    // Seek-bar view for audio/voice rows (`None` for other content).
    seek_bar: Option<SeekBarView>,
    animation_playing: bool,
    gif_play: Option<crate::ui::gif_clip::GifPlay>,
    sticker_frame: Option<super::super::sticker_player::StickerView>,
    // A dice's animated layers, bottom first (`DiceStickers::layers`;
    // empty for other rows).
    dice_layers: Vec<Option<super::super::sticker_player::StickerView>>,
    // Decoded animations of the message's custom emoji (by custom emoji id).
    animated_emoji: HashMap<i64, super::super::sticker_player::StickerView>,
    // The row's clip playing inline (muted autoplay), if any.
    inline: Option<super::super::inline_video::InlineFrame>,
    // A widget message's card (`QuillApp::widget_bubble`).
    widget: Option<crate::ui::widget_bubble::WidgetCard>,
    revealed: &crate::ui::message_text::revealed::Revealed,
    // Phase B4: whether the row's chat is a secret chat — selects the
    // "Self-destruct" vs "Auto-delete" service-row wording.
    _is_secret: bool,
    // The fact-check block under the message is expanded (`message_ui`).
    fact_check_expanded: bool,
    // Phase C2i: session for `messageCall` peer resolution ("Call
    // again" only for 1:1 chats).
    session: Option<&Session>,
    // Settings → Appearance: font size + bubble/plain style.
    look: BubbleLook,
    corner: CornerActions,
    reveal: Option<crate::ui::text_reveal::TextReveal>, // `bot_stream`
    can_preview: bool,
    reaction_art: &super::reaction_chip_art::ReactionChipArt,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    // Stickers, dice, round video messages and emoji-only messages (the ones
    // drawn big) stand on their own, without a bubble, as in Telegram
    // Desktop. Their time then sits on the chat background, so it takes
    // the theme's text color instead of the bubble's.
    let emoji_media = super::super::animated_emoji::message_emoji_media(message, session);
    let emoji_only = emoji_media.is_some();
    let look = if emoji_only
        || matches!(
            message.content,
            MessageContent::Sticker(_) | MessageContent::VideoNote(_) | MessageContent::Dice(_)
        ) {
        BubbleLook {
            plain: true,
            text: cx.theme().foreground,
            ..look
        }
    } else {
        look
    };
    // Service actions (members, pins, gifts, topics…), timer changes and
    // screenshots: Telegram Desktop's wording as a centered pill — no
    // bubble, no reply/react/edit/delete controls.
    // The wide layout centres service messages in its column
    // (`Service::countGeometry`).
    let wide = look.wide;
    if super::super::service_row::is_service_row(&message.content) {
        return super::super::chat_wide_ui::wide_column(
            wide,
            look.sizes.margin,
            super::super::service_row::service_message_row(
                message,
                session,
                files,
                media_roots,
                reaction_art,
                cx,
            ),
        );
    }
    // Community service rows (`messageChatAddedToCommunity` and kin).
    if let Some(text) =
        super::community_rows::community_service_text(message, session, sender.as_ref())
    {
        return super::super::chat_wide_ui::wide_column(
            wide,
            look.sizes.margin,
            service_pill(("community-service-row", message.id.0 as u64), text, cx),
        );
    }
    // Phase C2f: `messageGroupCall` invitation service row (schema
    // 1.8.67, line 5288) — incoming and pending: Accept / Decline.
    if let MessageContent::GroupCallInvitation {
        is_active,
        was_missed,
        ..
    } = &message.content
    {
        return super::super::chat_wide_ui::wide_column(
            wide,
            look.sizes.margin,
            QuillApp::group_call_invitation_row(message, *is_active, *was_missed, session, cx),
        );
    }
    let on_fill = message.is_outgoing && !look.plain;
    let _bubble = bubble_ink::enter(&look, message.is_outgoing, cx);
    let header = row_header(
        message,
        reply_header,
        forward_header,
        via_bot,
        &look,
        session,
        files,
        media_roots,
        cx,
    );
    // How wide the bubble may get in this history (`BubbleRoom`), and its
    // picture: inside the border when it leads the bubble, inside the
    // padding under a header.
    let room = bubble_width::BubbleRoom::of(&look, sender_avatar.is_some());
    let chat_id = message.chat_id;
    let message_id = message.id;
    let mut corner_buttons =
        corner.mount(|| message_corner_actions(chat_id, message_id, message, session, cx));
    let footer_meta = row_footer_meta(message, receipt, session, files, media_roots, &look.sizes)
        .with_ink(MetaInk::of(&look, message.is_outgoing, cx));
    // Telegram Desktop widens a picture to its caption's longest line (the
    // time's skip block included when the caption ends the bubble).
    let time = bubble_width::time_width(cx, &footer_meta, message.is_outgoing, &look.sizes);
    let info_width = time.room;
    let mut reply_bar_el = row_reply_bar(message, session, media_roots, cx);
    let fast_buttons = session.is_some_and(|session| {
        session
            .fast_button_target(message.chat_id)
            .is_some_and(|target| {
                target.message_id == message.id && quill::fast_buttons::is_enabled(target.bot_id)
            })
    });
    let keyboard = inline_keyboard(message, fast_buttons, session, cx);
    // In the bubble, or below it (`message.buttons.place`).
    let (keyboard, mut buttons_below) = match crate::ui::style_look::buttons_in_bubble() {
        true => (keyboard, None),
        false => (None, keyboard),
    };
    let has_caption = picture_row::has_caption(message);
    let now_ms = unix_ms_now();
    let parts = picture_row::RowParts {
        header: header.is_some(),
        sender_name: sender.is_some(),
        comments_bar: reply_bar_el.is_some(),
        ..Default::default()
    }
    .placed(cx, message, &look, room, time, now_ms);
    let header_free = header.is_none();
    // Under a reply or a forward the media leads too where the style says so.
    let edge = parts.to_edge;
    let media_max = parts.media_max(room, time, &look.sizes);
    // The time where something of the content takes it (`time_corner`).
    let corner_room = time_corner::room_for(&look, room, time).filter(|_| parts.corner.is_some());
    let file_room = corner_room.filter(|_| parts.corner == Some(TimeHost::File));
    let mut corner_footer = parts.corner.and_then(|host| match host {
        TimeHost::Picture => message_footer_meta(&footer_meta.on_picture()),
        _ => message_footer_meta(&footer_meta),
    });
    let time_beside = parts.time == TimePlace::Beside;
    // A picture, video or GIF with nothing else in its bubble stands on its
    // own, as in Telegram Desktop (`quill::media_bubble`).
    let bubbleless = parts.bubbleless(message, look.plain, now_ms);
    // Media with nothing under it shows its time on the picture.
    let time_on_picture = parts.time_on_picture(message, look.plain, now_ms);
    let copies = (parts.reactions == ReactionPlace::OnPicture).then(super::ChipCopies::default);
    let chip_row = message_reactions_row(
        message,
        if let Some(copies) = &copies {
            ChipPlace::OnPicture(copies)
        } else if bubbleless || time_beside {
            ChipPlace::Outside
        } else {
            ChipPlace::InBubble(&footer_meta, (!look.plain).then(|| look.outgoing_fill()))
        },
        session,
        files,
        media_roots,
        reaction_art,
        cx,
    );
    let (chips_on_picture, chip_row) = match parts.reactions {
        ReactionPlace::OnPicture => (chip_row, None),
        ReactionPlace::Under => (None, chip_row),
    };
    let has_chips = chip_row.is_some();
    let caption_w = parts.caption_width(cx, message, &look, time, now_ms);
    // A spoiler stays covered until clicked; once revealed, it renders as
    // the plain media it is.
    let reveal_key = super::super::spoiler_fx::media_key(message.chat_id, message.id);
    let media_revealed = revealed.spoiler_shown(&reveal_key);
    // Media corners follow the bubble (Telegram Desktop `BubbleRounding`): a
    // picture that leads the bubble takes its radius on the edges that are
    // free of the sender name, a caption above/below, badges or reactions.
    let corners = if bubbleless {
        look.bare_corners(
            quill::chat_wide::has_right_layout(message.is_outgoing, look.wide),
            cx,
        )
    } else {
        let media_led = (header_free || edge)
            && leads_with_media(effective_content(
                &message.content,
                message.ephemeral.as_ref(),
            ));
        let caption_above = has_caption && caption_above_media(&message.content);
        let caption_below = has_caption && !caption_above;
        let badges = message.self_destruct_badge(unix_ms_now()).is_some()
            || message.auto_delete_chip(unix_ms_now()).is_some();
        MediaCorners::in_bubble(
            cx,
            message.is_outgoing,
            &look,
            media_led,
            sender.is_none() && header_free && !caption_above,
            !caption_below && !badges && !has_chips,
        )
    };
    let covered_content = effective_content(&message.content, message.ephemeral.as_ref());
    // A revealed spoiler is plain media from here on: it shows, opens and
    // plays like any other.
    let unveiled = media_revealed
        .then(|| quill::media_spoiler::unveiled(covered_content))
        .flatten();
    let content = unveiled.as_ref().unwrap_or(covered_content);
    let (frame_w, frame_h) = single_media_frame(content, caption_w, media_max).unwrap_or_default();
    let is_secret = session.is_some_and(|s| {
        s.chats.get(&message.chat_id.0).is_some_and(|chat| {
            matches!(
                chat.kind,
                quill::telegram::envelope::ChatKind::Secret { .. }
            )
        })
    });
    let transcript_fix = session.and_then(|s| {
        s.messages
            .ai_compose
            .transcript_fix(message.chat_id, message.id)
    });
    let transcript_closed = session.is_some_and(|s| {
        s.messages
            .ai_compose
            .transcript_closed(message.chat_id, message.id)
    });
    // The send (or media edit) still going out for this message.
    let upload = upload_ui(message, session);
    let extra_media = match content {
        content if quill::media_spoiler::has_media_spoiler(content) => {
            let mode = if upload.is_some() {
                SpoilerCoverMode::ClickOnly
            } else {
                SpoilerCoverMode::Interactive(
                    quill::message_a11y::media_spoiler_a11y_label(content, None).into(),
                )
            };
            let cover = spoiler_cover(
                message.id.0 as u64,
                message.chat_id,
                message.id,
                content,
                files,
                downloading,
                (frame_w, frame_h),
                corners,
                upload.is_some(),
                mode,
                cx,
            );
            let context = quill::message_a11y::album_tile_a11y_label(content, None);
            Some(with_upload(message.id.0 as u64, cover, upload, context, cx))
        }
        MessageContent::Photo(photo) => {
            Some(photo_attachment(
                message.id.0 as u64,
                photo,
                files,
                downloading,
                media_roots,
                None,
                Some((message.chat_id, message.id)),
                corners,
                caption_w,
                media_max,
                upload,
                cx,
            ))
        }
        MessageContent::Document(doc) if crate::ui::message_media::file_look::framed_as_photo(doc) => {
            let gif = gif_play.filter(|_| animation_playing);
            Some(picture_file_attachment(
                message.id.0 as u64,
                doc,
                files,
                downloading,
                media_roots,
                (message.chat_id, message.id),
                (frame_w, frame_h),
                corners,
                gif,
                upload,
                cx,
            ))
        }
        MessageContent::Document(doc) => Some(document_chip(
            message.id.0 as u64,
            doc,
            message.is_outgoing,
            files,
            downloading,
            session.map(|s| &s.media.folder_saves),
            media_roots,
            // The pause toggle is for user-initiated (listed) downloads.
            session
                .filter(|s| s.media.downloads.is_user(doc.file_id.0))
                .map(|s| s.media.downloads.is_paused(doc.file_id.0)),
            DocOrigin::Message(message.chat_id, message.id),
            room,
            can_preview && !session.is_some_and(|s| s.chat_has_protected_content(message.chat_id)),
            upload,
            file_room,
            None,
            cx,
        )),
        MessageContent::Sticker(sticker) => Some(crate::ui::send_fly::wrap(
            message,
            crate::ui::history_row::is_yours(message, session),
            sticker,
            crate::ui::premium_sticker_effect::wrap(
                message.id.0 as u64,
                sticker,
                message.pending(),
                message.chat_id.0,
                message.id.0,
                // The effect plays toward the side the sticker faces.
                quill::chat_wide::has_right_layout(message.is_outgoing, look.wide),
                sticker_attachment(
                    message.id.0 as u64,
                    sticker,
                    files,
                    downloading,
                    media_roots,
                    sticker_frame.clone(),
                    cx,
                ),
                cx,
            ),
        )),
        // Voice and audio rows always get a seek view above.
        MessageContent::VoiceNote(note) => seek_bar.as_ref().map(|seek_bar| {
            voice_note_row(
                message.chat_id,
                message.id,
                message.is_outgoing,
                is_secret,
                note,
                transcript_fix,
                transcript_closed,
                files,
                downloading,
                seek_bar,
                room,
                f32::from(info_width).ceil() as i32,
                upload,
                file_room,
                cx,
            )
        }),
        MessageContent::Audio(audio) => seek_bar.as_ref().map(|seek_bar| {
            audio_row(
                message,
                audio,
                files,
                downloading,
                media_roots,
                seek_bar,
                room,
                upload,
                file_room,
                None,
                cx,
            )
        }),
        MessageContent::Animation(animation) => Some(animation_attachment(
            message.id,
            animation,
            files,
            downloading,
            media_roots,
            animation_playing,
            gif_play,
            inline,
            None,
            Some((message.chat_id, message.id)),
            corners,
            caption_w,
            media_max,
            upload,
            cx,
        )),
        MessageContent::Video(video) => Some(video_attachment(
            message.id,
            video,
            files,
            downloading,
            media_roots,
            inline,
            None,
            Some((message.chat_id, message.id)),
            corners,
            caption_w,
            media_max,
            upload,
            cx,
        )),
        MessageContent::VideoNote(note) => Some(video_note_attachment(
            message.chat_id,
            message.id,
            message.is_outgoing,
            is_secret,
            note,
            transcript_fix,
            transcript_closed,
            files,
            downloading,
            media_roots,
            inline,
            upload,
            cx,
        )),
        MessageContent::Poll(poll) => Some(poll_row(
            message,
            poll,
            (files, media_roots, session),
            room,
            super::super::message_poll::PollInk::new(on_fill, &look, cx),
            cx,
        )),
        // B15: checklist card (tasks, done marks, completer names).
        MessageContent::Checklist(checklist) => Some(checklist_body(
            message.chat_id,
            message.id,
            &checklist.list,
            session,
            cx,
        )),
        // Slice P1: invoice card + payment receipt rows.
        MessageContent::Invoice(invoice) => {
            Some(invoice_body(message.chat_id, message.id, invoice, cx))
        }
        MessageContent::PaymentSuccessful(success) => Some(payment_success_row(success, cx)),
        MessageContent::PaymentReceived(received) => Some(payment_received_row(received, cx)),
        MessageContent::Location(location) => Some(location_row(
            message.id.0 as u64,
            &location.location,
            location.live.as_ref(),
            location
                .live
                .is_some_and(|live| {
                    // Yours also where the row looks like a received one.
                    let mine = crate::ui::history_row::is_yours(message, session);
                    live.can_stop_at(mine, quill::local_time::now_unix())
                })
                .then_some((message.chat_id, message.id)),
            map_tile_path(session, &location.location, files, media_roots),
            cx,
        )),
        MessageContent::Venue(venue) => Some(venue_row(
            message.id.0 as u64,
            venue,
            map_tile_path(session, &venue.location, files, media_roots),
            cx,
        )),
        MessageContent::Contact(contact) => Some(contact_row(
            message.id.0 as u64,
            contact,
            ContactCardState::of(contact.user_id, session),
            session
                .and_then(|s| s.user_photo_path(contact.user_id))
                .and_then(|path| sandboxed_display_path(path, media_roots)),
            room,
            cx,
        )),
        MessageContent::Dice(dice) => Some(dice_row(
            message.id.0 as u64,
            dice,
            files,
            media_roots,
            dice_layers,
        )),
        // Locked paid media and forwarded stories are bubble cards.
        MessageContent::Action(_) => action_card(message, session, files, downloading, media_roots, media_max, cx),
        MessageContent::Text(_)
        | MessageContent::RichMessage(_)
        | MessageContent::Game(_)
        | MessageContent::GroupCallInvitation { .. }
        | MessageContent::Call { .. }
        | MessageContent::ChatTtlChanged { .. }
        | MessageContent::ScreenshotTaken
        // Slice C2k: community service rows render no extra media.
        | MessageContent::ChatAddedToCommunity { .. }
        | MessageContent::ChatRemovedFromCommunity
        // Slice G9: the join-from-community service row renders no extra
        // media either (the name ships in the centered row text).
        | MessageContent::ChatJoinFromCommunity { .. } => None,
        MessageContent::Widget(_) => widget.map(|card| card.build(corners)),
        MessageContent::Unsupported { .. } => Some(
            div().id(("unsupported-update-card", message.id.0 as u64))
                .flex().flex_col().gap_2().p_3()
                .child(div().id(("unsupported-message-label", message.id.0 as u64))
                    .role(Role::Label)
                    .aria_label(tr(keys::Q_CHAT_QUILL_CANNOT_DISPLAY_THIS_MESSAGE))
                    .child(tr(keys::Q_CHAT_QUILL_CANNOT_DISPLAY_THIS_MESSAGE)))
                .child(Button::new(("unsupported-update", message.id.0 as u64))
                    .label(tr(keys::Q_CHAT_GET_LATEST_QUILL))
                    .on_click(cx.listener(|this, _, _, cx| this.open_link(quill::updater::RELEASES_URL, cx))))
                .into_any_element(),
        ),
    };
    // Self-destruct badge: counts down locally against `unix_ms_now()` on
    // the 1-second tick (`ensure_self_destruct_tick`); TDLib deletes the
    // row when the timer fires.
    let outgoing = message.is_outgoing;
    let self_destruct_badge = message.self_destruct_badge(unix_ms_now()).map(|label| {
        div()
            .id(("self-destruct-badge", message.id.0 as u64))
            .mt_1()
            .text_size(px(look.sizes.time))
            // Outgoing bubbles are accent-filled: inherit their text
            // color like the time footer instead of warning orange.
            .map(|this| {
                if outgoing {
                    this.opacity(0.8)
                } else {
                    this.text_color(warning_text())
                }
            })
            .child(label)
    });
    // Phase B4: auto-delete countdown chip (`message.auto_delete_in`,
    // schema 1.8.67 line 3148) — "🗑 59m left", decaying on the same
    // 1-second tick as the self-destruct badge.
    let auto_delete_chip = message.auto_delete_chip(unix_ms_now()).map(|label| {
        div()
            .id(("auto-delete-chip", message.id.0 as u64))
            .mt_1()
            .text_size(px(look.sizes.time))
            // Outgoing bubbles are accent-filled: inherit their text
            // color like the time footer instead of warning orange.
            .map(|this| {
                if outgoing {
                    this.opacity(0.8)
                } else {
                    this.text_color(warning_text())
                }
            })
            .child(label)
    });
    // A time footer exists and nothing renders after the body/caption: the
    // footer can share its last line instead of taking a row of its own.
    let fact_check = super::fact_check_block::fact_check_block(
        message,
        fact_check_expanded,
        revealed,
        &look,
        session,
        cx,
    );
    let tail_empty = parts.nothing_after(message, now_ms);
    let reserve_footer = match parts.corner {
        Some(host) => matches!(host, TimeHost::Text | TimeHost::Caption),
        None => tail_empty && message.date > 0 && !picture_row::ends_rtl(message),
    };
    // M2: ephemeral content replaces the regular content for rendering
    // (bot-built flows show the ephemeral variant to the current user).
    // A lone animated emoji or big custom emoji: stickers, not text.
    let emoji_block = super::super::animated_emoji::message_block(
        message,
        emoji_media.as_ref(),
        sticker_frame.as_ref(),
        &animated_emoji,
        files,
        media_roots,
        session,
        cx,
    );
    let text_body = match effective_content(&message.content, message.ephemeral.as_ref()) {
        MessageContent::Text(_) if emoji_block.is_some() => None,
        MessageContent::Text(text) => Some(message_text_block(
            (message.chat_id.0, message.id.0 as u64),
            text,
            files,
            downloading,
            media_roots,
            session
                .as_ref()
                .map(|s| &s.stickers.emoji.custom_emoji_stickers),
            &animated_emoji,
            revealed,
            // Settings → Appearance: message font size.
            look.font,
            session.is_none_or(|s| s.settings.media_prefs.big_emoji),
            reserve_footer.then_some(info_width),
            room,
            reveal,
            cx,
        )),
        // Slice bots-games: the game card is the message's primary
        // content (thumbnail/title/text/description + Play/Scores).
        MessageContent::Game(game) => Some(game_card(
            message.chat_id,
            message.id,
            game,
            session,
            files,
            downloading,
            media_roots,
            revealed,
            look.font,
            // The game card's padding and border.
            room.media(false) - look.sizes.whole_chrome(),
            cx,
        )),
        // `HistoryView::Call`: a card in an ordinary bubble.
        MessageContent::Call {
            is_video,
            discard_reason,
            duration,
        } => Some(call_card(
            message.id,
            message.is_outgoing,
            *is_video,
            discard_reason,
            *duration,
            message.date,
            super::super::calls::call_message_peer(session, message.chat_id).map(|(id, _)| id),
            room,
            cx,
        )),
        _ => None,
    };
    let text_body = match parts.corner {
        Some(TimeHost::Text) => text_body.map(|body| match corner_footer.take() {
            Some(footer) => time_corner::in_corner(body, footer),
            None => body,
        }),
        _ => text_body,
    };
    // MED4: caption element + position (`show_caption_above_media`,
    // schema 1.8.67 lines 6117/6128). Above → bubble body; below →
    // inside `extra` right after the media (the previous code always
    // rendered the caption above the media).
    let caption_above_el: Option<AnyElement>;
    let caption_below_el: Option<AnyElement>;
    let caption_reserved: bool;
    {
        let caption = Some(bubble_width::caption_parts(&message.content))
            .filter(|(caption, _)| !caption.is_empty());
        let below = !caption_above_media(&message.content);
        let el = caption.map(|(caption_text, caption_entities)| {
            rich_text_reserving(
                caption_text,
                caption_entities,
                (message.chat_id.0, message.id.0 as u64),
                true,
                revealed,
                // Settings → Appearance: caption follows the message font size.
                look.font,
                &super::super::message_text::custom_emoji_paths(
                    caption_entities,
                    session.map(|s| &s.stickers.emoji.custom_emoji_stickers),
                    files,
                    media_roots,
                ),
                &HashMap::new(),
                (below && reserve_footer).then_some(info_width),
                cx,
            )
        });
        caption_reserved = below && reserve_footer && el.is_some();
        if caption_above_media(&message.content) {
            caption_above_el = el;
            caption_below_el = None;
        } else {
            caption_above_el = None;
            caption_below_el = el;
        }
    }
    // A just-revealed spoiler: its cover fades out over the media.
    let cover_fade = super::super::spoiler_fx::media_cover(covered_content, reveal_key, revealed);
    let extra_media = match (extra_media, cover_fade) {
        (Some(media), Some(super::super::spoiler_fx::MediaCover::Fading(opacity))) => {
            // Built outside the animation layer: the cover fades under an
            // opacity the layer can't apply, so the slice draws its specks.
            let cover = super::super::anim_layer::with_layer(None, || {
                spoiler_cover(
                    message.id.0 as u64,
                    message.chat_id,
                    message.id,
                    covered_content,
                    files,
                    downloading,
                    (frame_w, frame_h),
                    corners,
                    upload.is_some(),
                    SpoilerCoverMode::Fading,
                    cx,
                )
            });
            Some(fading_spoiler(media, cover, opacity))
        }
        (media, _) => media,
    };
    let extra_media = extra_media.or(emoji_block);
    // Photo/GIF/video bubbles without a reply or forward header: the
    // picture sits on a thin inset and a caption gets its own padding.
    let media_led = (header_free || edge)
        && extra_media.is_some()
        && leads_with_media(effective_content(
            &message.content,
            message.ephemeral.as_ref(),
        ));
    let footer_overlay = media_led && time_on_picture;
    let beside_picture = px(look.sizes.beside_picture());
    let caption_below_el = match parts.corner {
        Some(TimeHost::Caption) => caption_below_el.map(|caption| match corner_footer.take() {
            Some(footer) => time_corner::in_corner(caption, footer),
            None => caption,
        }),
        _ => caption_below_el,
    };
    let off_the_picture = |caption: AnyElement| match media_led {
        true => div()
            .px(beside_picture)
            .py_1()
            .child(caption)
            .into_any_element(),
        false => caption,
    };
    let caption_above_el = caption_above_el.map(off_the_picture);
    let caption_below_el = caption_below_el.map(off_the_picture);
    let extra_media = match parts.corner {
        Some(TimeHost::File) => extra_media.map(|media| match corner_footer.take() {
            Some(footer) => time_corner::in_corner(media, footer),
            None => media,
        }),
        _ => extra_media,
    };
    // The picture's own pill, on it and not on the bubble, so what follows the
    // picture is left alone.
    let pill_footer = match parts.corner {
        Some(TimeHost::Picture) if extra_media.is_some() => corner_footer.take(),
        _ => None,
    };
    let footer_overlay = footer_overlay && parts.corner != Some(TimeHost::Picture);
    let extra_media = extra_media.map(|media| {
        crate::ui::forward_drag_source::media_block(session, message, media, media_led)
    });
    let extra_media = extra_media.map(|media| match chips_on_picture.zip(copies) {
        Some((chips, copies)) => super::around_picture::with_reactions_on(
            media,
            chips,
            copies,
            frame_w,
            parts.time_taken(message, &look, time, now_ms),
            !matches!(content, MessageContent::Photo(_)),
        ),
        None => media,
    });
    let carried = row_media::MediaTime {
        bubbleless,
        time_beside,
        overlay: footer_overlay,
        pill: pill_footer,
    };
    let extra_media =
        extra_media.map(|media| carried.on(media, message, content, &footer_meta, &look));
    let mut header = header;
    let extra_media = extra_media
        .map(|media| row_media::reply_beside(media, &mut header, message, content, &look, room));
    let extra_media_present = extra_media.is_some();
    let extra_is_empty =
        extra_media.is_none() && caption_below_el.is_none() && tail_empty && keyboard.is_none();
    #[allow(clippy::some_filter)]
    let extra = Some(
        div()
            .id(("bubble-extra", message.id.0 as u64))
            .test_support()
            .flex()
            .flex_col()
            .when_some(extra_media, |this, media| this.child(media))
            // MED4: caption below the media.
            .when_some(caption_below_el, |this, el| this.child(el))
            .when_some(fact_check, |this, block| this.child(block))
            .when_some(self_destruct_badge, |this, badge| {
                this.child(badge.when(media_led, |badge| badge.px(beside_picture)))
            })
            .when_some(auto_delete_chip, |this, chip| {
                this.child(chip.when(media_led, |chip| chip.px(beside_picture)))
            })
            .when_some(keyboard, |this, keyboard| this.child(keyboard))
            .when_some(chip_row, |this, chips| {
                this.child(chips.when(media_led && !bubbleless, |chips| {
                    super::reaction_chip_row::under_media(chips, &look.sizes)
                }))
            })
            .into_any_element(),
    )
    .filter(|_| !extra_is_empty);
    // kit Phase 4: the shared kit-shell chrome, built fresh per divergent
    // branch below (`MessageChrome` isn't `Clone` — it holds elements).
    // The text body reserved trailing footer space (mirrors the condition
    // in `message_text_block`: a link card below the text ends the bubble).
    let text_reserved = reserve_footer
        && matches!(
            effective_content(&message.content, message.ephemeral.as_ref()),
            MessageContent::Text(text)
                if !text.link_preview.as_ref().is_some_and(|preview| {
                    !preview.show_above_text && preview.has_card()
                })
        );
    // The leading picture / video / GIF decides the bubble's width; the
    // footer only widens it when the media is tiny.
    // A picture with the time on it is wide enough for it already.
    let under_picture = match time_on_picture || time_beside {
        true => px(0.),
        false => time.under_picture,
    };
    let media_width = (extra_media_present && !emoji_only)
        .then(|| {
            single_media_width(
                effective_content(&message.content, message.ephemeral.as_ref()),
                caption_w,
                media_max,
            )
        })
        .flatten()
        .map(|width| {
            let beside = parts.beside(time, &look.sizes, room.media(parts.leads_bubble()));
            media_content_width(width, under_picture, media_max, &look.sizes) + px(beside as f32)
        })
        // A widget is as wide as its card.
        .or_else(|| widget_width(content, room, header_free).filter(|_| extra_media_present));
    let max_width = bubble_width::message_width_limit(cx, content, &look);
    let mut avatar_link = avatar_link(&sender_avatar, message, cx);
    let mut sender_status = sender_status;
    // Where the content has taken the time, the bubble draws none of its own.
    let in_corner = parts.corner.is_some() && corner_footer.is_none();
    let mut chrome = |footer_inline: bool| {
        let mut chrome = message_chrome(
            sender.clone(),
            receipt,
            sender_avatar.clone(),
            message.date,
            message.pending(),
        );
        // A spacer (no link) keeps its slot: taking it would drop the gutter.
        if let Some(link) = avatar_link.take()
            && let Some(avatar) = chrome.avatar.take()
        {
            chrome.avatar = Some(link.wrap(avatar));
        }
        chrome.sender_status = sender_status.take();
        chrome.footer = match footer_overlay {
            true => message_footer_meta(&footer_meta.on_picture()),
            false => message_footer_meta(&footer_meta),
        };
        if has_chips || bubbleless || time_beside || in_corner {
            // The reaction row, the media or the content carries the time.
            chrome.footer = None;
        }
        chrome.footer_inline = footer_inline;
        chrome.footer_overlay = footer_overlay;
        if footer_overlay && chrome.footer.is_some() {
            let meta = footer_meta.mirrored();
            chrome.footer_rebuild = Some(std::rc::Rc::new(move || message_footer_meta(&meta)));
        }
        chrome.media_led = media_led;
        chrome.bubbleless = bubbleless;
        chrome.media_width = media_width;
        chrome.max_width = max_width;
        chrome.actions = corner_buttons.take();
        chrome.bottom_bar = reply_bar_el.take();
        chrome.below = buttons_below.take();
        chrome
    };
    // M2: `messageRichMessage` (schema 1.8.67, line 5143) renders its
    // `pageBlock*` list as a block stack; ephemeral content wins here too.
    let rich_body = match effective_content(&message.content, message.ephemeral.as_ref()) {
        MessageContent::RichMessage(rich) => Some(message_rich_block(
            (message.chat_id.0, message.id.0 as u64),
            message.chat_id,
            message.id,
            rich,
            revealed,
            session.is_some_and(|s| s.full_rich_loading(message.chat_id, message.id)),
            // Settings → Appearance: message font size.
            look.font,
            cx,
        )),
        _ => None,
    };
    if let Some(rich_body) = rich_body {
        return session_bubble_rich(
            message.chat_id,
            message.id.0 as u64,
            chrome(false),
            message.is_outgoing,
            rich_body,
            extra,
            header,
            // Settings → Appearance: font size + bubble/plain style.
            look,
            cx,
        );
    }
    if let Some(text_body) = text_body {
        return session_bubble_rich(
            message.chat_id,
            message.id.0 as u64,
            chrome(
                (text_reserved || matches!(content, MessageContent::Call { .. })) && extra_is_empty,
            ),
            message.is_outgoing,
            text_body,
            extra,
            header,
            // Settings → Appearance: font size + bubble/plain style.
            look,
            cx,
        );
    }
    // MED4: caption above the media → bubble body. Caption below the
    // media already rides inside `extra` (after the media), so it falls
    // through to the quoted fallback with an empty body.
    if let Some(caption_el) = caption_above_el {
        return session_bubble_rich(
            message.chat_id,
            message.id.0 as u64,
            chrome(false),
            message.is_outgoing,
            caption_el,
            extra,
            header,
            // Settings → Appearance: font size + bubble/plain style.
            look,
            cx,
        );
    }
    session_bubble_quoted(
        message.chat_id,
        message.id.0 as u64,
        chrome(caption_reserved),
        String::new(),
        message.is_outgoing,
        extra,
        header,
        // Settings → Appearance: font size + bubble/plain style.
        look,
        cx,
    )
}
