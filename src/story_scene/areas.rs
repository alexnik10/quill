//! The story areas a scene posts (tdesktop `editor_story_areas.cpp`,
//! `api_stories.cpp` `MediaAreasToMTP`): every link, location, weather,
//! suggested reaction and channel post item becomes an `inputStoryArea`
//! at its rectangle, as percentages of the canvas.
#![deny(clippy::indexing_slicing)]

use super::item::{Item, ItemKind, ReactionId};
use super::{CANVAS_HEIGHT, CANVAS_WIDTH, StoryScene};
use serde_json::{Value, json};

/// Pill corners, as a share of the pill's height (`kPillRadiusRatio`).
const PILL_RADIUS_RATIO: f64 = 0.2;

/// `areaPosition` for an item: centre and size in percent, the radius in
/// percent of the canvas width.
fn position(item: &Item, rounded: bool) -> Value {
    let p = &item.placement;
    let (w, h) = p.size();
    let radius = if rounded {
        PILL_RADIUS_RATIO * h / CANVAS_WIDTH * 100.0
    } else {
        0.0
    };
    json!({
        "@type": "areaPosition",
        "x_percentage": (p.x / CANVAS_WIDTH).clamp(0.0, 1.0) * 100.0,
        "y_percentage": (p.y / CANVAS_HEIGHT).clamp(0.0, 1.0) * 100.0,
        "width_percentage": (w / CANVAS_WIDTH).min(1.0) * 100.0,
        "height_percentage": (h / CANVAS_HEIGHT).min(1.0) * 100.0,
        "rotation_angle": p.rotation.rem_euclid(360.0),
        "corner_radius_percentage": radius,
    })
}

fn reaction_type(reaction: &ReactionId) -> Value {
    match reaction {
        ReactionId::Emoji(emoji) => json!({"@type": "reactionTypeEmoji", "emoji": emoji}),
        ReactionId::Custom(id) => {
            json!({"@type": "reactionTypeCustomEmoji", "custom_emoji_id": id.to_string()})
        }
    }
}

/// Which list an area goes in; tdesktop sends reactions, links,
/// locations, weather, then channel posts.
fn order(kind: &ItemKind) -> Option<u8> {
    match kind {
        ItemKind::Reaction(_) => Some(0),
        ItemKind::Link(_) => Some(1),
        ItemKind::Location(_) => Some(2),
        ItemKind::Weather(_) => Some(3),
        ItemKind::Message(message) if message.links_back => Some(4),
        _ => None,
    }
}

fn area(item: &Item) -> Option<Value> {
    let kind = match &item.kind {
        ItemKind::Reaction(reaction) => json!({
            "@type": "inputStoryAreaTypeSuggestedReaction",
            "reaction_type": reaction_type(&reaction.reaction),
            "is_dark": reaction.dark,
            "is_flipped": item.placement.flipped,
        }),
        ItemKind::Link(link) => json!({
            "@type": "inputStoryAreaTypeLink",
            "url": link.url,
        }),
        ItemKind::Location(location) => {
            let mut area = json!({
                "@type": "inputStoryAreaTypeLocation",
                "location": {
                    "@type": "location",
                    "latitude": location.lat,
                    "longitude": location.lon,
                    "horizontal_accuracy": 0.0,
                },
            });
            // The address is optional; TDLib wants a country code in one.
            if !location.country_iso2.is_empty()
                && let Some(fields) = area.as_object_mut()
            {
                fields.insert(
                    "address".to_owned(),
                    json!({
                        "@type": "locationAddress",
                        "country_code": location.country_iso2,
                        "state": "",
                        "city": location.city,
                        "street": "",
                    }),
                );
            }
            area
        }
        ItemKind::Weather(weather) => json!({
            "@type": "inputStoryAreaTypeWeather",
            "temperature": (weather.celsius * 1000.0).round() / 1000.0,
            "emoji": weather.emoji,
            "background_color": weather.color.to_argb_i32(),
        }),
        ItemKind::Message(message) if message.links_back => json!({
            "@type": "inputStoryAreaTypeMessage",
            "chat_id": message.chat_id,
            "message_id": message.message_id,
        }),
        _ => return None,
    };
    let rounded = matches!(item.kind, ItemKind::Location(_) | ItemKind::Weather(_));
    Some(json!({
        "@type": "inputStoryArea",
        "position": position(item, rounded),
        "type": kind,
    }))
}

/// `inputStoryAreas` for `postStory` / `editStory`.
pub fn collect(scene: &StoryScene) -> Value {
    let mut found: Vec<(u8, Value)> = scene
        .items()
        .into_iter()
        .filter_map(|(_, item)| Some((order(&item.kind)?, area(item)?)))
        .collect();
    // Stable: z order within each list, as tdesktop walks the scene.
    found.sort_by_key(|(order, _)| *order);
    json!({
        "@type": "inputStoryAreas",
        "areas": found.into_iter().map(|(_, area)| area).collect::<Vec<_>>(),
    })
}
