//! State tests: story messages (`messageStory`) and the stories they need.
use super::common::*;
use super::*;
use crate::telegram::envelope::ServiceAction;

fn story_content(via_mention: bool) -> MessageContent {
    MessageContent::Action(Box::new(ServiceAction::Story {
        via_mention,
        poster_chat_id: 77,
        story_id: 5,
    }))
}

#[test]
fn story_messages_name_their_story() {
    assert_eq!(message_story_key(&story_content(true)), Some((77, 5, true)));
    assert_eq!(
        message_story_key(&story_content(false)),
        Some((77, 5, false))
    );
    assert_eq!(message_story_key(&MessageContent::ScreenshotTaken), None);
    let unnamed = MessageContent::Action(Box::new(ServiceAction::Story {
        via_mention: false,
        poster_chat_id: 0,
        story_id: 0,
    }));
    assert_eq!(message_story_key(&unnamed), None);
}

#[test]
fn card_state_is_loading_until_the_story_lands_or_fails() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    assert_eq!(session.story_card_state(77, 5), StoryCardView::Loading);

    // `getStory` fails: the story is gone.
    let extra = session.request_for_story(RequestPurpose::GetStory, ChatId(77), 5);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":404,"message":"Story not found"}}"#,
            extra.0
        ),
    );
    assert_eq!(session.story_card_state(77, 5), StoryCardView::Expired);

    // Another story arrives and is ready.
    let extra = session.request_for_story(RequestPurpose::GetStory, ChatId(77), 6);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"story","@extra":"{}","id":6,"poster_chat_id":77,"date":1,"content":{{"@type":"storyContentUnsupported"}},"caption":{{"@type":"formattedText","text":"","entities":[]}}}}"#,
            extra.0
        ),
    );
    assert_eq!(session.story_card_state(77, 6), StoryCardView::Ready);
}

#[test]
fn a_transient_get_story_failure_leaves_the_story_to_ask_for_again() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    for code in [500, 420] {
        let extra = session.request_for_story(RequestPurpose::GetStory, ChatId(77), 5);
        apply_json(
            &mut session,
            &seq,
            &sink,
            &format!(
                r#"{{"@type":"error","@extra":"{}","code":{code},"message":"x"}}"#,
                extra.0
            ),
        );
        assert_eq!(session.story_card_state(77, 5), StoryCardView::Loading);
    }
    let extra = session.request_for_story(RequestPurpose::GetStory, ChatId(77), 5);
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"error","@extra":"{}","code":400,"message":"STORY_ID_INVALID"}}"#,
            extra.0
        ),
    );
    assert_eq!(session.story_card_state(77, 5), StoryCardView::Expired);
}

#[test]
fn a_story_is_unread_only_while_active_and_newer_than_the_read_mark() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    assert!(!session.story_is_unread(77, 5));
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateChatActiveStories","active_stories":{"@type":"chatActiveStories","chat_id":77,"list":{"@type":"storyListMain"},"order":1,"max_read_story_id":4,"stories":[{"@type":"storyInfo","story_id":5,"date":1,"is_for_close_friends":false,"is_live":false},{"@type":"storyInfo","story_id":4,"date":1,"is_for_close_friends":false,"is_live":false}]}}"#,
    );
    assert!(session.story_is_unread(77, 5));
    assert!(!session.story_is_unread(77, 4));
    assert!(!session.story_is_unread(77, 9));
}

fn pay_for(session: &mut Session, sink: &Arc<MemorySink>, content: &str, star_count: i64) {
    pay_for_then(session, sink, content, star_count, |_| {});
}

/// `pay_for`, with `meanwhile` run while `sendPaymentForm` is in flight.
fn pay_for_then(
    session: &mut Session,
    sink: &Arc<MemorySink>,
    content: &str,
    star_count: i64,
    meanwhile: impl FnOnce(&mut Session),
) {
    let seq = AtomicU64::new(session.last_seq);
    apply_json(
        session,
        &seq,
        sink,
        &format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":402,"chat_id":21,"is_outgoing":false,"date":1,"content":{content}}}}}"#
        ),
    );
    let invoice = crate::payment_invoice::InputInvoice::Message {
        chat_id: ChatId(21),
        message_id: MessageId(402),
    };
    session.payments.checkout = crate::state::CheckoutForm::ready(
        crate::telegram::envelope::PaymentFormData {
            id: 1,
            form_type: crate::telegram::envelope::PaymentFormTypeData::Stars { star_count },
            seller_bot_user_id: 0,
            product_title: String::new(),
            product_description: String::new(),
        },
        PaymentRequest {
            invoice: invoice.clone(),
        },
    );
    let extra = session.request(RequestPurpose::SendPaymentForm, Some(ChatId(21)));
    session.payment_sent(extra, &invoice);
    meanwhile(session);
    apply_json(
        session,
        &seq,
        sink,
        &format!(
            r#"{{"@type":"paymentResult","@extra":"{}","success":true,"verification_url":""}}"#,
            extra.0
        ),
    );
}

#[test]
fn paying_for_paid_media_leaves_a_media_unlocked_note() {
    let (mut session, sink) = session();
    pay_for(
        &mut session,
        &sink,
        r#"{"@type":"messagePaidMedia","star_count":25,"media":[{"@type":"paidMediaPreview","width":4,"height":3,"duration":0,"minithumbnail":null}],"caption":{"@type":"formattedText","text":"","entities":[]}}"#,
        25,
    );
    let note = session.payments.unlocked_notice.take().expect("a note");
    assert!(note.starts_with("Media Unlocked."), "{note}");
    assert!(note.contains("25 Stars"), "{note}");
}

/// The checkout closed before TDLib answered: the payment still knows what
/// it bought, and what it kept goes with the answer.
#[test]
fn a_payment_answered_after_the_checkout_closed_still_unlocks_the_media() {
    let (mut session, sink) = session();
    pay_for_then(
        &mut session,
        &sink,
        r#"{"@type":"messagePaidMedia","star_count":25,"media":[{"@type":"paidMediaPreview","width":4,"height":3,"duration":0,"minithumbnail":null}],"caption":{"@type":"formattedText","text":"","entities":[]}}"#,
        25,
        |session| {
            session.close_checkout();
            assert!(
                session.payments.checkout.invoice().is_none(),
                "the checkout's own goes"
            );
            assert_eq!(
                session.payments.paying.len(),
                1,
                "the payment keeps its own"
            );
        },
    );
    let note = session.payments.unlocked_notice.take().expect("a note");
    assert!(note.contains("25 Stars"), "{note}");
    assert!(session.payments.paying.is_empty());
    assert!(
        session.payments.checkout.note().is_none(),
        "no checkout shows it"
    );
}

/// A checkout opened for another invoice while a payment is in flight
/// does not take that payment's answer: it is not paid, shows no outcome
/// and is not "Processing"; the unlock note names what was paid for.
#[test]
fn a_checkout_opened_meanwhile_does_not_take_the_payment_answer() {
    let (mut session, sink) = session();
    pay_for_then(
        &mut session,
        &sink,
        r#"{"@type":"messagePaidMedia","star_count":25,"media":[{"@type":"paidMediaPreview","width":4,"height":3,"duration":0,"minithumbnail":null}],"caption":{"@type":"formattedText","text":"","entities":[]}}"#,
        25,
        |session| {
            session.close_checkout();
            session.payments.checkout = crate::state::CheckoutForm::ready(
                crate::telegram::envelope::PaymentFormData {
                    id: 2,
                    form_type: crate::telegram::envelope::PaymentFormTypeData::Stars {
                        star_count: 99,
                    },
                    seller_bot_user_id: 0,
                    product_title: String::new(),
                    product_description: String::new(),
                },
                PaymentRequest {
                    invoice: crate::payment_invoice::InputInvoice::Name("other".into()),
                },
            );
            assert!(
                !session.payments.checkout_sending(),
                "not this checkout's payment"
            );
        },
    );
    assert!(
        !session.payments.checkout.is_paid(),
        "the new checkout is not paid"
    );
    assert!(
        session.payments.checkout.note().is_none(),
        "and shows no outcome"
    );
    assert_eq!(session.payments.checkout.form().map(|f| f.id), Some(2));
    let note = session.payments.unlocked_notice.take().expect("a note");
    assert!(note.contains("25 Stars"), "the paid message's note: {note}");
}

/// An answer to an earlier checkout's `getPaymentForm` is not the open
/// checkout's form.
#[test]
fn an_earlier_checkouts_form_answer_is_dropped() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(session.last_seq);
    let first = session.request(RequestPurpose::GetPaymentForm, None);
    session.payments.checkout = crate::state::CheckoutForm::Loading {
        request: first,
        invoice: test_invoice(),
    };
    let second = session.request(RequestPurpose::GetPaymentForm, None);
    session.payments.checkout = crate::state::CheckoutForm::Loading {
        request: second,
        invoice: test_invoice(),
    };
    let form = |extra: u64, id: i64| {
        format!(
            r#"{{"@type":"paymentForm","@extra":"{extra}","id":{id},"type":{{"@type":"paymentFormTypeStars","star_count":5}},"seller_bot_user_id":5,"product_info":{{"@type":"productInfo","title":"x","description":{{"@type":"formattedText","text":"","entities":[]}},"photo":null}}}}"#
        )
    };
    apply_json(&mut session, &seq, &sink, &form(first.0, 1));
    assert!(session.payments.checkout.form().is_none());
    assert!(
        session.payments.checkout.is_loading(),
        "still waiting for its own"
    );
    apply_json(&mut session, &seq, &sink, &form(second.0, 2));
    assert_eq!(session.payments.checkout.form().map(|f| f.id), Some(2));
}

#[test]
fn closing_a_checkout_with_nothing_in_flight_drops_it_at_once() {
    let (mut session, _sink) = session();
    session.payments.checkout = crate::state::CheckoutForm::Loading {
        request: session.request(RequestPurpose::GetPaymentForm, None),
        invoice: test_invoice(),
    };
    session.close_checkout();
    assert!(session.payments.checkout.invoice().is_none());
    assert!(session.payments.paying.is_empty());
}

#[test]
fn paying_for_an_invoice_message_leaves_no_note() {
    let (mut session, sink) = session();
    pay_for(
        &mut session,
        &sink,
        r#"{"@type":"messageText","text":{"@type":"formattedText","text":"hi","entities":[]}}"#,
        25,
    );
    assert!(session.payments.unlocked_notice.is_none());
}

#[test]
fn a_bought_album_pages_through_every_item_in_the_viewer() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    let photo = |id: i32| {
        format!(
            r#"{{"@type":"paidMediaPhoto","photo":{{"@type":"photo","has_stickers":false,"minithumbnail":null,"sizes":[{{"@type":"photoSize","type":"x","width":800,"height":600,"photo":{{"@type":"file","id":{id},"size":9,"expected_size":9,"local":{{"path":"","can_be_downloaded":true}}}}}}]}}}}"#
        )
    };
    apply_json(
        &mut session,
        &seq,
        &sink,
        &format!(
            r#"{{"@type":"updateNewMessage","message":{{"id":402,"chat_id":21,"is_outgoing":false,"date":1,"content":{{"@type":"messagePaidMedia","star_count":5,"media":[{},{}],"caption":{{"@type":"formattedText","text":"","entities":[]}}}}}}}}"#,
            photo(31),
            photo(32)
        ),
    );
    let messages: Vec<HistoryMessage> = session.histories[&21]
        .ordered()
        .into_iter()
        .cloned()
        .collect();
    let items = crate::media_viewer::collect_media_items(&messages);
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item.message_id == MessageId(402)));
    assert_ne!(items[0].download_file_id, items[1].download_file_id);
}

#[test]
fn the_note_counts_one_star_in_the_singular() {
    assert_eq!(
        media_unlocked_note(1, "Dana"),
        "Media Unlocked. 1 Star transferred to Dana."
    );
}

/// Round 11 (area A): a story message in a chat shown only in its own
/// window asks for its story, as one in the main window's chat does.
#[test]
fn a_chat_windows_story_message_asks_for_its_story() {
    let (mut session, sink) = session();
    let seq = AtomicU64::new(0);
    apply_json(
        &mut session,
        &seq,
        &sink,
        r#"{"@type":"updateNewMessage","message":{"id":3,"chat_id":21,"is_outgoing":false,"date":1,"content":{"@type":"messageStory","story_poster_chat_id":7,"story_id":9,"via_mention":false}}}"#,
    );
    let now = crate::clock::Instant::now();
    assert!(
        !session
            .reply_story_candidates(now)
            .contains(&(ChatId(7), 9))
    );
    session.open_window_chat(ChatId(21));
    assert!(
        session
            .reply_story_candidates(now)
            .contains(&(ChatId(7), 9))
    );
}
