//! The story viewer's reactions move (Telegram Desktop
//! `Media::Stories::Reactions`): the selector plays each reaction, a picked
//! one flies to the heart and bursts there, and the heart then shows it.
#![deny(clippy::indexing_slicing)]

use super::*;
use crate::ui::sticker_player::{HeadId, Part, ViewAsk};
use quill::clock::Instant;
use quill::power_saving;
use quill::reaction_copies::parabola;
use quill::state::ReactionChoice;
use quill::sticker_playback::player::head::{PlayMode, Rest};
use quill::telegram::envelope::{StoryAvailableReactionKind, StoryChosenExtraReaction};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// `kFlyDuration` and `st::reactionFlyUp`.
const FLY: Duration = Duration::from_millis(300);
const FLY_UP: f32 = 50.;
/// A burst that never reports its end goes after this.
const BURST_LIMIT: Duration = Duration::from_secs(3);
/// The picker's cell and the heart's glyph.
const PICKER_SIDE: f32 = 32.;
const HEART_SIDE: f32 = 22.;
const BURST_SIDE: f32 = 64.;

/// The motion of the viewer's reactions.
#[derive(Default)]
pub(in crate::ui) struct StoryReactionFx {
    /// Times the selector opened: each opening plays the appearance anew.
    opens: u32,
    /// The selector cell under the pointer.
    hover: Option<usize>,
    /// The cells whose select animation was started, with the play's number.
    /// One goes once it ran out and the pointer left, so the next visit
    /// plays it again (Desktop `Strip::selectAnimated`).
    selects: HashMap<usize, u32>,
    plays: u32,
    /// Flights started: each bursts with a head of its own.
    flights: u32,
    flight: Option<StoryFlight>,
    /// Where the heart was last drawn.
    heart: Rc<Cell<Option<Bounds<Pixels>>>>,
}

#[derive(Clone)]
struct StoryFlight {
    story: (ChatId, i32),
    choice: ReactionChoice,
    /// The picked cell; `None` for a click on the heart itself, which only
    /// bursts.
    from: Option<Point<Pixels>>,
    started: Instant,
    number: u32,
}

impl StoryReactionFx {
    pub(super) fn selector_opened(&mut self) {
        self.opens = self.opens.wrapping_add(1);
        self.hover = None;
        self.selects.clear();
    }

    /// The story on screen goes: where its heart was drawn goes with it.
    pub(super) fn leave_story(&mut self) {
        self.heart.set(None);
    }

    pub(super) fn close(&mut self) {
        self.flight = None;
        self.leave_story();
    }
}

fn moving(cx: &App) -> bool {
    !cx.reduce_motion()
        && !power_saving::on(power_saving::Flag::EmojiReactions)
        && !power_saving::on(power_saving::Flag::ChatEffects)
}

impl QuillApp {
    /// `choice` was added to the story on screen, picked at `from`.
    pub(super) fn start_story_flight(
        &mut self,
        choice: ReactionChoice,
        from: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if !moving(cx) {
            return;
        }
        let Some(story) = self.stories.viewer.current().map(|item| item.key()) else {
            return;
        };
        let number = self.stories.reaction_fx.flights.wrapping_add(1);
        self.stories.reaction_fx.flights = number;
        self.stories.reaction_fx.flight = Some(StoryFlight {
            story,
            choice,
            from,
            started: cx.background_executor().now(),
            number,
        });
        cx.notify();
    }

    /// The reaction the heart shows in place of itself: what was chosen,
    /// unless that is the heart or still on its way.
    pub(super) fn story_heart_reaction(&self, cx: &App) -> Option<ReactionChoice> {
        let story = self.current_story()?;
        let chosen = match story.chosen_reaction_extra() {
            Some(StoryChosenExtraReaction::CustomEmoji(id)) => ReactionChoice::CustomEmoji(id),
            _ => ReactionChoice::Emoji(
                story
                    .chosen_reaction_emoji()
                    .filter(|emoji| *emoji != "\u{2764}")?
                    .to_string(),
            ),
        };
        let flying = self
            .stories
            .reaction_fx
            .flight
            .as_ref()
            .is_some_and(|flight| {
                let travelled = cx
                    .background_executor()
                    .now()
                    .saturating_duration_since(flight.started);
                flight.from.is_some() && flight.choice == chosen && travelled < FLY
            });
        (!flying).then_some(chosen)
    }

    /// Notes where the heart is, for the flight to land on.
    pub(super) fn story_heart_probe(&self) -> impl IntoElement + use<> {
        let heart = self.stories.reaction_fx.heart.clone();
        canvas(move |bounds, _, _| heart.set(Some(bounds)), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }

    /// One reaction as a still or playing picture, `side` square.
    pub(super) fn story_reaction_picture(&self, choice: &ReactionChoice, side: f32) -> AnyElement {
        match choice {
            ReactionChoice::CustomEmoji(id) => match self.story_custom_emoji_path(*id) {
                Some(path) => img(path)
                    .size(px(side))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element(),
                None => self.reaction_glyph(choice, side),
            },
            ReactionChoice::Emoji(_) => self.reaction_glyph(choice, side),
        }
    }

    /// A selector cell's picture: the standard reaction's appearance, then
    /// its select animation while pointed at; a custom emoji loops.
    pub(super) fn story_picker_art(
        &self,
        index: usize,
        kind: &StoryAvailableReactionKind,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !moving(cx) {
            return self.story_picker_still(kind, cx);
        }
        let session = self.session()?;
        let mut selecting = false;
        let view = match kind {
            StoryAvailableReactionKind::Emoji(emoji) => {
                let stickers = session.stickers.reaction_art.stickers(emoji)?;
                let fx = &self.stories.reaction_fx;
                let hovered = fx.hover == Some(index);
                let play = fx.selects.get(&index).copied();
                let (item, mode, number) = match (play, &stickers.select, &stickers.appear) {
                    (Some(n), Some(select), _) => (select, PlayMode::Once(Rest::First), n),
                    (_, _, Some(appear)) => (appear, PlayMode::Once(Rest::Last), 0),
                    (_, Some(select), None) => (select, PlayMode::Once(Rest::First), 0),
                    (_, None, None) => return None,
                };
                let head = HeadId::of(
                    Part::Chrome,
                    (
                        "story-reaction",
                        emoji,
                        item.file_id.0,
                        self.stories.reaction_fx.opens,
                        number,
                    ),
                );
                let ask = ViewAsk::sticker(item.file_id, item.format, head, mode, PICKER_SIDE);
                let view = self.sticker_view(ask, cx)?;
                if number > 0 {
                    // One tick past the last frame, so that the end is seen
                    // with the pointer gone. Not for `ended() == None`
                    // alone: a clip that did not open would tick forever.
                    if view.ended() == Some(false) || view.fps() > 0 {
                        self.request_animation_tick(view.fps().max(30), cx);
                    }
                    selecting = view.ended() != Some(true);
                    if !selecting && !hovered {
                        self.defer_screen(cx, move |this, cx| {
                            let selects = &mut this.stories.reaction_fx.selects;
                            if selects.get(&index) == Some(&number) {
                                selects.remove(&index);
                                cx.notify();
                            }
                        });
                    }
                }
                view
            }
            StoryAvailableReactionKind::CustomEmoji(id) => {
                let item = session.stories.custom_emoji_stickers.get(id)?;
                self.custom_emoji_view(item.file_id, item.format, PICKER_SIDE, Part::Chrome, cx)?
            }
            StoryAvailableReactionKind::Paid => return None,
        };
        Some(
            div()
                .debug_selector(move || format!("story-reaction-animated-{index}"))
                .size(px(PICKER_SIDE))
                .child(crate::ui::anim_layer::frames(view).size_full())
                .when(selecting, |cell| {
                    cell.child(
                        div()
                            .absolute()
                            .size_full()
                            .debug_selector(move || format!("story-reaction-selecting-{index}")),
                    )
                })
                .into_any_element(),
        )
    }

    /// The picker with motion off: a standard reaction rests on its
    /// picture, as Telegram Desktop's strip does.
    fn story_picker_still(
        &self,
        kind: &StoryAvailableReactionKind,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let StoryAvailableReactionKind::Emoji(emoji) = kind else {
            return None;
        };
        let art = self.cell_art(&ReactionChoice::Emoji(emoji.clone()))?;
        let item = art.select;
        let head = HeadId::of(Part::Chrome, ("story-reaction-still", item.file_id.0));
        let at = PlayMode::At(Duration::ZERO);
        let ask = ViewAsk::sticker(item.file_id, item.format, head, at, PICKER_SIDE);
        let picture = self.sticker_still(ask, cx)?;
        let name = emoji.clone();
        Some(
            div()
                .debug_selector(move || format!("story-reaction-still-{name}"))
                .size(px(PICKER_SIDE))
                .child(img(ImageSource::Render(picture)).size_full())
                .into_any_element(),
        )
    }

    pub(super) fn story_picker_hover(
        &mut self,
        index: usize,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let fx = &mut self.stories.reaction_fx;
        if hovered {
            fx.hover = Some(index);
            if !fx.selects.contains_key(&index) {
                fx.plays = fx.plays.wrapping_add(1).max(1);
                fx.selects.insert(index, fx.plays);
            }
        } else if fx.hover == Some(index) {
            fx.hover = None;
        }
        cx.notify();
    }

    /// The reaction on its way to the heart, then the burst around it.
    pub(super) fn story_flight_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let flight = self.stories.reaction_fx.flight.clone()?;
        let current = self.stories.viewer.current().map(|item| item.key());
        let heart = self.stories.reaction_fx.heart.get();
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(flight.started);
        let travel = if flight.from.is_some() {
            FLY
        } else {
            Duration::ZERO
        };
        // No ticks come to a window out of focus: it is over at once rather
        // than stopped in mid-air.
        let ticking = self.frame.window_active.get() || crate::ui::frame_clock::assume_active();
        if !ticking || current != Some(flight.story) || elapsed >= travel + BURST_LIMIT {
            self.defer_end_story_flight(flight.number, cx);
            return None;
        }
        let to = heart?.center();
        let at = |x: f32, y: f32| anchored().position(point(px(x), px(y)));
        // Opened during the flight, so it is there on landing. It holds its
        // first frame until then: a head starts with its first draw.
        let around = match &flight.choice {
            ReactionChoice::Emoji(emoji) => self
                .session()
                .and_then(|s| s.stickers.reaction_art.stickers(emoji))
                .and_then(|stickers| stickers.around.clone()),
            ReactionChoice::CustomEmoji(_) => None,
        };
        let burst = around.as_ref().map(|item| {
            let head = HeadId::of(Part::Chrome, ("story-burst", flight.number));
            let mode = PlayMode::Once(Rest::Last);
            let ask = ViewAsk::sticker(item.file_id, item.format, head, mode, BURST_SIDE);
            self.sticker_view(ask, cx)
        });
        self.request_animation_tick(60, cx);
        if let Some(from) = flight.from.filter(|_| elapsed < FLY) {
            let t = elapsed.as_secs_f32() / FLY.as_secs_f32();
            let side = PICKER_SIDE + (HEART_SIDE - PICKER_SIDE) * t;
            let x = f32::from(from.x) + (f32::from(to.x) - f32::from(from.x)) * t;
            let y = parabola(f32::from(from.y), f32::from(to.y), FLY_UP, t);
            return Some(
                at(x - side / 2., y - side / 2.)
                    .child(
                        div()
                            .debug_selector(|| "story-reaction-flight".into())
                            .size(px(side))
                            .child(self.story_reaction_picture(&flight.choice, side)),
                    )
                    .into_any_element(),
            );
        }
        // No effect, or it played out.
        let over = match &burst {
            None => true,
            Some(view) => view.as_ref().is_some_and(|view| view.ended() == Some(true)),
        };
        if over {
            self.defer_end_story_flight(flight.number, cx);
            return None;
        }
        let view = burst.flatten()?;
        Some(
            at(
                f32::from(to.x) - BURST_SIDE / 2.,
                f32::from(to.y) - BURST_SIDE / 2.,
            )
            .child(
                div()
                    .debug_selector(|| "story-reaction-burst".into())
                    .size(px(BURST_SIDE))
                    .child(crate::ui::anim_layer::frames(view).size_full()),
            )
            .into_any_element(),
        )
    }

    /// The flight `number` is over: the heart takes over.
    fn defer_end_story_flight(&self, number: u32, cx: &mut Context<Self>) {
        self.defer_screen(cx, move |this, cx| {
            let fx = &mut this.stories.reaction_fx;
            if fx.flight.as_ref().is_some_and(|f| f.number == number) {
                fx.flight = None;
                cx.notify();
            }
        });
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "reaction_fly_tests.rs"]
mod tests;
