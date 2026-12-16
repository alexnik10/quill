//! Message effects (tdesktop `Data::Reactions::Type::Effects`, the effect
//! badge in `HistoryView::BottomInfo` and the send menu's effect picker).
//!
//! A message sent with an effect in a private chat carries `effect_id`.
//! TDLib has no list request: `updateAvailableMessageEffects` names the ids
//! of the effects the account can use (reaction effects and Premium sticker
//! effects, each in the server's order) and `getMessageEffect` describes one.
//! An effect is either an emoji reaction effect (a small select animation
//! and a TGS drawn over the chat) or a Premium sticker effect (the
//! sticker's own Premium animation).
#![deny(clippy::indexing_slicing)]

use crate::clock::Instant;
use crate::ids::{FileId, RequestId};
use crate::telegram::envelope::{ParsedFile, StickerFormat, StickerItem, parse_sticker_value};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// How an effect looks and what it plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectKind {
    /// `messageEffectTypeEmojiReaction`.
    Emoji {
        select_animation: Option<StickerItem>,
        effect_animation: Option<StickerItem>,
    },
    /// `messageEffectTypePremiumSticker`: the effect is the sticker's
    /// Premium animation.
    Sticker { sticker: Option<StickerItem> },
}

/// `messageEffect id static_icon emoji is_premium type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageEffect {
    pub id: i64,
    /// `static_icon` (a WEBP sticker); `None` when there is none.
    pub static_icon: Option<StickerItem>,
    /// The emoji standing for the effect when the icon is not there.
    pub emoji: String,
    /// Telegram Premium is needed to send with the effect.
    pub is_premium: bool,
    pub kind: EffectKind,
}

/// What plays: the file and its format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectAnimation {
    pub file: FileId,
    pub format: StickerFormat,
}

impl MessageEffect {
    /// The animation drawn over the chat: a reaction effect's
    /// `effect_animation`, a sticker effect's Premium animation
    /// (tdesktop `aroundAnimation`, else the sticker's video thumbnail).
    pub fn animation(&self) -> Option<EffectAnimation> {
        match &self.kind {
            EffectKind::Emoji {
                effect_animation, ..
            } => effect_animation
                .as_ref()
                .filter(|sticker| sticker.file_id.0 != 0)
                .map(|sticker| EffectAnimation {
                    file: sticker.file_id,
                    format: sticker.format,
                }),
            EffectKind::Sticker { sticker } => sticker
                .as_ref()
                .and_then(|sticker| sticker.premium_animation())
                .filter(|file| file.0 != 0)
                .map(|file| EffectAnimation {
                    file,
                    format: StickerFormat::Tgs,
                }),
        }
    }

    /// The picker lists reaction effects first and sticker effects after
    /// them (tdesktop `LookupPossibleEffects`: `recent` is the ones with
    /// an around animation).
    pub fn is_sticker_effect(&self) -> bool {
        matches!(self.kind, EffectKind::Sticker { .. })
    }

    /// The small picture standing for the effect: the static icon's file.
    pub fn icon_file(&self) -> Option<FileId> {
        self.static_icon
            .as_ref()
            .and_then(StickerItem::display_file_id)
    }

    /// Files the picker and the message badge need before they can draw.
    pub fn display_files(&self) -> Vec<FileId> {
        self.icon_file().into_iter().collect()
    }
}

/// `getMessageEffect effect_id:int64 = MessageEffect`.
pub fn get_message_effect(extra: RequestId, effect_id: i64) -> String {
    json!({
        "@type": "getMessageEffect",
        "@extra": extra.as_extra(),
        "effect_id": effect_id.to_string(),
    })
    .to_string()
}

fn sticker_of(value: Option<&Value>, files: &mut Vec<ParsedFile>) -> Option<StickerItem> {
    let (item, mut found) = parse_sticker_value(value.filter(|value| !value.is_null()));
    files.append(&mut found);
    item
}

/// Parse a `messageEffect` and the files of its stickers.
pub fn parse_message_effect(value: &Value) -> Option<(MessageEffect, Vec<ParsedFile>)> {
    if value.get("@type").and_then(Value::as_str) != Some("messageEffect") {
        return None;
    }
    let id = match value.get("id")? {
        Value::String(text) => text.parse::<i64>().ok()?,
        Value::Number(number) => number.as_i64()?,
        _ => return None,
    };
    if id == 0 {
        return None;
    }
    let mut files = Vec::new();
    let static_icon = sticker_of(value.get("static_icon"), &mut files);
    let kind_value = value.get("type");
    let kind = match kind_value
        .and_then(|kind| kind.get("@type"))
        .and_then(Value::as_str)
    {
        Some("messageEffectTypeEmojiReaction") => {
            let kind_value = kind_value?;
            EffectKind::Emoji {
                select_animation: sticker_of(kind_value.get("select_animation"), &mut files),
                effect_animation: sticker_of(kind_value.get("effect_animation"), &mut files),
            }
        }
        Some("messageEffectTypePremiumSticker") => EffectKind::Sticker {
            sticker: sticker_of(kind_value?.get("sticker"), &mut files),
        },
        _ => return None,
    };
    Some((
        MessageEffect {
            id,
            static_icon,
            emoji: value
                .get("emoji")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            is_premium: value
                .get("is_premium")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            kind,
        },
        files,
    ))
}

/// The ids of `updateAvailableMessageEffects`' two lists.
pub fn parse_available_effect_ids(value: &Value) -> (Vec<i64>, Vec<i64>) {
    let ids = |key: &str| -> Vec<i64> {
        value
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|id| match id {
                Value::String(text) => text.parse().ok(),
                Value::Number(number) => number.as_i64(),
                _ => None,
            })
            .filter(|id| *id != 0)
            .collect()
    };
    (ids("reaction_effect_ids"), ids("sticker_effect_ids"))
}

/// The first wait after a failed `getMessageEffect` that may pass; it
/// doubles per failure up to [`LOOKUP_RETRY_MAX`].
pub const LOOKUP_RETRY_FIRST: Duration = Duration::from_secs(5);
pub const LOOKUP_RETRY_MAX: Duration = Duration::from_secs(5 * 60);

/// One effect's `getMessageEffect` and its answer. An effect with no entry
/// has not been asked for (or its ask was dropped).
#[derive(Debug, Clone, PartialEq)]
enum EffectLookup {
    /// Described; nothing more to ask.
    Ready(Box<MessageEffect>),
    /// Sent as `request`; `failures` is how many earlier asks failed. Only
    /// that request's error moves it on.
    Loading { request: RequestId, failures: u32 },
    /// The server says the effect does not exist: nothing to wait for.
    Gone,
    /// An ask failed with an error that may pass (rate limit, network,
    /// timeout): asked again once `until` is over.
    Waiting { until: Instant, failures: u32 },
}

fn lookup_wait(failures: u32) -> Duration {
    LOOKUP_RETRY_FIRST
        .saturating_mul(2u32.saturating_pow(failures.saturating_sub(1).min(16)))
        .min(LOOKUP_RETRY_MAX)
}

/// The effects the session knows.
#[derive(Debug, Default)]
pub struct MessageEffects {
    /// `updateAvailableMessageEffects`, in the server's order.
    reaction_ids: Vec<i64>,
    sticker_ids: Vec<i64>,
    /// Where each effect stands: asked, failed, or described.
    lookups: HashMap<i64, EffectLookup>,
    /// Bumped when an effect arrives, so a view can tell it changed.
    revision: u64,
    /// Which messages have not played their effect here yet.
    pub watch: crate::message_effect_watch::EffectWatch,
}

impl MessageEffects {
    pub fn set_available(&mut self, reaction_ids: Vec<i64>, sticker_ids: Vec<i64>) {
        self.reaction_ids = reaction_ids;
        self.sticker_ids = sticker_ids;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn accept(&mut self, effect: MessageEffect) {
        self.lookups
            .insert(effect.id, EffectLookup::Ready(Box::new(effect)));
        self.revision = self.revision.wrapping_add(1);
    }

    /// `getMessageEffect` failed for `id` with `code`. Only a not-found or
    /// invalid answer means the effect is gone; any other error is asked
    /// for again after a wait that doubles per failure.
    /// An answer for a request other than the one the lookup holds (an ask
    /// a reconnect dropped and that was asked again) is ignored.
    pub fn fail(&mut self, id: i64, request: RequestId, code: i32, now: Instant) {
        let Some(EffectLookup::Loading {
            request: asked,
            failures,
        }) = self.lookups.get(&id)
        else {
            return;
        };
        if *asked != request {
            return;
        }
        let failures = *failures;
        self.settle_failure(id, code, failures, now);
    }

    fn settle_failure(&mut self, id: i64, code: i32, failures: u32, now: Instant) {
        let lookup = if matches!(code, 400 | 404) {
            EffectLookup::Gone
        } else {
            let failures = failures.saturating_add(1);
            EffectLookup::Waiting {
                until: now.checked_add(lookup_wait(failures)).unwrap_or(now),
                failures,
            }
        };
        self.lookups.insert(id, lookup);
        self.revision = self.revision.wrapping_add(1);
    }

    /// The ask for `id` could not be sent: wait before the next one.
    pub fn fail_send(&mut self, id: i64, now: Instant) {
        let failures = match self.lookups.get(&id) {
            Some(EffectLookup::Ready(_)) => return,
            Some(
                EffectLookup::Loading { failures, .. } | EffectLookup::Waiting { failures, .. },
            ) => *failures,
            _ => 0,
        };
        self.settle_failure(id, 0, failures, now);
    }

    /// Lookups marked as sent whose request is no longer pending (dropped
    /// by a reconnect, or answered by nothing) are asked for again.
    pub fn forget_dropped(&mut self, pending: &HashSet<RequestId>) {
        self.lookups.retain(|_, lookup| match lookup {
            EffectLookup::Loading { request, .. } => pending.contains(request),
            _ => true,
        });
    }

    pub fn get(&self, id: i64) -> Option<&MessageEffect> {
        match self.lookups.get(&id) {
            Some(EffectLookup::Ready(effect)) => Some(effect),
            _ => None,
        }
    }

    /// `getMessageEffect` failed for `id`: there is nothing to wait for.
    pub fn is_gone(&self, id: i64) -> bool {
        self.lookups.get(&id) == Some(&EffectLookup::Gone)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The server's ids for the picker: reaction effects, then sticker
    /// effects.
    pub fn available_ids(&self) -> impl Iterator<Item = i64> + '_ {
        self.reaction_ids
            .iter()
            .chain(self.sticker_ids.iter())
            .copied()
    }

    /// Whether the server has told which effects exist.
    pub fn available_known(&self) -> bool {
        !(self.reaction_ids.is_empty() && self.sticker_ids.is_empty())
    }

    /// Of `ids`, those worth a `getMessageEffect` at `now`.
    pub fn wanted(&self, ids: impl IntoIterator<Item = i64>, now: Instant) -> Vec<i64> {
        let mut seen = HashSet::new();
        ids.into_iter()
            .filter(|id| *id != 0)
            .filter(|id| {
                let askable = match self.lookups.get(id) {
                    None => true,
                    Some(EffectLookup::Waiting { until, .. }) => now >= *until,
                    Some(
                        EffectLookup::Ready(_) | EffectLookup::Loading { .. } | EffectLookup::Gone,
                    ) => false,
                };
                askable && seen.insert(*id)
            })
            .collect()
    }

    /// The ask for `id` went out as `request`.
    pub fn mark_requested(&mut self, id: i64, request: RequestId) {
        let failures = match self.lookups.get(&id) {
            Some(EffectLookup::Ready(_)) => return,
            Some(EffectLookup::Waiting { failures, .. }) => *failures,
            _ => 0,
        };
        self.lookups
            .insert(id, EffectLookup::Loading { request, failures });
    }

    /// The effects the picker lists, as tdesktop's `LookupPossibleEffects`:
    /// loaded ones only, each once, the Premium ones left out where Premium
    /// cannot be had. Reaction effects first, then sticker effects.
    pub fn for_picker(&self, premium_possible: bool) -> (Vec<&MessageEffect>, Vec<&MessageEffect>) {
        let mut added = HashSet::new();
        let mut reactions = Vec::new();
        let mut stickers = Vec::new();
        for id in self.available_ids() {
            let Some(effect) = self.get(id) else {
                continue;
            };
            if (!premium_possible && effect.is_premium) || !added.insert(id) {
                continue;
            }
            if effect.is_sticker_effect() {
                stickers.push(effect);
            } else {
                reactions.push(effect);
            }
        }
        (reactions, stickers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sticker(file: i32, premium: Option<i32>) -> Value {
        json!({
            "@type": "sticker", "id": "1", "set_id": "2", "width": 512, "height": 512,
            "emoji": "x", "format": {"@type": "stickerFormatTgs"},
            "full_type": {"@type": "stickerFullTypeRegular",
                "premium_animation": premium.map(|id| json!({"@type": "file", "id": id, "size": 3}))},
            "thumbnail": null,
            "sticker": {"@type": "file", "id": file, "size": 5}
        })
    }

    fn reaction_effect(id: &str, premium: bool) -> Value {
        json!({
            "@type": "messageEffect", "id": id, "emoji": "\u{1F389}", "is_premium": premium,
            "static_icon": {"@type": "sticker", "id": "9", "set_id": "0", "width": 100,
                "height": 100, "emoji": "x", "format": {"@type": "stickerFormatWebp"},
                "full_type": {"@type": "stickerFullTypeRegular", "premium_animation": null},
                "thumbnail": null, "sticker": {"@type": "file", "id": 31, "size": 2}},
            "type": {"@type": "messageEffectTypeEmojiReaction",
                "select_animation": sticker(32, None),
                "effect_animation": sticker(33, None)}
        })
    }

    fn sticker_effect(id: &str) -> Value {
        json!({
            "@type": "messageEffect", "id": id, "emoji": "x", "is_premium": true,
            "static_icon": null,
            "type": {"@type": "messageEffectTypePremiumSticker", "sticker": sticker(41, Some(42))}
        })
    }

    #[test]
    fn request_json_sends_the_id_as_a_string() {
        let v: Value =
            serde_json::from_str(&get_message_effect(RequestId(5), 5104841245755180586)).unwrap();
        assert_eq!(v["@type"], "getMessageEffect");
        assert_eq!(v["effect_id"], "5104841245755180586");
    }

    #[test]
    fn a_reaction_effect_plays_its_effect_animation() {
        let (effect, files) = parse_message_effect(&reaction_effect("77", false)).unwrap();
        assert_eq!(effect.id, 77);
        assert!(!effect.is_premium);
        assert_eq!(effect.icon_file(), Some(FileId(31)));
        assert_eq!(
            effect.animation(),
            Some(EffectAnimation {
                file: FileId(33),
                format: StickerFormat::Tgs
            })
        );
        assert!(files.iter().any(|f| f.id == FileId(31)));
        assert!(files.iter().any(|f| f.id == FileId(33)));
    }

    #[test]
    fn a_sticker_effect_plays_the_stickers_premium_animation() {
        let (effect, _) = parse_message_effect(&sticker_effect("78")).unwrap();
        assert!(effect.is_sticker_effect());
        assert!(effect.is_premium);
        assert_eq!(effect.animation().map(|a| a.file), Some(FileId(42)));
        assert_eq!(effect.icon_file(), None);
    }

    #[test]
    fn effects_without_a_known_type_or_id_are_dropped() {
        assert!(
            parse_message_effect(&json!({"@type": "messageEffect", "id": "0",
            "type": {"@type": "messageEffectTypePremiumSticker"}}))
            .is_none()
        );
        assert!(
            parse_message_effect(&json!({"@type": "messageEffect", "id": "5",
            "type": {"@type": "messageEffectTypeNew"}}))
            .is_none()
        );
        assert!(parse_message_effect(&json!({"@type": "ok"})).is_none());
    }

    #[test]
    fn available_ids_parse_both_lists() {
        let (reactions, stickers) = parse_available_effect_ids(&json!({
            "@type": "updateAvailableMessageEffects",
            "reaction_effect_ids": ["1", "2", 0],
            "sticker_effect_ids": ["3"]
        }));
        assert_eq!(reactions, vec![1, 2]);
        assert_eq!(stickers, vec![3]);
    }

    #[test]
    fn only_unknown_effects_are_asked_for_once() {
        let mut effects = MessageEffects::default();
        effects.set_available(vec![1, 2], vec![3]);
        let now = Instant::now();
        assert_eq!(
            effects.wanted(effects.available_ids().collect::<Vec<_>>(), now),
            vec![1, 2, 3]
        );
        effects.mark_requested(1, RequestId(1));
        let (loaded, _) = parse_message_effect(&reaction_effect("2", false)).unwrap();
        effects.accept(loaded);
        effects.mark_requested(3, RequestId(3));
        effects.fail(3, RequestId(3), 404, now);
        assert!(effects.wanted([1, 2, 3, 0], now).is_empty());
        assert_eq!(effects.wanted([4, 4, 5], now), vec![4, 5]);
    }

    #[test]
    fn an_error_that_may_pass_is_asked_again_after_a_growing_wait() {
        let mut effects = MessageEffects::default();
        let start = Instant::now();
        effects.mark_requested(7, RequestId(1));
        effects.fail(7, RequestId(1), 429, start);
        assert!(!effects.is_gone(7), "a rate limit is not a not-found");
        assert!(effects.wanted([7], start).is_empty());
        let first = start + LOOKUP_RETRY_FIRST;
        assert_eq!(effects.wanted([7], first), vec![7]);
        effects.mark_requested(7, RequestId(2));
        effects.fail(7, RequestId(2), 500, first);
        assert!(effects.wanted([7], first + LOOKUP_RETRY_FIRST).is_empty());
        assert_eq!(effects.wanted([7], first + LOOKUP_RETRY_FIRST * 2), vec![7]);
    }

    #[test]
    fn a_dropped_ask_is_asked_again() {
        let mut effects = MessageEffects::default();
        effects.mark_requested(7, RequestId(1));
        effects.mark_requested(8, RequestId(2));
        effects.forget_dropped(&HashSet::from([RequestId(2)]));
        let now = Instant::now();
        assert_eq!(effects.wanted([7, 8], now), vec![7]);
    }

    #[test]
    fn a_dropped_asks_late_error_does_not_fail_the_ask_that_replaced_it() {
        let mut effects = MessageEffects::default();
        let now = Instant::now();
        effects.mark_requested(7, RequestId(1));
        effects.forget_dropped(&HashSet::new());
        effects.mark_requested(7, RequestId(2));
        // The first ask answers with an error after it was asked again.
        effects.fail(7, RequestId(1), 500, now);
        assert!(effects.wanted([7], now + LOOKUP_RETRY_MAX).is_empty());
        effects.fail(7, RequestId(2), 500, now);
        assert!(effects.wanted([7], now).is_empty());
        assert_eq!(effects.wanted([7], now + LOOKUP_RETRY_FIRST), vec![7]);
    }

    #[test]
    fn the_picker_lists_reaction_effects_before_sticker_effects() {
        let mut effects = MessageEffects::default();
        effects.set_available(vec![10, 11, 11], vec![20, 99]);
        for value in [
            reaction_effect("10", false),
            reaction_effect("11", true),
            sticker_effect("20"),
        ] {
            effects.accept(parse_message_effect(&value).unwrap().0);
        }
        let (reactions, stickers) = effects.for_picker(true);
        assert_eq!(
            reactions.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![10, 11]
        );
        assert_eq!(stickers.iter().map(|e| e.id).collect::<Vec<_>>(), vec![20]);
        // Where Premium cannot be had, its effects are not offered.
        let (reactions, stickers) = effects.for_picker(false);
        assert_eq!(reactions.iter().map(|e| e.id).collect::<Vec<_>>(), vec![10]);
        assert!(stickers.is_empty());
    }
}
