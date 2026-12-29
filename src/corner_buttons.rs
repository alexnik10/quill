//! The reply and reaction buttons beside a hovered bubble (tdesktop
//! `ListWidget::replyButtonParameters` / `reactionButtonParameters`, and
//! the `cornerReply` / `cornerReaction` settings), and where they stand
//! (docs/decisions/quick-action-column.md). Kept pure so it is unit tested.
#![deny(clippy::indexing_slicing)]

use crate::ids::{ChatId, MessageId};
use crate::state::SendState;

/// A button's hit target, across and down (tdesktop `historyFastShareSize`
/// is 30, its corner reply button 28 or so).
pub const SIZE: f32 = 28.;
/// Between two buttons.
pub const GAP: f32 = 2.;
/// From one button to the next.
const STEP: f32 = SIZE + GAP;
/// Between the bubble and the buttons.
const MARGIN: f32 = 6.;
/// How far the buttons may reach past the bubble's height without coming
/// over the row beside it: about the space between two messages.
const SLACK: f32 = 8.;
/// Kept free at the edges of what a reader sees of the history.
const EDGE: f32 = 2.;

/// Which of the (reply, react) buttons show. `prefs` is the two settings
/// (both on by default, as in Telegram Desktop; unknown means defaults).
/// Reply needs a sent message, react one that can take reactions.
pub fn visible(prefs: Option<(bool, bool)>, replyable: bool, reactable: bool) -> (bool, bool) {
    let (reply, react) = prefs.unwrap_or((true, true));
    (reply && replyable, react && reactable)
}

/// A box in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    fn holds(&self, inner: &Self) -> bool {
        inner.left >= self.left
            && inner.right <= self.right
            && inner.top >= self.top
            && inner.bottom <= self.bottom
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }
}

/// The side of the bubble the buttons stand on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// What the buttons are placed by.
#[derive(Debug, Clone, Copy)]
pub struct Beside {
    pub bubble: Area,
    /// What a reader sees of the history, less its scrollbar.
    pub safe: Area,
    pub side: Side,
    /// The reaction button on the bubble's lower corner, when it has one:
    /// the buttons step past it.
    pub reaction: Option<Area>,
}

/// Where the buttons are: a column, or a grid where a column has no room.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub area: Area,
    count: usize,
    columns: usize,
    side: Side,
}

/// What `n` buttons in a row (or a column) take.
fn extent(n: usize) -> f32 {
    n as f32 * STEP - GAP
}

/// How many buttons `room` holds in a row (or a column); never none.
fn fitting(room: f32) -> usize {
    (((room + GAP) / STEP).floor().max(1.)) as usize
}

/// Place `count` buttons beside a bubble: one column from its top. A bubble
/// too short for the column gets as many columns as it takes to stay within
/// its height, so that the buttons keep off the messages above and below,
/// while there is room beside it. Out of that room they reach up over the
/// row above, and with none left there either, in over the bubble. They
/// never leave `safe`.
pub fn place(count: usize, beside: Beside) -> Placement {
    let Beside {
        bubble,
        safe,
        side,
        reaction,
    } = beside;
    let count = count.max(1);
    // From the bubble's edge, or from the reaction button's outer one.
    let near = match side {
        Side::Right => reaction.map_or(bubble.right + MARGIN, |r| r.right + GAP),
        Side::Left => reaction.map_or(bubble.left - MARGIN, |r| r.left - GAP),
    };
    let beside_it = match side {
        Side::Right => safe.right - EDGE - near,
        Side::Left => near - safe.left - EDGE,
    };
    let (safe_top, safe_bottom) = (safe.top + EDGE, safe.bottom - EDGE);
    // The part of the bubble in sight.
    let top = bubble.top.max(safe_top);
    let bottom = bubble.bottom.min(safe_bottom);
    let within = count.div_ceil(fitting(bottom - top + SLACK));
    let columns = within.min(fitting(beside_it));
    let above = fitting(bottom + SLACK / 2. - safe_top);
    let columns = columns.max(count.div_ceil(above));
    let (width, height) = (extent(columns), extent(count.div_ceil(columns)));

    let y = if height > bottom - top + SLACK {
        bottom - height
    } else {
        (top + GAP).min((top + bottom - height) / 2.)
    };
    let y = y.min(safe_bottom - height).max(safe_top);
    let x = match side {
        Side::Right => near,
        Side::Left => near - width,
    };
    let x = x.min(safe.right - EDGE - width).max(safe.left + EDGE);
    let at = |x: f32, y: f32| Area {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    };
    let mut area = at(x, y);
    // Held in by the edge, they would lie on the reaction button: they go
    // on its inner side, or in a pane too narrow for that above or below it.
    if let Some(reaction) = reaction.filter(|r| r.overlaps(&area)) {
        let inner = match side {
            Side::Right => reaction.left - GAP - width,
            Side::Left => reaction.right + GAP,
        };
        let clear = [
            at(inner, y),
            at(x, reaction.top - GAP - height),
            at(x, reaction.bottom + GAP),
        ];
        area = clear
            .into_iter()
            .find(|area| safe.holds(area))
            .unwrap_or(area);
    }
    Placement {
        area,
        count,
        columns,
        side,
    }
}

impl Placement {
    /// The top left corner of the button `ix`. They read left to right and
    /// down; a last row that is not full stays by the bubble.
    pub fn button(&self, ix: usize) -> (f32, f32) {
        let (row, column) = (ix / self.columns, ix % self.columns);
        let in_row = self
            .count
            .saturating_sub(row * self.columns)
            .min(self.columns);
        let skipped = match self.side {
            Side::Left => self.columns - in_row,
            Side::Right => 0,
        };
        (
            self.area.left + (column + skipped) as f32 * STEP,
            self.area.top + row as f32 * STEP,
        )
    }

    /// The parts over other rows, above and below a bubble from `top` to
    /// `bottom`, however low: a row with no padding ends where its bubble does.
    pub fn over_rows(&self, top: f32, bottom: f32) -> [Option<Area>; 2] {
        let Area {
            left,
            right,
            top: from,
            bottom: to,
        } = self.area;
        let part = |top: f32, bottom: f32| {
            (bottom > top).then_some(Area {
                left,
                top,
                right,
                bottom,
            })
        };
        [part(from, to.min(top)), part(from.max(bottom), to)]
    }
}

/// The kind of chat a message sits in, as far as the fast share button
/// cares (tdesktop `Message::displayFastShare`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastShareChat {
    /// A broadcast channel (a supergroup that is not a megagroup).
    Channel,
    /// A one-to-one chat; `bot` when the other side is a bot.
    Private { bot: bool },
    /// Groups, megagroups, secret chats and anything unknown.
    Other,
}

/// What the fast share decision reads from a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FastShareFacts {
    pub chat: FastShareChat,
    /// Where the send stands; only a message the server has gets the button.
    pub send: SendState,
    pub outgoing: bool,
    /// Forwarding is allowed: not protected content, not a secret chat, not
    /// an anchored ephemeral message, and `messageProperties.can_be_forwarded`
    /// when TDLib's answer for the message is cached.
    pub forwardable: bool,
    /// The message is a forward whose original sender is a broadcast channel
    /// and which does not show the forwarder (tdesktop
    /// `showForwardsFromSender`: Saved Messages, Replies, verification codes).
    pub forwarded_from_channel: bool,
    /// The row sits in a reply thread (comments); tdesktop `Context::Replies`
    /// never shows the go-to-original button there.
    pub reply_thread: bool,
    /// Where a forward was made from (tdesktop `savedFromPeer` and
    /// `savedFromMsgId`), set for forwards in Saved Messages.
    pub forward_source: Option<(ChatId, MessageId)>,
    /// The content is one a bot sent that `allowsFastShare`: files, photos,
    /// GIFs and videos, games, albums and link previews.
    pub media: bool,
}

/// The round button beside the bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastShare {
    /// Open the forward picker for the message.
    Share,
    /// Jump to the message this one was forwarded from.
    GoToOriginal(ChatId, MessageId),
}

/// Whether the message gets the fast share button, and which one. Mirrors
/// `displayGoToOriginal` (a forward that remembers its source, wins on
/// click) and `displayFastShare` (channel posts; forwards from channels and
/// bot media in private chats), the latter only when forwarding is allowed.
pub fn fast_share(facts: FastShareFacts) -> Option<FastShare> {
    if facts.send != SendState::Delivered {
        return None;
    }
    if let Some((chat_id, message_id)) = facts.forward_source
        && !facts.reply_thread
    {
        return Some(FastShare::GoToOriginal(chat_id, message_id));
    }
    if !facts.forwardable {
        return None;
    }
    let shown = match facts.chat {
        FastShareChat::Channel => true,
        FastShareChat::Private { bot } => {
            !facts.outgoing && (facts.forwarded_from_channel || (bot && facts.media))
        }
        FastShareChat::Other => false,
    };
    shown.then_some(FastShare::Share)
}

#[cfg(test)]
mod tests {
    use super::{
        Area, Beside, FastShare, FastShareChat, FastShareFacts, GAP, Placement, SIZE, Side,
        fast_share, place, visible,
    };
    use crate::ids::{ChatId, MessageId};
    use crate::state::SendState;

    fn facts(chat: FastShareChat) -> FastShareFacts {
        FastShareFacts {
            chat,
            send: SendState::Delivered,
            outgoing: false,
            forwardable: true,
            forwarded_from_channel: false,
            reply_thread: false,
            forward_source: None,
            media: false,
        }
    }

    #[test]
    fn channel_posts_get_the_share_button() {
        assert_eq!(
            fast_share(facts(FastShareChat::Channel)),
            Some(FastShare::Share)
        );
    }

    #[test]
    fn protected_or_unsent_channel_posts_do_not() {
        let mut f = facts(FastShareChat::Channel);
        f.forwardable = false;
        assert_eq!(fast_share(f), None);
        f.forwardable = true;
        f.send = SendState::Unconfirmed;
        assert_eq!(fast_share(f), None);
    }

    #[test]
    fn groups_never_get_it() {
        assert_eq!(fast_share(facts(FastShareChat::Other)), None);
    }

    #[test]
    fn private_chats_share_channel_forwards_and_bot_media() {
        let private = |bot| facts(FastShareChat::Private { bot });
        assert_eq!(fast_share(private(false)), None);
        let mut forwarded = private(false);
        forwarded.forwarded_from_channel = true;
        assert_eq!(fast_share(forwarded), Some(FastShare::Share));
        forwarded.outgoing = true;
        assert_eq!(fast_share(forwarded), None);
        let mut bot = private(true);
        assert_eq!(fast_share(bot), None);
        bot.media = true;
        assert_eq!(fast_share(bot), Some(FastShare::Share));
        bot.forwardable = false;
        assert_eq!(fast_share(bot), None);
    }

    #[test]
    fn forwards_with_a_source_go_to_the_original_even_when_protected() {
        let mut f = facts(FastShareChat::Private { bot: false });
        f.forward_source = Some((ChatId(7), MessageId(9)));
        f.forwardable = false;
        assert_eq!(
            fast_share(f),
            Some(FastShare::GoToOriginal(ChatId(7), MessageId(9)))
        );
        f.send = SendState::Unconfirmed;
        assert_eq!(fast_share(f), None);
    }

    #[test]
    fn reply_threads_never_go_to_the_original() {
        let mut f = facts(FastShareChat::Channel);
        f.forward_source = Some((ChatId(7), MessageId(9)));
        f.reply_thread = true;
        assert_eq!(fast_share(f), Some(FastShare::Share));
        f.chat = FastShareChat::Other;
        assert_eq!(fast_share(f), None);
    }

    #[test]
    fn both_buttons_show_by_default() {
        assert_eq!(visible(None, true, true), (true, true));
    }

    #[test]
    fn settings_hide_their_button() {
        assert_eq!(visible(Some((false, true)), true, true), (false, true));
        assert_eq!(visible(Some((true, false)), true, true), (true, false));
        assert_eq!(visible(Some((false, false)), true, true), (false, false));
    }

    #[test]
    fn unsent_or_unreactable_messages_lose_buttons() {
        assert_eq!(visible(None, false, false), (false, false));
        assert_eq!(visible(None, true, false), (true, false));
    }

    fn area(left: f32, top: f32, width: f32, height: f32) -> Area {
        Area {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    /// The history, 600 tall, with 16 less for its scrollbar.
    fn safe(width: f32) -> Area {
        area(0., 0., width - 16., 600.)
    }

    /// The reaction button of a bubble, as `hover_reaction` puts it.
    fn reaction(bubble: Area, side: Side, view: Area) -> Area {
        let x = match side {
            Side::Right => bubble.right + 7.,
            Side::Left => bubble.left - 7.,
        };
        let x = x.min(view.right + 16. - 22.).max(view.left + 22.);
        area(x - 18., bubble.bottom - 25., 36., 32.)
    }

    fn buttons(placed: &Placement, count: usize) -> Vec<Area> {
        (0..count)
            .map(|ix| placed.button(ix))
            .map(|(x, y)| area(x, y, SIZE, SIZE))
            .collect()
    }

    #[test]
    fn a_button_is_no_smaller_than_28() {
        const { assert!(SIZE >= 28.) };
    }

    #[test]
    fn a_tall_bubble_gets_one_column_from_its_top() {
        for side in [Side::Right, Side::Left] {
            let bubble = area(300., 100., 200., 200.);
            let placed = place(
                5,
                Beside {
                    bubble,
                    safe: safe(900.),
                    side,
                    reaction: None,
                },
            );
            let all = buttons(&placed, 5);
            let first = all.first().expect("five");
            assert_eq!(first.top, 102.);
            assert!(all.iter().all(|b| b.left == first.left), "{all:?}");
            for (upper, lower) in all.iter().zip(all.iter().skip(1)) {
                assert_eq!(lower.top - upper.bottom, GAP);
            }
            match side {
                Side::Right => assert_eq!(first.left, bubble.right + 6.),
                Side::Left => assert_eq!(first.right, bubble.left - 6.),
            }
            assert_eq!(placed.over_rows(bubble.top, bubble.bottom), [None, None]);
        }
    }

    #[test]
    fn a_line_with_room_beside_it_keeps_its_buttons_off_other_rows() {
        for side in [Side::Right, Side::Left] {
            for count in 1..=5 {
                let bubble = area(350., 300., 120., 33.);
                let placed = place(
                    count,
                    Beside {
                        bubble,
                        safe: safe(900.),
                        side,
                        reaction: Some(reaction(bubble, side, safe(900.))),
                    },
                );
                assert_eq!(placed.over_rows(bubble.top, bubble.bottom), [None, None]);
                // Centred on the line.
                assert!((placed.area.top + placed.area.bottom - 633.).abs() <= 1.);
            }
        }
    }

    /// Two in a row of three stay by the bubble, on either side of it.
    #[test]
    fn a_last_row_that_is_not_full_stays_by_the_bubble() {
        let bubble = area(350., 300., 120., 52.);
        for side in [Side::Right, Side::Left] {
            let placed = place(
                5,
                Beside {
                    bubble,
                    safe: safe(900.),
                    side,
                    reaction: None,
                },
            );
            let all = buttons(&placed, 5);
            let last = all.get(3..).expect("a second row");
            let nearest = match side {
                Side::Right => last
                    .iter()
                    .map(|b| b.left - bubble.right)
                    .fold(99., f32::min),
                Side::Left => last
                    .iter()
                    .map(|b| bubble.left - b.right)
                    .fold(99., f32::min),
            };
            assert_eq!(nearest, 6., "{side:?}: {all:?}");
        }
    }

    /// Whatever the bubble: every button is whole and in sight, clear of the
    /// scrollbar, of the other buttons and of the reaction button.
    #[test]
    fn buttons_stay_in_sight_beside_any_bubble() {
        for pane in [260_f32, 380., 500., 900., 1600.] {
            let safe = safe(pane);
            for share in [0.1_f32, 0.5, 0.8, 1.] {
                let width = (pane - 24.) * share;
                for height in [20., 33., 52., 90., 430., 2000.] {
                    for top in [-1900., -30., -5., 0., 200., 540., 590.] {
                        for side in [Side::Right, Side::Left] {
                            let left = match side {
                                Side::Right => 12.,
                                Side::Left => pane - 12. - width,
                            };
                            let bubble = area(left, top, width, height);
                            // Out of sight: no pointer on it.
                            if bubble.bottom <= safe.top || bubble.top >= safe.bottom {
                                continue;
                            }
                            for corner in [None, Some(reaction(bubble, side, safe))] {
                                for count in 1..=5 {
                                    let placed = place(
                                        count,
                                        Beside {
                                            bubble,
                                            safe,
                                            side,
                                            reaction: corner,
                                        },
                                    );
                                    let all = buttons(&placed, count);
                                    let at = format!("{count} {bubble:?} {side:?} {all:?}");
                                    for (ix, button) in all.iter().enumerate() {
                                        assert!(safe.holds(button), "{at}");
                                        assert!(placed.area.holds(button), "{at}");
                                        assert!(
                                            all.iter().skip(ix + 1).all(|b| !b.overlaps(button)),
                                            "{at}"
                                        );
                                        assert!(
                                            corner.is_none_or(|c| !c.overlaps(button)),
                                            "{at} on {corner:?}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// A plain line with no padding is lower than a button: what of the
    /// button is past it is the line's too, however little.
    #[test]
    fn a_button_past_a_low_line_belongs_to_it_all_over() {
        for height in [21., 22., 27.] {
            let bubble = area(350., 300., 120., height);
            let placed = place(
                2,
                Beside {
                    bubble,
                    safe: safe(900.),
                    side: Side::Right,
                    reaction: None,
                },
            );
            let [above, below] = placed.over_rows(bubble.top, bubble.bottom);
            let (above, below) = (above.expect("above"), below.expect("below"));
            assert_eq!((above.top, above.bottom), (placed.area.top, bubble.top));
            assert_eq!(
                (below.top, below.bottom),
                (bubble.bottom, placed.area.bottom)
            );
        }
    }

    /// The row below is drawn over this one: with the row in sight, nothing
    /// reaches down into it.
    #[test]
    fn a_short_wide_bubble_has_its_buttons_reach_up() {
        let bubble = area(12., 300., 284., 33.);
        let placed = place(
            5,
            Beside {
                bubble,
                safe: safe(380.),
                side: Side::Right,
                reaction: None,
            },
        );
        let [above, below] = placed.over_rows(bubble.top, bubble.bottom);
        assert!(above.is_some_and(|part| part.bottom == bubble.top));
        assert_eq!(below, None);
        assert!(placed.area.left >= bubble.right, "beside it");
    }
}
