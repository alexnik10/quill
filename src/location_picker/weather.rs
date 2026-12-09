//! The story editor's weather pill (tdesktop `editor_weather.cpp`): the
//! weather bot (izweatherbot) is resolved, then asked
//! inline for a place; its first result's title is the emoji and its
//! description the temperature in Celsius. One answer is cached per place
//! (to 0.001 degrees) and hour.
#![deny(clippy::indexing_slicing)]

use super::GeoPoint;
use crate::ids::RequestId;

/// The weather bot (tdesktop's default for the `weather_search_username`
/// app config value, which Quill does not read).
pub const WEATHER_BOT: &str = "izweatherbot";
/// A cached answer serves the same place (to this many parts of a degree)
/// within the same hour.
const KEY_SCALE: f64 = 1000.0;
const KEY_SECONDS: i64 = 3600;

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherInfo {
    pub emoji: String,
    pub celsius: f64,
}

/// The first inline result as weather: its title the emoji, its
/// description the Celsius temperature.
pub fn parse_weather(title: &str, description: &str) -> Option<WeatherInfo> {
    let emoji = title.trim();
    let celsius = description.trim().parse::<f64>().ok()?;
    (!emoji.is_empty() && celsius.is_finite()).then(|| WeatherInfo {
        emoji: emoji.to_owned(),
        celsius,
    })
}

/// Where a weather ask for the editor opened as `composer` stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum WeatherAsk {
    #[default]
    Idle,
    /// The bot's user id is being looked up (`request`, once sent).
    ResolvingBot {
        composer: u64,
        point: GeoPoint,
        request: Option<RequestId>,
    },
    /// The bot is asked about `point` (`request`, once sent).
    Querying {
        composer: u64,
        point: GeoPoint,
        bot_user_id: i64,
        request: Option<RequestId>,
    },
    /// The answer, until the editor takes it: `None` when there is none.
    Answered {
        composer: u64,
        weather: Option<WeatherInfo>,
    },
}

/// The bot, once looked up for the session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum WeatherBot {
    #[default]
    Unknown,
    Found(i64),
}

/// The weather side of [`super::LocationSharing`].
#[derive(Debug)]
pub(super) struct Weather {
    /// The chat the inline queries are asked in (Saved Messages).
    pub(super) chat_id: crate::ids::ChatId,
    pub(super) bot: WeatherBot,
    pub(super) ask: WeatherAsk,
    cache: Option<((i64, i64, i64), WeatherInfo)>,
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            chat_id: crate::ids::ChatId(0),
            bot: WeatherBot::default(),
            ask: WeatherAsk::default(),
            cache: None,
        }
    }
}

fn cache_key(point: GeoPoint, now_unix: i64) -> (i64, i64, i64) {
    (
        (point.latitude() * KEY_SCALE).round() as i64,
        (point.longitude() * KEY_SCALE).round() as i64,
        now_unix.div_euclid(KEY_SECONDS),
    )
}

impl Weather {
    /// Ask for the weather at `point` for the editor `composer`. A cached
    /// answer for the place and hour is answered at once.
    pub(super) fn ask(
        &mut self,
        composer: u64,
        chat_id: crate::ids::ChatId,
        point: GeoPoint,
        now_unix: i64,
    ) {
        self.chat_id = chat_id;
        let key = cache_key(point, now_unix);
        if let Some((cached, info)) = &self.cache
            && *cached == key
        {
            self.ask = WeatherAsk::Answered {
                composer,
                weather: Some(info.clone()),
            };
            return;
        }
        self.ask = match self.bot {
            WeatherBot::Found(bot_user_id) => WeatherAsk::Querying {
                composer,
                point,
                bot_user_id,
                request: None,
            },
            WeatherBot::Unknown => WeatherAsk::ResolvingBot {
                composer,
                point,
                request: None,
            },
        };
    }

    /// The bot lookup sent as `request` answered: the bot, or none.
    pub(super) fn bot_resolved(&mut self, request: RequestId, bot_user_id: Option<i64>) {
        let WeatherAsk::ResolvingBot {
            composer,
            point,
            request: Some(asked),
        } = self.ask
        else {
            return;
        };
        if asked != request {
            return;
        }
        self.ask = match bot_user_id {
            Some(bot_user_id) => {
                self.bot = WeatherBot::Found(bot_user_id);
                WeatherAsk::Querying {
                    composer,
                    point,
                    bot_user_id,
                    request: None,
                }
            }
            None => WeatherAsk::Answered {
                composer,
                weather: None,
            },
        };
    }

    /// The query sent as `request` answered with `weather` (`None` for an
    /// error or a result that is not weather).
    pub(super) fn answered(
        &mut self,
        request: RequestId,
        weather: Option<WeatherInfo>,
        now_unix: i64,
    ) {
        let composer = match self.ask {
            WeatherAsk::ResolvingBot {
                composer,
                request: Some(asked),
                ..
            } if asked == request => composer,
            WeatherAsk::Querying {
                composer,
                point,
                request: Some(asked),
                ..
            } if asked == request => {
                if let Some(info) = &weather {
                    self.cache = Some((cache_key(point, now_unix), info.clone()));
                }
                composer
            }
            _ => return,
        };
        self.ask = WeatherAsk::Answered { composer, weather };
    }

    /// The request out, if the ask waits on one.
    pub(super) fn waiting_on(&self) -> Option<RequestId> {
        match self.ask {
            WeatherAsk::ResolvingBot { request, .. } | WeatherAsk::Querying { request, .. } => {
                request
            }
            WeatherAsk::Idle | WeatherAsk::Answered { .. } => None,
        }
    }

    /// Take the answer for the editor.
    pub(super) fn take_answer(&mut self) -> Option<(u64, Option<WeatherInfo>)> {
        match std::mem::take(&mut self.ask) {
            WeatherAsk::Answered { composer, weather } => Some((composer, weather)),
            other => {
                self.ask = other;
                None
            }
        }
    }
}

#[cfg(test)]
#[path = "weather_tests.rs"]
mod tests;
