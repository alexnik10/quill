use super::super::{GeoPoint, LocationSharing, PickerRequest};
use super::{WEATHER_BOT, WeatherInfo, parse_weather};
use crate::ids::{ChatId, RequestId};
use std::collections::HashSet;

fn point(lat: f64, lon: f64) -> GeoPoint {
    GeoPoint::new(lat, lon).expect("finite")
}

fn resolve() -> PickerRequest {
    PickerRequest::ResolveWeatherBot {
        username: WEATHER_BOT.to_owned(),
    }
}

fn sunny() -> Option<WeatherInfo> {
    Some(WeatherInfo {
        emoji: "☀️".into(),
        celsius: 24.0,
    })
}

#[test]
fn the_first_result_reads_as_emoji_and_celsius() {
    assert_eq!(parse_weather(" ☀️ ", "24"), sunny());
    assert_eq!(parse_weather("", "24"), None);
    assert_eq!(parse_weather("☀️", "warm"), None);
}

/// The bot is looked up, then asked; the editor gets the answer once.
#[test]
fn a_weather_ask_resolves_the_bot_then_queries_it() {
    let mut sharing = LocationSharing::default();
    sharing.ask_weather(7, ChatId(1), point(10., 20.), 0);
    assert!(sharing.weather_pending());
    assert_eq!(sharing.next_requests(), vec![resolve()]);
    sharing.request_sent(&resolve(), RequestId(1));
    assert_eq!(sharing.next_requests(), vec![]);
    sharing.weather_bot_resolved(RequestId(1), Some(42));
    let query = PickerRequest::Weather {
        bot_user_id: 42,
        chat_id: ChatId(1),
        point: point(10., 20.),
    };
    assert_eq!(sharing.next_requests(), vec![query.clone()]);
    sharing.request_sent(&query, RequestId(2));
    sharing.weather_answered(RequestId(2), Some(("☀️", "24")), 0);
    assert!(!sharing.weather_pending());
    assert_eq!(sharing.take_weather_answer(), Some((7, sunny())));
    assert_eq!(sharing.take_weather_answer(), None);
}

/// An answer to another request is not this ask's answer.
#[test]
fn an_answer_to_another_request_is_dropped() {
    let mut sharing = LocationSharing::default();
    sharing.ask_weather(7, ChatId(1), point(10., 20.), 0);
    sharing.request_sent(&resolve(), RequestId(1));
    sharing.weather_bot_resolved(RequestId(9), Some(42));
    sharing.weather_answered(RequestId(9), Some(("☀️", "24")), 0);
    assert!(sharing.weather_pending());
    assert_eq!(sharing.take_weather_answer(), None);
}

/// The same place within the hour is answered from the cache, with no
/// request; a new hour asks again.
#[test]
fn the_same_place_and_hour_is_answered_from_the_cache() {
    let mut sharing = LocationSharing::default();
    sharing.ask_weather(7, ChatId(1), point(10., 20.), 100);
    sharing.request_sent(&resolve(), RequestId(1));
    sharing.weather_bot_resolved(RequestId(1), Some(42));
    let query = PickerRequest::Weather {
        bot_user_id: 42,
        chat_id: ChatId(1),
        point: point(10., 20.),
    };
    sharing.request_sent(&query, RequestId(2));
    sharing.weather_answered(RequestId(2), Some(("☀️", "24")), 100);
    sharing.take_weather_answer();

    sharing.ask_weather(8, ChatId(1), point(10.0001, 20.), 200);
    assert_eq!(sharing.next_requests(), vec![]);
    assert_eq!(sharing.take_weather_answer(), Some((8, sunny())));

    sharing.ask_weather(9, ChatId(1), point(10., 20.), 3600 + 100);
    assert_eq!(sharing.next_requests(), vec![query]);
}

/// A missing bot, a dropped request or an unreadable result each end the
/// ask with no weather, so the editor can say so.
#[test]
fn every_failure_answers_with_no_weather() {
    let mut sharing = LocationSharing::default();
    sharing.ask_weather(7, ChatId(1), point(10., 20.), 0);
    sharing.request_sent(&resolve(), RequestId(1));
    sharing.weather_bot_resolved(RequestId(1), None);
    assert_eq!(sharing.take_weather_answer(), Some((7, None)));

    sharing.ask_weather(8, ChatId(1), point(10., 20.), 0);
    sharing.request_sent(&resolve(), RequestId(2));
    sharing.forget_dropped(&HashSet::new());
    assert_eq!(sharing.take_weather_answer(), Some((8, None)));

    sharing.ask_weather(9, ChatId(1), point(10., 20.), 0);
    sharing.request_sent(&resolve(), RequestId(3));
    sharing.weather_answered(RequestId(3), Some(("", "?")), 0);
    assert_eq!(sharing.take_weather_answer(), Some((9, None)));
}

/// An ask left by an editor that closed does not hold back a new one.
#[test]
fn another_editor_can_ask_over_a_stale_ask() {
    let mut sharing = LocationSharing::default();
    sharing.ask_weather(7, ChatId(1), point(10., 20.), 0);
    assert!(sharing.weather_pending_for(7));
    assert!(!sharing.weather_pending_for(8));
    sharing.ask_weather(8, ChatId(1), point(10., 20.), 0);
    assert!(sharing.weather_pending_for(8));
    assert!(!sharing.weather_pending_for(7));
}
