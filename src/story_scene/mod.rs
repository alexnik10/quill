//! The story editor's scene (tdesktop `editor/scene/scene.cpp`): the items on
//! the 1080x1920 story canvas and the one log that undo and redo walk.
//!
//! tdesktop keeps every added item and every recorded action in one list
//! numbered by creation. Undo takes the highest-numbered entry that is
//! applied, redo the lowest that is undone, and adding anything drops every
//! undone entry. A deleted item is gone for good (tdesktop does not undo a
//! delete either); a text, style or colour edit changes its item in place
//! with no entry. Pure: no GPUI, no files.
#![deny(clippy::indexing_slicing)]

pub mod areas;
pub mod draft;
pub mod geometry;
pub mod item;

#[cfg(test)]
mod tests;

pub use item::*;

/// The story canvas, in pixels (`kStoryPhotoWidth/Height`).
pub const CANVAS_WIDTH: f64 = 1080.0;
pub const CANVAS_HEIGHT: f64 = 1920.0;
/// The first item's z; the background video sits just under it.
pub const ITEMS_BASE_Z: f64 = 9000.0;

/// An entry's place in the log: creation order, never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryNumber(pub u64);

/// Where an entry stands in the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryStatus {
    /// On the canvas (an item) or in effect (an action).
    Applied,
    /// Taken back by undo; redo brings it back.
    Undone,
    /// Deleted, or dropped from the redo list: never comes back.
    Removed,
}

/// One gesture's change of an item's placement.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacementChange {
    pub item: EntryNumber,
    pub before: Placement,
    pub after: Placement,
}

/// An eraser stroke's change of one paint stroke: the pixels it had and
/// the pixels it has now.
#[derive(Debug, Clone, PartialEq)]
pub struct EraseChange {
    pub item: EntryNumber,
    pub before: LineItem,
    pub after: LineItem,
}

/// A recorded change that is not an item of its own.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// One press-to-release gesture that moved, turned or resized items.
    Placement(Vec<PlacementChange>),
    /// Ctrl+] or Ctrl+[: two items traded their z.
    ZSwap { a: EntryNumber, b: EntryNumber },
    /// One eraser stroke.
    Erase(Vec<EraseChange>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum EntryBody {
    Item(Item),
    Action(Action),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub number: EntryNumber,
    pub status: EntryStatus,
    pub body: EntryBody,
}

/// A rectangle on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// What Transform mode did to the picked photo (tdesktop
/// `PhotoModifications`): quarter turns, mirror, where it sits on the
/// canvas, and Enhance.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MediaEdits {
    /// 0, 90, 180 or 270.
    pub angle: u16,
    pub flipped: bool,
    /// The photo's rectangle on the canvas once panned or zoomed; `None`
    /// keeps the fitted placement.
    pub canvas_rect: Option<Rect>,
    /// 0..=100.
    pub enhance: u8,
    /// A video story: the kept range and the volume (tdesktop's draft
    /// `from`, `till` and `vol`).
    pub video: Option<crate::story_video::VideoTrim>,
}

impl MediaEdits {
    /// A quarter turn clockwise.
    pub fn rotate(&mut self) {
        self.angle = (self.angle + 90) % 360;
    }
}

/// The canvas behind the media: the picked photo's dominant colour, or the
/// repost gradient.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Background {
    pub top: Rgba,
    pub bottom: Rgba,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            top: Rgba::BLACK,
            bottom: Rgba::BLACK,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoryScene {
    pub edits: MediaEdits,
    pub background: Background,
    entries: Vec<Entry>,
    next_number: u64,
    next_z: f64,
}

impl Default for StoryScene {
    fn default() -> Self {
        Self {
            edits: MediaEdits::default(),
            background: Background::default(),
            entries: Vec::new(),
            next_number: 1,
            next_z: ITEMS_BASE_Z,
        }
    }
}

impl StoryScene {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(&mut self, body: EntryBody) -> EntryNumber {
        // A new entry ends the redo list (`clearRedoList`).
        for entry in &mut self.entries {
            if entry.status == EntryStatus::Undone {
                entry.status = EntryStatus::Removed;
            }
        }
        let number = EntryNumber(self.next_number);
        self.next_number += 1;
        self.entries.push(Entry {
            number,
            status: EntryStatus::Applied,
            body,
        });
        number
    }

    fn take_z(&mut self) -> f64 {
        let z = self.next_z;
        self.next_z += 1.0;
        z
    }

    /// Add an item on top of everything (the background video goes under
    /// everything instead). Its z is assigned here.
    pub fn add(&mut self, mut item: Item) -> EntryNumber {
        item.placement.z = if item.kind.is_background() {
            ITEMS_BASE_Z - 1.0
        } else {
            self.take_z()
        };
        self.push(EntryBody::Item(item))
    }

    /// Put an item back as it was saved (a draft), keeping its z.
    pub fn restore(&mut self, item: Item) -> EntryNumber {
        if !item.kind.is_background() && item.placement.z >= self.next_z {
            self.next_z = item.placement.z.floor() + 1.0;
        }
        self.push(EntryBody::Item(item))
    }

    fn entry(&self, number: EntryNumber) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.number == number)
    }

    fn entry_mut(&mut self, number: EntryNumber) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.number == number)
    }

    /// The item, while it is on the canvas.
    pub fn item(&self, number: EntryNumber) -> Option<&Item> {
        match self.entry(number) {
            Some(Entry {
                status: EntryStatus::Applied,
                body: EntryBody::Item(item),
                ..
            }) => Some(item),
            _ => None,
        }
    }

    /// Change an item in place (its text, style or colour): no log entry,
    /// as in tdesktop.
    pub fn item_mut(&mut self, number: EntryNumber) -> Option<&mut Item> {
        match self.entry_mut(number) {
            Some(Entry {
                status: EntryStatus::Applied,
                body: EntryBody::Item(item),
                ..
            }) => Some(item),
            _ => None,
        }
    }

    /// The items on the canvas, bottom first.
    pub fn items(&self) -> Vec<(EntryNumber, &Item)> {
        let mut items: Vec<(EntryNumber, &Item)> = self
            .entries
            .iter()
            .filter_map(|entry| match (&entry.status, &entry.body) {
                (EntryStatus::Applied, EntryBody::Item(item)) => Some((entry.number, item)),
                _ => None,
            })
            .collect();
        items.sort_by(|a, b| {
            a.1.placement
                .z
                .total_cmp(&b.1.placement.z)
                .then(a.0.cmp(&b.0))
        });
        items
    }

    /// No items on the canvas.
    pub fn is_empty(&self) -> bool {
        self.items().is_empty()
    }

    pub fn background_video(&self) -> Option<(EntryNumber, &VideoItem)> {
        self.items()
            .into_iter()
            .find_map(|(number, item)| match &item.kind {
                ItemKind::Video(video) if video.background => Some((number, video)),
                _ => None,
            })
    }

    /// Bring an item to the front, as every press on it does. Not logged on
    /// its own: the gesture's placement change carries it.
    pub fn raise_to_top(&mut self, number: EntryNumber) {
        let background = self
            .item(number)
            .is_none_or(|item| item.kind.is_background());
        if background {
            return;
        }
        let z = self.take_z();
        if let Some(item) = self.item_mut(number) {
            item.placement.z = z;
        }
    }

    /// Move an item during a gesture; `commit_placements` logs the gesture.
    pub fn set_placement(&mut self, number: EntryNumber, placement: Placement) {
        if let Some(item) = self.item_mut(number) {
            item.placement = placement;
        }
    }

    /// End a gesture that started with `before`: one log entry for every
    /// item whose placement changed, none when nothing moved.
    pub fn commit_placements(&mut self, before: &[(EntryNumber, Placement)]) -> bool {
        let changes: Vec<PlacementChange> = before
            .iter()
            .filter_map(|(number, before)| {
                let after = self.item(*number)?.placement;
                (after != *before).then_some(PlacementChange {
                    item: *number,
                    before: *before,
                    after,
                })
            })
            .collect();
        if changes.is_empty() {
            return false;
        }
        self.push(EntryBody::Action(Action::Placement(changes)));
        true
    }

    /// Ctrl+] (`up`) or Ctrl+[: trade z with the nearest item above or
    /// below, background excluded. Logged.
    pub fn swap_z(&mut self, number: EntryNumber, up: bool) -> bool {
        let Some(z) = self
            .item(number)
            .filter(|item| !item.kind.is_background())
            .map(|item| item.placement.z)
        else {
            return false;
        };
        let neighbour = self
            .items()
            .into_iter()
            .filter(|(other, item)| {
                *other != number
                    && !item.kind.is_background()
                    && if up {
                        item.placement.z > z
                    } else {
                        item.placement.z < z
                    }
            })
            .min_by(|a, b| {
                (a.1.placement.z - z)
                    .abs()
                    .total_cmp(&(b.1.placement.z - z).abs())
            })
            .map(|(other, _)| other);
        let Some(other) = neighbour else {
            return false;
        };
        self.trade_z(number, other);
        self.push(EntryBody::Action(Action::ZSwap {
            a: number,
            b: other,
        }));
        true
    }

    fn trade_z(&mut self, a: EntryNumber, b: EntryNumber) {
        let (Some(za), Some(zb)) = (
            self.item(a).map(|item| item.placement.z),
            self.item(b).map(|item| item.placement.z),
        ) else {
            return;
        };
        if let Some(item) = self.item_mut(a) {
            item.placement.z = zb;
        }
        if let Some(item) = self.item_mut(b) {
            item.placement.z = za;
        }
    }

    /// Delete an item. Not undoable, as in tdesktop.
    pub fn remove(&mut self, number: EntryNumber) {
        if let Some(entry) = self.entry_mut(number)
            && matches!(entry.body, EntryBody::Item(_))
        {
            entry.status = EntryStatus::Removed;
        }
    }

    /// Ctrl+D: the same item, offset by a third of its size, on top.
    pub fn duplicate(&mut self, number: EntryNumber) -> Option<EntryNumber> {
        let mut copy = self.item(number)?.clone();
        if copy.kind.is_background() || !copy.kind.selectable() {
            return None;
        }
        let (w, h) = copy.placement.size();
        copy.placement.x += (w / 3.0).trunc();
        copy.placement.y += (h / 3.0).trunc();
        Some(self.add(copy))
    }

    /// One eraser stroke: the strokes it cut now hold `after`.
    pub fn erase(&mut self, changes: Vec<EraseChange>) {
        if changes.is_empty() {
            return;
        }
        for change in &changes {
            if let Some(Item {
                kind: ItemKind::Line(line),
                ..
            }) = self.item_mut(change.item)
            {
                *line = change.after.clone();
            }
        }
        self.push(EntryBody::Action(Action::Erase(changes)));
    }

    pub fn can_undo(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.status == EntryStatus::Applied)
    }

    pub fn can_redo(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.status == EntryStatus::Undone)
    }

    /// Take back the newest applied entry.
    pub fn undo(&mut self) -> bool {
        let Some(index) = self
            .entries
            .iter()
            .rposition(|entry| entry.status == EntryStatus::Applied)
        else {
            return false;
        };
        let Some(entry) = self.entries.get_mut(index) else {
            return false;
        };
        entry.status = EntryStatus::Undone;
        if let EntryBody::Action(action) = entry.body.clone() {
            self.run(&action, false);
        }
        true
    }

    /// Bring back the oldest undone entry.
    pub fn redo(&mut self) -> bool {
        let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.status == EntryStatus::Undone)
        else {
            return false;
        };
        let Some(entry) = self.entries.get_mut(index) else {
            return false;
        };
        entry.status = EntryStatus::Applied;
        if let EntryBody::Action(action) = entry.body.clone() {
            self.run(&action, true);
        }
        true
    }

    fn run(&mut self, action: &Action, forward: bool) {
        match action {
            Action::Placement(changes) => {
                for change in changes {
                    let placement = if forward { change.after } else { change.before };
                    self.set_placement(change.item, placement);
                }
            }
            Action::ZSwap { a, b } => self.trade_z(*a, *b),
            Action::Erase(changes) => {
                for change in changes {
                    if let Some(Item {
                        kind: ItemKind::Line(line),
                        ..
                    }) = self.item_mut(change.item)
                    {
                        *line = if forward {
                            change.after.clone()
                        } else {
                            change.before.clone()
                        };
                    }
                }
            }
        }
    }

    /// Every file the scene's items draw from, in item order.
    pub fn files(&self) -> Vec<&SceneFile> {
        self.items()
            .into_iter()
            .filter_map(|(_, item)| match &item.kind {
                ItemKind::Image(image) => Some(&image.file),
                ItemKind::Line(line) => Some(&line.file),
                ItemKind::Video(video) => Some(&video.file),
                _ => None,
            })
            .collect()
    }

    /// The post has to be a video: a video item is on the canvas.
    pub fn is_animated(&self) -> bool {
        self.items().iter().any(|(_, item)| item.kind.animated())
    }
}
