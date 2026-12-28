//! Applies TDLib updates and answers for global and in-chat search, top chats and date jumps.
use crate::state::*;
use crate::telegram::envelope::SearchPayload;

impl Session {
    /// Applies one search payload; called by
    /// [`Session::apply_payload`].
    pub(crate) fn apply_search_payload(
        &mut self,
        payload: SearchPayload,
        pending: Option<&PendingRequest>,
        extra: Option<RequestId>,
        seq: u64,
    ) {
        match payload {
            SearchPayload::FoundMessages {
                total_count,
                messages,
                next_offset,
            } => {
                if self.search.search.awaits(pending)
                    && matches!(
                        pending.map(|p| p.purpose),
                        Some(
                            RequestPurpose::SearchMessages
                                | RequestPurpose::SearchPublicMessagesByTag
                        )
                    )
                {
                    for message in &messages {
                        self.remember_message_files(&message.files);
                    }
                    let hits = messages.iter().map(SearchMessageHit::from_parsed).collect();
                    self.search
                        .search
                        .set_first_page_offset(next_offset.clone());
                    self.search.search.accept_messages(hits, false);
                } else if self.search.search.awaits(pending)
                    && pending.map(|p| p.purpose) == Some(RequestPurpose::SearchMessagesMore)
                {
                    for message in &messages {
                        self.remember_message_files(&message.files);
                    }
                    let hits = messages.iter().map(SearchMessageHit::from_parsed).collect();
                    self.search.search.append_page(hits, next_offset.clone());
                }
                // Phase C2i: `searchCallMessages` pages for the
                // Recent-calls tab. `searchCallMessages` returns call and
                // group-call messages newest-first; the rows render both.
                // Only the page the list waits for: one asked before a
                // reopen or a "Clear all" is dropped.
                if let Some(pending) = pending
                    && pending.purpose == RequestPurpose::SearchCallMessages
                {
                    for message in &messages {
                        self.remember_message_files(&message.files);
                    }
                    self.calls.recent_calls.page_answered(
                        pending.id,
                        crate::state::CallPage::new(messages, next_offset),
                    );
                } else if self.search.chat_search.waits_for_search(pending)
                    && pending.map(|p| p.purpose) == Some(RequestPurpose::SearchSecretMessages)
                {
                    for message in &messages {
                        self.remember_message_files(&message.files);
                    }
                    let hits = messages.iter().map(SearchMessageHit::from_parsed).collect();
                    self.search.chat_search.accept_secret_hits(
                        hits,
                        total_count,
                        next_offset,
                        false,
                    );
                } else if let Some(pending) = pending
                    && self.search.chat_search.waits_for_more(Some(pending))
                    && pending.purpose == RequestPurpose::SearchSecretMessagesMore
                {
                    for message in &messages {
                        self.remember_message_files(&message.files);
                    }
                    let hits = messages.iter().map(SearchMessageHit::from_parsed).collect();
                    self.search.chat_search.append_secret_hits(
                        pending.id,
                        hits,
                        total_count,
                        next_offset,
                    );
                }
            }
            // `searchPublicPosts` answer: posts of public channels; an
            // exhausted free quota is flagged, never paid for.
            SearchPayload::FoundPublicPosts {
                messages,
                next_offset,
                are_limits_exceeded,
            } => {
                if self.search.search.awaits(pending)
                    && pending.map(|p| p.purpose) == Some(RequestPurpose::SearchPublicPosts)
                {
                    for message in &messages {
                        self.remember_message_files(&message.files);
                    }
                    let hits = messages.iter().map(SearchMessageHit::from_parsed).collect();
                    self.search.search.set_first_page_offset(next_offset);
                    self.search.search.accept_messages(hits, false);
                    self.search.search.note_public_limits(are_limits_exceeded);
                } else if self.search.search.awaits(pending)
                    && pending.map(|p| p.purpose) == Some(RequestPurpose::SearchPublicPostsMore)
                {
                    for message in &messages {
                        self.remember_message_files(&message.files);
                    }
                    let hits = messages.iter().map(SearchMessageHit::from_parsed).collect();
                    self.search.search.append_page(hits, next_offset);
                    self.search.search.note_public_limits(are_limits_exceeded);
                }
            }
            SearchPayload::PublicPostLimits {
                daily_free,
                remaining_free,
                next_free_in,
                star_count,
                current_query_free,
            } => {
                // Only the quota of the query on screen: an answer of an
                // older query would price and label this one wrongly.
                if self.search.search.awaits(pending)
                    && pending.map(|p| p.purpose) == Some(RequestPurpose::GetPublicPostSearchLimits)
                {
                    self.search.search.tabs.limits.answered(
                        pending.map(|p| p.id),
                        PublicPostLimits {
                            daily_free,
                            remaining_free,
                            next_free_in,
                            star_count,
                            current_query_free,
                        },
                    );
                }
            }
            SearchPayload::MessageCalendar { days, .. } => {
                self.apply_message_calendar(days, pending);
            }
            SearchPayload::FoundChatMessages {
                messages,
                total_count,
                next_from_message_id,
            } => self.apply_found_chat_messages(
                messages,
                total_count,
                next_from_message_id,
                pending,
                extra,
                seq,
            ),
        }
    }
}
