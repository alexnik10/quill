//! message history: loading, rows, albums, skeletons.
#![deny(clippy::indexing_slicing)]

use super::app::{PaneMode, QuillApp};
use super::bubble_header::{forward_header_line, reply_header_strip, via_bot_line};
use super::demo::{demo_file_json, demo_media_allowlist, demo_thumb_png_path};
use super::message_checklist::checklist_body;
use super::message_games::game_card;
use super::message_media::{
    ContactCardState, action_card, animation_attachment, audio_row, call_card, contact_row,
    dice_row, document_chip, location_row, photo_attachment, picture_file_attachment,
    sticker_attachment, upload_ui, venue_row, video_attachment, video_note_attachment,
    voice_note_row, with_upload,
};
use super::message_media::{
    DocOrigin, MediaCorners, fading_spoiler, leads_with_media, media_content_width,
    single_media_frame, single_media_width, spoiler_cover,
};
use super::message_payments::{
    inline_keyboard, invoice_body, payment_received_row, payment_success_row,
};
use super::message_poll::session_poll_body as poll_row;
use super::message_text::bubble_ink::{self, MetaInk};
use super::message_text::{
    FooterMeta, caption_above_media, message_chrome, message_footer_meta, message_rich_block,
    message_text_block, rich_text_reserving,
};
use super::pressable::PressableDiv;
use super::synthetic::{BubbleLook, session_bubble_quoted, session_bubble_rich};
use super::*;
use gpui_kit::component::button::*;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::FileId;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::local_path::sandboxed_display_path;
use quill::state::{HistoryMessage, OutboxReceiptView, Session, unix_ms_now};
use quill::style::{AlbumEdge, ReactionPlace, TimePlace};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{MessageContent, effective_content};
use quill::text::TextEntity;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
/// kit Phase 3: per-render shared inputs for message-history rows.
#[derive(Default)]
pub(super) struct HistoryShared {
    pub(super) media_roots: std::rc::Rc<[PathBuf]>,
}

pub(super) fn apply_ready_albums(session: &mut Session, sink: &Arc<MemorySink>, seq: &AtomicU64) {
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let wide = demo_file_json(71, &demo_thumb_png_path(), true);
    let left = demo_file_json(
        72,
        &demo_media_allowlist()
            .join("demo-gif-1.png")
            .to_string_lossy(),
        true,
    );
    let right = demo_file_json(
        73,
        &demo_media_allowlist()
            .join("demo-gif-2.png")
            .to_string_lossy(),
        true,
    );
    let own_photo = demo_file_json(74, &demo_thumb_png_path(), true);
    let own_clip = demo_file_json(
        75,
        &demo_media_allowlist()
            .join("demo-clip.mp4")
            .to_string_lossy(),
        true,
    );
    let own_thumb = demo_file_json(76, &demo_thumb_png_path(), true);
    let received_a = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":801,"chat_id":11,"is_outgoing":false,"date":1790632320,"media_album_id":"77001","content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{wide},"width":640,"height":200,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"has_spoiler":false,"is_secret":false}}}}}}"#
    );
    let received_b = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":802,"chat_id":11,"is_outgoing":false,"date":1790632320,"media_album_id":"77001","content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{left},"width":200,"height":200,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"has_spoiler":false,"is_secret":false}}}}}}"#
    );
    let received_c = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":803,"chat_id":11,"is_outgoing":false,"date":1790632320,"media_album_id":"77001","content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{right},"width":200,"height":220,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"From Ada","entities":[]}},"has_spoiler":false,"is_secret":false}}}}}}"#
    );
    let sent_photo = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":811,"chat_id":11,"is_outgoing":true,"date":1790632440,"media_album_id":"77002","content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{own_photo},"width":240,"height":200,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"has_spoiler":false,"is_secret":false}}}}}}"#
    );
    let sent_video = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":812,"chat_id":11,"is_outgoing":true,"date":1790632440,"media_album_id":"77002","content":{{"@type":"messageVideo","video":{{"@type":"video","duration":1,"width":320,"height":180,"file_name":"demo-clip.mp4","mime_type":"video/mp4","has_stickers":false,"supports_streaming":true,"minithumbnail":null,"thumbnail":{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":240,"height":140,"file":{own_thumb}}},"video":{own_clip}}},"alternative_videos":[],"storyboards":[],"cover":null,"start_timestamp":0,"caption":{{"@type":"formattedText","text":"Sent album","entities":[]}},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}}}}}"#
    );
    let drop_seed = r#"{"@type":"updateDeleteMessages","chat_id":11,"message_ids":[101,102,103],"is_permanent":true,"from_cache":false}"#;
    for json in [
        received_a,
        received_b,
        received_c,
        sent_photo,
        sent_video,
        drop_seed.to_string(),
    ] {
        if let Some(owned) = copy_and_parse(&json, seq, &dyn_sink) {
            session.apply(owned);
        }
    }
}

/// kit Phase 9: loading placeholders for the message history — a few
/// alternating kit `Skeleton` bubbles while the first history batch is
/// in flight.
pub(super) fn history_skeleton() -> impl IntoElement {
    div()
        .id("history-skeleton")
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .child(Skeleton::new().w(px(220.)).h(px(52.)).rounded_lg())
        .child(
            div()
                .flex()
                .justify_end()
                .child(Skeleton::new().w(px(180.)).h(px(40.)).rounded_lg()),
        )
        .child(
            Skeleton::new()
                .w(px(260.))
                .h(px(52.))
                .rounded_lg()
                .secondary(),
        )
        .child(
            div().flex().justify_end().child(
                Skeleton::new()
                    .w(px(140.))
                    .h(px(36.))
                    .rounded_lg()
                    .secondary(),
            ),
        )
}

/// A sender avatar's click target (tdesktop `Element::fromLink`): opens
/// the sender's profile. Built beside the row, wrapped around the kit
/// avatar by [`AvatarLink::wrap`].
struct AvatarLink {
    id: u64,
    on_click: Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
}

impl AvatarLink {}

/// Link for a row's avatar; `None` for spacers (rows continuing a sender
/// run), outgoing rows and senders TDLib did not name.
fn avatar_link(
    sender_avatar: &Option<SenderAvatar>,
    message: &HistoryMessage,
    cx: &mut Context<QuillApp>,
) -> Option<AvatarLink> {
    if sender_avatar.as_ref()?.name.is_empty() {
        return None;
    }
    let sender = message.sender?;
    Some(AvatarLink {
        id: message.id.0 as u64,
        on_click: Box::new(cx.listener(move |this, _, window, cx| {
            this.open_avatar_profile(sender, window, cx);
        })),
    })
}

pub(super) fn album_history_row(
    album_id: i64,
    messages: &[&HistoryMessage],
    files: &quill::state::FileMap,
    downloading: &quill::state::DownloadIntents,
    media_roots: &[PathBuf],
    // kit Phase 4: per-row chrome (sender header / outbox receipt /
    // avatar) computed at row-build time so the virtualized row doesn't
    // carry the chat.
    sender: Option<SenderLabel>,
    sender_status: Option<AnyElement>,
    receipt: OutboxReceiptView,
    sender_avatar: Option<SenderAvatar>,
    // "via @bot", "Forwarded from" and the reply quote (`row_header`).
    header: Option<AnyElement>,
    // Settings → Appearance: font size + bubble/plain style.
    look: BubbleLook,
    session: Option<&Session>,
    // Revealed spoilers: tiles keep their cover until clicked.
    revealed: &crate::ui::message_text::revealed::Revealed,
    corner: CornerActions,
    select: &AlbumSelect,
    reaction_art: &ReactionChipArt,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    let Some(first) = messages.first() else {
        return div().into_any_element();
    };
    let _bubble = bubble_ink::enter(&look, first.is_outgoing, cx);
    let sizes: Vec<(i32, i32)> = messages
        .iter()
        .map(|message| quill::album::album_pixel_size(&message.content))
        .collect();
    let layout = quill::album::layout_media_group(
        &sizes,
        quill::album::ALBUM_MAX_WIDTH,
        quill::album::ALBUM_MIN_WIDTH,
        quill::album::ALBUM_SPACING,
    );
    // A narrow history scales the mosaic down (`GroupedMedia::countCurrentSize`).
    // Under a header the mosaic sits inside the bubble's padding, and the
    // bubble keeps to `msgMaxWidth`.
    let room = bubble_width::BubbleRoom::of(&look, sender_avatar.is_some());
    // The style may have it fill the bubble there too.
    let to_edge = !look.plain && look.sizes.album_edge == AlbumEdge::ToEdge;
    let media_max = match header {
        None => room.media(true),
        Some(_) if to_edge => room.media(true),
        Some(_) if look.plain => room.media(false),
        Some(_) => room.media(false).min(room.padded()).max(1),
    };
    let album_has_caption = messages.iter().any(|message| match &message.content {
        MessageContent::Photo(photo) => !photo.caption.is_empty(),
        MessageContent::Video(video) => !video.caption.is_empty(),
        _ => false,
    });
    // The comments or replies bar of the album: on the first item that
    // has one (Telegram Desktop reads the group's first item).
    let reply_bar = messages
        .iter()
        .find_map(|message| row_reply_bar(message, session, media_roots, cx));
    // Without a caption, a header, a bar or a sender name the mosaic stands
    // on its own (`GroupedMedia::computeNeedBubble`; `quill::media_bubble`).
    let bubbleless = !look.plain
        && !quill::media_bubble::MediaSurroundings {
            caption: album_has_caption,
            header: header.is_some(),
            comments_bar: reply_bar.is_some(),
            sender_name: sender.is_some(),
            ..Default::default()
        }
        .needs_bubble();
    let footer_meta = row_footer_meta(first, receipt, session, files, media_roots, &look.sizes)
        .with_ink(MetaInk::of(&look, first.is_outgoing, cx));
    // Measured only where the style moves something around the mosaic.
    let time = around_picture::moved(&look.sizes)
        .then(|| bubble_width::time_width(cx, &footer_meta, first.is_outgoing, &look.sizes));
    let beside = time
        .filter(|_| bubbleless && first.date > 0)
        .and_then(|time| {
            around_picture::beside(time, &look.sizes, media_max, around_picture::LEAST_BESIDE)
        });
    let media_max = media_max - beside.unwrap_or(0);
    let layout = quill::album::scale_layout(&layout, media_max, quill::album::ALBUM_SPACING);
    let (box_w, box_h) = quill::album::layout_bounds(&layout);
    let mut mosaic = div()
        .id(("album", album_id as u64))
        .debug_selector(move || format!("album-mosaic-{album_id}"))
        .relative()
        .w(px(box_w as f32))
        .h(px(box_h as f32))
        .overflow_hidden();
    // Reactions sit under the mosaic, on the chat background when the
    // album has no bubble (`quill::media_bubble`).
    let owner = album_reactions_owner(messages);
    let time_on_mosaic = beside.is_none()
        && header.is_none()
        && (bubbleless || (!album_has_caption && reply_bar.is_none()));
    let taken = match time.filter(|_| time_on_mosaic) {
        Some(time) => time.drawn + px(crate::ui::synthetic::MEDIA_PILL_CHROME),
        None => px(0.),
    };
    let chips_on = look.sizes.media_reactions == ReactionPlace::OnPicture
        && owner.is_some_and(|owner| {
            let count = owner.reaction_chips().len() + 1;
            let frame = (px(box_w as f32), px(box_h as f32));
            around_picture::reactions_fit(count, frame, taken)
        });
    let copies = chips_on.then(ChipCopies::default);
    let chip_row = owner.and_then(|owner| {
        message_reactions_row(
            owner,
            if let Some(copies) = &copies {
                ChipPlace::OnPicture(copies)
            } else if bubbleless {
                ChipPlace::Outside
            } else {
                ChipPlace::InBubble(&footer_meta, (!look.plain).then(|| look.outgoing_fill()))
            },
            session,
            files,
            media_roots,
            reaction_art,
            cx,
        )
    });
    let (chips_on_mosaic, chip_row) = match chips_on {
        true => (chip_row, None),
        false => (None, chip_row),
    };
    let corner_base = if bubbleless {
        look.bare_corners(
            quill::chat_wide::has_right_layout(first.is_outgoing, look.wide),
            cx,
        )
    } else {
        MediaCorners::in_bubble(
            cx,
            first.is_outgoing,
            &look,
            header.is_none() || to_edge,
            sender.is_none() && header.is_none(),
            !album_has_caption && chip_row.is_none(),
        )
    };
    for (index, message) in messages.iter().enumerate() {
        let Some(part) = layout.get(index) else {
            continue;
        };
        let tile = album_tile(
            message,
            part,
            (box_w, box_h),
            corner_base,
            files,
            downloading,
            media_roots,
            0,
            super::forward_drag_source::drag_for_media(session, message),
            super::spoiler_fx::media_cover(
                &message.content,
                super::spoiler_fx::media_key(message.chat_id, message.id),
                revealed,
            ),
            Some(select.tile(message.id)),
            upload_ui(message, session),
            cx,
        );
        mosaic = mosaic.child(tile);
    }
    let caption = messages.iter().rev().find_map(|message| {
        let (text, entities) = match &message.content {
            MessageContent::Photo(photo) => (&photo.caption, &photo.caption_entities),
            MessageContent::Video(video) => (&video.caption, &video.caption_entities),
            _ => return None,
        };
        if text.is_empty() {
            None
        } else {
            Some((message.chat_id, message.id, text.clone(), entities.clone()))
        }
    });
    // Media-led like single photos: the mosaic sits on a thin inset and,
    // without a caption, the time rides on the picture.
    let has_caption = caption.is_some();
    let avatar_link = avatar_link(&sender_avatar, first, cx);
    let mut chrome = message_chrome(sender, receipt, sender_avatar, first.date, first.pending());
    if let Some(link) = avatar_link
        && let Some(avatar) = chrome.avatar.take()
    {
        chrome.avatar = Some(link.wrap(avatar));
    }
    chrome.sender_status = sender_status;
    chrome.media_led = header.is_none() || to_edge;
    chrome.bubbleless = bubbleless;
    chrome.media_width = Some(
        media_content_width(px(box_w as f32), px(0.), media_max, &look.sizes)
            + px(beside.unwrap_or(0) as f32),
    );
    chrome.footer_overlay = !has_caption
        && chip_row.is_none()
        && reply_bar.is_none()
        && header.is_none()
        && beside.is_none();
    // Bubble-less, the time stays on the picture with reactions under it;
    // in a bubble it moves to the reactions' line.
    let pill = (bubbleless && chip_row.is_some() && beside.is_none())
        .then(|| message_footer_meta(&footer_meta.on_picture()))
        .flatten()
        .map(|footer| {
            let meta = footer_meta.mirrored();
            crate::ui::synthetic::media_footer_pill(
                footer,
                Some(std::rc::Rc::new(move || message_footer_meta(&meta))),
            )
        });
    chrome.footer = if chip_row.is_some() || beside.is_some() {
        None
    } else if chrome.footer_overlay {
        message_footer_meta(&footer_meta.on_picture())
    } else {
        message_footer_meta(&footer_meta)
    };
    let mosaic = match chips_on_mosaic.zip(copies) {
        Some((chips, copies)) => around_picture::with_reactions_on(
            mosaic.into_any_element(),
            chips,
            copies,
            px(box_w as f32),
            taken,
            messages
                .iter()
                .any(|message| !matches!(message.content, MessageContent::Photo(_))),
        ),
        None => mosaic.into_any_element(),
    };
    let mosaic = match beside {
        Some(_) => around_picture::with_time_beside(
            mosaic,
            message_footer_meta(&footer_meta.on_picture()),
            quill::chat_wide::has_right_layout(first.is_outgoing, look.wide),
        ),
        None => div()
            .relative()
            .child(mosaic)
            .children(pill)
            .into_any_element(),
    };
    chrome.bottom_bar = reply_bar;
    chrome.actions = corner.mount(|| message_actions_button(first.chat_id, first.id, cx));
    let emoji: HashMap<i64, ImageSource> = HashMap::new();
    let layered: HashMap<i64, super::sticker_player::StickerView> = HashMap::new();
    let extra = div()
        .id(("album-extra", album_id as u64))
        .flex()
        .flex_col()
        .gap_1()
        .child(mosaic)
        .when_some(caption, |this, (chat_id, message_id, text, entities)| {
            // Same paragraph path as a single photo. A plain string is
            // GPUI's left-to-right layout, so a Hebrew caption reads
            // backwards.
            this.child(
                div()
                    .w(px(box_w as f32))
                    .px(px(look.sizes.beside_picture()))
                    .py_1()
                    .child(rich_text_reserving(
                        &text,
                        &entities,
                        (chat_id.0, message_id.0 as u64),
                        true,
                        revealed,
                        look.font,
                        &emoji,
                        &layered,
                        None,
                        cx,
                    )),
            )
        })
        .when_some(chip_row, |this, chips| {
            this.child(chips.when(!bubbleless, |chips| {
                reaction_chip_row::under_media(chips, &look.sizes)
            }))
        })
        .into_any_element();
    session_bubble_quoted(
        first.chat_id,
        album_id as u64,
        chrome,
        String::new(),
        first.is_outgoing,
        Some(extra),
        header,
        // Settings → Appearance: font size + bubble/plain style.
        look,
        cx,
    )
}

/// A round button shown beside a bubble on hover. It is built and turned
/// into an element here, so the row that holds it never keeps a `Button`
/// (7 KB per builder step in a debug build) in its own frame
/// (docs/decisions/main-thread-stack.md).
fn corner_button(
    id: String,
    icon: gpui_kit::assets::IconName,
    label: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    Button::new(id)
        .icon(icon)
        .xsmall()
        .rounded_full()
        .custom(
            ButtonCustomVariant::new(cx)
                .color(cx.theme().background.opacity(0.85))
                .foreground(cx.theme().foreground)
                .hover(cx.theme().background),
        )
        .tooltip(label)
        .accessibility_label(label)
        .on_click(on_click)
        .into_any_element()
}

/// The hover buttons beside a bubble: reply and react (Settings, "Reply
/// button on messages" and "Reaction button on messages"; tdesktop
/// `cornerReply` and `cornerReaction`), then the "…" button. Returns them
/// with the room they take.
fn message_corner_actions(
    chat_id: ChatId,
    message_id: MessageId,
    message: &HistoryMessage,
    session: Option<&Session>,
    // Built for screen readers alone: they keep a "React" button.
    tree_only: bool,
    cx: &mut Context<QuillApp>,
) -> (AnyElement, Pixels) {
    let more = message_actions_button(chat_id, message_id, cx);
    let fast_share =
        fast_share::facts(message, session).and_then(quill::corner_buttons::fast_share);
    let (reply, react) = quill::corner_buttons::visible(
        session.map(|s| {
            (
                s.settings.media_prefs.corner_reply,
                s.settings.media_prefs.corner_reaction,
            )
        }),
        !message.pending() && message.id.0 > 0,
        session.map_or(message.can_react(), |s| s.can_react_to(message)),
    );
    let summary = crate::ui::summary_ui::offers_summary(message, session);
    if !reply && !react && fast_share.is_none() && !summary {
        return (
            more,
            px(quill::corner_buttons::span(
                false, false, false, false, false,
            )),
        );
    }
    let mut row = div().relative().flex().items_center().gap_1();
    if summary {
        row = row.child(crate::ui::summary_ui::summary_button(
            chat_id, message_id, session, cx,
        ));
    }
    if let Some(what) = fast_share {
        row = row.child(fast_share::button(
            chat_id,
            message_id,
            message.pending(),
            what,
            cx,
        ));
    }
    if reply {
        row = row.child(corner_button(
            format!("message-reply-{}", message_id.0),
            gpui_kit::assets::IconName::Reply,
            tr(keys::Q_MEDIA_REPLY),
            cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.begin_reply_from_message(chat_id, message_id, window, cx);
            }),
            cx,
        ));
    }
    // Under the pointer the reaction button sits on the bubble's corner
    // instead (`hover_reaction`). A screen reader keeps "React" there all
    // the same: unseen, taking no room.
    if react {
        let button = corner_button(
            format!("message-react-{}", message_id.0),
            gpui_kit::assets::IconName::FaceSlightlySmilingPlus,
            tr(keys::Q_MEDIA_REACT_2),
            cx.listener(move |this, event: &ClickEvent, window, cx| {
                // The menu leads with the reaction strip.
                this.open_message_menu(
                    MessageMenuState {
                        chat_id,
                        message_id,
                        position: event.position(),
                    },
                    window,
                    cx,
                );
            }),
            cx,
        );
        row = if tree_only {
            row.child(button)
        } else {
            // A screen reader's Click is a mouse click at its middle, and
            // nothing unseen takes it: it lies over "…", which opens the
            // same menu.
            row.child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .invisible()
                    .child(button),
            )
        };
    }
    let span = quill::corner_buttons::span(
        summary,
        fast_share.is_some(),
        reply,
        react && tree_only,
        react,
    );
    (row.child(more).into_any_element(), px(span))
}

/// Round "…" button shown beside a bubble on hover; opens the message menu.
fn message_actions_button(
    chat_id: ChatId,
    message_id: MessageId,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    corner_button(
        format!("message-actions-{}", message_id.0),
        gpui_kit::assets::IconName::Ellipsis,
        tr(keys::Q_MEDIA_MESSAGE_ACTIONS),
        cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.open_message_menu(
                MessageMenuState {
                    chat_id,
                    message_id,
                    position: event.position(),
                },
                window,
                cx,
            );
        }),
        cx,
    )
}

/// A service message ("X joined", "pinned a message", timers, screenshots)
/// as a centered translucent pill, Telegram Desktop style
/// (`msgServicePadding`, semibold) and matching the day separators.
pub(super) fn service_pill(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    div().id(id).flex().justify_center().py_1().child(
        div()
            .max_w_full()
            .px_3()
            .py_0p5()
            .rounded_xl()
            .bg(cx.theme().secondary.opacity(0.85))
            .text_xs()
            .font_medium()
            .text_center()
            .text_color(cx.theme().secondary_foreground)
            .child(text.into()),
    )
}

/// The downloaded map tile of a place, if TDLib has produced one.
pub(in crate::ui) fn map_tile_path(
    session: Option<&Session>,
    location: &quill::telegram::envelope::GeoLocation,
    files: &quill::state::FileMap,
    media_roots: &[PathBuf],
) -> Option<PathBuf> {
    let file_id = session?.media.map_thumbs.file_id(location)?;
    files
        .get(&file_id)
        .and_then(|file| file.usable_path())
        .and_then(|path| sandboxed_display_path(path, media_roots))
}

impl QuillApp {}

mod around_picture;
pub(in crate::ui) mod bubble_width;
mod chip_copy;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "demo_chat_tests.rs"]
pub(in crate::ui) mod demo_chat;
pub(in crate::ui) mod picture_row;
mod reaction_chip_row;
mod reaction_copies_paint;
mod reaction_custom_play;
mod reaction_flight;
mod row_parts;
use row_parts::row_reply_bar;
pub(in crate::ui) use row_parts::{row_footer_meta, row_header};
mod row_hover;
pub(in crate::ui) use row_hover::{CornerActions, RowHover};
pub(in crate::ui) mod text_measure;
pub(in crate::ui) use reaction_chip_art::ReactionChipArt;
mod star_reaction;
pub(in crate::ui) use chip_copy::ChipCopies;
use reaction_chip_row::album_reactions_owner;
pub(in crate::ui) use reaction_chip_row::{ChipPlace, chip_box, message_reactions_row};
pub(crate) use reaction_flight::ReactionFlight;
pub(in crate::ui) use star_reaction::{StarBurst, star_chip_glyph, star_on_picture, star_picture};

/// Whether the round share button stands beside `message`'s bubble.
pub(in crate::ui) fn fast_share_shown(message: &HistoryMessage, session: &Session) -> bool {
    fast_share::facts(message, Some(session))
        .and_then(quill::corner_buttons::fast_share)
        .is_some()
}
pub(in crate::ui) use reaction_flight::{PressedCell, press_probe};
pub(crate) use reaction_stills::ReactionStills;
mod album_tile;
pub(in crate::ui) use album_tile::{AlbumSelect, album_tile};
mod community_rows;
mod fast_share;
mod file_album;
mod file_album_demo;
pub(in crate::ui) mod upload_demo;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod upload_tests;
pub(super) use file_album::{FileAlbum, file_album_history_row};
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod card_copy_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod card_lines_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod hover_reaction_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod menu_beside_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_around_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_burst_tests;
mod reaction_chip_art;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_chip_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_copies_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_flight_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_flight_window_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_focus_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_order_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_outline_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_photos_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_picture_tests;
mod reaction_stills;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod reaction_strip_tests;
mod reaction_userpics;
mod session_history_row;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod star_reaction_tests;
mod wrap;
#[allow(unused_imports)]
pub use session_history_row::*;
mod custom_emoji_chip_glyph;
mod fact_check_block;
mod load_older_action;
pub(in crate::ui) mod new_bot_thread;
pub(in crate::ui) mod sharing_request;
pub(in crate::ui) mod suggested_post_block;
#[allow(unused_imports)]
pub use custom_emoji_chip_glyph::*;
