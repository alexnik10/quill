//! Deterministic GPUI tests for the Newsfeed UI, tab/folder picker right-click
//! "Hide Newsfeed" + Settings toast deep-link, For You / Channels switching,
//! inline search, interest categories, hide-channel undo card, Premium gate,
//! and sponsored message interleaving.

use super::dispatch_newsfeed_downloads;
use super::media::{clamp_collapsed_preview, select_photo_size, truncate_expanded_post};
use super::sidebar::followed_newsfeed_channels;
use super::sponsored::{InterleavedSlot, MIN_POSTS_PER_TWO_SCREENS, interleave_sponsored};
use super::transition::VIEW_MODE_TRANSITION_DURATION;
use crate::ui::app::{ChatListFilter, QuillApp};
use crate::ui::folder_extras::FolderTabTarget;
use crate::ui::folder_tabs::FolderSlotKind;
use crate::ui::newsfeed_state::{NewsfeedTab, NewsfeedUi};
use crate::ui::on_screen::Farewell;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use crate::ui::status_note::NoteClick;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, point, px, size};
use quill::ids::FileId;
use quill::settings::NewsfeedViewMode;
use quill::settings_catalog::Page;
use quill::state::fetch::Fetch;
use quill::state::{ChannelFeed, FeedCursor, NewsfeedAds, RecommendedSearch};
use quill::telegram::envelope::{
    EnvelopePayload, NewsfeedInterestCategories, NewsfeedInterestCategory, NewsfeedItem,
    NewsfeedRecommendations, ParsedMessage, SponsoredMessage,
};
use std::time::Duration;

fn new_app_sized(
    cx: &mut TestAppContext,
    tag: &str,
    width: f32,
    height: f32,
) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir(tag);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(width), px(height)), move |window, cx| {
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
        app.chat_prefs.newsfeed_view_mode = NewsfeedViewMode::Collapsed;
    });
    (app, vcx)
}

fn new_app(cx: &mut TestAppContext, tag: &str) -> (Entity<QuillApp>, VisualTestContext) {
    new_app_sized(cx, tag, 1100., 800.)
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

    // Inline post card & Newsfeed Navigator sidebar render on For You tab
    // without unrelated DM chat rows.
    assert!(vcx.debug_bounds("newsfeed-pane").is_some());
    assert!(vcx.debug_bounds("newsfeed-navigator").is_some());
    assert!(vcx.debug_bounds("newsfeed-sidebar-interests").is_some());
    assert!(vcx.debug_bounds("chat-list-rows").is_none());
    // When interests are already selected, the inline discovery card stays hidden.
    assert!(vcx.debug_bounds("newsfeed-interests-inline").is_none());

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

    // Switch to Channels tab from the Newsfeed Navigator sidebar.
    vcx.update(|window, cx| window.click("newsfeed-nav-channels", cx));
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

fn sample_photo_msg(chat_id: i64, id: i64, caption: &str) -> ParsedMessage {
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
        std::sync::Arc::new(quill::diagnostics::MemorySink::new());
    let seq = std::sync::atomic::AtomicU64::new(1);
    let date = 1_700_000_200 + id as i32;
    let json = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{chat_id},"date":{date},"is_outgoing":false,"content":{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"m","width":320,"height":200,"photo":{{"@type":"file","id":{id},"size":0,"expected_size":0,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":false,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0}},"remote":{{"@type":"remoteFile","id":"r{id}","unique_id":"u{id}","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":0}}}}}}]}},"caption":{{"@type":"formattedText","text":"{caption}","entities":[]}},"show_caption_above_media":false,"has_spoiler":false,"is_secret":false}}}}}}"#
    );
    let env = quill::telegram::client::copy_and_parse(&json, &seq, &sink).expect("parse photo");
    match env.envelope.payload {
        EnvelopePayload::Messages(
            quill::telegram::envelope::MessagesPayload::UpdateNewMessage(message),
        ) => message,
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn text_clamping_for_collapsed_and_expanded_modes() {
    let short = "Short post body.";
    assert_eq!(clamp_collapsed_preview(short, false), short);
    assert!(truncate_expanded_post(short).is_none());

    let multiline = (1..=14)
        .map(|i| format!("Paragraph line {i} with some details."))
        .collect::<Vec<_>>()
        .join("\n");
    let cut = truncate_expanded_post(&multiline).expect("14 lines should truncate");
    assert!(cut.ends_with('…'));
    assert!(cut.lines().count() <= 10);

    let collapsed_with_media = clamp_collapsed_preview(&multiline, true);
    let collapsed_text_only = clamp_collapsed_preview(&multiline, false);
    assert!(collapsed_with_media.ends_with('…'));
    assert!(collapsed_with_media.chars().count() < collapsed_text_only.chars().count());
}

#[gpui_kit::test]
fn newsfeed_toggle_collapsed_expanded_renders_posts_albums_ads_and_resets_more_on_farewell(
    cx: &mut TestAppContext,
) {
    quill::power_saving::isolate_for_tests();
    let (app, mut vcx) = new_app(cx, "quill-newsfeed-view-mode");
    let vcx = &mut vcx;
    vcx.update(|_, cx| cx.set_reduce_motion(false));
    frames(vcx);

    let long_body = (1..=14)
        .map(|i| format!("Line {i} of a detailed technical channel update covering rendering."))
        .collect::<Vec<_>>()
        .join("\\n");

    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
            session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
                recommendation_id: 91,
                items: vec![
                    NewsfeedItem::Message {
                        message: Box::new(sample_msg(13, 801, &long_body)),
                        recommendation_rank: 1,
                    },
                    NewsfeedItem::MessageAlbum {
                        messages: vec![
                            sample_photo_msg(13, 802, "Album caption for two photos"),
                            sample_photo_msg(13, 803, ""),
                        ],
                        first_recommendation_rank: 2,
                    },
                ],
            }]);
        }
        app.open_newsfeed(cx);
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.sponsored_recommended =
                quill::state::NewsfeedSponsored::Ready(NewsfeedAds {
                    messages: vec![SponsoredMessage {
                        message_id: 901,
                        is_recommended: false,
                        can_be_reported: true,
                        content: quill::telegram::envelope::MessageContent::Text(
                            quill::telegram::envelope::TextContent {
                                text: "Try our hosted build farm for Rust apps.".into(),
                                entities: Vec::new(),
                                link_preview: None,
                                link_preview_options: None,
                                animated: None,
                            },
                        ),
                        sponsor: quill::telegram::envelope::AdvertisementSponsor {
                            url: "https://example.com/sponsor".into(),
                            photo: None,
                            info: String::new(),
                        },
                        title: "FastBuild Cloud".into(),
                        button_text: "Open".into(),
                        additional_info: "Sponsored partner".into(),
                    }],
                    messages_before_first: 1,
                    messages_between: 4,
                });
        }
        cx.notify();
    });
    frames(vcx);

    // Default mode is Collapsed; regular post, album, and sponsored ad render compact rows.
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.chat_prefs.newsfeed_view_mode,
            NewsfeedViewMode::Collapsed
        );
    });
    assert!(vcx.debug_bounds("newsfeed-view-mode-toggle").is_some());
    assert!(vcx.debug_bounds("newsfeed-collapsed-row-801").is_some());
    assert!(vcx.debug_bounds("newsfeed-collapsed-row-802").is_some());
    assert!(vcx.debug_bounds("newsfeed-ad-collapsed-901").is_some());
    assert!(vcx.debug_bounds("newsfeed-show-more-801").is_none());

    // Click header toggle -> starts smooth transition to Expanded and persists preference.
    vcx.update(|window, cx| window.click("newsfeed-view-mode-toggle", cx));
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.chat_prefs.newsfeed_view_mode,
            NewsfeedViewMode::Expanded
        );
        assert!(app.newsfeed.view_transition.is_animating());
    });
    frames(vcx);
    vcx.executor()
        .advance_clock(VIEW_MODE_TRANSITION_DURATION + Duration::from_millis(20));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(!app.newsfeed.view_transition.is_animating());
    });
    assert!(vcx.debug_bounds("newsfeed-expanded-card-801").is_some());
    assert!(vcx.debug_bounds("newsfeed-expanded-card-802").is_some());
    assert!(vcx.debug_bounds("newsfeed-ad-expanded-901").is_some());
    // Long post shows "Show more" cutoff in Expanded mode.
    assert!(vcx.debug_bounds("newsfeed-show-more-801").is_some());

    // Click "Show more" -> expands full text and removes the cutoff button.
    vcx.update(|window, cx| window.click("newsfeed-show-more-btn-801", cx));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.expanded_posts.contains(&(13, 801)));
    });
    assert!(vcx.debug_bounds("newsfeed-show-more-801").is_none());

    // Farewell clears expanded_posts so the cutoff resets on account switch.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            NewsfeedUi::farewell(app, window, cx);
            cx.notify();
        });
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.expanded_posts.is_empty());
    });
    assert!(vcx.debug_bounds("newsfeed-show-more-801").is_some());

    // Click header toggle again -> animates smoothly back to Collapsed mode.
    vcx.update(|window, cx| window.click("newsfeed-view-mode-toggle", cx));
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.chat_prefs.newsfeed_view_mode,
            NewsfeedViewMode::Collapsed
        );
        assert!(app.newsfeed.view_transition.is_animating());
    });
    frames(vcx);
    vcx.executor()
        .advance_clock(VIEW_MODE_TRANSITION_DURATION + Duration::from_millis(20));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(!app.newsfeed.view_transition.is_animating());
    });
    assert!(vcx.debug_bounds("newsfeed-collapsed-row-801").is_some());
    assert!(vcx.debug_bounds("newsfeed-ad-collapsed-901").is_some());
}

#[test]
fn text_clamping_preserves_zwj_emoji_grapheme_clusters() {
    // 135 ASCII chars + 1 multi-codepoint ZWJ family emoji + trailing word
    // straddles the 136-grapheme Collapsed-with-media limit.
    let prefix = "a".repeat(135);
    let text = format!("{prefix}👨‍👩‍👧‍👦extra");
    let clamped = clamp_collapsed_preview(&text, true);
    assert!(clamped.ends_with('…'));
    let without_ellipsis = clamped.trim_end_matches('…');
    // Must not leave a dangling ZWJ or split the emoji cluster.
    assert!(!without_ellipsis.ends_with('\u{200d}'));
    assert_eq!(without_ellipsis, format!("{prefix}👨‍👩‍👧‍👦"));
}

#[gpui_kit::test]
fn newsfeed_narrow_one_column_shows_back_button_and_compact_controls(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app_sized(cx, "quill-newsfeed-narrow", 540., 800.);
    let vcx = &mut vcx;
    frames(vcx);

    app.update(vcx, |app, cx| {
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
            session.newsfeed.interests = Fetch::Ready(NewsfeedInterestCategories {
                categories: vec![NewsfeedInterestCategory {
                    id: 1,
                    title: "Tech".into(),
                    emoji: "💻".into(),
                    custom_emoji_id: 0,
                }],
                selected_category_ids: vec![1],
            });
            session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
                recommendation_id: 55,
                items: vec![NewsfeedItem::Message {
                    message: Box::new(sample_msg(13, 811, "Narrow window post")),
                    recommendation_rank: 1,
                }],
            }]);
        }
        app.open_newsfeed(cx);
    });
    frames(vcx);

    // At one-column width, the sidebar is hidden and compact controls + Back button appear.
    app.read_with(vcx, |app, _| {
        assert!(app.shell_layout().list.is_none());
        assert!(app.shell_layout().chat_back());
    });
    assert!(vcx.debug_bounds("newsfeed-back").is_some());
    assert!(vcx.debug_bounds("newsfeed-compact-controls").is_some());
    assert!(vcx.debug_bounds("newsfeed-compact-search").is_some());
    assert!(vcx.debug_bounds("newsfeed-compact-channels").is_some());

    // Switch to Channels via the compact control bar.
    vcx.update(|window, cx| window.click("newsfeed-compact-channels-btn", cx));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.newsfeed.active_tab(),
            NewsfeedTab::Channels { folder_id: 0 }
        );
    });

    // Open compact Interests panel via the compact Interests button.
    vcx.update(|window, cx| window.click("newsfeed-compact-interests-btn", cx));
    frames(vcx);
    assert!(
        vcx.debug_bounds("newsfeed-compact-interests-panel")
            .is_some()
    );

    // Back button exits Newsfeed cleanly back to the chat list.
    vcx.update(|window, cx| window.click("newsfeed-back-btn", cx));
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(!app.newsfeed.is_open());
    });
}

fn apply_test_update(session: &mut quill::state::Session, json: &str) {
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
        std::sync::Arc::new(quill::diagnostics::MemorySink::new());
    let seq = std::sync::atomic::AtomicU64::new(1);
    let mut owned =
        quill::telegram::client::copy_and_parse(json, &seq, &sink).expect("parse test update");
    owned.seq = quill::telegram::client::LOCAL_ANSWER_SEQ;
    session.apply(owned);
}

#[gpui_kit::test]
fn newsfeed_visible_uncached_media_queues_downloads_once_and_clears_on_farewell(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app(cx, "quill-newsfeed-media-dl");
    let vcx = &mut vcx;
    frames(vcx);

    app.update(vcx, |app, cx| {
        let file_json = r#"{"@type":"updateFile","file":{"@type":"file","id":822,"size":100,"expected_size":100,"local":{"@type":"localFile","path":"","can_be_downloaded":true,"can_be_deleted":false,"is_downloading_active":true,"is_downloading_completed":false,"download_offset":0,"downloaded_prefix_size":0,"downloaded_size":0},"remote":{"@type":"remoteFile","id":"r822","unique_id":"u822","is_uploading_active":false,"is_uploading_completed":true,"uploaded_size":0}}}"#;
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
            // Photo 821 is uncached and downloadable; photo 822 is already actively downloading.
            let uncached = sample_photo_msg(13, 821, "Uncached photo");
            let mut active = sample_photo_msg(13, 822, "Active download photo");
            apply_test_update(session, file_json);
            active.id = quill::ids::MessageId(822);
            session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
                recommendation_id: 66,
                items: vec![
                    NewsfeedItem::Message {
                        message: Box::new(uncached),
                        recommendation_rank: 1,
                    },
                    NewsfeedItem::Message {
                        message: Box::new(active),
                        recommendation_rank: 2,
                    },
                ],
            }]);
        }
        app.open_newsfeed(cx);
    });
    frames(vcx);

    app.read_with(vcx, |app, _| {
        assert!(
            app.newsfeed
                .requested_media_downloads
                .contains(&FileId(821))
        );
        assert!(
            !app.newsfeed
                .requested_media_downloads
                .contains(&FileId(822))
        );
        assert_eq!(app.newsfeed.requested_media_downloads.len(), 1);
    });

    // Farewell clears requested_media_downloads.
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            NewsfeedUi::farewell(app, window, cx);
        });
    });
    app.read_with(vcx, |app, _| {
        assert!(app.newsfeed.requested_media_downloads.is_empty());
    });
}

#[gpui_kit::test]
fn newsfeed_sidebar_channels_excludes_unfollowed_and_left_and_keeps_all_followed(
    cx: &mut TestAppContext,
) {
    let (app, mut vcx) = new_app(cx, "quill-newsfeed-followed-channels");
    let vcx = &mut vcx;
    frames(vcx);

    app.update(vcx, |app, _| {
        let Some(session) = app.demo_session.as_mut() else {
            panic!("demo session");
        };
        let template = session.chats.values().next().cloned().expect("template chat");

        let mut add_channel = |chat_id: i64, sg_id: i64, title: &str, status_type: Option<&str>, hidden: bool| {
            let mut chat = template.clone();
            chat.id = quill::ids::ChatId(chat_id);
            chat.title = title.to_string();
            chat.main = None;
            chat.archive = None;
            chat.kind = quill::telegram::envelope::ChatKind::Supergroup {
                supergroup_id: sg_id,
                is_channel: true,
            };
            session.chats.insert(chat_id, chat);
            if let Some(st) = status_type {
                let json = format!(
                    r#"{{"@type":"updateSupergroup","supergroup":{{"@type":"supergroup","id":{sg_id},"is_channel":true,"is_hidden_from_chat_lists":{hidden},"status":{{"@type":"{st}"}}}}}}"#
                );
                apply_test_update(session, &json);
            }
        };

        // 1 News-only joined channel + 26 regular joined channels = 27 followed channels (>24).
        add_channel(-1007000, 7000, "Zeta News Only", Some("chatMemberStatusMember"), true);
        for i in 1..=26 {
            add_channel(
                -1007000 - i,
                7000 + i,
                &format!("Joined Channel {i:02}"),
                Some("chatMemberStatusMember"),
                false,
            );
        }
        // Excluded: Left, Banned, and unfollowed recommendation-only channel.
        add_channel(-1008001, 8001, "Left Channel", Some("chatMemberStatusLeft"), false);
        add_channel(-1008002, 8002, "Banned Channel", Some("chatMemberStatusBanned"), false);
        add_channel(-1008003, 8003, "Recommended Unfollowed", None, false);

        let rows = followed_newsfeed_channels(session, &[]);
        let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        assert!(!titles.contains(&"Left Channel"));
        assert!(!titles.contains(&"Banned Channel"));
        assert!(!titles.contains(&"Recommended Unfollowed"));
        // News-only channel sorts first.
        assert_eq!(rows.first().map(|r| r.title.as_str()), Some("Zeta News Only"));
        assert!(rows.first().is_some_and(|r| r.news_only));
        // All 27 followed channels (+ any seeded followed demo channel) are kept without 24-item truncation.
        assert!(rows.len() >= 27);
    });
}

#[gpui_kit::test]
fn newsfeed_floating_glass_compact_and_left_rail_matrix(cx: &mut TestAppContext) {
    // Wide: Floating + Glass + Compact + Vertical Left folder rail.
    let (app, mut vcx) = new_app_sized(cx, "quill-newsfeed-floating-matrix", 1280., 860.);
    let vcx = &mut vcx;
    frames(vcx);

    app.update(vcx, |app, cx| {
        app.appearance.layout = quill::layout_style::LayoutStyle::Floating;
        app.appearance.density = quill::density::Density::Compact;
        app.appearance.glassiness =
            quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
        app.appearance.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
            session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
                recommendation_id: 73,
                items: vec![NewsfeedItem::Message {
                    message: Box::new(sample_msg(13, 831, "Floating glass compact post")),
                    recommendation_rank: 1,
                }],
            }]);
        }
        app.open_newsfeed(cx);
        app.notify_sidebar(cx);
        cx.notify();
    });
    frames(vcx);

    let header_bounds = vcx
        .debug_bounds("newsfeed-floating-header")
        .expect("floating newsfeed header pill should render");
    let first_card_bounds = vcx
        .debug_bounds("newsfeed-collapsed-row-831")
        .expect("first post row should render");
    assert!(
        first_card_bounds.origin.y >= header_bounds.bottom(),
        "first post row ({:?}) must clear floating header pill ({:?})",
        first_card_bounds.origin.y,
        header_bounds.bottom()
    );
    assert!(vcx.debug_bounds("newsfeed-navigator").is_some());
    assert!(vcx.debug_bounds("chat-list-rows").is_none());

    // Narrow Floating drawer-band (820px: Look::Cards active + sidebar hidden)
    // with 6 folders and Interests open: neither Interests nor first post may
    // overlap the floating header card.
    let (drawer_app, mut drawer_vcx) =
        new_app_sized(cx, "quill-newsfeed-floating-drawer", 820., 800.);
    let drawer_vcx = &mut drawer_vcx;
    frames(drawer_vcx);
    drawer_app.update(drawer_vcx, |app, cx| {
        app.appearance.layout = quill::layout_style::LayoutStyle::Floating;
        app.appearance.density = quill::density::Density::Compact;
        app.appearance.glassiness =
            quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
            session.chat_list.chat_folders = (1..=6)
                .map(|id| quill::telegram::envelope::ChatFolderInfo {
                    id,
                    name: format!("Folder {id}"),
                    icon_name: "Folder".into(),
                    color_id: -1,
                    is_shareable: false,
                    has_my_invite_links: false,
                })
                .collect();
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
                        title: "Design".into(),
                        emoji: "🎨".into(),
                        custom_emoji_id: 0,
                    },
                ],
                selected_category_ids: vec![1],
            });
            session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
                recommendation_id: 74,
                items: vec![NewsfeedItem::Message {
                    message: Box::new(sample_msg(13, 832, "Narrow floating compact post")),
                    recommendation_rank: 1,
                }],
            }]);
        }
        app.open_newsfeed(cx);
        cx.notify();
    });
    frames(drawer_vcx);

    assert!(
        drawer_vcx
            .debug_bounds("newsfeed-compact-controls")
            .is_some()
    );
    drawer_vcx.update(|window, cx| window.click("newsfeed-compact-interests-btn", cx));
    frames(drawer_vcx);
    let drawer_header = drawer_vcx
        .debug_bounds("newsfeed-floating-header")
        .expect("drawer floating header");
    let drawer_interests = drawer_vcx
        .debug_bounds("newsfeed-compact-interests-panel")
        .expect("drawer compact interests panel");
    let drawer_first_post = drawer_vcx
        .debug_bounds("newsfeed-collapsed-row-832")
        .expect("drawer first post row");
    assert!(
        drawer_interests.origin.y >= drawer_header.bottom(),
        "compact interests panel ({:?}) must sit below floating header ({:?})",
        drawer_interests.origin.y,
        drawer_header.bottom()
    );
    assert!(
        drawer_first_post.origin.y >= drawer_interests.bottom(),
        "first post ({:?}) must sit below compact interests panel ({:?})",
        drawer_first_post.origin.y,
        drawer_interests.bottom()
    );

    // One-column width (540px): Back button + compact controls render and Back exits Newsfeed.
    let (narrow_app, mut narrow_vcx) =
        new_app_sized(cx, "quill-newsfeed-floating-narrow", 540., 800.);
    let narrow_vcx = &mut narrow_vcx;
    frames(narrow_vcx);
    narrow_app.update(narrow_vcx, |app, cx| {
        app.appearance.layout = quill::layout_style::LayoutStyle::Floating;
        app.appearance.density = quill::density::Density::Compact;
        app.appearance.glassiness =
            quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
        if let Some(session) = app.demo_session.as_mut() {
            session.newsfeed.availability.available = true;
            session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
                recommendation_id: 75,
                items: vec![NewsfeedItem::Message {
                    message: Box::new(sample_msg(13, 833, "One-column floating compact post")),
                    recommendation_rank: 1,
                }],
            }]);
        }
        app.open_newsfeed(cx);
        cx.notify();
    });
    frames(narrow_vcx);

    assert!(narrow_vcx.debug_bounds("newsfeed-back").is_some());
    assert!(
        narrow_vcx
            .debug_bounds("newsfeed-compact-controls")
            .is_some()
    );
    narrow_vcx.update(|window, cx| window.click("newsfeed-back-btn", cx));
    frames(narrow_vcx);
    narrow_app.read_with(narrow_vcx, |app, _| {
        assert!(!app.newsfeed.is_open());
    });
}

#[test]
fn download_dispatch_rolls_back_unsent_ids_on_error() {
    let mut requested = std::collections::HashSet::new();
    let wanted = [FileId(10), FileId(20), FileId(30)];
    let mut attempted = Vec::new();
    dispatch_newsfeed_downloads(&mut requested, &wanted, |id| {
        attempted.push(id);
        if id == FileId(20) { Err(()) } else { Ok(()) }
    });
    assert_eq!(attempted, vec![FileId(10), FileId(20)]);
    // Only the succeeded ID is recorded; failed and unsent IDs remain retryable.
    assert!(requested.contains(&FileId(10)));
    assert!(!requested.contains(&FileId(20)));
    assert!(!requested.contains(&FileId(30)));

    // Retry succeeds for the remaining IDs without re-sending FileId(10).
    attempted.clear();
    dispatch_newsfeed_downloads(&mut requested, &wanted, |id| {
        attempted.push(id);
        Ok(())
    });
    assert_eq!(attempted, vec![FileId(20), FileId(30)]);
    assert_eq!(requested.len(), 3);
}

#[test]
fn expanded_photo_size_picks_smallest_at_least_640_or_largest_fallback() {
    let make_size = |id: i32, type_name: &str, width: i32, height: i32| {
        quill::telegram::envelope::PhotoSizeView {
            type_name: type_name.into(),
            width,
            height,
            file_id: FileId(id),
        }
    };
    let multi = quill::telegram::envelope::PhotoContent {
        caption: String::new(),
        caption_entities: Vec::new(),
        show_caption_above_media: false,
        sizes: vec![
            make_size(1, "m", 320, 200),
            make_size(2, "x", 800, 500),
            make_size(3, "y", 2560, 1600),
        ],
        is_secret: false,
        has_spoiler: false,
        has_stickers: false,
        minithumbnail: None,
    };
    assert_eq!(
        select_photo_size(&multi, true).map(|s| s.file_id),
        Some(FileId(2))
    );
    assert_eq!(
        select_photo_size(&multi, false).map(|s| s.file_id),
        Some(FileId(1))
    );

    let small_only = quill::telegram::envelope::PhotoContent {
        sizes: vec![make_size(4, "s", 160, 100), make_size(5, "m", 480, 300)],
        ..multi
    };
    assert_eq!(
        select_photo_size(&small_only, true).map(|s| s.file_id),
        Some(FileId(5))
    );
}
