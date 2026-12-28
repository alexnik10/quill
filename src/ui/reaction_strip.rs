//! The reaction strip leading the message menu (expandable to every
//! reaction the chat allows).
//!
//! Its emoji are the reaction's own animations, as in Telegram Desktop
//! (`HistoryView::Reactions::Strip`): `appear_animation` once as the strip
//! opens (the first cell shows its picture at once), then the first frame of
//! `select_animation`; under the pointer or the keys a cell grows to 1.24
//! over 200ms and plays `select_animation` once. A custom emoji is its own
//! animation for both.
//!
//! Keys follow `Selector::handleMenuKey`: Up from the menu's first row (or
//! from none) and Down from its last enter the strip; Left, Right, Home and
//! End move in it; Up and Down leave it; Enter and Space pick.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::reaction_picture::CellView;
use super::sticker_player::{HeadId, Part, StickerView, ViewAsk};
use super::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::clock::Instant;
use quill::ids::{ChatId, MessageId};
use quill::lang::{keys, tr, tr_with};
use quill::power_saving;
use quill::state::{HistoryMessage, ReactionChoice};
use quill::sticker_playback::player::{PlayMode, Rest};
use quill::telegram::envelope::StickerItem;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Strip cell and font-emoji glyph sizes.
const CELL: f32 = 34.;
const GLYPH: f32 = 22.;
/// `reactStripImage`: the side an animation is drawn at.
const ART: f32 = 26.;
/// `kHoverScale` and `kHoverScaleDuration`.
pub(super) const HOVER_SCALE: f32 = 1.24;
const GROW: Duration = Duration::from_millis(200);
/// Columns of the expanded grid.
const GRID_COLS: usize = 8;
/// Rows the expanded grid shows at once.
const GRID_ROWS: usize = 7;
/// The quick reactions shown collapsed.
const QUICK: usize = 7;
/// Cells that can play: past this a strip's pictures stay still.
const ART_CELLS: usize = 64;

/// What one art cell is playing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CellPlay {
    Appear,
    Rest,
    /// The `n`th select play of this strip, each from its start.
    Select(u32),
}

/// A cell growing or shrinking.
#[derive(Clone, Copy, Debug)]
struct Grow {
    from: f32,
    to: f32,
    since: Instant,
}

impl Grow {
    /// The scale at `now`, and whether it still changes (`anim::sineInOut`).
    fn at(self, now: Instant) -> (f32, bool) {
        let t = now.saturating_duration_since(self.since).as_secs_f32() / GROW.as_secs_f32();
        if t >= 1. {
            return (self.to, false);
        }
        let eased = 0.5 - (std::f32::consts::PI * t).cos() / 2.;
        (self.from + (self.to - self.from) * eased, true)
    }
}

/// A keyboard target of the strip: the grid child its row is, and its handle.
type Target = (usize, FocusHandle);

/// One open strip: what the pointer or the keys are on, what each cell
/// plays, and the keyboard targets drawn last. It opens and closes with its
/// menu; clones share it.
pub(super) struct StripState {
    /// Tells this strip's play heads from an earlier one's.
    serial: u64,
    over: Cell<Option<usize>>,
    /// The keyboard target last seen focused.
    focused: Cell<Option<usize>>,
    plays: [Rc<Cell<CellPlay>>; ART_CELLS],
    grow: [Cell<Option<Grow>>; ART_CELLS],
    selects: Cell<u32>,
    targets: Cell<Vec<Target>>,
    drawn: Cell<usize>,
    /// The target to focus once the frame that draws it has run.
    pending_focus: Cell<Option<usize>>,
    scroll: ScrollHandle,
}

impl std::fmt::Debug for StripState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripState")
            .field("over", &self.over.get())
            .finish_non_exhaustive()
    }
}

impl Default for StripState {
    fn default() -> Self {
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        Self {
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            over: Cell::default(),
            focused: Cell::default(),
            plays: std::array::from_fn(|ix| {
                Rc::new(Cell::new(if ix == 0 {
                    CellPlay::Rest
                } else {
                    CellPlay::Appear
                }))
            }),
            grow: std::array::from_fn(|_| Cell::default()),
            selects: Cell::default(),
            targets: Cell::default(),
            drawn: Cell::default(),
            pending_focus: Cell::default(),
            scroll: ScrollHandle::new(),
        }
    }
}

impl StripState {
    /// The cell the pointer or the keys are on.
    pub(super) fn over(&self) -> Option<usize> {
        self.over.get()
    }

    /// Move to `cell`: it grows and plays its select animation unless it is
    /// still playing one; the one left shrinks.
    pub(super) fn select(&self, cell: Option<usize>, now: Instant) {
        let was = self.over.replace(cell);
        if was == cell {
            return;
        }
        if let Some(ix) = was {
            self.grow_to(ix, 1., now);
        }
        let Some(ix) = cell else {
            return;
        };
        self.grow_to(ix, HOVER_SCALE, now);
        if let Some(play) = self.plays.get(ix)
            && play.get() == CellPlay::Rest
        {
            let next = self.selects.get().wrapping_add(1);
            self.selects.set(next);
            play.set(CellPlay::Select(next));
        }
    }

    fn grow_to(&self, ix: usize, to: f32, now: Instant) {
        if let Some(grow) = self.grow.get(ix) {
            let from = grow.get().map_or(1., |g| g.at(now).0);
            grow.set(Some(Grow {
                from,
                to,
                since: now,
            }));
        }
    }

    fn with_targets<R>(&self, f: impl FnOnce(&mut Vec<Target>) -> R) -> R {
        let mut targets = self.targets.take();
        let result = f(&mut targets);
        self.targets.set(targets);
        result
    }

    /// A render of the strip starts: no target is drawn yet.
    fn new_frame(&self) {
        self.drawn.set(0);
    }

    /// The handle of the next target drawn, in the grid child `row`.
    fn claim(&self, row: usize, cx: &App) -> FocusHandle {
        let slot = self.drawn.get();
        self.drawn.set(slot + 1);
        self.with_targets(|targets| {
            if let Some(target) = targets.get_mut(slot) {
                target.0 = row;
                return target.1.clone();
            }
            let handle = cx.focus_handle().tab_stop(true);
            targets.push((row, handle.clone()));
            handle
        })
    }

    /// A target of the collapsed row that neither grows nor plays.
    pub(super) fn claim_row(&self, cx: &App) -> FocusHandle {
        self.claim(0, cx)
    }

    /// The targets of the last render.
    fn live(&self) -> Vec<Target> {
        let drawn = self.drawn.get();
        self.with_targets(|targets| targets.iter().take(drawn).cloned().collect())
    }

    pub(super) fn focused_target(&self, window: &Window) -> Option<usize> {
        self.live()
            .iter()
            .position(|(_, handle)| handle.is_focused(window))
    }

    fn focus(&self, ix: usize, window: &mut Window, cx: &mut App) {
        if let Some((row, handle)) = self.live().get(ix) {
            self.scroll.scroll_to_item(*row);
            window.focus(handle, cx);
        }
    }
}

/// What draws a reaction cell's picture.
#[derive(Clone, Copy)]
enum CellPicture {
    /// The strip's own animations, in art cell `ix`.
    Strip(usize),
    /// The expanded grid: the selector's looping picture.
    Grid(CellView),
}

/// Whether the grid's child `row` showed in the last layout. Before one,
/// the rows that fit the grid's height count.
fn grid_row_on_screen(scroll: &ScrollHandle, row: usize) -> bool {
    match scroll.bounds_for_item(row) {
        Some(bounds) => {
            let view = scroll.bounds();
            let top = bounds.top() + scroll.offset().y;
            top < view.bottom() && top + bounds.size.height > view.top()
        }
        None => row < GRID_ROWS,
    }
}

/// Where an arrow key goes from target `at` of targets in `rows`: `None`
/// leaves the strip.
fn strip_step(rows: &[usize], at: usize, key: &str) -> Option<usize> {
    let last = rows.len().checked_sub(1)?;
    match key {
        "left" => Some(at.saturating_sub(1)),
        "right" => Some((at + 1).min(last)),
        "home" => Some(0),
        "end" => Some(last),
        "up" | "down" => {
            let row = *rows.get(at)?;
            let column = at - rows.iter().position(|r| *r == row)?;
            let next = if key == "up" {
                rows.iter().rev().find(|r| **r < row)
            } else {
                rows.iter().find(|r| **r > row)
            };
            let next = *next?;
            let start = rows.iter().position(|r| *r == next)?;
            let len = rows.iter().filter(|r| **r == next).count();
            Some(start + column.min(len.saturating_sub(1)))
        }
        _ => None,
    }
}

/// What a cell's animations are.
pub(super) struct CellArt {
    appear: Option<StickerItem>,
    pub(super) select: StickerItem,
}

impl QuillApp {
    /// Whether the strip neither moves nor grows: reduced motion, "Animated
    /// emoji" in chats off, or power saving for reactions.
    pub(super) fn strip_still(&self, cx: &App) -> bool {
        cx.reduce_motion()
            || power_saving::on(power_saving::Flag::EmojiChat)
            || power_saving::on(power_saving::Flag::EmojiReactions)
    }

    pub(super) fn cell_art(&self, choice: &ReactionChoice) -> Option<CellArt> {
        let session = self.session()?;
        match choice {
            ReactionChoice::Emoji(emoji) => {
                let stickers = session.stickers.reaction_art.stickers(emoji)?;
                Some(CellArt {
                    appear: stickers.appear.clone(),
                    select: stickers
                        .select
                        .clone()
                        .or_else(|| stickers.center.clone())?,
                })
            }
            ReactionChoice::CustomEmoji(id) => {
                let item = session.stickers.emoji.custom_emoji_stickers.lookup(*id)?;
                Some(CellArt {
                    appear: Some(item.clone()),
                    select: item.clone(),
                })
            }
        }
    }

    /// The picture of art cell `ix`: its animation while one plays, else the
    /// first frame of `select_animation`, else the font emoji. Its clips
    /// are asked for `art_side` wide, and drawn that wide (`glyph_side` for
    /// the font emoji) times `shrink` and the cell's growth.
    pub(super) fn strip_picture(
        &self,
        strip: &Rc<StripState>,
        ix: usize,
        choice: &ReactionChoice,
        (art_side, glyph_side): (f32, f32),
        shrink: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let still = self.strip_still(cx);
        // No ticks come to a window out of focus: it shows the end at once
        // rather than stopping in mid-air.
        let ticking = self.frame.window_active.get() || super::frame_clock::assume_active();
        let now = cx.background_executor().now();
        let (scale, growing) = match strip.grow.get(ix).and_then(Cell::get) {
            Some(grow) if !still && ticking => grow.at(now),
            Some(grow) if !still => (grow.to, false),
            _ => (1., false),
        };
        if growing {
            self.request_animation_tick(60, cx);
        }
        let art = self.cell_art(choice);
        let play = strip.plays.get(ix);
        if (still || !ticking)
            && let Some(play) = play
        {
            play.set(CellPlay::Rest);
        }
        // An appear whose file is here and whose clip is only opening.
        let mut opening = false;
        let moving = art.as_ref().zip(play).and_then(|(art, play)| {
            let (item, mode, generation) = match play.get() {
                CellPlay::Appear => (art.appear.as_ref()?, PlayMode::Once(Rest::Last), 0),
                CellPlay::Select(n) => (&art.select, PlayMode::Once(Rest::First), n),
                CellPlay::Rest => return None,
            };
            let head = HeadId::of(Part::Chat, ("reaction-strip", strip.serial, ix, generation));
            let ask = ViewAsk::sticker(item.file_id, item.format, head, mode, art_side);
            let Some(view) = self.sticker_view(ask, cx) else {
                if play.get() == CellPlay::Appear {
                    opening = self.sticker_opening(ask, cx);
                    // A clip that failed leaves the cell free to play select.
                    if !opening && self.sticker_path(item.file_id, cx).is_some() {
                        play.set(CellPlay::Rest);
                    }
                }
                return None;
            };
            if view.ended() == Some(true) {
                play.set(CellPlay::Rest);
                return None;
            }
            // Until the draw after its last frame, which takes it away.
            self.request_animation_tick(view.fps().max(30), cx);
            Some(view)
        });
        // A cell without an appear animation (or with no art yet) rests at
        // once. An appear whose file is still downloading starts when it
        // arrives, late, as Telegram Desktop's does.
        if let Some(play) = play
            && play.get() == CellPlay::Appear
            && art.as_ref().is_none_or(|art| art.appear.is_none())
        {
            play.set(CellPlay::Rest);
        }
        // Asked for while an animation shows too, so it is there when that
        // ends.
        let rest = art.and_then(|art| {
            let head = HeadId::of(Part::Chat, ("reaction-strip-still", art.select.file_id.0));
            let item = art.select;
            let mode = PlayMode::At(Duration::ZERO);
            self.sticker_still(
                ViewAsk::sticker(item.file_id, item.format, head, mode, art_side),
                cx,
            )
        });
        let side = px(art_side * scale * shrink);
        let frame = |name: &str| {
            let selector = format!("reaction-art-{ix}-{name}");
            div()
                .debug_selector(move || selector)
                .size(side)
                .flex_none()
        };
        if let Some(view) = moving {
            let name = match play.map(|play| play.get()) {
                Some(CellPlay::Appear) => "appear",
                _ => "select",
            };
            return frame(name).child(moving_picture(view)).into_any_element();
        }
        if opening {
            return frame("opening").into_any_element();
        }
        match rest {
            Some(picture) => frame("still")
                .child(img(ImageSource::Render(picture)).size_full())
                .into_any_element(),
            None => frame("glyph")
                .flex()
                .items_center()
                .justify_center()
                .child(self.reaction_glyph(choice, glyph_side * scale * shrink))
                .into_any_element(),
        }
    }

    /// A cell of the strip: a button the keys reach, growing under the
    /// pointer.
    fn strip_button(
        &self,
        id: SharedString,
        strip: &Rc<StripState>,
        row: usize,
        label: SharedString,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selector = id.to_string();
        let ring = super::pressable::focus_ring(cx.theme());
        let target = strip.drawn.get();
        let handle = strip.claim(row, cx);
        let hovered = strip.clone();
        let held = handle.clone();
        div()
            .id(id)
            .debug_selector(move || selector)
            .relative()
            .size(px(CELL))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .hover(|style| style.bg(bg_subtle()))
            .track_focus(&handle)
            .focus_visible(move |style| style.shadow(vec![ring]))
            .role(gpui_kit::Role::Button)
            .aria_label(label)
            .on_hover(cx.listener(move |_, over: &bool, window, cx| {
                let now = cx.background_executor().now();
                if *over {
                    hovered.select(Some(target), now);
                } else if hovered.over() == Some(target) && !held.is_focused(window) {
                    // GPUI reports the pointer gone after a key press; the
                    // cell the keys are on stays.
                    hovered.select(None, now);
                }
                cx.notify();
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn reaction_cell(
        &self,
        id: SharedString,
        strip: &Rc<StripState>,
        row: usize,
        art: CellPicture,
        (chat_id, message_id): (ChatId, MessageId),
        choice: ReactionChoice,
        chosen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = match &choice {
            ReactionChoice::Emoji(emoji) => {
                tr_with(keys::Q_MISC_REACT, &[("emoji", &emoji.to_string())])
            }
            ReactionChoice::CustomEmoji(_) => tr(keys::Q_MISC_REACT_WITH_CUSTOM_EMOJI).to_string(),
        };
        let pressed = crate::ui::history::PressedCell::default();
        let probe = crate::ui::history::press_probe(&pressed);
        let picture = match (art, &choice) {
            (CellPicture::Strip(ix), _) => {
                self.strip_picture(strip, ix, &choice, (ART, GLYPH), 1., cx)
            }
            (CellPicture::Grid(view), ReactionChoice::Emoji(emoji)) => {
                let fallback = self.reaction_glyph(&choice, GLYPH);
                self.selector_reaction_picture(emoji, ART, view, None, fallback, cx)
            }
            (CellPicture::Grid(_), ReactionChoice::CustomEmoji(_)) => {
                self.reaction_glyph(&choice, GLYPH)
            }
        };
        self.strip_button(id, strip, row, label.into(), cx)
            .when(chosen, |this| this.bg(accent().opacity(0.25)))
            .aria_toggled(chosen.into())
            .child(picture)
            .child(probe)
            .on_click(cx.listener(move |this, _, window, cx| {
                // Pick first: closing the menu resets the strip's options,
                // which a locked emoji's Premium upsell reads.
                let from = pressed.get().unwrap_or_else(|| window.mouse_position());
                this.pick_reaction(chat_id, message_id, choice.clone(), from, cx);
                this.close_message_menu();
            }))
            .test_support()
            .into_any_element()
    }

    /// The reaction strip leading the message menu. Collapsed: the chat's
    /// quick reactions and a chevron. Expanded: every allowed reaction
    /// (plus recently used custom emoji when the account can send them).
    pub(super) fn reaction_strip(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        message: &HistoryMessage,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let strip = self.message_ui.menu.open()?.strip.clone();
        strip.new_frame();
        let session = self.session();
        let state = session.map(|s| &s.stickers.message_reaction_options);
        let options = state.and_then(|state| state.ready_for(chat_id, message_id));
        let Some(options) = options else {
            // Only a request in flight earns a placeholder (it keeps the
            // strip's height steady); no options, a failure or an empty
            // answer leave no strip, like tdesktop.
            if !state.is_some_and(|state| state.is_loading_for(chat_id, message_id)) {
                return None;
            }
            return Some(
                div()
                    .id("reaction-strip-loading")
                    .test_support()
                    .h(px(CELL + 8.))
                    .mx_1()
                    .mb_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children((0..6).map(|ix| {
                        div()
                            .id(("reaction-skeleton", ix as u64))
                            .size(px(CELL - 8.))
                            .mx(px(4.))
                            .rounded_full()
                            .bg(bg_subtle())
                    }))
                    .into_any_element(),
            );
        };
        let ids = (chat_id, message_id);
        let mut container = div()
            .id("reaction-strip")
            .test_support()
            .role(gpui_kit::Role::Group)
            .aria_label(tr(keys::Q_MISC_REACTIONS))
            .flex()
            .flex_col()
            .px_1()
            .py_1();
        if !self.message_ui.menu.reactions_expanded() {
            let mut row = div().flex().items_center().gap(px(2.));
            for (ix, choice) in options.top.iter().take(QUICK).enumerate() {
                let chosen = message.chosen_reaction(choice);
                row = row.child(self.reaction_cell(
                    format!("reaction-strip-{ix}").into(),
                    &strip,
                    0,
                    CellPicture::Strip(ix),
                    ids,
                    choice.clone(),
                    chosen,
                    cx,
                ));
            }
            row = row.children(self.paid_picker_cell(chat_id, message_id, &strip, cx));
            let more = options.all().len() > options.top.len().min(QUICK)
                || (options.allow_custom_emoji
                    && session.is_some_and(|s| s.premium_badges_shown()));
            if more {
                row = row.child(self.strip_expand_button(&strip, ids, cx));
            }
            return Some(container.child(row).into_any_element());
        }
        let mut choices = options.all();
        if options.allow_custom_emoji
            && let Some(s) = session.filter(|s| s.my_is_premium())
        {
            for id in &s.settings.media_prefs.recent_custom_emoji_ids {
                let choice = ReactionChoice::CustomEmoji(*id);
                if !choices.contains(&choice) {
                    choices.push(choice);
                }
            }
        }
        let mut grid = div()
            .id("reaction-grid")
            .flex()
            .flex_col()
            .gap(px(2.))
            .max_h(px(CELL * GRID_ROWS as f32))
            .track_scroll(&strip.scroll)
            .overflow_y_scroll();
        let mut cell_ix = 0usize;
        // The grid's children so far: a target's row, scrolled to with it.
        let mut child = 0usize;
        if !options.recent.is_empty() {
            grid = grid.child(
                div()
                    .id("reaction-grid-recent-header")
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_1()
                    .pt_1()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::Q_MISC_RECENTLY_USED))
                    .child(self.clear_recent_reactions_button("reaction-grid-clear-recent", cx)),
            );
            child += 1;
        }
        let recent: Vec<ReactionChoice> = options.recent.clone();
        choices.retain(|choice| !recent.contains(choice));
        for chunk in recent.chunks(GRID_COLS).chain(choices.chunks(GRID_COLS)) {
            let view = if grid_row_on_screen(&strip.scroll, child) {
                CellView::Moving
            } else {
                CellView::OutOfView
            };
            let mut row = div().flex().gap(px(2.));
            for choice in chunk {
                let chosen = message.chosen_reaction(choice);
                row = row.child(self.reaction_cell(
                    format!("reaction-grid-{cell_ix}").into(),
                    &strip,
                    child,
                    CellPicture::Grid(view),
                    ids,
                    choice.clone(),
                    chosen,
                    cx,
                ));
                cell_ix += 1;
            }
            grid = grid.child(row);
            child += 1;
        }
        let grid_reveal = self.message_ui.menu.open().map(|open| {
            let mut reveal = open.reactions_reveal.get();
            let sample = reveal.sample(
                crate::ui::surface_reveal::animate(cx),
                cx.background_executor().now(),
            );
            open.reactions_reveal.set(reveal);
            sample
        });
        if grid_reveal.is_some_and(|sample| sample.active) {
            self.request_animation_tick(60, cx);
        }
        container = container.child(grid.when_some(
            grid_reveal.filter(|sample| sample.active),
            |this, sample| {
                this.opacity(0.35 + 0.65 * sample.eased)
                    .mt(px(6. * (1. - sample.eased)))
            },
        ));
        Some(container.into_any_element())
    }

    fn strip_expand_button(
        &self,
        strip: &Rc<StripState>,
        (chat_id, message_id): (ChatId, MessageId),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let label = tr(keys::Q_MISC_SHOW_ALL_REACTIONS);
        self.strip_button("reaction-strip-expand".into(), strip, 0, label.into(), cx)
            .text_color(text_menu())
            .child(Icon::new(gpui_kit::assets::IconName::ChevronDown).size(px(16.)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                // With custom emoji allowed, Telegram Desktop expands into
                // the full selector (search, every reaction, custom packs);
                // otherwise the grid.
                let custom = this
                    .session()
                    .and_then(|s| {
                        s.stickers
                            .message_reaction_options
                            .ready_for(chat_id, message_id)
                    })
                    .is_some_and(|o| o.allow_custom_emoji);
                let position = this.message_ui.menu.at().map(|menu| menu.position);
                match position {
                    Some(position) if custom => {
                        this.open_reaction_selector(chat_id, message_id, position, window, cx);
                    }
                    _ => {
                        // By key: the keys carry on in the grid.
                        if matches!(event, ClickEvent::Keyboard(_))
                            && let Some(open) = this.message_ui.menu.open()
                        {
                            open.strip.pending_focus.set(Some(0));
                        }
                        this.message_ui.menu.expand_reactions_animated(
                            crate::ui::surface_reveal::animate(cx),
                            cx.background_executor().now(),
                        );
                        cx.notify();
                    }
                }
            }))
    }

    /// The strip's share of the open message menu's keys.
    pub(super) fn reaction_strip_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.modifiers.modified() {
            return false;
        }
        let Some(strip) = self.message_ui.menu.open().map(|open| open.strip.clone()) else {
            return false;
        };
        let name = key.key.as_str();
        let rows: Vec<usize> = strip.live().iter().map(|(row, _)| *row).collect();
        if rows.is_empty()
            || self.message_ui.menu.page() != super::message_menu_state::MessageMenuPage::Main
        {
            return false;
        }
        match strip.focused_target(window) {
            Some(at) => match strip_step(&rows, at, name) {
                Some(next) => {
                    strip.focus(next, window, cx);
                    true
                }
                // Up or Down out of it: the menu takes the key, from no row.
                None => {
                    if matches!(name, "up" | "down") {
                        window.focus(&self.frame.menu.focus, cx);
                    }
                    false
                }
            },
            None => {
                let enters = match name {
                    "up" => self.frame.menu.items.at_end(false, window),
                    "down" => self.frame.menu.items.at_end(true, window),
                    _ => false,
                };
                if enters {
                    strip.focus(0, window, cx);
                }
                enters
            }
        }
    }

    /// The window's frame start: the cell the keys moved to is the one
    /// selected.
    pub(super) fn follow_strip_focus(&self, window: &Window, cx: &App) {
        let Some(open) = self.message_ui.menu.open() else {
            return;
        };
        let focused = open.strip.focused_target(window);
        if open.strip.focused.replace(focused) != focused {
            open.strip.select(focused, cx.background_executor().now());
        }
    }

    /// The window's frame end: the focus a key asked for lands.
    pub(super) fn apply_strip_focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(open) = self.message_ui.menu.open()
            && self.message_ui.menu.reactions_expanded()
            && let Some(ix) = open.strip.pending_focus.take()
        {
            open.strip.focus(ix, window, cx);
        }
    }
}

fn moving_picture(view: StickerView) -> impl IntoElement {
    crate::ui::anim_layer::frames(view).size_full()
}

#[cfg(test)]
mod tests {
    use super::strip_step;

    #[test]
    fn arrows_move_in_the_strip_and_leave_it_up_and_down() {
        let strip = [0, 0, 0];
        assert_eq!(strip_step(&strip, 0, "left"), Some(0));
        assert_eq!(strip_step(&strip, 0, "right"), Some(1));
        assert_eq!(strip_step(&strip, 2, "right"), Some(2));
        assert_eq!(strip_step(&strip, 1, "end"), Some(2));
        assert_eq!(strip_step(&strip, 1, "home"), Some(0));
        assert_eq!(strip_step(&strip, 1, "up"), None);
        assert_eq!(strip_step(&strip, 1, "down"), None);
        // A grid of two full rows and a short one.
        let grid = [1, 1, 1, 2, 2, 2, 3];
        assert_eq!(strip_step(&grid, 1, "down"), Some(4));
        assert_eq!(strip_step(&grid, 5, "down"), Some(6));
        assert_eq!(strip_step(&grid, 4, "up"), Some(1));
        assert_eq!(strip_step(&grid, 1, "up"), None);
        assert_eq!(strip_step(&grid, 6, "down"), None);
    }
}
