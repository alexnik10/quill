//! Request purposes for users, contacts, profiles and secret chats.
use crate::state::request_purpose::flat_purposes;

/// In-flight requests for users, contacts, profiles and secret chats; wrapped as
/// [`RequestPurpose::Users`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsersPurpose {
    /// Media counts: one `getChatMessageCounts` whose answer's `counts`
    /// land under the count keys `first`, `first + 1`, ... (keys 0-6 are
    /// `MEDIA_COUNT_FILTERS`, 7 and on `EXTRA_COUNT_FILTERS`).
    GetChatMessageCounts { first: u8 },
    /// `openChatSimilarChat` (TDLib 1.8.68, schema line 12016): a channel
    /// was opened from the similar-channels strip. Response is `ok`.
    OpenChatSimilarChat,
    /// `getMe`. Response is `user`; only the id is kept.
    GetMe,
    /// `getUserFullInfo` for a bot user. Response is `userFullInfo`; the
    /// user id is resolved from the request's chat (`ChatKind::Private`).
    GetUserFullInfo,
    /// Phase 6: `getContacts`. Response is `users`; the user ids land in
    /// `Session::contacts`, the user objects via `updateUser`.
    GetContacts,
    /// Phase 6: `addContact`. Response is `ok`; the contact row refreshes
    /// via `updateUser` (and the contacts list is invalidated for refetch).
    AddContact,
    /// A5: `setName` (schema 1.8.67, line 14823). Response is `ok`; the
    /// new name arrives via `updateUser`.
    SetName,
    /// A5: `setBio` (schema 1.8.67, line 14826). Response is `ok`; the
    /// new bio arrives via `updateUserFullInfo`.
    SetBio,
    /// A5: `setUsername` (schema 1.8.67, line 14830). Response is `ok`;
    /// the new usernames arrive via `updateUser`.
    SetUsername,
    /// A5: `checkChatUsername` with the private chat with self (schema
    /// 1.8.67, line 11677) — the documented availability check for the
    /// current user's own username (TGX `EditUsernameController` sends it
    /// with `tdlib.selfChatId()`). Response is `checkChatUsernameResult*`.
    CheckUsername,
    /// A5: `reorderActiveUsernames` (schema 1.8.67, line 14838).
    /// Response is `ok`; the new order arrives via `updateUser`.
    ReorderActiveUsernames,
    /// A5: `toggleUsernameIsActive` (schema 1.8.67, line 14835).
    /// Response is `ok`; the new lists arrive via `updateUser`.
    ToggleUsernameIsActive,
    /// A5: `setProfilePhoto` (schema 1.8.67, line 14803). Response is
    /// `ok`; the new photo arrives via `updateUserFullInfo`.
    SetProfilePhoto,
    /// A5: `deleteProfilePhoto` (schema 1.8.67, line 14806). Response is
    /// `ok`; the removal arrives via `updateUserFullInfo`.
    DeleteProfilePhoto,
    /// Slice A12: `setProfileAccentColor` (schema 1.8.67, line 14820).
    /// Response is `ok`; the new color arrives via `updateUser` on our
    /// own user (`profile_accent_color_id`).
    SetProfileAccentColor,
    /// `setAccentColor` (schema 1.8.68, line 15205). Response is `ok`; the
    /// new name color arrives via `updateUser` on our own user.
    SetAccentColor,
    /// `setUpgradedGiftColors` (schema 1.8.68, line 15209). Response is
    /// `ok`; the colors arrive via `updateUser` on our own user.
    SetUpgradedGiftColors,
    /// `getDefaultBackgroundCustomEmojiStickers` (schema 1.8.68, line
    /// 15154). Response is `stickers`: the reply and profile icon choices.
    GetBackgroundEmojiIcons,
    /// `getDefaultProfilePhotoCustomEmojiStickers` (schema 1.8.68, line
    /// 15151). Response is `stickers`: the emoji avatar builder's choices.
    GetProfilePhotoEmojiIcons,
    /// `getDefaultChatPhotoCustomEmojiStickers` (schema line 15802).
    /// Response is `stickers`: the builder's choices for a group or channel.
    GetChatPhotoEmojiIcons,
    /// Slice A6: `removeContacts`. Response is `ok`; the contacts list is
    /// invalidated for refetch (same as `AddContact`).
    RemoveContact,
    /// Slice A6: `importContacts`. Response is `importedContacts`; the
    /// contacts list is invalidated for refetch.
    ImportContacts,
    /// Slice A6: `clearImportedContacts`. Response is `ok`; the contacts
    /// list is invalidated for refetch.
    ClearImportedContacts,
    /// The New Contact box (tdesktop `AddContactBox` with no user):
    /// `importContacts` with one contact. Response is `importedContacts`;
    /// the outcome lands in `UsersState::new_contact`.
    AddContactByPhone,
    /// Batch 8: `sharePhoneNumber` (the bar's "Share my phone number").
    /// Response is `ok`; TDLib then clears the bar.
    SharePhoneNumber,
    /// Slice CL3: `setMessageSenderBlockList` (schema 1.8.67, line
    /// 14492). Response is `ok`; the new state arrives via
    /// `updateChatBlockList`. Slice A6: carries the requested `block`
    /// value so the `ok` arm can update the cached
    /// `UserFullInfoData.blocked` authoritatively (the `ok` response
    /// itself carries no state).
    SetMessageSenderBlockList { block: bool },
    /// `blockMessageSenderFromReplies` (the Replies chat's "Block" box).
    /// Response is `ok`.
    BlockSenderFromReplies,
    /// B10: `setBirthdate` (schema 1.8.67, line 14841). Response is
    /// `ok`; the new value arrives via `updateUserFullInfo`.
    SetBirthdate,
    /// `suggestUserBirthdate` (schema 1.8.67, line 16651). Response is `ok`.
    SuggestUserBirthdate,
    /// `setMainProfileTab` (schema 1.8.68, line 15238). Response is `ok`;
    /// the new value arrives via `updateUserFullInfo`.
    SetMainProfileTab,
    /// B10: `setPersonalChat` (line 14847). Response is `ok`.
    SetPersonalChat,
    /// B10: `setUserNote` (line 14553). Response is `ok`.
    SetUserNote,
    /// `setUserPersonalProfilePhoto` / `suggestUserProfilePhoto`
    /// (lines 14942, 14952). Response is `ok`; pending `user_id`.
    SetUserPersonalPhoto,
    /// `reportChatPhoto` (line 16107). Response is `ok`.
    ReportChatPhoto,
    /// B10: `getUserProfilePhotos` (line 14591) for the profile photo
    /// gallery; pending `user_id`. Response is `chatPhotos`.
    GetUserProfilePhotos,
    /// `searchChatMessages` with `searchMessagesFilterChatPhoto`: a page
    /// of a group or channel's photo history; pending `chat_id`. Response
    /// is `foundChatMessages`.
    GetChatPhotoHistory,
    /// Phase B1: `createNewSecretChat`. Response is `chat` (the new
    /// secret chat); the canonical state arrives as `updateNewChat` /
    /// `updateSecretChat`.
    CreateNewSecretChat,
    /// Phase B1: `getSecretChat`. Response is `secretChat`; resolves the
    /// initial state of a secret chat whose `updateSecretChat` was never
    /// seen (e.g. loaded from the local DB). Correlated via
    /// `PendingRequest::secret_chat_id`.
    GetSecretChat,
    /// Phase B1: `closeSecretChat`. Response is `ok`; the state change to
    /// `secretChatStateClosed` arrives as `updateSecretChat`.
    CloseSecretChat,
    /// `getProfileShareThemeBackdrops` (TDLib 1.8.69): the QR box's
    /// colors. Response is `profileShareThemeBackdrops`.
    GetProfileShareThemeBackdrops,
    /// `getUserLink` for the QR box: the contact link (`free` is `None`)
    /// or a free-message code. Response is `userLink`.
    GetUserLink {
        free: Option<crate::peer_qr::free::FreeRequest>,
    },
    /// The QR box's gifts panel: `getReceivedGifts` for the upgraded
    /// gifts the box's peer owns. The list's stage holds the request it
    /// waits for; `first` is the first page. Response is `receivedGifts`.
    GetShareThemeGifts { first: bool },
    /// `setProfileShareTheme` (TDLib 1.8.69), kept by request in
    /// `PeerQrData::saves`. Response is `ok`.
    SetProfileShareTheme,
}

flat_purposes!(Users(UsersPurpose) {
    OpenChatSimilarChat,
    GetMe,
    GetUserFullInfo,
    GetContacts,
    AddContact,
    SetName,
    SetBio,
    SetUsername,
    CheckUsername,
    ReorderActiveUsernames,
    ToggleUsernameIsActive,
    SetProfilePhoto,
    DeleteProfilePhoto,
    SetProfileAccentColor,
    SetAccentColor,
    SetUpgradedGiftColors,
    GetBackgroundEmojiIcons,
    GetProfilePhotoEmojiIcons,
    GetChatPhotoEmojiIcons,
    RemoveContact,
    ImportContacts,
    ClearImportedContacts,
    AddContactByPhone,
    SharePhoneNumber,
    BlockSenderFromReplies,
    SetBirthdate,
    SuggestUserBirthdate,
    SetMainProfileTab,
    SetPersonalChat,
    SetUserNote,
    SetUserPersonalPhoto,
    ReportChatPhoto,
    GetUserProfilePhotos,
    GetChatPhotoHistory,
    CreateNewSecretChat,
    GetSecretChat,
    CloseSecretChat,
    GetProfileShareThemeBackdrops,
});
