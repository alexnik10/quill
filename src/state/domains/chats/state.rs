//! Chat-level look and actions: backgrounds, themes, accents, action bars, deep links, reactions, send-as: the `chats` domain's share of `Session`.
//! Added to by features in this domain only; `Session::new` builds it
//! with `new`.
use crate::state::answers::Answers;
use crate::state::*;
use crate::telegram::envelope::{ChatAccent, ChatBackground, EmojiChatTheme};

/// What a wallpaper preview request came back with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackgroundOutcome {
    /// `setDefaultBackground` was accepted.
    Applied,
    /// `getBackgroundUrl`: the `bg/` link.
    Link(String),
}

/// Where the link preview's `searchBackground` for a `bg/` link stands.
/// Only the search it waits for lands, so a late answer (or failure) for an
/// earlier link never shows, or is applied, under a later one.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum BackgroundSearch {
    /// No link preview is waiting for a search.
    #[default]
    Idle,
    /// This search is out.
    Waiting(RequestId),
    /// The answer to this search.
    Found(RequestId, Box<Background>),
    /// This search failed, with the reason.
    Failed(RequestId, String),
}

impl BackgroundSearch {
    /// The background the search found, once it answered.
    pub fn found(&self) -> Option<&Background> {
        match self {
            BackgroundSearch::Found(_, background) => Some(background),
            _ => None,
        }
    }

    /// The preview waits for `request`.
    pub fn waits_for(&self, request: Option<RequestId>) -> bool {
        matches!(self, BackgroundSearch::Waiting(id) if Some(*id) == request)
    }
}

/// The `getInstalledBackgrounds` answer of each theme: the server filters
/// the list by theme, so each has its own fetch, asked and answered under
/// its own request.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InstalledBackgrounds {
    light: crate::state::fetch::Fetch<Vec<Background>>,
    dark: crate::state::fetch::Fetch<Vec<Background>>,
}

impl InstalledBackgrounds {
    pub fn theme(&self, dark: bool) -> &crate::state::fetch::Fetch<Vec<Background>> {
        if dark { &self.dark } else { &self.light }
    }

    pub fn theme_mut(&mut self, dark: bool) -> &mut crate::state::fetch::Fetch<Vec<Background>> {
        if dark {
            &mut self.dark
        } else {
            &mut self.light
        }
    }

    /// Every installed background held, of either theme.
    pub fn all(&self) -> impl Iterator<Item = &Background> {
        [&self.light, &self.dark]
            .into_iter()
            .filter_map(|fetch| fetch.data())
            .flatten()
    }

    /// An installed background by id, from either theme's list.
    pub fn find(&self, id: i64) -> Option<&Background> {
        self.all().find(|background| background.id == id)
    }

    /// Forget the last error of each list (a page opened: a failed list may
    /// be asked once more).
    pub fn clear_errors(&mut self) {
        self.light.clear_error();
        self.dark.clear_error();
    }

    /// `id` left the account's installed wallpapers: out of every list.
    pub fn forget(&mut self, id: i64) {
        for fetch in [&mut self.light, &mut self.dark] {
            if let Some(list) = fetch.data_mut() {
                list.retain(|background| background.id != id);
            }
        }
    }
}

/// What a chat an answer names does (a created private chat, a new group):
/// it opens, or, while a message is being recorded in the main window, waits
/// for the UI to ask about the recording.
#[derive(Debug, Default, PartialEq)]
pub enum LaterOpens {
    #[default]
    Go,
    Wait(Vec<ChatId>),
}

impl LaterOpens {
    /// Set whether opens wait from here on, and hand back the ones that
    /// waited, for the UI to open (through the question while waiting).
    pub fn set_waiting(&mut self, wait: bool) -> Vec<ChatId> {
        let next = if wait {
            Self::Wait(Vec::new())
        } else {
            Self::Go
        };
        match std::mem::replace(self, next) {
            Self::Wait(chats) => chats,
            Self::Go => Vec::new(),
        }
    }

    /// Keep `chat_id` for later. `false` when nothing is waiting.
    pub fn hold(&mut self, chat_id: ChatId) -> bool {
        match self {
            Self::Go => false,
            Self::Wait(chats) => {
                chats.push(chat_id);
                true
            }
        }
    }
}

pub struct ChatsState {
    /// See [`LaterOpens`].
    pub opens: LaterOpens,
    /// `getInstalledBackgrounds` answers, per theme; nothing until fetched.
    pub installed_backgrounds: InstalledBackgrounds,
    /// The account's default wallpaper per theme (`false` light, `true`
    /// dark), from `updateDefaultBackground` and `setDefaultBackground`.
    pub default_backgrounds: HashMap<bool, Background>,
    /// `chat.background` / `updateChatBackground`, by chat id.
    pub chat_backgrounds: HashMap<i64, ChatBackground>,
    /// `chat.theme` (emoji theme name) / `updateChatTheme`, by chat id.
    pub chat_theme_names: HashMap<i64, String>,
    /// `chat.theme` when it is a gift theme: its settings, by chat id.
    pub chat_gift_themes: HashMap<i64, EmojiChatTheme>,
    /// `updateEmojiChatThemes`: the themes a private chat can pick.
    pub emoji_chat_themes: Vec<EmojiChatTheme>,
    /// The link preview's `searchBackground` ([`BackgroundSearch`]).
    pub background_search: BackgroundSearch,
    /// Answers of the requests the wallpaper preview waits for
    /// (`setDefaultBackground`, `getBackgroundUrl`), each under the
    /// request that asked. The preview takes its own and drops the rest.
    pub background_answers: Answers<BackgroundOutcome>,
    /// The last wallpaper request that failed, drawn on the Appearance
    /// page until a wallpaper change succeeds, the list is asked again, a
    /// preview opens or the gallery is left (`clear_background_error`).
    pub background_error: Option<String>,
    /// `updateChatOnlineMemberCount`, keyed by chat id.
    pub chat_online_counts: HashMap<i64, i32>,
    /// Slice CL1: the errors of refused chat-list actions, oldest first, so
    /// two that fail before the UI drains them are both shown
    /// (`toggleChatIsPinned`, `toggleChatIsMarkedAsUnread`,
    /// `deleteChatHistory`). The UI drains it into the status note so a
    /// refused action never looks like it worked.
    pub chat_action_error: crate::state::Notes,
    /// Answers of the Appearance box's requests (name, profile, status
    /// and emoji pack), under the request that asked.
    pub appearance_answers: Answers<()>,
    /// Slice CL3: one-shot `reportChat` outcome (`reportChatResultOk`
    /// vs option/text/messages required). The UI drains it into the
    /// status note next to `chat_action_error`.
    pub report_chat_outcome: Option<String>,
    /// `chat.message_sender_id` / `updateChatMessageSender`: the "send as"
    /// identity selected per chat (absent when the user cannot change it).
    pub chat_message_sender: HashMap<i64, MessageSender>,
    /// `getChatAvailableMessageSenders` per chat: asked, answered or failed
    /// (the picker shows a spinner, the list or a Retry).
    pub send_as_options: HashMap<i64, crate::state::fetch::Fetch<Vec<AvailableMessageSender>>>,
    /// Batch 8: `chat.action_bar` / `updateChatActionBar` per chat — the
    /// Add contact / Block / Report spam / Share phone strip.
    pub chat_action_bars: HashMap<i64, ChatActionBar>,
    /// `markChatAsNotSpam` requests out, each with the chat it is for: the
    /// auto-spam bar's "Not spam" is off while its chat has one, and a
    /// second press sends nothing. Settled in `Session::settle_held`.
    pub not_spam_asks: crate::state::held::Holds<ChatId>,
    /// `chat.business_bot_manage_bar` / `updateChatBusinessBotManageBar`.
    pub business_bot_bars: HashMap<i64, crate::business_bot_bar::BusinessBotManageBar>,
    /// Chats whose content is protected (`chat.has_protected_content`,
    /// schema 1.8.67 line 3598): no saving, forwarding or copying.
    pub protected_chats: HashSet<i64>,
    /// Chats with scheduled messages (`chat.has_scheduled_messages`,
    /// `updateChatHasScheduledMessages`); drives the composer's
    /// scheduled-messages button.
    pub scheduled_chats: HashSet<i64>,
    /// Name color and reply emoji of chats that have one
    /// (`chat.accent_color_id`, `updateChatAccentColors`).
    pub chat_accents: HashMap<i64, ChatAccent>,
    /// Profile color, profile icon and emoji status of channels and groups
    /// (`chat.profile_accent_color_id`, `chat.emoji_status`).
    pub chat_looks: HashMap<i64, crate::telegram::envelope::ChatProfileLook>,
    /// Slice A12: accent palette from `updateProfileAccentColors`
    /// (schema 1.8.67, line 10964) — full `profileAccentColor` entries
    /// for swatch rendering.
    pub profile_accent_colors: Vec<ProfileAccentColor>,
    /// Name-color palette from `updateAccentColors` (sender names).
    pub name_accent_colors: Vec<crate::telegram::NameAccentColor>,
    /// Ids `setAccentColor` accepts, in server order (`updateAccentColors`):
    /// the name-color editor swatches. Empty until the update arrives.
    pub available_name_accent_ids: Vec<i32>,
    /// Slice A12: ids `setProfileAccentColor` accepts, in server order —
    /// the edit-profile accent picker rows.
    pub available_accent_color_ids: Vec<i32>,
    /// B7: `chat.available_reactions` / `updateChatAvailableReactions`,
    /// keyed by chat id.
    pub chat_available_reactions: HashMap<i64, crate::telegram::envelope::ChatAvailableReactions>,
    /// B7: finished basic group upgrades, `(old chat id, new chat id)`.
    pub chat_upgrades: Vec<(i64, i64)>,
    /// `parity:platform-deep-links`: the single active deep-link flow
    /// (launch link → `getDeepLinkInfo` → follow-up → open chat).
    /// The stage and the origin (who asked, from which window) are one
    /// value ([`DeepLinkFlow`]); the UI takes each terminal step once
    /// ([`Self::take_deep_link_step`]).
    pub deep_link: Option<DeepLinkFlow>,
}

impl ChatsState {
    pub(crate) fn new() -> Self {
        Self {
            opens: LaterOpens::default(),
            installed_backgrounds: InstalledBackgrounds::default(),
            default_backgrounds: HashMap::new(),
            chat_backgrounds: HashMap::new(),
            chat_theme_names: HashMap::new(),
            chat_gift_themes: HashMap::new(),
            emoji_chat_themes: Vec::new(),
            background_search: BackgroundSearch::Idle,
            background_answers: Answers::default(),
            background_error: None,
            chat_online_counts: HashMap::new(),
            chat_action_error: Default::default(),
            appearance_answers: Answers::default(),
            report_chat_outcome: None,
            chat_message_sender: HashMap::new(),
            send_as_options: HashMap::new(),
            chat_action_bars: HashMap::new(),
            not_spam_asks: Default::default(),
            business_bot_bars: HashMap::new(),
            protected_chats: HashSet::new(),
            scheduled_chats: HashSet::new(),
            chat_accents: HashMap::new(),
            chat_looks: HashMap::new(),
            profile_accent_colors: Vec::new(),
            name_accent_colors: Vec::new(),
            available_name_accent_ids: Vec::new(),
            available_accent_color_ids: Vec::new(),
            chat_available_reactions: HashMap::new(),
            chat_upgrades: Vec::new(),
            deep_link: None,
        }
    }

    /// The account leaves the screen: the link flow it was running ends
    /// with it, as the queued link does. Its answers then find no flow and
    /// are dropped, so switching back never reopens a Join box or a chat
    /// by itself (tdesktop ties the flow to the session's window).
    pub fn end_deep_link_flow(&mut self) {
        self.deep_link = None;
    }

    /// The flow's step the UI acts on now. A request in flight is left in
    /// place (`None`); an invite preview waiting for the user's answer is
    /// copied and stays; any other terminal stage is taken, so it is
    /// consumed once.
    pub fn take_deep_link_step(&mut self) -> Option<DeepLinkFlow> {
        match self.deep_link_stage()? {
            DeepLinkState::ResolvingInfo { .. } | DeepLinkState::ResolvingChat { .. } => None,
            DeepLinkState::InvitePreview { .. } => self.deep_link.clone(),
            _ => self.deep_link.take(),
        }
    }

    /// The user closed the invite box of the preview `request` answered,
    /// unanswered: the flow ends when it is still that preview.
    pub fn cancel_deep_link_invite(&mut self, request: RequestId) {
        if matches!(
            self.deep_link_stage(),
            Some(DeepLinkState::InvitePreview { request: shown, .. }) if *shown == request
        ) {
            self.deep_link = None;
        }
    }

    /// The stage of the flow in progress.
    pub fn deep_link_stage(&self) -> Option<&DeepLinkState> {
        self.deep_link.as_ref().map(|flow| &flow.stage)
    }

    /// The link text the flow's `getInternalLinkType` lookup resolves, while
    /// it is in flight; empty otherwise.
    pub fn deep_link_original(&self) -> &str {
        match self.deep_link_stage() {
            Some(DeepLinkState::ResolvingInfo { original, .. }) => original,
            _ => "",
        }
    }

    /// The flow moves to `stage`, keeping who started it. With no flow in
    /// progress it starts one from the user.
    pub fn enter_deep_link_stage(&mut self, stage: DeepLinkState) {
        let (from_agent, from_outside, window) = self
            .deep_link
            .as_ref()
            .map_or((false, false, None), |flow| {
                (flow.from_agent, flow.from_outside, flow.window)
            });
        self.deep_link = Some(DeepLinkFlow {
            stage,
            from_agent,
            from_outside,
            window,
        });
    }

    /// Marks whether the flow in progress came from outside the application.
    pub fn set_deep_link_outside(&mut self, from_outside: bool) {
        if let Some(flow) = self.deep_link.as_mut() {
            flow.from_outside = from_outside;
        }
    }

    /// The flow in progress was asked from `window` (`None`: the main
    /// window). Nothing happens with no flow.
    pub fn set_deep_link_window(&mut self, window: Option<crate::ids::ChatId>) {
        if let Some(flow) = self.deep_link.as_mut() {
            flow.window = window;
        }
    }

    /// A flow `from_agent` starts at `stage` (a new flow, whoever started
    /// the last one).
    pub fn start_deep_link(&mut self, stage: DeepLinkState, from_agent: bool) {
        self.deep_link = Some(DeepLinkFlow {
            stage,
            from_agent,
            from_outside: false,
            window: None,
        });
    }
}
