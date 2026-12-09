//! Area items on the canvas (tdesktop `scene_item_link.cpp`,
//! `scene_item_location.cpp`, `scene_item_weather.cpp`,
//! `scene_item_reaction.cpp`): adding one at its natural size, changing
//! what it shows, and the click that turns its style.
#![deny(clippy::indexing_slicing)]

use super::StoryEditor;
use super::areas_draw::natural_size;
use quill::story_scene::{EntryNumber, ItemKind, ReactionId, WeatherItem};

impl StoryEditor {
    /// A link, location, weather or reaction item.
    pub(super) fn is_area(&self, number: EntryNumber) -> bool {
        self.scene.item(number).is_some_and(|item| {
            matches!(
                item.kind,
                ItemKind::Link(_)
                    | ItemKind::Location(_)
                    | ItemKind::Weather(_)
                    | ItemKind::Reaction(_)
            )
        })
    }

    /// A new area item in the middle of the media, selected.
    pub(super) fn add_area(&mut self, kind: ItemKind) -> Option<EntryNumber> {
        let (w, h) = natural_size(&kind)?;
        let number = self.add_centered(kind, h / w.max(1.0), w);
        self.trim_cache();
        Some(number)
    }

    /// Show `kind` in an existing area item: its shape follows the new
    /// content, its centre, turn and scale stay.
    pub(super) fn replace_area(&mut self, number: EntryNumber, kind: ItemKind) {
        let Some((w, h)) = natural_size(&kind) else {
            return;
        };
        if let Some(item) = self.scene.item_mut(number) {
            item.kind = kind;
            item.placement.width = w;
            item.placement.aspect = h / w.max(1.0);
        }
        self.last_cycle = None;
        self.trim_cache();
    }

    /// The reaction a reaction item suggests.
    pub(super) fn set_reaction(&mut self, number: EntryNumber, reaction: ReactionId) {
        if let Some(item) = self.scene.item_mut(number)
            && let ItemKind::Reaction(bubble) = &mut item.kind
        {
            bubble.reaction = reaction;
        }
        self.trim_cache();
    }

    /// A click on the selected pill: links go Framed, Semi-transparent,
    /// Opaque; locations through all four; weather through its three
    /// colours. Not logged, as in tdesktop.
    pub(super) fn cycle_area_style(&mut self, number: EntryNumber) {
        let Some(item) = self.scene.item_mut(number) else {
            return;
        };
        let before = item.kind.clone();
        match &mut item.kind {
            ItemKind::Link(link) => link.style = link.style.next_link(),
            ItemKind::Location(location) => location.style = location.style.next_location(),
            ItemKind::Weather(weather) => weather.color = WeatherItem::next_color(weather.color),
            _ => return,
        }
        self.last_cycle = Some((number, before));
    }

    /// Put back the style the first click of a double click turned.
    pub(super) fn undo_area_cycle(&mut self, number: EntryNumber) {
        if let Some((cycled, before)) = self.last_cycle.take()
            && cycled == number
            && let Some(item) = self.scene.item_mut(number)
        {
            item.kind = before;
        }
    }
}
