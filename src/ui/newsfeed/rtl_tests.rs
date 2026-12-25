#![cfg(test)]
#![cfg(feature = "demo-capture")]
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use super::media::{
    clamp_collapsed_preview, content_body_with_entities, post_body_with_entities,
    truncate_expanded_post_with_entities,
};
use crate::ui::app::QuillApp;
use crate::ui::newsfeed_state::NewsfeedTab;
use crate::ui::screenshot_demo::ScreenshotDemo;
use crate::ui::shell::QuillShell;
use gpui_kit::base::input::bidi_paragraph::BidiParagraph;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Entity, SharedString, TestAppContext, TextRun, VisualTestContext, font, px, size,
};
use quill::settings::NewsfeedViewMode;
use quill::state::fetch::Fetch;
use quill::state::{ChannelFeed, FeedCursor, NewsfeedAds, NewsfeedSponsored};
use quill::telegram::envelope::{
    AdvertisementSponsor, EnvelopePayload, MessageContent, NewsfeedItem, NewsfeedRecommendations,
    ParsedMessage, PhotoContent, PhotoSizeView, SponsoredMessage,
};
use quill::text::{TextEntity, TextEntityKind};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

fn new_rtl_app(cx: &mut TestAppContext, tag: &str) -> (Entity<QuillApp>, VisualTestContext) {
    let root = quill::scratch::process_dir(tag);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::create_dir_all(&root);
    quill::settings::use_isolated_app_root(root);
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let slot_in = slot.clone();
    let handle = cx.open_window(size(px(960.), px(820.)), move |window, cx| {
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

fn frames(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| window.render_frame(cx));
    }
}

fn apply_json(session: &mut quill::state::Session, json: &str) {
    let sink: Arc<dyn quill::diagnostics::DiagnosticSink> =
        Arc::new(quill::diagnostics::MemorySink::new());
    let seq = AtomicU64::new(session.last_seq.saturating_add(1));
    if let Some(mut owned) = quill::telegram::client::copy_and_parse(json, &seq, &sink) {
        owned.seq = quill::telegram::client::LOCAL_ANSWER_SEQ;
        session.apply(owned);
    }
}

fn text_msg(chat_id: i64, id: i64, text: &str, entities: Vec<TextEntity>) -> ParsedMessage {
    let sink: Arc<dyn quill::diagnostics::DiagnosticSink> =
        Arc::new(quill::diagnostics::MemorySink::new());
    let seq = AtomicU64::new(1);
    let date = 1_700_000_500 + id as i32;
    let json = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{chat_id},"date":{date},"is_outgoing":false,"interaction_info":{{"@type":"messageInteractionInfo","view_count":30200,"forward_count":12}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"placeholder","entities":[]}}}}}}}}"#
    );
    let env = quill::telegram::client::copy_and_parse(&json, &seq, &sink).expect("parse msg");
    let mut msg = match env.envelope.payload {
        EnvelopePayload::Messages(
            quill::telegram::envelope::MessagesPayload::UpdateNewMessage(message),
        ) => message,
        other => panic!("unexpected payload: {other:?}"),
    };
    if let MessageContent::Text(ref mut content) = msg.content {
        content.text = text.to_string();
        content.entities = entities;
    }
    msg
}

#[test]
fn content_body_with_entities_extracts_rtl_captions_and_polls() {
    let hebrew_caption = "שלום עולם";
    let photo = MessageContent::Photo(PhotoContent {
        caption: hebrew_caption.to_string(),
        caption_entities: vec![TextEntity {
            utf8_start: 0,
            utf8_end: "שלום".len(),
            kind: TextEntityKind::Bold,
        }],
        has_stickers: false,
        has_spoiler: false,
        is_secret: false,
        show_caption_above_media: false,
        minithumbnail: None,
        sizes: Vec::<PhotoSizeView>::new(),
    });
    let (body, entities) = content_body_with_entities(&photo);
    assert_eq!(body, hebrew_caption);
    assert_eq!(entities.len(), 1);

    let arabic_question = "ما هو رأيك؟";
    let poll_json = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":99,"chat_id":13,"date":1700000500,"is_outgoing":false,"content":{{"@type":"messagePoll","poll":{{"@type":"poll","id":"1","question":{{"@type":"formattedText","text":"{arabic_question}","entities":[{{"@type":"textEntity","offset":0,"length":{len_u16},"type":{{"@type":"textEntityTypeItalic"}}}}]}},"options":[{{"@type":"pollOption","text":{{"@type":"formattedText","text":"نعم","entities":[]}},"voter_count":1,"vote_percentage":100,"is_chosen":false,"is_being_chosen":false}}],"total_voter_count":1,"is_closed":false,"is_anonymous":true,"type":{{"@type":"pollTypeRegular","allow_multiple_answers":false}},"open_period":0,"close_date":0,"is_revoting_disabled":false,"shuffle_options":false,"allow_adding_options":false,"hide_results_until_close":false,"description":{{"@type":"formattedText","text":"","entities":[]}}}},"can_add_option":false}}}}}}"#,
        len_u16 = arabic_question.encode_utf16().count(),
    );
    let sink: Arc<dyn quill::diagnostics::DiagnosticSink> =
        Arc::new(quill::diagnostics::MemorySink::new());
    let seq = AtomicU64::new(1);
    let env = quill::telegram::client::copy_and_parse(&poll_json, &seq, &sink).expect("parse poll");
    let poll_msg = match env.envelope.payload {
        EnvelopePayload::Messages(
            quill::telegram::envelope::MessagesPayload::UpdateNewMessage(message),
        ) => message,
        other => panic!("unexpected payload: {other:?}"),
    };
    let (poll_body, poll_entities) = content_body_with_entities(&poll_msg.content);
    assert_eq!(poll_body, arabic_question);
    assert!(poll_entities.is_empty());
}

#[test]
fn truncate_expanded_post_with_entities_clamps_rtl_entities_on_word_boundary() {
    let long_hebrew = "שלום ".repeat(140);
    let entities = vec![
        TextEntity {
            utf8_start: 0,
            utf8_end: 8,
            kind: TextEntityKind::Bold,
        },
        TextEntity {
            utf8_start: long_hebrew.len() - 10,
            utf8_end: long_hebrew.len(),
            kind: TextEntityKind::Italic,
        },
    ];
    let (cut, clamped) =
        truncate_expanded_post_with_entities(&long_hebrew, &entities).expect("should truncate");
    assert!(cut.ends_with('…'));
    assert_eq!(clamped.len(), 1);
    assert_eq!(clamped[0].kind, TextEntityKind::Bold);

    let msg = text_msg(13, 1, &long_hebrew, entities);
    let (post_text, post_entities) = post_body_with_entities(&[msg]);
    assert_eq!(post_text, long_hebrew);
    assert_eq!(post_entities.len(), 2);
}

#[test]
fn truncate_expanded_post_with_entities_preserves_crlf_utf8_offsets() {
    let lines = [
        "שורה 1 🚀",
        "שורה 2 ✨",
        "שורה 3 שלום",
        "שורה 4 בוקר טוב",
        "שורה 5 עברית",
        "שורה 6 ערבית مرحبا",
        "שורה 7 בדיקה",
        "שורה 8 טקסט",
        "שורה 9 דגש חשוב",
        "שורה 10 نهاية",
        "שורה 11 המשך",
        "שורה 12 סוף",
    ];
    let text = lines.join("\r\n");
    let bold_needle = "דגש חשוב";
    let bold_start = text.find(bold_needle).expect("bold needle");
    let across_start = text.find("نهاية").expect("across needle");
    let across_end = text.find("המשך").expect("across end") + "המשך".len();
    let after_start = text.find("סוף").expect("after needle");

    let entities = vec![
        TextEntity {
            utf8_start: bold_start,
            utf8_end: bold_start + bold_needle.len(),
            kind: TextEntityKind::Bold,
        },
        TextEntity {
            utf8_start: across_start,
            utf8_end: across_end,
            kind: TextEntityKind::Italic,
        },
        TextEntity {
            utf8_start: after_start,
            utf8_end: text.len(),
            kind: TextEntityKind::Underline,
        },
    ];

    let (cut, clamped) = truncate_expanded_post_with_entities(&text, &entities)
        .expect("should truncate at 10 lines");
    let prefix = cut.strip_suffix('…').expect("ellipsis suffix");
    assert!(
        text.starts_with(prefix),
        "truncated prefix must be an exact UTF-8 byte prefix of the CRLF input"
    );
    assert_eq!(clamped.len(), 2);
    assert_eq!(
        cut.get(clamped[0].utf8_start..clamped[0].utf8_end),
        Some(bold_needle)
    );
    assert_eq!(
        cut.get(clamped[1].utf8_start..clamped[1].utf8_end),
        Some("نهاية")
    );
}

#[gpui_kit::test]
fn collapsed_rtl_and_ltr_cards_align_and_clear_thumbnails(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_rtl_app(cx, "newsfeed-rtl-collapsed");

    let hebrew_text = "ערבי סא\"ל בצה\"ל 25 שנה - בפוסט על ההסתה נגד הערבים: אני חסן כעביה. ערבי, בדואי, ישראלי גאה. 25 שנה בצה\"ל, סא\"ל במיל', דיפלומט במשרד החוץ";
    let arabic_text = "أعلنت وزارة الاتصالات اليوم عن إطلاق مبادرة جديدة لتطوير البنية التحتية الرقمية ودعم الشركات الناشئة في المنطقة";
    let persian_text =
        "گزارش تازه درباره توسعه فناوری‌های نوین و زیرساخت‌های ابری در سال جاری منتشر شد";
    let syriac_text = "ܫܠܡܐ ܠܟܘܢ ܐܚܝ ܒܟܠ ܐܬܪ ܘܡܕܝܢܬܐ";
    let english_text = "Educational insights for informed decisions across global markets.";

    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.newsfeed.availability.available = true;
        apply_json(
            session,
            r#"{"@type":"updateNewChat","chat":{"id":-1007001,"title":"דניאל עמרם ללא צנזורה","type":{"@type":"chatTypeSupergroup","supergroup_id":7001,"is_channel":true},"unread_count":0}}"#,
        );
        apply_json(
            session,
            r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":7001,"is_channel":true,"is_hidden_from_chat_lists":true,"member_count":50000,"status":{"@type":"chatMemberStatusMember"}}}"#,
        );
        apply_json(
            session,
            r#"{"@type":"updateNewChat","chat":{"id":-1007002,"title":"أخبار التقنية","type":{"@type":"chatTypeSupergroup","supergroup_id":7002,"is_channel":true},"unread_count":0}}"#,
        );

        let mut photo_hebrew = text_msg(-1007001, 8001, hebrew_text, Vec::new());
        photo_hebrew.content = MessageContent::Photo(PhotoContent {
            caption: hebrew_text.to_string(),
            caption_entities: Vec::new(),
            has_stickers: false,
            has_spoiler: false,
            is_secret: false,
            show_caption_above_media: false,
            minithumbnail: None,
            sizes: Vec::new(),
        });

        let msgs = vec![
            photo_hebrew,
            text_msg(-1007002, 8002, arabic_text, Vec::new()),
            text_msg(-1007002, 8003, persian_text, Vec::new()),
            text_msg(-1007002, 8004, syriac_text, Vec::new()),
            text_msg(13, 8005, english_text, Vec::new()),
        ];

        session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
            recommendation_id: 99,
            items: msgs
                .iter()
                .enumerate()
                .map(|(idx, m)| NewsfeedItem::Message {
                    message: Box::new(m.clone()),
                    recommendation_rank: idx as i32 + 1,
                })
                .collect(),
        }]);
        session.newsfeed.feeds.insert(
            0,
            ChannelFeed {
                items: msgs,
                page: Fetch::Ready(FeedCursor::default()),
            },
        );
        session.newsfeed.sponsored_recommended = NewsfeedSponsored::Ready(NewsfeedAds {
            messages: vec![SponsoredMessage {
                message_id: 9901,
                is_recommended: false,
                can_be_reported: false,
                content: MessageContent::Text(quill::telegram::envelope::TextContent {
                    text: english_text.to_string(),
                    entities: Vec::new(),
                    link_preview: None,
                    link_preview_options: None,
                    animated: None,
                }),
                sponsor: AdvertisementSponsor {
                    url: "https://example.com".into(),
                    photo: None,
                    info: String::new(),
                },
                title: "Jared".into(),
                button_text: "SEND MESSAGE".into(),
                additional_info: String::new(),
            }],
            messages_before_first: 1,
            messages_between: 4,
        });

        app.open_newsfeed(cx);
        app.newsfeed.screen = crate::ui::newsfeed_state::NewsfeedScreen::Open {
            tab: NewsfeedTab::ForYou,
        };
    });
    frames(&mut vcx);

    let snippet_bounds = vcx
        .debug_bounds("newsfeed-collapsed-snippet-8001")
        .expect("hebrew collapsed snippet bounds");
    let thumb_bounds = vcx
        .debug_bounds("newsfeed-collapsed-thumb-8001")
        .expect("hebrew collapsed thumb bounds");
    assert!(
        snippet_bounds.size.width > px(100.),
        "snippet width should be substantial: {:?}",
        snippet_bounds
    );
    assert!(
        snippet_bounds.right() + px(6.) <= thumb_bounds.left(),
        "RTL snippet ({:?}) must not collide with right thumbnail ({:?})",
        snippet_bounds,
        thumb_bounds
    );

    // Verify BidiParagraph assigns RTL rows for Hebrew/Arabic/Persian/Syriac and LTR for English.
    vcx.update(|window, _| {
        let clamped_he = clamp_collapsed_preview(hebrew_text, true);
        let run = TextRun {
            len: clamped_he.len(),
            font: font("Helvetica"),
            color: gpui_kit::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let para_he = BidiParagraph::layout(
            &SharedString::from(clamped_he),
            &[run],
            px(14.),
            px(20.),
            Some(snippet_bounds.size.width),
            window,
        )
        .expect("bidi paragraph for Hebrew");
        let rows_he: Vec<(gpui_kit::Pixels, bool)> = para_he.row_shapes().collect();
        assert!(rows_he.len() >= 2, "Hebrew snippet should wrap");
        assert!(rows_he.iter().all(|(_, rtl)| *rtl));
        let first_char_pos = para_he
            .position_for_index(0, snippet_bounds.size.width)
            .expect("first char position");
        assert!(
            first_char_pos.x > snippet_bounds.size.width * 0.5,
            "first Hebrew character should be on the right (leading) edge: {:?}",
            first_char_pos
        );

        let run_en = TextRun {
            len: english_text.len(),
            font: font("Helvetica"),
            color: gpui_kit::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        assert!(
            BidiParagraph::layout(
                &SharedString::from(english_text),
                &[run_en],
                px(14.),
                px(20.),
                Some(snippet_bounds.size.width),
                window,
            )
            .is_none(),
            "pure LTR text does not enter BidiParagraph"
        );
    });
}

#[gpui_kit::test]
fn expanded_rtl_mixed_bidi_quotes_and_show_more_layout(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_rtl_app(cx, "newsfeed-rtl-expanded");

    let mixed_post = "שלום עולם\nEnglish middle paragraph for testing.\nציטוט חשוב בעברית";
    let quote_start = mixed_post.find("ציטוט").expect("quote offset");
    let entities = vec![
        TextEntity {
            utf8_start: 0,
            utf8_end: "שלום".len(),
            kind: TextEntityKind::Bold,
        },
        TextEntity {
            utf8_start: quote_start,
            utf8_end: mixed_post.len(),
            kind: TextEntityKind::BlockQuote,
        },
    ];
    let long_rtl = "שורה ארוכה בעברית לבדיקת כפתור הצג עוד בפיד החדשות. ".repeat(18);

    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.newsfeed.availability.available = true;
        apply_json(
            session,
            r#"{"@type":"updateNewChat","chat":{"id":-1007010,"title":"חדשות כאן","type":{"@type":"chatTypeSupergroup","supergroup_id":7010,"is_channel":true},"unread_count":0}}"#,
        );
        let msgs = vec![
            text_msg(-1007010, 8101, mixed_post, entities),
            text_msg(-1007010, 8102, &long_rtl, Vec::new()),
        ];
        session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
            recommendation_id: 100,
            items: msgs
                .iter()
                .enumerate()
                .map(|(idx, m)| NewsfeedItem::Message {
                    message: Box::new(m.clone()),
                    recommendation_rank: idx as i32 + 1,
                })
                .collect(),
        }]);
        session.newsfeed.feeds.insert(
            0,
            ChannelFeed {
                items: msgs,
                page: Fetch::Ready(FeedCursor::default()),
            },
        );
        app.chat_prefs.newsfeed_view_mode = NewsfeedViewMode::Expanded;
        app.open_newsfeed(cx);
        app.newsfeed.screen = crate::ui::newsfeed_state::NewsfeedScreen::Open {
            tab: NewsfeedTab::ForYou,
        };
    });
    frames(&mut vcx);

    let card_bounds = vcx
        .debug_bounds("newsfeed-expanded-card-8101")
        .expect("expanded card bounds");
    let body_bounds = vcx
        .debug_bounds("newsfeed-expanded-body-8101")
        .expect("expanded body bounds");
    assert!(
        body_bounds.size.width + px(40.) >= card_bounds.size.width,
        "expanded RTL/mixed body ({:?}) must span card width ({:?})",
        body_bounds,
        card_bounds
    );

    let show_more_bounds = vcx
        .debug_bounds("newsfeed-show-more-8102")
        .expect("show more wrapper on long RTL post");
    assert!(show_more_bounds.size.width > px(100.));

    // Verify per-paragraph direction in BidiParagraph for mixed Hebrew + English post.
    vcx.update(|window, _| {
        let run = TextRun {
            len: mixed_post.len(),
            font: font("Helvetica"),
            color: gpui_kit::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let para = BidiParagraph::layout(
            &SharedString::from(mixed_post),
            &[run],
            px(14.),
            px(20.),
            Some(body_bounds.size.width),
            window,
        )
        .expect("mixed bidi paragraph");
        let rows: Vec<(gpui_kit::Pixels, bool)> = para.row_shapes().collect();
        assert_eq!(rows.len(), 3);
        assert!(rows[0].1, "first paragraph is Hebrew (RTL)");
        assert!(!rows[1].1, "second paragraph is English (LTR)");
        assert!(rows[2].1, "third paragraph is Hebrew (RTL)");
    });
}

#[gpui_kit::test]
fn expanded_mixed_bidi_blockquote_fills_width_in_newsfeed(cx: &mut TestAppContext) {
    let (app, mut vcx) = new_rtl_app(cx, "newsfeed-rtl-mixed-quote");
    let mixed_quote = "English quote line\nציטוט בעברית";
    let entities = vec![TextEntity {
        utf8_start: 0,
        utf8_end: mixed_quote.len(),
        kind: TextEntityKind::BlockQuote,
    }];

    app.update(&mut vcx, |app, cx| {
        let session = app.demo_session.as_mut().expect("demo session");
        session.newsfeed.availability.available = true;
        apply_json(
            session,
            r#"{"@type":"updateNewChat","chat":{"id":-1007011,"title":"חדשות כאן","type":{"@type":"chatTypeSupergroup","supergroup_id":7011,"is_channel":true},"unread_count":0}}"#,
        );
        let msgs = vec![text_msg(-1007011, 8201, mixed_quote, entities)];
        session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
            recommendation_id: 101,
            items: vec![NewsfeedItem::Message {
                message: Box::new(msgs[0].clone()),
                recommendation_rank: 1,
            }],
        }]);
        session.newsfeed.feeds.insert(
            0,
            ChannelFeed {
                items: msgs,
                page: Fetch::Ready(FeedCursor::default()),
            },
        );
        app.chat_prefs.newsfeed_view_mode = NewsfeedViewMode::Expanded;
        app.open_newsfeed(cx);
        app.newsfeed.screen = crate::ui::newsfeed_state::NewsfeedScreen::Open {
            tab: NewsfeedTab::ForYou,
        };
    });
    frames(&mut vcx);

    let card_bounds = vcx
        .debug_bounds("newsfeed-expanded-card-8201")
        .expect("expanded card bounds");
    let body_bounds = vcx
        .debug_bounds("newsfeed-expanded-body-8201")
        .expect("expanded body bounds");
    assert!(
        body_bounds.size.width + px(40.) >= card_bounds.size.width,
        "mixed-bidi quote body ({:?}) must span card width ({:?})",
        body_bounds,
        card_bounds
    );
    vcx.update(|window, _| {
        let run = TextRun {
            len: mixed_quote.len(),
            font: font("Helvetica"),
            color: gpui_kit::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let para = BidiParagraph::layout(
            &SharedString::from(mixed_quote),
            &[run],
            px(14.),
            px(20.),
            Some(body_bounds.size.width),
            window,
        )
        .expect("mixed bidi quote paragraph");
        let rows: Vec<(gpui_kit::Pixels, bool)> = para.row_shapes().collect();
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].1, "first quote line is English (LTR)");
        assert!(rows[1].1, "second quote line is Hebrew (RTL)");
    });
}
