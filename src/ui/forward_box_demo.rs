//! Screenshot demo for the forward box (`forward_box`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use gpui_kit::*;
use quill::ids::ChatId;

impl QuillApp {
    /// Demo: the box over a chat list with Saved Messages, people (online,
    /// last seen, a bot), a group, a channel and right-to-left names; two
    /// chats chosen. `QUILL_DEMO_FORWARD_BOX=empty` opens it with nothing
    /// chosen.
    fn demo_ready_forward_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use quill::composer::ForwardDraft;
        use quill::ids::MessageId;
        let glass_override = match std::env::var("QUILL_DEMO_GLASSINESS").as_deref() {
            Ok("off") => Some(quill::glass::Material::Solid),
            Ok(v) if !v.is_empty() => Some(quill::glass::Material::Glass),
            _ => None,
        };
        let compact = std::env::var("QUILL_DEMO_DENSITY").as_deref() == Ok("compact");
        if glass_override.is_some() || compact {
            self.set_appearance(cx, |a| {
                if let Some(material) = glass_override {
                    a.material = material;
                }
                if compact {
                    a.density = quill::density::Density::Compact;
                }
            });
        }
        self.demo_seed_share_chats();
        if let Some(mut draft) =
            ForwardDraft::from_message(ChatId(11), quill::ids::TopicId::None, MessageId(101), false)
        {
            draft.toggle(ChatId(11), quill::ids::TopicId::None, MessageId(102), false);
            self.share.forward = crate::ui::forward_stage::ForwardStage::Selecting(draft);
        }
        self.open_forward_picker(window, cx);
        if let Ok(raw) = std::env::var("QUILL_DEMO_FORWARD_FOLDER")
            && let Ok(folder_id) = raw.parse::<i32>()
        {
            self.select_forward_folder(Some(folder_id), cx);
        }
        if std::env::var("QUILL_DEMO_FORWARD_BOX").as_deref() != Ok("empty") {
            self.share.toggle_tick(ChatId(61));
            self.share.toggle_tick(ChatId(63));
        }
    }

    /// Demo: right-to-left names in lists and the chat header, with the
    /// Hebrew group open (`bidi_line::name_line`). Type into the sidebar
    /// search to list the chats as search results.
    fn demo_ready_rtl_names(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.demo_seed_share_chats();
        if let Some(session) = self.demo_session.as_mut() {
            session.open_chat(ChatId(63));
        }
    }

    /// Demo: "Reply in Another Chat" for a message of chat 11.
    fn demo_ready_reply_elsewhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use quill::composer::ComposerReplyTo;
        use quill::ids::MessageId;
        self.demo_seed_share_chats();
        self.chat_ui
            .set_reply(Some(ComposerReplyTo::new(ChatId(11), MessageId(101))));
        self.open_reply_elsewhere(window, cx);
    }

    /// Saved Messages, people (online, last seen, a bot), groups and
    /// right-to-left names for the demos above.
    pub(super) fn demo_seed_share_chats(&mut self) {
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        self.demo_ui
            .seq
            .store(session.last_seq, std::sync::atomic::Ordering::SeqCst);
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            self.demo_ui.sink.clone();
        session.my_user_id = Some(99);
        let private = |id: i64| format!(r#"{{"@type":"chatTypePrivate","user_id":{id}}}"#);
        let user = |id: i64, first: &str, status: &str, kind: &str| {
            format!(
                r#"{{"@type":"updateUser","user":{{"@type":"user","id":{id},"first_name":"{first}","last_name":"","usernames":null,"phone_number":"","status":{status},"profile_photo":null,"is_contact":true,"is_mutual_contact":false,"is_close_friend":false,"is_verified":false,"is_premium":false,"is_scam":false,"is_fake":false,"type":{{"@type":"{kind}"}}}}}}"#
            )
        };
        let chats: [(i64, &str, String, &str, i64); 9] = [
            (99, "Demo me", private(99), "chatListMain", 5),
            (61, "נועה פרץ", private(61), "chatListMain", 9),
            (62, "Daniel Katz", private(62), "chatListMain", 8),
            (
                63,
                "צוות הפיתוח של קוויל",
                r#"{"@type":"chatTypeBasicGroup","basic_group_id":63}"#.to_string(),
                "chatListMain",
                7,
            ),
            (64, "Weather Bot", private(64), "chatListMain", 6),
            (
                65,
                "A very long chat title that keeps going past the edge of the box",
                private(65),
                "chatListMain",
                4,
            ),
            (66, "יעל דגן", private(66), "chatListMain", 3),
            (
                67,
                "Book Club",
                r#"{"@type":"chatTypeBasicGroup","basic_group_id":67}"#.to_string(),
                "chatListMain",
                2,
            ),
            (68, "Archived Project", private(68), "chatListArchive", 10),
        ];
        let mut jsons = vec![
            user(61, "נועה", r#"{"@type":"userStatusOnline","expires":4102444800}"#, "userTypeRegular"),
            user(62, "Daniel", r#"{"@type":"userStatusRecently","by_my_privacy_settings":false}"#, "userTypeRegular"),
            user(64, "Weather", r#"{"@type":"userStatusEmpty"}"#, "userTypeBot"),
            user(65, "Long", r#"{"@type":"userStatusLastWeek","by_my_privacy_settings":false}"#, "userTypeRegular"),
            user(66, "יעל", r#"{"@type":"userStatusOffline","was_online":1790600000}"#, "userTypeRegular"),
            user(68, "Archived", r#"{"@type":"userStatusRecently","by_my_privacy_settings":false}"#, "userTypeRegular"),
            r#"{"@type":"updateBasicGroup","basic_group":{"@type":"basicGroup","id":63,"member_count":14,"status":{"@type":"chatMemberStatusMember"},"is_active":true,"upgraded_to_supergroup_id":0}}"#.to_string(),
            r#"{"@type":"updateBasicGroup","basic_group":{"@type":"basicGroup","id":67,"member_count":6,"status":{"@type":"chatMemberStatusMember"},"is_active":true,"upgraded_to_supergroup_id":0}}"#.to_string(),
            r#"{"@type":"updateChatFolders","chat_folders":[{"@type":"chatFolderInfo","id":1,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Work","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Work"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false},{"@type":"chatFolderInfo","id":2,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Design","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Palette"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false},{"@type":"chatFolderInfo","id":3,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Reading","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Book"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false},{"@type":"chatFolderInfo","id":4,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"News","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Channels"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false},{"@type":"chatFolderInfo","id":5,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Friends","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Private"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false},{"@type":"chatFolderInfo","id":6,"name":{"@type":"chatFolderName","text":{"@type":"formattedText","text":"Travel","entities":[]},"animate_custom_emoji":false},"icon":{"@type":"chatFolderIcon","name":"Custom"},"color_id":-1,"is_shareable":false,"has_my_invite_links":false}],"main_chat_list_position":0,"are_tags_enabled":false}"#.to_string(),
        ];
        for (id, title, kind, list, order) in chats {
            jsons.push(format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":{id},"title":"{title}","type":{kind},"unread_count":0}}}}"#
            ));
            jsons.push(format!(
                r#"{{"@type":"updateChatPosition","chat_id":{id},"position":{{"@type":"chatPosition","list":{{"@type":"{list}"}},"order":"{order}","is_pinned":false}}}}"#
            ));
        }
        for (id, folder_id, order) in [
            (61, 1, 9),
            (63, 1, 8),
            (68, 1, 7),
            (67, 1, 6),
            (62, 2, 9),
            (65, 2, 8),
        ] {
            jsons.push(format!(
                r#"{{"@type":"updateChatPosition","chat_id":{id},"position":{{"@type":"chatPosition","list":{{"@type":"chatListFolder","chat_folder_id":{folder_id}}},"order":"{order}","is_pinned":false}}}}"#
            ));
        }
        for json in jsons {
            if let Some(owned) =
                quill::telegram::client::copy_and_parse(&json, &self.demo_ui.seq, &sink)
            {
                session.apply(owned);
            }
        }
    }
}

crate::ui::screenshot_demo::register_demos![
    crate::ui::screenshot_demo::DemoSpec::chats(
        "ready-forward-box",
        "screenshot demo — forward box over the chat"
    )
    .setup(QuillApp::demo_ready_forward_box),
    crate::ui::screenshot_demo::DemoSpec::chats(
        "ready-rtl-names",
        "screenshot demo — right-to-left names in lists"
    )
    .setup(QuillApp::demo_ready_rtl_names),
    crate::ui::screenshot_demo::DemoSpec::chats(
        "ready-reply-elsewhere",
        "screenshot demo — reply in another chat"
    )
    .setup(QuillApp::demo_ready_reply_elsewhere),
];
