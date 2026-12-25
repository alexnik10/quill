//! The system's player first, another decoder for what it can't play (macOS:
//! AVPlayer, then Quill's FFmpeg;
//! `docs/decisions/claude-av1-video-1729.md`).
//!
//! The choice is made per clip, once, from what the system says about the
//! file after reading it, so a clip it plays starts exactly as it would
//! alone. Until then the clip reads as opening and the system is not told
//! to play, so it never plays the sound of a video it can't show.
#![deny(clippy::indexing_slicing)]

use super::transport::{BackendStatus, EngineHealth, Want};
use super::{Backend, ErrorKind, Picture, PlayerError, Present, Pulled};
use quill::clock::Instant;
use std::time::Duration;

/// What the system's player says about the clip it has read.
pub(super) enum SystemAnswer {
    Plays,
    Cannot(Refusal),
}

/// Why the system can't play a clip.
pub(super) struct Refusal {
    /// What the viewer says when nothing else plays it either.
    pub(super) error: PlayerError,
    /// The video's coded size, when the system read it.
    pub(super) size: Option<(u32, u32)>,
}

pub(super) trait SystemPlayer: Backend {
    /// `None` while it still reads the file.
    fn answer(&mut self) -> Option<SystemAnswer>;
    /// Stop and go, leaving the clip's download running for the decoder
    /// that takes over.
    fn let_go(self: Box<Self>);
}

/// Opens the other decoder for a video of that size; `None` when there is
/// none for it.
pub(super) type OpenDecoder = Box<dyn FnOnce(Option<(u32, u32)>) -> Option<Box<dyn Backend>>>;

/// What was asked or said of the clip while the system was still reading it,
/// for the decoder should it take over. Play, pause and speed need no
/// keeping: the player syncs them after every poll.
#[derive(Default)]
struct Asked {
    volume: Option<f32>,
    seek: Option<f64>,
    /// The message's size, for a file the system couldn't read one from.
    size: Option<(u32, u32)>,
}

enum Route {
    Reading {
        system: Box<dyn SystemPlayer>,
        decoder: OpenDecoder,
        asked: Asked,
    },
    System(Box<dyn SystemPlayer>),
    /// The decoder has the clip and nobody waits for its open yet.
    HandedOver {
        decoder: Box<dyn Backend>,
        refused: PlayerError,
    },
    Decoder {
        decoder: Box<dyn Backend>,
        refused: PlayerError,
    },
    /// Neither plays it.
    Neither(PlayerError),
}

pub(super) struct SystemFirst(Route);

impl SystemFirst {
    pub(super) fn new(system: Box<dyn SystemPlayer>, decoder: OpenDecoder) -> Self {
        Self(Route::Reading {
            system,
            decoder,
            asked: Asked::default(),
        })
    }

    /// Choose, once the system has read the file.
    fn settle(&mut self) {
        let Route::Reading { system, .. } = &mut self.0 else {
            return;
        };
        let refusal = match system.answer() {
            None => return,
            Some(SystemAnswer::Plays) => None,
            Some(SystemAnswer::Cannot(refusal)) => Some(refusal),
        };
        // Taken out to be taken apart; a stage goes back below.
        let none = Route::Neither(PlayerError::new(ErrorKind::Open, String::new()));
        self.0 = match (std::mem::replace(&mut self.0, none), refusal) {
            (Route::Reading { system, .. }, None) => Route::System(system),
            (
                Route::Reading {
                    system,
                    decoder,
                    asked,
                },
                Some(refusal),
            ) => hand_over(system, decoder, asked, refusal),
            (other, _) => other,
        };
    }

    /// The backend that has the clip, once chosen.
    fn chosen(&mut self) -> Option<&mut dyn Backend> {
        match &mut self.0 {
            Route::System(system) => Some(system.as_mut()),
            Route::HandedOver { decoder, .. } | Route::Decoder { decoder, .. } => {
                Some(decoder.as_mut())
            }
            Route::Reading { .. } | Route::Neither(_) => None,
        }
    }
}

fn hand_over(
    system: Box<dyn SystemPlayer>,
    open: OpenDecoder,
    asked: Asked,
    refusal: Refusal,
) -> Route {
    system.let_go();
    let Some(mut decoder) = open(refusal.size.or(asked.size)) else {
        return Route::Neither(refusal.error);
    };
    if let Some(volume) = asked.volume {
        decoder.set_volume(volume);
    }
    if let Some(secs) = asked.seek {
        decoder.seek(secs);
    }
    Route::HandedOver {
        decoder,
        refused: refusal.error,
    }
}

impl Backend for SystemFirst {
    fn status(&mut self) -> BackendStatus {
        self.settle();
        match &mut self.0 {
            // Its buffered ranges and length show while it reads, as they
            // did before; nothing else does.
            Route::Reading { system, .. } => BackendStatus {
                health: EngineHealth::NotOpen,
                ..system.status()
            },
            Route::Neither(_) => BackendStatus {
                health: EngineHealth::Failed,
                ..BackendStatus::default()
            },
            _ => self
                .chosen()
                .map(|backend| backend.status())
                .unwrap_or_default(),
        }
    }

    fn sync(&mut self, want: Want) {
        self.settle();
        if let Some(backend) = self.chosen() {
            backend.sync(want);
        }
    }

    fn seek(&mut self, secs: f64) {
        if let Route::Reading { system, asked, .. } = &mut self.0 {
            asked.seek = Some(secs);
            system.seek(secs);
        } else if let Some(backend) = self.chosen() {
            backend.seek(secs);
        }
    }

    fn set_volume(&mut self, volume: f32) {
        if let Route::Reading { system, asked, .. } = &mut self.0 {
            asked.volume = Some(volume);
            system.set_volume(volume);
        } else if let Some(backend) = self.chosen() {
            backend.set_volume(volume);
        }
    }

    fn step_frame(&mut self, forward: bool) {
        if let Some(backend) = self.chosen() {
            backend.step_frame(forward);
        }
    }

    fn take_picture(&mut self, present: &Present) -> Pulled {
        self.settle();
        self.chosen()
            .map(|backend| backend.take_picture(present))
            .unwrap_or_default()
    }

    fn next_due(&self, now: Instant, interval: Duration) -> Option<Instant> {
        match &self.0 {
            Route::System(system) => system.next_due(now, interval),
            Route::HandedOver { decoder, .. } | Route::Decoder { decoder, .. } => {
                decoder.next_due(now, interval)
            }
            Route::Reading { .. } | Route::Neither(_) => None,
        }
    }

    fn error(&self) -> Option<PlayerError> {
        match &self.0 {
            // Not the clip's failure until it is chosen.
            Route::Reading { .. } => None,
            Route::System(system) => system.error(),
            Route::HandedOver { decoder, refused } | Route::Decoder { decoder, refused } => {
                decoder.error().map(|error| {
                    // Without the libraries the decoder can't say more than
                    // the system did.
                    if quill::video_decode::available_now() == Some(false) {
                        refused.clone()
                    } else {
                        error
                    }
                })
            }
            Route::Neither(error) => Some(error.clone()),
        }
    }

    fn on_open(&mut self, wake: Box<dyn FnOnce() + Send>) -> bool {
        match std::mem::replace(
            &mut self.0,
            Route::Neither(PlayerError::new(ErrorKind::Open, String::new())),
        ) {
            Route::HandedOver {
                mut decoder,
                refused,
            } => {
                let signals = decoder.on_open(wake);
                self.0 = Route::Decoder { decoder, refused };
                signals
            }
            route => {
                self.0 = route;
                match &mut self.0 {
                    Route::Reading { system, .. } => system.on_open(wake),
                    Route::Neither(_) => {
                        wake();
                        true
                    }
                    _ => self.chosen().is_some_and(|backend| backend.on_open(wake)),
                }
            }
        }
    }

    fn expect_size(&mut self, size: (u32, u32)) {
        if let Route::Reading { asked, .. } = &mut self.0 {
            asked.size = Some(size);
        }
    }

    fn handed_over(&self) -> bool {
        matches!(self.0, Route::HandedOver { .. })
    }

    fn fell_back(&self) -> bool {
        matches!(self.0, Route::HandedOver { .. } | Route::Decoder { .. })
    }

    fn replace_refused(&mut self, now: Instant) -> Option<Picture> {
        self.chosen()
            .and_then(|backend| backend.replace_refused(now))
    }
}
