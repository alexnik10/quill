//! Files, downloads, the shared-media gallery, the media library and map thumbnails: the `media` domain's share of `Session`.
//! Added to by features in this domain only; `Session::new` builds it
//! with `new`.
use crate::state::*;

/// Where a song stands against the current user's saved music.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileAudioMark {
    /// `isProfileAudio` went out as `request`; only its answer settles the
    /// song (a local save or remove replaces the mark, so a late answer
    /// finds nothing to change).
    Checking {
        request: RequestId,
    },
    Saved,
    NotSaved,
}

pub struct MediaState {
    /// The emoji/sticker panel's set contents (`getStickerSet`, lazily).
    pub media_library: MediaLibrary,
    /// TDLib `file.id` → latest `file` / `localFile` snapshot.
    pub files: FileMap,
    /// The media edits whose file is going up.
    pub edit_uploads: crate::state::EditUploads,
    /// How the disk stands: a low or full one holds automatic downloads.
    pub disk: DiskPressure,
    /// Listed downloads the low disk paused, resumed when it is healthy, and
    /// the saved set of their messages (`DiskPauses`).
    pub disk_paused: DiskPauses,
    /// The search for downloads paused by the disk before this TDLib
    /// instance went out (once per session).
    pub disk_search: DiskSearch,
    /// Downloads that search found, waiting for their resume.
    pub disk_resume_due: Vec<i32>,
    /// What was asked to download and how each request ended; the status
    /// rows show is `downloads.status(id, &files)`.
    pub downloads: DownloadIntents,
    /// Documents to copy into the download folder once they finish.
    pub folder_saves: FolderSaves,
    /// `file.id` of the files of messages (`state::own_originals`).
    pub(crate) originals: HashMap<i32, crate::state::OriginalFile>,
    /// The account's media folders (`Session::set_media_folders`).
    pub(crate) folders: Vec<std::path::PathBuf>,
    /// Avatar file id → number of chats showing it (chat-list photos),
    /// kept where those ids are set.
    pub(crate) avatar_file_refs: HashMap<i32, u32>,
    /// Avatar downloads the driver has not looked at yet
    /// (`take_due_chat_list_photos`).
    pub(crate) avatar_due: AvatarDue,
    /// User avatars a view looked up and found missing
    /// (`Session::user_photo_path`), downloaded at the next poll tick
    /// (`take_avatar_claims`): users are many and most are never shown.
    pub(crate) avatar_claims: std::cell::RefCell<BTreeSet<i32>>,
    /// `@extra` → `file.id` until the download unsticks (survives `file@extra` consuming pending).
    pub(crate) download_extras: DownloadExtras,
    /// Slice media-shared-gallery: per-chat shared-media gallery state
    /// (Media / Files / Music / Links / Voice / GIFs tabs).
    pub shared_media: SharedMediaState,
    /// Static map tiles of location / venue messages.
    pub map_thumbs: MapThumbs,
    /// Message counts per `searchMessagesFilter*` (index into
    /// `MEDIA_COUNT_FILTERS`) for chats whose info panel was opened.
    /// Shared-media counts per chat (`TopicId::None`) and per topic of it.
    pub chat_media_counts: HashMap<(i64, crate::ids::TopicId), HashMap<u8, i32>>,
    /// Saved music per user (`getUserProfileAudios`), for the profile's
    /// music button and the Playlist page.
    pub playlists: HashMap<i64, Playlist>,
    /// Songs checked against the current user's saved music
    /// (`isProfileAudio`), by file id.
    pub profile_audio_ids: HashMap<i32, ProfileAudioMark>,
    /// Thumbnails of the Stories and Gifts grids waiting for a download.
    pub(crate) profile_thumbs_due: Vec<FileId>,
}

/// How much room the disk leaves for downloads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiskPressure {
    #[default]
    Healthy,
    /// Low: automatic downloads wait. `room` is what is left above the
    /// close floor, when the free space is known.
    Low { room: Option<u64> },
    /// Full: nothing more fits.
    Full,
}

impl DiskPressure {
    /// A low or full disk holds automatic downloads.
    pub fn holds_auto_downloads(self) -> bool {
        self != Self::Healthy
    }

    /// Room above the close floor while the disk is low; `None` otherwise.
    pub fn room(self) -> Option<u64> {
        match self {
            Self::Healthy => None,
            Self::Low { room } => room,
            Self::Full => Some(0),
        }
    }

    /// The disk is low or full with a known room.
    pub fn is_pressed(self) -> bool {
        self.room().is_some()
    }
}

/// The avatar downloads to look at: every avatar once (a new session or any
/// auth change: requests were invalidated and files may have been
/// cleared), or those whose owner or download state changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AvatarDue {
    Everything,
    Some(BTreeSet<i32>),
}

impl AvatarDue {
    pub(crate) fn insert(&mut self, id: i32) {
        if let Self::Some(set) = self {
            set.insert(id);
        }
    }

    pub(crate) fn extend(&mut self, ids: impl IntoIterator<Item = i32>) {
        if let Self::Some(set) = self {
            set.extend(ids);
        }
    }

    /// What is due, leaving nothing.
    pub(crate) fn take(&mut self) -> Self {
        std::mem::replace(self, Self::Some(BTreeSet::new()))
    }
}

/// The once-per-session search for downloads an earlier TDLib instance's
/// disk pause left. A failed search waits out a pause that doubles with each
/// failure, so a healthy reading does not send it again at the poll's pace
/// while TDLib keeps refusing it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DiskSearch {
    #[default]
    NotAsked,
    /// Out, as `request`. `keys` are the saved pauses it asks about: one
    /// saved after it went out is not part of its answer. `wait` is the
    /// pause of the failure this ask follows, so the next one doubles it.
    Asked {
        request: RequestId,
        keys: BTreeSet<(i64, i64)>,
        wait: Option<std::time::Duration>,
    },
    /// The last ask failed: none goes out before `until`.
    Failed {
        until: crate::clock::Instant,
        wait: std::time::Duration,
    },
    Done,
}

impl DiskSearch {
    /// A search may go out at `now`: never asked, or its pause is over.
    pub fn due(&self, now: crate::clock::Instant) -> bool {
        match self {
            Self::NotAsked => true,
            Self::Failed { until, .. } => now >= *until,
            Self::Asked { .. } | Self::Done => false,
        }
    }

    /// `request` failed at `now`: only the ask that is out acts.
    pub(crate) fn failed(&mut self, request: RequestId, now: crate::clock::Instant) {
        let Self::Asked {
            request: asked,
            wait,
            ..
        } = self
        else {
            return;
        };
        if *asked != request {
            return;
        }
        let (until, wait) = crate::state::next_retry(wait.map(|wait| (now, wait)), now);
        *self = Self::Failed { until, wait };
    }

    /// The pause of the last failure, to carry into the next ask.
    pub(crate) fn pause(&self) -> Option<std::time::Duration> {
        match self {
            Self::Failed { wait, .. } => Some(*wait),
            _ => None,
        }
    }
}

impl MediaState {
    pub(crate) fn new() -> Self {
        Self {
            media_library: MediaLibrary::default(),
            files: FileMap::default(),
            disk: DiskPressure::Healthy,
            disk_paused: DiskPauses::default(),
            disk_search: DiskSearch::NotAsked,
            disk_resume_due: Vec::new(),
            downloads: DownloadIntents::default(),
            folder_saves: FolderSaves::default(),
            originals: HashMap::new(),
            edit_uploads: Default::default(),
            folders: Vec::new(),
            avatar_file_refs: HashMap::new(),
            avatar_due: AvatarDue::Everything,
            avatar_claims: Default::default(),
            download_extras: DownloadExtras::default(),
            shared_media: SharedMediaState::default(),
            map_thumbs: MapThumbs::default(),
            chat_media_counts: HashMap::new(),
            playlists: HashMap::new(),
            profile_audio_ids: HashMap::new(),
            profile_thumbs_due: Vec::new(),
        }
    }
}
