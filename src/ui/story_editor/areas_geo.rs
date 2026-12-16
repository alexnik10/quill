//! The location pill: the map picker opened for the story, and the place
//! it returns put on the canvas (tdesktop `StickersPanelController`
//! location button, "Change Location").
#![deny(clippy::indexing_slicing)]

use super::Panel;
use crate::ui::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::location_picker::{GeoPoint, PickerUse};
use quill::story_scene::{EntryNumber, ItemKind, LocationItem, PillStyle};

impl QuillApp {
    /// The map picker for a new location pill, or for the one `editing`.
    pub(super) fn pick_story_location(
        &mut self,
        editing: Option<EntryNumber>,
        cx: &mut Context<Self>,
    ) {
        let Some(me) = self.session().and_then(|session| session.my_user_id) else {
            self.set_note(StatusNote::error(tr(
                keys::Q_OPS_SHARING_NEEDS_A_LIVE_CONNECTION,
            )));
            cx.notify();
            return;
        };
        if self.story_editor_panel_active() {
            self.close_media_panel(cx);
        }
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        editor.panel = Panel::None;
        let purpose = PickerUse::Story {
            composer: editor.composer_id,
            editing,
        };
        self.open_location_picker_for(ChatId(me), purpose, cx);
    }

    /// The picker's choice: a venue (its title) or the pin's place (its
    /// address, when one was found). The pill shows the title, else the
    /// first part of the address, else the coordinates.
    pub(in crate::ui) fn story_location_picked(
        &mut self,
        purpose: PickerUse,
        point: GeoPoint,
        title: String,
        place: quill::location_picker::GeoAddress,
        cx: &mut Context<Self>,
    ) {
        let quill::location_picker::GeoAddress {
            name: address,
            country_iso2,
            city,
        } = place;
        let PickerUse::Story { composer, editing } = purpose else {
            return;
        };
        let Some(editor) = self
            .stories
            .editor
            .as_deref_mut()
            .filter(|editor| editor.composer_id == composer)
        else {
            return;
        };
        let title = if title.trim().is_empty() {
            address
                .split(',')
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned()
        } else {
            title
        };
        let style = editing
            .and_then(|number| match &editor.scene.item(number)?.kind {
                ItemKind::Location(location) => Some(location.style),
                _ => None,
            })
            .unwrap_or(PillStyle::SemiTransparent);
        let kind = ItemKind::Location(LocationItem {
            lat: point.latitude(),
            lon: point.longitude(),
            title,
            address,
            country_iso2,
            city,
            style,
        });
        match editing {
            Some(number) => editor.replace_area(number, kind),
            None => {
                editor.add_area(kind);
            }
        }
        cx.notify();
    }
}

/// Where the editor's Weather button stands before it asks the session's
/// weather bot (that ask, with its request, lives in `LocationSharing`).
#[derive(Default)]
pub(super) enum WeatherFetch {
    #[default]
    Idle,
    /// The system location lookup; dropping it cancels it.
    Locating { _locate: Task<()> },
}

/// Fahrenheit where tdesktop shows it: the US, the Bahamas, the Cayman
/// Islands, Liberia and Belize.
fn fahrenheit_here() -> bool {
    crate::ui::location_picker::system_country()
        .is_some_and(|iso| ["US", "BS", "KY", "LR", "BZ"].contains(&iso.to_uppercase().as_str()))
}

impl QuillApp {
    /// The Weather button's preview (tdesktop shows 🌤 and 24 degrees until
    /// a forecast was fetched).
    pub(super) fn story_weather_chip_label(&self) -> String {
        let sample = quill::story_scene::WeatherItem {
            emoji: "🌤".to_owned(),
            celsius: 24.0,
            color: quill::story_scene::Rgba::BLACK,
            fahrenheit: fahrenheit_here(),
        };
        format!(
            "{} {}",
            sample.emoji,
            super::areas_draw::weather_label(&sample)
        )
    }

    /// Weather: for the first location pill's place, else where the
    /// person is (one weather item per story, as in tdesktop).
    pub(super) fn add_story_weather(&mut self, cx: &mut Context<Self>) {
        if self.story_editor_panel_active() {
            self.close_media_panel(cx);
        }
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        editor.panel = Panel::None;
        let existing = editor
            .scene
            .items()
            .into_iter()
            .find(|(_, item)| matches!(item.kind, ItemKind::Weather(_)))
            .map(|(number, _)| number);
        if let Some(number) = existing {
            editor.select(number);
            cx.notify();
            return;
        }
        let locating = matches!(editor.weather, WeatherFetch::Locating { .. });
        let composer = editor.composer_id;
        if locating || self.story_weather_asked(composer) {
            return;
        }
        let Some(editor) = self.stories.editor.as_deref_mut() else {
            return;
        };
        let place = editor
            .scene
            .items()
            .into_iter()
            .find_map(|(_, item)| match &item.kind {
                ItemKind::Location(location) => GeoPoint::new(location.lat, location.lon),
                _ => None,
            });
        match place {
            Some(point) => self.ask_story_weather(point, cx),
            None => {
                let task = self.locate_then(cx, |this, outcome, cx| match outcome {
                    quill::location_picker::GeoOutcome::Found(point) => {
                        this.ask_story_weather(point, cx)
                    }
                    _ => this.story_weather_failed(cx),
                });
                if let Some(editor) = self.stories.editor.as_deref_mut() {
                    editor.weather = WeatherFetch::Locating { _locate: task };
                }
            }
        }
    }

    fn ask_story_weather(&mut self, point: GeoPoint, cx: &mut Context<Self>) {
        let me = self.session().and_then(|session| session.my_user_id);
        let Some(composer) = self.stories.editor.as_deref().map(|e| e.composer_id) else {
            return;
        };
        let Some(me) = me else {
            self.story_weather_failed(cx);
            return;
        };
        let now = quill::clock::SystemTime::now()
            .duration_since(quill::clock::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        let asked = match self.live.as_mut() {
            Some(live) => {
                live.driver
                    .session
                    .location
                    .ask_weather(composer, ChatId(me), point, now);
                live.driver.pump_location_picker().is_ok()
            }
            None => match self.demo_session.as_mut() {
                Some(session) => {
                    session
                        .location
                        .ask_weather(composer, ChatId(me), point, now);
                    crate::ui::location_picker::pump_demo(self);
                    true
                }
                None => false,
            },
        };
        if !asked {
            self.story_weather_failed(cx);
            return;
        }
        if let Some(editor) = self.stories.editor.as_deref_mut() {
            editor.weather = WeatherFetch::Idle;
        }
        cx.notify();
    }

    /// The session's weather bot is being asked for this editor.
    fn story_weather_asked(&self, composer: u64) -> bool {
        match self.live.as_ref() {
            Some(live) => live.driver.session.location.weather_pending_for(composer),
            None => self
                .demo_session
                .as_ref()
                .is_some_and(|session| session.location.weather_pending_for(composer)),
        }
    }

    fn story_weather_failed(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.stories.editor.as_deref_mut() {
            editor.weather = WeatherFetch::Idle;
        }
        self.set_note(StatusNote::error(tr(keys::STORY_WEATHER_FAILED)));
        cx.notify();
    }

    /// Each frame: the weather bot's answer for this editor becomes the
    /// weather pill; an answer for an editor that is gone is dropped.
    pub(in crate::ui) fn story_weather_upkeep(&mut self, cx: &mut Context<Self>) {
        let answer = match self.live.as_mut() {
            Some(live) => live.driver.session.location.take_weather_answer(),
            None => self
                .demo_session
                .as_mut()
                .and_then(|session| session.location.take_weather_answer()),
        };
        let Some((composer, weather)) = answer else {
            return;
        };
        let Some(editor) = self
            .stories
            .editor
            .as_deref_mut()
            .filter(|editor| editor.composer_id == composer)
        else {
            return;
        };
        editor.weather = WeatherFetch::Idle;
        match weather {
            Some(info) => {
                editor.add_area(ItemKind::Weather(quill::story_scene::WeatherItem {
                    emoji: info.emoji,
                    celsius: info.celsius,
                    color: quill::story_scene::Rgba::BLACK,
                    fahrenheit: fahrenheit_here(),
                }));
                cx.notify();
            }
            None => self.story_weather_failed(cx),
        }
    }
}
