//! GPUI UI tests for the full-pane Pinned Messages view: opening/closing,
//! real bubbles (text, photo, link preview) in chronological order, Go to
//! Message, Unpin all confirmation, Escape dismissal, and Farewell cleanup.

use crate::ui::app::QuillApp;
use crate::ui::keybindings::bind_keys;
use crate::ui::on_screen::Farewell;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Focusable, TestAppContext, VisualTestContext, px, size};
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, MessageId, RequestId};
use quill::state::{ChatSearchJump, PinnedMessagesData, PinnedOlder};
use quill::telegram::client::copy_and_parse;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
    cx.update(gpui_kit::init);
    cx.update(bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(1100.), px(720.)), move |window, cx| {
        let view = cx.new(|cx| {
            QuillApp::new_with_demo(window, cx, None, Some(ScreenshotDemo::named("ready-chats")))
        });
        *slot_in.borrow_mut() = Some(view.clone());
        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        let shell = cx.new(|_| QuillShell::new(view));
        Root::new(shell, window, cx)
    });
    let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    frames(&mut vcx);
    vcx.run_until_parked();
    (app, vcx)
}

fn frames(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn seed_rich_pinned_messages(app: &Entity<QuillApp>, vcx: &mut VisualTestContext) -> ChatId {
    let chat_id = app.read_with(vcx, |app, _| {
        app.session()
            .and_then(|s| s.open_chat_id())
            .expect("demo opens a chat")
    });
    app.update(vcx, |app, cx| {
        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::default());
        let seq = AtomicU64::new(50_000);
        let session = app.demo_session.as_mut().expect("demo session");
        let extra = session.request(quill::state::RequestPurpose::GetPinnedMessages, Some(chat_id));
        session
            .messages
            .pinned_messages
            .entry((chat_id.0, quill::ids::TopicId::None))
            .or_default()
            .begin_with(extra);
        let json = format!(
            r#"{{"@type":"foundChatMessages","@extra":"{}","total_count":18,"next_from_message_id":9001,"messages":[
                {{"id":9003,"chat_id":{},"is_outgoing":false,"is_pinned":true,"date":1700200000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Release checklist https://example.com/release","entities":[]}},"link_preview":{{"@type":"linkPreview","url":"https://example.com/release","display_url":"example.com/release","site_name":"Example","title":"Release Notes","description":{{"@type":"formattedText","text":"v2.0 highlights","entities":[]}},"type":{{"@type":"linkPreviewTypeArticle"}}}}}}}},
                {{"id":9002,"chat_id":{},"is_outgoing":true,"is_pinned":true,"date":1700100000,"content":{{"@type":"messagePhoto","photo":{{"@type":"photo","sizes":[{{"@type":"photoSize","type":"m","photo":{{"@type":"file","id":99002,"size":1024,"local":{{"@type":"localFile","path":"","can_be_downloaded":true,"is_downloading_active":false,"is_downloading_completed":false}}}},"width":320,"height":240}}]}},"caption":{{"@type":"formattedText","text":"Architecture diagram","entities":[]}}}}}},
                {{"id":9001,"chat_id":{},"is_outgoing":false,"is_pinned":true,"date":1700000000,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Welcome to the pinned board!","entities":[]}}}}}}
            ]}}"#,
            extra.0, chat_id.0, chat_id.0, chat_id.0
        );
        let owned = copy_and_parse(&json, &seq, &sink).expect("valid foundChatMessages");
        session.apply(owned);
        cx.notify();
    });
    frames(vcx);
    chat_id
}

#[gpui_kit::test]
fn pinned_view_renders_chronological_bubbles_and_closes_on_escape(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat_id = seed_rich_pinned_messages(&app, vcx);

    app.update(vcx, |app, cx| {
        app.open_pinned_messages_view(chat_id, cx);
    });
    frames(vcx);

    app.read_with(vcx, |app, _| {
        assert!(app.pinned_view_open_for(chat_id));
        let session = app.session().expect("session");
        assert_eq!(session.pinned_total_count(chat_id), 18);
        assert_eq!(
            session
                .messages
                .pinned_page(chat_id.0, quill::ids::TopicId::None)
                .map(|p| p.older),
            Some(PinnedOlder::More {
                next_from_message_id: MessageId(9001)
            })
        );
        let view = app.chat_ui.pinned_view.as_ref().expect("pinned view open");
        let ids: Vec<i64> = view
            .rows
            .iter()
            .filter_map(|row| row.first_id().map(|id| id.0))
            .collect();
        // Chronological order: oldest at top, newest at bottom (tdesktop PinnedSection).
        assert_eq!(ids, vec![9001, 9002, 9003]);
    });

    // Escape closes the full-pane Pinned Messages view cleanly.
    vcx.simulate_keystrokes("escape");
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| !app.pinned_view_open_for(chat_id)),
        "Escape should close the full-pane Pinned Messages view"
    );
}

#[gpui_kit::test]
fn go_to_message_closes_pinned_view_and_jumps_to_target(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat_id = seed_rich_pinned_messages(&app, vcx);

    app.update(vcx, |app, cx| {
        app.open_pinned_messages_view(chat_id, cx);
    });
    frames(vcx);

    app.update(vcx, |app, cx| {
        app.pinned_messages_go_to(chat_id, MessageId(9002), cx);
    });
    frames(vcx);

    app.read_with(vcx, |app, _| {
        assert!(
            !app.pinned_view_open_for(chat_id),
            "Go to Message closes pinned view"
        );
        let jump = &app.session().expect("session").search.chat_search.jump;
        assert!(
            matches!(
                jump,
                ChatSearchJump::Ready {
                    message_id: MessageId(9002)
                } | ChatSearchJump::Loading {
                    message_id: MessageId(9002),
                    ..
                } | ChatSearchJump::Missing {
                    message_id: MessageId(9002),
                    ..
                }
            ),
            "jump should target 9002, got {jump:?}"
        );
    });
}

#[gpui_kit::test]
fn chat_switch_and_farewell_reset_pinned_view(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat_id = seed_rich_pinned_messages(&app, vcx);
    let other = app.read_with(vcx, |app, _| {
        app.session()
            .expect("session")
            .chats
            .keys()
            .find(|id| **id != chat_id.0)
            .map(|id| ChatId(*id))
            .expect("another chat")
    });

    app.update(vcx, |app, cx| {
        app.open_pinned_messages_view(chat_id, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_ui.pinned_view.is_some()));

    // Switching chats replaces ChatUi whole, closing the pinned view.
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(other, window, cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.chat_ui.pinned_view.is_none()),
        "switching chats must close the Pinned Messages view"
    );

    // Re-open and verify Farewell / leave_chat_ui clears it too.
    app.update_in(vcx, |app, window, cx| {
        app.select_listed_chat(chat_id, window, cx);
        app.open_pinned_messages_view(chat_id, cx);
    });
    frames(vcx);
    assert!(app.read_with(vcx, |app, _| app.chat_ui.pinned_view.is_some()));

    app.update_in(vcx, |app, window, cx| {
        crate::ui::history_state::HistoryUi::farewell(app, window, cx);
        app.leave_chat_ui(cx);
    });
    frames(vcx);
    assert!(
        app.read_with(vcx, |app, _| app.chat_ui.pinned_view.is_none()),
        "Farewell / leave_chat_ui must clear the Pinned Messages view"
    );

    // Sanity-check pagination cursor helper on PinnedMessagesData.
    let mut data = PinnedMessagesData::complete(Vec::new());
    assert_eq!(data.begin_older(RequestId(1)), None);
}

#[gpui_kit::test]
fn pinned_view_renders_cleanly_across_classic_floating_glass_compact_and_narrow(
    cx: &mut TestAppContext,
) {
    let _prefs = crate::ui::appearance::own_appearance_prefs("quill-pinned-modes");
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat_id = seed_rich_pinned_messages(&app, vcx);

    // 1. Classic + Standard + Solid (Glass off)
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.layout = quill::layout_style::LayoutStyle::Classic;
            appearance.density = quill::density::Density::Standard;
            appearance.material = quill::glass::Material::Solid;
        });
        app.open_pinned_messages_view(chat_id, cx);
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        let view = app.chat_ui.pinned_view.as_ref().expect("pinned view open");
        assert_eq!(view.rows.len(), 3);
        assert_eq!(
            view.insets_laid,
            crate::ui::chrome::frame::HistoryInsets::ZERO,
            "Classic mode uses zero HistoryInsets"
        );
    });

    // 2. Floating + Glass on + Compact
    app.update(vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.layout = quill::layout_style::LayoutStyle::Floating;
            appearance.density = quill::density::Density::Compact;
            appearance.material = quill::glass::Material::Glass;
        });
        cx.notify();
    });
    frames(vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.pinned_view_open_for(chat_id));
        let view = app.chat_ui.pinned_view.as_ref().expect("pinned view open");
        assert_eq!(view.rows.len(), 3);
        assert_ne!(
            view.insets_laid,
            crate::ui::chrome::frame::HistoryInsets::ZERO,
            "Floating + Glass + Compact mode must apply non-zero HistoryInsets"
        );
    });

    // 3. Narrow one-column window in Floating + Glass + Compact
    let (narrow_app, mut narrow_vcx) = {
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let handle = cx.open_window(size(px(460.), px(720.)), move |window, cx| {
            let view = cx.new(|cx| {
                QuillApp::new_with_demo(
                    window,
                    cx,
                    None,
                    Some(ScreenshotDemo::named("ready-chats")),
                )
            });
            *slot_in.borrow_mut() = Some(view.clone());
            let focus = view.focus_handle(cx);
            window.focus(&focus, cx);
            let shell = cx.new(|_| QuillShell::new(view));
            Root::new(shell, window, cx)
        });
        let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        frames(&mut vcx);
        vcx.run_until_parked();
        (app, vcx)
    };
    let narrow_chat = seed_rich_pinned_messages(&narrow_app, &mut narrow_vcx);
    narrow_app.update(&mut narrow_vcx, |app, cx| {
        app.set_appearance(cx, |appearance| {
            appearance.layout = quill::layout_style::LayoutStyle::Floating;
            appearance.density = quill::density::Density::Compact;
            appearance.material = quill::glass::Material::Glass;
        });
        app.open_pinned_messages_view(narrow_chat, cx);
    });
    frames(&mut narrow_vcx);
    narrow_app.read_with(&narrow_vcx, |app, _| {
        assert!(app.pinned_view_open_for(narrow_chat));
        let view = app.chat_ui.pinned_view.as_ref().expect("pinned view open");
        assert_eq!(view.rows.len(), 3);
    });
}

#[gpui_kit::test]
fn failed_older_page_renders_retry_without_auto_reloading_row_zero(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_app(cx);
    let vcx = &mut vcx;
    let chat_id = seed_rich_pinned_messages(&app, vcx);

    app.update(vcx, |app, cx| {
        if let Some(page) = app
            .session_mut()
            .and_then(|s| {
                s.messages
                    .pinned_messages
                    .get_mut(&(chat_id.0, quill::ids::TopicId::None))
            })
            .and_then(|f| f.data_mut())
        {
            page.older = PinnedOlder::Failed {
                next_from_message_id: MessageId(9001),
            };
        }
        app.open_pinned_messages_view(chat_id, cx);
    });
    frames(vcx);
    vcx.run_until_parked();
    frames(vcx);

    app.read_with(vcx, |app, _| {
        let older = app
            .session()
            .expect("session")
            .messages
            .pinned_page(chat_id.0, quill::ids::TopicId::None)
            .expect("page")
            .older;
        assert_eq!(
            older,
            PinnedOlder::Failed {
                next_from_message_id: MessageId(9001)
            },
            "re-rendering row 0 must leave Failed untouched until explicit Retry"
        );
        assert!(!older.can_auto_load());
    });
}
