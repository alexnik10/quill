//! The Stories and Gifts tabs without a Load more button: the keyboard gets
//! to later pages, and a closing session is left alone.
use super::*;

const CHANNEL: ChatId = ChatId(-1_000_017);
const STORIES: i32 = 200;
const PER_PAGE: i32 = 30;

/// Stories 200 down to 1, a page at a time.
fn stories(ask: &Value) -> Option<Value> {
    if ask["@type"] != "getChatPostedToChatPageStories" {
        return None;
    }
    let from = ask["from_story_id"].as_i64().unwrap_or(0) as i32;
    let first = if from == 0 { STORIES } else { from - 1 };
    let page: Vec<Value> = (1..=first)
        .rev()
        .take(PER_PAGE as usize)
        .map(|id| {
            json!({"@type": "story", "id": id, "poster_chat_id": CHANNEL.0,
                "date": 1_790_000_000, "content": {"@type": "storyContentUnsupported"}})
        })
        .collect();
    Some(
        json!({"@type": "stories", "total_count": STORIES, "stories": page,
        "pinned_story_ids": []}),
    )
}

fn open_stories(cx: &mut TestAppContext) -> Forum {
    let mut forum = Forum::new(cx);
    forum.custom = Some(Box::new(stories));
    forum.vcx.update(|_, cx| cx.set_reduce_motion(true));
    forum.take(
        json!({"@type": "updateSupergroup", "supergroup": {"@type": "supergroup",
        "id": 17, "is_forum": false, "status": {"@type": "chatMemberStatusMember"}}}),
    );
    forum.take(
        json!({"@type": "updateNewChat", "chat": {"@type": "chat", "id": CHANNEL.0,
        "title": "Channel", "unread_count": 0,
        "type": {"@type": "chatTypeSupergroup", "supergroup_id": 17, "is_channel": true},
        "positions": [{"@type": "chatPosition", "list": {"@type": "chatListMain"},
            "order": "8", "is_pinned": false}]}}),
    );
    forum.update(|app, window, cx| app.select_listed_chat(CHANNEL, window, cx));
    forum.update(|app, _, cx| {
        app.open_shared_media_ui(cx);
        app.select_shared_media_tab_ui(SharedMediaTab::Stories, cx);
    });
    forum
}

#[gpui_kit::test]
fn tab_alone_reaches_the_last_story_and_keeps_it_in_view(cx: &mut TestAppContext) {
    let mut forum = open_stories(cx);
    let last: &'static str = "shared-media-profile-tile-199";
    let mut seen = false;
    for _ in 0..600 {
        forum.vcx.simulate_keystrokes("tab");
        forum.serve();
        let in_view = forum
            .vcx
            .debug_bounds(last)
            .is_some_and(|tile| tile.bottom() <= px(800.) && tile.top() >= px(100.));
        if in_view {
            seen = true;
            break;
        }
    }
    assert!(seen, "the last story never came into view");
}

#[gpui_kit::test]
fn a_session_on_its_way_out_is_not_paged(cx: &mut TestAppContext) {
    let mut forum = open_stories(cx);
    let notified = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = notified.clone();
    let app = forum.app.clone();
    let _watch = forum
        .vcx
        .update(|_, cx| cx.observe(&app, move |_, _| count.set(count.get() + 1)));
    forum.serve();
    let before = notified.get();
    let asked = forum.sent().len();
    forum.app.update(&mut forum.vcx, |app, cx| {
        let gallery = &app.session().expect("session").media.shared_media;
        let state = gallery.tab_at(SharedMediaTab::Stories).expect("the tab");
        assert!(state.can_load_more(), "there is a page to ask for");
        let key = crate::ui::shared_media_grid_state::PageKey::of(gallery.chat_id(), state);
        let scroll = app
            .shared_media_grid
            .list_scroll(SharedMediaTab::Stories, key)
            .cloned()
            .expect("the list");
        // The reader is at the end while the session logs out.
        let offset = scroll.offset();
        scroll.set_offset(gpui_kit::point(offset.x, -scroll.max_offset().y));
        let live = app.live.as_mut().expect("live");
        let auth = std::mem::replace(
            &mut live.driver.session.auth,
            quill::telegram::envelope::AuthorizationState::LoggingOut,
        );
        app.shared_media_upkeep(cx, false);
        app.live.as_mut().expect("live").driver.session.auth = auth;
        scroll.set_offset(offset);
    });
    assert_eq!(notified.get(), before, "it redrew");
    assert_eq!(forum.sent().len(), asked);
}
