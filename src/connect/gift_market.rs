//! Connect driver: the gift market (`crate::gift_market`). Resale search
//! and purchase, auction state, following and bids, crafting candidates
//! and the craft itself. The ones that spend Stars (`sendResoldGift`,
//! `placeGiftAuctionBid`, `increaseGiftAuctionBid`, `craftGift`) are only
//! called from a button that names the price or the gifts.
use super::*;
use crate::gift_market::{
    AuctionFetch, AuctionFollow, CraftGift, CraftRun, CraftSession, GiftMarketPurpose, PageLoad,
    ResaleBuy, ResaleFilter, ResaleSearch,
};
use crate::ids::RequestId;
use crate::lang::{keys, tr};
use crate::local_time::now_unix;
use crate::marketplace::GiftPrice;
use crate::state::{PaymentsPurpose, RequestPurpose};
use crate::telegram::envelope::MessageSender;
use crate::telegram::requests as rq;

impl<S: JsonSender> ConnectDriver<S> {
    fn send_market(
        &mut self,
        purpose: GiftMarketPurpose,
        json: impl FnOnce(RequestId) -> String,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self.session.request(
            RequestPurpose::Payments(PaymentsPurpose::GiftMarket(purpose)),
            None,
        );
        self.send_json_request(extra, &json(extra))
    }

    fn market_balance_covers(&self, stars: i64) -> bool {
        self.session
            .payments
            .hub
            .balance
            .is_none_or(|balance| balance.stars >= stars)
    }

    // ---- Resale -------------------------------------------------------

    /// Opens the resale list of a regular gift with the default filter.
    pub fn open_gift_resale(
        &mut self,
        gift_id: i64,
        title: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if gift_id == 0 {
            return Err(ConnectSendError::InvalidRequest);
        }
        let market = &mut self.session.payments.gift_market;
        // A purchase that has gone out keeps its box until it answers.
        if market.buy.as_ref().is_some_and(|buy| buy.sending()) {
            return Err(ConnectSendError::InvalidRequest);
        }
        market.remember_title(gift_id, title);
        market.resale = Some(ResaleSearch::new(gift_id, ResaleFilter::default(), false));
        // A `sendResoldGift` that is out keeps its buy: its answer
        // belongs to it, and the new list does not change what it paid.
        if !market.buy.as_ref().is_some_and(|buy| buy.sending()) {
            market.buy = None;
        }
        self.search_resale_page(false, false)
    }

    /// Applies a new filter (collections, query, sort, payment filter or
    /// attribute pick) within TDLib's limits and reloads from the first
    /// page; an answer to the old filter's request is dropped.
    pub fn set_gift_resale_filter(
        &mut self,
        filter: ResaleFilter,
    ) -> Result<RequestId, ConnectSendError> {
        let max = self.session.payments.gift_market.resale_gift_count_max();
        let search = self
            .session
            .payments
            .gift_market
            .resale
            .as_mut()
            .ok_or(ConnectSendError::InvalidRequest)?;
        if !search.set_filter(filter, max) {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.search_resale_page(false, false)
    }

    /// The next page of the resale list (`craft` = the craft box's list).
    pub fn load_more_gift_resale(&mut self, craft: bool) -> Result<RequestId, ConnectSendError> {
        let market = &self.session.payments.gift_market;
        let search = if craft {
            market.craft.as_ref().map(|craft| &craft.market)
        } else {
            market.resale.as_ref()
        };
        if !search.is_some_and(ResaleSearch::has_more) {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.search_resale_page(craft, true)
    }

    fn search_resale_page(
        &mut self,
        craft: bool,
        more: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let market = &mut self.session.payments.gift_market;
        let search = if craft {
            market.craft.as_mut().map(|craft| &mut craft.market)
        } else {
            market.resale.as_mut()
        }
        .ok_or(ConnectSendError::InvalidRequest)?;
        if !more {
            search.next_offset.clear();
        }
        // A next page extends a list that has an answer; a first page
        // starts it over.
        let extends = more && search.load.answered();
        let gift_id = search.gift_id;
        let filter = search.filter.clone();
        let offset = search.next_offset.clone();
        let for_crafting = search.for_crafting;
        let result = self.send_market(GiftMarketPurpose::SearchResale { gift_id }, |extra| {
            rq::search_gifts_for_resale(extra, &filter, for_crafting, &offset)
        });
        let market = &mut self.session.payments.gift_market;
        let search = if craft {
            market.craft.as_mut().map(|craft| &mut craft.market)
        } else {
            market.resale.as_mut()
        };
        if let Some(search) = search {
            match &result {
                Ok(extra) => {
                    search.load.begin(*extra, extends);
                }
                Err(_) => search
                    .load
                    .send_failed(tr(keys::Q_MISC_COULDNT_REACH_TELEGRAM_TRY_AGAIN).to_string()),
            }
        }
        result
    }

    /// Starts buying the listing named `name` for the user or channel of
    /// `chat_id`, or for the current user (`None`, and always for a craft).
    pub fn start_gift_resale_buy(
        &mut self,
        name: &str,
        recipient: Option<crate::gift_manage::GiftRecipient>,
        for_craft: bool,
    ) -> Result<(), ConnectSendError> {
        let market = &self.session.payments.gift_market;
        // A purchase that has gone out keeps its box until it answers: a
        // second one would not be marked sending and could be paid twice.
        if market.buy.as_ref().is_some_and(|buy| buy.sending()) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let listing = market
            .resale
            .iter()
            .chain(market.craft.as_ref().map(|craft| &craft.market))
            .flat_map(|search| search.listings.iter())
            .find(|listing| listing.gift.name == name && !listing.is_mine())
            .cloned()
            .ok_or(ConnectSendError::InvalidRequest)?;
        let me = self
            .session
            .my_user_id
            .ok_or(ConnectSendError::InvalidRequest)?;
        // The send box's recipient (a contact, a group member, a channel),
        // never the chat that happens to be open.
        let recipient = match recipient.filter(|r| !for_craft && !r.is_self) {
            Some(recipient) => recipient,
            None => crate::gift_manage::GiftRecipient {
                sender: MessageSender::User { user_id: me },
                name: String::new(),
                is_self: true,
                is_channel: false,
            },
        };
        self.session.payments.gift_market.buy = Some(ResaleBuy::new(listing, recipient, for_craft));
        Ok(())
    }

    /// `sendResoldGift` at the price the confirm step showed.
    pub fn buy_gift_resale(
        &mut self,
        price: GiftPrice,
        text: &str,
        hide_name: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let buy = self
            .session
            .payments
            .gift_market
            .buy
            .as_ref()
            .ok_or(ConnectSendError::InvalidRequest)?;
        let limit = self.session.payments.gift_text_length_max;
        let text = text.trim();
        if buy.sending()
            || buy.price() != Some(price)
            || !price.valid()
            || (!text.is_empty() && limit.is_some_and(|max| text.chars().count() > max))
            || matches!(price, GiftPrice::Stars(stars) if !self.market_balance_covers(stars))
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let name = buy.listing.gift.name.clone();
        let owner = buy.recipient.sender;
        let result = self.send_market(GiftMarketPurpose::BuyResale, |extra| {
            crate::telegram::requests_payments::send_marketplace_gift(
                extra, &name, owner, price, text, hide_name,
            )
        });
        if let Ok(extra) = &result
            && let Some(buy) = self.session.payments.gift_market.buy.as_mut()
        {
            buy.begin_send(extra.0);
        }
        result
    }

    // ---- Auctions -----------------------------------------------------

    /// `getGiftAuctionState`; the reducer marks the gift ready for the UI.
    pub fn fetch_gift_auction(&mut self, auction_id: &str) -> Result<RequestId, ConnectSendError> {
        if auction_id.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let gift_id = self
            .session
            .payments
            .gift_market
            .auctions
            .values()
            .find(|state| state.auction_id() == Some(auction_id))
            .map_or(0, |state| state.gift_id());
        let result = self.send_market(GiftMarketPurpose::AuctionState { gift_id }, |extra| {
            rq::get_gift_auction_state(extra, auction_id)
        });
        let market = &mut self.session.payments.gift_market;
        if let Ok(extra) = &result {
            market.auction = AuctionFetch::Loading { request: *extra };
        }
        result
    }

    /// Follows one auction's updates while its box shows (`openGiftAuction`)
    /// and stops following the previous one.
    pub fn follow_gift_auction(&mut self, gift_id: Option<i64>) -> Result<(), ConnectSendError> {
        let was = self.session.payments.gift_market.follow;
        if was.gift_id() == gift_id {
            return Ok(());
        }
        // A follow that never opened has nothing to close. A close that did
        // not go out leaves the follow as it was (the server still sends
        // that auction's updates), and the next call closes it again: the
        // send is refused locally until the connection is ready, so nothing
        // goes out meanwhile.
        if let AuctionFollow::Following { gift_id: old, .. } = was {
            self.send_market(GiftMarketPurpose::CloseAuction, |extra| {
                rq::follow_gift_auction(extra, old, false)
            })?;
        }
        self.session.payments.gift_market.follow = AuctionFollow::None;
        let Some(new) = gift_id else {
            return Ok(());
        };
        let result = self.send_market(GiftMarketPurpose::OpenAuction, |extra| {
            rq::follow_gift_auction(extra, new, true)
        });
        self.session.payments.gift_market.follow = match &result {
            Ok(extra) => AuctionFollow::Following {
                gift_id: new,
                request: *extra,
            },
            Err(_) => AuctionFollow::Failed(new),
        };
        result.map(|_| ())
    }

    /// Places a first bid or raises one to `stars` in total. `recipient` is
    /// who gets the gift. A raise (`increaseGiftAuctionBid`) keeps the
    /// bid's own owner and needs none, so a bid owned by a channel can be
    /// raised; a new bid goes to a user only.
    pub fn bid_gift_auction(
        &mut self,
        gift_id: i64,
        stars: i64,
        recipient: MessageSender,
        text: &str,
        hide_name: bool,
    ) -> Result<RequestId, ConnectSendError> {
        let market = &self.session.payments.gift_market;
        let state = market
            .auctions
            .get(&gift_id)
            .ok_or(ConnectSendError::InvalidRequest)?;
        let mine = state.my_stars();
        let add = stars.saturating_sub(mine);
        if market.bidding.is_some()
            || state.finished(now_unix())
            || stars < state.min_bid_for_me()
            || stars > crate::gift_market::MAX_CUSTOM_BID
            || add <= 0
            || !self.market_balance_covers(add)
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let text = text.trim().to_string();
        // A bid for someone else is placed anew (it changes the recipient
        // and raises it); `increaseGiftAuctionBid` keeps the recipient.
        let same_owner = state
            .my()
            .and_then(|my| my.owner.as_ref())
            .is_none_or(|owner| *owner == recipient);
        let result = if mine > 0 && same_owner {
            self.send_market(GiftMarketPurpose::IncreaseBid { gift_id }, |extra| {
                rq::increase_gift_auction_bid(extra, gift_id, stars)
            })
        } else {
            let MessageSender::User { user_id } = recipient else {
                return Err(ConnectSendError::InvalidRequest);
            };
            if user_id <= 0 {
                return Err(ConnectSendError::InvalidRequest);
            }
            self.send_market(GiftMarketPurpose::PlaceBid { gift_id }, |extra| {
                rq::place_gift_auction_bid(extra, gift_id, stars, user_id, &text, hide_name)
            })
        };
        if let Ok(request) = result {
            self.session.payments.gift_market.bidding = Some((gift_id, request));
        }
        result
    }

    /// `getGiftAuctionAcquiredGifts` for "N items bought".
    pub fn fetch_gift_auction_acquired(
        &mut self,
        gift_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        let acquired = &mut self.session.payments.gift_market.acquired;
        if acquired.get(&gift_id).is_some_and(|list| list.is_loading()) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let sent = self.send_market(GiftMarketPurpose::AcquiredGifts { gift_id }, |extra| {
            rq::get_gift_auction_acquired_gifts(extra, gift_id)
        });
        {
            let list = self
                .session
                .payments
                .gift_market
                .acquired
                .entry(gift_id)
                .or_default();
            match &sent {
                Ok(request) => list.begin_with(*request),
                Err(_) => list.fail("not sent"),
            }
        }
        sent
    }

    /// `getGiftUpgradePreview`: once per gift, and again after a failure.
    /// Called when a box opens, never from a render.
    pub fn fetch_gift_upgrade_preview(
        &mut self,
        gift_id: i64,
    ) -> Result<RequestId, ConnectSendError> {
        let purpose = GiftMarketPurpose::UpgradePreview { gift_id };
        let previews = &mut self.session.payments.gift_market.previews;
        if gift_id == 0 || previews.get(&gift_id).is_some_and(|p| !p.can_ask()) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let sent = self.send_market(purpose, |extra| {
            rq::get_gift_upgrade_preview(extra, gift_id)
        });
        {
            let preview = self
                .session
                .payments
                .gift_market
                .previews
                .entry(gift_id)
                .or_default();
            match &sent {
                Ok(request) => preview.begin_with(*request),
                Err(_) => preview.fail("not sent"),
            }
        }
        sent
    }

    // ---- Crafting -----------------------------------------------------

    /// Opens the craft box with `primary` in the first slot and loads the
    /// other gifts of its collection and the suitable listings.
    pub fn open_gift_craft(&mut self, primary: CraftGift) -> Result<(), ConnectSendError> {
        if primary.gate(true, now_unix()) != crate::gift_market::CraftGate::Ready {
            return Err(ConnectSendError::InvalidRequest);
        }
        let gift_id = primary.gift.regular_gift_id;
        let title = primary.gift.title.clone();
        let market = &mut self.session.payments.gift_market;
        // A purchase in flight keeps its box until it answers. A craft's
        // answer belongs to the box that sent it (`craft_request`), so a new
        // craft box does not take it.
        if market.buy.as_ref().is_some_and(|buy| buy.sending()) {
            return Err(ConnectSendError::InvalidRequest);
        }
        // A craft in flight is not orphaned by a new session: its outcome
        // opens the result box of the session that sent it (`craft_request`).
        if market.craft.as_ref().is_some_and(|craft| craft.crafting()) {
            return Err(ConnectSendError::InvalidRequest);
        }
        market.remember_title(gift_id, &title);
        market.craft = Some(CraftSession::new(primary));
        let _ = self.preload_craft_lists();
        Ok(())
    }

    /// Loads the first page of both "Select Gifts" lists when not loaded.
    pub fn preload_craft_lists(&mut self) -> Result<(), ConnectSendError> {
        let craft = self
            .session
            .payments
            .gift_market
            .craft
            .as_ref()
            .ok_or(ConnectSendError::InvalidRequest)?;
        let (own, market) = (
            craft.candidates_load == PageLoad::Idle,
            craft.market.load == PageLoad::Idle,
        );
        // The two lists are independent: a refused first send fails its own
        // list (its error and Retry show) and the other is still asked.
        let own = if own {
            self.craft_candidates_page(false).map(|_| ())
        } else {
            Ok(())
        };
        let market = if market {
            self.search_resale_page(true, false).map(|_| ())
        } else {
            Ok(())
        };
        own.and(market)
    }

    /// "Retry" of a failed "on sale" list in Select Gifts: the first page
    /// again.
    pub fn retry_craft_listings(&mut self) -> Result<RequestId, ConnectSendError> {
        let failed = self
            .session
            .payments
            .gift_market
            .craft
            .as_ref()
            .is_some_and(|craft| craft.market.load.error().is_some());
        if !failed {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.search_resale_page(true, false)
    }

    /// "Retry" of a failed "your gifts" list in Select Gifts: the first page
    /// again.
    pub fn retry_craft_candidates(&mut self) -> Result<RequestId, ConnectSendError> {
        let failed = self
            .session
            .payments
            .gift_market
            .craft
            .as_ref()
            .is_some_and(|craft| craft.candidates_load.error().is_some());
        if !failed {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.craft_candidates_page(false)
    }

    /// The next page of the user's own gifts for crafting.
    pub fn load_more_craft_candidates(&mut self) -> Result<RequestId, ConnectSendError> {
        let craft = self
            .session
            .payments
            .gift_market
            .craft
            .as_ref()
            .ok_or(ConnectSendError::InvalidRequest)?;
        if craft.candidates_load.is_loading() || craft.candidates_offset.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        self.craft_candidates_page(true)
    }

    fn craft_candidates_page(&mut self, more: bool) -> Result<RequestId, ConnectSendError> {
        let craft = self
            .session
            .payments
            .gift_market
            .craft
            .as_mut()
            .ok_or(ConnectSendError::InvalidRequest)?;
        if !more {
            craft.candidates_offset.clear();
        }
        let extends = more && craft.candidates_load.answered();
        let gift_id = craft.regular_gift_id;
        let offset = craft.candidates_offset.clone();
        let result = self.send_market(GiftMarketPurpose::GiftsForCrafting { gift_id }, |extra| {
            rq::get_gifts_for_crafting(extra, gift_id, &offset)
        });
        if let Some(craft) = self.session.payments.gift_market.craft.as_mut() {
            match &result {
                Ok(extra) => {
                    craft.candidates_load.begin(*extra, extends);
                }
                Err(_) => craft
                    .candidates_load
                    .send_failed(tr(keys::Q_MISC_COULDNT_REACH_TELEGRAM_TRY_AGAIN).to_string()),
            }
        }
        result
    }

    /// `craftGift` with the gifts in the slots.
    pub fn craft_gift(&mut self) -> Result<RequestId, ConnectSendError> {
        let craft = self
            .session
            .payments
            .gift_market
            .craft
            .as_ref()
            .ok_or(ConnectSendError::InvalidRequest)?;
        let now = now_unix();
        if craft.run != CraftRun::Idle
            || craft.slots.is_empty()
            || craft.slots.iter().enumerate().any(|(index, slot)| {
                slot.gate(index == 0, now) != crate::gift_market::CraftGate::Ready
            })
        {
            return Err(ConnectSendError::InvalidRequest);
        }
        let ids: Vec<String> = craft
            .slots
            .iter()
            .map(|slot| slot.received_gift_id.clone())
            .collect();
        let result = self.send_market(GiftMarketPurpose::Craft, |extra| {
            rq::craft_gift(extra, &ids)
        });
        if let Ok(extra) = &result
            && let Some(craft) = self.session.payments.gift_market.craft.as_mut()
        {
            craft.run = CraftRun::Crafting { request: *extra };
        }
        result
    }
}
