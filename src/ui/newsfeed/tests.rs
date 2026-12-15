//! Deterministic GPUI tests for the Newsfeed UI, tab/folder picker right-click
//! "Hide Newsfeed" + Settings toast deep-link, For You / Channels switching,
//! inline search, interest categories, hide-channel undo card, Premium gate,
//! and sponsored message interleaving.

use super::sponsored::{InterleavedSlot, MIN_POSTS_PER_TWO_SCREENS, interleave_sponsored};
use crate::ui::app::{ChatListFilter, QuillApp};
use crate::ui::folder_extras::FolderTabTarget;
use crate::ui::folder_tabs::FolderSlotKind;
use crate::ui::newsfeed_state::NewsfeedTab;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::status_note::NoteClick;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, point, px, size};
use quill::settings_catalog::Page;
use quill::state::fetch::Fetch;
use quill::state::{ChannelFeed, FeedCursor, NewsfeedAds, RecommendedSearch};
use quill::telegram::envelope::{
    EnvelopePayload, NewsfeedInterestCategories, NewsfeedInterestCategory, NewsfeedItem,
    NewsfeedRecommendations, ParsedMessage, SponsoredMessage,
};

fn new_app(cx: &mut TestAppContext, tag: &str) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir(tag);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(800.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        let shell = cx.new(|_| QuillShell::new(view.clone()));
        *slot_in.borrow_mut() = Some(view);
        Root::new(shell, window, cx)
    });
    let app = slot.borrow().clone().expect("app view");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    app.update(&mut vcx, |app, _| {
        app.chat_prefs.show_newsfeed = true;
        app.chat_prefs.newsfeed_hide_hint_shown = false;
    });
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn sample_msg(chat_id: i64, id: i64, text: &str) -> ParsedMessage {
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
        std::sync::Arc::new(quill::diagnostics::MemorySink::new());
    let seq = std::sync::atomic::AtomicU64::new(1);
    let date = 1_700_000_100 + id as i32;
    let json = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{chat_id},"date":{date},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}}}"#
    );
    let env = quill::telegram::client::copy_and_parse(&json, &seq, &sink).expect("parse msg");
    match env.envelope.payload {
        EnvelopePayload::Messages(
            quill::telegram::envelope::MessagesPayload::UpdateNewMessage(message),
        ) => message,
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn sponsored_interleaving_honors_spacing_and_two_screen_minimum() {
    let ad = |id: i64| SponsoredMessage {
        message_id: id,
        is_recommended: false,
        can_be_reported: true,
        content: quill::telegram::envelope::MessageContent::Unsupported {
            type_name: "text".into(),
        },
        sponsor: quill::telegram::envelope::AdvertisementSponsor {
            url: "https://example.com".into(),
            photo: None,
            info: String::new(),
        },
        title: format!("Ad {id}"),
        button_text: "Open".into(),
        additional_info: String::new(),
    };
    let ads = NewsfeedAds {
        messages: vec![ad(100), ad(200)],
        messages_before_first: 2,
        // Even if server asks for 1 between ads, two-screen minimum enforces 4.
        messages_between: 1,
    };
    let plan = interleave_sponsored(8, Some(&ads), MIN_POSTS_PER_TWO_SCREENS);
    let ad_positions: Vec<(usize, usize)> = plan
        .iter()
        .enumerate()
        .filter_map(|(pos, slot)| match slot {
            InterleavedSlot::Sponsored(ix) => Some((pos, *ix)),
            InterleavedSlot::FeedItem(_) => None,
        })
        .collect();
    assert_eq!(ad_positions.len(), 2);
    // First ad appears after 2 posts (at index 2).
    assert_eq!(ad_positions[0], (2, 0));
    // Second ad appears after at least MIN_POSTS_PER_TWO_SCREENS (4) posts -> index 2 + 1 + 4 = 7.
    assert_eq!(ad_positions[1], (7, 1));
}

#[gpui_kit::test]
fn newsfeed_tab_right_click_hide_leaves_view_and_deep_links_settings(cx: &mut TestAppContext) {
    crate::ui::app_render::pin_toasts_for_tests();
    let (app, mut vcx) = new_app(cx, "quill-newsfeed-tab-hide");
    let vcx = &mut vcx;
    frames(vcx);

    // Enable Newsfeed availability on the demo session.
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
        }
        cx.notify();
    });
    frames(vcx);

    // Newsfeed slot appears when available & show_newsfeed == true.
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed_tab_visible());
        assert!(
            app.folder_slots()
                .iter()
                .any(|s| s.kind == FolderSlotKind::Newsfeed)
        );
    });

    // Select Newsfeed tab -> opens Newsfeed view.
    app.update(vcx, |app, cx| {
        app.select_folder_slot(FolderSlotKind::Newsfeed, cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.is_open());
    });
    assert!(vcx.debug_bounds("newsfeed-pane").is_some());

    // Right-click Newsfeed tab -> open context menu with "Hide Newsfeed".
    app.update(vcx, |app, cx| {
        app.open_folder_tab_menu(FolderTabTarget::Newsfeed, point(px(120.), px(60.)), cx);
    });
    frames(vcx);
    vcx.update(|window, cx| window.click("folder-menu-hide-newsfeed", cx));
    frames(vcx);

    // Hides tab, leaves Newsfeed back to All chats, shows first-time Settings toast.
    app.read_with(vcx, |app, _| {
        assert!(!app.chat_prefs.show_newsfeed);
        assert!(!app.newsfeed.is_open());
        assert_eq!(app.chat_list.view.filter(), ChatListFilter::All);
        assert_eq!(app.chat_list.view.folder(), None);
        assert!(
            !app.folder_slots()
                .iter()
                .any(|s| s.kind == FolderSlotKind::Newsfeed)
        );
        assert!(
            app.connection
                .toasts
                .visible()
                .is_some_and(|n| matches!(n.click(), NoteClick::OpenSetting { .. }))
        );
    });

    // Clicking the toast link opens Settings landed on appearance.show_newsfeed.
    vcx.update(|window, cx| window.click("status-toast-action", cx));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.settings.page(), Some(Page::Appearance));
        let arrival = app.settings.arrival.as_ref().expect("arrival");
        assert_eq!(arrival.target(), "appearance.show_newsfeed");
    });

    // Restore shared test-root prefs so parallel tests start clean.
    app.update(vcx, |app, cx| {
        app.set_chat_prefs(cx, |c| {
            c.show_newsfeed = true;
            c.newsfeed_hide_hint_shown = false;
        });
    });
}

#[gpui_kit::test]
fn newsfeed_tabs_search_interests_hide_channel_undo_and_premium_gate(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx, "quill-newsfeed-flow");
    let vcx = &mut vcx;
    frames(vcx);

    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
            session.newsfeed.interests = Fetch::Ready(NewsfeedInterestCategories {
                categories: vec![
                    NewsfeedInterestCategory {
                        id: 1,
                        title: "Tech".into(),
                        emoji: "💻".into(),
                        custom_emoji_id: 0,
                    },
                    NewsfeedInterestCategory {
                        id: 2,
                        title: "Science".into(),
                        emoji: "🔬".into(),
                        custom_emoji_id: 0,
                    },
                ],
                selected_category_ids: vec![1],
            });
            session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
                recommendation_id: 77,
                items: vec![
                    NewsfeedItem::Message {
                        message: Box::new(sample_msg(13, 501, "Rust GPUI release notes")),
                        recommendation_rank: 1,
                    },
                    NewsfeedItem::InterestCategories,
                ],
            }]);
            session.newsfeed.feeds.insert(
                0,
                ChannelFeed {
                    items: vec![sample_msg(13, 601, "Chronological channel post")],
                    page: Fetch::Ready(FeedCursor::default()),
                },
            );
        }
        app.open_newsfeed(cx);
    });
    frames(vcx);

    // Inline post card & inline interest categories render on For You tab.
    assert!(vcx.debug_bounds("newsfeed-pane").is_some());
    assert!(vcx.debug_bounds("newsfeed-interests-inline").is_some());

    // Toggle Science interest and save.
    app.update(vcx, |app, cx| {
        app.toggle_newsfeed_interest(2, cx);
        app.save_newsfeed_interests(cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        let cats = app
            .session()
            .and_then(|s| s.newsfeed.interests.data())
            .expect("interests");
        assert_eq!(cats.selected_category_ids, vec![1, 2]);
    });

    // Search matching and empty queries.
    app.update(vcx, |app, cx| app.submit_newsfeed_search("GPUI", cx));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(matches!(
            app.session().map(|s| &s.newsfeed.search),
            Some(RecommendedSearch::Ready { results, .. }) if results.items.len() == 1
        ));
    });
    app.update(vcx, |app, cx| {
        app.submit_newsfeed_search("nonexistent-xyz", cx)
    });
    frames(vcx);
    assert!(vcx.debug_bounds("newsfeed-search-empty").is_some());
    app.update(vcx, |app, cx| app.clear_newsfeed_search(cx));
    frames(vcx);

    // Hide channel shows inline Undo card; Undo restores it.
    app.update(vcx, |app, cx| {
        app.newsfeed_hide_channel(13, "Demo Channel".into(), 501, None, cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.hidden_channels.contains_key(&13));
    });
    app.update(vcx, |app, cx| app.newsfeed_undo_hide_channel(13, cx));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(!app.newsfeed.hidden_channels.contains_key(&13));
    });

    // Switch to Channels tab.
    app.update(vcx, |app, cx| {
        app.switch_newsfeed_tab(NewsfeedTab::Channels { folder_id: 0 }, cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.newsfeed.active_tab(),
            NewsfeedTab::Channels { folder_id: 0 }
        );
    });

    // Premium gate shows when need_premium_for_newsfeed is true for non-Premium user.
    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.payments.premium_option = Some(false);
            session.newsfeed.availability.need_premium = true;
        }
        cx.notify();
    });
    frames(vcx);
    assert!(vcx.debug_bounds("newsfeed-premium-gate").is_some());
}
