//! Connect driver: construction, TDLib paths, kickoff, chat-list loading, close and logout.
use super::*;

/// TDLib's media folders inside the database directory: the displayable
/// file types `get_file_dir_type` puts in `FileDirType::Secure`, named by
/// `get_file_type_name` (td/telegram/files/FileType.cpp). Stories (photo
/// and video) live in `stories`; self-destructing media reuse the common
/// names (`photos`, `videos`, `voice`, `video_notes`) but under this
/// directory. `temp`, `passport` and `notification_sounds` stay out.
const TDLIB_DATABASE_MEDIA_DIRS: [&str; 11] = [
    "stickers",
    "thumbnails",
    "profile_photos",
    "wallpapers",
    "stories",
    "secret",
    "secret_thumbnails",
    "photos",
    "videos",
    "voice",
    "video_notes",
];

impl<S: JsonSender> ConnectDriver<S> {
    pub fn new(
        session: Session,
        sender: S,
        credentials: TelegramCredentials,
        prepared: PreparedConnect,
    ) -> Self {
        let mut session = session;
        let run = crate::clock::SystemTime::now()
            .duration_since(crate::clock::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        let leftovers = prepared.paths.root.join("export-leftovers");
        session
            .settings
            .export_files
            .set_leftovers(crate::export::leftovers::Leftovers::new(leftovers, run));
        let mut driver = Self {
            session,
            sender,
            batch: Default::default(),
            call_engine: CallEngineSlot::default(),
            signaling_outbox: Arc::new(Mutex::new(VecDeque::new())),
            transport_outbox: Arc::new(Mutex::new(VecDeque::new())),
            video_state_outbox: Arc::new(Mutex::new(VecDeque::new())),
            screen_state_outbox: Arc::new(Mutex::new(VecDeque::new())),
            audio_state_outbox: Arc::new(Mutex::new(VecDeque::new())),
            call_audio: Default::default(),
            call_capture: Default::default(),
            call_screen: Default::default(),
            live_feeds: Arc::new(Mutex::new(HashMap::new())),
            group_engine: HashMap::new(),
            group_seen: HashMap::new(),
            group_offers: HashMap::new(),
            group_large_tile: None,
            conference_crypto: None,
            group_call_streams: Default::default(),
            group_levels: Default::default(),
            muted_hint: Default::default(),
            selected_camera: None,
            call_devices_cache: Vec::new(),
            call_devices_listing: DeviceListing::Cold,
            selected_devices: (None, None),
            group_playback_muted: Default::default(),
            call_sound_watch: None,
            credentials,
            paths: prepared.paths,
            owner_claim: OwnerClaim::Unclaimed,
            database_key: prepared.database_key,
            outgoing_typing: None,
            outgoing_voice: None,
            pending_draft: Default::default(),
            flood_retries: Vec::new(),
            flood_attempts: HashMap::new(),
            custom_emoji_hold: None,
            asked: Default::default(),
            last_request_sweep: None,
            files_in_use: Vec::new(),
            partial_shield: None,
            system_proxy: Default::default(),
            network_seen: None,
            carrier_host: None,
            view_metrics: Default::default(),
        };
        let folders = driver.tdlib_media_roots();
        driver.session.set_media_folders(folders);
        driver
    }

    /// `setTdlibParameters` is out (its answer pending) or answered:
    /// TDLib leaves `WaitTdlibParameters` once it takes them, and a
    /// failed answer ends in `StartupFailed`. Read off the session, so
    /// there is no second record of it to keep in step.
    pub fn parameters_sent(&self) -> bool {
        !matches!(self.session.auth, AuthorizationState::WaitTdlibParameters)
            || self
                .asked
                .is_out(&self.session.requests, RequestPurpose::SetParameters)
    }

    pub fn tdlib_files(&self) -> &Path {
        &self.paths.tdlib_files
    }

    /// Every folder TDLib downloads displayable media into. Besides
    /// `files_directory`, TDLib keeps stickers, thumbnails, profile photos
    /// and wallpapers under the database directory, as part of its cache.
    pub fn tdlib_media_roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.paths.tdlib_files.clone()];
        roots.extend(
            TDLIB_DATABASE_MEDIA_DIRS
                .iter()
                .map(|dir| self.paths.tdlib_database.join(dir)),
        );
        roots
    }

    /// Kick the JSON client so authorization updates start flowing.
    ///
    /// A new client always starts in `authorizationStateWaitTdlibParameters`,
    /// so the parameters go out at once: TDLib opens its database while the
    /// window is still being built, instead of after the UI thread has read
    /// the first state back.
    pub fn kickoff(&mut self) -> Result<RequestId, ConnectSendError> {
        let extra = self
            .session
            .request(RequestPurpose::GetAuthorizationState, None);
        if let Err(err) = self.sender.send_json(&get_authorization_state(extra)) {
            // Nothing went out: no answer will come for a registered request.
            self.session.requests.take(extra);
            return Err(err);
        }
        self.maybe_send_parameters()?;
        Ok(extra)
    }

    pub fn chats_path_active(&self) -> bool {
        matches!(self.session.auth, AuthorizationState::Ready) && self.session.shutdown.is_running()
    }

    /// First page on Ready; further pages only when a `loadChats` request returns ok.
    pub fn maybe_load_main_chats(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() {
            return Ok(None);
        }
        if self.session.chat_list.main_paging.is_exhausted() {
            return Ok(None);
        }
        if self.session.chat_list.main_paging.is_loading() {
            return Ok(None);
        }
        let extra = self.session.request(RequestPurpose::LoadChats, None);
        if let Err(err) = self
            .sender
            .send_json(&load_chats(extra, MAIN_CHAT_LOAD_LIMIT))
        {
            // Nothing went out: `LoadChats` is not swept, so a registered
            // page would hold paging back for good.
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.chat_list.main_paging.begin(extra);
        Ok(Some(extra))
    }

    /// The chat lists' retry after a failed page: once its wait is over at
    /// `now`, the main list and the archive each ask for the page again.
    /// Whether a page went out.
    pub(crate) fn chat_list_tick(&mut self, now: crate::clock::Instant) -> bool {
        let mut sent = false;
        if self.session.chat_list.main_paging.retry_due(now) {
            sent |= matches!(self.maybe_load_main_chats(), Ok(Some(_)));
        }
        if self.session.chat_list.archive_paging.retry_due(now) {
            sent |= matches!(self.maybe_load_archive_chats(), Ok(Some(_)));
        }
        let due: Vec<i32> = self
            .session
            .chat_list
            .folder_paging
            .iter()
            .filter(|(_, paging)| paging.retry_due(now))
            .map(|(id, _)| *id)
            .collect();
        for folder_id in due {
            sent |= matches!(self.maybe_load_folder_chats(folder_id), Ok(Some(_)));
        }
        sent
    }

    /// One `loadChats(chatListArchive)` page unless the archive is
    /// exhausted or a page is in flight. TDLib sends archived chats'
    /// positions only for the loaded part of the list (Telegram X
    /// `TdlibChatList.loadMore`).
    pub fn maybe_load_archive_chats(&mut self) -> Result<Option<RequestId>, ConnectSendError> {
        if !self.chats_path_active() || self.session.chat_list.archive_paging.is_exhausted() {
            return Ok(None);
        }
        if self.session.chat_list.archive_paging.is_loading() {
            return Ok(None);
        }
        let extra = self.session.request(RequestPurpose::LoadArchiveChats, None);
        if let Err(err) = self
            .sender
            .send_json(&load_archive_chats(extra, MAIN_CHAT_LOAD_LIMIT))
        {
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.chat_list.archive_paging.begin(extra);
        Ok(Some(extra))
    }

    /// Send `close` (not `logOut`). Callers must keep receiving until Closed.
    pub fn request_close(&mut self) -> Result<RequestId, ConnectSendError> {
        if matches!(
            self.session.auth,
            AuthorizationState::Closed | AuthorizationState::Closing
        ) {
            return Err(ConnectSendError::InvalidRequest);
        }
        let before = self.session.shutdown.clone();
        self.session.begin_close();
        let extra = self.session.request(RequestPurpose::Close, None);
        if let Err(err) = self.sender.send_json(&close_request(extra)) {
            // Nothing went out: the session keeps running.
            self.session.requests.take(extra);
            self.session.shutdown = before;
            return Err(err);
        }
        Ok(extra)
    }

    /// Slice auth-logout-warning: send `logOut` (not `close`). TDLib
    /// answers `ok`, then drives `Ready → authorizationStateLoggingOut →
    /// authorizationStateClosed` (`Session::set_auth` handles both); the
    /// UI restarts the live connection on Closed so the user lands back
    /// on the login screen. Only valid while authorized.
    pub fn request_logout(&mut self) -> Result<RequestId, ConnectSendError> {
        if !matches!(self.session.auth, AuthorizationState::Ready) {
            return Err(ConnectSendError::InvalidRequest);
        }
        // A `logOut` already out answers a second confirm: another would
        // settle the account's requests again and replace the request its
        // answer is matched to. A close or a quit under way takes none.
        match self.session.shutdown {
            crate::state::ShutdownPhase::Active | crate::state::ShutdownPhase::LogoutRefused(_) => {
            }
            crate::state::ShutdownPhase::LogoutRequested(request) => return Ok(request),
            _ => return Err(ConnectSendError::InvalidRequest),
        }
        let extra = self.session.request(RequestPurpose::LogOut, None);
        if let Err(err) = self.sender.send_json(&log_out(extra)) {
            // Nothing went out: the account stays signed in and usable,
            // its requests and generation untouched.
            self.session.requests.take(extra);
            return Err(err);
        }
        self.session.logout_sent(extra);
        Ok(extra)
    }
}
