//! The gift market's open boxes (`gift_market_ui.rs`): a stack, so Escape
//! and "Back" return to the box below, like tdesktop's layered boxes. The
//! data itself (listings, auction states, bids) lives in the session
//! (`quill::gift_market::GiftMarketState`).
#![deny(clippy::indexing_slicing)]

use gpui_kit::component::input::InputState;
use gpui_kit::component::slider::SliderState;
use gpui_kit::*;
use quill::clock::Instant;
use quill::gift_manage::GiftRecipient;
use quill::gift_market::CraftGift;

/// One box of the gift market.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MarketBox {
    /// The listings of one collection with the filter pills
    /// (`session.payments.gift_market.resale`).
    Resale,
    /// Buying the listing in `session.payments.gift_market.buy`.
    Buy,
    /// "Auction": how auctions work, shown once.
    AuctionAbout { gift_id: i64 },
    /// The auction's dates, rounds and availability.
    AuctionInfo { gift_id: i64 },
    /// "Send a Gift" for an auction gift: message and "Hide My Name".
    AuctionSend { gift_id: i64 },
    /// "Place a Bid": the slider, the places and the top winners.
    AuctionBid {
        gift_id: i64,
        /// Built on the first draw; goes with the box.
        slider: Option<BidSliderUi>,
    },
    /// "{n} Items Bought".
    AuctionBought { gift_id: i64 },
    /// "Change Recipient": the bid is for someone else.
    ChangeRecipient { gift_id: i64 },
    /// "{n} Active Auctions" from the chat-list bar.
    ActiveAuctions,
    /// The models a collectible of this gift can get.
    Variants { gift_id: i64 },
    /// "Gift Crafting": how crafting works, before the craft box.
    CraftInfo,
    /// "Craft Gift": the slots of `session.payments.gift_market.craft`,
    /// then the forge while the craft runs.
    Craft,
    /// "Select Gifts": the user's gifts and the listings for a slot.
    CraftSelect,
    /// The craft's outcome: the new gift or "Crafting Failed".
    CraftResult,
    /// An information box ("Crafting unavailable").
    Notice { title: String, text: String },
}

impl MarketBox {
    /// A "Place a Bid" box without its slider yet.
    pub(super) fn bid(gift_id: i64) -> Self {
        Self::AuctionBid {
            gift_id,
            slider: None,
        }
    }

    /// The auction this box shows, to follow its updates.
    pub(super) fn auction(&self) -> Option<i64> {
        match self {
            Self::AuctionInfo { gift_id }
            | Self::AuctionSend { gift_id }
            | Self::AuctionBid { gift_id, .. }
            | Self::AuctionBought { gift_id }
            | Self::ChangeRecipient { gift_id } => Some(*gift_id),
            _ => None,
        }
    }
}

/// The bid slider of the open bid box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BidSliderUi {
    pub(super) state: Entity<SliderState>,
    /// The amount the slider (or the custom field) chose.
    pub(super) chosen: i64,
    /// The `(min, max)` the track was built for; rebuilt when a new bid
    /// moves them.
    pub(super) bounds: (i64, i64),
    /// The "Custom Amount" field, open only over this slider.
    pub(super) custom: Option<CustomBidUi>,
}

/// "Custom Amount" for a bid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CustomBidUi {
    pub(super) input: Entity<InputState>,
    pub(super) error: Option<String>,
}

/// Where an auction open was asked from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpeningFrom {
    /// The send-gift box: the bid is for its recipient.
    SendBox,
    /// A link or another box: the bid is for the user.
    Elsewhere,
}

/// What the open boxes share: who a bid or a purchase is for, "Hide My
/// Name", and whether an auction's state is being asked for to open its
/// box. One value for the whole stack, so it goes with the stack
/// (`GiftMarketUi::drop_orphans`): the last box leaving, however it left,
/// ends a pending open and forgets the recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MarketFlow {
    Boxes {
        /// The send-gift box's recipient, or a raised bid's owner; none:
        /// the user.
        recipient: Option<GiftRecipient>,
        hide_name: bool,
    },
    /// Like `Boxes`, and the auction state asked as `request` opens its
    /// box when it arrives. An answer to any other request is not this
    /// one's.
    Opening {
        request: quill::ids::RequestId,
        /// Where the ask came from: from the send-gift box, whose recipient
        /// the bid uses, the answer is dropped once that box is gone.
        from: OpeningFrom,
        recipient: Option<GiftRecipient>,
        hide_name: bool,
    },
}

impl Default for MarketFlow {
    fn default() -> Self {
        Self::Boxes {
            recipient: None,
            hide_name: false,
        }
    }
}

impl MarketFlow {
    fn names(&mut self) -> (&mut Option<GiftRecipient>, &mut bool) {
        match self {
            Self::Boxes {
                recipient,
                hide_name,
            }
            | Self::Opening {
                recipient,
                hide_name,
                ..
            } => (recipient, hide_name),
        }
    }

    pub(super) fn recipient(&self) -> Option<&GiftRecipient> {
        match self {
            Self::Boxes { recipient, .. } | Self::Opening { recipient, .. } => recipient.as_ref(),
        }
    }

    pub(super) fn hide_name(&self) -> bool {
        match self {
            Self::Boxes { hide_name, .. } | Self::Opening { hide_name, .. } => *hide_name,
        }
    }

    pub(super) fn set_recipient(&mut self, next: Option<GiftRecipient>) {
        *self.names().0 = next;
    }

    pub(super) fn set_hide_name(&mut self, on: bool) {
        *self.names().1 = on;
    }

    /// The auction state was asked as `request`: its box opens on the
    /// answer. A new ask replaces the one before (the session keeps only
    /// the newest fetch).
    pub(super) fn begin_opening(&mut self, request: quill::ids::RequestId, from: OpeningFrom) {
        let (recipient, hide_name) = {
            let (recipient, hide_name) = self.names();
            (recipient.take(), *hide_name)
        };
        *self = Self::Opening {
            request,
            from,
            recipient,
            hide_name,
        };
    }

    /// The pending open ended (its box opened, or it failed or was
    /// replaced).
    pub(super) fn end_opening(&mut self) {
        if let Self::Opening {
            recipient,
            hide_name,
            ..
        } = self
        {
            *self = Self::Boxes {
                recipient: recipient.take(),
                hide_name: *hide_name,
            };
        }
    }

    /// The request of the pending open and where it was asked from.
    pub(super) fn opening(&self) -> Option<(quill::ids::RequestId, OpeningFrom)> {
        match self {
            Self::Opening { request, from, .. } => Some((*request, *from)),
            Self::Boxes { .. } => None,
        }
    }
}

/// The sticker files whose download the driver refused. A refused file is
/// not asked for again while the same files are shown: the entry is settled
/// (emptied) when the set of shown files changes or the boxes close, so a
/// refusal never turns into a send at every frame.
#[derive(Debug, Default)]
pub(crate) struct RefusedFiles {
    /// The files shown when the refusals were recorded.
    shown: Vec<quill::ids::FileId>,
    refused: Vec<quill::ids::FileId>,
}

impl RefusedFiles {
    /// Settles against the files shown now (sorted, deduplicated): a
    /// different set forgets every refusal.
    pub(super) fn settle(&mut self, shown: &[quill::ids::FileId]) {
        if self.shown != shown {
            self.shown = shown.to_vec();
            self.refused.clear();
        }
    }

    pub(super) fn is_refused(&self, file: quill::ids::FileId) -> bool {
        self.refused.contains(&file)
    }

    pub(super) fn refuse(&mut self, file: quill::ids::FileId) {
        if !self.refused.contains(&file) {
            self.refused.push(file);
        }
    }
}

/// A collection the resale box's picker can add to the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResaleCollection {
    pub(super) gift_id: i64,
    pub(super) title: String,
    pub(super) sticker: Option<quill::telegram::envelope::StickerContent>,
    pub(super) listed: i32,
}

/// The resale box's own widgets: its search field and the collections its
/// picker offers. Built when the box opens; goes with it.
pub(crate) struct ResaleBoxUi {
    pub(super) query: Entity<InputState>,
    pub(super) collections: Vec<ResaleCollection>,
    pub(super) _changes: Subscription,
}

pub(crate) struct GiftMarketUi {
    pub(super) stack: Vec<MarketBox>,
    /// The search field and picker of the resale box, while it is open.
    pub(super) resale: Option<ResaleBoxUi>,
    /// Who a bid is for, "Hide My Name", and an auction waiting to open.
    pub(super) flow: MarketFlow,
    /// Sticker downloads the driver refused for the files shown now.
    pub(super) refused_files: RefusedFiles,
    /// How often the chat-list bar opened its box (one tap, one open).
    #[cfg(test)]
    pub(super) bar_opens: usize,
    /// Where the craft stands: the gift its boxes were opened for, and the
    /// forge once it runs.
    pub(super) craft: CraftStage,
}

/// The craft flow of the open boxes: one value, so the forge cannot run
/// without the gift it was started for.
#[derive(Debug, Clone, Default)]
pub(crate) enum CraftStage {
    #[default]
    Idle,
    /// The gift the craft info box was opened for.
    Chosen(CraftGift),
    /// The forge runs at least `FORGE_SECONDS` from `since`; it ends when
    /// the craft is answered, and `primary` is kept for the boxes below. The
    /// craft in flight (its request and answer) is the session's alone
    /// (`CraftSession::run`); this holds only the forge's own clock.
    Forging {
        primary: Option<CraftGift>,
        since: Instant,
    },
}

impl CraftStage {
    pub(super) fn primary(&self) -> Option<&CraftGift> {
        match self {
            Self::Idle => None,
            Self::Chosen(gift) => Some(gift),
            Self::Forging { primary, .. } => primary.as_ref(),
        }
    }

    pub(super) fn forge_since(&self) -> Option<Instant> {
        match self {
            Self::Forging { since, .. } => Some(*since),
            _ => None,
        }
    }

    /// The craft info box opens for `gift`. A running forge is never
    /// replaced (its answer would have no stage to end): returns whether
    /// the gift was taken.
    pub(super) fn choose(&mut self, gift: CraftGift) -> bool {
        if matches!(self, Self::Forging { .. }) {
            return false;
        }
        *self = Self::Chosen(gift);
        true
    }

    /// The forge starts (or restarts) at `since`.
    pub(super) fn start_forge(&mut self, since: Instant) {
        let primary = self.primary().cloned();
        *self = Self::Forging { primary, since };
    }

    /// The forge ended: the chosen gift stays for the boxes below.
    pub(super) fn end_forge(&mut self) {
        if let Self::Forging { primary, .. } = self {
            *self = match primary.take() {
                Some(gift) => Self::Chosen(gift),
                None => Self::Idle,
            };
        }
    }
}

/// The auction a bid box follows (`openGiftAuction`) is followed by the
/// account's own client: it stops with the box, as tdesktop closes it, so
/// the account going to the background does not keep applying its updates
/// (the next account's frame upkeep follows nothing on its own driver).
impl crate::ui::on_screen::Farewell for GiftMarketUi {
    fn farewell(
        app: &mut crate::ui::app::QuillApp,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<crate::ui::app::QuillApp>,
    ) {
        if let Some(live) = app.live.as_mut() {
            let _ = live.driver.follow_gift_auction(None);
        }
    }
}

impl GiftMarketUi {
    pub(super) fn new() -> Self {
        Self {
            stack: Vec::new(),
            resale: None,
            flow: MarketFlow::default(),
            refused_files: RefusedFiles::default(),
            #[cfg(test)]
            bar_opens: 0,
            craft: CraftStage::Idle,
        }
    }

    /// Closes the top box. What only a closed box owned goes with it.
    pub(super) fn pop(&mut self) -> Option<MarketBox> {
        let popped = self.stack.pop();
        self.drop_orphans();
        popped
    }

    /// Closes every box.
    pub(super) fn clear(&mut self) {
        self.stack.clear();
        self.drop_orphans();
    }

    /// Closes the boxes `done` picks, wherever they sit in the stack.
    pub(super) fn close_where(&mut self, done: impl Fn(&MarketBox) -> bool) {
        self.stack.retain(|entry| !done(entry));
        self.drop_orphans();
    }

    /// What only the open boxes owned goes with the last of them, however
    /// it left (back, replace, clear): the recipient, a pending open and the
    /// refused file asks. "Hide My Name" belongs to the send, change and bid
    /// boxes of one bid: when the last of those leaves, it goes, so the
    /// next auction starts clean.
    fn drop_orphans(&mut self) {
        if self.stack.is_empty() {
            self.flow = MarketFlow::default();
            self.refused_files = RefusedFiles::default();
        }
        if !self.stack.contains(&MarketBox::Resale) {
            self.resale = None;
        }
        let naming = self.stack.iter().any(|entry| {
            matches!(
                entry,
                MarketBox::AuctionSend { .. }
                    | MarketBox::AuctionBid { .. }
                    | MarketBox::ChangeRecipient { .. }
            )
        });
        if !naming {
            self.flow.set_hide_name(false);
        }
    }

    /// The slider (and custom field) of the open bid box for `gift_id`.
    pub(super) fn bid(&self, gift_id: i64) -> Option<&BidSliderUi> {
        self.stack.iter().rev().find_map(|entry| match entry {
            MarketBox::AuctionBid {
                gift_id: id,
                slider,
            } if *id == gift_id => slider.as_ref(),
            _ => None,
        })
    }

    pub(super) fn bid_mut(&mut self, gift_id: i64) -> Option<&mut BidSliderUi> {
        self.stack.iter_mut().rev().find_map(|entry| match entry {
            MarketBox::AuctionBid {
                gift_id: id,
                slider,
            } if *id == gift_id => slider.as_mut(),
            _ => None,
        })
    }

    /// The slider slot of the bid box for `gift_id`.
    pub(super) fn bid_slot(&mut self, gift_id: i64) -> Option<&mut Option<BidSliderUi>> {
        self.stack.iter_mut().rev().find_map(|entry| match entry {
            MarketBox::AuctionBid {
                gift_id: id,
                slider,
            } if *id == gift_id => Some(slider),
            _ => None,
        })
    }

    pub(super) fn top(&self) -> Option<&MarketBox> {
        self.stack.last()
    }

    /// Opens `next` above the current box (or replaces an equal top).
    pub(super) fn push(&mut self, next: MarketBox) {
        if self.stack.last() != Some(&next) {
            self.stack.push(next);
        }
    }
}

#[cfg(test)]
mod refused_files_tests {
    use super::RefusedFiles;
    use quill::ids::FileId;

    #[test]
    fn a_refused_file_waits_until_the_shown_files_change() {
        let (a, b) = (FileId(1), FileId(2));
        let mut refused = RefusedFiles::default();
        refused.settle(&[a, b]);
        refused.refuse(a);
        refused.settle(&[a, b]);
        assert!(
            refused.is_refused(a),
            "same files next frame: not asked again"
        );
        assert!(!refused.is_refused(b));
        refused.settle(&[a]);
        assert!(!refused.is_refused(a), "a different set asks again");
    }
}
