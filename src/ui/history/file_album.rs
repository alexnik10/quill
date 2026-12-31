//! A file or audio album: its files stacked in one bubble, each with its
//! own caption under it (tdesktop `HistoryView::GroupedMedia` with
//! documents).

use super::*;

/// One file or audio album row. `seek_bars` holds each audio message's
/// seek bar, in `messages` order (`None` for a file).
pub(in crate::ui) struct FileAlbum<'a> {
    pub(in crate::ui) album_id: i64,
    pub(in crate::ui) messages: &'a [&'a HistoryMessage],
    pub(in crate::ui) seek_bars: Vec<Option<crate::ui::playback::SeekBarView>>,
    pub(in crate::ui) sender: Option<SenderLabel>,
    pub(in crate::ui) sender_status: Option<AnyElement>,
    pub(in crate::ui) receipt: OutboxReceiptView,
    pub(in crate::ui) sender_avatar: Option<SenderAvatar>,
    /// "via @bot", "Forwarded from" and the reply quote (`row_header`).
    pub(in crate::ui) header: Option<AnyElement>,
    pub(in crate::ui) look: BubbleLook,
    /// Each file is a tile of its own for selection (`album_select`).
    pub(in crate::ui) select: AlbumSelect,
    /// The animations of the album's reaction chips.
    pub(in crate::ui) reaction_art: ReactionChipArt,
}

pub(in crate::ui) fn file_album_history_row(
    album: FileAlbum,
    files: &quill::state::FileMap,
    downloading: &quill::state::DownloadIntents,
    media_roots: &[PathBuf],
    session: Option<&Session>,
    revealed: &crate::ui::message_text::revealed::Revealed,
    corner: CornerActions,
    can_preview: bool,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let FileAlbum {
        album_id,
        messages,
        seek_bars,
        sender,
        sender_status,
        receipt,
        sender_avatar,
        header,
        look,
        select,
        reaction_art,
    } = album;
    let Some(first) = messages.first() else {
        return div().into_any_element();
    };
    let _bubble = bubble_ink::enter(&look, first.is_outgoing, cx);
    let room = bubble_width::BubbleRoom::of(&look, sender_avatar.is_some());
    let mut stack = div()
        .id(("file-album", album_id as u64))
        .debug_selector(move || format!("file-album-{album_id}"))
        .flex()
        .flex_col()
        .gap_2();
    let emoji: HashMap<i64, ImageSource> = HashMap::new();
    let layered: HashMap<i64, super::sticker_player::StickerView> = HashMap::new();
    let footer_meta = row_footer_meta(first, receipt, session, files, media_roots, &look.sizes)
        .with_ink(MetaInk::of(&look, first.is_outgoing, cx));
    // With `message.time.place: in_corner` the last file or its caption takes
    // the time, unless the reactions carry it or the last caption reads right
    // to left.
    let time_room = (look.sizes.time_stand == quill::style::TimeStand::InCorner && first.date > 0)
        .then(|| {
            let reacted = album_reactions_owner(messages)
                .is_some_and(|owner| !owner.reaction_chips().is_empty());
            let rtl = messages
                .last()
                .is_some_and(|last| picture_row::ends_rtl(last));
            let time = bubble_width::time_width(cx, &footer_meta, first.is_outgoing, &look.sizes);
            time_corner::room_for(&look, room, time).filter(|_| !reacted && !rtl)
        })
        .flatten();
    let mut corner_footer = time_room.and_then(|_| message_footer_meta(&footer_meta));
    let total = messages.len();
    for (index, (message, seek_bar)) in messages.iter().zip(seek_bars.iter()).enumerate() {
        let last = index + 1 == total;
        let captioned = !bubble_width::caption_parts(&message.content).0.is_empty();
        let row_room = time_room.filter(|_| last && !captioned);
        let caption_room = time_room.filter(|_| last && captioned);
        let item_a11y =
            media_item_a11y(message, (total > 1).then_some((index + 1, total)), revealed);
        let row = match (&message.content, seek_bar) {
            (MessageContent::Document(doc), _) => Some(document_chip(
                message.id.0 as u64,
                doc,
                message.is_outgoing,
                files,
                downloading,
                session.map(|s| &s.media.folder_saves),
                media_roots,
                session
                    .filter(|s| s.media.downloads.is_user(doc.file_id.0))
                    .map(|s| s.media.downloads.is_paused(doc.file_id.0)),
                DocOrigin::Message(message.chat_id, message.id),
                room,
                can_preview
                    && !session.is_some_and(|s| s.chat_has_protected_content(message.chat_id)),
                upload_ui(message, session),
                row_room,
                Some(item_a11y),
                cx,
            )),
            (MessageContent::Audio(audio), Some(seek_bar)) => Some(audio_row(
                message,
                audio,
                files,
                downloading,
                media_roots,
                seek_bar,
                room,
                upload_ui(message, session),
                row_room,
                Some(item_a11y),
                cx,
            )),
            _ => None,
        };
        let Some(mut row) = row else {
            continue;
        };
        if row_room.is_some()
            && let Some(footer) = corner_footer.take()
        {
            row = time_corner::in_corner(row, footer);
        }
        let caption = match &message.content {
            MessageContent::Document(doc) => Some((&doc.caption, &doc.caption_entities)),
            MessageContent::Audio(audio) => Some((&audio.caption, &audio.caption_entities)),
            _ => None,
        }
        .filter(|(text, _)| !text.is_empty())
        .map(|(text, entities)| {
            rich_text_reserving(
                text,
                entities,
                (message.chat_id.0, message.id.0 as u64),
                true,
                revealed,
                look.font,
                &emoji,
                &layered,
                caption_room.map(|room| room.width),
                cx,
            )
        });
        let caption = match caption {
            Some(caption) if caption_room.is_some() => Some(match corner_footer.take() {
                Some(footer) => time_corner::in_corner(caption, footer),
                None => caption,
            }),
            caption => caption,
        };
        let id = message.id.0;
        let tile = select.tile(message.id);
        let ground = if message.is_outgoing && !look.plain {
            crate::ui::select_check::Ground::Accent
        } else {
            crate::ui::select_check::Ground::Surface
        };
        stack = stack.child(
            div()
                .debug_selector(move || format!("file-album-item-{id}"))
                .relative()
                .rounded_md()
                // A file picked on its own is washed in the selection
                // colour (tdesktop's grouped document `fillSelected`).
                .children(crate::ui::select_check::picked_file(tile.mark, ground, cx))
                .children(
                    crate::ui::select_check::corner_check(tile.mark, ground, cx)
                        .map(|check| div().absolute().top(px(4.)).right(px(4.)).child(check)),
                )
                .child(tile.hits.probe(message.id))
                .flex()
                .flex_col()
                .gap_1()
                .child(row)
                .children(caption.map(|caption| {
                    div()
                        .debug_selector(move || format!("file-album-caption-{id}"))
                        .child(caption)
                })),
        );
    }
    let avatar_link = avatar_link(&sender_avatar, first, cx);
    let mut chrome = message_chrome(sender, receipt, sender_avatar, first.date, first.pending());
    if let Some(link) = avatar_link
        && let Some(avatar) = chrome.avatar.take()
    {
        chrome.avatar = Some(link.wrap(avatar));
    }
    chrome.sender_status = sender_status;
    // Reactions close the bubble and carry its time.
    chrome.footer = match time_room.is_some() && corner_footer.is_none() {
        true => None,
        false => message_footer_meta(&footer_meta),
    };
    let chip_row = album_reactions_owner(messages).and_then(|owner| {
        message_reactions_row(
            owner,
            ChipPlace::InBubble(&footer_meta, (!look.plain).then(|| look.outgoing_fill())),
            session,
            files,
            media_roots,
            &reaction_art,
            cx,
        )
    });
    if chip_row.is_some() {
        chrome.footer = None;
    }
    let stack = stack.children(chip_row);
    chrome.bottom_bar = messages
        .iter()
        .find_map(|message| row_reply_bar(message, session, media_roots, cx));
    chrome.actions = corner.mount(|| album_corner_actions(first, messages, session, cx));
    session_bubble_quoted(
        first.chat_id,
        album_id as u64,
        chrome,
        String::new(),
        first.is_outgoing,
        Some(stack.into_any_element()),
        header,
        look,
        cx,
    )
}
