//! The info panel's media while a topic is open (the reporter's second
//! point on issue 1689): the topic's counts and lists, the whole group's on
//! request, and never another topic's.
use super::*;

/// Index of the rows in `MEDIA_COUNT_FILTERS`.
const PHOTO_ROW: &str = "info-media-count-0";
const GIF_ROW: &str = "info-media-count-6";

impl Forum {
    fn click(&mut self, selector: &'static str) {
        self.serve();
        let at = self
            .vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("`{selector}` is not on screen"))
            .center();
        self.vcx.simulate_click(at, gpui_kit::Modifiers::default());
        self.serve();
    }

    fn drawn(&mut self, selector: &'static str) -> bool {
        self.serve();
        self.vcx.debug_bounds(selector).is_some()
    }

    /// The header's info button.
    fn click_info(&mut self) {
        use gpui_kit::test::TestWindowExt as _;
        self.serve();
        let at = self
            .vcx
            .update(|window, _| window.find("chat-info-toggle").bounds().center());
        self.vcx.simulate_click(at, gpui_kit::Modifiers::default());
        self.serve();
    }

    /// The photos the open gallery lists, oldest first.
    fn gallery(&mut self) -> Option<Vec<i64>> {
        self.serve();
        self.app.read_with(&self.vcx, |app, _| {
            let gallery = &app.session()?.media.shared_media;
            gallery.chat_id()?;
            let mut ids: Vec<i64> = gallery
                .tab_at(gallery.active_tab)?
                .items
                .iter()
                .map(|item| item.message_id.0)
                .collect();
            ids.sort_unstable();
            Some(ids)
        })
    }

    fn count(&mut self, key: u8) -> Option<i32> {
        self.serve();
        self.app.read_with(&self.vcx, |app, _| {
            let session = app.session()?;
            let scope = session.media_scope(FORUM);
            session
                .media
                .chat_media_counts
                .get(&(FORUM.0, scope))?
                .get(&key)
                .copied()
        })
    }

    /// The topic the last request of `kind` named, `None` for the group.
    fn asked_topic(&mut self, kind: &str) -> Option<i64> {
        let ask = self
            .sent()
            .into_iter()
            .rfind(|ask| ask["@type"] == kind)
            .unwrap_or_else(|| panic!("no {kind}"));
        ask["topic_id"]["forum_topic_id"].as_i64()
    }
}

#[gpui_kit::test]
fn an_open_topics_panel_counts_and_lists_that_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    assert_eq!(
        forum.asked_topic("getChatMessageCounts"),
        Some(PHOTOS.into())
    );
    assert_eq!(forum.count(0), Some(2), "the topic's two photos");
    assert!(forum.drawn(PHOTO_ROW) && forum.drawn(GIF_ROW));
    forum.click(PHOTO_ROW);
    assert_eq!(forum.asked_topic("searchChatMessages"), Some(PHOTOS.into()));
    assert_eq!(forum.gallery(), Some(vec![1_001, 1_003]));
}

#[gpui_kit::test]
fn the_whole_group_is_one_click_away_and_back(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    forum.click("info-topic-whole-chat");
    assert_eq!(forum.asked_topic("getChatMessageCounts"), None);
    assert_eq!(forum.count(0), Some(3), "the group's three photos");
    forum.click(PHOTO_ROW);
    assert_eq!(forum.asked_topic("searchChatMessages"), None);
    assert_eq!(forum.gallery(), Some(vec![1_001, 1_003, 2_001]));
    forum.click("info-back-to-topic");
    assert_eq!(forum.gallery(), None, "the group's gallery closed");
    assert_eq!(forum.count(0), Some(2));
    assert!(forum.drawn("info-topic-whole-chat"));
}

#[gpui_kit::test]
fn switching_topics_moves_the_panel_and_drops_the_gallery(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    forum.click(PHOTO_ROW);
    forum.open_topic(TALK);
    assert_eq!(forum.gallery(), None);
    assert_eq!(forum.asked_topic("getChatMessageCounts"), Some(TALK.into()));
    assert_eq!(forum.count(0), Some(1));
    assert!(!forum.drawn(GIF_ROW), "no GIF row left from Photos");
    forum.click(PHOTO_ROW);
    assert_eq!(forum.gallery(), Some(vec![2_001]));
}

#[gpui_kit::test]
fn a_late_count_of_the_topic_left_shows_nowhere(cx: &mut TestAppContext) {
    let mut forum = Forum::served_by(cx, true, Some("getChatMessageCounts"));
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    let photos = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "getChatMessageCounts")
        .expect("asked");
    forum.open_topic(TALK);
    let mut late = answer(&photos).expect("counts");
    late["@extra"] = photos["@extra"].clone();
    forum.take(late);
    assert_eq!(forum.count(0), None, "Talk's own answer is still out");
    assert!(!forum.drawn(PHOTO_ROW) && !forum.drawn(GIF_ROW));
}

#[gpui_kit::test]
fn a_late_page_of_the_topic_left_is_not_listed(cx: &mut TestAppContext) {
    let mut forum = Forum::served_by(cx, true, Some("searchChatMessages"));
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    forum.click(PHOTO_ROW);
    let photos = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "searchChatMessages")
        .expect("asked");
    forum.open_topic(TALK);
    forum.click(PHOTO_ROW);
    let mut late = answer(&photos).expect("a page");
    late["@extra"] = photos["@extra"].clone();
    forum.take(late);
    assert_eq!(
        forum.gallery(),
        Some(Vec::new()),
        "Talk's page is still out"
    );
}

#[gpui_kit::test]
fn a_topic_gallery_pages_and_searches_in_its_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::served_by(cx, true, Some("searchChatMessages"));
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    // The search field is offered for a long list only.
    forum.update(|app, _, cx| {
        let session = &mut app.live.as_mut().expect("live").driver.session;
        let counts = session
            .media
            .chat_media_counts
            .entry((FORUM.0, session.media_scope(FORUM)))
            .or_default();
        counts.insert(0, 500);
        counts.insert(1, 0);
        counts.insert(2, 500);
        cx.notify();
    });
    forum.click(PHOTO_ROW);
    let first = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "searchChatMessages")
        .expect("asked");
    forum.take(
        json!({"@type": "foundChatMessages", "@extra": first["@extra"],
        "total_count": 2, "messages": [message(1_003)], "next_from_message_id": 1_003}),
    );
    forum.update(|app, _, cx| {
        app.load_more_shared_media_ui(SharedMediaTab::Photos, cx);
        app.load_more_shared_media_ui(SharedMediaTab::Media, cx);
    });
    let older = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "searchChatMessages")
        .expect("asked");
    assert_eq!(older["from_message_id"], 1_003, "the older page");
    assert_eq!(older["topic_id"]["forum_topic_id"], PHOTOS);
    // Files are searchable (photos are not).
    forum.update(|app, _, cx| app.open_shared_media_tab(SharedMediaTab::Files, cx));
    forum.update(|app, window, cx| {
        let input = app.media_search.input().expect("the search field");
        input.update(cx, |input, cx| input.set_value("cat", window, cx));
        // A programmatic value raises no edit event.
        app.shared_media_search_typed("cat", cx);
    });
    forum
        .vcx
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    forum.serve();
    let found = forum
        .sent()
        .into_iter()
        .rfind(|ask| ask["@type"] == "searchChatMessages")
        .expect("asked");
    assert_eq!(found["query"], "cat");
    assert_eq!(found["topic_id"]["forum_topic_id"], PHOTOS);
}

#[gpui_kit::test]
fn the_viewer_of_a_topic_gallery_steps_through_the_topic(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    forum.click(PHOTO_ROW);
    forum.update(|app, _, cx| assert!(app.open_shared_media_viewer(MessageId(1_003), cx)));
    let mut seen = std::collections::BTreeSet::new();
    for delta in [1, 1, 1, -1, -1, -1] {
        forum.update(|app, _, cx| app.step_media_viewer(delta, cx));
        let shown = forum.app.read_with(&forum.vcx, |app, _| {
            app.viewer_item_key().map(|key| key.message.0)
        });
        seen.extend(shown);
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [1_001, 1_003]);
}

#[gpui_kit::test]
fn go_to_message_works_from_the_topics_and_the_groups_gallery(cx: &mut TestAppContext) {
    for whole in [false, true] {
        let mut forum = Forum::new(cx);
        forum.open_forum();
        forum.open_topic(PHOTOS);
        forum.click_info();
        if whole {
            forum.click("info-topic-whole-chat");
        }
        forum.click(PHOTO_ROW);
        forum.update(|app, window, cx| {
            app.shared_media_menu_action(
                quill::state::MediaMenuItem::GoToMessage,
                MessageId(OLD_PHOTO),
                FileId(OLD_PHOTO as i32),
                window,
                cx,
            )
        });
        forum.assert_shows(PHOTOS, OLD_PHOTO);
    }
}

const ME: ChatId = ChatId(99);
const BOT: ChatId = ChatId(500);

impl Forum {
    /// A private chat with user `id`, opened.
    fn open_private(&mut self, id: i64, user_type: Value) {
        self.take(
            json!({"@type": "updateUser", "user": {"@type": "user", "id": id,
            "first_name": "Someone", "type": user_type,
            "status": {"@type": "userStatusEmpty"}}}),
        );
        self.take(
            json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": id,
            "title": "Private", "unread_count": 0,
            "type": {"@type": "chatTypePrivate", "user_id": id},
            "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
                "order": "8", "is_pinned": false}]}}),
        );
        self.update(|app, window, cx| app.select_listed_chat(ChatId(id), window, cx));
    }

    fn asked(&mut self, kind: &str) -> Value {
        self.sent()
            .into_iter()
            .rfind(|ask| ask["@type"] == kind)
            .unwrap_or_else(|| panic!("no {kind}"))
    }
}

#[gpui_kit::test]
fn a_saved_messages_topic_has_its_own_media(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.take(json!({"@type": "updateOption", "name": "my_id",
        "value": {"@type": "optionValueInteger", "value": "99"}}));
    forum.open_private(ME.0, json!({"@type": "userTypeRegular"}));
    forum.take(
        json!({"@type": "updateSavedMessagesTopic", "topic": {"@type": "savedMessagesTopic",
        "id": "77", "type": {"@type": "savedMessagesTopicTypeSavedFromChat", "chat_id": FORUM.0},
        "is_pinned": false, "order": "5"}}),
    );
    forum.update(|app, _, cx| app.open_saved_sublist_ui(77, cx));
    forum.click_info();
    let counts = forum.asked("getChatMessageCounts");
    assert_eq!(counts["topic_id"]["saved_messages_topic_id"], 77);
    forum.click(PHOTO_ROW);
    let page = forum.asked("searchChatMessages");
    assert_eq!(page["topic_id"]["saved_messages_topic_id"], 77);
    // Files have a date jump (photos have none).
    forum.update(|app, _, cx| app.open_shared_media_tab(SharedMediaTab::Files, cx));
    assert!(forum.has_calendar_button());
    forum.update(|app, _, cx| app.open_shared_media_calendar_ui(cx));
    let days = forum.asked("getChatMessageCalendar");
    assert_eq!(days["topic_id"]["saved_messages_topic_id"], 77);
    forum.update(|app, _, cx| {
        let live = app.live.as_mut().expect("live");
        live.driver.session.search.history_calendar = None;
        cx.notify();
    });
    forum.click("info-topic-whole-chat");
    assert!(forum.asked("getChatMessageCounts")["topic_id"].is_null());
    assert_eq!(forum.gallery(), None);
}

#[gpui_kit::test]
fn a_bot_chats_topic_has_its_own_media(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_private(BOT.0, json!({"@type": "userTypeBot", "has_topics": true}));
    forum.open_topic(PHOTOS);
    forum.click_info();
    let counts = forum.asked("getChatMessageCounts");
    assert_eq!(counts["chat_id"], BOT.0);
    assert_eq!(counts["topic_id"]["forum_topic_id"], PHOTOS);
    forum.click(PHOTO_ROW);
    let page = forum.asked("searchChatMessages");
    assert_eq!(page["topic_id"]["forum_topic_id"], PHOTOS);
    assert!(forum.drawn(PHOTO_ROW));
}

#[gpui_kit::test]
fn text_typed_in_one_topics_gallery_is_not_searched_in_another(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    forum.update(|app, _, cx| {
        app.open_shared_media_tab(SharedMediaTab::Files, cx);
    });
    forum.update(|app, window, cx| {
        let input = app.media_search.input().expect("the search field");
        input.update(cx, |input, cx| input.set_value("cat", window, cx));
        app.shared_media_search_typed("cat", cx);
    });
    // Before the quiet moment ends: the other topic, the same tab.
    forum.open_topic(TALK);
    forum.update(|app, _, cx| app.open_shared_media_tab(SharedMediaTab::Files, cx));
    forum
        .vcx
        .executor()
        .advance_clock(std::time::Duration::from_secs(2));
    forum.serve();
    assert!(
        !forum
            .sent()
            .iter()
            .any(|ask| ask["@type"] == "searchChatMessages" && ask["query"] == "cat"),
        "the text belonged to the topic left"
    );
}

impl Forum {
    fn has_calendar_button(&mut self) -> bool {
        use gpui_kit::test::TestWindowExt as _;
        self.serve();
        self.vcx
            .update(|window, _| window.try_find("shared-media-calendar").is_some())
    }
}

/// TDLib counts no days for a forum topic, so its gallery offers no date
/// jump that would be about the whole group.
#[gpui_kit::test]
fn a_forum_topics_gallery_offers_no_whole_group_calendar(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    forum.update(|app, _, cx| app.open_shared_media_tab(SharedMediaTab::Files, cx));
    assert!(!forum.has_calendar_button());
    forum.click("info-topic-whole-chat");
    forum.update(|app, _, cx| app.open_shared_media_tab(SharedMediaTab::Files, cx));
    assert!(forum.has_calendar_button());
}

impl Forum {
    /// Open the header's "⋮" menu and click its row `label`.
    fn click_header_menu(&mut self, label: &str) {
        use gpui_kit::test::TestWindowExt as _;
        self.serve();
        let button = self
            .vcx
            .update(|window, _| window.find("chat-more-menu").bounds().center());
        self.vcx
            .simulate_click(button, gpui_kit::Modifiers::default());
        self.serve();
        self.click_menu_row(label);
    }

    /// Click the row `label` of the menu that is open.
    fn click_menu_row(&mut self, label: &str) {
        use gpui_kit::test::TestWindowExt as _;
        let at = self.vcx.update(|window, _| {
            (0..40usize).find_map(|ix| {
                window
                    .find_all(ix)
                    .into_iter()
                    .find(|row| row.label() == Some(label))
                    .map(|row| row.bounds().center())
            })
        });
        let at = at.unwrap_or_else(|| panic!("no menu row `{label}`"));
        self.vcx.simulate_click(at, gpui_kit::Modifiers::default());
        self.serve();
    }

    fn tabs(&mut self) -> Vec<SharedMediaTab> {
        self.serve();
        self.app.read_with(&self.vcx, |app, _| {
            app.session().expect("session").shared_media_visible_tabs()
        })
    }

    fn active_tab(&mut self) -> SharedMediaTab {
        self.serve();
        self.app.read_with(&self.vcx, |app, _| {
            app.session()
                .expect("session")
                .media
                .shared_media
                .active_tab
        })
    }

    fn select_tab(&mut self, tab: SharedMediaTab) {
        self.update(|app, _, cx| app.select_shared_media_tab_ui(tab, cx));
    }

    fn gallery_topic(&mut self) -> Option<quill::ids::TopicId> {
        self.serve();
        self.app.read_with(&self.vcx, |app, _| {
            let gallery = &app.session()?.media.shared_media;
            gallery.chat_id().map(|_| gallery.topic)
        })
    }

    /// The gallery is Photos' own, with its tabs and a search field.
    fn assert_full_topic_gallery(&mut self) {
        assert_eq!(
            self.gallery_topic(),
            Some(quill::ids::TopicId::forum(PHOTOS))
        );
        let tabs = self.tabs();
        for tab in [
            SharedMediaTab::Media,
            SharedMediaTab::Files,
            SharedMediaTab::Voice,
            SharedMediaTab::Gifs,
            SharedMediaTab::Polls,
        ] {
            assert!(tabs.contains(&tab), "{tab:?} in {tabs:?}");
        }
        self.select_tab(SharedMediaTab::Files);
        assert!(self.drawn("shared-media-search"), "the search field");
    }
}

fn shared_media_label() -> &'static str {
    quill::lang::tr(quill::lang::keys::Q_CHAT_SHARED_MEDIA)
}

/// Point 2: no info panel was ever opened.
#[gpui_kit::test]
fn the_header_menus_gallery_of_a_topic_has_its_tabs_and_search(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_header_menu(shared_media_label());
    forum.assert_full_topic_gallery();
}

/// Point 2, from the viewer's "View all media".
#[gpui_kit::test]
fn view_all_media_opens_the_topics_gallery_with_its_tabs(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.update(|app, _, cx| app.jump_to_pinned_message(MessageId(OLD_PHOTO), cx));
    forum.update(|app, _, cx| app.open_media_viewer(FORUM, MessageId(OLD_PHOTO), cx));
    let middle = gpui_kit::point(px(700.), px(400.));
    forum
        .vcx
        .simulate_mouse_down(middle, gpui_kit::MouseButton::Right, Default::default());
    forum
        .vcx
        .simulate_mouse_up(middle, gpui_kit::MouseButton::Right, Default::default());
    forum.serve();
    forum.click_menu_row(quill::viewer_extras::view_all_label(true));
    forum.assert_full_topic_gallery();
}

/// Point 1.
#[gpui_kit::test]
fn a_topics_polls_and_voice_tabs_stay_after_switching(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_forum();
    forum.open_topic(PHOTOS);
    forum.click_info();
    forum.click(PHOTO_ROW);
    for tab in [
        SharedMediaTab::Voice,
        SharedMediaTab::Media,
        SharedMediaTab::Polls,
        SharedMediaTab::Files,
    ] {
        forum.select_tab(tab);
        let tabs = forum.tabs();
        assert!(
            tabs.contains(&SharedMediaTab::Voice) && tabs.contains(&SharedMediaTab::Polls),
            "after {tab:?}: {tabs:?}"
        );
    }
    let counts = forum.asked("getChatMessageCounts");
    assert_eq!(counts["topic_id"]["forum_topic_id"], PHOTOS);
}

/// Point 3: the topic has only videos, the group has photos too.
#[gpui_kit::test]
fn expand_in_a_topic_of_videos_lands_on_videos(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("topic-media-expand");
    let mut forum = Forum::served_by(cx, true, Some("getChatMessageCounts"));
    forum.open_forum();
    // The group's counts are held from a look at its info.
    forum.click_info();
    forum.answer_counts();
    forum.open_topic(PHOTOS);
    forum.click_header_menu(shared_media_label());
    forum.answer_counts();
    forum.update(|app, _, cx| {
        app.set_experimental_option(quill::advanced::experimental::SPLIT_MEDIA_ID, true, cx)
    });
    assert_eq!(forum.active_tab(), SharedMediaTab::Videos);
}

impl Forum {
    /// Answer every count ask so far: photos for the group, videos only
    /// for a topic.
    fn answer_counts(&mut self) {
        self.serve();
        for ask in self.sent() {
            if ask["@type"] != "getChatMessageCounts" {
                continue;
            }
            let has = if ask["topic_id"].is_null() {
                "searchMessagesFilterPhoto"
            } else {
                "searchMessagesFilterVideo"
            };
            let counts: Vec<i64> = ask["filters"]
                .as_array()
                .expect("filters")
                .iter()
                .map(|filter| if filter["@type"] == has { 5 } else { 0 })
                .collect();
            self.take(
                json!({"@type": "chatMessageCounts", "@extra": ask["@extra"],
                "counts": counts}),
            );
        }
        self.serve();
    }

    /// A Saved Messages topic of the account, opened.
    fn open_saved_topic(&mut self) {
        self.take(json!({"@type": "updateOption", "name": "my_id",
            "value": {"@type": "optionValueInteger", "value": "99"}}));
        self.open_private(ME.0, json!({"@type": "userTypeRegular"}));
        self.take(
            json!({"@type": "updateSavedMessagesTopic", "topic": {"@type": "savedMessagesTopic",
            "id": "77", "type": {"@type": "savedMessagesTopicTypeSavedFromChat",
                "chat_id": FORUM.0},
            "is_pinned": false, "order": "5"}}),
        );
        self.update(|app, _, cx| app.open_saved_sublist_ui(77, cx));
    }
}

/// Point 4.
#[gpui_kit::test]
fn a_saved_messages_topics_gallery_starts_on_media(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_saved_topic();
    // The account's own profile opens on its gifts.
    forum.take(
        json!({"@type": "updateUserFullInfo", "user_id": ME.0, "user_full_info":
        {"@type": "userFullInfo", "main_profile_tab": {"@type": "profileTabGifts"}}}),
    );
    forum.click_header_menu(shared_media_label());
    assert_eq!(forum.active_tab(), SharedMediaTab::Media);
}

/// Point 5.
#[gpui_kit::test]
fn deleting_the_open_saved_topic_closes_its_gallery(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_saved_topic();
    forum.click_header_menu(shared_media_label());
    assert!(forum.gallery_topic().is_some());
    forum.update(|app, _, cx| {
        let live = app.live.as_mut().expect("live");
        live.driver.delete_saved_topic_history(77).expect("sent");
        cx.notify();
    });
    let ask = forum.asked("deleteSavedMessagesTopicHistory");
    forum.take(json!({"@type": "ok", "@extra": ask["@extra"]}));
    assert_eq!(forum.gallery_topic(), None);
}

/// Point 6: a click on the bot's photo beside its message.
#[gpui_kit::test]
fn a_bots_full_profile_over_its_topic_shows_the_whole_chat(cx: &mut TestAppContext) {
    let mut forum = Forum::new(cx);
    forum.open_private(BOT.0, json!({"@type": "userTypeBot", "has_topics": true}));
    forum.open_topic(PHOTOS);
    forum.update(|app, window, cx| {
        app.open_avatar_profile(
            quill::telegram::envelope::MessageSender::User { user_id: BOT.0 },
            window,
            cx,
        )
    });
    assert!(forum.asked("getChatMessageCounts")["topic_id"].is_null());
    forum.click(PHOTO_ROW);
    assert_eq!(forum.gallery_topic(), Some(quill::ids::TopicId::None));
    assert!(forum.asked("searchChatMessages")["topic_id"].is_null());
}
