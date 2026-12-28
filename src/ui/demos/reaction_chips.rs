//! Screenshot demo: reaction chips under messages (injected, no live
//! Telegram). The owner's case (one chosen reaction with their photo), a
//! custom emoji with two photos, counts and the Star reaction, and chips
//! under a sticker with no bubble.
#![deny(clippy::indexing_slicing)]

use crate::ui::app::QuillApp;
use crate::ui::demo::{demo_file_json, demo_media_allowlist};
use crate::ui::menu_states::MessageMenuState;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::*;
use quill::state::{RequestPurpose, Session};
use quill::telegram::client::copy_and_parse;
use quill::telegram::envelope::{StickerFormat, StickerItem};
use std::sync::atomic::Ordering;

register_demos![
    DemoSpec::chats(
        "ready-reaction-chips",
        "screenshot demo — reaction chips under messages"
    )
    .setup(QuillApp::demo_reaction_chips)
    // The column of `QUILL_DEMO_REACTION_BUTTON=open` is open by then.
    .timing(2500, 3000)
];

const CHAT: i64 = 11;
const ME: i64 = 100;
/// The first message id.
pub(in crate::ui) const CHIPS_MESSAGE: i64 = 9_601;
pub(in crate::ui) const CHIPS_CUSTOM_ID: i64 = 8_901;
/// Files take ids from here.
const FILE: i32 = 7_600;
/// The file of the `center_animation` of every demo reaction.
pub(in crate::ui) const CHIPS_CENTER_FILE: i32 = FILE + 1;
pub(in crate::ui) const CHIPS_CUSTOM_FILE: i32 = FILE + 2;
/// The file of every demo reaction's `around_animation`.
pub(in crate::ui) const CHIPS_AROUND_FILE: i32 = FILE + 5;
/// The files of every demo reaction's `appear_animation` and
/// `select_animation`, which the strips draw.
pub(in crate::ui) const CHIPS_APPEAR_FILE: i32 = FILE + 6;
pub(in crate::ui) const CHIPS_SELECT_FILE: i32 = FILE + 7;
const STAR_EFFECT_FILE: i32 = FILE + 20;

fn fixture(name: &str) -> String {
    demo_media_allowlist()
        .join(name)
        .to_string_lossy()
        .into_owned()
}

fn sticker_json(file: i32, name: &str, emoji: &str) -> String {
    let file_json = demo_file_json(file, &fixture(name), true);
    format!(
        r#"{{"@type":"sticker","id":"{file}","set_id":"0","width":512,"height":512,"emoji":"{emoji}","format":{{"@type":"stickerFormatTgs"}},"full_type":{{"@type":"stickerFullTypeRegular","premium_animation":null}},"thumbnail":null,"sticker":{file_json}}}"#
    )
}

fn user_json(id: i64, first: &str, photo: i32, name: &str) -> String {
    let file = demo_file_json(photo, &fixture(name), true);
    format!(
        r#"{{"@type":"updateUser","user":{{"@type":"user","id":{id},"first_name":"{first}","last_name":"","phone_number":"","profile_photo":{{"@type":"profilePhoto","id":"{id}","small":{file},"big":{file},"has_animation":false,"is_personal":false}},"type":{{"@type":"userTypeRegular"}}}}}}"#
    )
}

fn reaction(kind: &str, count: i32, chosen: bool, senders: &[i64]) -> String {
    let senders: Vec<String> = senders
        .iter()
        .map(|id| format!(r#"{{"@type":"messageSenderUser","user_id":{id}}}"#))
        .collect();
    format!(
        r#"{{"@type":"messageReaction","type":{kind},"total_count":{count},"is_chosen":{chosen},"used_sender_id":null,"recent_sender_ids":[{}]}}"#,
        senders.join(",")
    )
}

fn emoji(emoji: &str) -> String {
    format!(r#"{{"@type":"reactionTypeEmoji","emoji":"{emoji}"}}"#)
}

fn message(id: i64, outgoing: bool, content: &str, reactions: &[String]) -> String {
    format!(
        r#"{{"@type":"updateNewMessage","message":{{"id":{id},"chat_id":{CHAT},"date":1760000000,"is_outgoing":{outgoing},"content":{content},"interaction_info":{{"@type":"messageInteractionInfo","view_count":0,"forward_count":0,"reactions":{{"@type":"messageReactions","reactions":[{}],"are_tags":false,"paid_reactors":[],"can_get_added_reactions":false}}}}}}}}"#,
        reactions.join(",")
    )
}

fn text(body: &str) -> String {
    format!(
        r#"{{"@type":"messageText","text":{{"@type":"formattedText","text":"{body}","entities":[]}}}}"#
    )
}

/// `QUILL_DEMO_REACTION_PHOTO=1` adds a photo without a bubble, so its
/// chips stand outside one; a wallpaper comes with `QUILL_DEMO_BACKDROP`.
fn photo_message() -> Option<String> {
    std::env::var_os("QUILL_DEMO_REACTION_PHOTO")?;
    let file = demo_file_json(FILE + 4, &fixture("demo-gif-still-wide.jpg"), true);
    let photo = format!(
        r#"{{"@type":"messagePhoto","photo":{{"@type":"photo","has_stickers":false,"sizes":[{{"@type":"photoSize","type":"x","photo":{file},"width":320,"height":180,"progressive_sizes":[]}}]}},"caption":{{"@type":"formattedText","text":"","entities":[]}},"has_spoiler":false,"is_secret":false}}"#
    );
    Some(message(
        CHIPS_MESSAGE + 4,
        false,
        &photo,
        &[
            reaction(&emoji("✍"), 2, true, &[ME, CHAT]),
            reaction(&emoji("👍"), 1, false, &[CHAT]),
        ],
    ))
}

/// Give the standard reactions their `emojiReaction` stickers, as TDLib
/// answers `getEmojiReaction`.
fn answer_emoji_reactions(session: &mut Session, apply: &impl Fn(&mut Session, String)) {
    for emoji in ["✍", "👍", "❤", "🔥", "😂", "😮", "😢", "🎉"] {
        let extra = session.request(RequestPurpose::GetEmojiReaction, None);
        session.stickers.reaction_art.asked(emoji, extra);
        let center = sticker_json(CHIPS_CENTER_FILE, "demo-reaction-center.tgs", emoji);
        let around = sticker_json(CHIPS_AROUND_FILE, "demo-star-burst.tgs", emoji);
        let appear = sticker_json(CHIPS_APPEAR_FILE, "demo-sticker.tgs", emoji);
        let select = sticker_json(CHIPS_SELECT_FILE, "demo-reaction-center.tgs", emoji);
        apply(
            session,
            format!(
                r#"{{"@type":"emojiReaction","@extra":"{}","emoji":"{emoji}","title":"","is_active":true,"appear_animation":{appear},"select_animation":{select},"center_animation":{center},"around_animation":{around}}}"#,
                extra.0
            ),
        );
    }
}

/// The effects custom emoji reactions burst with, as TDLib answers
/// `getCustomEmojiReactionAnimations`.
fn answer_generic_animations(session: &mut Session, apply: &impl Fn(&mut Session, String)) {
    let extra = session.request(RequestPurpose::GetReactionAnimations, None);
    session.stickers.reaction_art.asked_generic(extra);
    let burst = sticker_json(CHIPS_AROUND_FILE, "demo-star-burst.tgs", "⭐");
    apply(
        session,
        format!(
            r#"{{"@type":"stickers","@extra":"{}","stickers":[{burst}]}}"#,
            extra.0
        ),
    );
}

/// `QUILL_DEMO_STAR_EFFECT=<file.tgs>`: the Star bursts with that file, as
/// it is. Telegram Desktop's are in its
/// `Telegram/Resources/animations/star_reaction/` (GPL, so not shipped
/// here). `QUILL_DEMO_REACTION_ADD=star` sends Stars as the window opens.
fn answer_star_effect(session: &mut Session, apply: &impl Fn(&mut Session, String)) {
    let Some(path) = std::env::var_os("QUILL_DEMO_STAR_EFFECT") else {
        return;
    };
    // Media shows only from the app's own folders, so the demo takes a copy.
    quill::voice::with_capture_root(Vec::new());
    let copy = quill::voice::capture_root().join("quill-demo-star-effect.tgs");
    if let Err(error) = std::fs::copy(&path, &copy) {
        eprintln!("QUILL_DEMO_STAR_EFFECT: could not copy the file: {error}");
        return;
    }
    let file = demo_file_json(STAR_EFFECT_FILE, &copy.to_string_lossy(), true);
    apply(
        session,
        format!(r#"{{"@type":"updateFile","file":{file}}}"#),
    );
    session
        .stickers
        .reaction_art
        .set_star_effects(vec![StickerItem {
            custom_emoji_id: None,
            id: i64::from(STAR_EFFECT_FILE),
            set_id: 0,
            emoji: "⭐".into(),
            width: 512,
            height: 512,
            format: StickerFormat::Tgs,
            file_id: quill::ids::FileId(STAR_EFFECT_FILE),
            thumb_file_id: None,
            thumb_width: 0,
            thumb_height: 0,
            premium: None,
        }]);
}

/// `QUILL_DEMO_REACTION_ADD`'s reaction, just added.
fn demo_add(session: &mut Session, add: &str) {
    let chat = quill::ids::ChatId(CHAT);
    let counts = quill::ids::MessageId(CHIPS_MESSAGE + 2);
    let art = &mut session.stickers.reaction_art;
    match add {
        "star" => art.added_star(chat, counts),
        "custom" => art.added(
            chat,
            quill::ids::MessageId(CHIPS_MESSAGE + 1),
            quill::state::ReactionChoice::CustomEmoji(CHIPS_CUSTOM_ID),
        ),
        _ => art.added(
            chat,
            counts,
            quill::state::ReactionChoice::Emoji("👍".into()),
        ),
    }
}

/// The demo chat as Saved Messages with tags, one of them without stickers.
fn tag_the_demo_chat(app: &mut QuillApp) {
    let Some(session) = app.demo_session.as_mut() else {
        return;
    };
    let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> = app.demo_ui.sink.clone();
    let tag = |emoji: &str, label: &str| {
        format!(
            r#"{{"@type":"savedMessagesTag","tag":{{"@type":"reactionTypeEmoji","emoji":"{emoji}"}},"label":"{label}","count":2}}"#
        )
    };
    let tags = [tag("👍", "work"), tag("✍", "notes"), tag("🤔", "later")].join(",");
    for json in [
        format!(
            r#"{{"@type":"updateOption","name":"my_id","value":{{"@type":"optionValueInteger","value":"{CHAT}"}}}}"#
        ),
        format!(
            r#"{{"@type":"updateSavedMessagesTags","saved_messages_topic_id":0,"tags":{{"@type":"savedMessagesTags","tags":[{tags}]}}}}"#
        ),
    ] {
        if let Some(owned) = copy_and_parse(&json, &app.demo_ui.seq, &sink) {
            session.apply(owned);
        }
    }
}

/// See `QUILL_DEMO_REACTION_MENU` below.
fn open_demo_reactions(
    app: &mut QuillApp,
    shown: &str,
    window: &mut Window,
    cx: &mut Context<QuillApp>,
) {
    let chat = quill::ids::ChatId(CHAT);
    let message = quill::ids::MessageId(CHIPS_MESSAGE + 2);
    let position = point(px(560.), px(330.));
    match shown {
        "settings" => {
            use quill::settings_catalog::Page;
            app.open_settings_at(Page::Chats, "chats.quick_reaction", cx);
            return;
        }
        "tags" => {
            tag_the_demo_chat(app);
            cx.notify();
            return;
        }
        "panel" => {}
        _ => app.open_message_menu(
            MessageMenuState {
                chat_id: chat,
                message_id: message,
                position,
            },
            window,
            cx,
        ),
    }
    if let Some(session) = app.demo_session.as_mut() {
        super::reaction_fixtures::seed_reaction_options(session, chat, message);
        if let Some(options) = session
            .stickers
            .message_reaction_options
            .ready_mut(chat, message)
        {
            options.allow_custom_emoji = shown != "grid";
            options
                .top
                .insert(1, quill::state::ReactionChoice::Emoji("✍".into()));
        }
    }
    match shown {
        "panel" => app.open_reaction_selector(chat, message, position, window, cx),
        "grid" => app
            .message_ui
            .menu
            .expand_reactions_animated(false, cx.background_executor().now()),
        _ => {}
    }
    cx.notify();
}

impl QuillApp {
    /// `QUILL_DEMO_LAYOUT=floating`, `QUILL_DEMO_GLASS=on`,
    /// `QUILL_DEMO_DENSITY=compact`.
    fn reaction_chips_appearance(&mut self, cx: &mut Context<Self>) {
        let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
        let floating = is("QUILL_DEMO_LAYOUT", "floating");
        let glass = is("QUILL_DEMO_GLASS", "on");
        let compact = is("QUILL_DEMO_DENSITY", "compact");
        if floating {
            self.set_floating_layout(true, cx);
        }
        if glass || compact {
            self.set_appearance(cx, |a| {
                if glass {
                    a.material = quill::glass::Material::Glass;
                    a.glassiness =
                        quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
                }
                if compact {
                    a.density = quill::density::Density::Compact;
                }
            });
        }
    }

    fn demo_reaction_chips(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reaction_chips_appearance(cx);
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        self.demo_ui.seq.store(session.last_seq, Ordering::SeqCst);
        let sink: std::sync::Arc<dyn quill::diagnostics::DiagnosticSink> =
            self.demo_ui.sink.clone();
        let seq = &self.demo_ui.seq;
        let apply = |session: &mut Session, json: String| {
            if let Some(owned) = copy_and_parse(&json, seq, &sink) {
                session.apply(owned);
            }
        };
        session.my_user_id = Some(ME);
        apply(
            session,
            user_json(ME, "Me", FILE + 10, "demo-video-avatar-still.jpg"),
        );
        apply(session, user_json(CHAT, "Ada", FILE + 11, "demo-gif-2.png"));
        // A group, where chips show counts; a private chat shows photos.
        apply(
            session,
            format!(
                r#"{{"@type":"updateNewChat","chat":{{"id":{CHAT},"title":"Demo chat A","type":{{"@type":"chatTypeBasicGroup","basic_group_id":{CHAT}}},"unread_count":0}}}}"#
            ),
        );
        let custom = format!(
            r#"{{"@type":"reactionTypeCustomEmoji","custom_emoji_id":"{CHIPS_CUSTOM_ID}"}}"#
        );
        apply(
            session,
            format!(
                r#"{{"@type":"updateFile","file":{}}}"#,
                demo_file_json(CHIPS_CUSTOM_FILE, &fixture("demo-sticker.tgs"), true)
            ),
        );
        session.stickers.emoji.custom_emoji_stickers.update(|list| {
            list.push(StickerItem {
                custom_emoji_id: Some(CHIPS_CUSTOM_ID),
                id: CHIPS_CUSTOM_ID,
                set_id: 0,
                emoji: "✍".into(),
                width: 512,
                height: 512,
                format: StickerFormat::Tgs,
                file_id: quill::ids::FileId(CHIPS_CUSTOM_FILE),
                thumb_file_id: None,
                thumb_width: 0,
                thumb_height: 0,
                premium: None,
            });
        });
        let sticker = sticker_json(FILE + 3, "demo-sticker.tgs", "👋");
        let messages = [
            message(
                CHIPS_MESSAGE,
                false,
                &text("One reaction, mine, with my photo"),
                &[reaction(&emoji("✍"), 1, true, &[ME])],
            ),
            message(
                CHIPS_MESSAGE + 1,
                true,
                &text("A custom emoji and two photos"),
                &[reaction(&custom, 2, true, &[ME, CHAT])],
            ),
            message(
                CHIPS_MESSAGE + 2,
                false,
                &text("Counts, chosen and not, and Stars"),
                &[
                    reaction(r#"{"@type":"reactionTypePaid"}"#, 25, false, &[]),
                    reaction(&emoji("👍"), 12, false, &[]),
                    reaction(&emoji("❤"), 7, true, &[]),
                    reaction(&emoji("🔥"), 1, false, &[CHAT]),
                ],
            ),
            message(
                CHIPS_MESSAGE + 3,
                false,
                &format!(r#"{{"@type":"messageSticker","sticker":{sticker},"is_premium":false}}"#),
                &[reaction(&emoji("👍"), 2, false, &[ME, CHAT])],
            ),
        ];
        for json in messages.into_iter().chain(photo_message()) {
            apply(session, json);
        }
        answer_emoji_reactions(session, &apply);
        answer_generic_animations(session, &apply);
        answer_star_effect(session, &apply);
        // `QUILL_DEMO_REACTION_MENU=strip|panel|grid|settings|tags`: the
        // message menu with its strip, the selector behind the strip's arrow,
        // the grid of a chat that allows only some reactions, the quick
        // reaction picker in Settings, or Saved Messages' tag bar.
        if let Ok(shown) = std::env::var("QUILL_DEMO_REACTION_MENU") {
            open_demo_reactions(self, &shown, window, cx);
            return;
        }
        // `QUILL_DEMO_REACTION_BUTTON=1`: the messages' reactions are known,
        // so the button shows under the pointer. `=closed` and `=open` show
        // it on the counts with no pointer at hand.
        if std::env::var_os("QUILL_DEMO_REACTION_BUTTON").is_some() {
            session.stickers.default_reaction =
                Some(quill::state::ReactionChoice::Emoji("👍".into()));
            for id in CHIPS_MESSAGE..CHIPS_MESSAGE + 5 {
                super::reaction_fixtures::seed_reaction_options(
                    session,
                    quill::ids::ChatId(CHAT),
                    quill::ids::MessageId(id),
                );
            }
        }
        // `QUILL_DEMO_REACTION_ADD=1`: the 👍 under the counts was just
        // added, so it plays as the window opens; `=custom`, the custom
        // emoji; `=star`, Stars were just sent. `..._ADD_AFTER=<ms>` waits
        // first, so a capture finds the burst in the air.
        let add = std::env::var("QUILL_DEMO_REACTION_ADD").ok();
        let after = std::env::var("QUILL_DEMO_REACTION_ADD_AFTER")
            .ok()
            .and_then(|ms| ms.parse().ok());
        if after.is_none()
            && let Some(add) = &add
        {
            demo_add(session, add);
        }
        if let Some(history) = session.histories.get_mut(&CHAT) {
            history
                .messages
                .retain(|id, _| (CHIPS_MESSAGE..CHIPS_MESSAGE + 5).contains(id));
        }
        // `QUILL_DEMO_REACTION_FLY=1`: 👍 is picked once the window is up,
        // and flies to its chip.
        if std::env::var_os("QUILL_DEMO_REACTION_FLY").is_some() {
            self.spawn_screen_in(window, cx, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(700))
                    .await;
                let _ = this.update_in(cx, |this, _, cx| {
                    this.in_window_scope(None, cx, |this, cx| {
                        this.as_asked_by(None, |this| {
                            this.pick_reaction(
                                quill::ids::ChatId(CHAT),
                                quill::ids::MessageId(CHIPS_MESSAGE + 2),
                                quill::state::ReactionChoice::Emoji("👍".into()),
                                point(px(900.), px(260.)),
                                cx,
                            );
                        });
                    });
                });
            })
            .detach();
        }
        // `QUILL_DEMO_REACTION_MENU=1`: the message menu is open on the
        // counts, its strip leading it.
        if std::env::var_os("QUILL_DEMO_REACTION_MENU").is_some() {
            let chat_id = quill::ids::ChatId(CHAT);
            let message_id = quill::ids::MessageId(CHIPS_MESSAGE + 2);
            if let Some(session) = self.demo_session.as_mut() {
                super::reaction_fixtures::seed_reaction_options(session, chat_id, message_id);
            }
            self.message_ui
                .menu
                .open_at(crate::ui::menu_states::MessageMenuState {
                    chat_id,
                    message_id,
                    position: point(px(520.), px(250.)),
                });
        }
        match std::env::var("QUILL_DEMO_REACTION_BUTTON").as_deref() {
            Ok("closed") => self.demo_point_at_counts(false, window, cx),
            Ok("open") => self.demo_point_at_counts(true, window, cx),
            _ => {}
        }
        if let (Some(add), Some(after)) = (add, after) {
            self.demo_add_later(add, after, window, cx);
        }
        cx.notify();
    }

    fn demo_add_later(
        &mut self,
        add: String,
        after_ms: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_screen_in(window, cx, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(after_ms))
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                if let Some(session) = this.demo_session.as_mut() {
                    demo_add(session, &add);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Move a scripted pointer onto the counts, so the reaction button
    /// shows; with `open`, onto the button too, so its column does.
    fn demo_point_at_counts(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.spawn_screen_in(window, cx, async move |_, cx| {
            let clock = cx.background_executor().clone();
            let wait = |ms| clock.timer(std::time::Duration::from_millis(ms));
            let counts = quill::ids::ChatMessage::new(
                quill::ids::ChatId(CHAT),
                quill::ids::MessageId(CHIPS_MESSAGE + 2),
            );
            wait(300).await;
            let Some((_, Some(bubble))) = crate::ui::vanish::painted_now(counts) else {
                return;
            };
            // Over the text: a chip would show its names.
            demo_move(cx, point(bubble.center().x, bubble.top() + px(12.)));
            if open {
                wait(600).await;
                // The button, on the lower corner of an incoming bubble.
                demo_move(cx, point(bubble.right() + px(7.), bubble.bottom() - px(9.)));
            }
        })
        .detach();
    }
}

fn demo_move(cx: &mut AsyncWindowContext, position: Point<Pixels>) {
    let event = gpui_kit::gpui::PlatformInput::MouseMove(gpui_kit::gpui::MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers: gpui_kit::gpui::Modifiers::default(),
    });
    let _ = cx.update(|window, cx| window.dispatch_event(event, cx));
}
