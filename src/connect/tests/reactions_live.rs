//! B11: live sticker and reaction updates, quick reaction, reactor tabs,
//! keyword emoji search and greeting stickers (recorded TDLib JSON).
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, FileId, MessageId};
use crate::platform::MemorySecretStore;
use crate::state::StickersPurpose;
use crate::state::{Audience, ReactionChoice, RequestPurpose, StickerTab};
use crate::telegram::client::copy_and_parse;
use crate::telegram::envelope::ReactionType;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

type Recorder = Arc<RecordingSender>;

fn driver() -> (
    ConnectDriver<Recorder>,
    Recorder,
    Arc<dyn DiagnosticSink>,
    AtomicU64,
) {
    let store = MemorySecretStore::new();
    let (_dir, prepared) = prepared_tmp(&store);
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let driver = ready_driver(&recorder, prepared, &sink, &seq);
    (driver, recorder, sink, seq)
}

fn feed(
    driver: &mut ConnectDriver<Recorder>,
    seq: &AtomicU64,
    sink: &Arc<dyn DiagnosticSink>,
    json: &str,
) {
    driver
        .ingest(copy_and_parse(json, seq, sink).unwrap())
        .unwrap();
}

fn count(recorder: &RecordingSender, type_name: &str) -> usize {
    recorder
        .snapshot()
        .iter()
        .filter(|json| serde_json::from_str::<Value>(json).is_ok_and(|v| v["@type"] == type_name))
        .count()
}

fn sticker(file: i32) -> crate::telegram::envelope::StickerItem {
    crate::telegram::envelope::StickerItem {
        custom_emoji_id: None,
        id: i64::from(file),
        set_id: 1,
        emoji: String::new(),
        width: 512,
        height: 512,
        format: crate::telegram::envelope::StickerFormat::Webp,
        file_id: FileId(file),
        thumb_file_id: None,
        thumb_width: 0,
        thumb_height: 0,
        premium: None,
    }
}

#[test]
fn other_device_changes_refetch_the_loaded_lists() {
    let (mut driver, recorder, sink, seq) = driver();
    // Nothing loaded and no panel open: updates fetch nothing.
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateRecentStickers","is_attached":false,"sticker_ids":[1]}"#,
    );
    assert_eq!(count(&recorder, "getRecentStickers"), 0);

    driver.session.stickers.stickers.recent = vec![sticker(1)];
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateRecentStickers","is_attached":false,"sticker_ids":[1,2]}"#,
    );
    assert_eq!(count(&recorder, "getRecentStickers"), 1);
    // Attached-sticker recents are not shown in the panel.
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateRecentStickers","is_attached":true,"sticker_ids":[]}"#,
    );
    assert_eq!(count(&recorder, "getRecentStickers"), 1);

    driver.session.stickers.stickers.favorites = vec![sticker(3)];
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateFavoriteStickers","sticker_ids":[3,4]}"#,
    );
    assert_eq!(count(&recorder, "getFavoriteStickers"), 1);

    // Trending refetches only while its tab is showing.
    let regular = r#"{"@type":"updateTrendingStickerSets","sticker_type":{"@type":"stickerTypeRegular"},"sticker_sets":{"@type":"trendingStickerSets","total_count":0,"sets":[],"is_premium":false}}"#;
    feed(&mut driver, &seq, &sink, regular);
    assert_eq!(count(&recorder, "getTrendingStickerSets"), 0);
    driver.session.stickers.stickers.open = true;
    driver.session.stickers.stickers.tab = StickerTab::Trending;
    feed(&mut driver, &seq, &sink, regular);
    assert_eq!(count(&recorder, "getTrendingStickerSets"), 1);
}

#[test]
fn default_reaction_is_kept_and_set() {
    let (mut driver, recorder, sink, seq) = driver();
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateDefaultReactionType","reaction_type":{"@type":"reactionTypeEmoji","emoji":"❤"}}"#,
    );
    assert_eq!(
        driver.session.stickers.default_reaction,
        Some(ReactionChoice::Emoji("❤".into()))
    );
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateActiveEmojiReactions","emojis":["👍","❤"]}"#,
    );
    assert_eq!(driver.session.stickers.active_reactions, vec!["👍", "❤"]);

    let request = driver
        .set_default_reaction(&ReactionChoice::Emoji("🔥".into()))
        .unwrap();
    let sent = sent_request(&recorder, "setDefaultReactionType");
    assert_eq!(sent["reaction_type"]["emoji"], "🔥");
    assert_eq!(
        driver.session.stickers.default_reaction,
        Some(ReactionChoice::Emoji("🔥".into()))
    );
    // TDLib refuses it: the choice shown goes back to the one before.
    feed(
        &mut driver,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"REACTION_INVALID"}}"#,
            request.0
        ),
    );
    assert_eq!(
        driver.session.stickers.default_reaction,
        Some(ReactionChoice::Emoji("❤".into()))
    );
}

#[test]
fn picker_options_are_refetched_when_reactions_change() {
    let (mut driver, recorder, sink, seq) = driver();
    let chat = ChatId(11);
    let message = MessageId(101);
    driver.session.stickers.message_reaction_options.set(
        chat,
        message,
        crate::state::MessageReactionsState::Ready(crate::state::MessageReactionOptions {
            chat_id: chat,
            message_id: message,
            top: vec![ReactionChoice::Emoji("👍".into())],
            recent: Vec::new(),
            popular: Vec::new(),
            allow_custom_emoji: false,
            premium_locked: Vec::new(),
            paid_offered: false,
        }),
    );
    // Another chat's change leaves the options alone.
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateChatAvailableReactions","chat_id":99,"available_reactions":{"@type":"chatAvailableReactionsAll","max_reaction_count":1}}"#,
    );
    assert_eq!(count(&recorder, "getMessageAvailableReactions"), 0);
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateChatAvailableReactions","chat_id":11,"available_reactions":{"@type":"chatAvailableReactionsAll","max_reaction_count":1}}"#,
    );
    let sent = sent_request(&recorder, "getMessageAvailableReactions");
    assert_eq!(sent["message_id"], 101);
    assert!(
        driver
            .session
            .stickers
            .message_reaction_options
            .is_loading_for(chat, message)
    );
}

#[test]
fn reactor_tabs_page_per_reaction() {
    let (mut driver, recorder, sink, seq) = driver();
    let chat = ChatId(11);
    let message = MessageId(101);
    driver.session.begin_message_audience(chat, message);
    let heart = ReactionType::emoji("❤");
    driver
        .fetch_reactors_tab(chat, message, Some(&heart), false)
        .unwrap();
    let sent = sent_request(&recorder, "getMessageAddedReactions");
    assert_eq!(sent["reaction_type"]["emoji"], "❤");
    assert_eq!(sent["offset"], "");
    // Asking again while loading sends nothing.
    driver
        .fetch_reactors_tab(chat, message, Some(&heart), false)
        .unwrap();
    assert_eq!(count(&recorder, "getMessageAddedReactions"), 1);

    let page = |offset: &str, extra: &str| {
        format!(
            r#"{{"@type":"addedReactions","total_count":3,"reactions":[{{"@type":"addedReaction","type":{{"@type":"reactionTypeEmoji","emoji":"❤"}},"sender_id":{{"@type":"messageSenderUser","user_id":7}},"is_outgoing":false,"date":5}}],"next_offset":"{offset}","@extra":"{extra}"}}"#
        )
    };
    feed(
        &mut driver,
        &seq,
        &sink,
        &page("o1", sent["@extra"].as_str().unwrap()),
    );
    let key = crate::state::reaction_filter_key(&heart);
    let audience = driver.session.messages.message_audience.as_ref().unwrap();
    assert_eq!(audience.filtered[&key].ready().unwrap().reactions.len(), 1);

    // The next page appends and carries the new offset.
    driver
        .fetch_reactors_tab(chat, message, Some(&heart), true)
        .unwrap();
    let more = sent_request(&recorder, "getMessageAddedReactions");
    assert_eq!(more["offset"], "o1");
    feed(
        &mut driver,
        &seq,
        &sink,
        &page("", more["@extra"].as_str().unwrap()),
    );
    let audience = driver.session.messages.message_audience.as_ref().unwrap();
    let ready = audience.filtered[&key].ready().unwrap();
    assert_eq!(ready.reactions.len(), 2);
    assert!(ready.next_offset.is_empty());
    assert!(!audience.filtered[&key].is_paging());
    assert!(matches!(audience.reactions, Audience::NotAsked));
    // Nothing more to load.
    driver
        .fetch_reactors_tab(chat, message, Some(&heart), true)
        .unwrap();
    assert_eq!(count(&recorder, "getMessageAddedReactions"), 2);
}

#[test]
fn removing_a_recent_sticker_drops_it_at_once() {
    let (mut driver, recorder, _sink, _seq) = driver();
    driver.session.stickers.stickers.recent = vec![sticker(1), sticker(2)];
    driver.remove_recent_sticker(FileId(1)).unwrap();
    let sent = sent_request(&recorder, "removeRecentSticker");
    assert_eq!(sent["sticker"]["id"], 1);
    assert_eq!(sent["is_attached"], false);
    assert_eq!(driver.session.stickers.stickers.recent.len(), 1);
    assert!(driver.remove_recent_sticker(FileId(0)).is_err());
}

#[test]
fn keyword_emoji_search_uses_the_typed_language() {
    let (mut driver, recorder, sink, seq) = driver();
    driver.search_keyword_emojis("огонь").unwrap();
    let sent = sent_request(&recorder, "getKeywordEmojis");
    assert_eq!(sent["text"], "огонь");
    let codes: Vec<&str> = sent["input_language_codes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(&codes[..2], ["ru", "uk"]);
    assert!(codes.contains(&"en"));
    let body = format!(
        r#"{{"@type":"emojis","emojis":["🔥"],"@extra":"{}"}}"#,
        sent["@extra"].as_str().unwrap()
    );
    feed(&mut driver, &seq, &sink, &body);
    assert_eq!(
        driver
            .session
            .stickers
            .emoji
            .keyword_emojis
            .for_query("огонь"),
        ["🔥".to_string()]
    );
    assert!(
        driver
            .session
            .stickers
            .emoji
            .keyword_emojis
            .for_query("fire")
            .is_empty(),
        "another query's list is none of its own"
    );
    // A cleared query forgets the matches.
    driver.search_keyword_emojis("").unwrap();
    assert!(
        driver
            .session
            .stickers
            .emoji
            .keyword_emojis
            .for_query("")
            .is_empty()
    );
}

#[test]
fn a_refused_greeting_request_fails_and_is_not_asked_again() {
    let (mut driver, recorder, sink, seq) = driver();
    driver.fetch_greeting_stickers().unwrap();
    assert!(driver.session.stickers.stickers.greeting.is_loading());
    let sent = sent_request(&recorder, "getGreetingStickers");
    let body = format!(
        r#"{{"@type":"error","code":500,"message":"INTERNAL","@extra":"{}"}}"#,
        sent["@extra"].as_str().unwrap()
    );
    feed(&mut driver, &seq, &sink, &body);
    assert!(!driver.session.stickers.stickers.greeting.is_loading());
    assert!(driver.session.stickers.stickers.greeting.error().is_some());
    // The next frame does not ask again.
    driver.fetch_greeting_stickers().unwrap();
    assert_eq!(count(&recorder, "getGreetingStickers"), 1);
}

#[test]
fn greeting_and_attached_stickers_load() {
    let (mut driver, recorder, sink, seq) = driver();
    driver.fetch_greeting_stickers().unwrap();
    // Asked once per session, whatever the answer.
    driver.fetch_greeting_stickers().unwrap();
    assert_eq!(count(&recorder, "getGreetingStickers"), 1);
    let sent = sent_request(&recorder, "getGreetingStickers");
    let body = format!(
        r#"{{"@type":"stickers","stickers":[{{"@type":"sticker","id":"9","set_id":"5","width":512,"height":512,"emoji":"👋","format":{{"@type":"stickerFormatWebp"}},"full_type":{{"@type":"stickerFullTypeRegular","premium_animation":null}},"thumbnail":null,"sticker":null}}],"@extra":"{}"}}"#,
        sent["@extra"].as_str().unwrap()
    );
    feed(&mut driver, &seq, &sink, &body);
    assert_eq!(
        driver
            .session
            .stickers
            .stickers
            .greeting
            .data()
            .map(Vec::len),
        Some(1)
    );

    driver.fetch_attached_sticker_sets(FileId(42)).unwrap();
    let sent = sent_request(&recorder, "getAttachedStickerSets");
    assert_eq!(sent["file_id"], 42);
    let body = format!(
        r#"{{"@type":"stickerSets","total_count":1,"sets":[{{"@type":"stickerSetInfo","id":"77","title":"Fun","name":"fun","size":2}}],"@extra":"{}"}}"#,
        sent["@extra"].as_str().unwrap()
    );
    feed(&mut driver, &seq, &sink, &body);
    // The first attached set opens in the sticker set dialog.
    assert_eq!(sent_request(&recorder, "getStickerSet")["set_id"], "77");
    assert!(
        driver
            .session
            .requests
            .has_purpose(RequestPurpose::Stickers(StickersPurpose::ViewStickerSet {
                set_id: 77
            }))
    );
}

#[test]
fn a_shown_reaction_asks_for_its_stickers_once() {
    let (mut driver, recorder, sink, seq) = driver();
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":7}}}"#,
    );
    driver.session.open_chat(ChatId(7));
    let message = |id: i64, emoji: &str| {
        format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":7,"is_outgoing":false,"date":1,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"hi","entities":[]}}}},"interaction_info":{{"@type":"messageInteractionInfo","reactions":{{"@type":"messageReactions","reactions":[{{"@type":"messageReaction","type":{{"@type":"reactionTypeEmoji","emoji":"{emoji}"}},"total_count":1,"is_chosen":false,"recent_sender_ids":[]}}],"are_tags":false,"paid_reactors":[],"can_get_added_reactions":false}}}}}}}}"#
        )
    };
    feed(&mut driver, &seq, &sink, &message(1, "✍"));
    feed(&mut driver, &seq, &sink, &message(2, "✍"));
    assert_eq!(count(&recorder, "getEmojiReaction"), 1);
    let sent = sent_request(&recorder, "getEmojiReaction");
    assert_eq!(sent["emoji"], "✍");
    feed(
        &mut driver,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"emojiReaction","@extra":{},"emoji":"✍","center_animation":{{"@type":"sticker","id":"5","set_id":"0","width":512,"height":512,"emoji":"✍","format":{{"@type":"stickerFormatTgs"}},"full_type":{{"@type":"stickerFullTypeRegular"}},"sticker":{{"@type":"file","id":90,"size":1,"local":{{"@type":"localFile","path":"","can_be_downloaded":true}},"remote":{{"@type":"remoteFile","id":"r"}}}}}}}}"#,
            sent["@extra"]
        ),
    );
    let stickers = driver
        .session
        .stickers
        .reaction_art
        .stickers("✍")
        .expect("stored");
    assert_eq!(
        stickers.center.as_ref().map(|s| s.file_id),
        Some(FileId(90))
    );
    assert!(
        driver.session.file(FileId(90)).is_some(),
        "its file is known"
    );

    // A refused emoji is not asked for again with every update.
    feed(&mut driver, &seq, &sink, &message(3, "🔥"));
    let refused = recorder
        .snapshot()
        .iter()
        .filter_map(|json| serde_json::from_str::<Value>(json).ok())
        .find(|v| v["@type"] == "getEmojiReaction" && v["emoji"] == "🔥")
        .expect("asked");
    feed(
        &mut driver,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","@extra":{},"code":400,"message":"nope"}}"#,
            refused["@extra"]
        ),
    );
    feed(&mut driver, &seq, &sink, &message(4, "🔥"));
    assert_eq!(count(&recorder, "getEmojiReaction"), 2);

    // The reaction list arrives: asked once more, and only once.
    let list = r#"{"@type":"updateActiveEmojiReactions","emojis":["🔥","✍"]}"#;
    feed(&mut driver, &seq, &sink, list);
    assert_eq!(count(&recorder, "getEmojiReaction"), 3);
    feed(&mut driver, &seq, &sink, &message(5, "🔥"));
    assert_eq!(count(&recorder, "getEmojiReaction"), 3);
}

#[test]
fn a_shown_custom_reaction_asks_for_the_effects_once() {
    let (mut driver, recorder, sink, seq) = driver();
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":7}}}"#,
    );
    driver.session.open_chat(ChatId(7));
    let message = |id: i64| {
        format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":7,"is_outgoing":false,"date":1,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"hi","entities":[]}}}},"interaction_info":{{"@type":"messageInteractionInfo","reactions":{{"@type":"messageReactions","reactions":[{{"@type":"messageReaction","type":{{"@type":"reactionTypeCustomEmoji","custom_emoji_id":"55"}},"total_count":1,"is_chosen":false,"recent_sender_ids":[]}}],"are_tags":false,"paid_reactors":[],"can_get_added_reactions":false}}}}}}}}"#
        )
    };
    feed(&mut driver, &seq, &sink, &message(1));
    feed(&mut driver, &seq, &sink, &message(2));
    assert_eq!(count(&recorder, "getCustomEmojiReactionAnimations"), 1);
    let sent = sent_request(&recorder, "getCustomEmojiReactionAnimations");
    feed(
        &mut driver,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stickers","@extra":{},"stickers":[{{"@type":"sticker","id":"5","set_id":"0","width":512,"height":512,"emoji":"⭐","format":{{"@type":"stickerFormatTgs"}},"full_type":{{"@type":"stickerFullTypeRegular"}},"sticker":{{"@type":"file","id":90,"size":1,"local":{{"@type":"localFile","path":"","can_be_downloaded":true}},"remote":{{"@type":"remoteFile","id":"r"}}}}}}]}}"#,
            sent["@extra"]
        ),
    );
    let effects = driver.session.stickers.reaction_art.generic();
    assert_eq!(effects.first().map(|s| s.file_id), Some(FileId(90)));
    assert!(
        driver.session.file(FileId(90)).is_some(),
        "its file is known"
    );
}

/// A chat with one custom emoji reaction, its generic effects (file 90,
/// not here yet) answered; how often that file was asked for.
fn effect_downloads(effects_on: bool) -> usize {
    crate::power_saving::isolate_for_tests();
    let off = crate::power_saving::Flag::ChatEffects.bit();
    crate::power_saving::set(if effects_on { 0 } else { off });
    let (mut driver, recorder, sink, seq) = driver();
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":7}}}"#,
    );
    driver.session.open_chat(ChatId(7));
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":1,"chat_id":7,"is_outgoing":false,"date":1,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hi","entities":[]}},"interaction_info":{"@type":"messageInteractionInfo","reactions":{"@type":"messageReactions","reactions":[{"@type":"messageReaction","type":{"@type":"reactionTypeCustomEmoji","custom_emoji_id":"55"},"total_count":1,"is_chosen":false,"recent_sender_ids":[]}],"are_tags":false,"paid_reactors":[],"can_get_added_reactions":false}}}}"#,
    );
    let sent = sent_request(&recorder, "getCustomEmojiReactionAnimations");
    feed(
        &mut driver,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stickers","@extra":{},"stickers":[{{"@type":"sticker","id":"5","set_id":"0","width":512,"height":512,"emoji":"⭐","format":{{"@type":"stickerFormatTgs"}},"full_type":{{"@type":"stickerFullTypeRegular"}},"sticker":{{"@type":"file","id":90,"size":1,"local":{{"@type":"localFile","path":"","can_be_downloaded":true}},"remote":{{"@type":"remoteFile","id":"r"}}}}}}]}}"#,
            sent["@extra"]
        ),
    );
    recorder
        .snapshot()
        .iter()
        .filter_map(|json| serde_json::from_str::<Value>(json).ok())
        .filter(|v| v["@type"] == "downloadFile" && v["file_id"] == 90)
        .count()
}

#[test]
fn a_custom_reaction_on_screen_fetches_its_effect_ahead() {
    assert_eq!(effect_downloads(true), 1);
}

#[test]
fn with_effects_off_no_effect_is_fetched() {
    assert_eq!(effect_downloads(false), 0);
}

/// The settings row draws a custom quick reaction, so its sticker is asked
/// for: after a start, and after a pick.
#[test]
fn a_custom_quick_reaction_has_its_sticker_asked_for() {
    let (mut driver, recorder, sink, seq) = driver();
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateDefaultReactionType","reaction_type":{"@type":"reactionTypeCustomEmoji","custom_emoji_id":"900"}}"#,
    );
    let asked = sent_request(&recorder, "getCustomEmojiStickers");
    assert_eq!(asked["custom_emoji_ids"], serde_json::json!(["900"]));
    feed(
        &mut driver,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stickers","@extra":{},"stickers":[]}}"#,
            asked["@extra"]
        ),
    );

    let request = driver
        .set_default_reaction(&ReactionChoice::CustomEmoji(901))
        .unwrap();
    feed(
        &mut driver,
        &seq,
        &sink,
        &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, request.0),
    );
    let asked = sent_request(&recorder, "getCustomEmojiStickers");
    assert_eq!(asked["custom_emoji_ids"], serde_json::json!(["901"]));
}

/// A reaction nobody had seen before Quill started comes with its message:
/// its chip plays when it is first drawn (tdesktop
/// `Element::animateUnreadReactions`), and no second copy of the message
/// starts it over.
#[test]
fn a_reaction_unread_since_before_launch_plays_once() {
    let (mut driver, _recorder, sink, seq) = driver();
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":7}}}"#,
    );
    driver.session.open_chat(ChatId(7));
    let message = r#"{"@type":"updateNewMessage","message":{"id":1,"chat_id":7,"is_outgoing":true,"date":1,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hi","entities":[]}},"interaction_info":{"@type":"messageInteractionInfo","reactions":{"@type":"messageReactions","reactions":[{"@type":"messageReaction","type":{"@type":"reactionTypeEmoji","emoji":"👍"},"total_count":1,"is_chosen":false,"recent_sender_ids":[]}],"are_tags":false,"paid_reactors":[],"can_get_added_reactions":false}},"unread_reactions":[{"@type":"unreadReaction","type":{"@type":"reactionTypeEmoji","emoji":"👍"},"sender_id":{"@type":"messageSenderUser","user_id":7},"is_big":false}]}}"#;
    feed(&mut driver, &seq, &sink, message);
    let thumb = crate::state::ReactionChoice::Emoji("👍".into());
    let due = |driver: &ConnectDriver<Recorder>| {
        driver
            .session
            .stickers
            .reaction_art
            .play(
                ChatId(7),
                MessageId(1),
                &thumb,
                crate::clock::Instant::now(),
                |_| true,
            )
            .map(|(generation, _)| generation)
    };
    let first = due(&driver);
    assert!(first.is_some(), "due to play");
    feed(&mut driver, &seq, &sink, message);
    assert_eq!(due(&driver), first, "not started over");
}

/// A Star reaction on screen: the bursts a send picks from are asked for
/// and downloaded ahead.
#[test]
fn a_shown_star_reaction_asks_for_the_bursts_and_fetches_them() {
    crate::power_saving::isolate_for_tests();
    crate::power_saving::set(0);
    let (mut driver, recorder, sink, seq) = driver();
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":7}}}"#,
    );
    driver.session.open_chat(ChatId(7));
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":1,"chat_id":7,"is_outgoing":false,"date":1,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hi","entities":[]}},"interaction_info":{"@type":"messageInteractionInfo","reactions":{"@type":"messageReactions","reactions":[{"@type":"messageReaction","type":{"@type":"reactionTypePaid"},"total_count":5,"is_chosen":false,"recent_sender_ids":[]}],"are_tags":false,"paid_reactors":[],"can_get_added_reactions":false}}}}"#,
    );
    assert_eq!(count(&recorder, "getCustomEmojiReactionAnimations"), 1);
    let sent = sent_request(&recorder, "getCustomEmojiReactionAnimations");
    let burst = |file: i32| {
        format!(
            r#"{{"@type":"sticker","id":"{file}","set_id":"0","width":512,"height":512,"emoji":"⭐","format":{{"@type":"stickerFormatTgs"}},"full_type":{{"@type":"stickerFullTypeRegular"}},"sticker":{{"@type":"file","id":{file},"size":1,"local":{{"@type":"localFile","path":"","can_be_downloaded":true}},"remote":{{"@type":"remoteFile","id":"r{file}"}}}}}}"#
        )
    };
    feed(
        &mut driver,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stickers","@extra":{},"stickers":[{},{}]}}"#,
            sent["@extra"],
            burst(90),
            burst(91)
        ),
    );
    let asked: Vec<i64> = recorder
        .snapshot()
        .iter()
        .filter_map(|json| serde_json::from_str::<Value>(json).ok())
        .filter(|v| v["@type"] == "downloadFile")
        .filter_map(|v| v["file_id"].as_i64())
        .collect();
    assert!(asked.contains(&90) && asked.contains(&91), "{asked:?}");
}

/// The first Star on a message bursts too (tdesktop `addPaidReaction`, then
/// `animateReaction`): the bursts are asked for wherever Stars can be sent,
/// with no reaction on screen yet.
#[test]
fn a_chat_that_takes_stars_asks_for_the_bursts_before_the_first_one() {
    let (mut driver, recorder, sink, seq) = driver();
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"News","type":{"@type":"chatTypeSupergroup","supergroup_id":7,"is_channel":true},"available_reactions":{"@type":"chatAvailableReactionsSome","reactions":[{"@type":"reactionTypePaid"}],"max_reaction_count":1}}}"#,
    );
    driver.session.open_chat(ChatId(7));
    feed(
        &mut driver,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":1,"chat_id":7,"is_outgoing":false,"date":1,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"hi","entities":[]}}}}"#,
    );
    assert!(driver.session.paid_reactions_enabled(ChatId(7)));
    assert_eq!(count(&recorder, "getCustomEmojiReactionAnimations"), 1);
}
