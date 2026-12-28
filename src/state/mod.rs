#![deny(clippy::indexing_slicing)]

use crate::auth::{AuthView, view_for};
use crate::calls::engine::{RemoteVideoState, TransportState};
use crate::chatlist_style::{ChatPreviewStyle, preview_sender_name, preview_style};
use crate::clock::Instant;
use crate::composer::{CommandMenuItem, ComposerScheduling};
use crate::data_settings::{AutoDownloadNetSettings, DataStoragePrefs, NetworkKind};
use crate::diagnostics::{Diagnostic, DiagnosticSink};
use crate::emoji::EmojiPanel;
use crate::ids::{
    AccountGeneration, AccountKey, ChatId, FileId, MessageId, RequestId, ViewGeneration,
};
use crate::notify::{self, OsNotification, QueuedNotification};
use crate::privacy::{PrivacyKeyState, PrivacyRuleDetail};
use crate::settings::BadgePrefs;
use crate::settings::{
    AutoDownloadKind, AutoDownloadSource, CallPrefs, ContactPrefs, LanguagePrefs, MediaPrefs,
};
use crate::sticker_suggest::StickerSuggestMode;
use crate::story_page::{
    ArchivedStories, ChatPageStories, StoryPageOp, StoryPageOpKind, StoryPageOpState,
};
use crate::telegram::client::OwnedEnvelope;
use crate::telegram::envelope::{
    AnimationItem, AuthorizationState, Background, BotCommand, BotInfo, CallbackQueryAnswer,
    CanPostStoryResult, CanTransferOwnershipResult, ChannelMemberStatus, ChatAction, ChatActionBar,
    ChatActiveStoriesView, ChatAdminRights, ChatAdministratorEntry, ChatDraft, ChatFolderInfo,
    ChatFolderInviteLink, ChatFolderInviteLinkInfo, ChatFolderSpec, ChatJoinResult, ChatKind,
    ChatList, ChatNotificationSettings, ChatPermissions, ChatPositionUpdate, ChatStatistics,
    ConnectionState, EnvelopePayload, EphemeralMessageContent, ErrorClass, ForumTopic,
    GameHighScore, GameInfo, InlineQueryResultSummary, InlineQueryResultsButton,
    InlineQueryResultsPage, InviteGroupCallParticipantResult, LinkPreview, LoginUrlInfo,
    MessageAutoDelete, MessageContent, MessageExtras, MessageForwardInfo, MessageInteractionInfo,
    MessageOrigin, MessageReaction, MessageReplyTo, MessageSelfDestruct, MessageSender,
    NotificationSettingsScope, NotificationSound, OptionValue, ParsedCall, ParsedChatEvent,
    ParsedChatInviteLink, ParsedChatJoinRequest, ParsedChatMember, ParsedCommunity, ParsedFile,
    ParsedGroupCall, ParsedGroupCallMessage, ParsedGroupCallParticipant, ParsedMessage,
    ParsedSecretChat, ParsedSession, ParsedStory, ParsedUser, ParsedVideoChat, ParsedWebsite,
    ParsedWelcomeMessage, PasswordState, PaymentFormData, PaymentReceiptData, Poll,
    ReactionNotificationSettings, RecommendedChatFolder, ReplyKeyboard, ReplyMarkup,
    ReportChatOutcome, ReportOption, ReportSponsoredResult, ReportStoryResult, RichMessageContent,
    ScopeNotificationSettings, SecretChatState, SponsoredMessage, StickerItem, StickerSetInfo,
    StorageStats, StoryAvailableReactionView, StoryInteractionView, StoryInteractionsView,
    StoryListView, TdError, UsernameCheckResult, ValidatedOrderInfoData, effective_content,
    reply_markup_demands_reply,
};
use crate::telegram::envelope::{AvailableMessageSender, CallState, ReadyParams};
use crate::telegram::envelope_story::ParsedStoryAlbum;
use crate::telegram::profile_accent::ProfileAccentColor;
use crate::telegram::requests::{ArchiveChatListSettings, ChatEventLogFilterSet};
use crate::telegram::requests_privacy::PrivacySettingKey;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

mod account_notices;
mod own_originals;
pub use own_originals::{OriginalFile, Stamp};
mod acks;
mod album_preview;
pub use album_preview::{AlbumPreview, preview_picture};
pub mod answers;
mod bot_stop;
mod business_bot_bar;
mod call_progress;
mod call_rejoin;
mod call_transport;
mod call_types;
mod chat_activity;
mod chat_order;
mod chat_search_types;
mod chat_types;
mod composer_link_preview;
mod composer_targets;
mod conference;
mod conference_add_people;
mod conference_invite;
pub(crate) mod debounce;
mod domains;
pub mod fetch;
mod folder_order_cache;
mod forwards;
mod group_call_stage;
pub mod held;
mod history_calendar;
mod history_prune;
mod history_retention;
mod history_trim;
mod history_types;
mod info_types;
mod login_url;
mod logout_notes;
mod map_thumbs;
mod media_library;
mod member_fetch_types;
mod member_list;
mod notify_shown;
mod open_view;
pub mod optimistic;
mod ownership_types;
pub mod paged;
mod paging;
mod photo_gallery;
mod redraw;
mod request_correlation;
mod request_errors;
mod request_kind;
mod request_purpose;
mod request_rollback;
mod requests;
mod saved_types;
pub mod saves;
mod scroll_memory;
mod search_tabs_state;
mod search_types;
mod session;
mod session_apply;
mod session_apply_chats;
mod session_apply_error;
mod session_apply_messages;
mod session_apply_ok;
mod session_apply_queries;
mod session_apply_users;
mod session_boost_settings;
mod session_calls;
mod session_chat_caps;
mod session_chat_look;
mod session_chat_search;
mod session_chatlist;
mod session_composer_topic;
mod session_connection;
mod session_date_jump;
mod session_live_group_calls;
pub use session_date_jump::JumpLookups;
pub use session_jump::{JUMP_OFFSET, JUMP_PAGE, JumpOrigin, JumpView};
mod session_direct_messages;
mod session_drafts;
mod session_files;
mod session_forum;
mod session_jump;
mod session_main_profile_tab;
mod session_media_scope;
mod session_topic_load;
mod session_topic_pins;
mod session_unread_mark;
mod session_video_chat_caps;
mod shown_history;
mod sponsored_state;
mod sponsored_types;
mod submit;
mod supergroup_facts;
mod topic_history;
mod unread_revision;
mod view_book;
pub use session_forum::{FORUM_COLUMN_COLLAPSE_BELOW, ForumColumn};
mod session_forward;
mod session_group_admin;
mod session_group_edit;
mod session_group_manage;
pub use session_group_manage::ManageRows;
mod session_first_unread;
mod session_history_window;
pub use session_first_unread::FirstUnread;
mod session_links_boosts;
mod session_members;
mod session_message_menu;
mod session_message_story;
mod session_new;
mod session_notifications;
mod session_outcomes;
mod session_peer_color;
mod session_permissions_box;
mod session_privacy_data;
mod session_profile_panels;
mod session_proxy;
mod session_reaction_notices;
mod session_reply;
mod session_reply_keyboard;
mod session_requests;
mod session_saved;
mod session_search;
mod session_service;
mod session_share;
mod session_similar;
pub use session_similar::*;
mod session_sponsored;
mod session_stickers;
mod session_stories;
pub use session_stories::STORY_CUSTOM_EMOJI_CAP;
mod session_attach_icons;
mod session_subsection_tabs;
mod session_summary;
mod session_thread;
mod session_translate;
mod session_updates;
mod session_views;
mod session_web_apps;
pub use session_views::ShownView;
mod session_window_chats;
pub use session_window_chats::SessionView;
pub use session_window_chats::WindowViews;
mod profile_music;
mod shared_media_meta;
mod shared_media_months;
mod shared_media_profile;
mod shared_media_rows;
mod shared_media_search;
mod shared_media_select;
mod shared_media_types;
mod stats_pages;
mod sticker_gif_types;
mod sticker_paging;
mod story_insights;
mod story_types;
mod story_uploads;
mod thread_types;
mod topic_window;
mod updates_sync;
mod web_app_types;

pub use account_notices::*;
pub use acks::{Answer, RequestAcks};
pub use bot_stop::BotStopStage;
pub use call_progress::{CallProgress, CallReady};
pub use call_rejoin::*;
pub use call_transport::*;
pub use call_types::*;
pub use chat_activity::*;
pub use chat_search_types::*;
pub use chat_types::*;
pub use composer_link_preview::*;
pub use composer_targets::{ComposerReplyFetch, ReplyFetches};
pub use conference::*;
pub use conference_add_people::*;
pub use conference_invite::*;
pub use domains::*;
pub use forwards::Forwards;
pub use group_call_stage::{GroupMedia, GroupScreenShare, GroupTransport};
pub use history_calendar::*;
pub use history_prune::*;
pub use history_trim::{
    HISTORY_WINDOW_CAP, HISTORY_WINDOW_TRIM_TO, RowWindowShift, WindowEnd, row_window_shift,
};
pub use history_types::*;
pub use info_types::*;
pub use login_url::*;
pub use map_thumbs::{
    MAP_THUMB_HEIGHT, MAP_THUMB_SCALE, MAP_THUMB_WIDTH, MAP_THUMB_ZOOM, MapKey, MapThumbs,
};
pub use media_library::{
    MAX_LIBRARY_LOADS, MediaLibrary, MessageReactionBook, MessageReactionOptions,
    MessageReactionsState, ReactionChoice,
};
pub use member_fetch_types::*;
pub use member_list::*;
pub use notify_shown::{NotifyShown, ShownNotifications};
pub use open_view::OpenView;
pub use ownership_types::*;
pub use photo_gallery::{PhotoActions, PhotoDelete, chat_gallery, user_gallery};
pub use redraw::{RedrawNeed, RowsOnScreen, redraw_need};
pub use request_correlation::*;
pub(crate) use request_errors::*;
pub use request_purpose::*;
pub use request_rollback::*;
pub use requests::*;
pub use saved_types::*;
pub use scroll_memory::*;
pub use search_tabs_state::*;
pub use search_types::*;
pub use session::*;
pub use session_boost_settings::*;
pub use session_chat_caps::FastButtonTarget;
pub(crate) use session_chat_search::history_message;
pub use session_connection::*;
pub use session_direct_messages::DIRECT_TOPICS_PAGE;
pub use session_group_admin::*;
pub use session_history_window::MentionSearch;
pub(crate) use session_history_window::WindowEdge;
pub use session_links_boosts::*;
pub use session_media_scope::*;
pub use session_message_menu::{
    Audience, CustomEmojiAnswer, CustomEmojiAnswers, CustomEmojiPreview, MessageAudience,
    MessageReportFlow, MessageReportStage, PollOptionMenu, SetChange, SetChangeStage,
    StickerSetView, StickerSetViewStage, poll_option_key, reaction_filter_key,
};
pub use session_message_story::{
    StoryCardView, StoryPreview, media_unlocked_note, message_story_key,
};
pub use session_privacy_data::{NetworkReset, PasswordCheck, PrivacyControl, PrivacyData};
pub use session_reaction_notices::{NoticeStage, ReactionNotice, ReactionNotices};
pub use session_reply::story_thumb_candidates;
pub use session_reply::{
    ForwardHeader, ForwardLink, MAX_REPLY_TARGETS_OUTSIDE_WINDOW, ReplyHeader, ReplyTarget,
    ReplyTargetView, footer_tooltip, thumb_candidates,
};
pub use session_reply_keyboard::*;
pub use session_saved::{SAVED_PAGE, SAVED_TOPICS_PAGE};
pub use session_share::{SearchPart, ShareSearch};
pub use session_subsection_tabs::{
    BotTopics, ROW_TOPIC_COUNT, RowForum, RowTopic, RowTopicsView, TopicBadge,
};
pub use session_summary::*;
pub use session_translate::*;
pub use shared_media_meta::*;
pub use shared_media_months::*;
pub use shared_media_profile::*;
pub use shared_media_rows::*;
pub use shared_media_search::*;
pub use shared_media_select::*;
pub use shared_media_types::*;
pub use sponsored_state::*;
pub use sponsored_types::*;
pub use stats_pages::*;
pub use sticker_gif_types::*;
pub use sticker_paging::*;
pub use story_insights::*;
pub use story_types::*;
pub use story_uploads::{StoryUpload, StoryUploads, UploadId, UploadStage};
pub use submit::{Submit, SubmitView};
pub use supergroup_facts::*;
pub use thread_types::*;
pub use topic_history::*;
pub use updates_sync::*;
pub use view_book::{HistoryViewId, ViewBook, ViewStage};
pub use web_app_types::*;

#[cfg(test)]
mod tests;
