//! Both drag edges with a search on screen (issue 1743): each search state,
//! Classic and Floating, folders at the top and at the side. Over the forum
//! demo with real pointer events; nothing reaches Telegram.

use super::tests::{drag, frames, open, widths};
use crate::ui::app::QuillApp;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, Window};
use quill::diagnostics::DiagnosticSink;
use quill::folder_icons::FolderTabsView;
use quill::ids::ChatId;
use quill::settings::{MIN_FORUM_WIDTH, MIN_SIDEBAR_WIDTH};
use quill::state::RequestPurpose;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Search {
    /// The chat list's field focused and empty.
    Empty,
    /// The chat list's search with a long page of long results.
    Results,
    NoResults,
    /// Inside the open topic, the result list shut.
    InChat,
    /// Inside the open topic, the result list open.
    InChatList,
}

fn answer(app: &mut QuillApp, json: &str, seq: &AtomicU64) {
    let sink: Arc<dyn DiagnosticSink> = app.demo_ui.sink.clone();
    let envelope = quill::telegram::client::copy_and_parse(json, seq, &sink).expect("parses");
    app.demo_session.as_mut().expect("demo").apply(envelope);
}

fn messages(chat: i64) -> String {
    let text = "a very long result that has to be cut off at the column's edge ".repeat(4);
    (0..100)
        .map(|i| {
            format!(
                r#"{{"id":{},"chat_id":{chat},"is_outgoing":false,"date":1700000000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{text}","entities":[]}}}}}}"#,
                1000 + i
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn start(
    app: &mut QuillApp,
    search: Search,
    window: &mut Window,
    cx: &mut gpui_kit::Context<QuillApp>,
) {
    let seq = AtomicU64::new(app.demo_session.as_ref().expect("demo").last_seq);
    match search {
        Search::Empty => app.open_search_ui(window, cx),
        Search::Results => {
            app.open_search_ui(window, cx);
            let session = app.demo_session.as_mut().expect("demo");
            session.search.search.begin_query("result");
            let extra = session.request_search(RequestPurpose::SearchMessages);
            let json = format!(
                r#"{{"@type":"foundMessages","@extra":"{}","total_count":100,"next_offset":"","messages":[{}]}}"#,
                extra.0,
                messages(11)
            );
            answer(app, &json, &seq);
        }
        Search::NoResults => {
            app.open_search_ui(window, cx);
            let session = app.demo_session.as_mut().expect("demo");
            let global = &mut session.search.search;
            global.begin_query("xyzzy-no-such-chat");
            global.accept_chats(Vec::new(), false);
            global.accept_messages(Vec::new(), false);
            global.accept_public_chats(Vec::new(), false);
        }
        Search::InChat | Search::InChatList => {
            app.open_chat_search_ui(window, cx);
            let session = app.demo_session.as_mut().expect("demo");
            let chat = session.open_chat_id().expect("an open chat");
            session.search.chat_search.begin_query("result");
            let extra = session.request_chat_search(RequestPurpose::SearchChatMessages, chat);
            session.search.chat_search.searching(extra);
            let json = format!(
                r#"{{"@type":"foundChatMessages","@extra":"{}","total_count":100,"next_from_message_id":0,"messages":[{}]}}"#,
                extra.0,
                messages(chat.0)
            );
            answer(app, &json, &seq);
            if search == Search::InChat {
                // The list is open by default.

                app.toggle_chat_search_list(cx);
            }
        }
    }
    cx.notify();
}

fn assert_started(app: &Entity<QuillApp>, vcx: &mut VisualTestContext, search: Search) {
    app.read_with(vcx, |app, _| {
        let session = app.session().expect("session");
        match search {
            Search::Empty | Search::NoResults => assert!(app.search_is_open(), "{search:?}"),
            Search::Results => assert_eq!(session.search.search.messages.len(), 100),
            Search::InChat | Search::InChatList => {
                assert_eq!(session.search.chat_search.hits().len(), 100);
                assert_eq!(
                    session.search.chat_search.list_shown(),
                    search == Search::InChatList
                );
            }
        }
    });
}

/// Narrow, widen, past the narrowest, and widen again on `selector`.
fn both_ways(
    app: &Entity<QuillApp>,
    vcx: &mut VisualTestContext,
    selector: &'static str,
    case: &str,
) {
    let (read, smallest): (fn((f32, f32)) -> f32, f32) = if selector == "sidebar-resize-hit" {
        (|w| w.0, MIN_SIDEBAR_WIDTH)
    } else {
        (|w| w.1, MIN_FORUM_WIDTH)
    };
    let was = read(widths(app, vcx));
    let lower = (was - 30.).max(smallest);
    for (by, want) in [(-30., lower), (30., lower + 30.), (-900., smallest)] {
        drag(vcx, selector, by);
        assert_eq!(read(widths(app, vcx)), want, "{case}: {selector} by {by}");
    }
    // Out again from wherever the edge stands: past the smallest width the
    // chat list may be the narrow column of pictures by now.
    let by = match selector {
        "sidebar-resize-hit" => {
            let shown = app.read_with(vcx, |app, _| f32::from(app.list_width()));
            smallest + 40. - shown
        }
        _ => 40.,
    };
    drag(vcx, selector, by);
    assert_eq!(
        read(widths(app, vcx)),
        smallest + 40.,
        "{case}: {selector} out again"
    );
}

/// Every look and folder position with `search` on screen.
fn every_look(cx: &mut TestAppContext, search: Search) {
    // The look is stored: keep it out of other tests' preferences.
    let _prefs =
        crate::ui::appearance::own_appearance_prefs(&format!("quill-resize-search-{search:?}"));
    for floating in [false, true] {
        for folders in [FolderTabsView::Top, FolderTabsView::Left] {
            // Wide: the topics sit beside the list. Narrow: in its place.
            for (width, edges) in [
                (1400., &["sidebar-resize-hit", "forum-resize-hit"][..]),
                (1000., &["forum-resize-hit"][..]),
            ] {
                let case = format!("{search:?} floating={floating} {folders:?} {width}");
                let (app, mut vcx) = open(cx, width);
                let vcx = &mut vcx;
                // Say both halves every time: the last case's is stored.
                app.update(vcx, |app, cx| {
                    app.set_floating_layout(floating, cx);
                    app.set_appearance(cx, |a| a.folder_tabs_view = folders);
                });
                frames(vcx);
                app.update_in(vcx, |app, window, cx| start(app, search, window, cx));
                frames(vcx);
                assert_started(&app, vcx, search);
                let cards = app.read_with(vcx, |app, _| app.shell_layout().gutter() > 0.);
                assert_eq!(cards, floating, "{case}");
                let rail = app.read_with(vcx, |app, _| app.folder_rail_width() > 0.);
                assert_eq!(rail, folders == FolderTabsView::Left, "{case}");
                for &selector in edges {
                    both_ways(&app, vcx, selector, &case);
                }
                assert_started(&app, vcx, search);
            }
        }
    }
}

#[gpui_kit::test]
fn the_edges_drag_with_an_empty_search(cx: &mut TestAppContext) {
    every_look(cx, Search::Empty);
}

#[gpui_kit::test]
fn the_edges_drag_beside_search_results(cx: &mut TestAppContext) {
    every_look(cx, Search::Results);
}

#[gpui_kit::test]
fn the_edges_drag_with_no_results(cx: &mut TestAppContext) {
    every_look(cx, Search::NoResults);
}

#[gpui_kit::test]
fn the_edges_drag_during_a_search_in_a_chat(cx: &mut TestAppContext) {
    every_look(cx, Search::InChat);
}

#[gpui_kit::test]
fn the_edges_drag_beside_the_chats_result_list(cx: &mut TestAppContext) {
    every_look(cx, Search::InChatList);
}

/// The reporter's screen (issue 1743): Classic, folders at the side, a
/// forum's topics beside the list, the search just opened and empty over
/// frequent contacts and recent chats, the list at its smallest and at 300.
#[gpui_kit::test]
fn the_edges_drag_over_frequent_contacts_and_recents(cx: &mut TestAppContext) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-resize-search-suggestions");
    for start_width in [MIN_SIDEBAR_WIDTH, 300.] {
        let case = format!("list at {start_width}");
        let (app, mut vcx) = open(cx, 1400.);
        let vcx = &mut vcx;
        app.update(vcx, |app, cx| {
            app.set_appearance(cx, |a| a.folder_tabs_view = FolderTabsView::Left);
            app.frame.sidebar_width = gpui_kit::px(start_width);
        });
        frames(vcx);
        app.update_in(vcx, |app, window, cx| {
            app.open_search_ui(window, cx);
            let session = app.demo_session.as_mut().expect("demo");
            let global = &mut session.search.search;
            global.top_chats = quill::state::fetch::Fetch::Ready(vec![ChatId(11), ChatId(12)]);
            global.chat_ids = vec![ChatId(11), ChatId(12)];
            global.surface = quill::state::SearchSurface::Recents;
            cx.notify();
        });
        frames(vcx);
        app.read_with(vcx, |app, _| assert!(app.search_is_open(), "{case}"));
        for selector in ["sidebar-resize-hit", "forum-resize-hit"] {
            both_ways(&app, vcx, selector, &case);
        }
        app.read_with(vcx, |app, _| assert!(app.search_is_open(), "{case}"));
    }
}
