//! The "now playing" bar and the playlist behind it.
//!
//! Telegram Desktop shows a bar above the chat while a voice note or a music
//! file plays (`media/player/media_player_widget.cpp`): play/pause,
//! previous/next, title and performer, progress, speed, volume, repeat and
//! order, close. It stays when the user opens another chat, a click on the
//! title jumps to the message, and the playlist
//! (`media_player_instance.cpp`) continues on its own: a voice note goes on
//! to the next unread voice note, music walks the chat's audio files by the
//! repeat / order settings. The OS media keys and the Now Playing widget
//! drive the same controls (`quill::media_session`).
//!
//! The bar keeps to this module and is added to the conversation column by
//! one call, above the call bar and the chat's own bars.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::message_media::{AudioScrubber, ScrubberFace};
use super::playback::PlaybackKind;
use super::playback_state::SeekSite;
use super::playlist_source::PlaylistSource;
use super::pressable::PressableDiv;
use super::*;
use crate::ui::chrome::bars::BarLine;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr};
use quill::media_session::{self, Command, NowPlaying};
use quill::playlist::{self, Move, OrderMode, RepeatMode, ShuffleState, Step, VoiceEntry};
use quill::telegram::envelope::MessageContent;
use quill::voice::format_voice_duration;

/// What the bar shows about the active track.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TrackMeta {
    pub(super) title: String,
    pub(super) subtitle: String,
}

/// Player-bar state that outlives a chat switch.
#[derive(Default)]
pub(super) struct PlayerBarState {
    /// The bar's own progress slider (the row has another one), one for
    /// each window that draws the bar (`None`: the main window). A slider
    /// keeps the geometry of its last paint and maps a press through it,
    /// so one slider drawn in two windows sought with the other window's
    /// layout (docs/decisions/lock-field-per-window.md, "Rejected").
    pub(super) sliders: std::collections::HashMap<Option<ChatId>, Entity<SliderState>>,
    pub(super) repeat: RepeatMode,
    pub(super) order: OrderMode,
    pub(super) shuffle: ShuffleState,
    /// The chat's playable ids, kept while its messages are unchanged.
    playlist: PlaylistCache,
}

/// A chat's playlist (`playlist_audio_ids`) for one state of its loaded
/// messages: the ids come from `HistoryMessages::revision`, which moves on
/// any change, so the answer is the one a fresh scan would give.
#[derive(Default)]
pub(super) struct PlaylistCache(std::cell::RefCell<Option<(i64, u64, std::rc::Rc<[i64]>)>>);

impl PlaylistCache {
    /// The ids for `chat` at `revision`: the kept ones, or `compute`d anew
    /// and kept.
    pub(super) fn ids(
        &self,
        chat: i64,
        revision: u64,
        compute: impl FnOnce() -> Vec<i64>,
    ) -> std::rc::Rc<[i64]> {
        if let Ok(kept) = self.0.try_borrow()
            && let Some((kept_chat, kept_revision, ids)) = kept.as_ref()
            && *kept_chat == chat
            && *kept_revision == revision
        {
            return ids.clone();
        }
        let ids: std::rc::Rc<[i64]> = compute().into();
        if let Ok(mut kept) = self.0.try_borrow_mut() {
            *kept = Some((chat, revision, ids.clone()));
        }
        ids
    }
}

/// Cheap pseudo-random index for shuffle (no `rand` dependency): the clock's
/// sub-second part, which is plenty for picking the next song.
fn random_below(n: usize) -> usize {
    let nanos = quill::clock::SystemTime::now()
        .duration_since(quill::clock::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as usize);
    nanos.wrapping_mul(2_654_435_761) % n.max(1)
}

impl QuillApp {
    /// Title and subtitle for a message, from the chat history.
    pub(super) fn track_meta_for(
        &self,
        chat: ChatId,
        id: MessageId,
        kind: PlaybackKind,
    ) -> TrackMeta {
        let message = self
            .session()
            .and_then(|session| session.loaded_message(chat, id).map(|m| (session, m)));
        // A saved-music track has no message: its id is the negated file id.
        if id.0 < 0
            && let Some(track) = self.session().and_then(|session| {
                session
                    .media
                    .playlists
                    .values()
                    .flat_map(|playlist| playlist.tracks())
                    .find(|track| quill::state::playlist_message_id(track.file_id) == id)
            })
        {
            return TrackMeta {
                title: [&track.title, &track.file_name]
                    .into_iter()
                    .find(|t| !t.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| tr(keys::Q_AV_AUDIO).into()),
                subtitle: track.performer.clone(),
            };
        }
        match (kind, message) {
            (PlaybackKind::Audio, Some((_, m))) => {
                if let MessageContent::Audio(audio) = &m.content {
                    let title = [&audio.title, &audio.file_name]
                        .into_iter()
                        .find(|t| !t.trim().is_empty())
                        .cloned()
                        .unwrap_or_else(|| tr(keys::Q_AV_AUDIO).into());
                    return TrackMeta {
                        title,
                        subtitle: audio.performer.clone(),
                    };
                }
                TrackMeta {
                    title: tr(keys::Q_AV_AUDIO).into(),
                    subtitle: String::new(),
                }
            }
            (PlaybackKind::Voice, Some((session, m))) => TrackMeta {
                title: session
                    .sender_name_and_accent(m.sender)
                    .0
                    .unwrap_or_else(|| tr(keys::Q_AV_VOICE_MESSAGE).into()),
                subtitle: tr(keys::Q_AV_VOICE_MESSAGE).into(),
            },
            (PlaybackKind::Voice, None) => TrackMeta {
                title: tr(keys::Q_AV_VOICE_MESSAGE).into(),
                subtitle: String::new(),
            },
            (PlaybackKind::Audio, None) => TrackMeta {
                title: tr(keys::Q_AV_AUDIO).into(),
                subtitle: String::new(),
            },
        }
    }

    /// The bar is about a new track (its chat and text are the track's own,
    /// set with it); called when a track starts. Existing per-window sliders
    /// keep their entities and update their max/value on next draw.
    pub(super) fn note_track_started(&mut self, cx: &mut Context<Self>) {
        let open: Vec<ChatId> = self.windows.open_windows().map(|(chat, _)| chat).collect();
        self.playback
            .player
            .sliders
            .retain(|window, _| window.is_none_or(|chat| open.contains(&chat)));
        cx.notify();
    }

    /// The bar's slider in the window whose state is in place, created once
    /// per window and updated in-place across tracks; closed windows' sliders go.
    fn player_bar_slider(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SliderState> {
        let scope = self.windows.scope;
        let duration = self.playback.track_duration().map_or(0.1, |d| d.max(0.1));
        let offset = self.active_position_secs().unwrap_or(0.0);
        let max = duration as f32;
        let clamped = offset.clamp(0.0, duration) as f32;
        if let Some(slider) = self.playback.player.sliders.get(&scope).cloned() {
            let max_changed = (slider.read(cx).max_value() - max).abs() > f32::EPSILON;
            let value_changed = !self.playback.scrub().is_dragging()
                && slider.read(cx).value()
                    != gpui_kit::component::slider::SliderValue::Single(clamped);
            if max_changed || value_changed {
                slider.update(cx, |state, cx| {
                    if max_changed {
                        state.set_max(max, window, cx);
                    }
                    if value_changed {
                        state.set_value(clamped, window, cx);
                    }
                });
            }
            return slider;
        }
        let open: Vec<ChatId> = self.windows.open_windows().map(|(chat, _)| chat).collect();
        self.playback
            .player
            .sliders
            .retain(|window, _| window.is_none_or(|chat| open.contains(&chat)));
        let slider = cx.new(|_| {
            SliderState::new()
                .label(tr(keys::Q_AV_PLAYBACK_POSITION))
                .min(0.0)
                .max(max)
                .step(0.1)
                .default_value(clamped)
        });
        cx.subscribe(&slider, |this, _entity, event: &SliderEvent, cx| {
            this.on_seek_event(event, cx);
        })
        .detach();
        self.playback.player.sliders.insert(scope, slider.clone());
        slider
    }

    /// The chat's playable messages, oldest first.
    fn playlist_audio_ids(&self, chat: ChatId) -> std::rc::Rc<[i64]> {
        let history = self.playlist_messages(chat);
        self.playback
            .player
            .playlist
            .ids(chat.0, history.map_or(0, |h| h.revision()), || {
                history
                    .map(|h| {
                        h.values()
                            .filter(|m| matches!(m.content, MessageContent::Audio(_)))
                            .map(|m| m.id.0)
                            .collect()
                    })
                    .unwrap_or_default()
            })
    }

    fn playlist_voice_entries(&self, chat: ChatId) -> Vec<VoiceEntry> {
        self.playlist_messages(chat)
            .map(|h| {
                h.values()
                    .filter_map(|m| match &m.content {
                        MessageContent::VoiceNote(v) => Some(VoiceEntry {
                            id: m.id.0,
                            listened: v.is_listened,
                            outgoing: m.is_outgoing,
                        }),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether the bar offers previous / next for the active track.
    pub(super) fn playlist_can_move(&self) -> (bool, bool) {
        if self.active_playback_kind() != PlaybackKind::Audio || self.playing_saved_track() {
            return (false, false);
        }
        let Some(chat) = self.playback.active.chat() else {
            return (false, false);
        };
        let len = self.playlist_audio_ids(chat).len();
        (len > 1, len > 1)
    }

    /// A saved-music track plays (`playlist_message_id`: a negated file id,
    /// never a message's).
    fn playing_saved_track(&self) -> bool {
        self.active_playback_id().is_some_and(|id| id.0 < 0)
    }

    /// The user whose saved music holds the active track.
    pub(super) fn saved_track_owner(&self) -> Option<i64> {
        let id = self.active_playback_id()?;
        self.session()?
            .media
            .playlists
            .iter()
            .find(|(_, playlist)| {
                playlist
                    .tracks()
                    .iter()
                    .any(|track| quill::state::playlist_message_id(track.file_id) == id)
            })
            .map(|(user, _)| *user)
    }

    /// The message to play after the active one, per the playlist rules.
    fn playlist_neighbor(
        &mut self,
        step: Step,
        auto: bool,
    ) -> Option<(ChatId, MessageId, PlaylistSource)> {
        let chat = self.playback.active.chat()?;
        let source = self.playback.active.track()?.source;
        let current = self.active_playback_id()?;
        let next = match self.active_playback_kind() {
            PlaybackKind::Voice => {
                if step != Step::Next || !auto {
                    return None;
                }
                playlist::next_voice(&self.playlist_voice_entries(chat), current.0)
            }
            // A profile's saved track is no message of the chat it was
            // played from: its songs are not the track's neighbours.
            PlaybackKind::Audio if self.playing_saved_track() => return None,
            PlaybackKind::Audio => {
                let ids = self.playlist_audio_ids(chat);
                let mv = Move {
                    chat,
                    current: current.0,
                    step,
                    auto,
                    repeat: self.playback.player.repeat,
                    order: self.playback.player.order,
                };
                playlist::next_track(&ids, mv, &mut self.playback.player.shuffle, random_below)
            }
        };
        next.map(|id| (chat, MessageId(id), source))
    }

    /// Start a voice note or music file by message id, as a row's play
    /// button would.
    #[cfg(test)]
    #[cfg(feature = "demo-capture")]
    pub(super) fn play_message(&mut self, chat: ChatId, id: MessageId, cx: &mut Context<Self>) {
        let source = self.playlist_source_in_view(chat, id);
        self.play_from(chat, id, source, cx);
    }

    /// [`Self::play_message`] in the list `source`.
    pub(super) fn play_from(
        &mut self,
        chat: ChatId,
        id: MessageId,
        source: PlaylistSource,
        cx: &mut Context<Self>,
    ) {
        let content = self
            .session()
            .and_then(|s| s.loaded_message(chat, id).map(|m| m.content.clone()));
        match content {
            Some(MessageContent::VoiceNote(v)) => self.voice_playback_from(
                source,
                chat,
                id,
                v.file_id,
                v.is_listened,
                f64::from(v.duration),
                cx,
            ),
            Some(MessageContent::Audio(a)) => {
                self.audio_playback_from(source, chat, id, a.file_id, f64::from(a.duration), cx)
            }
            _ => {}
        }
    }

    /// Previous / next from the bar or the media keys. Does nothing at the
    /// end of the list, as Telegram Desktop.
    pub(super) fn player_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some((chat, id, source)) = self.playlist_neighbor(step, false) {
            self.play_from(chat, id, source, cx);
        }
    }

    /// What follows a track that played to its end (chosen before the stop
    /// clears the active id).
    pub(super) fn next_after_finish(&mut self) -> Option<(ChatId, MessageId, PlaylistSource)> {
        self.playlist_neighbor(Step::Next, true)
    }

    /// Pause when playing, resume when paused.
    pub(super) fn toggle_active_playback(&mut self, cx: &mut Context<Self>) {
        if self.playback.track_duration().is_none() {
            return;
        }
        if self.is_playing() {
            self.pause_active_playback();
        } else {
            self.resume_active_playback(cx);
        }
        cx.notify();
    }

    /// The bar's close button: stop and forget the track.
    pub(super) fn close_player(&mut self, cx: &mut Context<Self>) {
        self.stop_voice_playback();
        self.stop_audio_playback();
        self.playback.player.shuffle.clear();
        media_session::publish(None);
        cx.notify();
    }

    /// After updates land: the track's message was deleted (a tombstone:
    /// deleted by anyone, a cleared history, a deleted chat), or its chat
    /// is gone (`deleteChat` removes the chat with no message update), so
    /// the track stops and the bar goes, as tdesktop stops on
    /// `itemRemoved`. A message only paged out of the loaded history plays
    /// on, and so does a profile's saved track, which is no message.
    pub(in crate::ui) fn check_playing_track(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.active_playback_key() else {
            return;
        };
        if self.playing_saved_track() {
            return;
        }
        let deleted = self.session().is_some_and(|session| {
            !session.chats.contains_key(&key.chat.0)
                || session
                    .histories
                    .get(&key.chat.0)
                    .is_some_and(|history| history.is_tombstone(key.message))
        });
        if deleted {
            self.close_player(cx);
        }
    }

    /// Apply what the OS asked for (media keys, the Now Playing widget).
    /// While locked the OS controls are off, as tdesktop turns its system
    /// media controls off under the lock: a key pressed then does nothing.
    pub(super) fn drain_media_commands(&mut self, cx: &mut Context<Self>) {
        let commands = media_session::take_commands();
        if self.refused_while_locked() {
            return;
        }
        for command in commands {
            let playing = self.is_playing();
            match command {
                Command::Play if !playing => self.toggle_active_playback(cx),
                Command::Pause if playing => self.toggle_active_playback(cx),
                Command::Toggle => self.toggle_active_playback(cx),
                Command::Stop => self.close_player(cx),
                Command::Next => self.player_step(Step::Next, cx),
                Command::Previous => self.player_step(Step::Previous, cx),
                Command::SeekTo(secs) => self.seek_active_to(secs, cx),
                Command::Play | Command::Pause => {}
            }
        }
    }

    /// Tell the OS what is playing (cheap: deduplicated downstream).
    /// Nothing while locked: Now Playing would name the sender or the song
    /// over the lock. The unlock publishes again (`resume_after_unlock`).
    pub(super) fn publish_now_playing(&mut self) {
        if self.refused_while_locked() {
            media_session::publish(None);
            return;
        }
        let (Some(id), Some(duration), Some(position)) = (
            self.active_playback_id(),
            self.playback.track_duration(),
            self.active_position_secs(),
        ) else {
            media_session::publish(None);
            return;
        };
        let meta = match (
            self.playback
                .active
                .track()
                .and_then(|track| track.meta.as_ref()),
            self.playback.active.chat(),
        ) {
            (Some(meta), _) => meta.clone(),
            (None, Some(chat)) => self.track_meta_for(chat, id, self.active_playback_kind()),
            (None, None) => TrackMeta {
                title: tr(keys::Q_AV_AUDIO).into(),
                subtitle: String::new(),
            },
        };
        let (can_previous, can_next) = self.playlist_can_move();
        let info = NowPlaying {
            title: meta.title,
            artist: meta.subtitle,
            duration_secs: duration,
            position_secs: position,
            playing: self.is_playing(),
            rate: self.players.speed,
            can_next,
            can_previous,
        };
        media_session::publish(Some(&info));
    }

    /// Open the track's chat if needed and scroll to the message.
    /// A profile's saved track is no message: its title opens the owner's
    /// Playlist page instead, in the main window, the one that draws it.
    /// The track's chat opens at the track in the window that shows it
    /// (`route_chat_open`), so a chat window's track never scrolls the
    /// clicking window's history.
    pub(super) fn jump_to_playing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.playing_saved_track() {
            if let Some(owner) = self.saved_track_owner()
                && !self
                    .hand_to_main_window(cx, move |this, _, cx| this.open_playlist_ui(owner, cx))
            {
                self.open_playlist_ui(owner, cx);
            }
            return;
        }
        let (Some(chat), Some(id)) = (self.playback.active.chat(), self.active_playback_id())
        else {
            return;
        };
        if self.open_chat_id() == Some(chat) {
            self.jump_to_message_from_outside(id, cx);
            return;
        }
        let open = super::chat_window::ChatOpen::new(chat).at(id);
        self.select_chat_request(open, window, cx);
    }

    /// The bar, when a voice note or music file is active.
    pub(super) fn player_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.active_playback_id()?;
        self.playback.track_duration()?;
        self.active_position_secs()?;
        self.player_bar_body(window, cx)
    }

    /// `player_bar` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    /// The outer function repeats this body's first check; keep the two in step.
    #[inline(never)]
    fn player_bar_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let id = self.active_playback_id()?;
        let duration = self.playback.track_duration()?;
        let position = self.active_position_secs()?;
        let kind = self.active_playback_kind();
        let meta = match (
            self.playback
                .active
                .track()
                .and_then(|track| track.meta.as_ref()),
            self.playback.active.chat(),
        ) {
            (Some(meta), _) => meta.clone(),
            (None, Some(chat)) => self.track_meta_for(chat, id, kind),
            (None, None) => TrackMeta {
                title: if kind == PlaybackKind::Audio {
                    tr(keys::Q_AV_AUDIO).into()
                } else {
                    tr(keys::Q_AV_VOICE_MESSAGE).into()
                },
                subtitle: String::new(),
            },
        };
        let playing = self.is_playing();
        let slider = self.player_bar_slider(window, cx);
        let elapsed = self.playback.scrub().preview().unwrap_or(position);
        let time = format!(
            "{} / {}",
            format_voice_duration(elapsed as i32),
            format_voice_duration(duration as i32)
        );
        let progress = if duration > 0.0 {
            (elapsed / duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let hover = self
            .playback
            .seek_hover()
            .filter(|hover| hover.site == SeekSite::PlayerBar)
            .map(|hover| hover.at);
        let dragging = self.playback.scrub().is_dragging();
        let music = kind == PlaybackKind::Audio;
        let (can_previous, can_next) = self.playlist_can_move();
        let (repeat, order) = (self.playback.player.repeat, self.playback.player.order);
        let muted = self.players.volume.is_muted();
        // The shared trigger is white for the video overlay; the bar sits on
        // the theme surface.
        let speed_trigger = self
            .speed_label_trigger("player-bar-speed")
            .text_color(text_primary());
        let speed_dial = self.speed_dial("player-bar-speed", speed_trigger, MouseButton::Left, cx);

        let icon_button = |id: &'static str, icon: IconName, label: &'static str| {
            Button::new(id)
                .icon(icon)
                .ghost()
                .small()
                .tooltip(label)
                .accessibility_label(label)
        };

        let title_block = div()
            .id("player-bar-jump")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .role(Role::Button)
            .aria_label(tr(keys::Q_AV_GO_TO_MESSAGE))
            .tab_index(0)
            .cursor_pointer()
            .focus_ring_visible(cx.theme())
            .on_click(cx.listener(|this, _, window, cx| this.jump_to_playing(window, cx)))
            .child(
                div()
                    .text_sm()
                    .font_medium()
                    .truncate()
                    .text_color(text_primary())
                    .child(super::bidi_line::name_line(meta.title)),
            )
            .when(!meta.subtitle.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .truncate()
                        .text_color(text_muted())
                        .child(super::bidi_line::one_line_plain(meta.subtitle)),
                )
            });

        // The bar names the track's chat: tagged with it, so the UI driver
        // prunes it for a chat without a grant.
        let chat_tag = self
            .playback
            .active
            .chat()
            .map(|chat| quill::agent::ui_driver::redact::chat_tag(chat.0));
        Some(
            div()
                .id("player-bar")
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .h(px(48.))
                .px_3()
                .bg(bg_canvas())
                .map(|this| self.bar_frame(this, BarLine::Under, cx))
                .role(Role::Group)
                .when_some(chat_tag, |this, tag| this.a11y_tag(tag))
                .aria_label(tr(keys::Q_AV_NOW_PLAYING))
                .when(music, |this| {
                    this.child(
                        icon_button(
                            "player-bar-prev",
                            IconName::SkipBack,
                            tr(keys::Q_AV_PREVIOUS_TRACK),
                        )
                        .disabled(!can_previous)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.player_step(Step::Previous, cx);
                        })),
                    )
                })
                .child(
                    icon_button(
                        "player-bar-play",
                        if playing {
                            IconName::Pause
                        } else {
                            IconName::Play
                        },
                        if playing {
                            tr(keys::MAC_MENU_PLAYER_PAUSE)
                        } else {
                            tr(keys::Q_AV_PLAY)
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_active_playback(cx))),
                )
                .when(music, |this| {
                    this.child(
                        icon_button(
                            "player-bar-next",
                            IconName::SkipForward,
                            tr(keys::Q_AV_NEXT_TRACK),
                        )
                        .disabled(!can_next)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.player_step(Step::Next, cx);
                        })),
                    )
                })
                .child(title_block)
                .child(
                    div().flex_none().w(px(140.)).child(
                        AudioScrubber::new(
                            "player-bar-seek",
                            &slider,
                            ScrubberFace::Line,
                            accent(),
                            QuillApp::seek_hover_handler(SeekSite::PlayerBar, cx),
                        )
                        .progress(progress)
                        .hover(hover)
                        .dragging(dragging),
                    ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(text_muted())
                        .child(time),
                )
                .child(speed_dial)
                .child(
                    icon_button(
                        "player-bar-volume",
                        if muted {
                            IconName::VolumeX
                        } else {
                            IconName::Volume2
                        },
                        if muted {
                            tr(keys::Q_AV_UNMUTE)
                        } else {
                            tr(keys::GROUP_CALL_CONTEXT_MUTE)
                        },
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_playback_mute(cx))),
                )
                .when(music, |this| {
                    this.child(
                        icon_button(
                            "player-bar-repeat",
                            if repeat == RepeatMode::One {
                                IconName::Repeat1
                            } else {
                                IconName::Repeat
                            },
                            match repeat {
                                RepeatMode::Off => tr(keys::Q_AV_REPEAT_OFF),
                                RepeatMode::One => tr(keys::Q_AV_REPEAT_THIS_TRACK),
                                RepeatMode::All => tr(keys::Q_AV_REPEAT_ALL_TRACKS),
                            },
                        )
                        .selected(repeat != RepeatMode::Off)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.playback.player.repeat = this.playback.player.repeat.cycled();
                            cx.notify();
                        })),
                    )
                    .child(
                        icon_button(
                            "player-bar-order",
                            if order == OrderMode::Shuffle {
                                IconName::Shuffle
                            } else {
                                IconName::ArrowDownUp
                            },
                            match order {
                                OrderMode::InOrder => tr(keys::Q_AV_ORDER_IN_ORDER),
                                OrderMode::Reverse => tr(keys::Q_AV_ORDER_NEWEST_FIRST),
                                OrderMode::Shuffle => tr(keys::Q_AV_ORDER_SHUFFLE),
                            },
                        )
                        .selected(order != OrderMode::InOrder)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.playback.player.order = this.playback.player.order.cycled();
                            this.playback.player.shuffle.clear();
                            cx.notify();
                        })),
                    )
                })
                .child(
                    icon_button("player-bar-close", IconName::X, tr(keys::Q_AV_CLOSE_PLAYER))
                        .on_click(cx.listener(|this, _, _, cx| this.close_player(cx))),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod cache_tests;
