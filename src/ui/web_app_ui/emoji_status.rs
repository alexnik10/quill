//! A mini app and the person's emoji status, as tdesktop answers it
//! (`WebViewInstance::botRequestEmojiStatusAccess` and `botSetEmojiStatus`,
//! `ConfirmEmojiStatusAccessBox`, `ConfirmEmojiStatusBox`):
//!
//! - `web_app_request_emoji_status_access`: allowed at once when the bot
//!   already has the access; otherwise a prompt, and "Allow" (Premium only)
//!   calls `toggleBotCanManageEmojiStatus`.
//! - `web_app_set_emoji_status`: the suggested custom emoji is looked up, must
//!   be an emoji-set sticker, and "Confirm" (Premium only) sets the status,
//!   with an expiry when the app gave a duration.
//!
//! Without Premium, "Allow" and "Confirm" open the Premium page and the prompt
//! comes back, as tdesktop's box stays open behind its Premium preview.
//! The prompts are the web view helper's native popups, which carry text
//! only: the suggested emoji shows as its character beside the sentence, where
//! tdesktop paints the custom emoji.

use super::*;
use quill::clock::Instant;
use quill::lang::{keys, tr, tr_with};
use std::time::Duration as StdDuration;

/// How long the suggested emoji may take to resolve before the request fails
/// with `SUGGESTED_EMOJI_INVALID`.
const RESOLVE_TIMEOUT: StdDuration = StdDuration::from_secs(15);

/// The emoji status prompts of the open mini app.
#[derive(Default)]
pub(super) struct EmojiStatusFlow {
    access: AccessStage,
    set: Option<SetRequest>,
}

/// Where the access request stands: one at a time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum AccessStage {
    #[default]
    Idle,
    /// The access prompt with this id is up; only its answer moves the
    /// stage.
    Asking { popup: PopupId },
    /// "Allow" was pressed and `toggleBotCanManageEmojiStatus` is in flight
    /// as this request. Its answer or error ends it, and so does the
    /// request leaving flight with neither (dropped by the stale sweep or a
    /// reconnect).
    Granting(quill::ids::RequestId),
}

/// The app's answer to its `setEmojiStatus`: set only when a request went
/// out for it. `Ok(None)` is Quill's own status change still in flight:
/// nothing was sent.
fn status_reply<E>(sent: Option<Result<Option<quill::ids::RequestId>, E>>) -> BridgeReply {
    match sent {
        Some(Ok(Some(_))) => BridgeReply::emoji_status_set(),
        _ => BridgeReply::emoji_status_failed("UNKNOWN_ERROR"),
    }
}

impl EmojiStatusFlow {
    /// A suggested emoji is being looked up: its answer (or error) pokes
    /// the mini-app wake, so the poll only needs a look when the lookup
    /// runs out of time.
    pub(super) fn resolve_due_in(&self) -> Option<std::time::Duration> {
        let request = self.set.as_ref()?;
        matches!(request.stage, SetStage::Resolving { .. }).then(|| {
            RESOLVE_TIMEOUT
                .saturating_sub(request.since.elapsed())
                .saturating_add(std::time::Duration::from_millis(1))
        })
    }

    /// The access prompt the flow waits on, if it is up.
    pub(super) fn access_popup(&self) -> Option<PopupId> {
        match self.access {
            AccessStage::Asking { popup } => Some(popup),
            AccessStage::Idle | AccessStage::Granting(_) => None,
        }
    }

    /// The confirmation prompt the flow waits on, if it is up.
    pub(super) fn status_popup(&self) -> Option<PopupId> {
        match self.set.as_ref()?.stage {
            SetStage::Confirming { popup, .. } => Some(popup),
            SetStage::Resolving { .. } => None,
        }
    }

    #[cfg(test)]
    #[cfg(all(feature = "demo-capture", unix))]
    fn set_is_idle(&self) -> bool {
        self.set.is_none()
    }
}

struct SetRequest {
    custom_emoji_id: i64,
    duration_secs: i32,
    since: Instant,
    stage: SetStage,
}

enum SetStage {
    /// Looking the emoji up; `request` is this lookup's
    /// `getCustomEmojiStickers`, on its way.
    Resolving { request: quill::ids::RequestId },
    /// The prompt with this id is up, with the emoji's character; only its
    /// answer moves the stage.
    Confirming { alt: String, popup: PopupId },
}

fn access_popup(bot_name: &str) -> Popup {
    popup(
        tr(keys::PROFILE_BOT_EMOJI_STATUS_ACCESS),
        tr_with(
            keys::Q_MEDIA_REQUESTS_ACCESS_TO_SET_YOUR,
            &[("bot_name", bot_name), ("bot_name_2", bot_name)],
        ),
        vec![
            ("cancel", tr(keys::CANCEL), "cancel"),
            ("allow", tr(keys::BOT_EMOJI_STATUS_ACCESS_ALLOW), "default"),
        ],
    )
}

fn confirm_popup(bot_name: &str, alt: &str) -> Popup {
    let mut message = tr_with(keys::BOT_EMOJI_STATUS_TEXT, &[("bot", bot_name)]);
    if !alt.is_empty() {
        message.push_str("\n\n");
        message.push_str(alt);
    }
    popup(
        tr(keys::BOT_EMOJI_STATUS_TITLE),
        message,
        vec![
            ("cancel", tr(keys::CANCEL), "cancel"),
            ("confirm", tr(keys::BOT_EMOJI_STATUS_CONFIRM), "default"),
        ],
    )
}

impl QuillApp {
    fn bot_has_emoji_status_access(&self, bot_id: i64) -> bool {
        self.session()
            .and_then(|session| session.bots.bot_info.get(&bot_id))
            .and_then(|info| info.as_ref())
            .is_some_and(|info| info.can_manage_emoji_status)
    }

    fn premium_for_emoji_status(&self) -> bool {
        self.session()
            .is_some_and(|session| session.my_is_premium())
    }

    /// `web_app_request_emoji_status_access`.
    pub(super) fn request_emoji_status_access(&mut self, cx: &mut Context<Self>) {
        let Some((bot_id, bot_name, busy)) = self.mini_apps.window.as_ref().map(|window| {
            (
                window.launch.bot_user_id,
                window.launch.bot_name.clone(),
                window.emoji.access != AccessStage::Idle,
            )
        }) else {
            return;
        };
        if busy {
            self.with_window(|window| {
                window.emit(BridgeReply::emoji_status_access_requested(false));
            });
            return;
        }
        if self.bot_has_emoji_status_access(bot_id) {
            self.with_window(|window| {
                window.emit(BridgeReply::emoji_status_access_requested(true));
            });
            return;
        }
        if let Some(popup) = self.show_mini_app_popup(None, access_popup(&bot_name), cx) {
            self.with_window(|window| window.emoji.access = AccessStage::Asking { popup });
        }
        cx.notify();
    }

    /// The access prompt was answered.
    pub(super) fn answer_emoji_status_access(
        &mut self,
        popup: PopupId,
        button: &str,
        cx: &mut Context<Self>,
    ) {
        let Some((bot_id, bot_name)) = self
            .mini_apps
            .window
            .as_ref()
            .filter(|window| window.emoji.access == AccessStage::Asking { popup })
            .map(|window| (window.launch.bot_user_id, window.launch.bot_name.clone()))
        else {
            return;
        };
        if button != "allow" {
            self.with_window(|window| {
                window.emoji.access = AccessStage::Idle;
                window.emit(BridgeReply::emoji_status_access_requested(false));
            });
            return;
        }
        if !self.premium_for_emoji_status() {
            // tdesktop shows the Premium preview and leaves the box open.
            self.open_premium_at(quill::premium_hub::PremiumFeature::EmojiStatus, cx);
            // The answered prompt is over: the new one replaces nothing of it.
            self.with_window(|window| window.emoji.access = AccessStage::Idle);
            if let Some(popup) = self.show_mini_app_popup(None, access_popup(&bot_name), cx) {
                self.with_window(|window| window.emoji.access = AccessStage::Asking { popup });
            }
            return;
        }
        let sent = self
            .live
            .as_mut()
            .map(|live| live.driver.set_bot_emoji_status_access(bot_id, true));
        match sent {
            Some(Ok(request)) => self.with_window(|window| {
                window.emoji.access = AccessStage::Granting(request);
            }),
            _ => self.with_window(|window| {
                window.emoji.access = AccessStage::Idle;
                window.emit(BridgeReply::emoji_status_access_requested(false));
            }),
        }
    }

    /// `web_app_set_emoji_status` with an id and duration the bridge checked.
    pub(super) fn request_set_emoji_status(
        &mut self,
        custom_emoji_id: i64,
        duration_secs: i32,
        cx: &mut Context<Self>,
    ) {
        let busy = self
            .mini_apps
            .window
            .as_ref()
            .is_none_or(|window| window.emoji.set.is_some());
        if busy {
            self.with_window(|window| {
                window.emit(BridgeReply::emoji_status_failed("UNKNOWN_ERROR"));
            });
            return;
        }
        if let Some(alt) = self.suggested_emoji_alt(custom_emoji_id) {
            self.confirm_suggested_emoji(custom_emoji_id, duration_secs, alt, cx);
            return;
        }
        // Not in the cache: its own lookup, which does not wait behind the
        // shared one (`ConnectDriver::resolve_suggested_emoji`).
        let lookup = self
            .live
            .as_mut()
            .map(|live| live.driver.resolve_suggested_emoji(custom_emoji_id));
        self.with_window(|window| match lookup {
            Some(Ok(request)) => {
                window.emoji.set = Some(SetRequest {
                    custom_emoji_id,
                    duration_secs,
                    since: Instant::now(),
                    stage: SetStage::Resolving { request },
                });
            }
            _ => window.emit(BridgeReply::emoji_status_failed("SUGGESTED_EMOJI_INVALID")),
        });
    }

    /// The custom emoji's character, when its sticker is already known.
    fn suggested_emoji_alt(&self, id: i64) -> Option<String> {
        self.session().and_then(|session| {
            session
                .stickers
                .emoji
                .custom_emoji_stickers
                .iter()
                .find(|item| item.custom_emoji_id == Some(id))
                .map(|item| item.emoji.clone())
        })
    }

    /// Shows the confirmation for the suggested emoji `alt` and waits for
    /// its answer.
    fn confirm_suggested_emoji(
        &mut self,
        custom_emoji_id: i64,
        duration_secs: i32,
        alt: String,
        cx: &mut Context<Self>,
    ) {
        let bot_name = self
            .mini_apps
            .window
            .as_ref()
            .map(|window| window.launch.bot_name.clone())
            .unwrap_or_default();
        let prompt = confirm_popup(&bot_name, &alt);
        let Some(popup) = self.show_mini_app_popup(None, prompt, cx) else {
            return;
        };
        self.with_window(|window| {
            window.emoji.set = Some(SetRequest {
                custom_emoji_id,
                duration_secs,
                since: Instant::now(),
                stage: SetStage::Confirming { alt, popup },
            });
        });
        cx.notify();
    }

    /// The confirmation prompt was answered.
    pub(super) fn answer_set_emoji_status(
        &mut self,
        popup: PopupId,
        button: &str,
        cx: &mut Context<Self>,
    ) {
        // Only the popup the stage opened answers it.
        let asked = self.mini_apps.window.as_ref().is_some_and(|window| {
            window.emoji.set.as_ref().is_some_and(|request| {
                matches!(request.stage, SetStage::Confirming { popup: shown, .. } if shown == popup)
            })
        });
        if !asked {
            return;
        }
        let Some(request) = self
            .mini_apps
            .window
            .as_mut()
            .and_then(|window| window.emoji.set.take())
        else {
            return;
        };
        let SetStage::Confirming { alt, .. } = &request.stage else {
            return;
        };
        if button != "confirm" {
            self.with_window(|window| {
                window.emit(BridgeReply::emoji_status_failed("USER_DECLINED"));
            });
            return;
        }
        if !self.premium_for_emoji_status() {
            // The prompt stays, behind the Premium preview.
            self.open_premium_at(quill::premium_hub::PremiumFeature::EmojiStatus, cx);
            let (id, duration, alt) = (request.custom_emoji_id, request.duration_secs, alt.clone());
            self.confirm_suggested_emoji(id, duration, alt, cx);
            return;
        }
        let sent = self.live.as_mut().map(|live| {
            live.driver
                .change_emoji_status(Some(request.custom_emoji_id), request.duration_secs)
        });
        // tdesktop answers as soon as it has asked; the status itself arrives
        // with the next user update.
        self.with_window(|window| window.emit(status_reply(sent)));
    }

    /// The grant answers drained this tick: the one to the request the
    /// window waits on answers the app, any other is not its own.
    pub(super) fn answer_emoji_access(&mut self, answers: Vec<quill::state::EmojiAccessAnswer>) {
        for answer in answers {
            let done = answer.result == quill::state::EmojiAccessResult::Granted;
            // Only the answer to the grant this window sent counts: the bot
            // permissions switch answers through the same mailbox.
            let waiting =
                self.mini_apps.window.as_ref().is_some_and(|window| {
                    window.emoji.access == AccessStage::Granting(answer.request)
                });
            if waiting {
                self.with_window(|window| {
                    window.emoji.access = AccessStage::Idle;
                    window.emit(BridgeReply::emoji_status_access_requested(done));
                });
            }
        }
    }

    /// One tick of the emoji status flows: the grant's answer, and the
    /// suggested emoji while it resolves.
    pub(super) fn poll_emoji_status(&mut self, cx: &mut Context<Self>) {
        let answers = self
            .live
            .as_mut()
            .map(|live| std::mem::take(&mut live.driver.session.bots.web_apps.emoji_access))
            .unwrap_or_default();
        self.answer_emoji_access(answers);
        // A grant whose request left flight with no answer was dropped:
        // the app hears "no", and later requests are not turned away as busy.
        let dropped = match self.mini_apps.window.as_ref().map(|w| w.emoji.access) {
            Some(AccessStage::Granting(request)) => self
                .session()
                .is_some_and(|session| session.requests.get(request).is_none()),
            _ => false,
        };
        if dropped {
            self.with_window(|window| {
                window.emoji.access = AccessStage::Idle;
                window.emit(BridgeReply::emoji_status_access_requested(false));
            });
        }
        self.resolve_suggested_emoji(cx);
    }

    /// The suggested emoji's own lookup: found (the confirmation comes),
    /// or ended without the sticker, or too slow: tdesktop's
    /// `SUGGESTED_EMOJI_INVALID`.
    fn resolve_suggested_emoji(&mut self, cx: &mut Context<Self>) {
        let Some((id, duration_secs, asked, since)) =
            self.mini_apps.window.as_ref().and_then(|window| {
                let request = window.emoji.set.as_ref()?;
                match request.stage {
                    SetStage::Resolving { request: asked } => Some((
                        request.custom_emoji_id,
                        request.duration_secs,
                        asked,
                        request.since,
                    )),
                    SetStage::Confirming { .. } => None,
                }
            })
        else {
            return;
        };
        if let Some(alt) = self.suggested_emoji_alt(id) {
            // The lookup is over: the confirmation takes the stage's place.
            self.with_window(|window| window.emoji.set = None);
            self.confirm_suggested_emoji(id, duration_secs, alt, cx);
            return;
        }
        // This request's own lookup, not any other batch's: answered (it
        // left flight) and the emoji is not an emoji-set sticker (or does
        // not exist), or it never answered.
        let in_flight = self
            .session()
            .is_some_and(|session| session.requests.get(asked).is_some());
        if in_flight && since.elapsed() <= RESOLVE_TIMEOUT {
            return;
        }
        self.with_window(|window| {
            window.emoji.set = None;
            window.emit(BridgeReply::emoji_status_failed("SUGGESTED_EMOJI_INVALID"));
        });
    }
}

#[cfg(test)]
#[cfg(all(feature = "demo-capture", unix))]
#[path = "emoji_status_tests.rs"]
mod tests;
