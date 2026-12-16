//! Payload handlers: inline queries, polls, call ids.
use super::*;

impl Session {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_inline_query_results(
        &mut self,
        page: InlineQueryResultsPage,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        if let Some(pending) = pending
            && pending.purpose
                == RequestPurpose::Media(MediaPurpose::LocationPicker(
                    crate::location_picker::LocationPickerPurpose::SearchVenues,
                ))
        {
            self.location.venues_answered(pending.id, page.venues);
            return;
        }
        if let Some(pending) = pending
            && pending.purpose
                == RequestPurpose::Media(MediaPurpose::LocationPicker(
                    crate::location_picker::LocationPickerPurpose::Weather,
                ))
        {
            let first = page
                .results
                .first()
                .map(|result| (result.title.as_str(), result.description.as_str()));
            let now = crate::clock::SystemTime::now()
                .duration_since(crate::clock::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs() as i64);
            self.location.weather_answered(pending.id, first, now);
            return;
        }
        if let Some(RequestPurpose::Bots(BotsPurpose::GetInlineQueryResults {
            first_page, ..
        })) = pending.map(|p| p.purpose)
        {
            // Only the request the slot waits for settles it: the first page
            // under `Loading`, a next page under `Loaded.more`.
            let asked = pending.map(|p| p.id);
            let waits = match (first_page, self.bots.inline_query.as_ref()) {
                (
                    true,
                    Some(InlineQuerySlot {
                        fetch: InlineQueryFetch::Loading { request },
                        ..
                    }),
                ) => Some(*request) == asked,
                (
                    false,
                    Some(InlineQuerySlot {
                        fetch:
                            InlineQueryFetch::Loaded {
                                more: InlineMore::Asking { request },
                                ..
                            },
                        ..
                    }),
                ) => Some(*request) == asked,
                _ => false,
            };
            if waits {
                // The grid shows these images; the download pass finds
                // them through the stored results.
                self.remember_files(&page.files);
                let fetch = match (first_page, &self.bots.inline_query) {
                    (
                        false,
                        Some(InlineQuerySlot {
                            fetch:
                                InlineQueryFetch::Loaded {
                                    results: old,
                                    button: old_button,
                                    ..
                                },
                            ..
                        }),
                    ) => {
                        let mut results = old.clone();
                        let before = results.len();
                        super::paging::append_new_by_id(&mut results, page.results, |r| {
                            r.id.clone()
                        });
                        // tdesktop: a page that adds nothing ends the list.
                        let next_offset = if results.len() == before {
                            String::new()
                        } else {
                            page.next_offset
                        };
                        InlineQueryFetch::Loaded {
                            inline_query_id: page.inline_query_id,
                            button: page.button.or_else(|| old_button.clone()),
                            results,
                            next_offset,
                            more: InlineMore::Idle,
                        }
                    }
                    _ => InlineQueryFetch::Loaded {
                        inline_query_id: page.inline_query_id,
                        button: page.button,
                        next_offset: if page.results.is_empty() {
                            String::new()
                        } else {
                            page.next_offset
                        },
                        results: page.results,
                        more: InlineMore::Idle,
                    },
                };
                if let Some(slot) = self.bots.inline_query.as_mut() {
                    slot.fetch = fetch;
                }
            }
        } else if let Some(RequestPurpose::Stickers(StickersPurpose::GetGifSearchResults {
            first_page,
            ..
        })) = pending.map(|p| p.purpose)
        {
            // Slice S9: GIF-panel search — the
            // `inlineQueryResultAnimation` entries land in `GifPanel`,
            // never the composer's `inline_query` slot. First page
            // replaces; later pages append (deduped); `next_offset`
            // pages the bot's result list.
            self.remember_files(&page.files);
            self.accept_gif_search_results(
                pending.map(|p| p.id),
                page.animations,
                page.next_offset,
                first_page,
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_poll_voters(
        &mut self,
        total_count: i32,
        voters: Vec<MessageSender>,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        if let Some(RequestPurpose::Messages(MessagesPurpose::GetPollVoters {
            chat_id,
            message_id,
            option_id,
            offset,
        })) = pending.map(|p| p.purpose)
        {
            let key = (chat_id.0, message_id.0, option_id);
            let page_len = voters.len();
            // Only the page the entry waits for: the first page by its
            // `Loading` request, a later one by the `more` request, and
            // none once an update of the poll dropped the entry.
            let asked = pending.map(|p| p.id);
            let merged = match (offset, self.messages.poll_voters.get(&key)) {
                (0, Some(PollVotersFetch::Loading(id))) if Some(*id) == asked => voters,
                (
                    1..,
                    Some(PollVotersFetch::Loaded {
                        voters: old,
                        more: VotersMore::Asking(id),
                        ..
                    }),
                ) if Some(*id) == asked => {
                    let mut merged = old.clone();
                    for voter in voters {
                        if !merged.contains(&voter) {
                            merged.push(voter);
                        }
                    }
                    merged
                }
                _ => return,
            };
            // B4: a short page is the honest exhaustion signal —
            // `total_count` is approximate per the schema, so on a
            // short page (limit is 50, schema line 12941) clamp it
            // to what we actually hold; the UI hides "Load more"
            // when `voters.len() >= total_count`.
            let total_count = if page_len < 50 {
                merged.len() as i32
            } else {
                total_count
            };
            self.messages.poll_voters.insert(
                key,
                PollVotersFetch::Loaded {
                    voters: merged,
                    total_count,
                    more: VotersMore::Ready,
                },
            );
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_call_id(
        &mut self,
        id: i32,
        pending: Option<&PendingRequest>,
        _extra: Option<RequestId>,
        _seq: u64,
    ) {
        if let Some(pending) = pending
            && let RequestPurpose::Calls(CallsPurpose::CreateCall { is_video }) = pending.purpose
            && self.calls.active_call.is_some()
        {
            // Another call (an incoming one that arrived meanwhile) took the
            // slot: the created call has no owner here, so it is discarded.
            self.calls.created_call_discards.push((id, is_video));
            // Its updates are no one's either: the end of the call the user
            // placed must not show as a missed call.
            self.remember_busy_declined(id);
        } else if let Some(pending) = pending
            && let RequestPurpose::Calls(CallsPurpose::CreateCall { is_video }) = pending.purpose
            && let Some(user_id) = pending.user_id()
        {
            self.calls.active_call = Some(ActiveCall {
                id,
                user_id,
                is_outgoing: true,
                // Phase C1b: the `callId` answer carries no
                // `is_video` (schema 1.8.67, :7034), so it is
                // derived from the `createCall` request args
                // stashed in the request purpose.
                is_video,
                muted: false,
                video: if is_video {
                    crate::state::LocalVideo::Camera
                } else {
                    crate::state::LocalVideo::Off
                },
                remote_video: RemoteVideoState::Inactive,
                remote_screen: RemoteVideoState::Inactive,
                remote_audio_muted: false,
                remote_battery_low: false,
                signal_bars: None,
                media_note: None,
                progress: crate::state::CallProgress::Signaling(CallState::Pending {
                    is_created: true,
                    is_received: false,
                }),
                action: CallAction::Idle,
                started_at: Instant::now(),
                transport: CallTransport::default(),
                signaling_queue: Vec::new(),
                signaling_dropped: 0,
            });
            self.calls.summary = None;
            self.calls.error = None;
        }
    }
}
