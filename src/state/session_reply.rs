//! Bubble headers: the reply strip, the forward line and "via @bot"
//! (tdesktop `HistoryMessageReply`, `HistoryMessageForwarded`,
//! `HistoryMessageVia`; `history/history_item_components.cpp`).
use super::*;
use crate::ids::UserId;

/// The replied-to message of a loaded row when it is not in the loaded
/// history window, fetched with `getRepliedMessage` (tdesktop
/// `HistoryItem::requestReply`). Keyed by the *replying* message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyTarget {
    /// `getRepliedMessage` sent as this request, answer pending. `attempts`
    /// is how many asks already failed with an error that may pass.
    Loading { request: RequestId, attempts: u8 },
    /// The answer: the replied message (own chat or another one).
    Loaded(Box<HistoryMessage>),
    /// TDLib said it does not exist (deleted, or no access).
    Missing,
    /// The ask failed with an error that may pass (network, timeout, rate
    /// limit, a 500): the strip keeps loading, and the row is asked for
    /// again once `until` is over, up to [`MAX_REPLY_ATTEMPTS`] asks.
    Retry {
        until: crate::clock::Instant,
        attempts: u8,
    },
}

/// How many asks a reply target gets before it is taken for gone.
pub const MAX_REPLY_ATTEMPTS: u8 = 5;

/// The wait before a failed `getRepliedMessage` is asked again.
pub const REPLY_RETRY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

pub const MAX_REPLY_TARGETS_OUTSIDE_WINDOW: usize = 256;

/// How far a reply strip got in resolving its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyTargetView {
    Ready,
    Loading,
    Deleted,
}

/// Everything the UI needs to draw a reply strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyHeader {
    pub target_chat: ChatId,
    pub target_id: MessageId,
    pub state: ReplyTargetView,
    /// The replied message's sender (user, channel or hidden name).
    pub name: Option<String>,
    /// Telegram name color id of that sender, when known.
    pub accent: Option<i32>,
    /// Quote, else a one-line preview of the original, else the state
    /// text ("Deleted message", "Loading…").
    pub text: String,
    /// Formatting of `text` when it is a quote.
    pub entities: Vec<crate::text::TextEntity>,
    pub is_quote: bool,
    /// Title of the other chat for replies from elsewhere ("Name › Chat").
    pub external_chat: Option<String>,
    /// Candidate files for the media thumbnail (best first).
    pub thumb: Vec<FileId>,
    /// Whether a click can take the user to the original.
    pub clickable: bool,
    /// Custom emoji repeated behind the strip in the sender's color
    /// (`background_custom_emoji_id` of the replied sender), if they have one.
    pub background_emoji: Option<i64>,
    /// The replied story's id for a reply to a story; the strip then reads
    /// "Story" and `target_chat` is the poster's chat.
    pub story: Option<i32>,
}

impl ReplyHeader {
    /// The name line of the strip: "Name", or "Name › Chat" for a reply
    /// from another chat.
    pub fn name_line(&self) -> Option<String> {
        match (&self.name, &self.external_chat) {
            (Some(name), Some(chat)) => Some(format!("{name} › {chat}")),
            (Some(name), None) => Some(name.clone()),
            (None, Some(chat)) => Some(chat.clone()),
            (None, None) => None,
        }
    }
}

/// Where a forward header leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForwardLink {
    /// Origin has no reachable profile (hidden account, unknown chat).
    None,
    /// The account was hidden by the user: tooltip only.
    Hidden,
    /// Imported from another app: a toast, no destination.
    Imported,
    User(UserId),
    /// A chat or channel; `message_id` jumps to the original post.
    Chat {
        chat_id: ChatId,
        message_id: Option<MessageId>,
    },
}

/// The "Forwarded from <name>" line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardHeader {
    pub name: String,
    /// Channel post author, shown as "Channel (Author)".
    pub signature: Option<String>,
    pub accent: Option<i32>,
    pub link: ForwardLink,
    /// Origin send date (unix seconds, 0 when unknown).
    pub original_date: i32,
    pub imported: bool,
}

impl ForwardHeader {
    /// Name with the channel author signature (`lng_forwarded_signed`).
    pub fn display_name(&self) -> String {
        match &self.signature {
            Some(signature) => format!("{} ({signature})", self.name),
            None => self.name.clone(),
        }
    }

    /// Hover text of the name (`lng_forwarded_hidden`,
    /// `lng_forwarded_imported`).
    pub fn tooltip(&self) -> Option<&'static str> {
        match self.link {
            ForwardLink::Hidden => Some("The account was hidden by the user."),
            ForwardLink::Imported => {
                Some("This message was imported from another app. It may not be real.")
            }
            _ => None,
        }
    }
}

/// Files worth showing as a small thumbnail of `content` (best first).
pub fn thumb_candidates(content: &MessageContent) -> Vec<FileId> {
    let mut ids = Vec::new();
    match content {
        MessageContent::Photo(photo) if !photo.is_secret && !photo.has_spoiler => {
            ids.extend(photo.thumb_size().map(|size| size.file_id));
            ids.extend(photo.largest_size().map(|size| size.file_id));
        }
        MessageContent::Video(video) if !video.is_secret && !video.has_spoiler => {
            ids.extend(video.thumb_file_id());
        }
        MessageContent::Animation(animation) if !animation.is_secret && !animation.has_spoiler => {
            ids.extend(animation.thumb_file_id());
        }
        MessageContent::VideoNote(note) if !note.is_secret => {
            ids.extend(note.thumb_file_id());
        }
        MessageContent::Sticker(sticker) => ids.extend(sticker.display_file_id()),
        _ => {}
    }
    ids.retain(|id| id.0 != 0);
    ids.dedup();
    ids
}

/// Files worth showing as a small thumbnail of a story: the smallest
/// size of a photo, the cover of a video.
pub fn story_thumb_candidates(story: &ParsedStory) -> Vec<FileId> {
    use crate::telegram::envelope::StoryContentView;
    let mut ids = Vec::new();
    match &story.content {
        StoryContentView::Photo { sizes } => {
            ids.extend(sizes.iter().map(|size| size.file_id));
        }
        StoryContentView::Video { thumb_file_id, .. } => ids.extend(*thumb_file_id),
        StoryContentView::Live { .. } | StoryContentView::Unsupported => {}
    }
    ids.retain(|id| id.0 != 0);
    ids.dedup();
    ids
}

/// Replies the loader asks for per ingest, so one huge history does not
/// flood TDLib.
const REPLY_FETCH_BATCH: usize = 24;

impl Session {
    /// Display name and name-color id of a message sender.
    pub fn sender_name_and_accent(
        &self,
        sender: Option<MessageSender>,
    ) -> (Option<String>, Option<i32>) {
        match sender {
            Some(MessageSender::User { user_id }) => match self.user(user_id) {
                Some(user) => (Some(user.display_name()), Some(user.accent_color_id)),
                None => (None, None),
            },
            Some(MessageSender::Chat { chat_id }) => (
                self.chats.get(&chat_id).map(|chat| chat.title.clone()),
                Some(self.chats_state.chat_accents.get(&chat_id).map_or_else(
                    || chat_id.rem_euclid(7) as i32,
                    |accent| accent.accent_color_id,
                )),
            ),
            None => (None, None),
        }
    }

    /// The custom emoji behind a sender's replies, if they chose one.
    pub fn sender_background_emoji(&self, sender: Option<MessageSender>) -> Option<i64> {
        let id = match sender? {
            MessageSender::User { user_id } => self.user(user_id)?.background_custom_emoji_id,
            MessageSender::Chat { chat_id } => {
                self.chats_state
                    .chat_accents
                    .get(&chat_id)?
                    .background_custom_emoji_id
            }
        };
        (id > 0).then_some(id)
    }

    fn origin_background_emoji(&self, origin: &MessageOrigin) -> Option<i64> {
        match origin {
            MessageOrigin::User { user_id } => {
                self.sender_background_emoji(Some(MessageSender::User { user_id: user_id.0 }))
            }
            MessageOrigin::HiddenUser { .. } => None,
            MessageOrigin::Chat { chat_id, .. } | MessageOrigin::Channel { chat_id, .. } => {
                self.sender_background_emoji(Some(MessageSender::Chat { chat_id: chat_id.0 }))
            }
        }
    }

    /// Who posted the stories of `poster`: a user's come from their
    /// private chat.
    fn story_poster(&self, poster: ChatId) -> (Option<UserId>, MessageSender) {
        let user = self.chats.get(&poster.0).and_then(|chat| match chat.kind {
            ChatKind::Private { user_id } => Some(user_id),
            _ => None,
        });
        let sender = match user {
            Some(user_id) => MessageSender::User { user_id: user_id.0 },
            None => MessageSender::Chat { chat_id: poster.0 },
        };
        (user, sender)
    }

    /// The message `message` replies to, if it is in a history or was
    /// fetched, with the chat it is in.
    fn reply_original<'a>(
        &'a self,
        message: &HistoryMessage,
        reply: &MessageReplyTo,
    ) -> (ChatId, Option<&'a HistoryMessage>) {
        let target_chat = reply.target_chat(message.chat_id);
        let original = self
            .histories
            .get(&target_chat.0)
            .and_then(|history| history.messages.get(&reply.message_id().0))
            .or_else(|| self.thread_message(target_chat, reply.message_id()))
            .or(
                match self
                    .messages
                    .reply_targets
                    .get(&(message.chat_id.0, message.id.0))
                {
                    Some(ReplyTarget::Loaded(found)) => Some(found.as_ref()),
                    _ => None,
                },
            );
        (target_chat, original)
    }

    fn shown_threads_in(&self, chat_id: ChatId) -> impl Iterator<Item = &ThreadView> {
        self.views_shown()
            .filter_map(|view| view.thread)
            .filter(move |thread| thread.chat_id == chat_id)
    }

    /// `id` of `chat_id` in a shown comment / reply thread's loaded window:
    /// a thread's root and replies live there, not in the chat's history.
    fn thread_message(&self, chat_id: ChatId, id: MessageId) -> Option<&HistoryMessage> {
        self.shown_threads_in(chat_id)
            .find_map(|thread| thread.history.messages.get(&id.0))
    }

    /// Whether `id` of `chat_id` is a tombstone in a shown comment / reply
    /// thread's window (deleted while the thread was open).
    fn thread_tombstoned(&self, chat_id: ChatId, id: MessageId) -> bool {
        self.shown_threads_in(chat_id)
            .any(|thread| thread.history.is_tombstone(id))
    }

    /// The custom emoji repeated behind `message`'s reply strip:
    /// [`Self::reply_header`]'s `background_emoji` without building the rest.
    fn reply_background_emoji(&self, message: &HistoryMessage) -> Option<i64> {
        let reply = message.reply_to.as_ref()?;
        if reply.is_story() {
            return self.sender_background_emoji(Some(self.story_poster(reply.chat_id()).1));
        }
        match (self.reply_original(message, reply).1, &reply.origin()) {
            (Some(found), _) => self.sender_background_emoji(found.sender),
            (None, Some(origin)) => self.origin_background_emoji(origin),
            (None, None) => None,
        }
    }

    /// The strip of a reply to a story (tdesktop draws the poster's name
    /// over "Story" and the story's picture).
    fn story_reply_header(&self, reply: &MessageReplyTo) -> ReplyHeader {
        let poster = reply.chat_id();
        let (user, sender) = self.story_poster(poster);
        let (name, accent) = match user {
            Some(_) => self.sender_name_and_accent(Some(sender)),
            None => (
                self.chats.get(&poster.0).map(|chat| chat.title.clone()),
                self.sender_name_and_accent(Some(sender)).1,
            ),
        };
        let story = self.stories.stories.get(&(poster.0, reply.story_id()));
        let in_tray = self.stories.tray.get(&poster.0).is_some_and(|tray| {
            tray.stories
                .iter()
                .any(|info| info.story_id == reply.story_id())
        });
        ReplyHeader {
            target_chat: poster,
            target_id: MessageId(0),
            state: ReplyTargetView::Ready,
            name,
            accent,
            text: "Story".to_string(),
            entities: Vec::new(),
            is_quote: false,
            external_chat: None,
            thumb: story.map(story_thumb_candidates).unwrap_or_default(),
            clickable: in_tray,
            background_emoji: self.sender_background_emoji(Some(sender)),
            story: Some(reply.story_id()),
        }
    }

    pub fn origin_name_and_accent(&self, origin: &MessageOrigin) -> (Option<String>, Option<i32>) {
        match origin {
            MessageOrigin::User { user_id } => {
                self.sender_name_and_accent(Some(MessageSender::User { user_id: user_id.0 }))
            }
            MessageOrigin::HiddenUser { sender_name } => (
                (!sender_name.trim().is_empty()).then(|| sender_name.clone()),
                None,
            ),
            MessageOrigin::Chat { chat_id, .. } | MessageOrigin::Channel { chat_id, .. } => {
                self.sender_name_and_accent(Some(MessageSender::Chat { chat_id: chat_id.0 }))
            }
        }
    }

    /// The reply strip of `message`, or `None` when it replies to nothing.
    pub fn reply_header(&self, message: &HistoryMessage) -> Option<ReplyHeader> {
        let reply = message.reply_to.as_ref()?;
        if reply.is_story() {
            return Some(self.story_reply_header(reply));
        }
        let (target_chat, original) = self.reply_original(message, reply);
        let external = target_chat != message.chat_id;
        let fetched = self
            .messages
            .reply_targets
            .get(&(message.chat_id.0, message.id.0));
        let tombstoned = self
            .histories
            .get(&target_chat.0)
            .is_some_and(|history| history.is_tombstone(reply.message_id()))
            || self.thread_tombstoned(target_chat, reply.message_id());
        let (quote, quote_entities) = match reply.quote_text().as_deref() {
            Some(text) => {
                let (trimmed, entities) =
                    crate::text::quote::trim_with_entities(text, reply.quote_entities());
                if trimmed.is_empty() {
                    (None, Vec::new())
                } else {
                    (Some(trimmed), entities)
                }
            }
            None => (None, Vec::new()),
        };
        let original_preview = original.map(effective_preview);
        let preview = original_preview
            .clone()
            .or_else(|| reply.content_preview().clone());
        let (name, accent) = match (original, &reply.origin()) {
            (Some(found), _) => self.sender_name_and_accent(found.sender),
            (None, Some(origin)) => self.origin_name_and_accent(origin),
            (None, None) => (None, None),
        };
        let name = name.or_else(|| {
            original
                .filter(|found| found.is_outgoing)
                .map(|_| "You".to_string())
        });
        let state = if original.is_some() || preview.is_some() || quote.is_some() {
            ReplyTargetView::Ready
        } else if tombstoned || matches!(fetched, Some(ReplyTarget::Missing)) {
            ReplyTargetView::Deleted
        } else {
            ReplyTargetView::Loading
        };
        let text = match (state, quote) {
            (_, Some(quote)) => quote.to_string(),
            (ReplyTargetView::Ready, None) => preview.unwrap_or_default(),
            (ReplyTargetView::Loading, None) => "Loading…".to_string(),
            (ReplyTargetView::Deleted, None) => "Deleted message".to_string(),
        };
        let thumb = if quote.is_some() {
            Vec::new()
        } else if let Some(found) = original {
            thumb_candidates(effective_content(&found.content, found.ephemeral.as_ref()))
        } else {
            reply
                .content()
                .as_deref()
                .map(thumb_candidates)
                .unwrap_or_default()
        };
        let external_chat = external
            .then(|| {
                self.chats
                    .get(&target_chat.0)
                    .map(|chat| chat.title.clone())
            })
            .flatten();
        let clickable = state == ReplyTargetView::Ready
            && (!external || self.chats.contains_key(&target_chat.0));
        Some(ReplyHeader {
            target_chat,
            target_id: reply.message_id(),
            state,
            name,
            accent,
            text,
            entities: quote_entities,
            is_quote: quote.is_some(),
            external_chat,
            thumb,
            clickable,
            background_emoji: self.reply_background_emoji(message),
            story: None,
        })
    }

    /// The "Forwarded from" line of `message` (a real forward, or an
    /// imported message which tdesktop draws as a forward from the
    /// imported sender).
    pub fn forward_header(&self, message: &HistoryMessage) -> Option<ForwardHeader> {
        if let Some(info) = &message.forward_info {
            let (name, signature, accent, link) = match &info.origin {
                MessageOrigin::HiddenUser { sender_name } => (
                    Some(sender_name.trim().to_string()).filter(|name| !name.is_empty()),
                    None,
                    None,
                    ForwardLink::Hidden,
                ),
                MessageOrigin::User { user_id } => {
                    let (name, accent) = self.origin_name_and_accent(&info.origin);
                    (name, None, accent, ForwardLink::User(*user_id))
                }
                MessageOrigin::Chat {
                    chat_id,
                    author_signature,
                } => {
                    let (name, accent) = self.origin_name_and_accent(&info.origin);
                    (
                        name,
                        Some(author_signature.clone()).filter(|text| !text.is_empty()),
                        accent,
                        ForwardLink::Chat {
                            chat_id: *chat_id,
                            message_id: None,
                        },
                    )
                }
                MessageOrigin::Channel {
                    chat_id,
                    message_id,
                    author_signature,
                } => {
                    let (name, accent) = self.origin_name_and_accent(&info.origin);
                    (
                        name,
                        Some(author_signature.clone()).filter(|text| !text.is_empty()),
                        accent,
                        ForwardLink::Chat {
                            chat_id: *chat_id,
                            message_id: (message_id.0 != 0).then_some(*message_id),
                        },
                    )
                }
            };
            // An origin the chat list does not know falls back to the
            // channel signature; with nothing left the line reads
            // "Forwarded message" and leads nowhere.
            let (name, signature, link) = match name {
                Some(name) => (name, signature, link),
                None => (signature.unwrap_or_default(), None, ForwardLink::None),
            };
            let link = if name.is_empty() {
                ForwardLink::None
            } else {
                link
            };
            return Some(ForwardHeader {
                name,
                signature,
                accent,
                link,
                original_date: info.date,
                imported: false,
            });
        }
        let import = message.extras.import_info.as_ref()?;
        Some(ForwardHeader {
            name: import.sender_name.clone(),
            signature: None,
            accent: None,
            link: ForwardLink::Imported,
            original_date: import.date,
            imported: true,
        })
    }

    /// `via @bot` for a message sent through an inline bot, when the bot's
    /// username is known.
    pub fn via_bot_label(&self, message: &HistoryMessage) -> Option<String> {
        let bot = message.extras.via_bot_user_id;
        if bot == 0 {
            return None;
        }
        self.user(bot)
            .map(|user| user.username.clone())
            .filter(|username| !username.is_empty())
            .map(|username| format!("@{username}"))
    }

    /// Rows of the chats on screen (the main window's and each chat
    /// window's, with their loaded topics and comment / reply threads)
    /// whose replied-to message is neither loaded, known deleted nor
    /// already requested. A thread's replies to its root draw no strip, so
    /// they ask for nothing.
    pub fn reply_fetch_candidates(&self) -> Vec<(ChatId, MessageId)> {
        let shown = self.chats_shown();
        let mut wanted = Vec::new();
        let chat_rows = shown.iter().flat_map(|open| {
            self.histories
                .get(&open.0)
                .into_iter()
                .flat_map(|history| history.messages.values())
                .chain(
                    self.threads
                        .topic_histories
                        .iter()
                        .filter(move |((chat, _), _)| *chat == open.0)
                        .flat_map(|(_, topic)| topic.messages.values()),
                )
        });
        let thread_rows = self
            .views_shown()
            .filter_map(|view| view.thread)
            .flat_map(|thread| {
                thread
                    .history
                    .messages
                    .values()
                    .filter(move |message| !thread.hides_reply(message))
            });
        let rows = chat_rows.chain(thread_rows);
        for message in rows {
            if message.id.0 <= 0 || message.pending() {
                continue;
            }
            let Some(reply) = &message.reply_to else {
                continue;
            };
            if reply.is_story() {
                continue;
            }
            match self
                .messages
                .reply_targets
                .get(&(message.chat_id.0, message.id.0))
            {
                None => {}
                Some(ReplyTarget::Retry { until, .. })
                    if crate::clock::Instant::now() >= *until => {}
                Some(_) => continue,
            }
            let target_chat = reply.target_chat(message.chat_id);
            let known = self.histories.get(&target_chat.0).is_some_and(|history| {
                history.contains(reply.message_id()) || history.is_tombstone(reply.message_id())
            }) || self
                .thread_message(target_chat, reply.message_id())
                .is_some()
                || self.thread_tombstoned(target_chat, reply.message_id());
            if known || (target_chat != message.chat_id && reply.content_preview().is_some()) {
                continue;
            }
            // A row in both its chat's history and a thread is asked once.
            if wanted.contains(&(message.chat_id, message.id)) {
                continue;
            }
            // A quote carries its own text; the original is only needed for
            // the sender name, which is worth one request too.
            wanted.push((message.chat_id, message.id));
            if wanted.len() >= REPLY_FETCH_BATCH {
                break;
            }
        }
        wanted
    }

    /// Whether the row `(chat_id, message_id)` waits for exactly `request`:
    /// an older ask's answer or error (the row was asked again after a
    /// failure), or one for a row pruned meanwhile, finds another stage.
    fn reply_waits_for(&self, request: RequestId, chat_id: ChatId, message_id: MessageId) -> bool {
        matches!(
            self.messages.reply_targets.get(&(chat_id.0, message_id.0)),
            Some(ReplyTarget::Loading { request: asked, .. }) if *asked == request
        )
    }

    /// `getRepliedMessage` answer of `request`: keep the message beside the
    /// history (it never enters the loaded window). Only the ask the row
    /// waits for counts.
    pub(crate) fn accept_replied_message(
        &mut self,
        request: RequestId,
        chat_id: ChatId,
        message_id: MessageId,
        message: ParsedMessage,
    ) {
        if !self.reply_waits_for(request, chat_id, message_id) {
            return;
        }
        self.remember_files(&message.files);
        self.messages.reply_targets.insert(
            (chat_id.0, message_id.0),
            ReplyTarget::Loaded(Box::new(history_message(message, false))),
        );
    }

    /// `getRepliedMessage` for the row `(chat_id, message_id)`: the request
    /// is registered and the row marked loading in one step, so the two
    /// never disagree. The caller sends it, and calls
    /// [`Self::cancel_reply_fetch`] when the send is refused.
    pub fn begin_reply_fetch(&mut self, chat_id: ChatId, message_id: MessageId) -> RequestId {
        let request = self.request(
            RequestPurpose::GetRepliedMessage {
                chat_id,
                message_id,
            },
            Some(chat_id),
        );
        let attempts = match self.messages.reply_targets.get(&(chat_id.0, message_id.0)) {
            Some(ReplyTarget::Retry { attempts, .. }) => *attempts,
            _ => 0,
        };
        self.messages.reply_targets.insert(
            (chat_id.0, message_id.0),
            ReplyTarget::Loading { request, attempts },
        );
        request
    }

    /// The request of [`Self::begin_reply_fetch`] never left: the row is
    /// asked for again later.
    pub fn cancel_reply_fetch(&mut self, request: RequestId) {
        self.requests.take(request);
        // Back to where the ask started from: a retry waiting for its next
        // ask keeps its count, a first ask leaves no entry.
        let held: Vec<_> = self
            .messages
            .reply_targets
            .iter()
            .filter_map(|(key, target)| match target {
                ReplyTarget::Loading {
                    request: asked,
                    attempts,
                } if *asked == request => Some((*key, *attempts)),
                _ => None,
            })
            .collect();
        for (key, attempts) in held {
            if attempts == 0 {
                self.messages.reply_targets.remove(&key);
            } else {
                self.messages.reply_targets.insert(
                    key,
                    ReplyTarget::Retry {
                        until: crate::clock::Instant::now(),
                        attempts,
                    },
                );
            }
        }
    }

    /// Keep at most [`MAX_REPLY_TARGETS_OUTSIDE_WINDOW`] of `chat_id`'s
    /// reply targets outside its loaded windows (the main history, its
    /// topics and the open thread), nearest first.
    pub(crate) fn prune_reply_targets(&mut self, chat_id: ChatId) {
        let server = |messages: &HistoryMessages| {
            let mut ids = messages
                .values()
                .filter(|message| !message.pending() && !message.failed())
                .map(|message| message.id.0);
            let oldest = ids.next()?;
            Some((oldest, ids.next_back().unwrap_or(oldest)))
        };
        let main = self
            .histories
            .get(&chat_id.0)
            .map(|history| &history.messages);
        let topics = self.threads.topic_histories.iter();
        let topics = topics
            .filter(|((chat, _), _)| *chat == chat_id.0)
            .map(|(_, topic)| &topic.messages);
        // Every window's comment thread, not only the one in place.
        let thread = self.views_shown().filter_map(|view| view.thread);
        let thread = thread
            .filter(|thread| thread.chat_id == chat_id)
            .map(|thread| &thread.history.messages);
        let windows: Vec<&HistoryMessages> = main.into_iter().chain(topics).chain(thread).collect();
        let spans: Vec<(i64, i64)> = windows
            .iter()
            .filter_map(|messages| server(messages))
            .collect();
        if spans.is_empty() {
            return;
        }
        let distance = |id: i64| {
            spans
                .iter()
                .map(|&(oldest, newest)| oldest.saturating_sub(id).max(id.saturating_sub(newest)))
                .min()
                .unwrap_or(i64::MAX)
        };
        let mut outside: Vec<(i64, i64)> = self
            .messages
            .reply_targets
            .keys()
            .filter(|(chat, id)| {
                *chat == chat_id.0 && !windows.iter().any(|window| window.contains_key(id))
            })
            .map(|&(_, id)| (distance(id), id))
            .filter(|&(distance, _)| distance > 0)
            .collect();
        if outside.len() <= MAX_REPLY_TARGETS_OUTSIDE_WINDOW {
            return;
        }
        outside.sort_unstable();
        for (_, id) in outside.split_off(MAX_REPLY_TARGETS_OUTSIDE_WINDOW) {
            self.messages.reply_targets.remove(&(chat_id.0, id));
        }
    }

    /// `getRepliedMessage` of `request` failed with `code`. Only a not-found
    /// or invalid answer means the original is gone; any other error is
    /// asked for again after a wait, and the strip keeps loading meanwhile.
    /// Only the ask the row waits for counts: an older ask's late error
    /// neither bumps the attempts nor flips the row to Missing.
    pub(crate) fn reject_replied_message(
        &mut self,
        request: RequestId,
        chat_id: ChatId,
        message_id: MessageId,
        code: i32,
        now: crate::clock::Instant,
    ) {
        let Some(ReplyTarget::Loading { attempts, .. }) =
            self.messages.reply_targets.get(&(chat_id.0, message_id.0))
        else {
            return;
        };
        if !self.reply_waits_for(request, chat_id, message_id) {
            return;
        }
        let attempts = attempts.saturating_add(1);
        let target = if matches!(code, 400 | 404) || attempts >= MAX_REPLY_ATTEMPTS {
            ReplyTarget::Missing
        } else {
            ReplyTarget::Retry {
                until: now.checked_add(REPLY_RETRY_WAIT).unwrap_or(now),
                attempts,
            }
        };
        self.messages
            .reply_targets
            .insert((chat_id.0, message_id.0), target);
    }

    /// Whether a shown chat's row replies to `message_id` of `chat_id`, a
    /// chat other than its own: a change to that message changes the strip.
    pub fn shows_cross_chat_reply_to(&self, chat_id: ChatId, message_id: MessageId) -> bool {
        self.chats_shown().iter().any(|shown| {
            *shown != chat_id
                && self
                    .histories
                    .get(&shown.0)
                    .is_some_and(|history| history.messages.replies_to(chat_id.0, message_id.0))
        })
    }

    /// Thumbnails of fetched reply targets and other-chat replies that the
    /// bubble strips draw.
    pub(crate) fn reply_thumb_file_ids(&self) -> Vec<FileId> {
        let mut ids = Vec::new();
        for target in self.messages.reply_targets.values() {
            if let ReplyTarget::Loaded(found) = target {
                ids.extend(thumb_candidates(effective_content(
                    &found.content,
                    found.ephemeral.as_ref(),
                )));
            }
        }
        if let Some(history) = self
            .open_chat_id()
            .and_then(|chat| self.histories.get(&chat.0))
        {
            for message in history.messages.values() {
                if let Some(content) = message
                    .reply_to
                    .as_ref()
                    .and_then(|reply| reply.content().as_deref())
                {
                    ids.extend(thumb_candidates(content));
                }
                // An other-chat original loaded in its own chat's history.
                if let Some(reply) = message.reply_to.as_ref()
                    && let (target_chat, Some(found)) = self.reply_original(message, reply)
                    && target_chat != message.chat_id
                {
                    ids.extend(thumb_candidates(effective_content(
                        &found.content,
                        found.ephemeral.as_ref(),
                    )));
                }
                if let Some(story) = message
                    .reply_to
                    .as_ref()
                    .filter(|reply| reply.is_story())
                    .and_then(|reply| {
                        self.stories
                            .stories
                            .get(&(reply.chat_id().0, reply.story_id()))
                    })
                {
                    ids.extend(story_thumb_candidates(story));
                }
            }
        }
        ids.extend(self.message_story_thumb_ids());
        ids
    }

    /// Stories the shown chats' rows reply to that are not cached yet, for
    /// `getStory` (the strip's picture comes from them). One known to be
    /// gone, or waiting out a failure at `now`, is left out.
    pub fn reply_story_candidates(&self, now: crate::clock::Instant) -> Vec<(ChatId, i32)> {
        let mut wanted: Vec<(ChatId, i32)> = self
            .chats_shown()
            .iter()
            .filter_map(|chat| self.histories.get(&chat.0))
            .flat_map(|history| history.messages.values())
            .filter_map(|message| message.reply_to.as_ref())
            .filter(|reply| reply.is_story() && reply.chat_id().0 != 0)
            .map(|reply| (reply.chat_id(), reply.story_id()))
            .filter(|(chat, story)| {
                !self.stories.stories.contains_key(&(chat.0, *story))
                    && !self.stories.story_fetch.is_asked((chat.0, *story))
            })
            .collect();
        wanted.extend(self.message_story_candidates());
        wanted.retain(|(chat, story)| {
            let key = (chat.0, *story);
            !self.stories.story_fetch.is_gone(key) && !self.stories.story_fetch_waiting(key, now)
        });
        wanted.sort_by_key(|(chat, story)| (chat.0, *story));
        wanted.dedup();
        wanted.truncate(REPLY_FETCH_BATCH);
        wanted
    }

    /// Custom emoji behind the reply strips of every message on screen: the
    /// main window's chat, each chat window's, and their threads.
    pub fn reply_background_emoji_ids(&self) -> Vec<i64> {
        self.shown_messages()
            .filter_map(|message| self.reply_background_emoji(message))
            .collect()
    }
}

/// Hover text of a bubble's time (tdesktop `Element::dateTooltipText`):
/// the send date, then `Edited:` and, for forwards, `Original:` dates.
/// Imported messages open with the imported-message warning.
pub fn footer_tooltip(
    message: &HistoryMessage,
    format_date: impl Fn(i64) -> String,
) -> Option<String> {
    if message.date <= 0 {
        return None;
    }
    let mut text = format_date(i64::from(message.date));
    if message.extras.edit_date > 0 {
        text.push_str(&format!(
            "\nEdited: {}",
            format_date(i64::from(message.extras.edit_date))
        ));
    }
    let original = message
        .forward_info
        .as_ref()
        .map(|info| info.date)
        .or(message.extras.import_info.as_ref().map(|info| info.date))
        .filter(|date| *date > 0);
    if let Some(original) = original {
        text.push_str(&format!("\nOriginal: {}", format_date(i64::from(original))));
    }
    if message.extras.import_info.is_some() {
        text = format!("This message was imported from another app. It may not be real.\n\n{text}");
    }
    Some(text)
}
