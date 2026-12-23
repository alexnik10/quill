//! Connect-driver tests: the gallery's profile tabs and tab-bar counts.
use super::super::*;
use super::*;
use crate::diagnostics::{DiagnosticSink, MemorySink};
use crate::ids::ChatId;
use crate::platform::MemorySecretStore;
use crate::state::SharedMediaTab;
use crate::telegram::AuthorizationState;
use crate::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn types_sent(recorder: &RecordingSender) -> Vec<String> {
    recorder
        .snapshot()
        .iter()
        .filter_map(|json| {
            let value: serde_json::Value = serde_json::from_str(json).ok()?;
            let kind = value["@type"].as_str()?.to_string();
            if let Some(filters) = value.get("filters").and_then(|f| f.as_array()) {
                let filters: Vec<&str> =
                    filters.iter().filter_map(|f| f["@type"].as_str()).collect();
                return Some(format!("{kind}:{}", filters.join(",")));
            }
            match value.get("filter").and_then(|f| f["@type"].as_str()) {
                Some(filter) => Some(format!("{kind}:{filter}")),
                None => Some(kind),
            }
        })
        .collect()
}

#[test]
fn opening_the_gallery_asks_for_counts_and_the_profile_tabs_of_a_user() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    for json in [
        r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":31},"unread_count":0}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-5,"title":"Group","type":{"@type":"chatTypeBasicGroup","basic_group_id":5},"unread_count":0}}"#,
    ] {
        driver
            .ingest(copy_and_parse(json, &seq, &sink).unwrap())
            .unwrap();
    }
    driver.session.open = crate::state::OpenView::of(Some(ChatId(7)));
    let before = recorder.snapshot().len();
    assert!(driver.open_shared_media().unwrap());
    let sent = types_sent(&recorder)[before..].to_vec();
    // The active tab, the info-panel counts, the two extra counts, and the
    // three profile tabs.
    assert!(sent.contains(&"searchChatMessages:searchMessagesFilterPhotoAndVideo".to_string()));
    // One request for the info panel's seven counts, one for the extra two.
    let counts: Vec<&String> = sent
        .iter()
        .filter(|kind| kind.starts_with("getChatMessageCounts:"))
        .collect();
    assert_eq!(counts.len(), 2, "{counts:?}");
    assert!(counts.iter().any(|kind| {
        kind.starts_with(
            "getChatMessageCounts:searchMessagesFilterPhoto,searchMessagesFilterVideo,",
        )
    }));
    assert!(
        counts.contains(
            &&"getChatMessageCounts:searchMessagesFilterPoll,searchMessagesFilterVoiceAndVideoNote"
                .to_string()
        )
    );
    for method in ["getChatPostedToChatPageStories", "getReceivedGifts"] {
        assert!(sent.contains(&method.to_string()), "{method}");
    }
    // Saved music is not a tab: it is asked for with the profile.
    assert!(!sent.contains(&"getUserProfileAudios".to_string()));
    let gallery = &driver.session.media.shared_media;
    assert!(matches!(
        gallery.tabs[SharedMediaTab::Gifts.index()].status,
        crate::state::SharedMediaTabStatus::Loading { .. }
    ));
    // Reopening keeps what was fetched and asks for nothing new.
    let before = recorder.snapshot().len();
    assert!(driver.open_shared_media().unwrap());
    assert_eq!(recorder.snapshot().len(), before);

    // A group has no stories or gifts.
    driver.close_shared_media();
    driver.session.open = crate::state::OpenView::of(Some(ChatId(-5)));
    let before = recorder.snapshot().len();
    assert!(driver.open_shared_media().unwrap());
    let sent = types_sent(&recorder)[before..].to_vec();
    for method in ["getChatPostedToChatPageStories", "getReceivedGifts"] {
        assert!(!sent.contains(&method.to_string()), "{method}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn splitting_media_fetches_the_tab_it_moves_to() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":31},"unread_count":0}}"#,
                &seq,
                &sink,
            )
            .unwrap(),
        )
        .unwrap();
    driver.session.open = crate::state::OpenView::of(Some(ChatId(7)));
    driver.open_shared_media().unwrap();
    let before = recorder.snapshot().len();
    driver.set_shared_media_split(true).unwrap();
    let sent = types_sent(&recorder)[before..].to_vec();
    assert_eq!(
        driver.session.media.shared_media.active_tab,
        SharedMediaTab::Photos
    );
    assert_eq!(
        sent,
        vec!["searchChatMessages:searchMessagesFilterPhoto".to_string()]
    );
    driver.set_shared_media_split(false).unwrap();
    assert_eq!(
        driver.session.media.shared_media.active_tab,
        SharedMediaTab::Media
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_playlist_is_asked_for_once_per_user_and_pages_on_demand() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    let before = recorder.snapshot().len();
    driver.fetch_playlist(31, false).unwrap();
    driver.fetch_playlist(31, false).unwrap();
    let sent = recorder.snapshot()[before..].to_vec();
    assert_eq!(sent.len(), 1);
    let request: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
    assert_eq!(request["@type"], "getUserProfileAudios");
    assert_eq!(request["user_id"], 31);
    assert_eq!(request["offset"], 0);
    // Answer with one of two tracks, then ask for the next page.
    let answer = format!(
        r#"{{"@type":"audios","@extra":"{}","total_count":2,"audios":[{{"@type":"audio","duration":5,"title":"A","performer":"B","file_name":"a.mp3","mime_type":"audio/mpeg"}}]}}"#,
        request["@extra"].as_str().unwrap()
    );
    driver
        .ingest(copy_and_parse(&answer, &seq, &sink).unwrap())
        .unwrap();
    // Reloading the first page is a no-op once loaded.
    driver.fetch_playlist(31, false).unwrap();
    let before = recorder.snapshot().len();
    driver.fetch_playlist(31, true).unwrap();
    let sent = recorder.snapshot()[before..].to_vec();
    let request: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
    assert_eq!(request["offset"], 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// Offline, opening the Playlist page shows a failure with Retry, and a
/// Retry that cannot send keeps it (13-087).
#[test]
fn an_offline_playlist_page_fails_and_keeps_its_retry() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    driver.session.auth = AuthorizationState::WaitPhoneNumber;
    driver.open_playlist(31);
    let failed = |driver: &ConnectDriver<Arc<RecordingSender>>| {
        driver
            .session
            .media
            .playlists
            .get(&31)
            .is_some_and(|p| p.error().is_some() && !p.loading())
    };
    assert!(failed(&driver), "the page shows the failure, not Loading");
    driver.retry_playlist(31);
    assert!(failed(&driver), "Retry stays when nothing went out");
    // Back online: Retry asks again.
    driver.session.auth = AuthorizationState::Ready;
    let before = recorder.snapshot().len();
    driver.retry_playlist(31);
    assert_eq!(recorder.snapshot().len(), before + 1);
    assert!(driver.session.media.playlists[&31].loading());
    let _ = std::fs::remove_dir_all(dir);
}

/// A failed Stories tab says so (with Retry) instead of loading forever.
#[test]
fn a_failed_stories_tab_ends_its_loading() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    let chat = r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":31},"unread_count":0}}"#;
    driver
        .ingest(copy_and_parse(chat, &seq, &sink).unwrap())
        .unwrap();
    driver.session.open = crate::state::OpenView::of(Some(ChatId(7)));
    driver.open_shared_media().unwrap();
    let request = sent_request(&recorder, "getChatPostedToChatPageStories");
    let failed = format!(
        r#"{{"@type":"error","@extra":"{}","code":500,"message":"INTERNAL"}}"#,
        request["@extra"].as_str().unwrap()
    );
    driver
        .ingest(copy_and_parse(&failed, &seq, &sink).unwrap())
        .unwrap();
    let tab = &driver.session.media.shared_media.tabs[SharedMediaTab::Stories.index()];
    assert!(tab.status.is_failed());
    assert!(!tab.loading_more());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reopening_the_gallery_asks_for_the_counts_again_and_keeps_the_shown_ones() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":31},"unread_count":0}}"#,
                &seq,
                &sink,
            )
            .unwrap(),
        )
        .unwrap();
    driver.session.open = crate::state::OpenView::of(Some(ChatId(7)));
    assert!(driver.open_shared_media().unwrap());
    let counts_sent = |recorder: &RecordingSender| {
        types_sent(recorder)
            .iter()
            .filter(|kind| kind.starts_with("getChatMessageCounts"))
            .count()
    };
    let first = counts_sent(&recorder);
    assert!(first > 0);
    driver
        .session
        .media
        .chat_media_counts
        .get_mut(&(7, crate::ids::TopicId::None))
        .expect("entry")
        .insert(2, 0);
    // Open again while the first answers are still out: nothing is asked twice.
    driver.close_shared_media();
    assert!(driver.open_shared_media().unwrap());
    assert_eq!(counts_sent(&recorder), first);
    // Once they answered, the next open asks again and the entry stays.
    let ids: Vec<_> = driver.session.requests.ids_for_chat(
        &(0..16u8)
            .map(|first| {
                crate::state::RequestPurpose::Users(
                    crate::state::UsersPurpose::GetChatMessageCounts { first },
                )
            })
            .collect::<Vec<_>>(),
        ChatId(7),
    );
    for id in ids {
        driver.session.requests.take(id);
    }
    driver.close_shared_media();
    assert!(driver.open_shared_media().unwrap());
    assert_eq!(counts_sent(&recorder), first * 2);
    assert_eq!(
        driver.session.media.chat_media_counts[&(7, crate::ids::TopicId::None)].get(&2),
        Some(&0)
    );
    drop(driver);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn opening_shared_media_on_photos_or_videos_uses_the_strict_filter() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    driver
        .ingest(
            copy_and_parse(
                r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":31},"unread_count":0}}"#,
                &seq,
                &sink,
            )
            .unwrap(),
        )
        .unwrap();
    driver.session.open = crate::state::OpenView::of(Some(ChatId(7)));
    assert!(driver.open_shared_media_on(SharedMediaTab::Photos).unwrap());
    let sent = types_sent(&recorder);
    assert!(sent.contains(&"searchChatMessages:searchMessagesFilterPhoto".to_string()));
    assert!(!sent.contains(&"searchChatMessages:searchMessagesFilterPhotoAndVideo".to_string()));
    assert_eq!(
        driver.session.media.shared_media.active_tab,
        SharedMediaTab::Photos
    );

    assert!(driver.open_shared_media_on(SharedMediaTab::Videos).unwrap());
    let sent = types_sent(&recorder);
    assert!(sent.contains(&"searchChatMessages:searchMessagesFilterVideo".to_string()));
    assert_eq!(
        driver.session.media.shared_media.active_tab,
        SharedMediaTab::Videos
    );
    drop(driver);
    let _ = std::fs::remove_dir_all(dir);
}

/// The Stories tab continues from the last story of the last page, a pinned
/// old one among them or not, and an empty page ends it even when the total
/// stays higher (tdesktop `Stories::albumIdsLoadMore`).
#[test]
fn a_stories_tab_pages_from_its_last_story_and_ends_on_an_empty_page() {
    let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let recorder = Arc::new(RecordingSender::new());
    let seq = AtomicU64::new(0);
    let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
    let chat = r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":31},"unread_count":0}}"#;
    driver
        .ingest(copy_and_parse(chat, &seq, &sink).unwrap())
        .unwrap();
    driver.session.open = crate::state::OpenView::of(Some(ChatId(7)));
    driver.open_shared_media().unwrap();
    let pages = || {
        recorder
            .sent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
            .filter(|ask| ask["@type"] == "getChatPostedToChatPageStories")
            .collect::<Vec<_>>()
    };
    let answer = |driver: &mut ConnectDriver<Arc<RecordingSender>>, ids: &[i32]| {
        let stories: Vec<serde_json::Value> = ids
            .iter()
            .map(|id| {
                serde_json::json!({"@type": "story", "id": id, "poster_chat_id": 7,
                    "date": 1_790_000_000, "content": {"@type": "storyContentUnsupported"}})
            })
            .collect();
        let ask = pages().pop().expect("a page was asked");
        let page = serde_json::json!({"@type": "stories", "@extra": ask["@extra"],
            "total_count": 100, "stories": stories, "pinned_story_ids": [3]});
        driver
            .ingest(copy_and_parse(&page.to_string(), &seq, &sink).unwrap())
            .unwrap();
    };
    // Story 3 is pinned, so it leads the first page.
    answer(&mut driver, &[3, 90, 89]);
    driver
        .fetch_more_shared_media(SharedMediaTab::Stories)
        .unwrap();
    assert_eq!(pages().pop().unwrap()["from_story_id"], 89);
    answer(&mut driver, &[]);
    let asked = pages().len();
    driver
        .fetch_more_shared_media(SharedMediaTab::Stories)
        .unwrap();
    assert_eq!(pages().len(), asked, "the empty page ended the list");
    let _ = std::fs::remove_dir_all(dir);
}

/// The stories page shares the chat's loaded list with the gallery's Stories
/// tab and restarts it with a first page of its own. The tab lists its own
/// pages, so nothing in between goes missing.
#[test]
fn a_stories_page_ask_leaves_no_gap_in_the_stories_tab() {
    for while_one_is_out in [false, true] {
        let (dir, prepared) = prepared_tmp(&MemorySecretStore::new());
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let recorder = Arc::new(RecordingSender::new());
        let seq = AtomicU64::new(0);
        let mut driver = ready_driver(&recorder, prepared, &sink, &seq);
        let chat = r#"{"@type":"updateNewChat","chat":{"id":7,"title":"Ada","type":{"@type":"chatTypePrivate","user_id":31},"unread_count":0}}"#;
        driver
            .ingest(copy_and_parse(chat, &seq, &sink).unwrap())
            .unwrap();
        driver.session.open = crate::state::OpenView::of(Some(ChatId(7)));
        driver.open_shared_media().unwrap();
        let last_ask = || {
            recorder
                .snapshot()
                .iter()
                .filter_map(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                .rfind(|ask| ask["@type"] == "getChatPostedToChatPageStories")
                .expect("a page was asked")
        };
        let answer = |driver: &mut ConnectDriver<Arc<RecordingSender>>,
                      ask: &serde_json::Value,
                      ids: &[i32]| {
            let stories: Vec<serde_json::Value> = ids
                .iter()
                .map(|id| {
                    serde_json::json!({"@type": "story", "id": id, "poster_chat_id": 7,
                        "date": 1_790_000_000, "content": {"@type": "storyContentUnsupported"}})
                })
                .collect();
            // Story 3 is pinned: the first page leads with it.
            let page = serde_json::json!({"@type": "stories", "@extra": ask["@extra"],
                "total_count": 100, "stories": stories, "pinned_story_ids": [3]});
            driver
                .ingest(copy_and_parse(&page.to_string(), &seq, &sink).unwrap())
                .unwrap();
        };
        answer(&mut driver, &last_ask(), &[3, 90, 89]);
        let tab = SharedMediaTab::Stories;
        driver.fetch_more_shared_media(tab).unwrap();
        let second = last_ask();
        if !while_one_is_out {
            answer(&mut driver, &second, &[88, 87]);
        }
        driver
            .get_chat_posted_to_chat_page_stories(ChatId(7), 0, 3)
            .unwrap();
        let other = last_ask();
        answer(&mut driver, &other, &[3, 90, 89]);
        if while_one_is_out {
            answer(&mut driver, &second, &[88, 87]);
        }
        driver.fetch_more_shared_media(tab).unwrap();
        // Story 3 again: already listed, and not the end of the list.
        answer(&mut driver, &last_ask(), &[3]);
        let listed = |driver: &ConnectDriver<Arc<RecordingSender>>| {
            driver.session.media.shared_media.tabs[tab.index()]
                .items
                .iter()
                .filter_map(|item| match item.action {
                    crate::state::SharedMediaAction::Story(id) => Some(id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(listed(&driver), [3, 90, 89, 88, 87], "{while_one_is_out}");
        assert!(
            driver.session.media.shared_media.tabs[tab.index()].can_load_more(),
            "{while_one_is_out}"
        );
        driver.fetch_more_shared_media(tab).unwrap();
        answer(&mut driver, &last_ask(), &[2, 1]);
        assert_eq!(listed(&driver), [3, 90, 89, 88, 87, 2, 1]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
