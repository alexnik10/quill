//! Automatic media download by chat source: a source or media kind switched
//! off in Data and Storage downloads nothing, whatever the autoplay
//! switches in Battery and Animations say.
use super::common::*;
use super::*;
use crate::settings::{AutoDownloadKind as K, AutoDownloadOverride, SourceLimits};

const PHOTO: i32 = 4;
const VIDEO: i32 = 5;
const FILE: i32 = 9;

/// Every chat type's `updateNewChat` type object, with the source it is.
const CHAT_TYPES: [(&str, &str); 6] = [
    ("private", r#"{"@type":"chatTypePrivate","user_id":7}"#),
    (
        "private",
        r#"{"@type":"chatTypeSecret","secret_chat_id":3,"user_id":7}"#,
    ),
    (
        "groups",
        r#"{"@type":"chatTypeBasicGroup","basic_group_id":2}"#,
    ),
    (
        "groups",
        r#"{"@type":"chatTypeSupergroup","supergroup_id":5,"is_channel":false}"#,
    ),
    (
        "channels",
        r#"{"@type":"chatTypeSupergroup","supergroup_id":6,"is_channel":true}"#,
    ),
    // A forum is a supergroup.
    (
        "groups",
        r#"{"@type":"chatTypeSupergroup","supergroup_id":8,"is_channel":false}"#,
    ),
];

fn session_in(chat_type: &str) -> Session {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":1,"title":"C","type":{chat_type},"unread_count":0}}}}"#
        ),
    );
    session.open_chat(ChatId(1));
    let photo = format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","photo":{},"width":320,"height":240,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}"#,
        media_file_json(PHOTO, "", false)
    );
    let video = format!(
        r#"{{"@type":"messageVideo","video":{{"@type":"video","duration":10,"width":320,"height":240,"file_name":"v.mp4","mime_type":"video/mp4","has_stickers":false,"video":{}}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"has_spoiler":false,"is_secret":false}}"#,
        media_file_json(VIDEO, "", false)
    );
    let file = format!(
        r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"d.bin","mime_type":"application/octet-stream","document":{}}},"caption":{{"@type":"formattedText","text":"","entities":[]}}}}"#,
        media_file_json(FILE, "", false)
    );
    for (id, content) in [(20, photo), (21, video), (22, file)] {
        apply_json(
            &mut session,
            &seq,
            &sink,
            &format!(
                r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":1,"is_outgoing":false,"content":{content}}}}}"#
            ),
        );
    }
    session
}

fn limits<'a>(session: &'a mut Session, source: &str) -> &'a mut SourceLimits {
    let auto = &mut session.settings.media_prefs.auto_download;
    match source {
        "private" => &mut auto.private,
        "groups" => &mut auto.groups,
        _ => &mut auto.channels,
    }
}

fn ids(session: &Session) -> Vec<i32> {
    session
        .auto_download_media_file_ids()
        .into_iter()
        .map(|id| id.0)
        .collect()
}

#[test]
fn a_source_switched_off_downloads_nothing_even_with_autoplay_on() {
    for (source, chat_type) in CHAT_TYPES {
        let mut session = session_in(chat_type);
        let prefs = &mut session.settings.media_prefs;
        prefs.autoplay_videos = true;
        prefs.autoplay_gifs = true;
        prefs.autoplay_video_messages = Some(true);
        // Every source downloads by default; the chat's own is turned off.
        for all in ["private", "groups", "channels"] {
            *limits(&mut session, all) = SourceLimits::defaults(match all {
                "private" => crate::settings::AutoDownloadSource::Private,
                "groups" => crate::settings::AutoDownloadSource::Groups,
                _ => crate::settings::AutoDownloadSource::Channels,
            });
            limits(&mut session, all).file = crate::settings::DEFAULT_DOWNLOAD_LIMIT;
        }
        assert_eq!(ids(&session), [PHOTO, VIDEO, FILE], "{chat_type}");
        *limits(&mut session, source) = SourceLimits::DISABLED;
        assert!(ids(&session).is_empty(), "{source}: {chat_type}");
        // No allowance for a video in the chat either.
        assert!(!session.auto_download_allowed(ChatId(1), K::Video, 1));
    }
}

#[test]
fn a_kind_switched_off_in_a_source_is_skipped_and_the_rest_download() {
    for (source, chat_type) in CHAT_TYPES {
        let mut session = session_in(chat_type);
        {
            let limits = limits(&mut session, source);
            limits.photo = crate::settings::DEFAULT_DOWNLOAD_LIMIT;
            limits.file = crate::settings::DEFAULT_DOWNLOAD_LIMIT;
            limits.video = 0;
        }
        assert_eq!(ids(&session), [PHOTO, FILE], "{source}: {chat_type}");
        // Photos off and videos on, the other way round.
        {
            let limits = limits(&mut session, source);
            limits.photo = 0;
            limits.file = 0;
            limits.video = crate::settings::DEFAULT_AUTOPLAY_LIMIT;
        }
        assert_eq!(ids(&session), [VIDEO], "{source}: {chat_type}");
        // A video over its own size limit is not fetched either.
        limits(&mut session, source).video = 10;
        assert!(ids(&session).is_empty(), "{source}: {chat_type}");
    }
}

#[test]
fn another_sources_limits_and_the_exceptions_apply() {
    // A group chat follows "In groups" only.
    let mut session = session_in(CHAT_TYPES[2].1);
    session.settings.media_prefs.auto_download.groups = SourceLimits::DISABLED;
    assert!(ids(&session).is_empty());
    // Always auto-download wins over the switched-off source; Never over
    // an enabled one.
    session
        .settings
        .media_prefs
        .auto_download
        .exceptions
        .insert(1, AutoDownloadOverride::Always);
    assert_eq!(ids(&session), [PHOTO, VIDEO, FILE]);
    session
        .settings
        .media_prefs
        .auto_download
        .exceptions
        .insert(1, AutoDownloadOverride::Never);
    session.settings.media_prefs.auto_download.groups =
        SourceLimits::defaults(crate::settings::AutoDownloadSource::Groups);
    assert!(ids(&session).is_empty());
    // The master switch pauses every source.
    session
        .settings
        .media_prefs
        .auto_download
        .exceptions
        .clear();
    session.settings.media_prefs.data_saver = true;
    assert!(ids(&session).is_empty());
}

#[test]
fn autoplay_off_does_not_block_a_download_the_user_allowed() {
    let mut session = session_in(CHAT_TYPES[4].1);
    session.settings.media_prefs.autoplay_videos = false;
    session.settings.media_prefs.autoplay_gifs = false;
    session.settings.media_prefs.autoplay_video_messages = Some(false);
    session.settings.media_prefs.auto_download.channels.video = 50 << 20;
    session.settings.media_prefs.auto_download.channels.photo = 8 << 20;
    assert_eq!(ids(&session), [PHOTO, VIDEO]);
}

#[test]
fn an_autoplaying_clip_is_fetched_only_where_data_and_storage_downloads_it() {
    for (source, chat_type) in CHAT_TYPES {
        let mut session = session_in(chat_type);
        session.settings.media_prefs.autoplay_videos = true;
        let id = FileId(VIDEO);
        assert!(
            session.should_prefetch_clip(ChatId(1), K::Video, id),
            "{chat_type}"
        );
        limits(&mut session, source).video = 0;
        assert!(
            !session.should_prefetch_clip(ChatId(1), K::Video, id),
            "{source}"
        );
        *limits(&mut session, source) = SourceLimits::DISABLED;
        assert!(
            !session.should_prefetch_clip(ChatId(1), K::Video, id),
            "{source}"
        );
    }
}
