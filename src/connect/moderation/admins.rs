//! Connect driver: administrators, the admin event log and admin rights.
use super::*;
use crate::state::send_failed_line;

impl<S: JsonSender> ConnectDriver<S> {
    /// Phase D3b: the chat's administrators. TDLib answers any member of a
    /// group, and only an administrator of a broadcast channel
    /// (`DialogParticipantManager::reload_dialog_administrators`); changing
    /// the list is what needs `can_promote_members`.
    /// Idempotent: a cached `Loaded` result is kept until an explicit
    /// refresh or a membership change clears it, and no second request
    /// goes out while one is in flight. Returns `Ok(None)` when nothing
    /// was sent.
    pub fn fetch_chat_administrators(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            if self.session.groups.admin_list_is_stale(chat_id.0) {
                self.session.groups.admin_lists.insert(
                    chat_id.0,
                    AdminListFetch::Failed(send_failed_line("Could not load administrators")),
                );
            }
            return Err(ConnectSendError::InvalidRequest);
        }
        // The list says whether a request is out for it: a `Stale` list is
        // asked even while an older request (dropped by the change) is on
        // its way, whose answer finds nothing waiting for it.
        if matches!(
            self.session.groups.admin_lists.get(&chat_id.0),
            Some(AdminListFetch::Loading(_) | AdminListFetch::Loaded(_))
        ) {
            return Ok(None);
        }
        self.send_chat_administrators(chat_id)
    }

    fn send_chat_administrators(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let extra = self
            .session
            .request(RequestPurpose::GetChatAdministrators, Some(chat_id));
        self.session
            .groups
            .admin_lists
            .insert(chat_id.0, AdminListFetch::Loading(extra));
        // `getChatAdministrators` answers from memory once TDLib knows the
        // list (perhaps one saved by an earlier run) and only then reloads;
        // a supergroup's or channel's members request asks the server.
        let supergroup = match self.session.chats.get(&chat_id.0).map(|chat| &chat.kind) {
            Some(ChatKind::Supergroup { supergroup_id, .. }) => Some(*supergroup_id),
            _ => None,
        };
        let request = match supergroup {
            Some(supergroup_id) => get_supergroup_members(
                extra,
                supergroup_id,
                &supergroup_members_filter_administrators_json(),
                0,
                200,
            ),
            None => get_chat_administrators(extra, chat_id.0),
        };
        if let Err(err) = self.sender.send_json(&request) {
            self.session.requests.take(extra);
            self.session.groups.admin_lists.insert(
                chat_id.0,
                AdminListFetch::Failed(send_failed_line("Could not load administrators")),
            );
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Phase D3b: explicit refresh of `getChatAdministrators` — clears the
    /// cached result and re-sends (the plain fetch keeps `Loaded`).
    pub fn refresh_chat_administrators(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        // A request still in flight asked before the refresh: this one
        // replaces it rather than leaving the list unasked.
        self.send_chat_administrators(chat_id)
    }

    /// Phase D3c: `getChatEventLog` first page (TDLib 1.8.67,
    /// `schema/td_api.tl:15252`). Idempotent: a cached `Loaded` page is
    /// kept until an explicit refresh clears it, and no second request
    /// goes out while one is in flight. The driver no-ops unless the
    /// viewer may view the log (`chat_can_view_event_log` — TDLib
    /// "requires administrator rights"). Returns `Ok(None)` when nothing
    /// was sent.
    pub fn fetch_chat_event_log(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.fetch_chat_event_log_page(chat_id, 0)
    }

    /// Phase D3c: explicit refresh of `getChatEventLog` — clears the
    /// cached page and re-sends (the plain fetch keeps `Loaded`). A page
    /// or poll still in flight was asked under the previous query and
    /// filters: the refresh is sent anyway, and their answers are dropped.
    pub fn refresh_chat_event_log(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.session.groups.reset_event_log_fetch(chat_id.0);
        self.fetch_chat_event_log(chat_id)
    }

    /// Slice G2: store the event-log search query for the chat (sent
    /// by the next `getChatEventLog`; empty clears it). Editing the
    /// query does not refetch by itself — the UI follows with
    /// `refresh_chat_event_log`.
    pub fn set_chat_event_log_query(&mut self, chat_id: ChatId, query: &str) {
        self.session
            .groups
            .event_logs
            .entry(chat_id.0)
            .or_default()
            .query = query.trim().to_string();
    }

    /// Flip one admin in the chat's server-side event-log filter
    /// (`getChatEventLog.user_ids`). The UI follows with a refresh.
    pub fn toggle_chat_event_log_user(&mut self, chat_id: ChatId, user_id: i64) {
        let log = self.session.groups.event_logs.entry(chat_id.0).or_default();
        crate::admin_extras::toggle_event_log_user(&mut log.users, user_id);
    }

    /// Store both halves of the Recent actions filter at once (the filter
    /// box's Save): `None` / empty mean every type / every admin. The UI
    /// follows with `refresh_chat_event_log`.
    pub fn set_chat_event_log_filter(
        &mut self,
        chat_id: ChatId,
        categories: Option<ChatEventLogFilterSet>,
        admins: Vec<i64>,
    ) {
        let log = self.session.groups.event_logs.entry(chat_id.0).or_default();
        log.filter = categories.filter(|set| set.any_enabled());
        log.users = admins;
    }

    /// Show every admin again.
    pub fn clear_chat_event_log_users(&mut self, chat_id: ChatId) {
        if let Some(log) = self.session.groups.event_logs.get_mut(&chat_id.0) {
            log.users.clear();
        }
    }

    /// Slice G2: flip one event-log filter category for the chat
    /// (`toggle` flips one field of the set; clearing the last active
    /// category removes the set so the log shows all types again).
    pub fn toggle_chat_event_log_filter(
        &mut self,
        chat_id: ChatId,
        toggle: impl FnOnce(&mut ChatEventLogFilterSet),
    ) {
        let log = self.session.groups.event_logs.entry(chat_id.0).or_default();
        let mut set = log.filter.unwrap_or_default();
        toggle(&mut set);
        log.filter = set.any_enabled().then_some(set);
    }

    /// Phase D3c: the next older page of the event log. The paging cursor
    /// is the oldest cached event's id (results arrive in decreasing
    /// event-id order); the driver no-ops unless a `Loaded` page reports
    /// `has_more` — a short page means the log is exhausted.
    pub fn fetch_chat_event_log_more(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let from_event_id = match self.session.groups.event_log_fetch(chat_id.0) {
            Some(ChatEventLogFetch::Loaded(page)) if page.has_more() => {
                page.events.last().map(|event| event.id).unwrap_or(0)
            }
            _ => return Ok(None),
        };
        self.fetch_chat_event_log_page(chat_id, from_event_id)
    }

    /// Phase D3c: one `getChatEventLog` page (`from_event_id` 0 = latest).
    /// Deduped on any in-flight `GetChatEventLog` for the chat, whatever
    /// its cursor. Slice G2: sends the cached filter set / search query
    /// for the chat (both edited from the event-log dialog; changing them
    /// goes through `refresh_chat_event_log`, which clears the cache).
    fn fetch_chat_event_log_page(
        &mut self,
        chat_id: ChatId,
        from_event_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        self.send_chat_event_log_request(
            chat_id,
            from_event_id,
            GroupsPurpose::GetChatEventLog { from_event_id },
        )
    }

    /// The live poll of an open event log (tdesktop checks every five
    /// seconds): the newest page, merged into the loaded one so events
    /// that happened since appear at the top. Does nothing until a page
    /// is loaded, and while a poll is still in flight.
    pub fn poll_chat_event_log(
        &mut self,
        chat_id: ChatId,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.event_log_askable(chat_id, true, false) {
            return Ok(None);
        }
        self.send_chat_event_log_request(chat_id, 0, GroupsPurpose::PollChatEventLog)
    }

    /// Whether the log's stage lets this ask go out: a first page from an
    /// empty or failed log, an older page or a poll only from a loaded page
    /// that is not already waiting for one of its own.
    fn event_log_askable(&self, chat_id: ChatId, polling: bool, first_page: bool) -> bool {
        let fetch = self.session.groups.event_log_fetch(chat_id.0);
        match fetch {
            _ if first_page => {
                fetch.is_none() || matches!(fetch, Some(ChatEventLogFetch::Failed(_)))
            }
            Some(ChatEventLogFetch::Loaded(page)) if polling => {
                page.poll == crate::state::LogPoll::Idle
            }
            Some(ChatEventLogFetch::Loaded(page)) => page.can_ask_older(),
            _ => false,
        }
    }

    fn send_chat_event_log_request(
        &mut self,
        chat_id: ChatId,
        from_event_id: i64,
        purpose: GroupsPurpose,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let polling = purpose == GroupsPurpose::PollChatEventLog;
        let first_page = from_event_id == 0 && !polling;
        if !self.chats_path_active() {
            self.fail_event_log_send(chat_id, first_page, polling);
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.chat_can_view_event_log(chat_id) {
            return Ok(None);
        }
        if !self.event_log_askable(chat_id, polling, first_page) {
            return Ok(None);
        }
        let filters = self
            .session
            .groups
            .event_log_filter(chat_id.0)
            .filter(|filters| filters.any_enabled());
        let query = self.session.groups.event_log_query(chat_id.0).to_string();
        let user_ids = self.session.groups.event_log_users(chat_id.0).to_vec();
        let extra = self
            .session
            .request(RequestPurpose::Groups(purpose), Some(chat_id));
        if let Err(err) = self.sender.send_json(&get_chat_event_log(
            extra,
            chat_id.0,
            &query,
            from_event_id,
            CHAT_EVENT_LOG_PAGE_SIZE,
            filters,
            &user_ids,
        )) {
            self.session.requests.take(extra);
            self.fail_event_log_send(chat_id, first_page, polling);
            return Err(err);
        }
        self.session
            .groups
            .event_log_sent(chat_id.0, extra, polling, first_page);
        Ok(Some(extra))
    }

    /// A first page that could not be sent ends in the failed stage, so the
    /// page draws its Retry instead of a spinner nothing will end.
    /// An older page that could not be sent keeps the loaded log and draws
    /// its own Retry. A poll that could not be sent changes nothing shown.
    fn fail_event_log_send(&mut self, chat_id: ChatId, first_page: bool, polling: bool) {
        if first_page {
            self.session.groups.reset_event_log_fetch(chat_id.0);
            self.session.groups.set_event_log_fetch(
                chat_id.0,
                ChatEventLogFetch::Failed(send_failed_line("Could not load recent actions")),
            );
        } else if !polling {
            self.session.fail_older_events(
                chat_id.0,
                send_failed_line("Could not load earlier actions"),
            );
        }
    }

    /// Phase D3b: shared `setChatMemberStatus` sender (TDLib 1.8.67,
    /// `schema/td_api.tl:13592`). Gated on `can_promote_members` and
    /// deduped per (chat, user, kind). The `ok` response invalidates the
    /// cached admin list; the member change itself arrives as
    /// `updateChatMember`.
    fn send_set_chat_member_status(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
        kind: MemberStatusChange,
        status: &serde_json::Value,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.chat_can_manage_admins(chat_id) {
            return Ok(None);
        }
        let purpose = RequestPurpose::Groups(GroupsPurpose::SetChatMemberStatus { user_id, kind });
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        let member_id = MessageSenderRef::User(user_id).to_value();
        self.send_member_action(
            chat_id,
            extra,
            &set_chat_member_status(extra, chat_id.0, &member_id, status),
        )
        .map(Some)
    }

    /// Phase D3b: promote a member to administrator with the given rights
    /// (`chatMemberStatusAdministrator`, schema 1.8.67, line 2500).
    pub fn promote_chat_member(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
        rights: &ChatAdminRights,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let status = chat_member_status_administrator_json(true, rights);
        self.send_set_chat_member_status(chat_id, user_id, MemberStatusChange::Promote, &status)
    }

    /// Phase D3b: edit an administrator's rights (same
    /// `chatMemberStatusAdministrator` shape as promote).
    pub fn edit_admin_rights(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
        rights: &ChatAdminRights,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let status = chat_member_status_administrator_json(true, rights);
        self.send_set_chat_member_status(chat_id, user_id, MemberStatusChange::EditRights, &status)
    }

    /// Phase D3b: demote an administrator to a plain member
    /// (`chatMemberStatusMember`, schema 1.8.67, line 2504).
    pub fn demote_chat_member(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        // Phase D3b: the owner can never be demoted — the UI hides the
        // action, but enforce it at the driver level too so no future
        // caller can bypass it. Unknown/unloaded list → allow and let
        // TDLib reject as the backstop.
        let is_owner = matches!(
            self.session.groups.admin_lists.get(&chat_id.0),
            Some(AdminListFetch::Loaded(list))
                if list.iter().any(|e| e.user_id == user_id && e.is_owner)
        );
        if is_owner {
            return Ok(None);
        }
        let status = chat_member_status_member_json();
        self.send_set_chat_member_status(chat_id, user_id, MemberStatusChange::Demote, &status)
    }

    /// Phase D3b: `getChatMember` for one administrator's current rights
    /// (schema 1.8.67, line 13622), backing the edit-rights dialog.
    /// Deduped per (chat, user); the answer lands in
    /// `Session::admin_rights`.
    pub fn fetch_admin_rights(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Err(ConnectSendError::InvalidRequest);
        }
        if !self.session.chat_can_manage_admins(chat_id) {
            return Ok(None);
        }
        if matches!(
            self.session.groups.admin_rights.get(&(chat_id.0, user_id)),
            Some(AdminRightsFetch::Loading(_) | AdminRightsFetch::Loaded(_))
        ) {
            return Ok(None);
        }
        let purpose = RequestPurpose::Groups(GroupsPurpose::GetAdminRights { user_id });
        if self.session.requests.has_purpose_for_chat(purpose, chat_id) {
            return Ok(None);
        }
        let extra = self.session.request(purpose, Some(chat_id));
        self.session
            .groups
            .admin_rights
            .insert((chat_id.0, user_id), AdminRightsFetch::Loading(extra));
        if let Err(err) = self
            .sender
            .send_json(&get_chat_member(extra, chat_id, user_id))
        {
            self.session.requests.take(extra);
            self.session
                .groups
                .admin_rights
                .remove(&(chat_id.0, user_id));
            return Err(err);
        }
        Ok(Some(extra))
    }

    /// Phase D3b: explicit refresh of one administrator's rights — clears
    /// a cached answer and re-sends (the plain fetch keeps `Loaded`). The
    /// rights editor asks this on every open. A lookup already in flight is
    /// kept: its answer is the fresh one.
    pub fn refresh_admin_rights(
        &mut self,
        chat_id: ChatId,
        user_id: i64,
    ) -> Result<Option<RequestId>, ConnectSendError> {
        let key = (chat_id.0, user_id);
        if !matches!(
            self.session.groups.admin_rights.get(&key),
            Some(AdminRightsFetch::Loading(_))
        ) {
            self.session.groups.admin_rights.remove(&key);
        }
        self.fetch_admin_rights(chat_id, user_id)
    }
}
