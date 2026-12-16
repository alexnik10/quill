//! Telegram OAuth login approval (`updateNewOauthRequest`, `getOauthLinkInfo`,
//! `checkOauthRequestMatchCode`, `acceptOauthRequest`, `declineOauthRequest`).
//!
//! Strict non-TON policy: Quill never creates TON Connect sessions or wallet
//! ownership proofs. `acceptOauthRequest` always sends `"ton_connect_connect_data": null`.
#![deny(clippy::indexing_slicing)]

#[cfg(test)]
mod tests;

use crate::ids::RequestId;
use crate::lang::{keys, tr};
use crate::text::openable_http_url;
use serde_json::{Value, json};

/// Incoming `updateNewOauthRequest` notice (`schema/td_api.tl:12234`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OauthRequestNotice {
    pub domain: String,
    pub location: String,
    pub url: String,
}

/// Parsed `oauthLinkInfo` (`schema/td_api.tl:4832`).
/// TON Connect cryptographic fields are intentionally not stored or used.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OauthLinkInfo {
    pub user_id: i64,
    pub url: String,
    pub domain: String,
    pub from_app: bool,
    pub verified_app_name: String,
    pub bot_user_id: i64,
    pub request_write_access: bool,
    pub request_phone_number_access: bool,
    pub request_ton_wallet_access: bool,
    pub browser: String,
    pub platform: String,
    pub ip_address: String,
    pub location: String,
    pub match_code_first: bool,
    pub match_codes: Vec<String>,
}

impl OauthLinkInfo {
    /// Human-facing domain or app name matching TDLib's `oauthLinkInfo` rules.
    pub fn display_target(&self) -> String {
        if self.from_app {
            let app = self.verified_app_name.trim();
            if app.is_empty() {
                tr(keys::URL_AUTH_UNVERIFIED_APP).to_string()
            } else {
                app.to_string()
            }
        } else {
            let domain = self.domain.trim();
            if domain.is_empty() {
                self.url.clone()
            } else {
                domain.to_string()
            }
        }
    }

    /// Combined browser + platform label for the request details card.
    pub fn device_line(&self) -> String {
        join_non_empty(&self.browser, &self.platform, " • ")
    }

    /// Combined IP address + location label for the request details card.
    pub fn ip_line(&self) -> String {
        join_non_empty(&self.ip_address, &self.location, " • ")
    }
}

fn join_non_empty(left: &str, right: &str, sep: &str) -> String {
    match (left.trim(), right.trim()) {
        ("", "") => String::new(),
        (a, "") => a.to_string(),
        ("", b) => b.to_string(),
        (a, b) => format!("{a}{sep}{b}"),
    }
}

/// Which final submission is in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OauthAction {
    Approve,
    Decline,
}

/// Terminal OAuth outcome consumed once by the UI poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OauthOutcome {
    /// Approved with a validated `http://` or `https://` redirect URL.
    AcceptedOpenUrl {
        url: String,
        domain: String,
        phone_requested: bool,
        phone_shared: bool,
    },
    /// Approved, but TDLib returned a non-empty redirect with an unsupported scheme.
    AcceptedBlockedRedirect {
        domain: String,
        phone_requested: bool,
        phone_shared: bool,
    },
    /// Approved with an empty redirect URL: show confirmation toast only.
    AcceptedToast {
        domain: String,
        phone_requested: bool,
        phone_shared: bool,
    },
    /// Declined via `declineOauthRequest`.
    Declined,
}

/// Explicit stage machine for Telegram OAuth authorization.
/// Every in-flight stage carries the `RequestId` that settles it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum OauthStage {
    #[default]
    Idle,
    Loading {
        url: String,
        domain_hint: String,
        location_hint: String,
        request: RequestId,
    },
    MatchCode {
        info: Box<OauthLinkInfo>,
    },
    CheckingMatchCode {
        info: Box<OauthLinkInfo>,
        match_code: String,
        request: RequestId,
    },
    Confirming {
        info: Box<OauthLinkInfo>,
        verified_match_code: Option<String>,
        selected_match_code: Option<String>,
        allow_write_access: bool,
        allow_phone_number_access: bool,
    },
    Submitting {
        url: String,
        domain: String,
        action: OauthAction,
        phone_requested: bool,
        allow_phone_number_access: bool,
        request: RequestId,
    },
    Failed {
        url: String,
        domain_hint: String,
        error: String,
        retryable: bool,
    },
}

/// Per-session Telegram OAuth approval state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OauthState {
    pub stage: OauthStage,
    pub outcome: Option<OauthOutcome>,
}

impl OauthState {
    pub fn is_open(&self) -> bool {
        !matches!(self.stage, OauthStage::Idle)
    }

    pub fn active_url(&self) -> Option<&str> {
        match &self.stage {
            OauthStage::Idle => None,
            OauthStage::Loading { url, .. }
            | OauthStage::Submitting { url, .. }
            | OauthStage::Failed { url, .. } => (!url.is_empty()).then_some(url.as_str()),
            OauthStage::MatchCode { info }
            | OauthStage::CheckingMatchCode { info, .. }
            | OauthStage::Confirming { info, .. } => {
                (!info.url.is_empty()).then_some(info.url.as_str())
            }
        }
    }

    pub fn info(&self) -> Option<&OauthLinkInfo> {
        match &self.stage {
            OauthStage::MatchCode { info }
            | OauthStage::CheckingMatchCode { info, .. }
            | OauthStage::Confirming { info, .. } => Some(info),
            _ => None,
        }
    }

    pub fn begin_load(
        &mut self,
        url: String,
        domain_hint: String,
        location_hint: String,
        request: RequestId,
    ) {
        self.outcome = None;
        self.stage = OauthStage::Loading {
            url,
            domain_hint,
            location_hint,
            request,
        };
    }

    /// Settles `getOauthLinkInfo` only when `request` matches the active `Loading` stage.
    pub fn info_received(&mut self, request: Option<RequestId>, info: OauthLinkInfo) {
        let matches = matches!(
            (&self.stage, request),
            (OauthStage::Loading { request: expected, .. }, Some(got)) if *expected == got
        );
        if !matches {
            return;
        }
        let info = Box::new(info);
        if info.match_code_first && !info.match_codes.is_empty() {
            self.stage = OauthStage::MatchCode { info };
        } else {
            let allow_write_access = info.request_write_access;
            let allow_phone_number_access = info.request_phone_number_access;
            self.stage = OauthStage::Confirming {
                info,
                verified_match_code: None,
                selected_match_code: None,
                allow_write_access,
                allow_phone_number_access,
            };
        }
    }

    pub fn begin_check_match_code(&mut self, match_code: String, request: RequestId) {
        if let OauthStage::MatchCode { info } = std::mem::take(&mut self.stage) {
            self.stage = OauthStage::CheckingMatchCode {
                info,
                match_code,
                request,
            };
        }
    }

    /// Settles `checkOauthRequestMatchCode` only when `request` matches `CheckingMatchCode`.
    pub fn match_code_ok(&mut self, request: RequestId) {
        let matches = matches!(
            &self.stage,
            OauthStage::CheckingMatchCode { request: expected, .. } if *expected == request
        );
        if !matches {
            return;
        }
        if let OauthStage::CheckingMatchCode {
            info, match_code, ..
        } = std::mem::take(&mut self.stage)
        {
            let allow_write_access = info.request_write_access;
            let allow_phone_number_access = info.request_phone_number_access;
            self.stage = OauthStage::Confirming {
                info,
                verified_match_code: Some(match_code),
                selected_match_code: None,
                allow_write_access,
                allow_phone_number_access,
            };
        }
    }

    pub fn select_inline_match_code(&mut self, code: String) {
        if let OauthStage::Confirming {
            info,
            selected_match_code,
            ..
        } = &mut self.stage
            && !info.match_code_first
            && info.match_codes.iter().any(|candidate| candidate == &code)
        {
            *selected_match_code = Some(code);
        }
    }

    pub fn set_allow_write(&mut self, allow: bool) {
        if let OauthStage::Confirming {
            allow_write_access,
            info,
            ..
        } = &mut self.stage
            && info.request_write_access
        {
            *allow_write_access = allow;
        }
    }

    pub fn set_allow_phone(&mut self, allow: bool) {
        if let OauthStage::Confirming {
            allow_phone_number_access,
            info,
            ..
        } = &mut self.stage
            && info.request_phone_number_access
        {
            *allow_phone_number_access = allow;
        }
    }

    pub fn begin_submit(&mut self, action: OauthAction, request: RequestId) {
        match std::mem::take(&mut self.stage) {
            OauthStage::Confirming {
                info,
                allow_phone_number_access,
                ..
            } => {
                self.stage = OauthStage::Submitting {
                    url: info.url.clone(),
                    domain: info.display_target(),
                    action,
                    phone_requested: info.request_phone_number_access,
                    allow_phone_number_access: action == OauthAction::Approve
                        && allow_phone_number_access,
                    request,
                };
            }
            OauthStage::MatchCode { info } if action == OauthAction::Decline => {
                self.stage = OauthStage::Submitting {
                    url: info.url.clone(),
                    domain: info.display_target(),
                    action,
                    phone_requested: false,
                    allow_phone_number_access: false,
                    request,
                };
            }
            OauthStage::Failed {
                url, domain_hint, ..
            } if action == OauthAction::Decline => {
                self.stage = OauthStage::Submitting {
                    url,
                    domain: domain_hint,
                    action,
                    phone_requested: false,
                    allow_phone_number_access: false,
                    request,
                };
            }
            other => {
                self.stage = other;
            }
        }
    }

    /// Settles `acceptOauthRequest` (`httpUrl`) iff `request` matches `Submitting(Approve)`.
    pub fn accept_ok(&mut self, request: RequestId, returned_url: String) {
        let matches = matches!(
            &self.stage,
            OauthStage::Submitting {
                action: OauthAction::Approve,
                request: expected,
                ..
            } if *expected == request
        );
        if !matches {
            return;
        }
        if let OauthStage::Submitting {
            domain,
            phone_requested,
            allow_phone_number_access,
            ..
        } = std::mem::take(&mut self.stage)
        {
            let trimmed = returned_url.trim();
            self.outcome = Some(if trimmed.is_empty() {
                OauthOutcome::AcceptedToast {
                    domain,
                    phone_requested,
                    phone_shared: allow_phone_number_access,
                }
            } else if let Some(valid) = validate_redirect_url(trimmed) {
                OauthOutcome::AcceptedOpenUrl {
                    url: valid.to_string(),
                    domain,
                    phone_requested,
                    phone_shared: allow_phone_number_access,
                }
            } else {
                OauthOutcome::AcceptedBlockedRedirect {
                    domain,
                    phone_requested,
                    phone_shared: allow_phone_number_access,
                }
            });
            self.stage = OauthStage::Idle;
        }
    }

    /// Settles `declineOauthRequest` (`ok`) iff `request` matches `Submitting(Decline)`.
    pub fn decline_ok(&mut self, request: RequestId) {
        let matches = matches!(
            &self.stage,
            OauthStage::Submitting {
                action: OauthAction::Decline,
                request: expected,
                ..
            } if *expected == request
        );
        if matches {
            self.stage = OauthStage::Idle;
            self.outcome = Some(OauthOutcome::Declined);
        }
    }

    /// Settles a failed OAuth request iff `request` matches the active in-flight stage.
    pub fn request_failed(&mut self, request: RequestId, error: String, expired: bool) {
        match &self.stage {
            OauthStage::Loading {
                request: expected, ..
            } if *expected == request => {
                if let OauthStage::Loading {
                    url, domain_hint, ..
                } = std::mem::take(&mut self.stage)
                {
                    self.stage = OauthStage::Failed {
                        url,
                        domain_hint,
                        error,
                        retryable: !expired,
                    };
                }
            }
            OauthStage::CheckingMatchCode {
                request: expected, ..
            } if *expected == request => {
                if let OauthStage::CheckingMatchCode { info, .. } = std::mem::take(&mut self.stage)
                {
                    // Per TDLib: a failed match-code check ends the OAuth request.
                    self.stage = OauthStage::Failed {
                        url: info.url.clone(),
                        domain_hint: info.display_target(),
                        error,
                        retryable: false,
                    };
                }
            }
            OauthStage::Submitting {
                request: expected,
                action,
                ..
            } if *expected == request => {
                let is_decline = *action == OauthAction::Decline;
                let taken = std::mem::take(&mut self.stage);
                if is_decline {
                    self.stage = OauthStage::Idle;
                } else if let OauthStage::Submitting { url, domain, .. } = taken {
                    self.stage = OauthStage::Failed {
                        url,
                        domain_hint: domain,
                        error,
                        retryable: false,
                    };
                }
            }
            _ => {}
        }
    }

    pub fn take_outcome(&mut self) -> Option<OauthOutcome> {
        self.outcome.take()
    }

    pub fn clear(&mut self) {
        self.stage = OauthStage::Idle;
        self.outcome = None;
    }
}

/// Allows only non-empty `http://` or `https://` URLs returned by `acceptOauthRequest`.
pub fn validate_redirect_url(url: &str) -> Option<&str> {
    let trimmed = url.trim();
    (!trimmed.is_empty() && openable_http_url(trimmed)).then_some(trimmed)
}

/// Parses `updateNewOauthRequest` JSON.
pub fn parse_update_new_oauth_request(value: &Value) -> Option<OauthRequestNotice> {
    let url = str_field(value, "url");
    if url.is_empty() {
        return None;
    }
    Some(OauthRequestNotice {
        domain: str_field(value, "domain"),
        location: str_field(value, "location"),
        url,
    })
}

/// Parses `oauthLinkInfo` JSON. Never retains TON Connect credentials/proofs.
pub fn parse_oauth_link_info(value: &Value) -> OauthLinkInfo {
    let match_codes = value
        .get("match_codes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    OauthLinkInfo {
        user_id: value.get("user_id").and_then(Value::as_i64).unwrap_or(0),
        url: str_field(value, "url"),
        domain: str_field(value, "domain"),
        from_app: bool_field(value, "from_app"),
        verified_app_name: str_field(value, "verified_app_name"),
        bot_user_id: value
            .get("bot_user_id")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        request_write_access: bool_field(value, "request_write_access"),
        request_phone_number_access: bool_field(value, "request_phone_number_access"),
        request_ton_wallet_access: bool_field(value, "request_ton_wallet_access"),
        browser: str_field(value, "browser"),
        platform: str_field(value, "platform"),
        ip_address: str_field(value, "ip_address"),
        location: str_field(value, "location"),
        match_code_first: bool_field(value, "match_code_first"),
        match_codes,
    }
}

fn str_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn bool_field(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// `getOauthLinkInfo(url, in_app_origin: "") = OauthLinkInfo`
pub fn get_oauth_link_info(extra: RequestId, url: &str) -> String {
    json!({
        "@type": "getOauthLinkInfo",
        "url": url,
        "in_app_origin": "",
        "@extra": extra.0,
    })
    .to_string()
}

/// `checkOauthRequestMatchCode(url, match_code) = Ok`
pub fn check_oauth_request_match_code(extra: RequestId, url: &str, match_code: &str) -> String {
    json!({
        "@type": "checkOauthRequestMatchCode",
        "url": url,
        "match_code": match_code,
        "@extra": extra.0,
    })
    .to_string()
}

/// `acceptOauthRequest` — strictly non-TON: `ton_connect_connect_data` is ALWAYS `null`.
pub fn accept_oauth_request(
    extra: RequestId,
    url: &str,
    match_code: &str,
    allow_write_access: bool,
    allow_phone_number_access: bool,
) -> String {
    json!({
        "@type": "acceptOauthRequest",
        "url": url,
        "match_code": match_code,
        "allow_write_access": allow_write_access,
        "allow_phone_number_access": allow_phone_number_access,
        "ton_connect_connect_data": Value::Null,
        "@extra": extra.0,
    })
    .to_string()
}

/// `declineOauthRequest(url) = Ok`
pub fn decline_oauth_request(extra: RequestId, url: &str) -> String {
    json!({
        "@type": "declineOauthRequest",
        "url": url,
        "@extra": extra.0,
    })
    .to_string()
}
