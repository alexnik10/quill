//! State reducer tests: stickers.
use super::common::*;
use super::*;
use crate::telegram::envelope::DocumentContent;

#[test]
fn s8_sticker_backend_purpose_gated_dispatch() {
    let (mut with_purpose, sink) = session();
    let seq = AtomicU64::new(0);

    // Trending sets land under GetTrendingStickerSets.
    let extra = with_purpose.request(RequestPurpose::GetTrendingStickerSets, None);
    with_purpose
        .stickers
        .stickers
        .lists
        .trending
        .begin_with(extra);
    with_purpose.stickers.stickers.trending.ask(extra, 0);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"trendingStickerSets","total_count":1,"is_premium":true,"sets":[{{"@type":"stickerSetInfo","id":"77","title":"Demo","name":"DemoStickers","thumbnail":null,"thumbnail_outline":null,"is_owned":false,"is_installed":false,"is_archived":false,"is_official":true,"sticker_type":{{"@type":"stickerTypeRegular"}},"needs_repainting":false,"is_allowed_as_chat_emoji_status":false,"is_viewed":false,"size":2,"covers":[]}}],"@extra":"{}"}}"#,
            extra.0
        ),
    );
    assert_eq!(with_purpose.stickers.stickers.trending.sets.len(), 1);
    assert_eq!(with_purpose.stickers.stickers.trending.sets[0].id, 77);
    assert!(with_purpose.stickers.stickers.trending.is_premium);

    // A stray trendingStickerSets (no matching purpose) is ignored.
    let (mut without_purpose, sink2) = session();
    let seq2 = AtomicU64::new(0);
    apply_json(
        &mut without_purpose,
        &seq2,
        &sink2,
        r#"{"@type":"trendingStickerSets","total_count":1,"is_premium":false,"sets":[]}"#,
    );
    assert!(without_purpose.stickers.stickers.trending.sets.is_empty());

    // Favorites arrive as the bare `stickers` type under
    // GetFavoriteStickers.
    let extra = with_purpose.request(RequestPurpose::GetFavoriteStickers, None);
    with_purpose
        .stickers
        .stickers
        .lists
        .favorites
        .begin_with(extra);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stickers","stickers":[{{"@type":"sticker","id":"9001","set_id":"77","width":512,"height":512,"emoji":"😀","format":{{"@type":"stickerFormatWebp"}},"full_type":{{"@type":"stickerFullTypeRegular","premium_animation":null}},"thumbnail":null,"sticker":null}}],"@extra":"{}"}}"#,
            extra.0
        ),
    );
    assert_eq!(with_purpose.stickers.stickers.favorites.len(), 1);
    assert_eq!(with_purpose.stickers.stickers.favorites[0].emoji, "😀");

    // searchStickerSets answers with `stickerSets` under
    // SearchStickerSets (not the installed-sets slot).
    let extra = with_purpose.request(RequestPurpose::SearchStickerSets, None);
    with_purpose
        .stickers
        .stickers
        .lists
        .search
        .begin_with(extra);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"stickerSets","total_count":1,"sets":[{{"@type":"stickerSetInfo","id":"78","title":"Cats","name":"CatsStickers","thumbnail":null,"thumbnail_outline":null,"is_owned":false,"is_installed":false,"is_archived":false,"is_official":false,"sticker_type":{{"@type":"stickerTypeRegular"}},"needs_repainting":false,"is_allowed_as_chat_emoji_status":false,"is_viewed":true,"size":5,"covers":[]}}],"@extra":"{}"}}"#,
            extra.0
        ),
    );
    assert_eq!(with_purpose.stickers.stickers.search.sets.len(), 1);
    assert_eq!(with_purpose.stickers.stickers.search.sets[0].id, 78);
    assert!(with_purpose.stickers.stickers.sets.is_empty());

    // A removeFavoriteSticker `ok` clears the favorites cache.
    let extra = with_purpose.request(RequestPurpose::RemoveFavoriteSticker, None);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0),
    );
    assert!(with_purpose.stickers.stickers.favorites.is_empty());

    // A changeStickerSet `ok` drops the installed-sets cache so the
    // panel refetches the authoritative list.
    with_purpose.stickers.stickers.sets =
        vec![with_purpose.stickers.stickers.trending.sets[0].clone()];
    let extra = with_purpose.request(RequestPurpose::ChangeStickerSet, None);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0),
    );
    assert!(with_purpose.stickers.stickers.sets.is_empty());
}

#[test]
fn s9_gif_backend_purpose_gated_dispatch() {
    let (mut with_purpose, sink) = session();
    let seq = AtomicU64::new(0);

    // First search page lands in `GifPanel` under GetGifSearchResults
    // (not the composer's inline_query slot).
    let extra = with_purpose.request(
        RequestPurpose::Stickers(StickersPurpose::GetGifSearchResults { first_page: true }),
        None,
    );
    with_purpose.stickers.gifs.search_begun("cat".into());
    with_purpose.stickers.gifs.search_sent(extra);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"inlineQueryResults","inline_query_id":7,"button":null,"results":[{{"@type":"inlineQueryResultAnimation","id":"g1","title":"cat","animation":{{"@type":"animation","duration":2,"width":240,"height":140,"file_name":"c.gif","mime_type":"image/gif","animation":{{"@type":"file","id":101,"size":12,"expected_size":12,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"r","unique_id":"u","is_uploading_active":false,"is_uploading_completed":false,"uploaded_size":0}}}},"thumbnail":null,"has_stickers":false}}}}],"next_offset":"50","@extra":"{}"}}"#,
            extra.0
        ),
    );
    assert_eq!(with_purpose.stickers.gifs.search_results().len(), 1);
    assert_eq!(
        with_purpose.stickers.gifs.search_results()[0].file_id.0,
        101
    );
    assert_eq!(with_purpose.stickers.gifs.search_next_offset(), "50");
    assert!(with_purpose.bots.inline_query.is_none());

    // Second page appends new entries (deduped by file id) and
    // refreshes the offset.
    let extra = with_purpose.request(
        RequestPurpose::Stickers(StickersPurpose::GetGifSearchResults { first_page: false }),
        None,
    );
    with_purpose.stickers.gifs.search_page_asked("50".into());
    with_purpose.stickers.gifs.search_sent(extra);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"inlineQueryResults","inline_query_id":7,"button":null,"results":[{{"@type":"inlineQueryResultAnimation","id":"g1","title":"cat","animation":{{"@type":"animation","duration":2,"width":240,"height":140,"file_name":"c.gif","mime_type":"image/gif","animation":{{"@type":"file","id":101}},"thumbnail":null,"has_stickers":false}}}},{{"@type":"inlineQueryResultAnimation","id":"g2","title":"dog","animation":{{"@type":"animation","duration":3,"width":200,"height":200,"file_name":"d.gif","mime_type":"image/gif","animation":{{"@type":"file","id":102}},"thumbnail":null,"has_stickers":false}}}}],"next_offset":"","@extra":"{}"}}"#,
            extra.0
        ),
    );
    // g1 (file 101) was already on page one — deduped; g2 (file 102)
    // appends; the offset advances to "" (exhausted).
    assert_eq!(with_purpose.stickers.gifs.search_results().len(), 2);
    assert_eq!(
        with_purpose.stickers.gifs.search_results()[1].file_id.0,
        102
    );
    assert_eq!(with_purpose.stickers.gifs.search_next_offset(), "");

    // A stray inlineQueryResults (no matching purpose) is ignored.
    let (mut without_purpose, sink2) = session();
    let seq2 = AtomicU64::new(0);
    apply_json(
        &mut without_purpose,
        &seq2,
        &sink2,
        r#"{"@type":"inlineQueryResults","inline_query_id":7,"button":null,"results":[],"next_offset":"9"}"#,
    );
    assert!(without_purpose.stickers.gifs.search_results().is_empty());

    // An addSavedAnimation `ok` clears the saved-GIF cache so it
    // refetches the server-confirmed list.
    let found = with_purpose.stickers.gifs.search_results().to_vec();
    seed_saved(&mut with_purpose.stickers.gifs, found);
    let extra = with_purpose.request(RequestPurpose::AddSavedAnimation, None);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0),
    );
    assert!(with_purpose.stickers.gifs.animations.is_empty());

    // A removeSavedAnimation `ok` invalidates the same way.
    let found = with_purpose.stickers.gifs.search_results().to_vec();
    seed_saved(&mut with_purpose.stickers.gifs, found);
    let extra = with_purpose.request(RequestPurpose::RemoveSavedAnimation, None);
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        &format!(r#"{{"@type":"ok","@extra":"{}"}}"#, extra.0),
    );
    assert!(with_purpose.stickers.gifs.animations.is_empty());

    // updateAnimationSearchParameters stores provider + emojis.
    apply_json(
        &mut with_purpose,
        &seq,
        &sink,
        r#"{"@type":"updateAnimationSearchParameters","provider":"Tenor","emojis":["😀","🎉"]}"#,
    );
    assert_eq!(with_purpose.stickers.gifs.search_provider, "Tenor");
    assert_eq!(with_purpose.stickers.gifs.provider_emojis, vec!["😀", "🎉"]);
}

#[test]
fn sound_list_refetch_prunes_file_ids() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    session.settings.sound_file_ids.insert(91, 7); // dropped from the list
    session.settings.sound_file_ids.insert(92, 8); // still saved
    let extra = session.request(RequestPurpose::GetSavedNotificationSounds, None);
    session.settings.saved_sounds.begin_with(extra);
    let sound_file = r#"{"@type":"file","id":92,"size":12,"expected_size":12,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"r","unique_id":"u","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":12}}"#;
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"notificationSounds","notification_sounds":[{{"@type":"notificationSound","id":8,"duration":2,"date":0,"title":"Chime","data":"","sound":{}}}],"@extra":"{}"}}"#,
            sound_file, extra.0
        ),
    );
    assert!(session.settings.saved_sounds.data().is_some());
    assert!(!session.settings.sound_file_ids.contains_key(&91));
    assert_eq!(session.settings.sound_file_ids.get(&92), Some(&8));
}

#[test]
fn a_sound_list_answer_older_than_the_stale_mark_is_dropped() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let old = session.request(RequestPurpose::GetSavedNotificationSounds, None);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateSavedNotificationSounds","notification_sound_ids":["1"]}"#,
    );
    assert!(session.saved_sounds_owed());
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"notificationSounds","notification_sounds":[],"@extra":"{}"}}"#,
            old.0
        ),
    );
    assert!(
        session.saved_sounds_owed() && session.settings.saved_sounds.data().is_none(),
        "the older answer must not clear the mark"
    );
    assert!(
        !session
            .requests
            .has_purpose(RequestPurpose::GetSavedNotificationSounds)
    );
}

#[test]
fn message_emoji_packs_are_distinct_and_skip_unresolved_emoji() {
    use crate::telegram::envelope::{StickerFormat, StickerItem, TextContent};
    use crate::text::{TextEntity, TextEntityKind};
    let (mut session, _) = session();
    let sticker = |emoji_id: i64, set_id: i64| StickerItem {
        custom_emoji_id: Some(emoji_id),
        id: emoji_id,
        set_id,
        emoji: String::new(),
        width: 64,
        height: 64,
        format: StickerFormat::Webp,
        file_id: crate::ids::FileId(1),
        thumb_file_id: None,
        thumb_width: 0,
        thumb_height: 0,
        premium: None,
    };
    session.stickers.emoji.custom_emoji_stickers =
        vec![sticker(1, 70), sticker(2, 70), sticker(3, 71)].into();
    let entity = |id: i64, at: usize| TextEntity {
        utf8_start: at,
        utf8_end: at + 1,
        kind: TextEntityKind::CustomEmoji {
            custom_emoji_id: id,
        },
    };
    let content = MessageContent::Text(TextContent {
        text: "abcd".into(),
        // Emoji 9 has no sticker yet.
        entities: vec![entity(1, 0), entity(2, 1), entity(3, 2), entity(9, 3)],
        link_preview: None,
        link_preview_options: None,
        animated: None,
    });
    assert_eq!(session.message_emoji_pack_ids(&content), vec![70, 71]);
    // A caption's custom emoji count too.
    let MessageContent::Text(text) = &content else {
        panic!("text");
    };
    let caption = MessageContent::Document(DocumentContent {
        caption: text.text.clone(),
        caption_entities: text.entities.clone(),
        file_name: "a.txt".into(),
        mime_type: "text/plain".into(),
        file_id: crate::ids::FileId(2),
        thumbnail: None,
        minithumbnail: None,
        size: 0,
    });
    assert_eq!(session.message_emoji_pack_ids(&caption), vec![70, 71]);
    assert!(
        session
            .message_emoji_pack_ids(&MessageContent::Text("plain".into()))
            .is_empty()
    );
}

#[test]
fn gif_panel_downloads_stills_then_preview_loops_then_unpreviewed_clips() {
    let (mut session, _sink) = session();
    let gif = |file: i32, thumb: Option<i32>, still: bool| AnimationItem {
        duration: 2,
        width: 320,
        height: 180,
        file_name: "clip.mp4".into(),
        mime_type: "video/mp4".into(),
        file_id: FileId(file),
        thumb: crate::telegram::envelope::Thumb::of(thumb.map(FileId), 160, 90, still),
        minithumbnail: None,
    };
    seed_saved(
        &mut session.stickers.gifs,
        vec![
            // An MP4 preview loop: the loop plays, the GIF itself waits.
            gif(1, Some(11), false),
            // A still JPEG and no loop: the GIF itself plays.
            gif(2, Some(12), true),
            // Nothing but the GIF.
            gif(3, None, true),
        ],
    );
    // A closed panel fetches nothing.
    assert!(session.gif_panel_file_ids_to_download().is_empty());
    session.stickers.gifs.open = true;
    assert_eq!(
        session.gif_panel_file_ids_to_download(),
        vec![FileId(12), FileId(11), FileId(2), FileId(3)]
    );
    // Without autoplay only the stills.
    session.settings.media_prefs.autoplay_gifs = false;
    assert_eq!(session.gif_panel_file_ids_to_download(), vec![FileId(12)]);
}

/// Round 7, 2c: "Attached Stickers" opens its box loading (set 0). A failed
/// request fails that box instead of leaving it spinning, and only the
/// request the box waits for may answer it.
#[test]
fn attached_sticker_sets_fail_the_box_and_drop_an_earlier_answer() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let purpose = RequestPurpose::Stickers(StickersPurpose::GetAttachedStickerSets { file_id: 1 });
    let ask = |session: &mut Session| {
        let extra = session.request(purpose, None);
        session.stickers.sticker_set_view = Some(StickerSetView::loading(0, extra));
        session.stickers.stickers.attached = crate::state::AttachedSets::Asked(extra);
        extra
    };
    let stage = |session: &Session| {
        session
            .stickers
            .sticker_set_view
            .as_ref()
            .map(|v| v.stage.clone())
    };
    let failed = ask(&mut session);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"FILE_REFERENCE_EXPIRED"}}"#,
            failed.0
        ),
    );
    assert_eq!(stage(&session), Some(StickerSetViewStage::Failed));

    let earlier = ask(&mut session);
    let later = ask(&mut session);
    let sets = |extra: RequestId| {
        format!(
            r#"{{"@type":"stickerSets","total_count":0,"sets":[],"@extra":"{}"}}"#,
            extra.0
        )
    };
    apply_json(&mut session, &seq, &sink, &sets(earlier));
    assert_eq!(
        session.stickers.stickers.attached,
        crate::state::AttachedSets::Asked(later),
        "an earlier ask's answer"
    );
    apply_json(&mut session, &seq, &sink, &sets(later));
    assert_eq!(
        session.stickers.stickers.attached,
        crate::state::AttachedSets::Answered {
            request: later,
            first: None
        }
    );
}

/// A box already showing its set keeps it when a refetch fails (one sent
/// after a rename, an add or a remove that took); only a load fails it.
#[test]
fn a_failed_refetch_keeps_the_shown_sticker_set() {
    let (mut session, _sink) = session();
    let ready = StickerSetViewStage::Ready {
        title: "Cats".into(),
        name: "cats".into(),
        installed: true,
        is_emoji: false,
        is_owned: true,
        stickers: Vec::new(),
    };
    let mut view = StickerSetView::loading(5, RequestId(50));
    view.stage = ready.clone();
    session.stickers.sticker_set_view = Some(view);
    session.fail_sticker_set_view(RequestId(50));
    let stage = |session: &Session| {
        session
            .stickers
            .sticker_set_view
            .as_ref()
            .map(|v| v.stage.clone())
    };
    assert_eq!(stage(&session), Some(ready));
    session.stickers.sticker_set_view = Some(StickerSetView::loading(5, RequestId(51)));
    session.fail_sticker_set_view(RequestId(50));
    assert!(matches!(
        stage(&session),
        Some(StickerSetViewStage::Loading { .. })
    ));
    session.fail_sticker_set_view(RequestId(51));
    assert_eq!(stage(&session), Some(StickerSetViewStage::Failed));
}

/// An open box takes the answer of the refresh it asked after an edit, and
/// no other `getStickerSet` answer of that set.
#[test]
fn a_shown_sticker_set_takes_only_the_refresh_it_asked() {
    let (mut session, _sink) = session();
    let stage = |title: &str| StickerSetViewStage::Ready {
        title: title.into(),
        name: "cats".into(),
        installed: true,
        is_emoji: false,
        is_owned: true,
        stickers: Vec::new(),
    };
    let title = |session: &Session| match session.stickers.sticker_set_view.as_ref() {
        Some(StickerSetView {
            stage: StickerSetViewStage::Ready { title, .. },
            ..
        }) => title.clone(),
        _ => String::new(),
    };
    let mut view = StickerSetView::loading(5, RequestId(50));
    view.stage = stage("Cats");
    view.edits.need_refresh();
    view.edits.refreshing(RequestId(60));
    session.stickers.sticker_set_view = Some(view);
    // An answer nobody asked for, and the load that is over, change nothing.
    session.accept_sticker_set_view(RequestId(61), 5, stage("Stray"));
    session.accept_sticker_set_view(RequestId(50), 5, stage("Old load"));
    assert_eq!(title(&session), "Cats");
    // An edit confirmed meanwhile makes the refresh stale: it asks again.
    if let Some(view) = session.stickers.sticker_set_view.as_mut() {
        view.edits.need_refresh();
    }
    session.accept_sticker_set_view(RequestId(60), 5, stage("Stale"));
    assert_eq!(title(&session), "Cats");
    if let Some(view) = session.stickers.sticker_set_view.as_mut() {
        assert!(view.edits.refresh_needed());
        view.edits.refreshing(RequestId(62));
    }
    session.accept_sticker_set_view(RequestId(62), 5, stage("Fresh"));
    assert_eq!(title(&session), "Fresh");
    assert!(
        session
            .stickers
            .sticker_set_view
            .as_ref()
            .is_some_and(|view| !view.edits.busy() && !view.edits.refresh_needed())
    );
}

/// The saved list asked for and answered, as the driver would.
fn seed_saved(
    gifs: &mut crate::state::GifPanel,
    animations: Vec<crate::telegram::envelope::AnimationItem>,
) {
    gifs.saved_asked(RequestId(900));
    gifs.saved_answered(Some(RequestId(900)), animations);
}

fn saved_gif(id: i32) -> crate::telegram::envelope::AnimationItem {
    crate::telegram::envelope::AnimationItem {
        duration: 1,
        width: 1,
        height: 1,
        file_name: String::new(),
        mime_type: "video/mp4".into(),
        file_id: crate::ids::FileId(id),
        thumb: crate::telegram::envelope::Thumb::of(None, 0, 0, true),
        minithumbnail: None,
    }
}

#[test]
fn an_update_during_the_request_survives_its_answer_and_asks_again() {
    let mut gifs = crate::state::GifPanel::default();
    gifs.saved_asked(RequestId(1));
    // `updateSavedAnimations` while the request is out: the answer may
    // predate the change, so it is dropped and the list asked for again.
    gifs.saved_outdated();
    gifs.saved_answered(Some(RequestId(1)), vec![saved_gif(1)]);
    assert!(
        gifs.loaded() && gifs.saved_is_outdated(),
        "the list is asked for again"
    );
    assert_eq!(gifs.animations.len(), 1, "the list does not blank");
    // The failure of the ask that predates the change keeps the mark.
    gifs.saved_failed(RequestId(1));
    assert!(gifs.loaded() && gifs.saved_is_outdated());
    // A failure of the new ask keeps the list and counts as loaded until
    // the next opening.
    gifs.saved_asked(RequestId(2));
    gifs.saved_failed(RequestId(2));
    assert!(gifs.failed() && gifs.loaded());
    assert_eq!(gifs.animations.len(), 1);
    gifs.saved_retry();
    assert!(!gifs.failed() && !gifs.loaded());
}

#[test]
fn a_new_gif_search_starts_with_no_results_or_paging() {
    let mut gifs = crate::state::GifPanel::default();
    gifs.search_begun("cats".into());
    gifs.search_page_asked(String::new());
    gifs.search_sent(crate::ids::RequestId(1));
    gifs.search_page_answered(
        Some(crate::ids::RequestId(1)),
        vec![saved_gif(1)],
        "50".into(),
        true,
    );
    assert_eq!(gifs.search_results().len(), 1);
    assert_eq!(gifs.search_next_offset(), "50");
    // A different search replaces the results and the paging whole.
    gifs.search_begun("dogs".into());
    assert!(gifs.search_results().is_empty());
    assert_eq!(gifs.search_next_offset(), "");
    // Back on the saved GIFs there is no search to page.
    gifs.search_left();
    assert!(gifs.search_results().is_empty());
}

#[test]
fn only_the_trending_page_asked_last_lands() {
    use crate::state::{TrendingPage, TrendingSets};
    let set = |id: i64| StickerSetInfo {
        id,
        title: String::new(),
        name: String::new(),
        size: 1,
        is_installed: false,
        is_official: false,
        is_owned: false,
        covers: Vec::new(),
        cover_files: Vec::new(),
        is_viewed: false,
    };
    let mut trending = TrendingSets::default();
    trending.ask(RequestId(1), 0);
    assert!(trending.accept(Some(RequestId(1)), vec![set(1), set(2)], false, 5));
    assert_eq!(trending.page, TrendingPage::More { next: 2 });
    // The next page is asked, then a restart replaces it: the older page's
    // answer lands nowhere, and the restart replaces the list.
    trending.ask(RequestId(2), 2);
    trending.ask(RequestId(3), 0);
    assert!(!trending.accept(Some(RequestId(2)), vec![set(3), set(4)], false, 5));
    assert_eq!(trending.sets.len(), 2);
    assert!(trending.accept(Some(RequestId(3)), vec![set(7)], true, 1));
    assert_eq!(trending.sets.len(), 1);
    assert!(trending.is_premium);
    assert_eq!(trending.page, TrendingPage::End);
    // A failed page can be asked again from where it was.
    trending.ask(RequestId(4), 1);
    trending.failed(Some(RequestId(9)));
    assert!(matches!(trending.page, TrendingPage::Asking { .. }));
    trending.failed(Some(RequestId(4)));
    assert_eq!(trending.page, TrendingPage::More { next: 1 });
}
