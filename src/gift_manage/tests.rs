//! Parsing and gating tests for received-gift management and sending.
use crate::gift_manage::{
    GiftLimits, GiftManagePayload, PinGate, ResaleGate, SendGate, TransferGate, parse_payload,
    parse_stars_input, pinned_ids, pins_with, pins_without, valid_collection_name,
};
use crate::premium_hub::{ReceivedGift, parse_received_gift};
use crate::telegram::envelope::MessageSender;
use serde_json::{Value, json};

const NOW: i64 = 1_000_000;

fn regular(extra: Value) -> ReceivedGift {
    let mut v = json!({
        "@type": "receivedGift", "received_gift_id": "r1", "date": 5,
        "is_saved": true, "can_be_upgraded": true, "sell_star_count": 40,
        "prepaid_upgrade_star_count": 0,
        "gift": {"@type": "sentGiftRegular", "gift": {
            "@type": "gift", "id": "9", "star_count": 100, "upgrade_star_count": 30}},
    });
    merge(&mut v, extra);
    parse_received_gift(&v).unwrap()
}

fn unique(extra: Value) -> ReceivedGift {
    let mut v = json!({
        "@type": "receivedGift", "received_gift_id": "u1", "date": 5,
        "is_saved": true, "can_be_transferred": true, "transfer_star_count": 25,
        "next_transfer_date": 0, "next_resale_date": 0,
        "gift": {"@type": "sentGiftUpgraded", "gift": {
            "@type": "upgradedGift", "title": "Plush Pepe", "number": 4}},
    });
    merge(&mut v, extra);
    parse_received_gift(&v).unwrap()
}

fn merge(base: &mut Value, extra: Value) {
    if let (Some(base), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        for (k, v) in extra {
            base.insert(k.clone(), v.clone());
        }
    }
}

#[test]
fn received_gift_keeps_the_owner_action_fields() {
    let gift = unique(json!({
        "collection_ids": [3, 5], "next_transfer_date": 77,
        "gift": {"@type": "sentGiftUpgraded", "gift": {
            "@type": "upgradedGift", "title": "Plush Pepe", "number": 4,
            "resale_parameters": {"@type": "giftResaleParameters", "star_count": 900, "gram_only": false}}}
    }));
    assert_eq!(gift.manage.collection_ids, vec![3, 5]);
    assert!(gift.in_collection(5) && !gift.in_collection(4));
    assert_eq!(gift.manage.transfer_star_count, 25);
    assert_eq!(gift.manage.next_transfer_date, 77);
    assert!(gift.manage.listed);
    assert_eq!(gift.manage.resale_star_count, 900);
    let plain = regular(json!({}));
    assert_eq!(plain.manage.upgrade_star_count, 30);
    assert!(!plain.manage.listed);
}

#[test]
fn pin_gate_needs_an_upgraded_saved_gift_and_a_free_slot() {
    assert_eq!(unique(json!({})).pin_gate(true, 0, 6), PinGate::Pin);
    assert_eq!(unique(json!({})).pin_gate(true, 6, 6), PinGate::Full);
    assert_eq!(
        unique(json!({})).pin_gate(false, 0, 6),
        PinGate::Unavailable
    );
    assert_eq!(
        unique(json!({"is_saved": false})).pin_gate(true, 0, 6),
        PinGate::Unavailable
    );
    assert_eq!(
        regular(json!({})).pin_gate(true, 0, 6),
        PinGate::Unavailable
    );
    // A pinned gift can always be unpinned, even at the limit.
    assert_eq!(
        unique(json!({"is_pinned": true})).pin_gate(true, 6, 6),
        PinGate::Unpin
    );
}

#[test]
fn pin_order_helpers() {
    let a = unique(json!({"received_gift_id": "a", "is_pinned": true}));
    let b = unique(json!({"received_gift_id": "b"}));
    let c = unique(json!({"received_gift_id": "c", "is_pinned": true}));
    let ids = pinned_ids(&[a, b, c]);
    assert_eq!(ids, vec!["a", "c"]);
    assert_eq!(pins_with(&ids, "b"), vec!["a", "c", "b"]);
    assert_eq!(pins_with(&ids, "a"), vec!["c", "a"]);
    assert_eq!(pins_without(&ids, "a"), vec!["c"]);
}

#[test]
fn upgrade_cost_is_free_when_prepaid_and_only_for_regular_own_gifts() {
    assert_eq!(regular(json!({})).upgrade_cost(true), Some(30));
    assert_eq!(
        regular(json!({"prepaid_upgrade_star_count": 30})).upgrade_cost(true),
        Some(0)
    );
    assert_eq!(regular(json!({})).upgrade_cost(false), None);
    assert_eq!(
        regular(json!({"can_be_upgraded": false})).upgrade_cost(true),
        None
    );
    assert_eq!(
        regular(json!({"was_refunded": true})).upgrade_cost(true),
        None
    );
    assert_eq!(
        unique(json!({"can_be_upgraded": true})).upgrade_cost(true),
        None
    );
}

#[test]
fn transfer_gate_follows_ownership_flag_and_cooldown() {
    assert_eq!(
        unique(json!({})).transfer_gate(true, NOW),
        TransferGate::Ready { star_count: 25 }
    );
    assert_eq!(
        unique(json!({})).transfer_gate(false, NOW),
        TransferGate::Unavailable
    );
    assert_eq!(
        unique(json!({"can_be_transferred": false})).transfer_gate(true, NOW),
        TransferGate::Unavailable
    );
    assert_eq!(
        unique(json!({"next_transfer_date": 2_000_000})).transfer_gate(true, NOW),
        TransferGate::Later(2_000_000)
    );
    // A date in the past is ready.
    assert_eq!(
        unique(json!({"next_transfer_date": 5})).transfer_gate(true, NOW),
        TransferGate::Ready { star_count: 25 }
    );
    assert_eq!(
        regular(json!({"can_be_transferred": true})).transfer_gate(true, NOW),
        TransferGate::Unavailable
    );
}

#[test]
fn resale_gate_needs_a_resale_date_or_a_listing() {
    assert_eq!(
        unique(json!({})).resale_gate(true, NOW),
        ResaleGate::Unavailable
    );
    assert_eq!(
        unique(json!({"next_resale_date": 10})).resale_gate(true, NOW),
        ResaleGate::Ready
    );
    assert_eq!(
        unique(json!({"next_resale_date": 9_999_999})).resale_gate(true, NOW),
        ResaleGate::Later(9_999_999)
    );
    assert_eq!(
        unique(json!({"next_resale_date": 10})).resale_gate(false, NOW),
        ResaleGate::Unavailable
    );
    let ton = unique(
        json!({"next_resale_date": 10, "gift": {"@type": "sentGiftUpgraded", "gift": {
        "@type": "upgradedGift", "title": "X", "number": 1,
        "resale_parameters": {"star_count": 0, "gram_only": true}}}}),
    );
    assert_eq!(ton.resale_gate(true, NOW), ResaleGate::TonOnly);
    // TDLib 1.8.71: a listing sold on-chain is changed with TON
    // transactions, so Quill sends the owner to an official app.
    let on_chain = unique(
        json!({"next_resale_date": 10, "gift": {"@type": "sentGiftUpgraded", "gift": {
        "@type": "upgradedGift", "title": "X", "number": 1, "uses_on_chain_resale": true,
        "resale_parameters": {"star_count": 500, "gram_only": false,
            "is_fixed_on_chain": true, "can_be_managed": true}}}}),
    );
    assert_eq!(on_chain.resale_gate(true, NOW), ResaleGate::TonOnly);
}

#[test]
fn limits_use_defaults_until_the_options_arrive() {
    let mut limits = GiftLimits::default();
    assert_eq!(limits.pinned(), 6);
    assert!(limits.resale_price_ok(125) && limits.resale_price_ok(35_000));
    assert!(!limits.resale_price_ok(124) && !limits.resale_price_ok(35_001));
    limits.set(crate::gift_manage::GiftOption::ResaleStarsMin, 200);
    limits.set(crate::gift_manage::GiftOption::PinnedMax, 3);
    assert!(!limits.resale_price_ok(199));
    assert_eq!(limits.pinned(), 3);
}

#[test]
fn input_helpers() {
    assert_eq!(parse_stars_input("1 250"), Some(1250));
    assert_eq!(parse_stars_input("1,250"), Some(1250));
    assert_eq!(parse_stars_input(" 7 "), Some(7));
    assert_eq!(parse_stars_input(""), None);
    assert_eq!(parse_stars_input("12.5"), None);
    assert_eq!(parse_stars_input("-3"), None);
    assert!(valid_collection_name("Cats"));
    assert!(valid_collection_name(" twelve chars "));
    assert!(!valid_collection_name("   "));
    assert!(!valid_collection_name("thirteen char"));
}

#[test]
fn parses_collections_and_the_upgrade_answer() {
    let collections = json!({"@type": "giftCollections", "collections": [
        {"@type": "giftCollection", "id": 4, "name": "Cats", "gift_count": 3},
        {"@type": "giftCollection", "id": 0, "name": "bad", "gift_count": 1}]});
    match parse_payload("giftCollections", &collections) {
        Some(GiftManagePayload::Collections(list)) => {
            assert_eq!(list.len(), 1);
            assert_eq!(
                (list[0].id, list[0].name.as_str(), list[0].gift_count),
                (4, "Cats", 3)
            );
        }
        other => panic!("{other:?}"),
    }
    let upgraded =
        json!({"@type": "upgradeGiftResult", "gift": {"title": "Plush Pepe", "number": 12}});
    match parse_payload("upgradeGiftResult", &upgraded) {
        Some(GiftManagePayload::Upgraded(s)) => {
            assert_eq!((s.title.as_str(), s.number), ("Plush Pepe", 12));
        }
        other => panic!("{other:?}"),
    }
    assert!(parse_payload("ok", &json!({})).is_none());
}

fn available(extra: Value) -> crate::gift_manage::AvailableGift {
    let mut gift = json!({"@type": "gift", "id": "55", "star_count": 50, "upgrade_star_count": 20});
    merge(&mut gift, extra);
    let value = json!({"@type": "availableGift", "gift": gift, "resale_count": 2});
    crate::gift_manage::parse_available_gift(&value).unwrap()
}

fn user() -> crate::gift_manage::GiftRecipient {
    crate::gift_manage::GiftRecipient {
        sender: MessageSender::User { user_id: 5 },
        name: "Ann".into(),
        is_self: false,
        is_channel: false,
    }
}

#[test]
fn send_gate_covers_sold_out_premium_auction_limits_and_channels() {
    let plain = available(json!({}));
    assert_eq!(plain.gate(&user(), false, NOW), SendGate::Ready);
    assert_eq!(plain.total_cost(true), 70);
    assert_eq!(plain.total_cost(false), 50);
    let sold = available(json!({"overall_limits": {"remaining_count": 0, "total_count": 100}}));
    assert!(sold.sold_out());
    assert_eq!(sold.gate(&user(), true, NOW), SendGate::SoldOut);
    assert_eq!(sold.supply_label().as_deref(), Some("Sold out"));
    let limited =
        available(json!({"overall_limits": {"remaining_count": 1500, "total_count": 5000}}));
    assert_eq!(limited.gate(&user(), false, NOW), SendGate::Ready);
    assert_eq!(
        limited.supply_label().as_deref(),
        Some("1,500 of 5,000 left")
    );
    let mut channel = user();
    channel.is_channel = true;
    assert_eq!(limited.gate(&channel, false, NOW), SendGate::NotForChannels);
    assert_eq!(plain.gate(&channel, false, NOW), SendGate::Ready);
    let premium = available(json!({"is_premium": true}));
    assert_eq!(premium.gate(&user(), false, NOW), SendGate::PremiumOnly);
    assert_eq!(premium.gate(&user(), true, NOW), SendGate::Ready);
    let auction = available(json!({"auction_info": {"@type": "giftAuction", "id": "a"}}));
    assert_eq!(auction.gate(&user(), true, NOW), SendGate::Auction);
    let none_left = available(json!({"user_limits": {"remaining_count": 0, "total_count": 2}}));
    assert_eq!(none_left.gate(&user(), true, NOW), SendGate::UserLimit);
    let soon = available(json!({"next_send_date": 5_000_000}));
    assert_eq!(soon.gate(&user(), true, NOW), SendGate::Later(5_000_000));
    assert_eq!(soon.gate(&user(), true, 6_000_000), SendGate::Ready);
}

#[test]
fn available_gift_parses_is_new() {
    assert!(!available(json!({})).is_new);
    assert!(!available(json!({"is_new": false})).is_new);
    assert!(available(json!({"is_new": true})).is_new);
}

#[test]
fn premium_options_parse_and_label() {
    let value = json!({"@type": "premiumGiftPaymentOptions", "options": [
        {"currency": "USD", "amount": 999, "star_count": 1000, "discount_percentage": 0, "month_count": 3},
        {"currency": "USD", "amount": 2999, "star_count": 3000, "discount_percentage": 25, "month_count": 12}]});
    let Some(GiftManagePayload::PremiumOptions(options)) =
        parse_payload("premiumGiftPaymentOptions", &value)
    else {
        panic!("not parsed");
    };
    assert_eq!(options[0].title(), "3 months");
    assert_eq!(options[1].title(), "1 year");
    assert_eq!(options[1].discount_percentage, 25);
    assert!(options[0].price_label().contains("9.99"));
}

#[test]
fn delete_is_offered_only_when_tdlib_allows_it_to_the_owner() {
    assert!(!regular(json!({})).manage.can_be_deleted);
    let gift = regular(json!({"can_be_deleted": true}));
    assert!(gift.manage.can_be_deleted);
    assert!(gift.can_delete(true));
    // Someone else's list never offers it.
    assert!(!gift.can_delete(false));
    assert!(!regular(json!({"can_be_deleted": true, "was_refunded": true})).can_delete(true));
    assert!(!regular(json!({})).can_delete(true));
    // A limited-supply gift stays (tdesktop `limitedCount`).
    let mut limited = regular(json!({"can_be_deleted": true}));
    limited.gift.limited = true;
    assert!(!limited.can_delete(true));
    // tdesktop never offers it for a collectible, whatever the flag says.
    assert!(!unique(json!({"can_be_deleted": true})).can_delete(true));
}

fn regular_gift_with(gift_extra: Value) -> ReceivedGift {
    let mut gift = json!({"@type": "gift", "id": "9", "star_count": 100});
    merge(&mut gift, gift_extra);
    parse_received_gift(&json!({
        "@type": "receivedGift", "received_gift_id": "r1", "date": 5,
        "is_saved": true, "can_be_deleted": true,
        "gift": {"@type": "sentGiftRegular", "gift": gift},
    }))
    .unwrap()
}

#[test]
fn a_limited_supply_gift_is_marked_limited_and_not_deletable() {
    let limited = regular_gift_with(json!({
        "overall_limits": {"@type": "giftPurchaseLimits", "total_count": 1000, "remaining_count": 12}
    }));
    assert!(limited.gift.limited);
    assert!(!limited.can_delete(true));
    let unlimited = regular_gift_with(json!({
        "overall_limits": {"@type": "giftPurchaseLimits", "total_count": 0, "remaining_count": 0},
        "auction_info": null
    }));
    assert!(!unlimited.gift.limited);
    assert!(unlimited.can_delete(true));
}

#[test]
fn an_auction_gift_is_marked_limited() {
    let auction = regular_gift_with(json!({
        "auction_info": {"@type": "giftAuction", "id": "a1", "gifts_per_round": 5, "start_date": 100}
    }));
    assert!(auction.gift.limited);
    assert!(!auction.can_delete(true));
}

fn collection(id: i32) -> crate::gift_manage::GiftCollection {
    crate::gift_manage::GiftCollection {
        id,
        name: format!("c{id}"),
        icon: None,
        files: Vec::new(),
        gift_count: 0,
    }
}

#[test]
fn a_collection_change_while_the_list_loads_asks_again_after_it() {
    use crate::gift_manage::CollectionsFetch;
    use crate::ids::RequestId;
    let mut fetch = CollectionsFetch::default();
    fetch.begin(RequestId(4));
    // A collection changed while the request was out: the list is stale.
    fetch.mark_stale();
    // Another request's answer settles nothing.
    fetch.answered(Some(RequestId(9)), vec![collection(1)]);
    assert!(fetch.is_loading());
    // The answer of the request in flight does not clear it.
    fetch.answered(Some(RequestId(4)), vec![collection(2)]);
    assert!(fetch.is_stale());
    assert_eq!(fetch.list().len(), 1);
    let mut loading = CollectionsFetch::default();
    loading.begin(RequestId(5));
    loading.answered(Some(RequestId(5)), vec![collection(3)]);
    assert_eq!(loading, CollectionsFetch::Ready(vec![collection(3)]));
}

/// Sweep r4-04 fix 3: a failed fetch is not a loaded list: it keeps the tabs
/// it had and says it failed, so the UI offers Retry.
#[test]
fn a_failed_collections_fetch_is_failed_not_loaded() {
    use crate::gift_manage::CollectionsFetch;
    use crate::ids::RequestId;
    let mut fetch = CollectionsFetch::Ready(vec![collection(1)]);
    fetch.begin(RequestId(4));
    fetch.failed(Some(RequestId(9)));
    assert!(
        fetch.is_loading(),
        "another request's error changes nothing"
    );
    fetch.failed(Some(RequestId(4)));
    assert!(fetch.is_failed() && !fetch.is_loading());
    assert_eq!(fetch.list().len(), 1, "the tabs stay");
    // Retry asks again; a change that came while it was out keeps it stale.
    fetch.begin(RequestId(5));
    fetch.mark_stale();
    fetch.failed(Some(RequestId(5)));
    assert!(fetch.is_stale());
}

#[test]
fn only_the_send_the_dialog_waits_for_leaves_sending() {
    use crate::gift_manage::{SendGiftState, SendStep};
    use crate::ids::RequestId;
    let mut send = SendGiftState::opened_for(recipient());
    send.set_step(SendStep::Sending(RequestId(5)));
    assert!(send.sending() && send.done_line().is_none());
    send.set_step(SendStep::Done("Gift sent.".into()));
    assert!(!send.sending());
    assert_eq!(send.done_line(), Some("Gift sent."));
    assert_eq!(send.error_line(), None);
    send.set_step(SendStep::Failed("no".into()));
    assert_eq!(send.error_line(), Some("no"));
}

fn recipient() -> crate::gift_manage::GiftRecipient {
    crate::gift_manage::GiftRecipient {
        sender: crate::telegram::envelope::MessageSender::User { user_id: 7 },
        name: "Ada".into(),
        is_self: false,
        is_channel: false,
    }
}

#[test]
fn a_gift_list_failure_leaves_a_send_in_flight_alone() {
    use crate::gift_manage::{GiftListFetch, SendGiftState, SendStep};
    use crate::ids::RequestId;
    let mut send = SendGiftState::opened_for(recipient());
    send.set_step(SendStep::Sending(RequestId(5)));
    send.set_gifts_fetch(GiftListFetch::Failed("Couldn't load the gifts.".into()));
    assert!(send.sending(), "the send keeps its request");
    assert_eq!(send.error_line(), Some("Couldn't load the gifts."));
    send.set_step(SendStep::Failed("no".into()));
    assert_eq!(send.error_line(), Some("no"));
}

#[test]
fn a_mutation_answer_without_a_request_frees_the_lock() {
    use crate::ids::RequestId;
    use crate::state::fetch::ListOp;
    let mut lock = ListOp::Mutating(RequestId(3));
    lock.failed(Some(RequestId(4)));
    assert!(lock.is_mutating(), "another request's answer keeps it");
    lock.failed(None);
    assert!(!lock.is_mutating());
    let mut lock = ListOp::Mutating(RequestId(3));
    lock.changed(None);
    assert!(lock.is_stale(), "an answer naming no request frees it too");
}

/// Sweep r4-04: someone else's gifts whose first collections fetch failed
/// still show the tabs row, which holds the Retry.
#[test]
fn a_failed_first_fetch_of_someone_elses_gifts_keeps_the_retry_row() {
    use crate::gift_manage::CollectionsFetch;
    use crate::ids::RequestId;
    let mut manage = crate::gift_manage::GiftManageState::default();
    assert!(!manage.shows_collection_tabs(false), "nothing to pick");
    assert!(manage.shows_collection_tabs(true), "the owner's New");
    manage.collections_fetch.begin(RequestId(4));
    manage.collections_fetch.failed(Some(RequestId(4)));
    assert!(manage.collections_fetch.is_failed());
    assert!(manage.shows_collection_tabs(false), "the Retry must show");
    manage.collections_fetch = CollectionsFetch::Ready(vec![collection(1)]);
    assert!(manage.shows_collection_tabs(false));
}
