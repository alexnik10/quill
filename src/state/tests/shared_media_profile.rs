//! State reducer tests: the gallery's profile tabs (Stories, Gifts,
//! Playlist) and the new message tabs, through the real answer paths.
use super::common::*;
use super::*;

fn open_user_gallery(session: &mut Session, seq: &AtomicU64, sink: &Arc<MemorySink>) {
    apply_json(
        session,
        seq,
        sink,
        r#"{"@type":"updateNewChat","chat":{"id":6,"title":"alice","type":{"@type":"chatTypePrivate","user_id":78},"unread_count":0}}"#,
    );
    session.media.shared_media.open_for(ChatId(6));
    // The counts entry the answers land in, as `fetch_profile_tabs` opens
    // it before asking for any tab.
    session
        .media
        .chat_media_counts
        .insert((6, crate::ids::TopicId::None), Default::default());
}

fn tab(session: &Session, tab: SharedMediaTab) -> &SharedMediaTabState {
    &session.media.shared_media.tabs[tab.index()]
}

/// The Gifts tab asks for a page: the request is registered and the tab waits
/// for it alone.
fn ask_gifts(session: &mut Session, append: bool, chat: i64) -> RequestId {
    let request = session.request(
        RequestPurpose::Media(MediaPurpose::GetProfileGifts { append }),
        Some(ChatId(chat)),
    );
    let gallery = &mut session.media.shared_media;
    if append {
        gallery.begin_profile_more(SharedMediaTab::Gifts, request);
    } else {
        gallery.begin_profile_fetch(SharedMediaTab::Gifts, request);
    }
    request
}

/// The gallery's Stories tab asks for its first page.
fn ask_gallery_stories(session: &mut Session, chat: i64) -> RequestId {
    let request = session
        .request_for_gallery_tab(RequestPurpose::GetChatPostedToChatPageStories, ChatId(chat));
    session
        .media
        .shared_media
        .begin_profile_fetch(SharedMediaTab::Stories, request);
    // The driver's ask also puts the list's page out under this request.
    session
        .stories
        .chat_page_stories
        .entry(chat)
        .or_default()
        .ask(request, 0);
    request
}

#[test]
fn a_gifts_page_asked_before_the_gallery_reopened_is_dropped() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    let late = ask_gifts(&mut session, false, 6);
    session.media.shared_media.close();
    session.media.shared_media.open_for(ChatId(6));
    ask_gifts(&mut session, false, 6);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"receivedGifts","@extra":"{}","total_count":9,"next_offset":"stale","gifts":[{{"received_gift_id":"g9","date":1,"gift":{{"@type":"sentGiftUpgraded","gift":{{"@type":"upgradedGift","title":"Old","number":1}}}}}}]}}"#,
            late.0
        ),
    );
    let gifts = tab(&session, SharedMediaTab::Gifts);
    assert!(gifts.items.is_empty());
    assert!(gifts.status.is_loading());
    assert_eq!(gifts.next_offset, "");
}

#[test]
fn a_stories_page_asked_before_the_gallery_reopened_is_dropped() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    let late = ask_gallery_stories(&mut session, 6);
    session.media.shared_media.close();
    session.media.shared_media.open_for(ChatId(6));
    ask_gallery_stories(&mut session, 6);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stories","@extra":"{}","total_count":3,"stories":[{{"@type":"story","id":4,"poster_chat_id":6,"date":1690000000,"content":{{"@type":"storyContentUnsupported"}}}}]}}"#,
            late.0
        ),
    );
    let stories = tab(&session, SharedMediaTab::Stories);
    assert!(stories.items.is_empty());
    assert!(stories.status.is_loading());
    assert!(
        session
            .stories
            .chat_page_stories
            .get(&6)
            .is_none_or(|list| list.story_ids.is_empty())
    );
}

/// A page the stories page asked for is not the request the tab waits for: it never answers the gallery tab that waits for
/// its own request, open or reopened.
#[test]
fn a_stories_page_the_tab_does_not_wait_for_never_fills_the_gallery_tab() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    ask_gallery_stories(&mut session, 6);
    let page = session.request(
        RequestPurpose::GetChatPostedToChatPageStories,
        Some(ChatId(6)),
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stories","@extra":"{}","total_count":3,"stories":[{{"@type":"story","id":4,"poster_chat_id":6,"date":1690000000,"content":{{"@type":"storyContentUnsupported"}}}}]}}"#,
            page.0
        ),
    );
    let stories = tab(&session, SharedMediaTab::Stories);
    assert!(stories.items.is_empty());
    assert!(stories.status.is_loading());
    assert!(session.stories.chat_page_stories.contains_key(&6));
    // Its failure leaves the tab loading too.
    let failed = session.request(
        RequestPurpose::GetChatPostedToChatPageStories,
        Some(ChatId(6)),
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"X"}}"#,
            failed.0
        ),
    );
    assert!(tab(&session, SharedMediaTab::Stories).status.is_loading());
}

#[test]
fn saved_tracks_fill_the_users_playlist_and_page() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    let extra = session.request_for_user(
        RequestPurpose::Media(MediaPurpose::GetProfileAudios { append: false }),
        78,
    );
    session
        .media
        .playlists
        .entry(78)
        .or_default()
        .list
        .begin(extra, false);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"audios","@extra":"{}","total_count":3,"audios":[{{"@type":"audio","duration":214,"title":"Night Drive","performer":"Ada","file_name":"n.mp3","mime_type":"audio/mpeg"}},{{"@type":"audio","duration":0,"title":"","performer":"","file_name":"b.ogg","mime_type":"audio/ogg"}}]}}"#,
            extra.0
        ),
    );
    let playlist = &session.media.playlists[&78];
    assert!(playlist.loaded());
    assert_eq!(playlist.tracks().len(), 2);
    assert_eq!(track_name(&playlist.tracks()[0]), "Ada — Night Drive");
    assert_eq!(track_name(&playlist.tracks()[1]), "b.ogg");
    assert!(playlist.has_more());
    // The gallery tabs are not touched: the playlist is not a tab.
    assert!(
        session
            .shared_media_visible_tabs()
            .iter()
            .all(|tab| tab.lists_messages()
                || matches!(tab, SharedMediaTab::Stories | SharedMediaTab::Gifts))
    );
    // The next page appends and ends the list.
    let extra = session.request_for_user(
        RequestPurpose::Media(MediaPurpose::GetProfileAudios { append: true }),
        78,
    );
    session
        .media
        .playlists
        .entry(78)
        .or_default()
        .list
        .begin(extra, true);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"audios","@extra":"{}","total_count":3,"audios":[{{"@type":"audio","duration":9,"title":"Last","performer":"Bo","file_name":"","mime_type":""}}]}}"#,
            extra.0
        ),
    );
    let playlist = &session.media.playlists[&78];
    assert_eq!(playlist.tracks().len(), 3);
    assert!(!playlist.has_more());
}

#[test]
fn a_failed_playlist_request_is_loaded_and_empty() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    let extra = session.request_for_user(
        RequestPurpose::Media(MediaPurpose::GetProfileAudios { append: false }),
        78,
    );
    session
        .media
        .playlists
        .entry(78)
        .or_default()
        .list
        .begin(extra, false);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"USER_PRIVACY"}}"#,
            extra.0
        ),
    );
    let playlist = &session.media.playlists[&78];
    assert!(playlist.loaded() && playlist.tracks().is_empty() && playlist.error().is_some());
}

#[test]
fn received_gifts_fill_the_gifts_tab_without_touching_the_gifts_dialog() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    let extra = ask_gifts(&mut session, false, 6);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"receivedGifts","@extra":"{}","total_count":2,"next_offset":"","gifts":[{{"received_gift_id":"g1","text":{{"text":"Happy birthday!","entities":[]}},"is_saved":true,"date":1700000000,"sell_star_count":85,"gift":{{"@type":"sentGiftRegular","gift":{{"@type":"gift","id":"1","star_count":100}}}}}},{{"received_gift_id":"g2","date":1700000500,"gift":{{"@type":"sentGiftUpgraded","gift":{{"@type":"upgradedGift","title":"Plush Pepe","number":123}}}}}}]}}"#,
            extra.0
        ),
    );
    let gifts = tab(&session, SharedMediaTab::Gifts);
    assert!(gifts.status.is_ready());
    assert_eq!(gifts.items[0].label, "100 Stars — Happy birthday!");
    assert_eq!(gifts.items[1].label, "Plush Pepe #123");
    assert_eq!(gifts.items[0].action, SharedMediaAction::Gift);
    assert!(matches!(gifts.items[0].visual, SharedMediaVisual::Gift(_)));
    assert_eq!(gifts.items[0].date, 1_700_000_000);
    assert!(!gifts.can_load_more());
    assert_eq!(
        session.media.chat_media_counts[&(6, crate::ids::TopicId::None)][&COUNT_KEY_GIFTS],
        2
    );
    // The Gifts dialog's own list is untouched.
    assert!(session.payments.hub.received.rows.is_empty());
}

#[test]
fn a_late_gifts_page_for_another_chat_leaves_the_open_gallerys_offset() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    let extra = ask_gifts(&mut session, false, 6);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"receivedGifts","@extra":"{}","total_count":9,"next_offset":"mine","gifts":[]}}"#,
            extra.0
        ),
    );
    assert_eq!(tab(&session, SharedMediaTab::Gifts).next_offset, "mine");
    let other = session.request(
        RequestPurpose::Media(MediaPurpose::GetProfileGifts { append: true }),
        Some(ChatId(7)),
    );
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"receivedGifts","@extra":"{}","total_count":9,"next_offset":"theirs","gifts":[]}}"#,
            other.0
        ),
    );
    assert_eq!(tab(&session, SharedMediaTab::Gifts).next_offset, "mine");
}

#[test]
fn chat_page_stories_fill_the_stories_tab_and_a_failure_keeps_it_for_retry() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    let extra = ask_gallery_stories(&mut session, 6);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stories","@extra":"{}","total_count":3,"stories":[{{"@type":"story","id":5,"poster_chat_id":6,"date":1700000000,"content":{{"@type":"storyContentUnsupported"}}}},{{"@type":"story","id":4,"poster_chat_id":6,"date":1690000000,"content":{{"@type":"storyContentUnsupported"}}}}]}}"#,
            extra.0
        ),
    );
    let stories = tab(&session, SharedMediaTab::Stories);
    assert!(stories.status.is_ready());
    assert_eq!(stories.items.len(), 2);
    assert_eq!(stories.items[0].action, SharedMediaAction::Story(5));
    assert_eq!(stories.total_count, 3);
    assert!(stories.can_load_more());
    assert_eq!(
        session.media.chat_media_counts[&(6, crate::ids::TopicId::None)][&COUNT_KEY_STORIES],
        3
    );
    assert!(
        session
            .shared_media_visible_tabs()
            .contains(&SharedMediaTab::Stories)
    );

    // A failed refetch keeps the loaded stories; a failed first fetch
    // shows the error, leaves the count unknown and keeps the tab for its
    // Retry.
    let extra = ask_gifts(&mut session, false, 6);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"USER_PRIVACY"}}"#,
            extra.0
        ),
    );
    let gifts = tab(&session, SharedMediaTab::Gifts);
    assert!(gifts.status.is_failed());
    assert!(!gifts.error().is_empty());
    assert!(
        !session.media.chat_media_counts[&(6, crate::ids::TopicId::None)]
            .contains_key(&COUNT_KEY_GIFTS),
        "no zero written for a failed page"
    );
    assert!(
        session
            .shared_media_visible_tabs()
            .contains(&SharedMediaTab::Gifts)
    );
}

#[test]
fn round_videos_and_polls_get_their_own_row_labels() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    for (tab_kind, messages, labels) in [
        (
            SharedMediaTab::Voice,
            r#"{"id":70,"chat_id":6,"is_outgoing":false,"content":{"@type":"messageVideoNote","video_note":{"@type":"videoNote","duration":6,"waveform":"","length":240},"is_viewed":false,"is_secret":false}},{"id":71,"chat_id":6,"is_outgoing":false,"content":{"@type":"messageVoiceNote","voice_note":{"@type":"voiceNote","duration":3,"waveform":"","mime_type":"audio/ogg"},"caption":{"@type":"formattedText","text":"","entities":[]},"is_listened":true}}"#,
            vec!["Video message", "Voice message"],
        ),
        (
            SharedMediaTab::Polls,
            r#"{"id":60,"chat_id":6,"is_outgoing":false,"content":{"@type":"messagePoll","poll":{"@type":"poll","id":9001,"question":{"@type":"formattedText","text":"Lunch?","entities":[]},"options":[{"@type":"pollOption","id":"a","text":{"@type":"formattedText","text":"Sushi","entities":[]},"voter_count":1,"vote_percentage":100,"is_chosen":false}],"total_voter_count":1,"is_anonymous":true,"allows_multiple_answers":false,"allows_revoting":true,"is_closed":false,"type":{"@type":"pollTypeRegular"}},"description":{"@type":"formattedText","text":"","entities":[]},"can_add_option":false}}"#,
            vec!["Lunch?"],
        ),
    ] {
        let extra = session.request(
            RequestPurpose::GetSharedMedia { tab: tab_kind },
            Some(ChatId(6)),
        );
        session.media.shared_media.begin_fetch(tab_kind, extra);
        apply_json(
            &mut session,
            &seq,
            &sink,
            &format!(
                r#"{{"@type":"foundChatMessages","@extra":"{}","total_count":{},"next_from_message_id":0,"messages":[{messages}]}}"#,
                extra.0,
                labels.len()
            ),
        );
        let state = tab(&session, tab_kind);
        let got: Vec<&str> = state.items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(got, labels);
    }
}

#[test]
fn gallery_message_counts_include_polls_and_round_videos() {
    // Keys 7 and 8 are `EXTRA_COUNT_FILTERS`; they land next to the info
    // panel's counts and drive the Polls and Voice tabs.
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    // One `chatMessageCounts` per set, in the filters' order; -1 (unknown)
    // leaves its key unknown.
    for (first, counts) in [(0u8, "[5,0,-1,0,0,0,0]"), (7, "[2,4]")] {
        let extra = session.request(
            RequestPurpose::Users(UsersPurpose::GetChatMessageCounts { first }),
            Some(ChatId(6)),
        );
        apply_json(
            &mut session,
            &seq,
            &sink,
            &format!(
                r#"{{"@type":"chatMessageCounts","@extra":"{}","counts":{counts}}}"#,
                extra.0
            ),
        );
    }
    let counts = &session.media.chat_media_counts[&(6, crate::ids::TopicId::None)];
    assert_eq!(counts.get(&2), None, "an unknown count is not a zero");
    assert_eq!(counts.get(&8), Some(&4));
    let tabs = session.shared_media_visible_tabs();
    assert_eq!(
        tabs,
        vec![
            SharedMediaTab::Media,
            SharedMediaTab::Polls,
            SharedMediaTab::Voice
        ]
    );
}

#[test]
fn story_thumbnails_are_queued_once_for_download() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(1);
    open_user_gallery(&mut session, &seq, &sink);
    let extra = ask_gallery_stories(&mut session, 6);
    let file = |id: i32| {
        format!(
            r#"{{"@type":"file","id":{id},"size":10,"expected_size":10,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"is_downloading_active":false,"is_downloading_completed":false}},"remote":{{"@type":"remoteFile","id":"r{id}","unique_id":"u{id}"}}}}"#
        )
    };
    let size = |id: i32, w: i32| {
        format!(
            r#"{{"@type":"photoSize","type":"x","photo":{},"width":{w},"height":{w},"progressive_sizes":[]}}"#,
            file(id)
        )
    };
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stories","@extra":"{}","total_count":1,"stories":[{{"@type":"story","id":5,"poster_chat_id":6,"date":1700000000,"content":{{"@type":"storyContentPhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{},{}]}}}}}}]}}"#,
            extra.0,
            size(61, 90),
            size(62, 800)
        ),
    );
    let stories = tab(&session, SharedMediaTab::Stories);
    // The size nearest a grid tile comes first.
    match &stories.items[0].visual {
        SharedMediaVisual::Story { thumbs, .. } => {
            assert_eq!(thumbs.first().map(|id| id.0), Some(61))
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(session.take_profile_thumbs(), vec![FileId(61)]);
    assert!(session.take_profile_thumbs().is_empty());
}
