//! The scene as a story draft keeps it, in tdesktop's draft shape
//! (`editor/scene/scene_draft.cpp`): a `scene` array of items with a
//! `kind`, the placement as eight numbers in `"p"`, colours as `#AARRGGBB`
//! and files as indexes into the draft's scene files. Around it Quill adds
//! `"v"` (tdesktop has no version), the Transform edits and the background,
//! which tdesktop keeps in the draft record next to the scene.
//!
//! Differences from tdesktop, all inside fields tdesktop does not read:
//! a stroke also keeps its pixel size (`"w"`, `"h"`), and a message names
//! its chat by TDLib chat id in `"peer"`.
#![deny(clippy::indexing_slicing)]

use super::item::*;
use super::{Background, MediaEdits, Rect, StoryScene};
use serde_json::{Map, Value, json};

/// The blob's version: bump when a field changes meaning.
pub const VERSION: i64 = 1;

fn placement_json(p: &Placement) -> Value {
    json!([
        p.x,
        p.y,
        p.rotation,
        p.scale,
        p.z,
        p.width,
        p.aspect,
        if p.flipped { 1 } else { 0 }
    ])
}

fn placement_from(value: Option<&Value>) -> Placement {
    let numbers: Vec<f64> = value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let at = |index: usize, fallback: f64| numbers.get(index).copied().unwrap_or(fallback);
    if numbers.len() < 7 {
        return Placement::centered(
            super::CANVAS_WIDTH / 2.0,
            super::CANVAS_HEIGHT / 2.0,
            super::geometry::default_item_width(),
            1.0,
            0.0,
        );
    }
    Placement {
        x: at(0, 0.0),
        y: at(1, 0.0),
        rotation: at(2, 0.0),
        scale: Some(at(3, 1.0)).filter(|scale| *scale > 0.0).unwrap_or(1.0),
        z: at(4, 0.0),
        width: at(5, 1.0).max(1.0),
        aspect: Some(at(6, 1.0))
            .filter(|aspect| *aspect > 0.0)
            .unwrap_or(1.0),
        flipped: at(7, 0.0) == 1.0,
    }
}

/// The draft's scene files: each file once, in order, so items name them
/// by index.
struct Files<'a> {
    names: Vec<&'a str>,
}

impl<'a> Files<'a> {
    fn index(&mut self, file: &'a SceneFile) -> String {
        let position = match self.names.iter().position(|name| *name == file.0) {
            Some(position) => position,
            None => {
                self.names.push(&file.0);
                self.names.len() - 1
            }
        };
        position.to_string()
    }
}

fn file_from(value: Option<&Value>, files: &[String]) -> Option<SceneFile> {
    let index: usize = value?.as_str()?.parse().ok()?;
    files.get(index).map(|path| SceneFile(path.clone()))
}

fn str_of(object: &Map<String, Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn f64_of(object: &Map<String, Value>, key: &str, fallback: f64) -> f64 {
    object.get(key).and_then(Value::as_f64).unwrap_or(fallback)
}

fn i64_of(object: &Map<String, Value>, key: &str) -> i64 {
    match object.get(key) {
        Some(Value::String(text)) => text.parse().unwrap_or_default(),
        Some(value) => value.as_i64().unwrap_or_default(),
        None => 0,
    }
}

fn bool_of(object: &Map<String, Value>, key: &str, fallback: bool) -> bool {
    match object.get(key) {
        Some(Value::Bool(value)) => *value,
        Some(value) => value.as_i64().map_or(fallback, |value| value != 0),
        None => fallback,
    }
}

fn color_of(object: &Map<String, Value>, key: &str, fallback: Rgba) -> Rgba {
    object
        .get(key)
        .and_then(Value::as_str)
        .and_then(Rgba::from_hex)
        .unwrap_or(fallback)
}

fn index_of<T: Copy + PartialEq>(all: &[T], value: T) -> i64 {
    all.iter()
        .position(|candidate| *candidate == value)
        .map_or(0, |index| index as i64)
}

fn pick<T: Copy + Default>(all: &[T], index: i64) -> T {
    usize::try_from(index)
        .ok()
        .and_then(|index| all.get(index).copied())
        .unwrap_or_default()
}

fn item_json<'a>(item: &'a Item, files: &mut Files<'a>) -> Value {
    let p = placement_json(&item.placement);
    match &item.kind {
        ItemKind::Sticker(sticker) => json!({
            "kind": "sticker",
            "doc": sticker.document_id,
            "set": sticker.set_name,
            "setId": sticker.set_id.to_string(),
            "setHash": sticker.set_hash.to_string(),
            "p": p,
        }),
        ItemKind::Text(text) => json!({
            "kind": "text",
            "text": text.text,
            "color": text.color.to_hex_argb(),
            "size": text.font_size,
            "style": index_of(&TextStyle::ALL, text.style),
            "typeface": index_of(&Typeface::ALL, text.typeface),
            "align": match text.align {
                Alignment::Center => 0,
                Alignment::Left => 1,
                Alignment::Right => 2,
            },
            "p": p,
        }),
        ItemKind::Shape(shape) => json!({
            "kind": "shape",
            "shape": index_of(&ShapeKind::ALL, shape.shape),
            "color": shape.color.to_hex_argb(),
            "stroke": shape.stroke,
            "fill": shape.fill,
            "bend": shape.bend,
            "p": p,
        }),
        ItemKind::Image(image) => json!({
            "kind": "image",
            "file": files.index(&image.file),
            "dpr": 1.0,
            "p": p,
        }),
        ItemKind::Line(line) => json!({
            "kind": "line",
            "file": files.index(&line.file),
            "dpr": 1.0,
            "z": item.placement.z,
            "pos": [line.left, line.top],
            "w": line.width,
            "h": line.height,
        }),
        ItemKind::Message(message) => json!({
            "kind": "message",
            "peer": message.chat_id.to_string(),
            "channelAccessHash": "0",
            "msgid": message.message_id,
            "dark": match message.dark {
                None => -1,
                Some(false) => 0,
                Some(true) => 1,
            },
            "back": message.links_back,
            "p": p,
        }),
        ItemKind::Video(video) => json!({
            "kind": "video",
            "file": files.index(&video.file),
            "duration": video.duration_ms,
            "round": video.round,
            "background": video.background,
            "locked": video.locked,
            "audio": video.has_audio,
            "from": video.from_ms,
            "till": video.till_ms,
            "vol": video.volume,
            "p": p,
        }),
        ItemKind::Link(link) => json!({
            "kind": "link",
            "preview": {
                "url": link.url,
                "name": link.name,
                "above": true,
                "large": false,
                "preview": false,
                "dark": false,
            },
            "style": link.style.to_draft(),
            "p": p,
        }),
        ItemKind::Reaction(reaction) => json!({
            "kind": "reaction",
            "reaction": match &reaction.reaction {
                ReactionId::Emoji(emoji) => json!({"emoji": emoji}),
                ReactionId::Custom(id) => json!({"custom": id}),
            },
            "dark": reaction.dark,
            "p": p,
        }),
        ItemKind::Location(location) => json!({
            "kind": "location",
            "loc": {
                "lat": location.lat,
                "lon": location.lon,
                "title": location.title,
                "address": location.address,
                "country": location.country_iso2,
                "city": location.city,
                "provider": "",
                "venueId": "",
                "venueType": "",
            },
            "style": location.style.to_draft(),
            "p": p,
        }),
        ItemKind::Weather(weather) => json!({
            "kind": "weather",
            "weather": {
                "emoji": weather.emoji,
                "celsius": weather.celsius,
                "color": weather.color.to_hex_argb(),
                "fahrenheit": weather.fahrenheit,
            },
            "p": p,
        }),
    }
}

/// tdesktop writes the items grouped by kind in this order.
fn kind_rank(kind: &ItemKind) -> u8 {
    match kind {
        ItemKind::Sticker(_) => 0,
        ItemKind::Text(_) => 1,
        ItemKind::Shape(_) => 2,
        ItemKind::Image(_) => 3,
        ItemKind::Line(_) => 4,
        ItemKind::Message(_) => 5,
        ItemKind::Video(_) => 6,
        ItemKind::Link(_) => 7,
        ItemKind::Reaction(_) => 8,
        ItemKind::Location(_) => 9,
        ItemKind::Weather(_) => 10,
    }
}

fn item_from(object: &Map<String, Value>, files: &[String]) -> Option<Item> {
    let mut placement = placement_from(object.get("p"));
    let kind = match object.get("kind")?.as_str()? {
        "sticker" => ItemKind::Sticker(StickerItem {
            document_id: i64_of(object, "doc"),
            file_id: 0,
            set_name: str_of(object, "set"),
            set_id: i64_of(object, "setId"),
            set_hash: i64_of(object, "setHash"),
        }),
        "text" => ItemKind::Text(TextItem {
            text: str_of(object, "text"),
            color: color_of(object, "color", Rgba::WHITE),
            font_size: f64_of(object, "size", 72.0).max(1.0),
            style: pick(&TextStyle::ALL, i64_of(object, "style")),
            typeface: pick(&Typeface::ALL, i64_of(object, "typeface")),
            align: pick(
                &[Alignment::Center, Alignment::Left, Alignment::Right],
                i64_of(object, "align"),
            ),
        }),
        "shape" => ItemKind::Shape(ShapeItem {
            shape: *ShapeKind::ALL
                .get(usize::try_from(i64_of(object, "shape")).unwrap_or(0))
                .unwrap_or(&ShapeKind::Circle),
            color: color_of(object, "color", Rgba::WHITE),
            stroke: f64_of(object, "stroke", 8.0),
            fill: bool_of(object, "fill", false),
            bend: f64_of(object, "bend", 0.0).clamp(-1.0, 1.0),
        }),
        "image" => ItemKind::Image(ImageItem {
            file: file_from(object.get("file"), files)?,
        }),
        "line" => {
            let pos: Vec<f64> = object
                .get("pos")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default();
            let width = u32::try_from(i64_of(object, "w")).unwrap_or(0);
            let height = u32::try_from(i64_of(object, "h")).unwrap_or(0);
            let left = pos.first().copied().unwrap_or(0.0);
            let top = pos.get(1).copied().unwrap_or(0.0);
            placement = Placement::centered(
                left + f64::from(width) / 2.0,
                top + f64::from(height) / 2.0,
                f64::from(width.max(1)),
                f64::from(height.max(1)) / f64::from(width.max(1)),
                f64_of(object, "z", 0.0),
            );
            ItemKind::Line(LineItem {
                file: file_from(object.get("file"), files)?,
                left,
                top,
                width,
                height,
            })
        }
        "message" => ItemKind::Message(MessageItem {
            chat_id: i64_of(object, "peer"),
            message_id: i64_of(object, "msgid"),
            dark: match i64_of(object, "dark") {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            },
            links_back: bool_of(object, "back", true),
        }),
        "video" => ItemKind::Video(VideoItem {
            file: file_from(object.get("file"), files)?,
            duration_ms: i64_of(object, "duration"),
            round: bool_of(object, "round", false),
            background: bool_of(object, "background", false),
            locked: bool_of(object, "locked", false),
            has_audio: bool_of(object, "audio", false),
            from_ms: i64_of(object, "from"),
            till_ms: i64_of(object, "till"),
            volume: f64_of(object, "vol", 1.0),
        }),
        "link" => {
            let preview = object.get("preview")?.as_object()?;
            ItemKind::Link(LinkItem {
                url: str_of(preview, "url"),
                name: str_of(preview, "name"),
                style: PillStyle::from_draft(i64_of(object, "style")),
            })
        }
        "reaction" => {
            let reaction = object.get("reaction")?.as_object()?;
            let id = match reaction.get("emoji").and_then(Value::as_str) {
                Some(emoji) => ReactionId::Emoji(emoji.to_owned()),
                None => ReactionId::Custom(i64_of(reaction, "custom")),
            };
            ItemKind::Reaction(ReactionItem {
                reaction: id,
                dark: bool_of(object, "dark", false),
            })
        }
        "location" => {
            let location = object.get("loc")?.as_object()?;
            ItemKind::Location(LocationItem {
                lat: f64_of(location, "lat", 0.0),
                lon: f64_of(location, "lon", 0.0),
                title: str_of(location, "title"),
                address: str_of(location, "address"),
                country_iso2: str_of(location, "country"),
                city: str_of(location, "city"),
                style: PillStyle::from_draft(i64_of(object, "style")),
            })
        }
        "weather" => {
            let weather = object.get("weather")?.as_object()?;
            ItemKind::Weather(WeatherItem {
                emoji: str_of(weather, "emoji"),
                celsius: f64_of(weather, "celsius", 0.0),
                color: color_of(weather, "color", Rgba::BLACK),
                fahrenheit: weather
                    .get("fahrenheit")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        }
        _ => return None,
    };
    Some(Item { placement, kind })
}

impl StoryScene {
    /// The draft blob and the files it names by index, in index order. The
    /// drafts store copies those files and gives their new paths back to
    /// `from_draft` in the same order.
    pub fn to_draft(&self) -> (Value, Vec<String>) {
        let mut files = Files { names: Vec::new() };
        let mut items = self.items();
        items.sort_by_key(|(_, item)| kind_rank(&item.kind));
        let scene: Vec<Value> = items
            .into_iter()
            .map(|(_, item)| item_json(item, &mut files))
            .collect();
        let edits = &self.edits;
        let mut edits_json = json!({
            "angle": edits.angle,
            "flipped": edits.flipped,
        });
        if let Some(rect) = edits.canvas_rect
            && let Some(object) = edits_json.as_object_mut()
        {
            object.insert("canvas".into(), json!([rect.x, rect.y, rect.w, rect.h]));
        }
        if edits.enhance > 0
            && let Some(object) = edits_json.as_object_mut()
        {
            object.insert("enhance".into(), json!(edits.enhance));
        }
        if let Some(trim) = edits.video
            && let Some(object) = edits_json.as_object_mut()
        {
            object.insert("from".into(), json!(trim.from_ms));
            object.insert("till".into(), json!(trim.till_ms));
            object.insert("vol".into(), json!(trim.volume));
        }
        let blob = json!({
            "v": VERSION,
            "scene": scene,
            "edits": edits_json,
            "bgTop": self.background.top.to_hex_argb(),
            "bgBottom": self.background.bottom.to_hex_argb(),
        });
        let names = files.names.into_iter().map(str::to_owned).collect();
        (blob, names)
    }

    /// The scene a draft saved. Items whose file is missing are left out;
    /// a blob of a newer version than this build reads is refused.
    pub fn from_draft(blob: &Value, files: &[String]) -> Option<StoryScene> {
        let object = blob.as_object()?;
        if object.get("v").and_then(Value::as_i64).unwrap_or(0) > VERSION {
            return None;
        }
        let mut scene = StoryScene::new();
        if let Some(edits) = object.get("edits").and_then(Value::as_object) {
            let canvas: Vec<f64> = edits
                .get("canvas")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default();
            scene.edits = MediaEdits {
                angle: (u16::try_from(i64_of(edits, "angle")).unwrap_or(0) / 90 * 90) % 360,
                flipped: bool_of(edits, "flipped", false),
                canvas_rect: match canvas.as_slice() {
                    [x, y, w, h] if *w > 0.0 && *h > 0.0 => Some(Rect {
                        x: *x,
                        y: *y,
                        w: *w,
                        h: *h,
                    }),
                    _ => None,
                },
                enhance: u8::try_from(i64_of(edits, "enhance").clamp(0, 100)).unwrap_or(0),
                video: edits
                    .contains_key("till")
                    .then(|| crate::story_video::VideoTrim {
                        from_ms: i64_of(edits, "from").max(0),
                        till_ms: i64_of(edits, "till").max(0),
                        volume: f64_of(edits, "vol", 1.0).clamp(0.0, 1.0),
                    }),
            };
        }
        scene.background = Background {
            top: color_of(object, "bgTop", Rgba::BLACK),
            bottom: color_of(object, "bgBottom", Rgba::BLACK),
        };
        let mut items: Vec<Item> = object
            .get("scene")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(Value::as_object)
                    .filter_map(|entry| item_from(entry, files))
                    .collect()
            })
            .unwrap_or_default();
        items.sort_by(|a, b| a.placement.z.total_cmp(&b.placement.z));
        for item in items {
            scene.restore(item);
        }
        Some(scene)
    }
}
