//! Browser WASM demo hooks on `QuillApp`: rich offline showcase seeding
//! (Weekend Hikers + varied built-in chat wallpapers, Newsfeed with Navigator
//! and Collapsed/Expanded posts, Full-Pane Pinned Messages) and scripted
//! attract-mode tour actions.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::demo::seed_ready_chats_session;
use super::screenshot_demo::{DemoSpec, ScreenshotDemo, register_demos};
pub(crate) use super::shell::QuillShell;
use super::showcase_demo::{HIKERS, LUNCH, MAYA, PHOTO_CHANNEL, Scene, apply_ready_showcase};
use gpui_kit::*;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::ChatId;
use quill::settings::{NewsfeedViewMode, ThemeChoice};
use quill::state::fetch::Fetch;
use quill::state::{ChannelFeed, FeedCursor, RequestPurpose, Session};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{
    Background, BackgroundFill, BackgroundType, EnvelopePayload, NewsfeedInterestCategories,
    NewsfeedInterestCategory, NewsfeedItem, NewsfeedRecommendations, ParsedMessage,
};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

const WASM_DEMO_KIND: &str = "wasm-website-demo";
const DEMO_REPLY_TEXT: &str = "On my way! Bringing extra trail mix and hot coffee.";

register_demos![DemoSpec::ready(
    WASM_DEMO_KIND,
    seed_wasm_website_session,
    "Interactive Quill web demo (offline synthetic data)"
)];

/// Returns the registered [`ScreenshotDemo`] for the browser website demo.
pub(crate) fn demo_spec() -> Option<ScreenshotDemo> {
    ScreenshotDemo::from_kind(WASM_DEMO_KIND)
}

/// Seeds the rich offline showcase session: Weekend Hikers, Lunch, Maya,
/// Photo Channel, varied built-in chat wallpapers, Full-Pane Pinned Messages,
/// and Newsfeed ("For You" + "Channels" + interest categories).
pub(crate) fn seed_wasm_website_session(sink: Arc<MemorySink>) -> Session {
    let mut session = seed_ready_chats_session(sink.clone());
    let seq = AtomicU64::new(session.last_seq.saturating_add(1));
    apply_ready_showcase(&mut session, &sink, &seq, Scene::Hikers);

    // Built-in gradient backgrounds for the Appearance / Chat Look picker.
    let make_bg = |id: i64, name: &str, top: u32, bottom: u32| Background {
        id,
        is_default: false,
        is_dark: false,
        name: name.into(),
        file: None,
        thumbnail: None,
        kind: BackgroundType::Fill(BackgroundFill::Gradient {
            top,
            bottom,
            angle: 0,
        }),
    };
    let installed = vec![
        make_bg(901, "twilight", 0x18304E, 0x29597B),
        make_bg(902, "ember", 0x2C214B, 0x442D51),
        make_bg(903, "forest", 0x1C472E, 0x2F4545),
    ];
    for dark in [false, true] {
        session
            .chats_state
            .installed_backgrounds
            .theme_mut(dark)
            .succeed(installed.clone());
    }

    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let apply = |session: &mut Session, json: &str| {
        if let Some(owned) = copy_and_parse(json, &seq, &dyn_sink) {
            session.apply(owned);
        }
    };

    // Varied built-in gradient/freeform wallpapers across demo chats.
    let wallpapers: [(i64, i64, &str); 4] = [
        (
            HIKERS,
            9101,
            r#"{"@type":"backgroundTypeFill","fill":{"@type":"backgroundFillFreeformGradient","colors":[1584942,2113349,1722684,2709595]}}"#,
        ),
        (
            MAYA,
            9102,
            r#"{"@type":"backgroundTypeFill","fill":{"@type":"backgroundFillFreeformGradient","colors":[2892107,4468049,2108733,3418456]}}"#,
        ),
        (
            LUNCH,
            9103,
            r#"{"@type":"backgroundTypeFill","fill":{"@type":"backgroundFillGradient","top_color":1853230,"bottom_color":3097925,"rotation_angle":135}}"#,
        ),
        (
            PHOTO_CHANNEL,
            9104,
            r#"{"@type":"backgroundTypeFill","fill":{"@type":"backgroundFillFreeformGradient","colors":[1518125,2243652,1851449,2902863]}}"#,
        ),
    ];
    for (chat_id, bg_id, bg_type) in wallpapers {
        let json = format!(
            r#"{{"@type":"updateChatBackground","chat_id":{chat_id},"background":{{"@type":"chatBackground","background":{{"@type":"background","id":"{bg_id}","is_default":false,"is_dark":true,"name":"demo-{bg_id}","document":null,"type":{bg_type}}},"dark_theme_dimming":18}}}}"#
        );
        apply(&mut session, &json);
    }

    // Full-Pane Pinned Messages on Weekend Hikers.
    let extra = session.request(RequestPurpose::GetPinnedMessages, Some(ChatId(HIKERS)));
    session
        .messages
        .pinned_messages
        .entry(HIKERS)
        .or_default()
        .begin_with(extra);
    let now = quill::local_time::now_unix();
    let pinned_json = format!(
        r#"{{"@type":"foundChatMessages","@extra":"{}","total_count":3,"next_from_message_id":0,"messages":[
            {{"id":99003,"chat_id":{HIKERS},"is_outgoing":false,"is_pinned":true,"date":{t3},"sender_id":{{"@type":"messageSenderUser","user_id":102}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Trailhead parking & carpool map: https://example.com/ridge-trail","entities":[]}},"link_preview":{{"@type":"linkPreview","url":"https://example.com/ridge-trail","display_url":"example.com/ridge-trail","site_name":"TrailGuide","title":"North Ridge Loop — 9.4 km","description":{{"@type":"formattedText","text":"Moderate climb, panoramic summit view, cafe stop at the trailhead.","entities":[]}},"type":{{"@type":"linkPreviewTypeArticle"}}}}}}}},
            {{"id":99002,"chat_id":{HIKERS},"is_outgoing":true,"is_pinned":true,"date":{t2},"sender_id":{{"@type":"messageSenderUser","user_id":101}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Packing checklist: 2L water, light windbreaker, headlamp just in case we stay for sunset.","entities":[]}}}}}},
            {{"id":99001,"chat_id":{HIKERS},"is_outgoing":false,"is_pinned":true,"date":{t1},"sender_id":{{"@type":"messageSenderUser","user_id":103}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"Saturday 07:30 sharp at the north lot! Coffee thermos is already packed.","entities":[]}}}}}}
        ]}}"#,
        extra.0,
        t1 = now.saturating_sub(172_800),
        t2 = now.saturating_sub(86_400),
        t3 = now.saturating_sub(7_200),
    );
    apply(&mut session, &pinned_json);

    // Rich Newsfeed posts ("For You" and "Channels") + interest categories.
    let make_post = |chat_id: i64, id: i64, age_secs: i64, text: &str| -> Option<ParsedMessage> {
        let escaped = serde_json::to_string(text).unwrap_or_default();
        let date = now.saturating_sub(age_secs);
        let json = format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{chat_id},"date":{date},"is_outgoing":false,"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":{escaped},"entities":[]}}}}}}}}"#
        );
        let env = copy_and_parse(&json, &seq, &dyn_sink)?;
        match env.envelope.payload {
            EnvelopePayload::Messages(
                quill::telegram::envelope::MessagesPayload::UpdateNewMessage(msg),
            ) => Some(msg),
            _ => None,
        }
    };

    let posts: Vec<ParsedMessage> = [
        (
            PHOTO_CHANNEL,
            88001,
            900,
            "Golden hour over the Pacific coast — shot at 35mm f/2 with zero post-processing.\n\nNotice how the haze softens the distant headlands while the foreground rocks keep crisp micro-contrast. Full RAW breakdown and lens notes are up in the thread below.",
        ),
        (
            PHOTO_CHANNEL,
            88002,
            3_600,
            "Rust + GPU-accelerated UIs in 2026: why retaining scene primitives on the GPU cuts cold-launch latency by 4x and keeps memory under a third of traditional widget toolkits.\n\nWe benchmarked scrolling 10,000 rich chat rows at 120 Hz with zero dropped frames.",
        ),
        (
            PHOTO_CHANNEL,
            88003,
            7_200,
            "Weekend trail report: North Ridge is completely snow-free up to 1,850m. Wildflowers are peaking along the west switchbacks and the summit shelter reopened for the season.",
        ),
        (
            PHOTO_CHANNEL,
            88004,
            14_400,
            "Typography tip: pairing generous 1.45 line-height with optical bubble padding makes long channel posts effortless to scan in both Collapsed and Expanded Newsfeed modes.",
        ),
    ]
    .into_iter()
    .filter_map(|(chat_id, id, age, text)| make_post(chat_id, id, age, text))
    .collect();

    session.newsfeed.availability.available = true;
    session.newsfeed.interests = Fetch::Ready(NewsfeedInterestCategories {
        categories: vec![
            NewsfeedInterestCategory {
                id: 1,
                title: "Photography".into(),
                emoji: "📷".into(),
                custom_emoji_id: 0,
            },
            NewsfeedInterestCategory {
                id: 2,
                title: "Rust & Systems".into(),
                emoji: "🦀".into(),
                custom_emoji_id: 0,
            },
            NewsfeedInterestCategory {
                id: 3,
                title: "Outdoors".into(),
                emoji: "🏔️".into(),
                custom_emoji_id: 0,
            },
            NewsfeedInterestCategory {
                id: 4,
                title: "Design".into(),
                emoji: "🎨".into(),
                custom_emoji_id: 0,
            },
        ],
        selected_category_ids: vec![1, 2, 3],
    });
    let rec_items: Vec<NewsfeedItem> = posts
        .iter()
        .enumerate()
        .map(|(ix, message)| NewsfeedItem::Message {
            message: Box::new(message.clone()),
            recommendation_rank: (ix + 1) as i32,
        })
        .collect();
    session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
        recommendation_id: 77,
        items: rec_items,
    }]);
    session.newsfeed.feeds.insert(
        0,
        ChannelFeed {
            items: posts,
            page: Fetch::Ready(FeedCursor::default()),
        },
    );

    session.open_chat(ChatId(HIKERS));
    session
}

impl QuillApp {
    /// Post-construction setup for the browser WASM demo: enables Newsfeed,
    /// starts in Dark theme with Collapsed Newsfeed density.
    pub(crate) fn setup_wasm_website_demo(&mut self, cx: &mut Context<Self>) {
        self.chat_prefs.show_newsfeed = true;
        self.chat_prefs.newsfeed_view_mode = NewsfeedViewMode::Collapsed;
        self.appearance.theme = ThemeChoice::Dark;
        self.appearance.font_family = "Inter".into();
        self.apply_appearance(cx);
        cx.notify();
    }

    /// Beat: return to Weekend Hikers chat cleanly.
    pub(crate) fn wasm_tour_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_newsfeed_view(cx);
        self.close_pinned_messages_view(cx);
        self.select_chat_with(ChatId(HIKERS), false, window, cx);
        cx.notify();
    }

    /// Beat: gently scroll the conversation history.
    pub(crate) fn wasm_tour_scroll_history(&mut self, cx: &mut Context<Self>) {
        self.close_newsfeed_view(cx);
        self.close_pinned_messages_view(cx);
        self.history.scroller.update(cx, |scroller, cx| {
            scroller.scroll_to_item(1, cx);
        });
        cx.notify();
    }

    /// Beat: switch to Maya's chat (showing its distinct built-in wallpaper).
    pub(crate) fn wasm_tour_switch_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_newsfeed_view(cx);
        self.close_pinned_messages_view(cx);
        self.select_chat_with(ChatId(MAYA), false, window, cx);
        cx.notify();
    }

    /// Beat: type a mock reply into the real composer input.
    pub(crate) fn wasm_tour_type_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_newsfeed_view(cx);
        self.close_pinned_messages_view(cx);
        self.select_chat_with(ChatId(MAYA), false, window, cx);
        self.composer.update(cx, |input, cx| {
            input.set_value(DEMO_REPLY_TEXT, window, cx);
        });
        cx.notify();
    }

    /// Beat: commit the mock reply into the offline demo session and clear the
    /// composer so the outgoing bubble appears live.
    pub(crate) fn wasm_tour_submit_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_newsfeed_view(cx);
        self.close_pinned_messages_view(cx);
        self.select_chat_with(ChatId(MAYA), false, window, cx);
        let text = self.composer.read(cx).value().to_string();
        let reply = if text.trim().is_empty() {
            DEMO_REPLY_TEXT.to_string()
        } else {
            text
        };
        let chat_id = ChatId(MAYA);
        if let Some(session) = self.demo_session.as_mut() {
            let seq = AtomicU64::new(session.last_seq.saturating_add(1));
            let sink: Arc<dyn DiagnosticSink> = self.demo_ui.sink.clone();
            let next_id =
                700_000_i64.saturating_add(seq.load(std::sync::atomic::Ordering::Relaxed) as i64);
            let now = quill::local_time::now_unix();
            let escaped = serde_json::to_string(&reply).unwrap_or_default();
            let json = format!(
                r#"{{"@type":"updateNewMessage","message":{{"id":{next_id},"chat_id":{},"is_outgoing":true,"date":{now},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":{escaped},"entities":[]}}}}}}}}"#,
                chat_id.0
            );
            if let Some(owned) = copy_and_parse(&json, &seq, &sink) {
                session.apply(owned);
            }
        }
        self.composer.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.notify();
    }

    /// Beat: open the Full-Pane Pinned Messages view on Weekend Hikers.
    pub(crate) fn wasm_tour_open_pinned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_newsfeed_view(cx);
        self.select_chat_with(ChatId(HIKERS), false, window, cx);
        self.open_pinned_messages_view(ChatId(HIKERS), cx);
        cx.notify();
    }

    /// Beat: close the Full-Pane Pinned Messages view.
    pub(crate) fn wasm_tour_close_pinned(&mut self, cx: &mut Context<Self>) {
        self.close_pinned_messages_view(cx);
        cx.notify();
    }

    /// Beat: open Newsfeed with Navigator sidebar.
    pub(crate) fn wasm_tour_open_newsfeed(&mut self, cx: &mut Context<Self>) {
        self.close_pinned_messages_view(cx);
        self.open_newsfeed(cx);
        cx.notify();
    }

    /// Beat: toggle Newsfeed Collapsed <-> Expanded density.
    pub(crate) fn wasm_tour_toggle_newsfeed_expanded(&mut self, cx: &mut Context<Self>) {
        self.close_pinned_messages_view(cx);
        self.open_newsfeed(cx);
        self.toggle_newsfeed_view_mode(cx);
        cx.notify();
    }

    /// Beat: return to chat and toggle Floating <-> Classic layout.
    pub(crate) fn wasm_tour_toggle_layout(&mut self, cx: &mut Context<Self>) {
        self.close_newsfeed_view(cx);
        self.close_pinned_messages_view(cx);
        self.set_appearance(cx, |appearance| {
            appearance.layout = appearance.layout.toggled();
        });
        cx.notify();
    }

    /// Beat: toggle Dark <-> Light theme.
    pub(crate) fn wasm_tour_toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.close_newsfeed_view(cx);
        self.close_pinned_messages_view(cx);
        self.set_appearance(cx, |appearance| {
            appearance.theme = match appearance.theme {
                ThemeChoice::Light => ThemeChoice::Dark,
                ThemeChoice::Dark | ThemeChoice::HighContrast => ThemeChoice::Light,
            };
        });
        cx.notify();
    }
}
