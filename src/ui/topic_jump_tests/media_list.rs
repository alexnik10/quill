//! The shared media list (issue 1689): it loads older media while it is
//! scrolled, with no button, and gives every item near the view its small
//! picture.
use super::*;

/// The newest listed message; ids run down from here.
const NEWEST: i64 = 9_000;
const OLDEST: i64 = NEWEST - 399;
/// Added to a message id: the file of its small and of its full size.
const SMALL: i64 = 100_000;
const FULL: i64 = 200_000;
const PAGE: i64 = 100;

fn sized(kind: &str, side: i64, id: i64) -> Value {
    json!({"@type": "photoSize", "type": kind, "width": side, "height": side,
        "photo": file(id)})
}

fn thumbnail(id: i64) -> Value {
    json!({"@type": "thumbnail", "format": {"@type": "thumbnailFormatJpeg"},
        "width": 90, "height": 90, "file": file(id)})
}

fn text(text: String) -> Value {
    json!({"@type": "formattedText", "text": text, "entities": []})
}

/// The message `id` as the filter `filter` finds it.
fn listed(filter: &str, id: i64) -> Value {
    let caption = text(String::new());
    let content = match filter {
        "searchMessagesFilterDocument" => json!({"@type": "messageDocument", "caption": caption,
            "document": {"@type": "document", "file_name": "a.pdf",
                "mime_type": "application/pdf", "thumbnail": thumbnail(id + SMALL),
                "document": file(id + FULL)}}),
        "searchMessagesFilterAudio" => json!({"@type": "messageAudio", "caption": caption,
            "audio": {"@type": "audio", "duration": 60, "title": "Song", "performer": "Band",
                "file_name": "s.mp3", "mime_type": "audio/mpeg",
                "album_cover_thumbnail": thumbnail(id + SMALL), "audio": file(id + FULL)}}),
        "searchMessagesFilterVideo" => json!({"@type": "messageVideo", "caption": caption,
            "has_spoiler": false, "is_secret": false,
            "video": {"@type": "video", "duration": 3, "width": 640, "height": 480,
                "file_name": "v.mp4", "mime_type": "video/mp4",
                "thumbnail": thumbnail(id + SMALL), "video": file(id + FULL)}}),
        "searchMessagesFilterAnimation" => {
            json!({"@type": "messageAnimation", "caption": caption,
            "has_spoiler": false, "is_secret": false,
            "animation": {"@type": "animation", "duration": 2, "width": 320, "height": 240,
                "file_name": "g.mp4", "mime_type": "video/mp4",
                "thumbnail": thumbnail(id + SMALL), "animation": file(id + FULL)}})
        }
        "searchMessagesFilterUrl" => json!({"@type": "messageText",
            "text": {"@type": "formattedText", "text": "https://example.org/a",
                "entities": [{"@type": "textEntity", "offset": 0, "length": 21,
                    "type": {"@type": "textEntityTypeUrl"}}]},
            "link_preview": {"@type": "linkPreview", "url": "https://example.org/a",
                "display_url": "example.org/a", "site_name": "Example", "title": "A page",
                "description": text(String::new()),
                "type": {"@type": "linkPreviewTypeArticle",
                    "photo": {"@type": "photo", "sizes": [sized("m", 320, id + SMALL)]}}}}),
        _ => json!({"@type": "messagePhoto", "caption": caption,
            "has_spoiler": false, "is_secret": false,
            "photo": {"@type": "photo",
                "sizes": [sized("m", 320, id + SMALL), sized("y", 1280, id + FULL)]}}),
    };
    let mut message = message(id);
    message["content"] = content;
    message
}

/// 400 messages under every media filter, a page at a time. An older page is
/// refused when `refuse_older`.
fn library(refuse_older: bool) -> impl Fn(&Value) -> Option<Value> {
    move |ask: &Value| {
        if ask["@type"] != "searchChatMessages" {
            return None;
        }
        let filter = ask["filter"]["@type"].as_str()?;
        // The header's pins and mentions are the forum's own.
        if filter.ends_with("Pinned") || filter.ends_with("Mention") || filter.ends_with("Empty") {
            return None;
        }
        let from = ask["from_message_id"].as_i64().unwrap_or(0);
        if from != 0 && refuse_older {
            return Some(json!({"@type": "error", "code": 500, "message": "no"}));
        }
        let first = if from == 0 { NEWEST } else { from - 1 };
        let ids: Vec<i64> = (OLDEST..=first).rev().take(PAGE as usize).collect();
        let next = ids.last().copied().filter(|id| *id > OLDEST).unwrap_or(0);
        Some(json!({"@type": "foundChatMessages", "total_count": 400,
            "messages": ids.iter().map(|id| listed(filter, *id)).collect::<Vec<_>>(),
            "next_from_message_id": next}))
    }
}

fn open_list(cx: &mut TestAppContext, tab: SharedMediaTab, refuse_older: bool) -> Forum {
    let mut forum = Forum::new(cx);
    forum.custom = Some(Box::new(library(refuse_older)));
    // The wheel moves the list at once, with no glide to wait out.
    forum.vcx.update(|_, cx| cx.set_reduce_motion(true));
    forum.open_forum();
    forum.open_group_media(tab);
    forum
}

impl Forum {
    /// The files asked for that belong to the listed library.
    fn downloads(&mut self) -> Vec<i64> {
        self.sent()
            .iter()
            .filter(|ask| ask["@type"] == "downloadFile")
            .filter_map(|ask| ask["file_id"].as_i64())
            .filter(|id| *id >= SMALL)
            .collect()
    }

    fn cancelled(&mut self) -> Vec<i64> {
        self.sent()
            .iter()
            .filter(|ask| ask["@type"] == "cancelDownloadFile")
            .filter_map(|ask| ask["file_id"].as_i64())
            .collect()
    }

    fn older_asks(&mut self) -> Vec<i64> {
        self.sent()
            .iter()
            .filter(|ask| ask["@type"] == "searchChatMessages")
            .filter_map(|ask| ask["from_message_id"].as_i64())
            .filter(|from| *from != 0)
            .collect()
    }

    fn listed_len(&mut self) -> usize {
        self.app.read_with(&self.vcx, |app, _| {
            let gallery = &app.session().expect("session").media.shared_media;
            gallery
                .tab_at(gallery.active_tab)
                .map_or(0, |tab| tab.items.len())
        })
    }

    /// The reader turns the wheel by `by` pixels over the list.
    fn wheel(&mut self, over: &'static str, by: f32) {
        self.serve();
        let at = self
            .vcx
            .debug_bounds(over)
            .unwrap_or_else(|| panic!("`{over}` is not on screen"))
            .center();
        self.wheel_at(at, by);
    }

    fn wheel_at(&mut self, at: gpui_kit::Point<gpui_kit::Pixels>, by: f32) {
        self.vcx.simulate_event(gpui_kit::ScrollEvent {
            position: at,
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-by))),
            ..Default::default()
        });
        self.serve();
    }

    /// The top of `selector` on screen.
    fn top(&mut self, selector: &str) -> Option<f32> {
        self.serve();
        let selector: &'static str = selector.to_string().leak();
        self.vcx
            .debug_bounds(selector)
            .map(|bounds| bounds.top().as_f32())
    }
}

#[gpui_kit::test]
fn older_media_loads_while_scrolling_and_the_place_stays(cx: &mut TestAppContext) {
    let mut forum = open_list(cx, SharedMediaTab::Photos, false);
    assert_eq!(forum.listed_len(), 100);
    assert_eq!(forum.older_asks(), Vec::<i64>::new(), "far from the end");
    // Within two screens of the end of the first page, not yet at it.
    forum.wheel("shared-media-tile-9000", 2000.);
    assert_eq!(forum.older_asks(), vec![NEWEST - 99]);
    assert_eq!(forum.listed_len(), 200);
    let tile = (OLDEST..=NEWEST)
        .find(|id| forum.top(&format!("shared-media-tile-{id}")).is_some())
        .expect("a tile on screen");
    let before = forum.top(&format!("shared-media-tile-{tile}"));
    forum.serve();
    assert_eq!(forum.top(&format!("shared-media-tile-{tile}")), before);
}

#[gpui_kit::test]
fn tiles_near_the_view_get_their_small_picture_only(cx: &mut TestAppContext) {
    for tab in [
        SharedMediaTab::Photos,
        SharedMediaTab::Videos,
        SharedMediaTab::Gifs,
    ] {
        let mut forum = open_list(cx, tab, false);
        let asked = forum.downloads();
        assert!(asked.contains(&(NEWEST + SMALL)), "{tab:?}: {asked:?}");
        assert!(
            asked.iter().all(|id| *id < FULL),
            "{tab:?}: a full file was asked: {asked:?}"
        );
        // Far down the page: nobody is near it.
        assert!(!asked.contains(&(NEWEST - 90 + SMALL)), "{tab:?}");
    }
}

#[gpui_kit::test]
fn list_rows_get_their_small_picture(cx: &mut TestAppContext) {
    for tab in [
        SharedMediaTab::Files,
        SharedMediaTab::Music,
        SharedMediaTab::Links,
    ] {
        let mut forum = open_list(cx, tab, false);
        let asked = forum.downloads();
        assert!(asked.contains(&(NEWEST + SMALL)), "{tab:?}: {asked:?}");
        assert!(asked.iter().all(|id| *id < FULL), "{tab:?}: {asked:?}");
        assert!(!asked.contains(&(NEWEST - 90 + SMALL)), "{tab:?}");
    }
}

#[gpui_kit::test]
fn an_arrived_thumbnail_is_drawn_in_its_row(cx: &mut TestAppContext) {
    let mut forum = open_list(cx, SharedMediaTab::Files, false);
    let root = forum
        .app
        .read_with(&forum.vcx, |app, _| {
            app.media_display_roots().first().cloned()
        })
        .expect("a media root");
    std::fs::create_dir_all(&root).expect("the root");
    let path = root.join("thumb.jpg");
    std::fs::write(&path, b"jpg").expect("a file");
    let mut done = file(NEWEST + SMALL);
    done["local"]["path"] = json!(path.to_str());
    done["local"]["is_downloading_completed"] = json!(true);
    forum.take(json!({"@type": "updateFile", "file": done}));
    forum.serve();
    assert!(
        forum
            .vcx
            .debug_bounds("shared-media-row-thumb-9000")
            .is_some()
    );
}

#[gpui_kit::test]
fn thumbnails_scrolled_past_or_closed_are_cancelled(cx: &mut TestAppContext) {
    let mut forum = open_list(cx, SharedMediaTab::Photos, false);
    forum.wheel("shared-media-tile-9000", 1800.);
    let cancelled = forum.cancelled();
    assert!(cancelled.contains(&(NEWEST + SMALL)), "{cancelled:?}");
    let still = forum.downloads();
    let far = *still.last().expect("asked for the tiles now in view");
    forum.update(|app, _, cx| app.close_shared_media_ui(cx));
    assert!(forum.cancelled().contains(&far));
}

#[gpui_kit::test]
fn thumbnails_ignore_the_automatic_download_settings(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.custom = Some(Box::new(library(false)));
    forum.update(|app, _, cx| {
        let session = &mut app.live.as_mut().expect("live").driver.session;
        session.settings.media_prefs.data_saver = true;
        cx.notify();
    });
    forum.open_forum();
    forum.open_group_media(SharedMediaTab::Photos);
    assert!(forum.downloads().contains(&(NEWEST + SMALL)));
}

#[gpui_kit::test]
fn a_refused_older_page_offers_retry(cx: &mut TestAppContext) {
    for tab in [SharedMediaTab::Photos, SharedMediaTab::Files] {
        let mut forum = open_list(cx, tab, true);
        let over = if tab == SharedMediaTab::Photos {
            "shared-media-tile-9000"
        } else {
            "shared-media-item-9000"
        };
        let at = forum.vcx.debug_bounds(over).expect("on screen").center();
        forum.wheel(over, 100_000.);
        assert_eq!(
            forum.older_asks().len(),
            1,
            "{tab:?}: not retried by itself"
        );
        forum.custom = Some(Box::new(library(false)));
        // The row is under the last items.
        forum.wheel_at(at, 100_000.);
        let button = forum
            .vcx
            .debug_bounds("shared-media-retry-more")
            .unwrap_or_else(|| panic!("{tab:?}: no retry"))
            .center();
        forum
            .vcx
            .simulate_click(button, gpui_kit::Modifiers::default());
        forum.serve();
        assert_eq!(forum.listed_len(), 200, "{tab:?}");
    }
}
