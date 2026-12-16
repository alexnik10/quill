use crate::ids::{ChatId, RequestId};
use crate::telegram::requests::{delete_chat_messages_by_date, search_secret_messages};
use serde_json::{Value, json};

#[test]
fn search_secret_messages_shape_matches_1_8_67() {
    let secret = search_secret_messages(
        RequestId(631),
        ChatId(99),
        "hello",
        "off-2",
        40,
        Some(json!({"@type": "searchMessagesFilterDocument"})),
    );
    let sv: Value = serde_json::from_str(&secret).unwrap();
    assert_eq!(sv["@type"], "searchSecretMessages");
    assert_eq!(sv["chat_id"], 99);
    assert_eq!(sv["query"], "hello");
    assert_eq!(sv["offset"], "off-2");
    assert_eq!(sv["limit"], 40);
    assert_eq!(sv["filter"]["@type"], "searchMessagesFilterDocument");

    let no_filter = search_secret_messages(RequestId(632), ChatId(99), "hello", "", 40, None);
    let nf: Value = serde_json::from_str(&no_filter).unwrap();
    assert_eq!(nf["filter"], Value::Null);
}

#[test]
fn delete_chat_messages_by_date_shape_matches_1_8_67() {
    let raw = delete_chat_messages_by_date(RequestId(91), 42, 1_700_000_000, 1_700_086_399, true);
    let v: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["@type"], "deleteChatMessagesByDate");
    assert_eq!(v["chat_id"], 42);
    assert_eq!(v["min_date"], 1_700_000_000);
    assert_eq!(v["max_date"], 1_700_086_399);
    assert_eq!(v["revoke"], true);
}
