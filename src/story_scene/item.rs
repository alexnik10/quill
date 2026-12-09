//! The kinds of things a story scene holds and how each is placed
//! (tdesktop `editor/scene/scene_item_*.h`). Every number is in canvas
//! pixels of the 1080x1920 story.

/// Where an item sits: its centre, turn, size and stacking. The same
/// eight numbers tdesktop's draft writes as `"p"` (`scene_draft.cpp`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub x: f64,
    pub y: f64,
    /// Degrees, clockwise.
    pub rotation: f64,
    /// Extra scale over `width` (tdesktop's QGraphicsItem scale).
    pub scale: f64,
    pub z: f64,
    /// Width of the item's rectangle before `scale`.
    pub width: f64,
    /// Height over width.
    pub aspect: f64,
    pub flipped: bool,
}

impl Placement {
    pub fn centered(x: f64, y: f64, width: f64, aspect: f64, z: f64) -> Self {
        Self {
            x,
            y,
            rotation: 0.0,
            scale: 1.0,
            z,
            width,
            aspect,
            flipped: false,
        }
    }

    /// Width and height on the canvas, `scale` included.
    pub fn size(&self) -> (f64, f64) {
        let w = self.width * self.scale;
        (w, w * self.aspect)
    }
}

/// An RGBA colour, straight alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const WHITE: Rgba = Rgba::rgb(255, 255, 255);
    pub const BLACK: Rgba = Rgba::rgb(0, 0, 0);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    /// `0.2126 R + 0.7152 G + 0.0722 B`, 0..1 (tdesktop text and weather).
    pub fn brightness(&self) -> f64 {
        (0.2126 * f64::from(self.r) + 0.7152 * f64::from(self.g) + 0.0722 * f64::from(self.b))
            / 255.0
    }

    /// `#AARRGGBB`, as Qt's `HexArgb` names a colour in the draft.
    pub fn to_hex_argb(&self) -> String {
        format!("#{:02x}{:02x}{:02x}{:02x}", self.a, self.r, self.g, self.b)
    }

    /// `#AARRGGBB` or `#RRGGBB`.
    pub fn from_hex(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        let value = u32::from_str_radix(hex, 16).ok()?;
        let byte = |shift: u32| ((value >> shift) & 0xff) as u8;
        match hex.len() {
            8 => Some(Self {
                a: byte(24),
                r: byte(16),
                g: byte(8),
                b: byte(0),
            }),
            6 => Some(Self::rgb(byte(16), byte(8), byte(0))),
            _ => None,
        }
    }

    /// The `int32` ARGB TDLib takes for a weather area's background.
    pub fn to_argb_i32(&self) -> i32 {
        i32::from_be_bytes([self.a, self.r, self.g, self.b])
    }
}

/// tdesktop `TextStyle`, in its serialized order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextStyle {
    Framed,
    SemiTransparent,
    #[default]
    Plain,
    Opaque,
}

impl TextStyle {
    pub const ALL: [TextStyle; 4] = [
        TextStyle::Framed,
        TextStyle::SemiTransparent,
        TextStyle::Plain,
        TextStyle::Opaque,
    ];
}

/// tdesktop `TextTypeface`, in its serialized order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Typeface {
    #[default]
    Default,
    Italic,
    Serif,
    Condensed,
    Monospace,
}

impl Typeface {
    pub const ALL: [Typeface; 5] = [
        Typeface::Default,
        Typeface::Italic,
        Typeface::Serif,
        Typeface::Condensed,
        Typeface::Monospace,
    ];
}

/// tdesktop `TextAlignment`, in its serialized order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Alignment {
    #[default]
    Center,
    Left,
    Right,
}

impl Alignment {
    /// The align button's cycle: left, centre, right.
    pub fn next(self) -> Self {
        match self {
            Alignment::Left => Alignment::Center,
            Alignment::Center => Alignment::Right,
            Alignment::Right => Alignment::Left,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextItem {
    /// `\n` separates lines; emoji are plain characters.
    pub text: String,
    pub color: Rgba,
    /// Font pixel size on the canvas; a handle resize folds into it.
    pub font_size: f64,
    pub style: TextStyle,
    pub typeface: Typeface,
    pub align: Alignment,
}

/// A sticker or custom emoji, by its document (tdesktop stores the id and
/// its set, and fetches the set again when the file is gone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StickerItem {
    pub document_id: i64,
    /// Local file id in this session, when known; not saved in drafts.
    pub file_id: i32,
    pub set_name: String,
    pub set_id: i64,
    pub set_hash: i64,
}

/// A picture: a pasted or picked photo, or a Unicode emoji drawn as one.
/// `file` names it among the scene's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageItem {
    pub file: SceneFile,
}

/// A finished paint or blur stroke: its pixels (a PNG among the scene's
/// files) and its top-left corner. Strokes are never selected or moved.
#[derive(Debug, Clone, PartialEq)]
pub struct LineItem {
    pub file: SceneFile,
    pub left: f64,
    pub top: f64,
    pub width: u32,
    pub height: u32,
}

/// tdesktop `ShapeType`, in its serialized order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Circle,
    Rectangle,
    Star,
    Bubble,
    Arrow,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 5] = [
        ShapeKind::Circle,
        ShapeKind::Rectangle,
        ShapeKind::Star,
        ShapeKind::Bubble,
        ShapeKind::Arrow,
    ];

    /// Height over width of a new shape (`kStarBoxHeight / kStarBoxWidth`
    /// for the star).
    pub fn aspect(self) -> f64 {
        match self {
            ShapeKind::Star => 1.809_017 / 1.902_113,
            ShapeKind::Arrow => 0.3,
            ShapeKind::Circle | ShapeKind::Rectangle | ShapeKind::Bubble => 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeItem {
    pub shape: ShapeKind,
    pub color: Rgba,
    pub stroke: f64,
    /// Filled instead of outlined; arrows ignore it.
    pub fill: bool,
    /// Arrow shaft bend, -1..1.
    pub bend: f64,
}

/// A video on the canvas: the picked story video (the background), a GIF
/// or a recorded round video.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoItem {
    pub file: SceneFile,
    pub duration_ms: i64,
    pub round: bool,
    pub background: bool,
    /// The background video ignores the pointer until unlocked.
    pub locked: bool,
    pub has_audio: bool,
    pub from_ms: i64,
    pub till_ms: i64,
    pub volume: f64,
}

/// tdesktop `LinkStyle` (also the location pill's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PillStyle {
    #[default]
    Framed,
    SemiTransparent,
    Opaque,
    Plain,
}

impl PillStyle {
    /// A link pill's tap cycle skips Plain.
    pub fn next_link(self) -> Self {
        match self {
            PillStyle::Framed => PillStyle::SemiTransparent,
            PillStyle::SemiTransparent => PillStyle::Opaque,
            PillStyle::Opaque | PillStyle::Plain => PillStyle::Framed,
        }
    }

    /// A location pill's tap cycle goes through all four.
    pub fn next_location(self) -> Self {
        match self {
            PillStyle::Framed => PillStyle::SemiTransparent,
            PillStyle::SemiTransparent => PillStyle::Opaque,
            PillStyle::Opaque => PillStyle::Plain,
            PillStyle::Plain => PillStyle::Framed,
        }
    }

    fn serialized(self) -> i64 {
        match self {
            PillStyle::Framed => 0,
            PillStyle::SemiTransparent => 1,
            PillStyle::Opaque => 2,
            PillStyle::Plain => 3,
        }
    }

    fn from_serialized(value: i64) -> Self {
        match value {
            1 => PillStyle::SemiTransparent,
            2 => PillStyle::Opaque,
            3 => PillStyle::Plain,
            _ => PillStyle::Framed,
        }
    }

    pub(super) fn to_draft(self) -> i64 {
        self.serialized()
    }

    pub(super) fn from_draft(value: i64) -> Self {
        Self::from_serialized(value)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LinkItem {
    pub url: String,
    /// "Customize Link Text"; empty shows the URL.
    pub name: String,
    pub style: PillStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocationItem {
    pub lat: f64,
    pub lon: f64,
    pub title: String,
    pub address: String,
    pub country_iso2: String,
    pub city: String,
    pub style: PillStyle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherItem {
    pub emoji: String,
    pub celsius: f64,
    pub color: Rgba,
    /// Shown in Fahrenheit (the area always carries Celsius).
    pub fahrenheit: bool,
}

impl WeatherItem {
    /// The tap cycle: black, black at 76 alpha, white.
    pub fn next_color(color: Rgba) -> Rgba {
        if color == Rgba::BLACK {
            Rgba::BLACK.with_alpha(76)
        } else if color == Rgba::BLACK.with_alpha(76) {
            Rgba::WHITE
        } else {
            Rgba::BLACK
        }
    }
}

/// A reaction as TDLib names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReactionId {
    Emoji(String),
    Custom(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReactionItem {
    pub reaction: ReactionId,
    pub dark: bool,
}

/// A channel post drawn as its message bubble (Repost to Story).
#[derive(Debug, Clone, PartialEq)]
pub struct MessageItem {
    pub chat_id: i64,
    pub message_id: i64,
    /// `None` follows the app theme.
    pub dark: Option<bool>,
    /// A broadcast channel's post (or one forwarded from a public channel):
    /// it goes out as a channel-post area viewers can open.
    pub links_back: bool,
}

/// A file a scene item draws from: a file name inside the scene's folder
/// (a draft's folder) or, while editing, any local path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SceneFile(pub String);

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Text(TextItem),
    Sticker(StickerItem),
    Image(ImageItem),
    Line(LineItem),
    Shape(ShapeItem),
    Video(VideoItem),
    Link(LinkItem),
    Location(LocationItem),
    Weather(WeatherItem),
    Reaction(ReactionItem),
    Message(MessageItem),
}

impl ItemKind {
    /// Strokes are painted pixels, not objects: never selected or moved.
    pub fn selectable(&self) -> bool {
        !matches!(self, ItemKind::Line(_))
    }

    /// tdesktop's `flippable()`: pills, weather and messages are not.
    pub fn flippable(&self) -> bool {
        matches!(
            self,
            ItemKind::Sticker(_)
                | ItemKind::Image(_)
                | ItemKind::Shape(_)
                | ItemKind::Video(_)
                | ItemKind::Reaction(_)
        )
    }

    /// Drawn into the posted picture. Reaction and weather areas are drawn
    /// by the apps from the area data instead (`bakes() = false`).
    pub fn bakes(&self) -> bool {
        !matches!(self, ItemKind::Reaction(_) | ItemKind::Weather(_))
    }

    /// Plays over time (the post becomes a video).
    pub fn animated(&self) -> bool {
        matches!(self, ItemKind::Video(_))
    }

    /// The background video: kept at the bottom of the stack.
    pub fn is_background(&self) -> bool {
        matches!(self, ItemKind::Video(video) if video.background)
    }
}

/// A selectable thing on the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub placement: Placement,
    pub kind: ItemKind,
}
