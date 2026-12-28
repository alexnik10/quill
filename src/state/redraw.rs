//! How urgently a TDLib envelope needs the window redrawn.
//!
//! With the window in front, a signed-in account receives a steady stream
//! of updates that change nothing the user looks at, or only a row of the
//! chat list: contacts going online and offline, people typing in other
//! chats, unread totals (the tray reads those), messages in chats that
//! are not open. A full Quill redraw costs a few milliseconds (the whole
//! window is laid out and painted again), so redrawing for each of them
//! kept an idle window at 6–8% CPU.
//!
//! [`redraw_need`] grades an envelope before it is applied; the poll loop
//! redraws accordingly (see `ui::notifications`). Anything not graded here
//! is [`RedrawNeed::Now`], so an update type added later redraws at once
//! until someone decides otherwise.

use super::Session;
use crate::ids::{ChatId, MessageId, UserId};
use crate::telegram::envelope::{ChatKind, Envelope, EnvelopePayload, ParsedFile};
use crate::telegram::envelope::{
    ChatListPayload, ChatsPayload, CommonPayload, GroupsPayload, MediaPayload, MessagesPayload,
    SettingsPayload, UsersPayload,
};
use std::collections::HashSet;

/// What an envelope's effect on screen asks for, least urgent first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum RedrawNeed {
    /// Nothing drawn depends on it (unread totals, unknown updates).
    #[default]
    Nothing,
    /// Only chat-list rows (and the app chrome around the panes) can
    /// change: typing, online dots, last messages and badges of chats
    /// that are not open. Redrawn together, a few times a second, without
    /// the conversation.
    ChatList,
    /// Only a row on screen can change (progress of a media download, the
    /// views and reactions of a message): redrawn now in the conversation
    /// and composer slices and the chat windows, without the chat list.
    Conversation,
    /// Anything may change but nothing is urgent (automatic downloads,
    /// user and group records): a coalesced full redraw.
    Later,
    /// The open chat or something the user is waiting for: redraw now.
    Now,
}

/// The rows the main window's conversation showed at its last paint.
#[derive(Debug, Default)]
pub struct RowsOnScreen {
    messages: HashSet<MessageId>,
    auto_download_files: HashSet<i32>,
    /// The files these rows are still uploading.
    upload_files: HashSet<i32>,
}

impl Session {
    /// `None` when something over the conversation shows a row's progress
    /// wherever the row is (the media viewer): every row then counts as on
    /// screen.
    pub fn note_rows_on_screen(&mut self, messages: Option<&[MessageId]>) {
        // view-in-place: the main window's frame reports its own rows.
        let history = self
            .open_chat_id()
            .and_then(|chat| self.shown_history(chat));
        self.messages.rows_on_screen = messages.map(|messages| RowsOnScreen {
            messages: messages.iter().copied().collect(),
            auto_download_files: messages
                .iter()
                .filter_map(|id| history?.get(&id.0))
                .filter_map(|message| super::session_files::auto_download_target(&message.content))
                .map(|(_, file)| file.0)
                .collect(),
            upload_files: messages
                .iter()
                .filter_map(|id| history?.get(&id.0))
                .flat_map(pending_uploads)
                .collect(),
        });
    }

    fn row_on_screen(&self, is_shown: impl Fn(&RowsOnScreen) -> bool) -> bool {
        self.messages.rows_on_screen.as_ref().is_none_or(is_shown)
    }
}

/// The files `message` still has to upload.
fn pending_uploads(message: &super::HistoryMessage) -> impl Iterator<Item = i32> {
    message
        .pending()
        .then(|| crate::upload_view::upload_file_ids(&message.content))
        .into_iter()
        .flatten()
        .map(|file| file.0)
}

/// Newest rows of a chat window looked through for an uploading message.
const UPLOAD_ROWS: usize = 40;

/// Whether a bubble on screen draws the progress of uploading file `id`.
fn upload_drawn(session: &Session, id: i32) -> bool {
    let in_main = session
        .messages
        .rows_on_screen
        .as_ref()
        .is_none_or(|rows| rows.upload_files.contains(&id));
    // A media edit's file is drawn on its own message, wherever that is.
    let edit_drawn = session
        .media
        .edit_uploads
        .message_uploading(id)
        .is_some_and(|(chat, message)| {
            shows_chat(session, chat)
                && (session.row_on_screen(|rows| rows.messages.contains(&message))
                    || session
                        .views_shown()
                        .any(|view| view.window.is_some() && view.draws_chat(chat)))
        });
    in_main
        || edit_drawn
        || session
            .views_shown()
            .filter(|view| view.window.is_some())
            .filter_map(|view| view.open_chat)
            .filter_map(|chat| session.histories.get(&chat.0))
            .any(|history| {
                history
                    .messages
                    .values()
                    .rev()
                    .take(UPLOAD_ROWS)
                    .any(|message| pending_uploads(message).any(|file| file == id))
            })
}

/// Grade `envelope` against `session` as it is before the envelope is
/// applied.
pub fn redraw_need(session: &Session, envelope: &Envelope) -> RedrawNeed {
    use EnvelopePayload as P;
    // An answer to a request of ours: the UI may be waiting on it (a
    // spinner, a panel, an error). Only a few fire-and-forget calls
    // return nothing anyone watches.
    if let Some(id) = envelope.extra {
        // A web proxy carrier's relayed page message (never in the
        // request table; the driver drops the answer).
        if id == crate::proxy_carrier::CARRIER_RELAY_EXTRA {
            return RedrawNeed::Nothing;
        }
        return match session.requests.purpose(id) {
            Some(super::RequestPurpose::ViewMessages | super::RequestPurpose::SetOnline)
                if matches!(envelope.payload, P::Ok) =>
            {
                RedrawNeed::Nothing
            }
            // A web proxy carrier's failure report: nothing waits on it.
            Some(super::RequestPurpose::Settings(
                super::SettingsPurpose::ReportWebProxyCarrier,
            )) => RedrawNeed::Nothing,
            _ => RedrawNeed::Now,
        };
    }
    match &envelope.payload {
        // The reducer ignores these (`unknown-variant` diagnostic only).
        P::Unknown(_) => RedrawNeed::Nothing,
        // A web proxy's relay traffic; nothing on screen shows it.
        P::Settings(SettingsPayload::WebProxyCarrierData { .. }) => RedrawNeed::Nothing,
        // Unread totals feed the tray and the dock badge, which sync on
        // their own timer; no pane draws them.
        P::ChatList(ChatListPayload::UpdateUnreadMessageCount { .. })
        | P::ChatList(ChatListPayload::UpdateUnreadChatCount { .. }) => RedrawNeed::Nothing,
        // Our own id (which chat is Saved Messages) and Premium change
        // what is drawn; other options are limits and flags read when the
        // user acts.
        P::Common(CommonPayload::UpdateOption { name, .. })
            if matches!(name.as_str(), "my_id" | "is_premium") =>
        {
            RedrawNeed::Now
        }
        P::Common(CommonPayload::UpdateOption { .. }) => RedrawNeed::Later,
        P::Users(UsersPayload::UpdateUserStatus {
            user_id,
            status,
            hidden_by_me,
        }) => {
            let Some(user) = session.user(user_id.0) else {
                // The reducer only updates users it knows.
                return RedrawNeed::Nothing;
            };
            if user.status == *status && user.status_hidden_by_me == *hidden_by_me {
                RedrawNeed::Nothing
            } else if shows_user(session, *user_id) {
                RedrawNeed::Now
            } else if user.status.is_online() != status.is_online() {
                // The chat list's online dot.
                RedrawNeed::ChatList
            } else {
                // "last seen …" text in contact and member lists.
                RedrawNeed::Later
            }
        }
        P::Chats(ChatsPayload::UpdateChatAction { chat_id, .. }) => {
            list_unless_shown(session, *chat_id)
        }
        P::Messages(MessagesPayload::UpdateNewMessage(message)) => {
            list_unless_shown(session, message.chat_id)
        }
        P::ChatList(ChatListPayload::UpdateChatLastMessage { chat_id, .. })
        | P::Chats(ChatsPayload::UpdateChatReadInbox { chat_id, .. })
        | P::Chats(ChatsPayload::UpdateChatReadOutbox { chat_id, .. })
        | P::Chats(ChatsPayload::UpdateChatUnreadMentionCount { chat_id, .. })
        | P::Chats(ChatsPayload::UpdateChatUnreadReactionCount { chat_id, .. })
        | P::Chats(ChatsPayload::UpdateChatUnreadPollVoteCount { chat_id, .. })
        | P::ChatList(ChatListPayload::UpdateChatIsMarkedAsUnread { chat_id, .. })
        | P::ChatList(ChatListPayload::UpdateChatIsMarkedAsSpam { chat_id, .. })
        | P::Messages(MessagesPayload::UpdateChatDraftMessage { chat_id, .. })
        | P::Chats(ChatsPayload::UpdateChatNotificationSettings { chat_id, .. })
        | P::ChatList(ChatListPayload::UpdateChatAddedToList { chat_id, .. })
        | P::ChatList(ChatListPayload::UpdateChatRemovedFromList { chat_id, .. }) => {
            list_unless_shown(session, *chat_id)
        }
        P::ChatList(ChatListPayload::UpdateChatPosition(position)) => {
            list_unless_shown(session, position.chat_id)
        }
        P::Chats(ChatsPayload::UpdateChatOnlineMemberCount { chat_id, .. }) => {
            if shows_chat(session, ChatId(*chat_id)) {
                RedrawNeed::Now
            } else {
                RedrawNeed::Later
            }
        }
        P::Messages(MessagesPayload::UpdateMessageInteractionInfo {
            chat_id,
            message_id,
            ..
        }) => interaction_need(session, *chat_id, *message_id),
        P::Media(MediaPayload::UpdateFile(file)) => file_need(session, file),
        P::Media(MediaPayload::UpdateFileGenerationStart { .. }) => RedrawNeed::Nothing,
        P::Media(MediaPayload::UpdateFileDownload { file_id, .. }) => {
            if session.media.downloads.is_user(*file_id) {
                RedrawNeed::Now
            } else {
                RedrawNeed::Later
            }
        }
        P::Users(UsersPayload::UpdateUser { user_id, .. }) => {
            // Our own record answers the user's profile edits (name,
            // photo, username), which arrive as `updateUser`.
            if shows_user(session, *user_id) || session.my_user_id == Some(user_id.0) {
                RedrawNeed::Now
            } else {
                RedrawNeed::Later
            }
        }
        // The open group's header (member count) and composer (our
        // rights) read its record.
        P::Groups(GroupsPayload::UpdateSupergroup { supergroup_id, .. }) => group_need(
            session,
            |kind| matches!(kind, ChatKind::Supergroup { supergroup_id: id, .. } if id == supergroup_id),
        ),
        P::Groups(GroupsPayload::UpdateBasicGroup { basic_group_id, .. }) => group_need(
            session,
            |kind| matches!(kind, ChatKind::BasicGroup { basic_group_id: id } if id == basic_group_id),
        ),
        _ => RedrawNeed::Now,
    }
}

/// Whether a window's conversation pane draws `chat_id`: the main
/// window's or a chat window's chat, or the comment thread shown in its
/// place.
fn shows_chat(session: &Session, chat_id: ChatId) -> bool {
    session.chat_drawn(chat_id)
}

/// The record of each window's chat (main and chat windows).
fn shown_chats(session: &Session) -> impl Iterator<Item = &super::ChatSummary> {
    session
        .views_shown()
        .filter_map(|view| view.open_chat)
        .filter_map(|chat_id| session.chats.get(&chat_id.0))
}

/// Whether a conversation header shows `user_id`'s status: the peer of a
/// private or secret chat shown in any window.
fn shows_user(session: &Session, user_id: UserId) -> bool {
    shown_chats(session).any(|chat| match chat.kind {
        ChatKind::Private { user_id: peer } | ChatKind::Secret { user_id: peer, .. } => {
            peer == user_id
        }
        _ => false,
    })
}

/// `Now` when a window shows the group `is_group` matches, else `Later`.
fn group_need(session: &Session, is_group: impl Fn(&ChatKind) -> bool) -> RedrawNeed {
    if shown_chats(session).any(|chat| is_group(&chat.kind)) {
        RedrawNeed::Now
    } else {
        RedrawNeed::Later
    }
}

fn list_unless_shown(session: &Session, chat_id: ChatId) -> RedrawNeed {
    if shows_chat(session, chat_id) {
        RedrawNeed::Now
    } else {
        RedrawNeed::ChatList
    }
}

/// Only the main window reports which rows are on screen, so a chat
/// window that draws the chat always redraws.
fn interaction_need(session: &Session, chat_id: ChatId, message_id: MessageId) -> RedrawNeed {
    let drawn_in = |main: bool| {
        session
            .views_shown()
            .any(|view| view.window.is_none() == main && view.draws_chat(chat_id))
    };
    let on_screen =
        drawn_in(true) && session.row_on_screen(|rows| rows.messages.contains(&message_id));
    if drawn_in(false) || on_screen {
        RedrawNeed::Conversation
    } else {
        RedrawNeed::Later
    }
}

/// Downloads the user started show live progress everywhere (the Downloads
/// panel too); the open chat's automatic media downloads show it in their
/// row, so only one on screen redraws at once. Other automatic downloads
/// (avatars, thumbnails, stickers) draw nothing while in flight, so their
/// progress redraws in batches; the update that completes one redraws at
/// once, as the picture appears wherever it is shown. A file Quill is not
/// downloading at all (an upload, a generated file) redraws at once.
fn file_need(session: &Session, file: &ParsedFile) -> RedrawNeed {
    let id = file.id.0;
    let completes = file.local.is_downloading_completed()
        && !session
            .media
            .files
            .get(&id)
            .is_some_and(|known| known.local.is_downloading_completed());
    // An upload's progress moves a ring in the conversation and nothing else.
    if file.local.is_uploading() && upload_drawn(session, id) {
        return RedrawNeed::Conversation;
    }
    let asked_by = session.media.downloads.asked_by_chat(id);
    let open_chat = asked_by.is_some();
    // Only the main window reports its rows; a chat window that draws
    // the chat shows the row's progress live.
    let in_chat_window = asked_by.is_some_and(|chat| {
        session
            .views_shown()
            .any(|view| view.window.is_some() && view.draws_chat(chat))
    });
    if completes || session.media.downloads.is_user(id) {
        RedrawNeed::Now
    } else if in_chat_window
        || (open_chat && session.row_on_screen(|rows| rows.auto_download_files.contains(&id)))
    {
        RedrawNeed::Conversation
    } else if open_chat
        || session.media.downloads.is_requested(id)
        || file.local.is_downloading_completed()
    {
        RedrawNeed::Later
    } else {
        RedrawNeed::Now
    }
}
