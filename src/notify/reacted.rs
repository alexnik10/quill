//! What a reaction notification says was reacted to (Telegram Desktop
//! `Manager::ComposeReactionNotification`, the `lng_reaction_*` phrases).
use crate::lang::{keys, tr_with};
use crate::rich::RichBlock;
use crate::telegram::envelope::{MessageContent, PollType};
use crate::text::{TextEntity, TextEntityKind};

/// Telegram Desktop's stand-in for each character under a spoiler
/// (`TextWithPermanentSpoiler`).
const SPOILER_MASK: char = '\u{259A}';

/// The reacted message, as far as its notification names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReactedTo {
    /// Text, or any message with no phrase of its own: quoted.
    Quoted(String),
    Photo,
    Video,
    VideoMessage,
    Gif,
    VoiceMessage,
    File,
    Sticker(String),
    Contact(String),
    Location,
    Poll(String),
    Quiz(String),
    Game,
    Invoice,
    /// Not known, or not to be shown: "to your message".
    Message,
}

fn masked(text: &str, entities: &[TextEntity]) -> String {
    text.char_indices()
        .map(|(at, ch)| {
            let hidden = entities.iter().any(|entity| {
                entity.kind == TextEntityKind::Spoiler
                    && (entity.utf8_start..entity.utf8_end).contains(&at)
            });
            if hidden { SPOILER_MASK } else { ch }
        })
        .take(80)
        .collect()
}

/// [`MessageContent::preview`] with what is under a spoiler masked: the OS
/// keeps a notification on screen and in its history.
pub fn masked_preview(content: &MessageContent) -> String {
    let styled: Option<(&str, &[TextEntity])> = match content {
        MessageContent::Text(text) => Some((&text.text, &text.entities)),
        MessageContent::Photo(media) => Some((&media.caption, &media.caption_entities)),
        MessageContent::Document(media) => Some((&media.caption, &media.caption_entities)),
        MessageContent::Animation(media) => Some((&media.caption, &media.caption_entities)),
        MessageContent::Video(media) => Some((&media.caption, &media.caption_entities)),
        MessageContent::VoiceNote(media) => Some((&media.caption, &media.caption_entities)),
        MessageContent::Audio(media) => Some((&media.caption, &media.caption_entities)),
        // The block `preview` quotes: the first with any text.
        MessageContent::RichMessage(rich) => rich
            .blocks
            .iter()
            .find(|block| block.preview_text().is_some())
            .and_then(|block| match block {
                RichBlock::Paragraph { text, entities, .. }
                | RichBlock::Heading { text, entities, .. } => {
                    Some((text.as_str(), entities.as_slice()))
                }
                RichBlock::Collapsible {
                    header,
                    header_entities,
                    ..
                } => Some((header.as_str(), header_entities.as_slice())),
                _ => None,
            }),
        _ => None,
    };
    match styled {
        Some((text, entities)) if !text.is_empty() => masked(text, entities),
        _ => content.preview(),
    }
}

pub fn reacted_to(content: &MessageContent) -> ReactedTo {
    match content {
        MessageContent::Text(_) => ReactedTo::Quoted(masked_preview(content)),
        MessageContent::Photo(_) => ReactedTo::Photo,
        MessageContent::Video(_) => ReactedTo::Video,
        MessageContent::VideoNote(_) => ReactedTo::VideoMessage,
        MessageContent::Animation(_) => ReactedTo::Gif,
        MessageContent::VoiceNote(_) => ReactedTo::VoiceMessage,
        MessageContent::Audio(_) | MessageContent::Document(_) => ReactedTo::File,
        MessageContent::Sticker(sticker) => ReactedTo::Sticker(sticker.emoji.clone()),
        MessageContent::Contact(contact) => ReactedTo::Contact(contact.display_name()),
        MessageContent::Location(_) | MessageContent::Venue(_) => ReactedTo::Location,
        MessageContent::Poll(poll) => {
            let title = poll.poll.question.chars().take(80).collect();
            match poll.poll.poll_type {
                PollType::Quiz { .. } => ReactedTo::Quiz(title),
                _ => ReactedTo::Poll(title),
            }
        }
        MessageContent::Game(_) => ReactedTo::Game,
        MessageContent::Invoice(_) => ReactedTo::Invoice,
        MessageContent::Dice(_) | MessageContent::Checklist(_) | MessageContent::RichMessage(_) => {
            ReactedTo::Quoted(masked_preview(content))
        }
        _ => ReactedTo::Message,
    }
}

/// "\u{2764} to your photo", with `emoji` the reaction's (a custom emoji's
/// plain one).
pub fn reaction_phrase(emoji: &str, what: &ReactedTo) -> String {
    let (key, tag) = match what {
        ReactedTo::Quoted(text) if !text.trim().is_empty() => {
            (keys::REACTION_TEXT, Some(("text", text.as_str())))
        }
        ReactedTo::Quoted(_) | ReactedTo::Message => (keys::REACTION_NOTEXT, None),
        ReactedTo::Photo => (keys::REACTION_PHOTO, None),
        ReactedTo::Video => (keys::REACTION_VIDEO, None),
        ReactedTo::VideoMessage => (keys::REACTION_VIDEO_MESSAGE, None),
        ReactedTo::Gif => (keys::REACTION_GIF, None),
        ReactedTo::VoiceMessage => (keys::REACTION_VOICE_MESSAGE, None),
        ReactedTo::File => (keys::REACTION_DOCUMENT, None),
        ReactedTo::Sticker(sticker) => (keys::REACTION_STICKER, Some(("emoji", sticker.as_str()))),
        ReactedTo::Contact(name) => (keys::REACTION_CONTACT, Some(("name", name.as_str()))),
        ReactedTo::Location => (keys::REACTION_LOCATION, None),
        ReactedTo::Poll(title) => (keys::REACTION_POLL, Some(("title", title.as_str()))),
        ReactedTo::Quiz(title) => (keys::REACTION_QUIZ, Some(("title", title.as_str()))),
        ReactedTo::Game => (keys::REACTION_GAME, None),
        ReactedTo::Invoice => (keys::REACTION_INVOICE, None),
    };
    match tag {
        Some(tag) => tr_with(key, &[("reaction", emoji), tag]),
        None => tr_with(key, &[("reaction", emoji)]),
    }
}
