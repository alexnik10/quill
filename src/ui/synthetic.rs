#![deny(clippy::indexing_slicing)]
use super::bubble_theme::TailFill;
use super::chat_theme::*;
use super::message_media::MediaCorners;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::style::{BubbleShadow, SmallCorners, TailSize};
use std::time::Duration;
#[derive(Clone)]
pub enum SyntheticKind {
    Text,
    Rtl,
    Emoji,
    /// A photo still "loading": the row owns the timer that ends it, so
    /// dropping the row cancels it.
    ImageLoading(std::rc::Rc<Task<()>>),
    ImageLoaded,
}

#[derive(Clone)]
pub struct SyntheticRow {
    pub chat: quill::ids::ChatId,
    pub id: u64,
    pub sender: SharedString,
    pub body: SharedString,
    pub kind: SyntheticKind,
    pub outgoing: bool,
}

pub struct SyntheticChat {
    rows: Vec<SyntheticRow>,
    scroller: Entity<MessageScrollerState>,
    next_id: u64,
}

impl SyntheticChat {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let loading = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            this.update(cx, |this, cx| this.finish_image(cx)).ok();
        });
        let rows = vec![
            row(
                quill::ids::ChatId(0),
                1,
                tr(keys::Q_MISC_ADA),
                tr(keys::Q_MISC_SHORT_LINE),
                SyntheticKind::Text,
                false,
            ),
            row(
                quill::ids::ChatId(0),
                2,
                tr(keys::Q_MISC_ADA),
                tr(keys::Q_MISC_A_LONGER_PARAGRAPH_USED_TO),
                SyntheticKind::Text,
                false,
            ),
            row(
                quill::ids::ChatId(0),
                3,
                "نورة",
                "مرحبا — العربية مع English digits 123 ورابط https://example.com",
                SyntheticKind::Rtl,
                false,
            ),
            row(
                quill::ids::ChatId(0),
                4,
                tr(keys::FROM_YOU),
                tr(keys::Q_MISC_HEBREW_WITH_LATIN_OK_AND),
                SyntheticKind::Emoji,
                true,
            ),
            row(
                quill::ids::ChatId(0),
                5,
                tr(keys::Q_MISC_ADA),
                tr(keys::Q_MISC_PHOTO_PENDING),
                SyntheticKind::ImageLoading(std::rc::Rc::new(loading)),
                false,
            ),
        ];
        let scroller = cx.new(|cx| {
            MessageScrollerState::new(rows.len(), cx).with_alignment(ListAlignment::Bottom)
        });
        Self {
            next_id: 6,
            rows,
            scroller,
        }
    }

    pub fn send_text(&mut self, text: String, cx: &mut Context<Self>) {
        let id = self.next_id;
        self.next_id += 1;
        self.rows.push(row(
            quill::ids::ChatId(0),
            id,
            tr(keys::FROM_YOU),
            text,
            SyntheticKind::Text,
            true,
        ));
        self.scroller.update(cx, |state, cx| {
            state.append(1, cx);
        });
        cx.notify();
    }

    pub fn prepend_older(&mut self, cx: &mut Context<Self>) {
        let id = self.next_id;
        self.next_id += 1;
        self.rows.insert(
            0,
            row(
                quill::ids::ChatId(0),
                id,
                tr(keys::Q_MISC_ARCHIVE),
                tr(keys::Q_MISC_OLDER_MESSAGE_PREPENDED_THE_VISIBLE),
                SyntheticKind::Text,
                false,
            ),
        );
        self.scroller.update(cx, |state, cx| {
            state.prepend(1, cx);
        });
        cx.notify();
    }

    fn finish_image(&mut self, cx: &mut Context<Self>) {
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| matches!(row.kind, SyntheticKind::ImageLoading(_)))
        {
            // The timer is the task running this: it is let go, not
            // cancelled from inside itself.
            if let SyntheticKind::ImageLoading(timer) =
                std::mem::replace(&mut row.kind, SyntheticKind::ImageLoaded)
                && let Ok(timer) = std::rc::Rc::try_unwrap(timer)
            {
                timer.detach();
            }
            row.body = tr(keys::Q_MISC_PHOTO_LOADED_HEIGHT_CHANGED).into();
        }
        let len = self.rows.len();
        self.scroller.update(cx, |state, cx| {
            let _ = state.remeasure_items(0..len, cx);
        });
        cx.notify();
    }
}

/// Settings → Appearance: bubble look for history message rows (font
/// size + bubble/plain style). Bubble fill colors stay fixed
/// (Telegram-style colored bubbles); `text` is white in bubble mode and
/// the theme foreground in plain mode (computed at the call site, which
/// owns `cx`).
#[derive(Clone, Copy)]
pub(crate) struct BubbleLook {
    pub font: Pixels,
    pub plain: bool,
    pub text: Hsla,
    /// The bubble continues the previous bubble of the same sender
    /// (Telegram Desktop's grouping): its top corner on the avatar side is
    /// small.
    pub joined_above: bool,
    /// The next bubble continues this one: it has no tail.
    pub joined_below: bool,
    /// The chat's emoji theme: fill of outgoing bubbles.
    pub out_fill: Option<super::bubble_theme::OutgoingFill>,
    /// "Adaptive layout for wide screens" is in effect (`chat_wide`):
    /// outgoing bubbles sit on the left like incoming ones.
    pub wide: bool,
    /// The history's width at the last paint: a narrow history narrows
    /// the bubbles (`bubble_width::BubbleRoom`).
    pub history: quill::bubble_layout::HistoryWidth,
    /// The bubble's paddings, corners, line height and time.
    pub sizes: quill::style::BubbleSizes,
}

impl BubbleLook {
    /// Fill of an outgoing bubble: the chat theme's (its mean when it is
    /// a gradient), else the accent.
    pub(crate) fn outgoing_fill(&self) -> Rgba {
        super::bubble_theme::outgoing_bubble_color(self.out_fill)
    }

    /// Text on an outgoing bubble: white, unless a light theme fill needs
    /// dark text.
    pub(crate) fn outgoing_text(&self) -> Hsla {
        self.out_fill
            .map_or_else(|| Hsla::from(text_on_fill()), |fill| fill.text())
    }
}

impl BubbleLook {
    /// The bubble's corners. On the side it hangs on they are small where the
    /// style says (`bubble.small_corner.where`), and the lower one is square
    /// under a tail. The bubble, its gradient and the pictures in it all take
    /// these.
    pub(crate) fn corners(&self, right: bool, cx: &App) -> Corners<Pixels> {
        let theme = cx.theme().radius_2xl().into();
        let big = px(self.sizes.corner_in(theme));
        let small = px(self.sizes.small_corner_in(theme));
        let pick = |on: bool| if on { small } else { big };
        let above = pick(self.joined_above);
        let below = match self.tail() {
            Some(_) => px(0.),
            None => pick(match self.sizes.small_corners {
                SmallCorners::AlwaysBelow => true,
                SmallCorners::WhereJoined => self.joined_below,
            }),
        };
        let side = |on: bool, corner: Pixels| if on { corner } else { big };
        Corners {
            top_left: side(!right, above),
            top_right: side(right, above),
            bottom_right: side(right, below),
            bottom_left: side(!right, below),
        }
    }

    /// The corners of media that stands without a bubble: the bubble's, small
    /// where it joins one. It has no tail.
    pub(in crate::ui) fn bare_corners(&self, right: bool, cx: &App) -> MediaCorners {
        let joins_below = match self.sizes.small_corners {
            SmallCorners::AlwaysBelow => false,
            SmallCorners::WhereJoined => self.joined_below,
        };
        MediaCorners::bare(
            px(self.sizes.corner_in(cx.theme().radius_2xl().into())),
            right,
            self.joined_above,
            joins_below,
        )
    }

    /// The tail of this bubble, where it has one: the last of its run.
    pub(crate) fn tail(&self) -> Option<TailSize> {
        self.sizes
            .tail
            .filter(|_| !self.plain && !self.joined_below)
    }

    /// The soft line below this bubble (`bubble.shadow`). High contrast has
    /// outlines and no shades.
    pub(crate) fn shadow(&self) -> Option<BubbleShadow> {
        self.sizes
            .shadow
            .filter(|_| !self.plain && !super::chat_theme::high_contrast())
    }

    /// Pre-login synthetic placeholder: today's fixed look.
    pub(crate) fn demo() -> Self {
        Self {
            font: px(14.),
            plain: false,
            text: Hsla::from(rgb(0xffffff)),
            joined_above: false,
            joined_below: false,
            out_fill: None,
            wide: false,
            history: quill::bubble_layout::HistoryWidth::WIDE,
            sizes: quill::style::BubbleSizes::built_in(),
        }
    }
}

fn row(
    chat: quill::ids::ChatId,
    id: u64,
    sender: impl Into<SharedString>,
    body: impl Into<SharedString>,
    kind: SyntheticKind,
    outgoing: bool,
) -> SyntheticRow {
    SyntheticRow {
        chat,
        id,
        sender: sender.into(),
        body: body.into(),
        kind,
        outgoing,
    }
}

impl Render for SyntheticChat {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows.clone();
        div()
            .id("history")
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .min_h_0()
            .min_w_0()
            .px_3()
            .pt_2()
            .child(
                MessageScroller::new(
                    "synthetic-history",
                    self.scroller.clone(),
                    move |ix, _, cx| {
                        rows.get(ix)
                            .cloned()
                            .map(|row| message_bubble(row, cx))
                            .unwrap_or_else(|| div().into_any_element())
                    },
                )
                .jump_button(false)
                .scrollbar(false)
                .size_full()
                .min_h_0(),
            )
    }
}

/// kit Phase 4: optional per-message chrome for the shared kit shell.
/// Bundled so the bubble helpers keep one extra parameter instead of three.
#[derive(Default)]
pub(crate) struct MessageChrome {
    /// Incoming sender name → kit `MessageHeader` (above the bubble).
    /// `None` renders no header (outgoing messages never had one).
    pub sender: Option<SharedString>,
    /// The sender's name color (groups); `None` keeps the default text.
    pub sender_color: Option<Hsla>,
    /// The Premium status or star after the sender's name
    /// (`status_emoji::sender_status_element`).
    pub sender_status: Option<AnyElement>,
    /// Incoming sender avatar → kit `Message` avatar slot. `None` where the
    /// sender can't be identified (groups) — never invented.
    pub avatar: Option<AnyElement>,
    /// `HH:MM` + delivery checkmarks, painted inside the bubble at its
    /// bottom-right corner. `None` hides the footer.
    pub footer: Option<AnyElement>,
    /// The body already ends with trailing space reserved for the footer
    /// (`rich_text_reserving`), so the footer overlays the last text line
    /// instead of taking a line of its own.
    pub footer_inline: bool,
    /// The bubble ends with a picture: paint the footer on it as a pill.
    pub footer_overlay: bool,
    /// Builds `footer` again: an animation layer drawing a video under the
    /// pill redraws the pill above it (`anim_layer::mirror`).
    pub footer_rebuild: Option<std::rc::Rc<dyn Fn() -> Option<AnyElement>>>,
    /// Media-led bubble: thin inset instead of text padding.
    pub media_led: bool,
    /// The media stands on its own (`quill::media_bubble`): no fill,
    /// border or gradient, and the media carries its own time pill
    /// (`media_footer_pill`).
    pub bubbleless: bool,
    /// The buttons beside the bubble, under the pointer (message actions,
    /// `history::row_hover`). Right-click opens the same menu.
    pub actions: Option<super::history::CornerColumn>,
    /// Full-width bar under the footer (the comments / replies bar).
    pub bottom_bar: Option<AnyElement>,
    /// The buttons below the bubble, as wide as it (`message.buttons.place`).
    pub below: Option<AnyElement>,
    /// Content width of the picture / video / GIF / album that leads the
    /// bubble. The media decides the bubble's width (Telegram Desktop's
    /// `Photo::countCurrentSize`): captions, reactions and the footer wrap
    /// to it instead of widening the bubble.
    pub media_width: Option<Pixels>,
    /// The bubble's outer width limit when a monospace block needs more
    /// than `msgMaxWidth` (`bubble_width::bubble_width_limit`).
    pub max_width: Option<Pixels>,
}

/// The time pill's distance from the picture's right and bottom edges.
pub(in crate::ui) const MEDIA_PILL_INSET: f32 = 10.;
/// The time pill's padding beside the time (`px_1p5`).
pub(in crate::ui) const MEDIA_PILL_PAD_X: f32 = 6.;
/// What the pill needs of the picture's width beside the time in it.
pub(in crate::ui) const MEDIA_PILL_CHROME: f32 = 2. * (MEDIA_PILL_INSET + MEDIA_PILL_PAD_X);

/// The time on or beside a picture: white on a dark pill, which can be read
/// on any picture and any wallpaper.
pub(in crate::ui) fn time_pill(footer: AnyElement) -> Div {
    div()
        .px(px(MEDIA_PILL_PAD_X))
        .rounded_full()
        .bg(gpui_kit::black().opacity(0.45))
        .text_color(gpui_kit::white())
        .child(footer)
}

/// The time on a picture: a dark pill in the bottom-right corner of the
/// nearest positioned parent (the bubble, or a bubble-less media block).
pub(crate) fn media_footer_pill(
    footer: AnyElement,
    rebuild: Option<std::rc::Rc<dyn Fn() -> Option<AnyElement>>>,
) -> AnyElement {
    let pill_at = |footer| {
        time_pill(footer)
            .debug_selector(|| "media-time".into())
            .absolute()
            .right(px(MEDIA_PILL_INSET))
            .bottom(px(MEDIA_PILL_INSET))
    };
    match rebuild {
        // Over an inline video the history's animation layer draws: it
        // draws the pill again, above the video.
        Some(rebuild) => super::anim_layer::mirror(pill_at(footer), move || {
            time_pill(rebuild().unwrap_or_else(|| Empty.into_any_element())).into_any_element()
        })
        .into_any_element(),
        None => pill_at(footer).into_any_element(),
    }
}

pub(crate) fn session_bubble_quoted(
    chat: quill::ids::ChatId,
    id: u64,
    chrome: MessageChrome,
    body: impl Into<SharedString>,
    outgoing: bool,
    extra: Option<AnyElement>,
    quote: Option<AnyElement>,
    look: BubbleLook,
    cx: &App,
) -> AnyElement {
    message_bubble_with_quote(
        row(
            chat,
            id,
            chrome.sender.clone().unwrap_or_default(),
            body,
            SyntheticKind::Text,
            outgoing,
        ),
        extra,
        quote,
        None,
        chrome,
        look,
        cx,
    )
}

pub(crate) fn session_bubble_rich(
    chat: quill::ids::ChatId,
    id: u64,
    chrome: MessageChrome,
    outgoing: bool,
    body: AnyElement,
    extra: Option<AnyElement>,
    quote: Option<AnyElement>,
    look: BubbleLook,
    cx: &App,
) -> AnyElement {
    message_bubble_with_quote(
        row(
            chat,
            id,
            chrome.sender.clone().unwrap_or_default(),
            "",
            SyntheticKind::Text,
            outgoing,
        ),
        extra,
        quote,
        Some(body),
        chrome,
        look,
        cx,
    )
}

/// `bubble` with the buttons below it: both as wide as the wider of the two,
/// or as the media (`outer`), which the buttons do not widen (tdesktop
/// `Message::initDimensions`).
fn with_buttons(
    bubble: component::bubble::Bubble,
    buttons: AnyElement,
    widest: Pixels,
    outer: Option<Pixels>,
) -> Div {
    div().flex().flex_col().max_w(relative(BUBBLE_SHARE)).child(
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .max_w(widest)
            .when_some(outer, |this, width| this.w(width))
            .child(bubble.w_full().max_w_full())
            .child(buttons),
    )
}

/// The kit's share of the history a bubble may take.
const BUBBLE_SHARE: f32 = 0.8;

fn message_bubble(row: SyntheticRow, cx: &App) -> AnyElement {
    let chrome = MessageChrome {
        sender: Some(row.sender.clone()),
        ..Default::default()
    };
    message_bubble_with_quote(row, None, None, None, chrome, BubbleLook::demo(), cx)
}

fn message_bubble_with_quote(
    row: SyntheticRow,
    extra: Option<AnyElement>,
    quote: Option<AnyElement>,
    body_el: Option<AnyElement>,
    chrome: MessageChrome,
    look: BubbleLook,
    cx: &App,
) -> AnyElement {
    let image_h = match row.kind {
        SyntheticKind::ImageLoading(_) => px(40.),
        SyntheticKind::ImageLoaded => px(96.),
        _ => px(0.),
    };
    let rtl = matches!(row.kind, SyntheticKind::Rtl | SyntheticKind::Emoji);
    let body = row.body.clone();
    let has_body = !body.is_empty();
    let rich_body = body_el.is_some();
    let MessageChrome {
        sender,
        sender_color,
        sender_status,
        avatar,
        footer,
        footer_inline,
        footer_overlay,
        footer_rebuild,
        media_led,
        bubbleless,
        actions,
        bottom_bar,
        below,
        media_width,
        max_width,
    } = chrome;
    let has_sender_status = sender_status.is_some();
    let room = super::history::bubble_width::BubbleRoom::of(&look, avatar.is_some());
    // tdesktop `Element::hasRightLayout`: the wide layout keeps outgoing
    // messages on the left, tail and all; only their colors differ.
    let right = quill::chat_wide::has_right_layout(row.outgoing, look.wide);
    let alignment = if right {
        component::message::MessageAlignment::End
    } else {
        component::message::MessageAlignment::Start
    };
    // kit Phase 4: the bubble surface keeps the Phase 0 palette
    // (`accent_strong()` / `bg_bubble_incoming()`); the kit only supplies
    // the shape/chrome, never the colors. Sender and footer live in the kit
    // `MessageHeader` / `MessageFooter` slots — the header above the bubble,
    // the footer below it, right-aligned like the old in-bubble timestamp.
    // Settings → Appearance: font size + bubble/plain style ride on top —
    // `look.text` overrides the text color; plain mode renders the kit
    // `Ghost` variant (no surface, padding, or border).
    // A theme with several outgoing colors: the bubble shows its slice of
    // the gradient laid over the message area.
    let corners = look.corners(right, cx);
    let tail = look.tail().filter(|_| !bubbleless);
    let shadow = look.shadow().filter(|_| !bubbleless);
    let gradient_fill = look
        .out_fill
        .filter(|fill| row.outgoing && !look.plain && !bubbleless && fill.is_gradient());
    // The kit's line around the surface shows the fill's mean, and a
    // gradient ends inside it. Beside a tail the two would not meet, so the
    // line becomes padding there.
    let line = match (tail, gradient_fill) {
        (Some(_), Some(_)) => px(1.),
        _ => px(0.),
    };
    let (pad_x, pad_y) = look.sizes.padding();
    let beside_picture = px(look.sizes.beside_picture());
    let gradient = gradient_fill
        .and_then(|fill| super::bubble_theme::gradient_layer(fill, look.corners(right, cx)));
    let widest = max_width.unwrap_or(px(room.outer() as f32));
    let outer = media_width.map(|width| {
        super::message_media::bubble_outer_width(
            width,
            media_led,
            look.plain || bubbleless,
            &look.sizes,
        )
    });
    let bubble_content = component::bubble::BubbleContent::new()
        .relative()
        .children(gradient)
        .children(actions.as_ref().map(|actions| actions.surface_probe()))
        // Where a delete's dust starts.
        .child(super::vanish::bubble_tracker(quill::ids::ChatMessage::new(
            row.chat,
            quill::ids::MessageId(row.id as i64),
        )))
        .when(!look.plain && !bubbleless, |this| {
            this.bg(if row.outgoing {
                look.outgoing_fill()
            } else {
                bg_bubble_incoming()
            })
        })
        .when(bubbleless, |this| {
            this.bg(gpui_kit::transparent_black()).border_0()
        })
        .when_some(shadow, |this, shadow| {
            this.shadow(super::bubble_theme::shadow(shadow))
        })
        .text_color(if look.plain {
            look.text
        } else if row.outgoing {
            look.outgoing_text()
        } else {
            Hsla::from(text_bright())
        })
        .when(rtl, |this| this.text_right())
        .when(!look.plain, |this| {
            this.rounded_tl(corners.top_left)
                .rounded_tr(corners.top_right)
                .rounded_br(corners.bottom_right)
                .rounded_bl(corners.bottom_left)
                .px(px(pad_x) + line)
                .py(px(pad_y) + line)
                .when(line > px(0.), |this| this.border_0())
        })
        // Telegram Desktop names a group sender inside the bubble, on its
        // first line, in the sender's color. Bubble-less rows (stickers,
        // round videos, big emoji) keep the name above instead.
        .when_some(sender.clone().filter(|_| !look.plain), |this, sender| {
            this.child(
                div()
                    .id("sender")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(sender.clone())
                    .when(media_led, |this| this.px(beside_picture).pt_1())
                    .pb_0p5()
                    .text_size(px(look.sizes.name.size))
                    .font_weight(FontWeight(look.sizes.name.weight))
                    .when_some(sender_color, |this, color| this.text_color(color))
                    .when_some(sender_status, |this, status| {
                        // The status sits right after the name, which
                        // shortens first (`Message::paintFromName`).
                        this.flex()
                            .items_center()
                            .gap_1()
                            .child(div().min_w_0().truncate().child(sender.clone()))
                            .child(status)
                    })
                    .when(!has_sender_status, |this| this.truncate().child(sender)),
            )
        })
        // An album may fill the bubble under a header, which keeps its place.
        .when_some(quote, |this, quote| match media_led {
            true => this.child(div().px(beside_picture).py_1().child(quote)),
            false => this.child(quote),
        })
        .when_some(body_el, |this, body_el| this.child(body_el))
        .when(!rich_body && has_body, |this| {
            this.child(
                div()
                    .id("body")
                    .role(Role::Label)
                    .aria_label(body.clone())
                    .text_size(look.font)
                    .child(body),
            )
        })
        .when(image_h > px(0.), |this| {
            this.child(
                div()
                    .mt_2()
                    .w(px(240.))
                    .h(image_h)
                    .rounded_md()
                    .bg(fill_muted())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if matches!(row.kind, SyntheticKind::ImageLoaded) {
                        tr(keys::Q_MISC_IMAGE_4_3)
                    } else {
                        tr(keys::Q_MISC_LOADING_IMAGE)
                    }),
            )
        })
        .when_some(extra, |this, el| this.child(el))
        .relative()
        // Telegram Desktop `msgMaxWidth`: the widest a bubble gets, less in
        // a narrow history (`BubbleRoom`). A wide monospace block lifts it
        // (`monospaceMaxWidth`); the kit bubble's 80% share caps that one.
        .max_w(widest)
        // The bubble grows with wider buttons below it.
        .when(below.is_some() && media_width.is_none(), |this| {
            this.w_full()
        })
        .line_height(relative(look.sizes.line))
        .when(media_led && !look.plain, |this| this.p(line))
        .when_some(outer, |this, width| this.w(width))
        .map(|this| match footer {
            Some(footer) if footer_overlay => this.child(media_footer_pill(footer, footer_rebuild)),
            Some(footer) if footer_inline => {
                let (right, bottom) = look.sizes.time_place(look.plain);
                this.child(
                    div()
                        .id("time-place")
                        .test_support()
                        .absolute()
                        .right(px(right) + line)
                        .bottom(px(bottom) + line)
                        .child(footer),
                )
            }
            Some(footer) => {
                let (right, bottom) = match media_led {
                    true => look.sizes.time_place_under_picture(look.plain),
                    false => (0., 0.),
                };
                this.child(
                    div()
                        .flex()
                        .justify_end()
                        .mt_0p5()
                        .pr(px(right))
                        .pb(px(bottom))
                        .child(footer),
                )
            }
            None => this,
        })
        .when_some(bottom_bar, |this, bar| {
            this.child(
                div()
                    .when(media_led, |bar| bar.px(beside_picture))
                    .child(bar),
            )
        });
    let mut bubble = component::bubble::Bubble::new()
        .alignment(alignment)
        .content(bubble_content);
    if let Some(tail) = tail {
        let fill = match (gradient_fill, row.outgoing) {
            (Some(fill), _) => TailFill::Slice(fill),
            (None, true) => TailFill::Plain(look.outgoing_fill().into()),
            (None, false) => TailFill::Plain(bg_bubble_incoming().into()),
        };
        bubble = bubble.outside(super::bubble_theme::tail(row.id, tail, right, fill, shadow));
    }
    // Hover-revealed actions beside the bubble (right of incoming, left of
    // outgoing), so they never cover its text or time. The kit's reaction
    // region is the slot the surface does not clip; they place themselves.
    if let Some(actions) = actions {
        let on_right = right != gpui_kit::base::LayoutDirection::global(cx).is_rtl();
        let region = component::bubble::BubbleReactions::new()
            .p_0()
            .border_0()
            .bg(gpui_kit::transparent_black())
            .child(actions.beside(on_right));
        bubble = bubble.reactions(region);
    }
    if look.plain {
        bubble = bubble.with_variant(component::bubble::BubbleVariant::Ghost);
    }
    let mut message = component::message::Message::new()
        .alignment(alignment)
        .content(match below {
            None => component::message::MessageContent::new().bubble(bubble),
            Some(buttons) => component::message::MessageContent::new()
                .bubble_within(bubble, |bubble| {
                    with_buttons(bubble, buttons, widest, outer)
                }),
        });
    if let Some(sender) = sender.filter(|_| look.plain) {
        message = message.header(
            component::message::MessageHeader::new().child(
                div()
                    .id("sender")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(sender.clone())
                    .font_weight(FontWeight(look.sizes.name.weight))
                    .when_some(sender_color, |this, color| this.text_color(color))
                    .child(sender)
                    .into_any_element(),
            ),
        );
    }
    if let Some(avatar) = avatar {
        // Transparent slot: real avatars paint their own background, and
        // the in-run spacer must stay invisible.
        message = message.avatar_slot(
            component::message::MessageAvatar::new()
                .bg(gpui_kit::transparent_black())
                // A tail fits between the photo and the bubble.
                .mr(px(look.sizes.beyond_photo_gap()))
                .child(avatar),
        );
    }
    div()
        .id(("row", row.id))
        .test_support()
        .w_full()
        .py(px(look.sizes.row_padding))
        .child(message)
        .into_any_element()
}
