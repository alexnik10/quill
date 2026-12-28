//! TDLib request builders, one domain per module.
//! Pure code-motion split of the former `requests.rs`; all public paths unchanged.

mod abort_edit;
mod auth;
mod backgrounds;
mod boosts_usernames;
mod bots;
mod calls;
mod chat_list;
mod chats;
mod checklists;
mod communities;
mod contacts;
mod direct_messages;
mod edit_media_cover;
mod folders;
mod forum_saved;
mod gift_market;
mod giveaways;
mod group_admin;
mod group_calls;
mod groups;
mod invite_admin;
mod language;
mod link_info;
mod live_stories;
mod main_profile_tab;
mod masks;
mod media;
mod message_menu;
mod messages;
mod misc;
mod newsfeed;
mod paid_reaction;
mod payments;
mod poll_extras;
mod polls;
mod privacy;
mod profile_panels;
mod profile_tabs;
mod proxy;
mod search_tabs;
mod secret_chats;
mod send_as;
mod send_media_options;
mod send_options_json;
mod share_content;
mod sticker_creator;
mod stickers;
mod stories;
mod story_music;
mod story_reply_media;
mod suggested_posts;
#[cfg(test)]
mod tests_auth;
#[cfg(test)]
mod tests_calls;
#[cfg(test)]
mod tests_chat_list;
#[cfg(test)]
mod tests_chats;
#[cfg(test)]
mod tests_folder_followups;
#[cfg(test)]
mod tests_group_admin;
#[cfg(test)]
mod tests_groups;
#[cfg(test)]
mod tests_markup_barrier;
#[cfg(test)]
mod tests_media;
#[cfg(test)]
mod tests_message_menu;
#[cfg(test)]
mod tests_message_repeat;
#[cfg(test)]
mod tests_messages;
#[cfg(test)]
mod tests_misc;
#[cfg(test)]
mod tests_polls;
#[cfg(test)]
mod tests_profile_panels;
#[cfg(test)]
mod tests_send_as;
#[cfg(test)]
mod tests_stickers;
#[cfg(test)]
mod tests_stories;
#[cfg(test)]
mod tests_threads;
mod ton_wallet;
mod translate;
mod users;
mod web_apps;
mod widgets;

pub use abort_edit::*;
pub use auth::*;
pub use backgrounds::*;
pub use boosts_usernames::*;
pub use bots::*;
pub use calls::*;
pub use chat_list::*;
pub use chats::*;
pub use checklists::*;
pub use communities::*;
pub use contacts::*;
pub use direct_messages::*;
pub use edit_media_cover::*;
pub use folders::*;
pub use forum_saved::*;
pub use gift_market::*;
pub use giveaways::*;
pub use group_admin::*;
pub use group_calls::*;
pub use groups::*;
pub use invite_admin::*;
pub use language::*;
pub use link_info::*;
pub use live_stories::*;
pub use main_profile_tab::*;
pub use masks::*;
pub use media::*;
pub use message_menu::*;
pub use messages::*;
pub(crate) use messages::{
    formatted_caption, message_topic_value, self_destruct_type_value, send_reply_value,
};
pub use misc::*;
pub use newsfeed::*;
pub use paid_reaction::*;
pub use payments::*;
pub use poll_extras::*;
pub use polls::*;
pub use privacy::*;
pub use profile_panels::*;
pub use profile_tabs::*;
pub use proxy::*;
pub use search_tabs::*;
pub use secret_chats::*;
pub use send_as::*;
pub use send_media_options::*;
pub use send_options_json::*;
pub use share_content::*;
pub use sticker_creator::*;
pub use stickers::*;
pub use stories::*;
pub use story_music::*;
pub use story_reply_media::*;
pub use suggested_posts::*;
pub use ton_wallet::*;
pub use translate::*;
pub use users::*;
pub use web_apps::*;
pub use widgets::*;
