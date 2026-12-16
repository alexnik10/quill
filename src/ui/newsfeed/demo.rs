//! Screenshot demo for Newsfeed UX polish (`ready-newsfeed`).
//!
//! `QUILL_DEMO_NEWSFEED` selects the initial state:
//! - `collapsed` (default): Newsfeed open in Collapsed mode.
//! - `expanded`: Newsfeed open in Expanded mode.
//! - `transition`: opens in Collapsed then toggles to Expanded (pair with
//!   `QUILL_MOTION_HOLD_MS=100` to freeze mid-animation).
//! - `chat-back`: opens Newsfeed in Expanded mode, scrolls slightly, then
//!   opens a channel post so the conversation header shows Back to Newsfeed.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use super::super::demo::seed_ready_chats_session;
use super::super::newsfeed_state::NewsfeedTab;
use super::super::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::*;
use quill::diagnostics::{DiagnosticSink, MemorySink};
use quill::ids::{ChatId, MessageId};
use quill::settings::NewsfeedViewMode;
use quill::state::fetch::Fetch;
use quill::state::{ChannelFeed, FeedCursor, NewsfeedAds, NewsfeedSponsored, Session};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{
    EnvelopePayload, NewsfeedInterestCategories, NewsfeedInterestCategory, NewsfeedItem,
    NewsfeedRecommendations, ParsedMessage, SponsoredMessage,
};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

register_demos![
    DemoSpec::ready(
        "ready-newsfeed",
        seed_newsfeed_demo,
        "screenshot demo — Newsfeed Collapsed/Expanded and Back to Newsfeed"
    )
    .setup(QuillApp::demo_newsfeed)
    .timing(900, 3500)
];

const RUST_CHANNEL: i64 = -1001401;
const DESIGN_CHANNEL: i64 = -1001402;
const TECH_CHANNEL: i64 = 13;

fn parse_msg(chat_id: i64, id: i64, date: i32, text: &str, views: i32) -> Option<ParsedMessage> {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
    let seq = AtomicU64::new(1);
    let escaped = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    let json = format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{chat_id},"date":{date},"is_outgoing":false,"interaction_info":{{"@type":"messageInteractionInfo","view_count":{views},"forward_count":14}},"content":{{"@type":"messageText","text":{{"@type":"formattedText","text":"{escaped}","entities":[]}}}}}}}}"#
    );
    let env = copy_and_parse(&json, &seq, &sink);
    if let Some(owned) = env
        && let EnvelopePayload::Messages(
            quill::telegram::envelope::MessagesPayload::UpdateNewMessage(msg),
        ) = owned.envelope.payload
    {
        return Some(msg);
    }
    None
}

fn apply_json(session: &mut Session, seq: &AtomicU64, json: &str) {
    let sink: Arc<dyn DiagnosticSink> = Arc::new(quill::diagnostics::MemorySink::new());
    if let Some(owned) = copy_and_parse(json, seq, &sink) {
        session.apply(owned);
    }
}

fn seed_newsfeed_demo(sink: Arc<MemorySink>) -> Session {
    let mut session = seed_ready_chats_session(sink);
    let seq = AtomicU64::new(session.last_seq.saturating_add(1));

    let updates = [
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":13,"usernames":{"@type":"usernames","active_usernames":["demo_channel"],"disabled_usernames":[],"editable_username":"demo_channel","collectible_usernames":[]},"is_channel":true,"is_hidden_from_chat_lists":true,"member_count":12480,"status":{"@type":"chatMemberStatusMember"}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-1001401,"title":"Rust & GPUI Weekly","type":{"@type":"chatTypeSupergroup","supergroup_id":1401,"is_channel":true},"unread_count":0}}"#,
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":1401,"usernames":{"@type":"usernames","active_usernames":["rust_gpui"],"disabled_usernames":[],"editable_username":"rust_gpui","collectible_usernames":[]},"is_channel":true,"is_hidden_from_chat_lists":true,"member_count":48200,"status":{"@type":"chatMemberStatusMember"}}}"#,
        r#"{"@type":"updateNewChat","chat":{"id":-1001402,"title":"Interface Craft","type":{"@type":"chatTypeSupergroup","supergroup_id":1402,"is_channel":true},"unread_count":0}}"#,
        r#"{"@type":"updateSupergroup","supergroup":{"@type":"supergroup","id":1402,"usernames":{"@type":"usernames","active_usernames":["interface_craft"],"disabled_usernames":[],"editable_username":"interface_craft","collectible_usernames":[]},"is_channel":true,"is_hidden_from_chat_lists":false,"member_count":19500,"status":{"@type":"chatMemberStatusMember"}}}"#,
        r#"{"@type":"updateChatFolders","chat_folders":[{"@type":"chatFolderInfo","id":1,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Tech","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Custom"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false},{"@type":"chatFolderInfo","id":2,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Design","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Palette"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false}],"main_chat_list_position":0,"are_tags_enabled":false}"#,
        r#"{"@type":"updateNewMessage","message":{"id":2001,"chat_id":13,"is_outgoing":false,"date":1790632100,"interaction_info":{"@type":"messageInteractionInfo","view_count":8420,"forward_count":41},"content":{"@type":"messageText","text":{"@type":"formattedText","text":"Quill 0.9 introduces smooth density transitions and anchored return navigation from any Newsfeed post right back to your reading spot.","entities":[]}}}}"#,
        r#"{"@type":"updateNewMessage","message":{"id":2002,"chat_id":13,"is_outgoing":false,"date":1790632200,"interaction_info":{"@type":"messageInteractionInfo","view_count":9150,"forward_count":63},"content":{"@type":"messageText","text":{"@type":"formattedText","text":"Inside the channel thread: every header pill, glass border, and compact button scales cleanly across desktop and narrow single-column windows.","entities":[]}}}}"#,
        r#"{"@type":"updateNewMessage","message":{"id":2003,"chat_id":13,"is_outgoing":false,"date":1790632300,"interaction_info":{"@type":"messageInteractionInfo","view_count":11200,"forward_count":92},"content":{"@type":"messageText","text":{"@type":"formattedText","text":"Follow-up notes: Escape closes open overlays first, then returns straight back to your preserved Newsfeed feed, search, and scroll position.","entities":[]}}}}"#,
    ];
    for json in updates {
        apply_json(&mut session, &seq, json);
    }

    if let Some(chat) = session.chats.get_mut(&TECH_CHANNEL) {
        chat.title = "Quill Engineering".into();
    }

    session.newsfeed.availability.available = true;
    session.newsfeed.interests = Fetch::Ready(NewsfeedInterestCategories {
        categories: vec![
            NewsfeedInterestCategory {
                id: 1,
                title: "Technology".into(),
                emoji: "💻".into(),
                custom_emoji_id: 0,
            },
            NewsfeedInterestCategory {
                id: 2,
                title: "Design".into(),
                emoji: "🎨".into(),
                custom_emoji_id: 0,
            },
            NewsfeedInterestCategory {
                id: 3,
                title: "Rust".into(),
                emoji: "🦀".into(),
                custom_emoji_id: 0,
            },
            NewsfeedInterestCategory {
                id: 4,
                title: "Science".into(),
                emoji: "🔬".into(),
                custom_emoji_id: 0,
            },
        ],
        selected_category_ids: vec![1, 2, 3],
    });

    let long_post = (1..=12)
        .map(|i| {
            format!(
                "Paragraph {i}: Smooth card transitions preserve your exact reading anchor across Collapsed and Expanded modes without losing place."
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let msgs: Vec<ParsedMessage> = [
        parse_msg(
            TECH_CHANNEL,
            2001,
            1790632100,
            "Quill 0.9 introduces smooth density transitions and anchored return navigation from any Newsfeed post right back to your reading spot.",
            8420,
        ),
        parse_msg(RUST_CHANNEL, 3001, 1790632050, &long_post, 42100),
        parse_msg(
            DESIGN_CHANNEL,
            4001,
            1790631980,
            "Floating Liquid Glass headers keep translucent depth intact while compact mode trims padding cleanly on smaller displays.",
            15800,
        ),
        parse_msg(
            TECH_CHANNEL,
            2002,
            1790631920,
            "Inside the channel thread: every header pill, glass border, and compact button scales cleanly across desktop and narrow single-column windows.",
            9150,
        ),
        parse_msg(
            RUST_CHANNEL,
            3002,
            1790631860,
            "Zero-panic state machines keep transient UI state scoped to its true owner and reset cleanly on account or chat switches.",
            27400,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();

    let rec_items = msgs
        .iter()
        .enumerate()
        .map(|(idx, message)| NewsfeedItem::Message {
            message: Box::new(message.clone()),
            recommendation_rank: idx as i32 + 1,
        })
        .collect();

    session.newsfeed.recommended = Fetch::Ready(vec![NewsfeedRecommendations {
        recommendation_id: 401,
        items: rec_items,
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
            message_id: 9501,
            is_recommended: false,
            can_be_reported: true,
            content: quill::telegram::envelope::MessageContent::Text(
                quill::telegram::envelope::TextContent {
                    text: "Build native desktop apps faster with GPU-accelerated rendering.".into(),
                    entities: Vec::new(),
                    link_preview: None,
                    animated: None,
                },
            ),
            sponsor: quill::telegram::envelope::AdvertisementSponsor {
                url: "https://example.com/demo".into(),
                photo: None,
                info: String::new(),
            },
            title: "GPUI Studio".into(),
            button_text: "Explore".into(),
            additional_info: "Sponsored partner".into(),
        }],
        messages_before_first: 2,
        messages_between: 4,
    });

    session
}

impl QuillApp {
    fn demo_newsfeed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let variant = std::env::var("QUILL_DEMO_NEWSFEED").unwrap_or_else(|_| "collapsed".into());
        let glass_on =
            std::env::var("QUILL_DEMO_GLASSINESS").is_ok_and(|v| !v.is_empty() && v != "off");
        let left_rail = std::env::var("QUILL_DEMO_FOLDER_RAIL").as_deref() == Ok("left");
        if glass_on || left_rail {
            self.set_appearance(cx, |a| {
                if glass_on {
                    a.material = quill::glass::Material::Glass;
                }
                if left_rail {
                    a.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
                }
            });
        }
        self.chat_prefs.show_newsfeed = true;
        self.chat_prefs.newsfeed_view_mode = match variant.as_str() {
            "expanded" | "chat-back" => NewsfeedViewMode::Expanded,
            _ => NewsfeedViewMode::Collapsed,
        };
        self.open_newsfeed(cx);
        self.newsfeed.screen = super::super::newsfeed_state::NewsfeedScreen::Open {
            tab: NewsfeedTab::ForYou,
        };

        if variant == "transition" {
            let view = cx.entity().downgrade();
            // screen-scope: one-account screenshot demo setting up its target frame.
            // window-scope: the demo's single main window.
            window.on_next_frame(move |window, _cx| {
                // screen-scope: one-account screenshot demo setting up its target frame.
                // window-scope: the demo's single main window.
                window.on_next_frame(move |_, cx| {
                    let _ = view.update(cx, |app, cx| {
                        app.toggle_newsfeed_view_mode(cx);
                    });
                });
            });
        } else if variant == "chat-back" {
            let view = cx.entity().downgrade();
            // screen-scope: one-account screenshot demo setting up its target frame.
            // window-scope: the demo's single main window.
            window.on_next_frame(move |window, _cx| {
                // screen-scope: one-account screenshot demo setting up its target frame.
                // window-scope: the demo's single main window.
                window.on_next_frame(move |window, cx| {
                    let _ = view.update(cx, |app, cx| {
                        app.newsfeed.scroll.set_offset(point(px(0.), px(-120.)));
                        app.newsfeed_open_message(
                            ChatId(TECH_CHANNEL),
                            MessageId(2002),
                            None,
                            window,
                            cx,
                        );
                    });
                });
            });
        }
        cx.notify();
    }
}
