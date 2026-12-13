//! Sound on an inline clip (`inline_players.rs`): a round video message
//! clicked to play once with sound, paused and resumed, dragged along its
//! seek ring, and played at the app's voice speed (tdesktop plays video
//! messages at `voicePlaybackSpeed`, muted loops at 1×).
#![deny(clippy::indexing_slicing)]

use super::stage::Audio;
use super::{Command, InlineVideos, Key, run};

impl InlineVideos {
    /// A click on a running clip (tdesktop's round video message): a
    /// muted loop plays once from the start with sound at `rate` (muting
    /// any other, back at 1×), a sounding one pauses, a paused one
    /// resumes. False when it isn't running.
    pub(in crate::ui) fn toggle_sound(&self, chat_id: i64, message_id: i64, rate: f64) -> bool {
        let key = (chat_id, message_id);
        let Some(commands) = self.with(|state| {
            let slot = state.players.get_mut(&key)?;
            match slot.audio {
                Audio::Sounding { paused } => {
                    slot.audio = Audio::Sounding { paused: !paused };
                    let command = if paused {
                        Command::Play
                    } else {
                        Command::Pause
                    };
                    return Some(vec![(slot.player.clone(), command)]);
                }
                // A drag along the seek ring holds the clip; a click waits.
                Audio::Seeking { .. } => return Some(Vec::new()),
                Audio::Muted => {}
            }
            let mut commands = Vec::new();
            let inactive = state.inactive;
            for (other, slot) in &mut state.players {
                if *other != key && slot.audio.has_sound() {
                    slot.audio = Audio::Muted;
                    let play = slot.wants_play(inactive);
                    commands.push((slot.player.clone(), Command::BackToLoop { play }));
                }
            }
            if let Some(slot) = state.players.get_mut(&key) {
                slot.audio = Audio::Sounding { paused: false };
                commands.push((slot.player.clone(), Command::PlayWithSound { rate }));
            }
            Some(commands)
        }) else {
            return false;
        };
        let Some(commands) = commands else {
            return false;
        };
        run(commands);
        true
    }

    /// The voice speed changed: every clip with sound (playing, paused or
    /// held by a seek drag) plays on at `rate` from where it is; muted
    /// loops stay at 1×. Whether one took it.
    pub(in crate::ui) fn set_sound_rate(&self, rate: f64) -> bool {
        let commands = self.with(|state| {
            state
                .players
                .values()
                .filter(|slot| slot.audio.has_sound())
                .map(|slot| (slot.player.clone(), Command::Rate(rate)))
                .collect::<Vec<_>>()
        });
        let Some(commands) = commands.filter(|commands| !commands.is_empty()) else {
            return false;
        };
        run(commands);
        true
    }

    /// Drag along a sounding clip's seek ring to `fraction` of it: the
    /// clip holds still while dragged and resumes on release if it was
    /// playing.
    pub(in crate::ui) fn seek_to(&self, chat_id: i64, message_id: i64, fraction: f32) -> bool {
        let commands = self.with(|state| {
            let slot = state.players.get_mut(&(chat_id, message_id))?;
            let mut commands = Vec::new();
            match slot.audio {
                Audio::Muted => return None,
                Audio::Sounding { paused } => {
                    slot.audio = Audio::Seeking {
                        was_playing: !paused,
                    };
                    commands.push((slot.player.clone(), Command::Pause));
                }
                Audio::Seeking { .. } => {}
            }
            Some((slot.player.clone(), commands))
        });
        let Some((player, mut commands)) = commands.flatten() else {
            return false;
        };
        if let Some(total) = player.transport().duration {
            commands.push((
                player,
                Command::Seek(f64::from(fraction.clamp(0.0, 1.0)) * total),
            ));
        }
        run(commands);
        true
    }

    pub(in crate::ui) fn end_seek(&self, chat_id: i64, message_id: i64) {
        let command = self.with(|state| {
            let slot = state.players.get_mut(&(chat_id, message_id))?;
            let Audio::Seeking { was_playing } = slot.audio else {
                return None;
            };
            slot.audio = Audio::Sounding {
                paused: !was_playing,
            };
            was_playing.then(|| (slot.player.clone(), Command::Play))
        });
        if let Some(command) = command.flatten() {
            run(vec![command]);
        }
    }

    /// The mouse button went up somewhere: no drag along any seek ring is
    /// still going, whether or not its overlay is on screen to hear it
    /// (the row scrolled away, the chat changed). Every held clip resumes
    /// as it was.
    pub(in crate::ui) fn end_all_seeks(&self) -> bool {
        let ended = self.with(|state| {
            let mut commands = Vec::new();
            let mut ended = false;
            for slot in state.players.values_mut() {
                let Audio::Seeking { was_playing } = slot.audio else {
                    continue;
                };
                ended = true;
                slot.audio = Audio::Sounding {
                    paused: !was_playing,
                };
                if was_playing {
                    commands.push((slot.player.clone(), Command::Play));
                }
            }
            (ended, commands)
        });
        let Some((ended, commands)) = ended else {
            return false;
        };
        if !commands.is_empty() {
            run(commands);
        }
        ended
    }

    pub(in crate::ui) fn is_seeking(&self, chat_id: i64, message_id: i64) -> bool {
        self.with(|state| {
            state
                .players
                .get(&(chat_id, message_id))
                .is_some_and(|slot| slot.audio.is_seeking())
        })
        .unwrap_or(false)
    }

    /// Whether the clip plays with sound now (a round video played once
    /// with sound, not paused).
    pub(in crate::ui) fn is_sounding(&self, key: Key) -> bool {
        self.with(|state| {
            state
                .players
                .get(&key)
                .is_some_and(|slot| slot.audio.is_heard())
        })
        .unwrap_or(false)
    }

    /// Whether any clip plays with sound now.
    pub(in crate::ui) fn any_sounding(&self) -> bool {
        self.with(|state| state.players.values().any(|slot| slot.audio.is_heard()))
            .unwrap_or(false)
    }
}
