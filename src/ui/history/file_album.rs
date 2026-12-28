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
    let room = bubble_width::BubbleRoom::of(&look, sender_avatar.is_some());
    let mut stack = div()
        .id(("file-album", album_id as u64))
        .debug_selector(move || format!("file-album-{album_id}"))
        .flex()
        .flex_col()
        .gap_2();
    let emoji: HashMap<i64, ImageSource> = HashMap::new();
    let layered: HashMap<i64, super::sticker_player::StickerView> = HashMap::new();
    for (message, seek_bar) in messages.iter().zip(seek_bars.iter()) {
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
                cx,
            )),
            _ => None,
        };
        let Some(row) = row else {
            continue;
        };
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
                None,
                cx,
            )
        });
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
    let footer_meta = row_footer_meta(first, receipt, session, files, media_roots, &look.sizes);
    chrome.footer = message_footer_meta(&footer_meta);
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
    chrome.actions = corner.mount(|| message_actions_button(first.chat_id, first.id, cx));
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
