//! story viewer overlay.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_row::initials_avatar;
use super::message_media::{file_is_downloading, story_viewer_display_path};
use super::message_text::rich_text_line;
use super::nested_click::SwallowPress;
use super::pressable::PressableDiv;
use super::search_ui::chat_search_jump_note;
use super::*;
use crate::ui::recording_leave::MoveTo;
use crate::ui::status_note::StatusNote;
use crate::ui::stories_state::{PanelKind, ViewerPanel};
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::{ChatId, FileId, MessageId};
use quill::lang::{keys, tr, tr_with};
use quill::local_path::sandboxed_display_path;
use quill::state::{StoryReportStage, event_log_relative_time};
use quill::story_viewer::{StoryViewer, StoryViewerItem, StoryViewerKind, collect_story_items};
use quill::telegram::envelope::{
    MessageSender, ParsedStory, StoryAreaKind, StoryAvailableReactionKind,
    StoryChosenExtraReaction, StoryOriginView,
};
use std::collections::HashMap;

impl QuillApp {
    /// Phase 9.2: the viewer story's freshest `ParsedStory` (reaction
    /// state and interaction counts arrive via `updateStory` without the
    /// viewer items being rebuilt).
    pub(super) fn current_story(&self) -> Option<ParsedStory> {
        let item = self.stories.viewer.current()?;
        self.session()
            .and_then(|session| {
                session
                    .stories
                    .stories
                    .get(&(item.chat_id.0, item.story_id))
            })
            .cloned()
    }

    /// Phase 9.2: quick-react — toggle the ❤ (`reactionTypeEmoji`,
    /// `schema/td_api.tl:2915`) reaction on the current story via
    /// `setStoryReaction` (`schema/td_api.tl:13809`). Removing sends
    /// `reaction_type: null`.
    pub(super) fn quick_react_story(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        // Telegram Desktop `Reactions::toggleLiked`: whatever was chosen
        // goes; with nothing chosen, the heart.
        let chosen = self.current_story().is_some_and(|story| {
            story.chosen_reaction_emoji().is_some() || story.chosen_reaction_extra().is_some()
        });
        let emoji = (!chosen).then_some("❤");
        // It flies once the request went out (in the demo, at once).
        let mut sent = self.live.is_none();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live
                    .driver
                    .set_story_reaction(item.chat_id, item.story_id, emoji)
                {
                    Ok(_) => {
                        sent = true;
                        if emoji.is_some() {
                            StatusNote::silent(tr(keys::Q_MEDIA_REACTED))
                        } else {
                            StatusNote::silent(tr(keys::Q_MEDIA_REACTION_REMOVED))
                        }
                    }
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_SET_STORY_REACTION)),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_SETSTORYREACTION_RUNS_WITH_LIVE,
            )));
        }
        if sent && emoji.is_some() {
            let heart = quill::state::ReactionChoice::Emoji("❤".to_string());
            self.start_story_flight(heart, None, cx);
        }
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.close(PanelKind::ReactionPicker);
        }
        cx.notify();
    }

    /// stories-live-play: the viewer Join button for a live story.
    /// The driver two-steps (`getGroupCall`, then the pump issues
    /// `joinLiveStory` once the tracker exists); failures surface as a
    /// status note instead of a silent no-op.
    pub(super) fn join_live_story_from_viewer(
        &mut self,
        chat_id: ChatId,
        story_id: i32,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let joined = live.driver.join_live_story(chat_id, story_id);
            match joined {
                Ok(request) => self
                    .stories
                    .live
                    .start_watching((chat_id, story_id), request),
                // A join already waiting on its request goes on; anything
                // else that was refused shows "Join live", not a spinner
                // (or a failed stream's Retry) nothing will end.
                Err(_) if self.stories.live.joining().is_none() => {
                    self.stories.live.refuse((chat_id, story_id));
                }
                Err(_) => {}
            }
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match joined {
                    Ok(_) => StatusNote::silent(tr(keys::Q_MEDIA_JOINING_LIVE_STORY)),
                    Err(err) => crate::ui::calls::join_error_note(
                        err,
                        keys::Q_MEDIA_COULD_NOT_JOIN_THE_LIVE,
                    ),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_LIVE_STORIES_JOIN_WITH,
            )));
        }
        cx.notify();
    }

    /// Phase 9.2: toggle the reaction picker above the viewer. The first
    /// open on a live connection fetches `getStoryAvailableReactions`
    /// (`schema/td_api.tl:13802`).
    pub(super) fn toggle_story_reaction_picker(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.toggle(PanelKind::ReactionPicker, ViewerPanel::ReactionPicker);
        }
        if self.stories.viewer_ui().is_open(PanelKind::ReactionPicker) {
            self.stories.reaction_fx.selector_opened();
            self.retry_reaction_art();
            if let Some(live) = self.live.as_mut() {
                if live.driver.session.stories.available_reactions.can_ask() {
                    match live.driver.get_story_available_reactions() {
                        Ok(_) => {}
                        Err(_) => self.set_note(StatusNote::error(tr(
                            keys::Q_MEDIA_COULD_NOT_LOAD_STORY_REACTIONS,
                        ))),
                    }
                }
            } else if self.demo_session.is_some() {
                self.set_note(StatusNote::silent(tr(
                    keys::Q_MEDIA_DEMO_STORY_REACTIONS_RUN_WITH,
                )));
            }
        }
        cx.notify();
    }

    /// Phase 9.2: set the current story's reaction to a picker emoji.
    pub(super) fn pick_story_reaction(
        &mut self,
        emoji: &str,
        from: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        let mut sent = self.live.is_none();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live
                    .driver
                    .set_story_reaction(item.chat_id, item.story_id, Some(emoji))
                {
                    Ok(_) => {
                        sent = true;
                        StatusNote::silent(tr_with(keys::Q_MEDIA_REACTED_2, &[("emoji", emoji)]))
                    }
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_SET_STORY_REACTION)),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_STORY_REACTIONS_RUN_WITH,
            )));
        }
        if sent {
            let choice = quill::state::ReactionChoice::Emoji(emoji.to_string());
            self.start_story_flight(choice, from, cx);
        }
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.close(PanelKind::ReactionPicker);
        }
        cx.notify();
    }

    /// Phase 9.2+: display path for a custom-emoji reaction sticker
    /// (thumbnail first, else static WEBP — `StickerContent`'s rule) —
    /// `None` while the file isn't downloaded.
    fn story_custom_emoji_path(&self, custom_emoji_id: i64) -> Option<std::path::PathBuf> {
        let session = self.session()?;
        let sticker = session
            .stories
            .custom_emoji_stickers
            .get(&custom_emoji_id)?;
        let file_id = sticker.display_file_id()?;
        let path = session.media.files.get(&file_id.0)?.usable_path()?;
        sandboxed_display_path(path, &self.media_display_roots())
    }

    /// Phase 9.2+: custom-emoji ids the viewer still needs stickers for —
    /// the picker's custom options plus the current story's chosen
    /// custom-emoji reaction. The viewer tick feeds these to the driver.
    pub(super) fn story_custom_emoji_fetch_ids(&self) -> Vec<i64> {
        let Some(session) = self.session() else {
            return Vec::new();
        };
        let mut ids: Vec<i64> = session
            .stories
            .available_reactions
            .items()
            .iter()
            .filter_map(|reaction| match reaction.kind {
                StoryAvailableReactionKind::CustomEmoji(id) => Some(id),
                _ => None,
            })
            .collect();
        if let Some(StoryChosenExtraReaction::CustomEmoji(id)) = self
            .current_story()
            .and_then(|story| story.chosen_reaction_extra())
        {
            ids.push(id);
        }
        ids
    }

    /// Phase 9.2+: set the current story's reaction to a picker custom
    /// emoji via `setStoryReaction` with `reactionTypeCustomEmoji`
    /// (`schema/td_api.tl:13809` — Premium-only, enforced server-side; a
    /// rejection surfaces as a failed request).
    pub(super) fn pick_story_custom_emoji_reaction(
        &mut self,
        custom_emoji_id: i64,
        from: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        let locked = self.session().is_some_and(|session| {
            !session.my_is_premium()
                && session.stories.available_reactions.items().iter().any(|one| {
                    one.needs_premium
                        && matches!(one.kind, StoryAvailableReactionKind::CustomEmoji(id) if id == custom_emoji_id)
                })
        });
        if locked {
            self.open_premium_at(quill::premium_hub::PremiumFeature::UniqueReactions, cx);
            return;
        }
        let mut sent = self.live.is_none();
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.set_story_custom_emoji_reaction(
                    item.chat_id,
                    item.story_id,
                    custom_emoji_id,
                ) {
                    Ok(_) => {
                        sent = true;
                        StatusNote::silent(tr(keys::Q_MEDIA_REACTED_3))
                    }
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_SET_STORY_REACTION)),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_STORY_REACTIONS_RUN_WITH,
            )));
        }
        if sent {
            let choice = quill::state::ReactionChoice::CustomEmoji(custom_emoji_id);
            self.start_story_flight(choice, from, cx);
        }
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.close(PanelKind::ReactionPicker);
        }
        cx.notify();
    }

    fn story_area_open_map(&mut self, url: &str, cx: &mut Context<Self>) {
        self.open_web_link(url, tr(keys::Q_MEDIA_COULD_NOT_OPEN_MAP), cx);
    }

    /// Phase 9.8: a story area tap — the action each `StoryAreaType`
    /// performs. The tap actions follow the official clients' documented
    /// behavior: Telegram X implements the story tray only, so no
    /// area-click handling exists there to copy (DECISIONS.md Phase
    /// 9.8). Reuses the existing viewer actions wherever one exists:
    /// OSM map for location/venue (same as `location_row` /
    /// `venue_row`), `setStoryReaction` for suggested reactions (same as
    /// the picker), the URL opener for links, chat-open + message jump
    /// for messages. Weather shows its info line; the gift shows its
    /// name (a full gift info view doesn't exist in the app yet —
    /// DECISIONS.md Phase 9.8).
    pub(super) fn story_area_click(&mut self, kind: &StoryAreaKind, cx: &mut Context<Self>) {
        match kind {
            StoryAreaKind::Location { location, .. } | StoryAreaKind::Venue { location, .. } => {
                self.story_area_open_map(&location.open_street_map_url(), cx);
            }
            StoryAreaKind::SuggestedReaction { emoji, .. } => {
                self.pick_story_reaction(emoji, None, cx);
            }
            StoryAreaKind::Link { url } => self.open_link(url, cx),
            StoryAreaKind::Message {
                chat_id,
                message_id,
            } => {
                self.story_area_open_message(ChatId(*chat_id), MessageId(*message_id), cx);
            }
            StoryAreaKind::Weather { temperature, emoji } => {
                self.set_note(StatusNote::silent(format!("{emoji} {temperature:.1}°C")));
                cx.notify();
            }
            StoryAreaKind::Gift { gift_name } => {
                self.set_note(StatusNote::silent(format!("🎁 {gift_name}")));
                cx.notify();
            }
            StoryAreaKind::Unsupported { type_name } => {
                self.set_note(StatusNote::silent(tr_with(
                    keys::Q_MEDIA_STORY_AREA_ISNT_SUPPORTED,
                    &[("type_name", &type_name.to_string())],
                )));
                cx.notify();
            }
        }
    }

    /// Phase 9.8: a `storyAreaTypeMessage` tap — close the viewer, open
    /// the target chat, and jump to the message (same jump pipeline as
    /// `jump_to_replied_message`).
    pub(super) fn story_area_open_message(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) {
        if self.hold_move(MoveTo::Chat(chat_id), cx, move |this, _, cx| {
            this.story_area_open_message(chat_id, message_id, cx)
        }) {
            return;
        }
        self.record_story_repost_message_view(chat_id, message_id);
        self.flush_newsfeed_view_metrics();
        self.close_story_viewer(cx);
        // A chat in a window of its own shows the message there.
        let open = super::chat_window::ChatOpen::new(chat_id).at(message_id);
        if self.route_chat_open(open, cx).is_none() {
            cx.notify();
            return;
        }
        self.flush_leaving_draft(cx);
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live
                    .driver
                    .select_chat(chat_id)
                    .and_then(|_| live.driver.jump_to_message_from_outside(message_id))
                {
                    Ok(_) => chat_search_jump_note(&live.driver.session),
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_OPEN_MESSAGE)),
                },
            );
        } else if let Some(session) = self.demo_session.as_mut() {
            session.open_chat(chat_id);
            session.begin_jump_from(message_id, quill::state::JumpOrigin::Outside);
            self.screen
                .connection
                .set_note_for(&self.screen.windows, chat_search_jump_note(session));
        }
        self.enter_chat_ui(chat_id, cx);
        // The composer shows the new chat's draft (next frame: no window here).
        self.request_draft_restore();
        cx.notify();
    }

    /// Phase 9.2: toggle the reply row in the viewer (`story.can_be_replied`
    /// gates the button).
    pub(super) fn toggle_story_reply(&mut self, cx: &mut Context<Self>) {
        if self.stories.viewer_ui().reply_open() {
            self.end_story_reply(cx);
        } else {
            if let Some(open) = self.stories.viewer_ui_mut() {
                open.open_reply();
            }
        }
        cx.notify();
    }

    /// Phase 9.2: send the reply row's text as a message to the story
    /// poster with `inputMessageReplyToStory` (`schema/td_api.tl:3099`).
    pub(super) fn send_story_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        let text = self.story_reply_markup(cx);
        if text.trim().is_empty() {
            return;
        }
        // Slow mode holds the text back as it does a sticker or a voice
        // note; the reply stays typed.
        if self.slow_mode_blocked(item.chat_id, cx) {
            return;
        }
        let sent = self.live.as_mut().map(|live| {
            live.driver
                .send_story_reply(item.chat_id, item.story_id, &text)
                .is_ok()
        });
        self.finish_story_reply_text(sent, window, cx);
    }

    /// The text reply's send was answered (`None`: no connection, a demo).
    /// The text is cleared and the row closed only once the reply went out:
    /// a refused send (the story is gone, no chat path) keeps what the user
    /// typed, to try again — as `finish_story_reply_media` does for media.
    pub(super) fn finish_story_reply_text(
        &mut self,
        sent: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match sent {
            Some(true) => {
                self.set_note(StatusNote::silent(tr(keys::Q_MEDIA_STORY_REPLY_SENT)));
                self.stories
                    .reply_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.end_story_reply(cx);
            }
            Some(false) => {
                self.set_note(StatusNote::error(tr(
                    keys::Q_MEDIA_COULD_NOT_SEND_STORY_REPLY,
                )));
            }
            None => {
                if self.demo_session.is_some() {
                    self.set_note(StatusNote::silent(tr(
                        keys::Q_MEDIA_DEMO_STORY_REPLIES_RUN_WITH,
                    )));
                }
            }
        }
        cx.notify();
    }

    /// Phase 9.2: delete the current story (`deleteStory`,
    /// `schema/td_api.tl:13754`; `story.can_be_deleted` gates the button).
    /// The deletion lands as `updateStoryDeleted`, which closes the viewer
    /// at render time.
    pub(super) fn delete_story_viewer(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live.driver.delete_story(item.chat_id, item.story_id) {
                    Ok(_) => StatusNote::silent(tr(keys::Q_MEDIA_DELETING_STORY)),
                    Err(_) => StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_DELETE_STORY)),
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_DELETESTORY_RUNS_WITH_LIVE,
            )));
        }
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.close(PanelKind::ReactionPicker);
        }
        self.end_story_reply(cx);
        cx.notify();
    }

    /// Phase 9.5: toggle the viewers panel on the current story
    /// (`getStoryInteractions`, `schema/td_api.tl:13819` — there is no
    /// `getStoryViewers` constructor). Opening fetches the first page;
    /// `Load more` pages with the previous `next_offset`.
    pub(super) fn toggle_story_viewers(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.toggle(PanelKind::Viewers, ViewerPanel::Viewers);
        }
        if self.stories.viewer_ui().is_open(PanelKind::Viewers) {
            // Phase 9.5 review: reset rows before the fresh page-1
            // fetch — `begin_story_viewers` keeps rows for the same
            // story, so reopening would otherwise duplicate them.
            if let Some(live) = self.live.as_mut() {
                live.driver.session.clear_story_viewers();
            }
            self.fetch_story_viewers(&item, "", cx);
        }
        cx.notify();
    }

    pub(super) fn fetch_story_viewers(
        &mut self,
        item: &StoryViewerItem,
        offset: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            live.driver
                .session
                .begin_story_viewers(item.chat_id.0, item.story_id);
            if live
                .driver
                .get_story_interactions(item.chat_id, item.story_id, offset)
                .is_err()
            {
                self.set_note(StatusNote::error(tr(
                    keys::Q_MEDIA_COULD_NOT_LOAD_STORY_VIEWERS,
                )));
            }
        } else if self.demo_session.is_some() {
            // Demo seeds the panel state directly (see the
            // `ReadyStoryViewers` demo); a live fetch says so honestly.
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_STORY_VIEWERS_RUN_WITH,
            )));
        }
        cx.notify();
    }

    /// Phase 9.5: fetch the next viewers page, or ask for the first one
    /// again when it failed (`next_offset` empty).
    pub(super) fn load_more_story_viewers(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        let offset = self
            .session()
            .and_then(|session| session.stories.viewers.as_ref())
            .map(|state| state.next_offset.clone())
            .unwrap_or_default();
        self.fetch_story_viewers(&item, &offset, cx);
    }

    /// Phase 9.5: resolve a viewers-list actor to a display name —
    /// cached user / chat names, falling back to the raw id (the panel
    /// never invents a name).
    pub(super) fn story_viewer_actor_name(&self, actor: &MessageSender) -> String {
        match actor {
            MessageSender::User { user_id } => self
                .session()
                .and_then(|session| session.users.get(user_id))
                .map(|user| user.display_name())
                .unwrap_or_else(|| {
                    tr_with(keys::Q_MEDIA_USER, &[("user_id", &user_id.to_string())])
                }),
            MessageSender::Chat { chat_id } => self
                .session()
                .and_then(|session| session.chats.get(chat_id))
                .map(|chat| chat.title.clone())
                .unwrap_or_else(|| {
                    tr_with(keys::Q_MEDIA_CHAT_2, &[("chat_id", &chat_id.to_string())])
                }),
        }
    }

    /// Phase 9.5: open the report flow on the current story — the
    /// initial `reportStory` (empty option id / text); the server's
    /// `ReportStoryResult` answers drive the picker and details steps.
    pub(super) fn toggle_story_report(&mut self, cx: &mut Context<Self>) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.toggle(PanelKind::Report, ViewerPanel::Report);
        }
        if self.stories.viewer_ui().is_open(PanelKind::Report) {
            self.send_story_report_step(&item, "", "", cx);
        } else {
            self.clear_terminal_story_report();
        }
        cx.notify();
    }

    /// Phase 9.5: drop a terminal (`Reported`/`Failed`) report flow when
    /// its panel closes, so reopening starts a fresh `reportStory`
    /// instead of silently re-sending the initial request. A failed
    /// flow still retries: reopening begins a new flow and re-sends the
    /// initial request.
    pub(super) fn clear_terminal_story_report(&mut self) {
        let terminal = self
            .session()
            .and_then(|session| session.stories.report.as_ref())
            .is_some_and(|flow| {
                matches!(
                    flow.stage,
                    StoryReportStage::Reported | StoryReportStage::Failed(_)
                )
            });
        if !terminal {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            live.driver.session.clear_story_report();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.clear_story_report();
        }
    }

    /// Close the panels that belong to one story (Report, viewers) and drop
    /// their session state, whatever stage the report flow reached.
    pub(super) fn close_story_item_panels(&mut self) {
        if let Some(open) = self.stories.viewer_ui_mut() {
            open.close(PanelKind::Report);
            open.close(PanelKind::Viewers);
        }
        let session = match self.live.as_mut() {
            Some(live) => Some(&mut live.driver.session),
            None => self.demo_session.as_deref_mut(),
        };
        if let Some(session) = session {
            session.clear_story_report();
            session.clear_story_viewers();
            // A failed edit's line was about the story it edited, and a
            // finished page op's about the story or page it acted on.
            session.stories.manage.clear_error();
            session.settle_story_page_op();
        }
    }

    pub(super) fn send_story_report_step(
        &mut self,
        item: &StoryViewerItem,
        option_id: &str,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            self.screen.connection.set_note_for(
                &self.screen.windows,
                match live
                    .driver
                    .report_story(item.chat_id, item.story_id, option_id, text)
                {
                    // The stage is entered once the request is out, with its
                    // id: only that answer moves the flow.
                    Ok(request) => {
                        let session = &mut live.driver.session;
                        let first = session
                            .stories
                            .report
                            .as_ref()
                            .is_none_or(|flow| !flow.is_for(item.chat_id.0, item.story_id));
                        if first {
                            session.begin_story_report(item.chat_id.0, item.story_id, request);
                        } else {
                            session.story_report_sending(item.chat_id.0, item.story_id, request);
                        }
                        StatusNote::silent(tr(keys::Q_MEDIA_REPORTING_STORY))
                    }
                    Err(_) => {
                        // Phase 9.5 review: the driver took the pending
                        // request back, so no answer will ever arrive —
                        // end the flow here instead of spinning forever.
                        live.driver.session.fail_story_report_send(
                            item.chat_id.0,
                            item.story_id,
                            tr(keys::Q_MEDIA_COULD_NOT_REPORT_STORY).to_string(),
                        );
                        StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_REPORT_STORY))
                    }
                },
            );
        } else if self.demo_session.is_some() {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_DEMO_STORY_REPORTS_RUN_WITH,
            )));
        }
        cx.notify();
    }

    /// Phase 9.5: the user picked a report reason — echo the option id
    /// back into `reportStory` with empty text.
    pub(super) fn pick_story_report_option(&mut self, option_id: &str, cx: &mut Context<Self>) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        self.send_story_report_step(&item, option_id, "", cx);
    }

    /// Phase 9.5: submit the details text (`reportStoryResultTextRequired`
    /// step); an optional step can be skipped with empty text.
    pub(super) fn send_story_report_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.stories.viewer.current().cloned() else {
            return;
        };
        let (option_id, is_optional) = self
            .session()
            .and_then(|session| session.stories.report.as_ref())
            .and_then(|flow| match &flow.stage {
                StoryReportStage::TextRequired {
                    option_id,
                    is_optional,
                } => Some((option_id.clone(), *is_optional)),
                _ => None,
            })
            .unwrap_or_default();
        if option_id.is_empty() && !is_optional {
            return;
        }
        let text = self.stories.report_text_input.read(cx).value().to_string();
        if text.trim().is_empty() && !is_optional {
            self.set_note(StatusNote::silent(tr(
                keys::Q_MEDIA_ADD_DETAILS_OR_CANCEL_THE,
            )));
            cx.notify();
            return;
        }
        self.send_story_report_step(&item, &option_id, text.trim(), cx);
        self.stories
            .report_text_input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub(super) fn story_stealth_entry(
        &self,
        item: &StoryViewerItem,
    ) -> Option<quill::story_stealth::StealthEntry> {
        let session = self.session()?;
        let is_user = matches!(
            session.chats.get(&item.chat_id.0).map(|chat| &chat.kind),
            Some(quill::telegram::envelope::ChatKind::Private { user_id })
                if session.my_user_id != Some(user_id.0)
        );
        (is_user && !item.is_live() && session.premium_possible()).then(|| {
            quill::story_stealth::StealthEntry::of(
                session.my_is_premium(),
                session.stories.stealth,
                now_unix_secs(),
            )
        })
    }

    /// Close the viewer itself: `closeStory` for the story it showed, no
    /// preloads, and no open still waiting for its story. Every close goes
    /// through here, so TDLib's calls stay paired. The story's own work
    /// ends with it (`leave_story_item`): a reply being recorded is
    /// cancelled, not left to be sent as a message to the open chat.
    pub(super) fn release_story_viewer(&mut self, cx: &mut Context<Self>) {
        if self.stories.viewer.is_open() {
            self.clear_story_fields(cx);
        }
        self.leave_story_item(cx);
        if let Some(item) = self.stories.viewer.current().cloned()
            && let Some(live) = self.live.as_mut()
        {
            let _ = live.driver.close_story(item.chat_id, item.story_id);
            let _ = live.driver.sync_story_preloads(&[], &[]);
        }
        self.stories.viewer.close();
        // The player and the clock belong to the open viewer: a close that
        // skips the rest of `close_story_viewer` (a deleted story, the
        // passcode lock) must not leave the clip playing.
        self.stories.playback.stop();
        self.stories.video = Default::default();
        // Everything the viewer had open over its story, as one value: a
        // close that skips the rest of `close_story_viewer` ends it too.
        self.stories.drop_viewer_ui();
        self.stories.reaction_fx.close();
    }

    /// Phase 9.1: close the story viewer; `closeStory` marks the current
    /// story as no longer being viewed. What the viewer had open (panels,
    /// editors, the pause, the notice) goes with it in
    /// `release_story_viewer`; this ends what other owners hold for it.
    pub(super) fn close_story_viewer(&mut self, cx: &mut Context<Self>) {
        self.release_story_viewer(cx);
        // A live story playing on in Picture-in-Picture stays joined.
        if self.stories.live.watching() != self.live_pip_story() {
            self.leave_live_story_view(cx);
        }
        self.clear_terminal_story_report();
        self.notify_story(cx);
        cx.notify();
    }

    /// Phase 9.6: pause predicate for story playback — the timer must never
    /// auto-advance under an open panel. Mirrors Telegram Android pausing on
    /// any open popup/sheet/keyboard/reaction UI (`StoryViewer.isPaused`,
    /// `StoryViewer.java:2270`). The S4 viewers panel / report flow hook
    /// into this same predicate when they land (they live on their own
    /// parity branch; not touched here).
    pub(super) fn story_playback_paused(&self) -> bool {
        // tdesktop `Controller::updatePlayingAllowed` needs `_windowActive`:
        // with the main window behind another app, minimized, or a chat
        // window in front, nothing plays, advances or gets marked viewed.
        // A locked Quill is not looked at, focused or not.
        !self.frame.main_active.get()
            || self.refused_while_locked()
            // Any panel open over the story holds it.
            || self.stories.viewer_ui().has_panel()
            || self.stories.viewer_ui().pause.is_paused()
            // A repost's press waits for its story's answer.
            || self
                .stories
                .viewer
                .waiting()
                .is_some_and(|open| open.if_gone.is_some())
            || self
                .stories
                .viewer_ui()
                .menu
                .holds(self.stories.viewer.current().map(StoryViewerItem::key))
            || self.stories.stealth_box.is_some()
            // Edit and Repost open the composer over the viewer: the story
            // under it must not play on, and TDLib must not mark the next
            // stories viewed behind it.
            || self.stories.composer.is_open()
    }

    /// Phase 9.6: the story viewer's clock, 10 frames a second while the
    /// viewer is open (Telegram Desktop's `kPhotoProgressInterval`,
    /// `media_stories_controller.cpp:70`). It is the frame clock, not a
    /// timer: it ticks only while the window is shown, and stops when the
    /// story is held and nothing is waited on (`tick_rest`). Each frame's
    /// upkeep (`story_viewer_upkeep`) updates the pause state, advances when
    /// the current story's duration elapses, and closes the viewer at the
    /// end of the sequence (Telegram Desktop: `updatePlayback` →
    /// `subjumpFor(1)` else `storiesClose()`,
    /// `media_stories_controller.cpp:1235-1240`). What resumes a held story
    /// asks again.
    pub(super) fn ensure_story_tick(&mut self, cx: &mut Context<Self>) {
        if !self.stories.viewer.is_open() {
            return;
        }
        self.request_app_tick(tick_rest::STORY_TICK_FPS, cx);
        cx.notify();
    }
}

pub(in crate::ui) mod chrome;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod click_through_tests;
mod clock;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod cover_wait_tests;
#[cfg(feature = "demo-capture")]
mod demo;
mod ensure_story_download;
mod reaction_fly;
pub(in crate::ui) use reaction_fly::StoryReactionFx;
mod follow;
mod icon_chrome;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod icon_chrome_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod item_tests;
mod live_comments;
mod live_composer;
#[cfg(feature = "demo-capture")]
mod live_demo;
mod live_effects;
mod live_stars_box;
mod live_state;
mod live_story;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod live_tests;
mod live_view;
mod music_disc;
mod nav;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod nav_tests;
mod open;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod open_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod over_media_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod panel_tests;
mod reply_media;
mod repost;
mod siblings;
#[cfg(feature = "demo-capture")]
mod story_demo;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod story_header_tests;
mod story_open;
mod story_viewer_overlay;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tick_notify_tests;
mod tick_rest;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tick_rest_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod video_wait_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod window_active_tests;

pub(in crate::ui) use clock::StoryClock;
pub(in crate::ui) use live_state::LiveStoryUi;
pub(in crate::ui) use open::PendingStoryOpen;
pub(in crate::ui) use story_open::StoryOpen;
