use super::SatI32;
use super::chat_members::{ChatAdminRights, parse_chat_admin_rights};
use serde_json::Value;

/// `botCommand` (TDLib 1.8.67, `schema/td_api.tl:826`):
/// `botCommand command:string description:string is_ephemeral:Bool =
/// BotCommand`. `is_ephemeral` (schema: "True, if the command must send an
/// ephemeral message instead of a regular one") is kept so the command
/// list can mark ephemeral commands; tapping one still inserts the plain
/// `/command` text into the composer (Phase 3.3 owns the command menu).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotCommand {
    pub command: String,
    pub description: String,
    /// Slice: ephemeral-command icon — true when the command's result is
    /// shown only to the sender (Telegram blog "Ephemeral Bot Messages").
    pub is_ephemeral: bool,
}

/// `botProfileWidget` (TDLib 1.8.72, `schema/td_api.tl:3222`):
/// `botProfileWidget html:string public_data:string chat_data:string
/// is_bot_started:Bool can_send_queries:Bool can_send_background_queries:Bool
/// = BotProfileWidget`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BotProfileWidget {
    pub html: String,
    pub public_data: String,
    pub chat_data: String,
    pub is_bot_started: bool,
    pub can_send_queries: bool,
    pub can_send_background_queries: bool,
}

/// `botInfo` subset (TDLib 1.8.67, `schema/td_api.tl:2430`): only what the
/// bot panel renders — `short_description`, `description`,
/// `commands:vector<botCommand>` (a bare vector of `botCommand`, not the
/// `botCommands` wrapper), plus the B2 additions `menu_button`
/// (`botMenuButton`, line 834) and `privacy_policy_url` (line 2414).
/// Photo, rights, and the edit links are intentionally not kept.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BotInfo {
    pub short_description: String,
    pub description: String,
    /// The links, mentions, hashtags and commands in the trimmed
    /// `description`, found by TDLib when the full info arrives
    /// (`crate::text::about`).
    pub description_entities: Vec<crate::text::TextEntity>,
    /// `botInfo.photo`: the picture shown above the description in an
    /// empty bot chat (tdesktop `BotInfo::photo`), smallest size first.
    pub description_photo: Vec<super::PhotoSizeView>,
    /// The files of `description_photo`, for the session's file map; the
    /// session takes them when the full info arrives.
    pub description_photo_files: Vec<super::ParsedFile>,
    /// `botInfo.animation`: the clip shown above the description instead
    /// of the photo (tdesktop `BotInfo::document`).
    pub description_animation: Option<Box<super::AnimationContent>>,
    /// The files of `description_animation`, taken like the photo's.
    pub description_animation_files: Vec<super::ParsedFile>,
    pub commands: Vec<BotCommand>,
    /// Slice B2: `botInfo.menu_button` — `(text, url)`. Absent/null in the
    /// payload → `None` (bots without a menu button, or older payloads).
    pub menu_button: Option<BotMenuButton>,
    /// Slice B2: `botInfo.privacy_policy_url` — the HTTP link to the bot's
    /// privacy policy (schema line 2414); empty when the bot published none.
    pub privacy_policy_url: String,
    /// `botInfo.default_group_administrator_rights` (schema 1.8.67, line
    /// 2739): the rights the bot asks for when added to a group as an
    /// administrator. `None` when the bot has no such request.
    pub group_admin_rights: Option<ChatAdminRights>,
    /// `botInfo.default_channel_administrator_rights`, same for channels.
    pub channel_admin_rights: Option<ChatAdminRights>,
    /// `botInfo.verification_parameters`: set only for the bot's owner, who
    /// may then verify accounts with this bot.
    pub verification_parameters: Option<crate::bot_verification::BotVerificationParameters>,
    /// `botInfo.can_manage_emoji_status`: the person let this bot set their
    /// emoji status (tdesktop `canManageEmojiStatus`).
    pub can_manage_emoji_status: bool,
    /// `botInfo.can_get_revenue_statistics`: the owner may open the bot's
    /// revenue pages (tdesktop `canViewRevenue`).
    pub can_get_revenue_statistics: bool,
    /// `botInfo.affiliate_program`: the bot's running or ending affiliate
    /// program, if it has one.
    pub affiliate_program: Option<crate::earn::ProgramInfo>,
    /// `botInfo.profile_widget` (TDLib 1.8.72): interactive profile widget
    /// shown instead of the bot's standard info page when widgets are allowed.
    pub profile_widget: Option<BotProfileWidget>,
}

/// `botCommands bot_user_id:int53 commands:vector<botCommand>` (schema line
/// 830): one bot's commands inside a group's full info
/// (`basicGroupFullInfo.bot_commands`, `supergroupFullInfo.bot_commands`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupBotCommands {
    pub bot_user_id: i64,
    pub commands: Vec<BotCommand>,
}

/// The `bot_commands` list of a group's full info. Entries without a bot id
/// are dropped, and so are bots with no commands.
pub(crate) fn parse_group_bot_commands(value: Option<&Value>) -> Vec<GroupBotCommands> {
    value
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let bot_user_id = super::json_helpers::int53(entry.get("bot_user_id")).ok()?;
                    let commands: Vec<BotCommand> = entry
                        .get("commands")
                        .and_then(Value::as_array)
                        .map(|list| {
                            list.iter()
                                .filter_map(|c| parse_bot_command(Some(c)))
                                .collect()
                        })
                        .unwrap_or_default();
                    (!commands.is_empty()).then_some(GroupBotCommands {
                        bot_user_id,
                        commands,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Slice B2: `botMenuButton text:string url:string = BotMenuButton;`
/// (schema 1.8.67 line 834).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BotMenuButton {
    pub text: String,
    pub url: String,
}

/// `botCommand` (schema 1.8.67 line 826). A command without `command` text
/// is dropped; the description may be empty.
pub(crate) fn parse_bot_command(value: Option<&Value>) -> Option<BotCommand> {
    let value = value.filter(|v| !v.is_null())?;
    Some(BotCommand {
        command: value.get("command")?.as_str()?.to_string(),
        description: value
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        // Absent in older payloads → not ephemeral.
        is_ephemeral: value
            .get("is_ephemeral")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// `botInfo` subset (schema 1.8.67 line 2430). `bot_info` arrives as null
/// for non-bots (the schema comment says "may be null if the user isn't a
/// bot"), so null → `None` rather than an empty struct.
pub(crate) fn parse_bot_info(value: Option<&Value>) -> Option<BotInfo> {
    let value = value.filter(|v| !v.is_null())?;
    let (description_photo, description_photo_files) = value
        .get("photo")
        .filter(|photo| !photo.is_null())
        .map(super::message_media::parse_photo_sizes)
        .unwrap_or_default();
    let (description_animation, description_animation_files) =
        match super::message_audio_video::parse_message_animation(value) {
            (super::MessageContent::Animation(animation), files) => {
                (Some(Box::new(animation)), files)
            }
            _ => (None, Vec::new()),
        };
    Some(BotInfo {
        short_description: value
            .get("short_description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        description: value
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        description_entities: Vec::new(),
        description_photo,
        description_photo_files,
        description_animation,
        description_animation_files,
        commands: value
            .get("commands")
            .and_then(Value::as_array)
            .map(|commands| {
                commands
                    .iter()
                    .filter_map(|v| parse_bot_command(Some(v)))
                    .collect()
            })
            .unwrap_or_default(),
        menu_button: value
            .get("menu_button")
            .filter(|v| !v.is_null())
            .map(|v| BotMenuButton {
                text: v
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                url: v
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            }),
        privacy_policy_url: value
            .get("privacy_policy_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        group_admin_rights: parse_requested_rights(value.get("default_group_administrator_rights")),
        channel_admin_rights: parse_requested_rights(
            value.get("default_channel_administrator_rights"),
        ),
        verification_parameters: crate::bot_verification::parse_bot_verification_parameters(
            value.get("verification_parameters"),
        ),
        can_manage_emoji_status: value
            .get("can_manage_emoji_status")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        can_get_revenue_statistics: value
            .get("can_get_revenue_statistics")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        affiliate_program: crate::earn::ProgramInfo::parse(value.get("affiliate_program")),
        profile_widget: parse_bot_profile_widget(value.get("profile_widget")),
    })
}

/// `botProfileWidget` (TDLib 1.8.72, `schema/td_api.tl:3222`). Null/absent → `None`.
pub(crate) fn parse_bot_profile_widget(value: Option<&Value>) -> Option<BotProfileWidget> {
    let value = value.filter(|v| v.is_object())?;
    Some(BotProfileWidget {
        html: value
            .get("html")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        public_data: value
            .get("public_data")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        chat_data: value
            .get("chat_data")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        is_bot_started: value
            .get("is_bot_started")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        can_send_queries: value
            .get("can_send_queries")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        can_send_background_queries: value
            .get("can_send_background_queries")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// A requested-rights block counts only when it asks for something, like
/// tdesktop treating an all-zero mask as "no admin request".
fn parse_requested_rights(value: Option<&Value>) -> Option<ChatAdminRights> {
    parse_chat_admin_rights(value).filter(|rights| *rights != ChatAdminRights::default())
}

/// Slice bots-games: `gameHighScore` (TDLib 1.8.67, `schema/td_api.tl:7755`)
/// — one row of the `gameHighScores` answer (`getGameHighScores`, line
/// 13174).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameHighScore {
    pub position: i32,
    pub user_id: i64,
    pub score: i32,
}

/// Slice bots-games: parse a `gameHighScores` payload into rows.
pub(crate) fn parse_game_high_scores(value: &Value) -> Vec<GameHighScore> {
    value
        .get("scores")
        .and_then(Value::as_array)
        .map(|scores| {
            scores
                .iter()
                .map(|score| GameHighScore {
                    position: score
                        .get("position")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .sat_i32(),
                    user_id: score.get("user_id").and_then(Value::as_i64).unwrap_or(0),
                    score: score
                        .get("score")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .sat_i32(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Slice bots-games: a game seen via `messageGame` in a bot's chat —
/// what the bot info panel offers to send. Only short names TDLib
/// actually delivered are ever offered: `inputMessageGame` needs a
/// short name the bot owns, and invented ones are never offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameInfo {
    pub short_name: String,
    pub title: String,
}

#[cfg(test)]
mod tests {
    use super::parse_bot_info;
    use crate::telegram::envelope::users::parse_user;
    use serde_json::json;

    #[test]
    fn requested_admin_rights_are_kept_only_when_they_ask_for_something() {
        let info = parse_bot_info(Some(&json!({
            "@type": "botInfo",
            "default_group_administrator_rights": {
                "@type": "chatAdministratorRights",
                "can_manage_chat": true,
                "can_delete_messages": true,
            },
            "default_channel_administrator_rights": {
                "@type": "chatAdministratorRights",
            },
        })))
        .expect("bot info");
        let group = info.group_admin_rights.expect("group rights");
        assert!(group.can_manage_chat && group.can_delete_messages && !group.can_post_messages);
        assert_eq!(info.channel_admin_rights, None);
    }

    #[test]
    fn emoji_status_access_is_read_and_defaults_to_off() {
        let on = parse_bot_info(Some(&json!({
            "@type": "botInfo",
            "can_manage_emoji_status": true,
        })))
        .expect("bot info");
        assert!(on.can_manage_emoji_status);
        let off = parse_bot_info(Some(&json!({"@type": "botInfo"}))).expect("bot info");
        assert!(!off.can_manage_emoji_status);
    }

    #[test]
    fn missing_rights_blocks_parse_as_none() {
        let info = parse_bot_info(Some(&json!({"@type": "botInfo"}))).expect("bot info");
        assert_eq!(info.group_admin_rights, None);
        assert_eq!(info.channel_admin_rights, None);
    }

    #[test]
    fn a_bot_user_reports_whether_it_can_join_groups() {
        let user = |can_join: bool| {
            parse_user(&json!({
                "id": 5,
                "first_name": "Helper",
                "type": {"@type": "userTypeBot", "can_join_groups": can_join},
            }))
            .expect("user")
        };
        assert!(user(true).can_join_groups);
        assert!(!user(false).can_join_groups);
        let person = parse_user(&json!({
            "id": 6,
            "first_name": "Ada",
            "type": {"@type": "userTypeRegular"},
        }))
        .expect("user");
        assert!(!person.can_join_groups);
    }

    #[test]
    fn bot_profile_widget_parses_all_fields_and_defaults_to_none() {
        let info = parse_bot_info(Some(&json!({
            "@type": "botInfo",
            "profile_widget": {
                "@type": "botProfileWidget",
                "html": "<p>Hello</p>",
                "public_data": "{\"v\":1}",
                "chat_data": "{\"c\":2}",
                "is_bot_started": true,
                "can_send_queries": true,
                "can_send_background_queries": false,
            }
        })))
        .expect("bot info");
        let pw = info.profile_widget.expect("profile_widget");
        assert_eq!(pw.html, "<p>Hello</p>");
        assert_eq!(pw.public_data, "{\"v\":1}");
        assert_eq!(pw.chat_data, "{\"c\":2}");
        assert!(pw.is_bot_started);
        assert!(pw.can_send_queries);
        assert!(!pw.can_send_background_queries);

        let absent = parse_bot_info(Some(&json!({"@type": "botInfo"}))).expect("bot info");
        assert_eq!(absent.profile_widget, None);

        let null_pw = parse_bot_info(Some(&json!({"@type": "botInfo", "profile_widget": null})))
            .expect("bot info");
        assert_eq!(null_pw.profile_widget, None);
    }

    #[test]
    fn user_restriction_reason_is_parsed_from_restriction_info() {
        let restricted = parse_user(&json!({
            "id": 7,
            "first_name": "Bot",
            "type": {"@type": "userTypeBot"},
            "restriction_info": {
                "@type": "restrictionInfo",
                "restriction_reason": "Not available in your region",
                "has_sensitive_content": false,
            }
        }))
        .expect("user");
        assert_eq!(
            restricted.restriction_reason,
            "Not available in your region"
        );

        let unrestricted = parse_user(&json!({
            "id": 8,
            "first_name": "Bot",
            "type": {"@type": "userTypeBot"},
            "restriction_info": null,
        }))
        .expect("user");
        assert!(unrestricted.restriction_reason.is_empty());
    }
}
