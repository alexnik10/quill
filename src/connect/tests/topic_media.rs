//! Connect-driver tests: media in a view with its own message rows (a forum
//! topic, a bot chat's topic, a reply thread, a Saved Messages sublist) asks
//! for its files as the same messages do in a plain chat (issue 1689).
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::{ChatId, FileId, MessageId};
use crate::platform::MemorySecretStore;
use crate::telegram::client::copy_and_parse;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const ME: i64 = 13;

fn file(id: i32) -> String {
    format!(
        r#"{{"@type":"file","id":{id},"size":24,"expected_size":24,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"is_downloading_active":false,"is_downloading_completed":false}}}}"#
    )
}

fn thumb(id: i32) -> String {
    format!(
        r#"{{"@type":"thumbnail","format":{{"@type":"thumbnailFormatJpeg"}},"width":90,"height":90,"file":{}}}"#,
        file(id)
    )
}

fn caption() -> &'static str {
    r#"{"@type":"formattedText","text":"","entities":[]}"#
}

fn photo(small: i32, large: i32) -> String {
    format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"m","width":320,"height":240,"photo":{}}},{{"@type":"photoSize","type":"y","width":1280,"height":960,"photo":{}}}]}},"caption":{},"has_spoiler":false,"is_secret":false}}"#,
        file(small),
        file(large),
        caption()
    )
}

/// One message of every media kind (the two photos are one album), own and
/// received in turn: `(message id, album id, content)`.
fn media() -> Vec<(i64, i64, String)> {
    let video = format!(
        r#"{{"@type":"messageVideo","video":{{"@type":"video","duration":10,"width":320,"height":240,"file_name":"v.mp4","mime_type":"video/mp4","has_stickers":false,"thumbnail":{},"video":{}}},"caption":{},"has_spoiler":false,"is_secret":false}}"#,
        thumb(31),
        file(32),
        caption()
    );
    let gif = format!(
        r#"{{"@type":"messageAnimation","animation":{{"@type":"animation","duration":3,"width":320,"height":240,"file_name":"g.mp4","mime_type":"video/mp4","thumbnail":{},"animation":{}}},"caption":{},"has_spoiler":false,"is_secret":false}}"#,
        thumb(41),
        file(42),
        caption()
    );
    let sticker = format!(
        r#"{{"@type":"messageSticker","sticker":{{"@type":"sticker","width":512,"height":512,"emoji":"x","format":{{"@type":"stickerFormatWebp"}},"thumbnail":null,"sticker":{}}},"is_premium":false}}"#,
        file(51)
    );
    let document = format!(
        r#"{{"@type":"messageDocument","document":{{"@type":"document","file_name":"d.bin","mime_type":"application/octet-stream","thumbnail":{},"document":{}}},"caption":{}}}"#,
        thumb(61),
        file(62),
        caption()
    );
    let voice = format!(
        r#"{{"@type":"messageVoiceNote","voice_note":{{"@type":"voiceNote","duration":3,"mime_type":"audio/ogg","voice":{}}},"caption":{},"is_listened":false}}"#,
        file(71),
        caption()
    );
    let round = format!(
        r#"{{"@type":"messageVideoNote","video_note":{{"@type":"videoNote","duration":6,"waveform":"","length":240,"thumbnail":{},"video":{}}},"is_viewed":false,"is_secret":false}}"#,
        thumb(81),
        file(82)
    );
    vec![
        (101, 5, photo(11, 12)),
        (102, 5, photo(21, 22)),
        (103, 0, video),
        (104, 0, gif),
        (105, 0, sticker),
        (106, 0, document),
        (107, 0, voice),
        (108, 0, round),
    ]
}

/// The messages of [`media`] in `chat`, newest first, addressed to `topic`
/// (a `messageTopic` object).
pub(super) fn messages(chat: i64, topic: Option<&str>) -> String {
    let topic = topic.map_or(String::new(), |t| format!(r#""topic_id":{t},"#));
    media()
        .iter()
        .rev()
        .map(|(id, album, content)| {
            let outgoing = id % 2 == 0;
            format!(
                r#"{{"id":{id},"chat_id":{chat},"is_outgoing":{outgoing},"media_album_id":"{album}",{topic}"content":{content}}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub(super) struct Fixture {
    pub(super) driver: ConnectDriver<Arc<RecordingSender>>,
    pub(super) recorder: Arc<RecordingSender>,
    dyn_sink: Arc<dyn DiagnosticSink>,
    seq: AtomicU64,
    dir: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    /// Every kind downloads by itself in private chats and groups, so a
    /// missing request is a missing request and not a setting.
    pub(super) fn new() -> Self {
        let store = MemorySecretStore::new();
        let (dir, prepared) = prepared_tmp(&store);
        let sink = Arc::new(MemorySink::new());
        let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let mut driver = ready_driver(&recorder, prepared, &dyn_sink, &seq);
        let rules = &mut *driver.session.settings.media_prefs.auto_download;
        for source in [&mut rules.private, &mut rules.groups] {
            source.photo = 1 << 20;
            source.video = 1 << 20;
            source.gif = 1 << 20;
            source.file = 1 << 20;
            source.voice = 1 << 20;
            source.video_message = 1 << 20;
        }
        Self {
            driver,
            recorder,
            dyn_sink,
            seq,
            dir,
        }
    }

    pub(super) fn ingest(&mut self, json: &str) {
        self.driver
            .ingest(copy_and_parse(json, &self.seq, &self.dyn_sink).unwrap())
            .unwrap();
    }

    pub(super) fn sent(&self, ty: &str) -> Vec<Value> {
        self.recorder
            .snapshot()
            .into_iter()
            .map(|j| serde_json::from_str::<Value>(&j).unwrap())
            .filter(|v| v["@type"] == ty)
            .collect()
    }

    pub(super) fn extra(&self, ty: &str) -> String {
        let sent = self.sent(ty);
        let last = sent.last().unwrap_or_else(|| panic!("{ty} was not sent"));
        last["@extra"].as_str().unwrap().to_owned()
    }

    pub(super) fn downloaded(&self) -> BTreeSet<i64> {
        self.sent("downloadFile")
            .iter()
            .filter_map(|v| v["file_id"].as_i64())
            .collect()
    }

    pub(super) fn supergroup(&mut self, id: i64, forum: bool) {
        self.ingest(&format!(
            r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"G","type":{{"@type":"chatTypeSupergroup","supergroup_id":{id},"is_channel":false}},"unread_count":0}}}}"#
        ));
        self.ingest(&format!(
            r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{id},"is_forum":{forum},"status":{{"@type":"chatMemberStatusMember"}}}}}}"#
        ));
    }

    /// Answer the open topic's page (`searchChatMessages`) with [`media`].
    pub(super) fn answer_topic(&mut self, chat: i64) {
        let extra = self.extra("searchChatMessages");
        let topic = r#"{"@type":"messageTopicForum","forum_topic_id":3}"#;
        self.ingest(&format!(
            r#"{{"@type":"foundChatMessages","@extra":"{extra}","total_count":8,"next_from_message_id":0,"messages":[{}]}}"#,
            messages(chat, Some(topic))
        ));
    }

    pub(super) fn forum_topic_open() -> Self {
        let mut f = Self::new();
        f.supergroup(16, true);
        f.driver.select_chat(ChatId(16)).unwrap();
        f.driver.select_topic(3).unwrap();
        f.answer_topic(16);
        f
    }
}

/// The files a plain group asks for when its history page lands: what every
/// other view of the same messages must ask for too.
fn plain_group_downloads() -> BTreeSet<i64> {
    let mut f = Fixture::new();
    f.supergroup(20, false);
    f.driver.select_chat(ChatId(20)).unwrap();
    let extra = f.extra("getChatHistory");
    f.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{extra}","total_count":8,"messages":[{}]}}"#,
        messages(20, None)
    ));
    let downloads = f.downloaded();
    // Thumbnails (31, 41, 61, 81), each photo's sizes, and the files.
    for id in [12, 22, 31, 32, 41, 42, 51, 61, 62, 71, 81, 82] {
        assert!(downloads.contains(&id), "plain group never asked for {id}");
    }
    downloads
}

#[test]
fn a_forum_topic_asks_for_its_media_as_a_plain_group_does() {
    let f = Fixture::forum_topic_open();
    assert_eq!(f.downloaded(), plain_group_downloads());
}

#[test]
fn a_topic_in_a_chat_window_asks_for_its_media() {
    let mut f = Fixture::new();
    f.supergroup(16, true);
    f.supergroup(20, false);
    f.driver.select_chat(ChatId(20)).unwrap();
    f.driver.open_chat_window(ChatId(16)).unwrap();
    f.driver
        .with_window_chat(ChatId(16), |driver| driver.select_topic(3))
        .unwrap();
    f.answer_topic(16);
    assert_eq!(f.downloaded(), plain_group_downloads());
}

#[test]
fn a_bot_chat_topic_asks_for_its_media() {
    let mut f = Fixture::new();
    f.ingest(r#"{"@type":"updateUser","user":{"id":41,"first_name":"Bot","type":{"@type":"userTypeBot","has_topics":true}}}"#);
    f.ingest(r#"{"@type":"updateNewChat","chat":{"id":41,"title":"Bot","type":{"@type":"chatTypePrivate","user_id":41},"unread_count":0}}"#);
    f.driver.select_chat(ChatId(41)).unwrap();
    f.driver.select_topic(3).unwrap();
    f.answer_topic(41);
    assert_eq!(f.downloaded(), plain_group_downloads());
}

#[test]
fn a_reply_thread_asks_for_its_media() {
    let mut f = Fixture::new();
    f.supergroup(16, false);
    f.driver.select_chat(ChatId(16)).unwrap();
    let extra = f.driver.open_thread(ChatId(16), MessageId(100)).unwrap();
    let extra = extra.expect("getMessageThread sent").0;
    let root = r#"{"id":100,"chat_id":16,"content":{"@type":"messageText","text":{"@type":"formattedText","text":"root","entities":[]}}}"#;
    f.ingest(&format!(
        r#"{{"@type":"messageThreadInfo","@extra":"{extra}","chat_id":16,"message_thread_id":100,"reply_info":null,"unread_message_count":0,"messages":[{root}]}}"#
    ));
    f.driver.start_thread_in_open_chat().unwrap();
    let extra = f.extra("getMessageThreadHistory");
    let topic = r#"{"@type":"messageTopicThread","message_thread_id":100}"#;
    f.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{extra}","total_count":9,"messages":[{},{root}]}}"#,
        messages(16, Some(topic))
    ));
    assert_eq!(f.downloaded(), plain_group_downloads());
}

#[test]
fn a_saved_messages_topic_asks_for_its_media() {
    let mut f = Fixture::new();
    f.ingest(&format!(
        r#"{{"@type":"updateOption","name":"my_id","value":{{"@type":"optionValueInteger","value":"{ME}"}}}}"#
    ));
    f.ingest(&format!(
        r#"{{"@type":"updateNewChat","chat":{{"id":{ME},"title":"Saved","type":{{"@type":"chatTypePrivate","user_id":{ME}}},"unread_count":0}}}}"#
    ));
    f.driver.select_chat(ChatId(ME)).unwrap();
    f.driver.open_saved_sublist(77).unwrap();
    let extra = f.extra("getSavedMessagesTopicHistory");
    f.ingest(&format!(
        r#"{{"@type":"messages","@extra":"{extra}","total_count":8,"messages":[{}]}}"#,
        messages(ME, None)
    ));
    assert_eq!(f.downloaded(), plain_group_downloads());
}

/// Reopening a topic whose rows are still loaded sends no page, so opening
/// it has to ask by itself.
#[test]
fn reopening_a_loaded_topic_asks_for_what_is_still_missing() {
    let mut f = Fixture::new();
    f.supergroup(16, true);
    f.driver.session.settings.media_prefs.data_saver = true;
    f.driver.select_chat(ChatId(16)).unwrap();
    f.driver.select_topic(3).unwrap();
    f.answer_topic(16);
    f.driver.deselect_topic();
    f.driver.session.settings.media_prefs.data_saver = false;
    f.driver.select_topic(3).unwrap();
    assert!(
        f.downloaded().contains(&32),
        "the video was never asked for"
    );
}

/// A pressed download of a topic's file names its message, so it shows in
/// the Downloads list like one from any other chat.
#[test]
fn a_download_pressed_in_a_topic_names_its_message() {
    let mut f = Fixture::new();
    f.driver.session.settings.media_prefs.data_saver = true;
    f.supergroup(16, true);
    f.driver.select_chat(ChatId(16)).unwrap();
    f.driver.select_topic(3).unwrap();
    f.answer_topic(16);
    f.driver.download_user_file(FileId(62), None).unwrap();
    let sent = f.sent("addFileToDownloads");
    assert_eq!(sent.len(), 1, "sent as a plain download instead");
    assert_eq!(sent[0]["chat_id"], 16);
    assert_eq!(sent[0]["message_id"], 106);
}
