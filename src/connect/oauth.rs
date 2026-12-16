//! Telegram OAuth approval driver calls (`updateNewOauthRequest`, `getOauthLinkInfo`,
//! `checkOauthRequestMatchCode`, `acceptOauthRequest`, `declineOauthRequest`).
//!
//! TON Connect policy: Quill never creates TON Connect sessions or wallet proofs.
//! `accept_oauth_request` hardcodes `ton_connect_connect_data: null`.

use super::*;
use crate::ids::RequestId;
use crate::oauth::{
    OauthAction, OauthStage, accept_oauth_request, check_oauth_request_match_code,
    decline_oauth_request, get_oauth_link_info,
};
use crate::state::{AuthPurpose, RequestPurpose};

impl<S: JsonSender> ConnectDriver<S> {
    /// Fetch `oauthLinkInfo` for an OAuth link (`updateNewOauthRequest` or
    /// an external `internalLinkTypeOauth`).
    pub fn open_oauth_link(
        &mut self,
        url: &str,
        domain_hint: &str,
        location_hint: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || url.trim().is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let extra = self
            .session
            .request(RequestPurpose::Auth(AuthPurpose::GetOauthLinkInfo), None);
        self.session.auth_state.oauth.begin_load(
            url.to_string(),
            domain_hint.to_string(),
            location_hint.to_string(),
            extra,
        );
        if let Err(err) = self.sender.send_json(&get_oauth_link_info(extra, url)) {
            self.session.requests.take(extra);
            self.session
                .auth_state
                .oauth
                .request_failed(extra, err.stage_line(), false);
            return Err(err);
        }
        Ok(extra)
    }

    /// Submit a chosen emoji match code when `match_code_first` is true.
    pub fn check_oauth_match_code(
        &mut self,
        match_code: &str,
    ) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() || match_code.is_empty() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let url = match &self.session.auth_state.oauth.stage {
            OauthStage::MatchCode { info } => info.url.clone(),
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        let extra = self.session.request(
            RequestPurpose::Auth(AuthPurpose::CheckOauthRequestMatchCode),
            None,
        );
        self.session
            .auth_state
            .oauth
            .begin_check_match_code(match_code.to_string(), extra);
        if let Err(err) = self
            .sender
            .send_json(&check_oauth_request_match_code(extra, &url, match_code))
        {
            self.session.requests.take(extra);
            self.session
                .auth_state
                .oauth
                .request_failed(extra, err.stage_line(), false);
            return Err(err);
        }
        Ok(extra)
    }

    /// Approve the active non-TON OAuth login request.
    pub fn accept_oauth_request(&mut self) -> Result<RequestId, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        let (url, match_code, allow_write, allow_phone) = match &self.session.auth_state.oauth.stage
        {
            OauthStage::Confirming {
                info,
                verified_match_code,
                selected_match_code,
                allow_write_access,
                allow_phone_number_access,
            } => {
                if !info.match_code_first
                    && !info.match_codes.is_empty()
                    && selected_match_code.is_none()
                {
                    return Err(ConnectSendError::InvalidRequest);
                }
                let code = verified_match_code
                    .as_deref()
                    .or(selected_match_code.as_deref())
                    .unwrap_or("")
                    .to_string();
                (
                    info.url.clone(),
                    code,
                    *allow_write_access,
                    *allow_phone_number_access,
                )
            }
            _ => return Err(ConnectSendError::InvalidRequest),
        };
        let extra = self
            .session
            .request(RequestPurpose::Auth(AuthPurpose::AcceptOauthRequest), None);
        self.session
            .auth_state
            .oauth
            .begin_submit(OauthAction::Approve, extra);
        let json = accept_oauth_request(extra, &url, &match_code, allow_write, allow_phone);
        if let Err(err) = self.sender.send_json(&json) {
            self.session.requests.take(extra);
            self.session
                .auth_state
                .oauth
                .request_failed(extra, err.stage_line(), false);
            return Err(err);
        }
        Ok(extra)
    }

    /// Decline the active OAuth request (from button click, Escape, or dialog close).
    pub fn decline_oauth_request(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        let Some(url) = self
            .session
            .auth_state
            .oauth
            .active_url()
            .map(str::to_string)
        else {
            self.session.auth_state.oauth.clear();
            return Ok(None);
        };
        if matches!(
            self.session.auth_state.oauth.stage,
            OauthStage::Idle | OauthStage::Loading { .. } | OauthStage::Submitting { .. }
        ) {
            if matches!(
                self.session.auth_state.oauth.stage,
                OauthStage::Loading { .. }
            ) {
                self.session.auth_state.oauth.clear();
            }
            return Ok(None);
        }
        if !self.chats_path_active() {
            self.session.auth_state.oauth.clear();
            return Ok(None);
        }
        let extra = self
            .session
            .request(RequestPurpose::Auth(AuthPurpose::DeclineOauthRequest), None);
        self.session
            .auth_state
            .oauth
            .begin_submit(OauthAction::Decline, extra);
        if let Err(err) = self.sender.send_json(&decline_oauth_request(extra, &url)) {
            self.session.requests.take(extra);
            self.session
                .auth_state
                .oauth
                .request_failed(extra, err.stage_line(), false);
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Post-ingest hook: turn `updateNewOauthRequest` into `getOauthLinkInfo` and
    /// fetch unknown OAuth bot user info for display in the confirmation dialog.
    pub(super) fn after_oauth_ingest(&mut self) {
        if let Some(notice) = self.session.auth_state.incoming_oauth.take() {
            let _ = self.open_oauth_link(&notice.url, &notice.domain, &notice.location);
        }
        let bot_id = self
            .session
            .auth_state
            .oauth
            .info()
            .map(|info| info.bot_user_id)
            .filter(|id| *id > 0);
        if let Some(bot_id) = bot_id
            && !self.session.users.contains_key(&bot_id)
            && self
                .session
                .bots
                .bot_users
                .get(&bot_id)
                .is_none_or(crate::state::fetch::Fetch::can_ask)
        {
            let extra = self.session.request_for_user(
                RequestPurpose::Bots(crate::state::BotsPurpose::GroupBotUser),
                bot_id,
            );
            if self
                .sender
                .send_json(&crate::premium_hub::ton::get_user(extra, bot_id))
                .is_err()
            {
                self.session.requests.take(extra);
                return;
            }
            let mut fetch = crate::state::fetch::Fetch::default();
            fetch.begin_with(extra);
            self.session.bots.bot_users.insert(bot_id, fetch);
        }
    }
}
