//! Connect driver: polls.
use super::*;
use crate::composer::SendOptions;
use crate::ids::{ChatId, MessageId, RequestId};
use crate::poll::{PollDraft, can_stop_poll, poll_answer_for_tap};
use crate::state::MessagesPurpose;
use crate::state::{PollVotersFetch, RequestPurpose, RequestRollback, VotersMore};
use crate::telegram::envelope::MessageContent;
use crate::telegram::requests::{
    PollSend, PollTypeSend, SendReply, get_poll_voters, message_send_options, send_poll,
    set_poll_answer, stop_poll as stop_poll_request,
};

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase 4.2: `setPollAnswer` for a poll-row tap. Guards mirror the other
    /// send methods: chats path active, supported chat, real non-pending
    /// message whose content is a votable `messagePoll`. The tap resolves to
    /// the full answer set via `poll_answer_for_tap` (tdesktop-style
    /// toggle/retract semantics); `None` there means no-op (closed poll,
    /// unchanged answer) and no request goes out. On send, the chosen marks
    /// flip locally right away; the server's `updatePoll` corrects the
    /// counts/percentages in place.
    pub fn send_poll_answer(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_index: usize,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        // The row may live only in a forum topic or a comment thread.
        let mut poll = self
            .session
            .loaded_message(chat_id, message_id)
            .filter(|message| !message.pending() && message.id.0 > 0)
            .and_then(|message| match &message.content {
                MessageContent::Poll(poll) => Some(poll.poll.clone()),
                _ => None,
            })
            .ok_or(ConnectSendError::InvalidRequest)?;
        // Rapid taps on a multiple-answer poll: the marks on screen may be
        // an older answer's (an `updatePoll` landed in between), so build
        // on the newest answer still in flight, or the first choice goes.
        if let Some(shown) = self
            .session
            .requests
            .poll_vote_in_flight(chat_id, message_id)
        {
            for (option, mark) in poll.options.iter_mut().zip(shown) {
                option.is_chosen = *mark;
            }
        }
        if !poll.can_vote() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let option_ids =
            poll_answer_for_tap(&poll, option_index).ok_or(ConnectSendError::InvalidRequest)?;
        self.send_poll_option_ids(chat_id, message_id, option_ids)
    }

    /// A tap on the option with this id: the index is looked up in the poll
    /// as it is now, so an option added or moved after the row was drawn
    /// cannot send the vote to a neighbour.
    pub fn send_poll_answer_for_option(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_id: &str,
    ) -> Result<RequestId, ConnectSendError> {
        let index = self
            .session
            .loaded_message(chat_id, message_id)
            .and_then(|message| match &message.content {
                MessageContent::Poll(poll) => {
                    poll.poll.options.iter().position(|o| o.id == option_id)
                }
                _ => None,
            })
            .ok_or(ConnectSendError::InvalidRequest)?;
        self.send_poll_answer(chat_id, message_id, index)
    }

    /// The menu's "Retract vote": `setPollAnswer` with no options, only
    /// when `poll::can_retract_vote` allows it (open, not a quiz, revoting
    /// on, a vote exists).
    pub fn retract_poll_vote(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let retractable = self
            .session
            .loaded_message(chat_id, message_id)
            .filter(|message| !message.pending() && message.id.0 > 0)
            .is_some_and(|message| match &message.content {
                MessageContent::Poll(poll) => crate::poll::can_retract_vote(&poll.poll),
                _ => false,
            });
        if !retractable {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.send_poll_option_ids(chat_id, message_id, Vec::new())
    }

    fn send_poll_option_ids(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_ids: Vec<i32>,
    ) -> Result<RequestId, ConnectSendError> {
        // Capture the previous chosen marks: the optimistic flip below is
        // rolled back if the send fails (the server's `updatePoll` corrects
        // counts/percentages in place on success).
        // Every copy of the row flips (the chat's history, a forum topic,
        // a comment thread, in any window).
        let previous: Vec<bool> = self
            .session
            .loaded_message(chat_id, message_id)
            .and_then(|message| match &message.content {
                MessageContent::Poll(poll) => {
                    Some(poll.poll.options.iter().map(|o| o.is_chosen).collect())
                }
                _ => None,
            })
            .unwrap_or_default();
        let chosen: std::collections::HashSet<i32> = option_ids.iter().copied().collect();
        let shown: Vec<bool> = (0..previous.len())
            .map(|index| chosen.contains(&(index as i32)))
            .collect();
        self.session
            .set_poll_marks(chat_id, message_id, &shown, None);
        let extra = self
            .session
            .request(RequestPurpose::SetPollAnswer, Some(chat_id));
        let json = set_poll_answer(extra, chat_id, message_id, &option_ids);
        match self.sender.send_json(&json) {
            Ok(()) => {
                // A refusal (a poll closed meanwhile, which brings no
                // `updatePoll`) restores the marks (`restore_optimistic`).
                if let Some(pending) = self.session.requests.pending_mut(extra) {
                    pending.rollback = Some(RequestRollback::PollVote {
                        chat_id: chat_id.0,
                        message_id: message_id.0,
                        previous: previous.clone(),
                        shown,
                    });
                }
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                // The vote never left the client: restore the previous marks.
                self.session
                    .set_poll_marks(chat_id, message_id, &previous, Some(&shown));
                Err(err)
            }
        }
    }

    /// B4: one `getPollVoters` page (`schema/td_api.tl:12941`; page size 50,
    /// the schema max). Guards mirror `send_poll_answer` plus the
    /// `poll.can_get_voters` gate (schema line 12941). `option_index` is
    /// the 0-based option index. The answer lands in
    /// `Session::poll_voters` (first page replaces, later pages append).
    pub fn fetch_poll_voters(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_index: usize,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.fetch_poll_voters_page(chat_id, message_id, option_index, 0)
    }

    /// Frame upkeep: the poll changed, which made the list `Stale`; ask for
    /// it again. A request that goes out turns the stage into `Loading`, and
    /// one that cannot go turns it into `Failed`, so a stale list is asked
    /// once. A `getPollVoters` for it still out sends nothing and leaves it
    /// `Stale` for a later frame. Whether a request went out.
    pub fn refresh_stale_poll_voters(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_index: usize,
    ) -> bool {
        let key = (chat_id.0, message_id.0, option_index as i32);
        matches!(
            self.session.messages.poll_voters.get(&key),
            Some(PollVotersFetch::Stale)
        ) && matches!(
            self.fetch_poll_voters(chat_id, message_id, option_index),
            Ok(Some(_))
        )
    }

    /// B4: the next `getPollVoters` page — `offset` is the already-loaded
    /// count. No-op unless the cache holds a loaded page; exhaustion is
    /// handled in the reducer, which clamps `total_count` on a short
    /// page so the UI hides "Load more".
    pub fn load_more_poll_voters(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_index: usize,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let key = (chat_id.0, message_id.0, option_index as i32);
        let offset = match self.session.messages.poll_voters.get(&key) {
            Some(PollVotersFetch::Loaded { voters, .. }) => {
                i32::try_from(voters.len()).unwrap_or(i32::MAX)
            }
            _ => return Ok(None),
        };
        self.fetch_poll_voters_page(chat_id, message_id, option_index, offset)
    }

    /// B4: page size for `getPollVoters` (schema line 12941: limit ≤ 50).
    pub const POLL_VOTERS_PAGE_SIZE: i32 = 50;

    fn fetch_poll_voters_page(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_index: usize,
        offset: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let sent = self.send_poll_voters_page(chat_id, message_id, option_index, offset);
        // A refused ask of a stale list ends it as `Failed`, which the
        // dialog draws with a Retry; left `Stale`, it would ask every frame.
        let key = (chat_id.0, message_id.0, option_index as i32);
        if sent.is_err()
            && matches!(
                self.session.messages.poll_voters.get(&key),
                Some(PollVotersFetch::Stale)
            )
        {
            self.session.messages.poll_voters.insert(
                key,
                PollVotersFetch::Failed(crate::state::send_failed_line("Could not load voters")),
            );
        }
        sent
    }

    fn send_poll_voters_page(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        option_index: usize,
        offset: i32,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        // The row may live only in a forum topic or a comment thread.
        let poll = self
            .session
            .loaded_message(chat_id, message_id)
            .filter(|message| !message.pending() && message.id.0 > 0)
            .and_then(|message| match &message.content {
                MessageContent::Poll(poll) => Some(poll.poll.clone()),
                _ => None,
            })
            .ok_or(ConnectSendError::InvalidRequest)?;
        if !poll.can_get_voters || option_index >= poll.options.len() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let key = (chat_id.0, message_id.0, option_index as i32);
        if matches!(
            self.session.messages.poll_voters.get(&key),
            Some(PollVotersFetch::Loading(_))
        ) || self.session.requests.has_purpose_for_chat(
            RequestPurpose::Messages(MessagesPurpose::GetPollVoters {
                chat_id,
                message_id,
                option_id: option_index as i32,
                offset,
            }),
            chat_id,
        ) {
            return Ok(None);
        }
        // A "load more" must not clobber the loaded page while it flies.
        if offset > 0
            && !matches!(
                self.session.messages.poll_voters.get(&key),
                Some(PollVotersFetch::Loaded { .. })
            )
        {
            return Ok(None);
        }
        let extra = self.session.request(
            RequestPurpose::Messages(MessagesPurpose::GetPollVoters {
                chat_id,
                message_id,
                option_id: option_index as i32,
                offset,
            }),
            Some(chat_id),
        );
        if offset == 0 {
            self.session
                .messages
                .poll_voters
                .insert(key, PollVotersFetch::Loading(extra));
        } else if let Some(PollVotersFetch::Loaded { more, .. }) =
            self.session.messages.poll_voters.get_mut(&key)
        {
            *more = VotersMore::Asking(extra);
        }
        let json = get_poll_voters(
            extra,
            chat_id,
            message_id,
            option_index as i32,
            offset,
            Self::POLL_VOTERS_PAGE_SIZE,
        );
        match self.sender.send_json(&json) {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                match self.session.messages.poll_voters.get_mut(&key) {
                    Some(PollVotersFetch::Loading(id)) if *id == extra => {
                        self.session.messages.poll_voters.insert(
                            key,
                            PollVotersFetch::Failed(crate::state::send_failed_line(
                                "Could not load voters",
                            )),
                        );
                    }
                    Some(PollVotersFetch::Loaded { more, .. })
                        if *more == VotersMore::Asking(extra) =>
                    {
                        *more = VotersMore::Ready;
                    }
                    _ => {}
                }
                Err(err)
            }
        }
    }

    /// B4: stop a poll / quiz via `stopPoll` (schema 1.8.67, line 12953).
    /// Guards: chats path active, supported chat, the message is a live
    /// open poll. The UI confirms before calling; `can_be_edited`
    /// (schema line 12951) is the server gate and the UI only offers it
    /// on own polls (`poll::can_stop_poll`). Response is `ok`; the poll
    /// closes via `updatePoll`.
    pub fn stop_poll(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let supported = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.supported());
        if !supported {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_stop = self
            .session
            .loaded_message(chat_id, message_id)
            .filter(|message| !message.pending() && message.id.0 > 0)
            .and_then(|message| match &message.content {
                // F4: defense in depth — the UI menu already gates on
                // `can_stop_poll`, but the driver checks ownership too.
                MessageContent::Poll(poll) => Some(can_stop_poll(message.is_outgoing, &poll.poll)),
                _ => None,
            })
            .unwrap_or(false);
        if !can_stop {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::StopPoll, Some(chat_id));
        let json = stop_poll_request(extra, chat_id, message_id);
        match self.sender.send_json(&json) {
            Ok(()) => Ok(Some(extra)),
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }

    /// Phase 4.2: create a poll from the composer dialog via `sendMessage` +
    /// `inputMessagePoll` (TDLib 1.8.67). Guards: chats path active, chat can
    /// post (admin-gated channels, same as `send_snapshot`), valid draft
    /// (`PollDraft::validate`). Quiz drafts send `inputPollTypeQuiz`
    /// (schema line 488); quiz mode forces no revoting (Telegram X
    /// `CreatePollController` does the same on quiz toggle) and
    /// single-answer (Quill's own stricter choice; TGX allows
    /// multi-correct quizzes).
    pub fn send_poll_draft(
        &mut self,
        chat_id: ChatId,
        draft: &PollDraft,
        reply_to: Option<SendReply>,
        send_options: Option<&SendOptions>,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if draft.validate().is_some() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let can_post = self
            .session
            .chats
            .get(&chat_id.0)
            .is_some_and(|chat| chat.can_post() && self.session.chat_takes_polls(chat));
        if !can_post {
            return Err(ConnectSendError::InvalidRequest);
        }
        // Parity slice 4: never send into a closed forum topic (the
        // composer is hidden there; this guards a stale-snapshot race).
        if self.topic_send_is_closed(chat_id) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let question = draft.question.trim().to_string();
        let description = draft.description.trim().to_string();
        let options: Vec<String> = draft
            .usable_options()
            .into_iter()
            .map(str::to_string)
            .collect();
        let option_refs: Vec<&str> = options.iter().map(String::as_str).collect();
        let option_media: Vec<Option<crate::poll::PollOptionInput>> = draft
            .usable_option_media()
            .into_iter()
            .map(|media| media.cloned())
            .collect();
        let country_refs: Vec<&str> = draft.country_codes.iter().map(String::as_str).collect();
        let extra = self
            .session
            .request(RequestPurpose::SendMessage, Some(chat_id));
        // Parity slice 4: sends from a topic view address the open topic.
        let topic_id = self.send_topic(chat_id);
        // `validate()` above guarantees a marked option in quiz mode.
        let mut correct_option_ids: Vec<i32> = draft
            .quiz_correct()
            .iter()
            .map(|index| i32::try_from(*index).unwrap_or(0))
            .collect();
        correct_option_ids.sort_unstable();
        correct_option_ids.dedup();
        let json = send_poll(
            extra,
            chat_id,
            PollSend {
                question: &question,
                options: &option_refs,
                option_media: &option_media,
                description: &description,
                is_anonymous: draft.is_anonymous,
                allows_multiple_answers: draft.allows_multiple_answers,
                allows_revoting: draft.allows_revoting && !draft.is_quiz,
                shuffle_options: draft.shuffle_options,
                country_codes: &country_refs,
                poll_type: if draft.is_quiz {
                    PollTypeSend::Quiz {
                        correct_option_ids: &correct_option_ids,
                        explanation: draft.quiz_explanation.trim(),
                    }
                } else {
                    PollTypeSend::Regular
                },
                // B15: "Allow Adding Options" is a regular-poll flag.
                allow_adding_options: draft.allow_adding_options && !draft.is_quiz,
                hide_results_until_closes: draft.hide_results_until_closes,
                members_only: draft.members_only,
                deadline: draft.deadline,
                reply_to,
                topic_id,
            },
        );
        // The poll box's "Send silently" and "Schedule message".
        let json = match send_options {
            Some(send_options) => with_send_options(json, send_options),
            None => json,
        };
        let json = self.thread_routed(chat_id, json);
        match self.sender.send_json(&json) {
            Ok(()) => {
                let _ = self.cancel_outgoing_typing();
                Ok(extra)
            }
            Err(err) => {
                self.session.requests.take(extra);
                Err(err)
            }
        }
    }
}

/// `json` (a `sendMessage`) with `options` as its `messageSendOptions`.
fn with_send_options(json: String, options: &SendOptions) -> String {
    let Ok(mut request) = serde_json::from_str::<serde_json::Value>(&json) else {
        return json;
    };
    crate::json_access::set(&mut request, "options", message_send_options(options));
    request.to_string()
}
