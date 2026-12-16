//! `getInternalLinkType` answers and where each kind of link goes
//! (`parity:deeplink-internal-link-type`).
//!
//! Telegram Desktop matches the link text against a list of regexes in
//! `core/local_url_handlers.cpp` and hands anything it does not know to
//! `getDeepLinkInfo` (`HandleUnknown`). Quill asks TDLib instead: the answer
//! is one `internalLinkType*` object, parsed here into [`InternalLink`], and
//! [`route`] decides what the app does with it. Everything in this module is
//! pure so every platform tests it without a network.
#![deny(clippy::indexing_slicing)]

use crate::bot_invite::{Invite, Scope};
use crate::lang::{keys, tr};
use crate::state::DeepLinkAction;
use crate::telegram::envelope::ChatAdminRights;
use crate::telegram::parse_chat_admin_rights;
use serde_json::Value;

mod link_info_text;
pub use link_info_text::{gift_duration, gift_reason, language_progress};

/// One `InternalLinkType` answer, reduced to the fields Quill acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InternalLink {
    PublicChat {
        username: String,
        draft_text: String,
        open_profile: bool,
    },
    BotStart {
        username: String,
        start_parameter: String,
    },
    BotStartInGroup {
        username: String,
        start_parameter: String,
        administrator_rights: Option<ChatAdminRights>,
    },
    BotAddToChannel {
        username: String,
        administrator_rights: Option<ChatAdminRights>,
    },
    /// `internalLinkTypeWebApp`: `t.me/<bot>/<app>?startapp=`.
    WebApp {
        username: String,
        short_name: String,
        start_parameter: String,
    },
    /// `internalLinkTypeMainWebApp`: `t.me/<bot>?startapp=`.
    MainWebApp {
        username: String,
        start_parameter: String,
    },
    /// `internalLinkTypeAttachmentMenuBot`: `t.me/<bot>?startattach=`.
    AttachmentMenuBot {
        username: String,
        url: String,
    },
    Game {
        username: String,
        game_short_name: String,
    },
    /// `internalLinkTypeBotInvite` (TDLib 1.8.71): `t.me/botinvite/<bot>`.
    BotInvite {
        username: String,
    },
    /// `internalLinkTypeRequestManagedBot`: `tg://newbot?manager=&username=&name=`.
    RequestManagedBot {
        manager_username: String,
        suggested_username: String,
        suggested_name: String,
    },
    ChatInvite {
        invite_link: String,
    },
    Message {
        url: String,
    },
    Story {
        username: String,
        story_id: i32,
    },
    StickerSet {
        name: String,
        custom_emoji: bool,
    },
    Proxy,
    MessageDraft {
        text: String,
    },
    Settings(SettingsTarget),
    AuthenticationCode {
        code: String,
    },
    Invoice {
        name: String,
    },
    ChatBoost {
        url: String,
    },
    PremiumGiftCode {
        code: String,
    },
    /// `internalLinkTypeGiftAuction`: `t.me/auction/<id>`.
    GiftAuction {
        auction_id: String,
    },
    /// `internalLinkTypeLanguagePack`: `t.me/setlanguage/<id>`.
    LanguagePack {
        id: String,
    },
    /// `internalLinkTypeVideoChat`: `?voicechat=`, `?videochat=` and
    /// `?livestream=` on a public group or channel link.
    VideoChat {
        username: String,
        invite_hash: String,
        live_stream: bool,
    },
    /// `internalLinkTypeGroupCall`: a conference call's link
    /// (`t.me/call/<slug>`).
    GroupCall {
        invite_link: String,
    },
    ChatFolderInvite {
        invite_link: String,
    },
    Background {
        name: String,
    },
    /// `internalLinkTypeTextCompositionStyle` (TDLib 1.8.69,
    /// `schema/td_api.tl:10335`): `t.me/addstyle/<name>`,
    /// `tg://addstyle?slug=<name>`.
    TextCompositionStyle {
        name: String,
    },
    Theme,
    UserPhoneNumber {
        phone: String,
        draft_text: String,
    },
    SavedMessages,
    /// `t.me/iv?url=...`: the page in the Instant View reader, or
    /// `fallback_url` in the browser when it has none.
    InstantView {
        url: String,
        fallback_url: String,
    },
    /// `internalLinkTypeOauth`: `t.me/oauth?...` opened from outside the app.
    Oauth {
        url: String,
    },
    UnknownDeepLink {
        link: String,
    },
    /// Any other `internalLinkType*` (kept by name for the message).
    Other(String),
}

/// Where a `settings` link lands. Mirrors tdesktop's settings router
/// (`core/deep_links/deep_links_settings.cpp`): each section opens its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTarget {
    Root,
    Appearance,
    ChatFolders,
    DataAndStorage,
    Devices,
    EditProfile,
    /// `edit/change-number` (and `change_number`): the note that the number
    /// is changed in the phone apps.
    ChangePhone,
    Notifications,
    PrivacyAndSecurity,
    /// `privacy/passkey` & `privacy/passkey/create`: the Passkeys management sheet.
    Passkeys,
    /// `privacy/2sv*`: the Two-Step Verification box.
    TwoStepVerification,
    /// `privacy/login-email`: the Login Email editor inside 2FA settings.
    LoginEmail,
    Contacts,
    Calls,
    NewGroup,
    NewChannel,
    SavedMessages,
    /// The "Your color" box (`profile-color` and `your-color` subsections
    /// of the appearance and edit-profile sections) on a tab.
    PeerColor(crate::peer_color::PeerColorTab),
    /// The Telegram Premium page (`internalLinkTypePremiumFeaturesPage`).
    Premium,
    /// Your own QR code box (`settingsSectionQrCode`, any subsection).
    QrCode,
    /// "Privacy Policy": a web page, so Quill says where it is.
    PrivacyPolicy,
    /// The language page: Quill ships English only.
    Language,
    /// A page Quill has no screen for; the settings list opens instead.
    Unsupported,
}

/// What the UI does once the link is understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLinkUi {
    /// `addstickers` / `addemoji`: the set preview with Add (set id).
    StickerSet {
        set_id: i64,
    },
    /// `msg` / `msg_url` / message draft: pick a chat, prefill the composer.
    Share {
        text: String,
    },
    /// `proxy` / `socks`: the existing proxy confirmation (original link).
    Proxy {
        link: String,
    },
    Settings(SettingsTarget),
    /// `addlist`: the "Add folder" box for a shared folder (invite link).
    FolderInvite {
        link: String,
    },
    /// `call`: "join this group call?" for a conference call's link.
    ConferenceCall {
        link: String,
    },
    /// `bg`: the wallpaper preview for a background name (`searchBackground`).
    Background {
        name: String,
    },
    /// `addstyle`: the AI compose style preview (`searchTextCompositionStyle`
    /// first, tdesktop `ShowAiStyle`).
    TextCompositionStyle {
        name: String,
    },
    /// `giftcode`: the box with the code's details and an Apply button.
    GiftCode {
        code: String,
    },
    /// `auction`: the gift auction's box (`getGiftAuctionState` first).
    GiftAuction {
        auction_id: String,
    },
    /// `setlanguage`: the language pack's details; nothing is switched.
    LanguagePack {
        id: String,
    },
    /// `invoice` (`t.me/$slug`, `t.me/invoice/slug`): the payment checkout.
    /// Nothing is paid until the user confirms in it.
    Invoice {
        name: String,
    },
    /// `iv`: the Instant View reader, `fallback` in the browser without one.
    InstantView {
        url: String,
        fallback: String,
    },
    /// `oauth`: Telegram Login OAuth prompt (external links only).
    Oauth {
        url: String,
    },
    /// A web link Quill has no screen for: its page in the browser, as
    /// Telegram Desktop leaves a `t.me` link it cannot convert.
    Browser {
        url: String,
    },
}

/// The decision for one resolved link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkRoute {
    /// Needs a follow-up request that ends in a chat.
    Resolve(DeepLinkAction),
    /// Needs no request; the UI acts on it.
    Ui(DeepLinkUi),
    /// TDLib calls it unknown: ask `getDeepLinkInfo`, as tdesktop does.
    Unknown(String),
    /// Quill has no screen yet: this text goes in a dialog.
    Message(String),
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// tdesktop's `profile-color[/profile|/name[/...]]`, `your-color[/...]`
/// subsections open the color box; `name` picks its tab.
fn peer_color_target(section: &str, subsection: &str) -> Option<SettingsTarget> {
    let in_section = matches!(
        section,
        "settingsSectionAppearance" | "settingsSectionEditProfile"
    );
    let color = subsection.starts_with("profile-color") || subsection.starts_with("your-color");
    if !in_section || !color {
        return None;
    }
    let tab = if subsection.split('/').nth(1) == Some("name") {
        crate::peer_color::PeerColorTab::Name
    } else {
        crate::peer_color::PeerColorTab::Profile
    };
    Some(SettingsTarget::PeerColor(tab))
}

fn settings_target(section: Option<&str>, subsection: &str) -> SettingsTarget {
    if let Some(target) = section.and_then(|section| peer_color_target(section, subsection)) {
        return target;
    }
    if section == Some("settingsSectionEditProfile")
        && matches!(subsection, "change-number" | "change_number")
    {
        return SettingsTarget::ChangePhone;
    }
    if section == Some("settingsSectionPrivacyAndSecurity") {
        return match subsection {
            "passkey" | "passkey/create" => SettingsTarget::Passkeys,
            "2sv" | "2sv/change" | "2sv/disable" | "2sv/change-email" => {
                SettingsTarget::TwoStepVerification
            }
            "login-email" => SettingsTarget::LoginEmail,
            _ => SettingsTarget::PrivacyAndSecurity,
        };
    }
    match section.unwrap_or("settingsSectionFeatures") {
        "settingsSectionAppearance" => SettingsTarget::Appearance,
        "settingsSectionChatFolders" => SettingsTarget::ChatFolders,
        "settingsSectionDataAndStorage" => SettingsTarget::DataAndStorage,
        "settingsSectionDevices" => SettingsTarget::Devices,
        "settingsSectionEditProfile" => SettingsTarget::EditProfile,
        "settingsSectionNotifications" => SettingsTarget::Notifications,
        "settingsSectionPrivacyAndSecurity" => SettingsTarget::PrivacyAndSecurity,
        "settingsSectionPremium" => SettingsTarget::Premium,
        "settingsSectionQrCode" => SettingsTarget::QrCode,
        "settingsSectionPrivacyPolicy" => SettingsTarget::PrivacyPolicy,
        "settingsSectionLanguage" => SettingsTarget::Language,
        _ => SettingsTarget::Unsupported,
    }
}

/// An `internalLinkType*` object → [`InternalLink`]. `None` when the value
/// is not an internal link type at all.
pub fn parse_internal_link(value: &Value) -> Option<InternalLink> {
    let kind = value
        .get("@type")?
        .as_str()?
        .strip_prefix("internalLinkType")?;
    Some(match kind {
        "PublicChat" => InternalLink::PublicChat {
            username: text(value, "chat_username"),
            draft_text: text(value, "draft_text"),
            open_profile: flag(value, "open_profile"),
        },
        "BotInvite" => InternalLink::BotInvite {
            username: text(value, "bot_username"),
        },
        "BotStart" => InternalLink::BotStart {
            username: text(value, "bot_username"),
            start_parameter: text(value, "start_parameter"),
        },
        "BotStartInGroup" => InternalLink::BotStartInGroup {
            username: text(value, "bot_username"),
            start_parameter: text(value, "start_parameter"),
            administrator_rights: parse_chat_admin_rights(value.get("administrator_rights"))
                .filter(|rights| *rights != ChatAdminRights::default()),
        },
        "BotAddToChannel" => InternalLink::BotAddToChannel {
            username: text(value, "bot_username"),
            administrator_rights: parse_chat_admin_rights(value.get("administrator_rights"))
                .filter(|rights| *rights != ChatAdminRights::default()),
        },
        "WebApp" => InternalLink::WebApp {
            username: text(value, "bot_username"),
            short_name: text(value, "web_app_short_name"),
            start_parameter: text(value, "start_parameter"),
        },
        "MainWebApp" => InternalLink::MainWebApp {
            username: text(value, "bot_username"),
            start_parameter: text(value, "start_parameter"),
        },
        "AttachmentMenuBot" => InternalLink::AttachmentMenuBot {
            username: text(value, "bot_username"),
            url: text(value, "url"),
        },
        "RequestManagedBot" => InternalLink::RequestManagedBot {
            manager_username: text(value, "manager_bot_username"),
            suggested_username: text(value, "suggested_bot_username"),
            suggested_name: text(value, "suggested_bot_name"),
        },
        "Game" => InternalLink::Game {
            username: text(value, "bot_username"),
            game_short_name: text(value, "game_short_name"),
        },
        "ChatInvite" => InternalLink::ChatInvite {
            invite_link: text(value, "invite_link"),
        },
        "Message" => InternalLink::Message {
            url: text(value, "url"),
        },
        "Story" => InternalLink::Story {
            username: text(value, "story_poster_username"),
            story_id: value
                .get("story_id")
                .and_then(Value::as_i64)
                .and_then(|id| i32::try_from(id).ok())
                .unwrap_or(0),
        },
        "StickerSet" => InternalLink::StickerSet {
            name: text(value, "sticker_set_name"),
            custom_emoji: flag(value, "expect_custom_emoji"),
        },
        "Proxy" => InternalLink::Proxy,
        "MessageDraft" => InternalLink::MessageDraft {
            text: value
                .get("text")
                .and_then(|t| t.get("text"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        },
        "Settings" => InternalLink::Settings(settings_target(
            value
                .get("section")
                .and_then(|s| s.get("@type"))
                .and_then(Value::as_str),
            value
                .get("section")
                .and_then(|s| s.get("subsection"))
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )),
        "ContactsPage" => InternalLink::Settings(SettingsTarget::Contacts),
        "CallsPage" => InternalLink::Settings(SettingsTarget::Calls),
        "MyProfilePage" => InternalLink::Settings(SettingsTarget::EditProfile),
        "NewGroupChat" => InternalLink::Settings(SettingsTarget::NewGroup),
        "NewChannelChat" => InternalLink::Settings(SettingsTarget::NewChannel),
        "AuthenticationCode" => InternalLink::AuthenticationCode {
            code: text(value, "code"),
        },
        "Invoice" => InternalLink::Invoice {
            name: text(value, "invoice_name"),
        },
        "ChatBoost" => InternalLink::ChatBoost {
            url: text(value, "url"),
        },
        "PremiumFeaturesPage" => InternalLink::Settings(SettingsTarget::Premium),
        "PremiumGiftCode" => InternalLink::PremiumGiftCode {
            code: text(value, "code"),
        },
        "GiftAuction" => InternalLink::GiftAuction {
            auction_id: text(value, "auction_id"),
        },
        "LanguagePack" => InternalLink::LanguagePack {
            id: text(value, "language_pack_id"),
        },
        "VideoChat" => InternalLink::VideoChat {
            username: text(value, "chat_username"),
            invite_hash: text(value, "invite_hash"),
            live_stream: flag(value, "is_live_stream"),
        },
        "GroupCall" => InternalLink::GroupCall {
            invite_link: text(value, "invite_link"),
        },
        "ChatFolderInvite" => InternalLink::ChatFolderInvite {
            invite_link: text(value, "invite_link"),
        },
        "Background" => InternalLink::Background {
            name: text(value, "background_name"),
        },
        "TextCompositionStyle" => InternalLink::TextCompositionStyle {
            name: text(value, "style_name"),
        },
        "Theme" => InternalLink::Theme,
        "UserPhoneNumber" => InternalLink::UserPhoneNumber {
            phone: text(value, "phone_number"),
            draft_text: text(value, "draft_text"),
        },
        "SavedMessages" => InternalLink::SavedMessages,
        "InstantView" => InternalLink::InstantView {
            url: text(value, "url"),
            fallback_url: text(value, "fallback_url"),
        },
        "Oauth" => InternalLink::Oauth {
            url: text(value, "url"),
        },
        "UnknownDeepLink" => InternalLink::UnknownDeepLink {
            link: text(value, "link"),
        },
        other => InternalLink::Other(other.to_string()),
    })
}

/// The sign-in code in a login link: `tg://login?code=12345` (tdesktop
/// `ResolveLoginCode`) or `https://t.me/login/12345`. Digits only, so
/// nothing but a code can reach the sign-in field. Checked locally because
/// TDLib's `getInternalLinkType` needs a signed-in session to be asked.
pub fn login_code_from_link(link: &str) -> Option<String> {
    let lower = link.trim().to_ascii_lowercase();
    let raw = if let Some(rest) = lower.strip_prefix("tg://login") {
        let query = rest.trim_start_matches('/').strip_prefix('?')?;
        query
            .split('#')
            .next()?
            .split('&')
            .find_map(|pair| pair.strip_prefix("code="))?
            .to_string()
    } else {
        let rest = lower
            .strip_prefix("https://")
            .or_else(|| lower.strip_prefix("http://"))?;
        let (host, path) = rest.split_once('/')?;
        if !matches!(host, "t.me" | "telegram.me" | "telegram.dog") {
            return None;
        }
        path.strip_prefix("login/")?
            .split(['?', '#', '/'])
            .next()?
            .to_string()
    };
    (!raw.is_empty() && raw.len() <= MAX_LOGIN_CODE && raw.bytes().all(|b| b.is_ascii_digit()))
        .then_some(raw)
}

/// Longest sign-in code accepted from a link (Telegram codes are 5 to 6).
const MAX_LOGIN_CODE: usize = 8;

/// The invite hash inside `t.me/+<hash>` / `t.me/joinchat/<hash>` /
/// `tg://join?invite=<hash>`.
pub fn invite_hash(invite_link: &str) -> Option<String> {
    let hash = if let Some((_, rest)) = invite_link.split_once("invite=") {
        rest.split('&').next().unwrap_or("")
    } else {
        let path = invite_link.split(['?', '#']).next().unwrap_or("");
        path.rsplit('/')
            .next()
            .unwrap_or("")
            .trim_start_matches('+')
    };
    (!hash.is_empty()).then(|| hash.to_string())
}

/// Decide what to do with one resolved link. `original` is the text the
/// user opened; only the proxy hand-off needs it back.
pub fn route(link: &InternalLink, original: &str) -> LinkRoute {
    use DeepLinkAction as A;
    match link {
        InternalLink::PublicChat {
            username,
            draft_text,
            ..
        } => {
            if draft_text.is_empty() {
                LinkRoute::Resolve(A::OpenUsername {
                    domain: username.clone(),
                    start_param: None,
                    post: None,
                    story_id: None,
                })
            } else {
                LinkRoute::Resolve(A::OpenPublicChatDraft {
                    domain: username.clone(),
                    draft: draft_text.clone(),
                })
            }
        }
        InternalLink::BotStart {
            username,
            start_parameter,
        } => LinkRoute::Resolve(A::OpenUsername {
            domain: username.clone(),
            start_param: Some(start_parameter.clone()).filter(|s| !s.is_empty()),
            post: None,
            story_id: None,
        }),
        InternalLink::BotStartInGroup {
            username,
            start_parameter,
            administrator_rights,
        } if !username.is_empty() => LinkRoute::Resolve(A::AddBot {
            domain: username.clone(),
            invite: Invite {
                // tdesktop: a link with rights asks for admin groups only.
                scope: if administrator_rights.is_some() {
                    Scope::GroupAdmin
                } else {
                    Scope::All
                },
                requested_rights: *administrator_rights,
                start_parameter: start_parameter.clone(),
            },
        }),
        InternalLink::BotAddToChannel {
            username,
            administrator_rights,
        } if !username.is_empty() => LinkRoute::Resolve(A::AddBot {
            domain: username.clone(),
            invite: Invite {
                scope: Scope::ChannelAdmin,
                requested_rights: *administrator_rights,
                start_parameter: String::new(),
            },
        }),
        InternalLink::BotStartInGroup { .. } | InternalLink::BotAddToChannel { .. } => {
            LinkRoute::Message(tr(keys::Q_CHAT_LINK_BOT_BROKEN).into())
        }
        InternalLink::WebApp {
            username,
            short_name,
            start_parameter,
        } if !username.is_empty() && !short_name.is_empty() => {
            LinkRoute::Resolve(A::OpenWebAppLink {
                domain: username.clone(),
                short_name: short_name.clone(),
                start_parameter: start_parameter.clone(),
            })
        }
        InternalLink::WebApp { .. } => LinkRoute::Message(tr(keys::Q_CHAT_LINK_APP_BROKEN).into()),
        InternalLink::MainWebApp {
            username,
            start_parameter,
        } if !username.is_empty() => LinkRoute::Resolve(A::OpenMainWebApp {
            domain: username.clone(),
            start_parameter: start_parameter.clone(),
        }),
        InternalLink::MainWebApp { .. } => LinkRoute::Message(tr(keys::Q_CHAT_LINK_APP_BROKEN).into()),
        InternalLink::AttachmentMenuBot { username, url } if !username.is_empty() => {
            LinkRoute::Resolve(A::OpenAttachmentBot {
                domain: username.clone(),
                url: url.clone(),
            })
        }
        InternalLink::AttachmentMenuBot { .. } => {
            LinkRoute::Message(tr(keys::Q_CHAT_LINK_BOT_BROKEN).into())
        }
        InternalLink::Game {
            username,
            game_short_name,
        } if !username.is_empty() && !game_short_name.is_empty() => {
            LinkRoute::Resolve(A::ShareGame {
                domain: username.clone(),
                game_short_name: game_short_name.clone(),
            })
        }
        InternalLink::Game { .. } => LinkRoute::Message(tr(keys::Q_CHAT_LINK_GAME_BROKEN).into()),
        InternalLink::BotInvite { username } if !username.is_empty() => {
            LinkRoute::Resolve(A::InviteToBot {
                domain: username.clone(),
            })
        }
        InternalLink::BotInvite { .. } => {
            LinkRoute::Message(tr(keys::Q_CHAT_LINK_BOT_BROKEN).into())
        }
        InternalLink::RequestManagedBot {
            manager_username,
            suggested_username,
            suggested_name,
        } if !manager_username.is_empty() => LinkRoute::Resolve(A::CreateManagedBot {
            domain: manager_username.clone(),
            suggested_username: suggested_username.clone(),
            suggested_name: suggested_name.clone(),
        }),
        InternalLink::RequestManagedBot { .. } => {
            LinkRoute::Message(tr(keys::Q_CHAT_LINK_BOT_BROKEN).into())
        }
        InternalLink::ChatInvite { invite_link } => match invite_hash(invite_link) {
            Some(hash) => LinkRoute::Resolve(A::JoinInvite { hash }),
            None => LinkRoute::Message(tr(keys::Q_CHAT_LINK_INVITE_BROKEN).into()),
        },
        InternalLink::Message { url } => LinkRoute::Resolve(A::MessageLink { url: url.clone() }),
        InternalLink::Story { username, story_id } => LinkRoute::Resolve(A::OpenUsername {
            domain: username.clone(),
            start_param: None,
            post: None,
            story_id: Some(*story_id).filter(|id| *id > 0),
        }),
        InternalLink::StickerSet { name, .. } => {
            LinkRoute::Resolve(A::StickerSet { name: name.clone() })
        }
        InternalLink::Proxy => LinkRoute::Ui(DeepLinkUi::Proxy {
            link: original.to_string(),
        }),
        InternalLink::MessageDraft { text } => {
            // tdesktop `ShareUrl`: a draft that starts with "@" would run an
            // inline bot query in the target chat, so it is refused.
            if text.trim().is_empty() || text.trim_start().starts_with('@') {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_SHARE_INVALID).into())
            } else {
                LinkRoute::Ui(DeepLinkUi::Share { text: text.clone() })
            }
        }
        InternalLink::Settings(SettingsTarget::PrivacyPolicy) => LinkRoute::Message(
            tr(keys::Q_CHAT_PRIVACY_POLICY_LINK).into(),
        ),
        InternalLink::Settings(target) => LinkRoute::Ui(DeepLinkUi::Settings(*target)),
        InternalLink::AuthenticationCode { .. } => LinkRoute::Message(
            tr(keys::Q_CHAT_SIGN_IN_CODE_ALREADY)
                .into(),
        ),
        InternalLink::Invoice { name } => match crate::payment_invoice::invoice_link_invoice(name) {
            Some(_) => LinkRoute::Ui(DeepLinkUi::Invoice {
                name: name.trim().to_string(),
            }),
            None => LinkRoute::Message(tr(keys::Q_CHAT_LINK_INVOICE_BROKEN).into()),
        },
        InternalLink::ChatBoost { url } => {
            if url.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_BOOST_BROKEN).into())
            } else {
                LinkRoute::Resolve(A::BoostLink { url: url.clone() })
            }
        }
        // The box checks the code and applies it only on a click.
        InternalLink::PremiumGiftCode { code } => {
            if code.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_GIFT_BROKEN).into())
            } else {
                LinkRoute::Ui(DeepLinkUi::GiftCode { code: code.clone() })
            }
        }
        InternalLink::GiftAuction { auction_id } => {
            if auction_id.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_AUCTION_BROKEN).into())
            } else {
                LinkRoute::Ui(DeepLinkUi::GiftAuction {
                    auction_id: auction_id.clone(),
                })
            }
        }
        InternalLink::LanguagePack { id } => {
            if id.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_LANGUAGE_BROKEN).into())
            } else {
                LinkRoute::Ui(DeepLinkUi::LanguagePack { id: id.clone() })
            }
        }
        // tdesktop `joinVoiceChatFromLink`: open the channel, then offer its
        // call with the link's invite hash. The join itself waits for the
        // click on the call screen (`call_link`).
        InternalLink::VideoChat {
            username,
            invite_hash,
            live_stream,
        } if !username.is_empty() => LinkRoute::Resolve(A::OpenVideoChat {
            domain: username.clone(),
            invite_hash: invite_hash.clone(),
            live_stream: *live_stream,
        }),
        InternalLink::VideoChat { live_stream, .. } => LinkRoute::Message(if *live_stream {
            tr(keys::Q_CHAT_LINK_LIVE_STREAM_BROKEN).into()
        } else {
            tr(keys::Q_CHAT_LINK_VIDEO_CHAT_BROKEN).into()
        }),
        // tdesktop asks before joining a conference call by its link.
        InternalLink::GroupCall { invite_link } if !invite_link.is_empty() => {
            LinkRoute::Ui(DeepLinkUi::ConferenceCall {
                link: invite_link.clone(),
            })
        }
        InternalLink::GroupCall { .. } => {
            LinkRoute::Message(tr(keys::Q_CHAT_LINK_CALL_BROKEN).into())
        }
        InternalLink::ChatFolderInvite { invite_link } => {
            if invite_link.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_FOLDER_BROKEN).into())
            } else {
                LinkRoute::Ui(DeepLinkUi::FolderInvite {
                    link: invite_link.clone(),
                })
            }
        }
        InternalLink::Background { name } => {
            if name.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_WALLPAPER_BROKEN).into())
            } else {
                LinkRoute::Ui(DeepLinkUi::Background { name: name.clone() })
            }
        }
        InternalLink::TextCompositionStyle { name } => {
            if name.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_STYLE_INVALID).into())
            } else {
                LinkRoute::Ui(DeepLinkUi::TextCompositionStyle { name: name.clone() })
            }
        }
        // `addtheme` links install a desktop theme file (`.tdesktop-theme`),
        // which Quill's own light and dark themes do not use.
        InternalLink::Theme => LinkRoute::Message(
            "Desktop theme links install Telegram Desktop theme files, which Quill doesn't use. Pick colors in Appearance instead.".into(),
        ),
        InternalLink::UserPhoneNumber { phone, draft_text } => {
            let phone: String = phone.chars().filter(char::is_ascii_digit).collect();
            if phone.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_PHONE_BROKEN).into())
            } else {
                LinkRoute::Resolve(A::UserPhone {
                    phone,
                    draft: draft_text.clone(),
                })
            }
        }
        InternalLink::SavedMessages => {
            LinkRoute::Ui(DeepLinkUi::Settings(SettingsTarget::SavedMessages))
        }
        InternalLink::UnknownDeepLink { link } => LinkRoute::Unknown(if link.is_empty() {
            original.to_string()
        } else {
            link.clone()
        }),
        InternalLink::InstantView { url, fallback_url } => {
            let fallback = [fallback_url.as_str(), original]
                .into_iter()
                .find(|link| crate::text::openable_http_url(link))
                .unwrap_or_default()
                .to_string();
            LinkRoute::Ui(DeepLinkUi::InstantView {
                url: url.clone(),
                fallback,
            })
        }
        InternalLink::Oauth { url } => {
            if url.is_empty() {
                LinkRoute::Message(tr(keys::Q_CHAT_LINK_NOT_SUPPORTED).into())
            } else {
                LinkRoute::Ui(DeepLinkUi::Oauth { url: url.clone() })
            }
        }
        // A sign-in token for another device: its web page is no use.
        InternalLink::Other(kind) if kind == "QrCodeAuthentication" => {
            LinkRoute::Message(tr(keys::Q_CHAT_LINK_NOT_SUPPORTED).to_string())
        }
        InternalLink::Other(_) => unsupported(original),
    }
}

/// A link Quill can't act on: a web link opens its page in the browser,
/// anything else (`tg:`) says so.
pub fn unsupported(original: &str) -> LinkRoute {
    if crate::text::openable_http_url(original) {
        LinkRoute::Ui(DeepLinkUi::Browser {
            url: original.to_string(),
        })
    } else {
        LinkRoute::Message(tr(keys::Q_CHAT_LINK_NOT_SUPPORTED).to_string())
    }
}

/// Whether `url` is one of Telegram's own links, which Quill opens itself
/// (tdesktop `TryConvertUrlToLocal`): `tg:`, or `t.me`, `telegram.me`,
/// `telegram.dog` and `<username>.t.me` on the web.
pub fn is_telegram_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("tg:") {
        return true;
    }
    let web = lower.starts_with("https://") || lower.starts_with("http://");
    // Schemeless (`t.me/x`) is fine; any other scheme is not the web.
    if !web
        && lower
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|head| head.contains(':') || head.contains('@'))
    {
        return false;
    }
    crate::link_policy::host_of(&lower).is_some_and(|host| {
        matches!(host.as_str(), "t.me" | "telegram.me" | "telegram.dog")
            || host.strip_suffix(".t.me").is_some_and(|name| {
                name.len() > 1
                    && name != "www"
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
    })
}

/// Query names the local parsers (`connect::deep_links`) do not understand.
/// A link carrying one goes through TDLib instead of the local fast path.
const TDLIB_ONLY_PARAMS: [&str; 17] = [
    "comment",
    "thread",
    "topic",
    "t",
    "startgroup",
    "startchannel",
    "boost",
    "livestream",
    "videochat",
    "voicechat",
    "startapp",
    "attach",
    "game",
    "text",
    "profile",
    "direct",
    "album",
];

/// Whether `link` has a query parameter that needs TDLib's parser.
pub fn needs_internal_resolution(link: &str) -> bool {
    let query = link
        .split('#')
        .next()
        .and_then(|l| l.split_once('?'))
        .map(|(_, q)| q)
        .unwrap_or("");
    query.split('&').any(|pair| {
        let name = pair.split('=').next().unwrap_or("").to_ascii_lowercase();
        TDLIB_ONLY_PARAMS.contains(&name.as_str())
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod web_app_link_tests;

#[cfg(test)]
mod premium_language_link_tests;

#[cfg(test)]
mod call_link_tests;
