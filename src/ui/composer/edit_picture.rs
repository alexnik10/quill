//! Reading the file that replaces an edited message's media, in the
//! background: a video is probed, and a picture goes through what the
//! ordinary send does to one (`check_photo`, then the photo size limit).
//! A Save whose edit bar went away while that ran is finished from here.

use super::*;
use crate::ui::send_box_media_check::{MediaCheck, check_photo};
use crate::ui::status_note::StatusNote;
use quill::composer::{
    EditMediaKind, EditMediaReplacement, FormattedText, RenderJob, RenderToken, ReplacementProbe,
};
use quill::ids::AccountKey;
use quill::lang::{keys, tr};
use quill::scratch::{TempFile, UnsentFile};
use quill::telegram::envelope::AuthorizationState;
use std::path::Path;

/// What the read of a replacement file found. A file it made is removed if
/// nobody takes the answer.
#[derive(Debug)]
pub(in crate::ui) enum Read {
    /// The probe, the first frame for the preview and the picture that goes
    /// out with the video.
    Video(
        Result<quill::video::VideoProbe, String>,
        Option<TempFile>,
        Option<quill::video::VideoNoteThumbnail>,
    ),
    /// The picture goes out as it is.
    Picture,
    /// It goes out as this copy.
    Converted(TempFile),
    /// A picture Telegram takes only as a file (too narrow, too large).
    FileOnly,
    Unreadable,
}

/// The save of an edit whose bar went away while its file was read. It
/// belongs to the app, so a chat change or a closed window keeps it.
pub(crate) struct ParkedSave {
    edit: ComposerEdit,
    text: FormattedText,
    state: Parked,
}

enum Parked {
    /// Its bar just went; frame upkeep starts the read.
    Left,
    Reading(#[allow(dead_code)] Task<()>),
}

/// The files made for `edit`'s replacement are TDLib's to read now.
pub(super) fn mark_files_sent(edit: &ComposerEdit) {
    if let Some(copy) = edit
        .media_edit
        .replacement
        .as_ref()
        .and_then(|rep| rep.converted.as_ref())
    {
        copy.mark_sent();
    }
}

fn read_file(path: &Path, kind: EditMediaKind, hd: bool) -> Read {
    if kind != EditMediaKind::Video {
        return read_picture(path, hd);
    }
    let frame = crate::ui::send_card::read_preview(path).frame;
    Read::Video(
        quill::video::probe_local_video(path),
        frame.map(|frame| TempFile::new(frame.path)),
        quill::video::write_video_thumbnail(path, 0),
    )
}

fn read_picture(path: &Path, hd: bool) -> Read {
    let converted = match check_photo(path) {
        MediaCheck::AsIs => None,
        MediaCheck::Jpeg(jpeg) => Some(jpeg),
        MediaCheck::FileOnly => {
            return if crate::ui::image_decode::dimensions(path).is_some() {
                Read::FileOnly
            } else {
                Read::Unreadable
            };
        }
    };
    let source = converted.as_ref().map_or(path, TempFile::path);
    // The stored "HD" choice holds for a replacement too (tdesktop
    // `EditCaptionBox` starts from `sendLargePhotos`).
    let Ok(scaled) = quill::composer::scaled_photo_for_send(source, hd) else {
        return Read::Unreadable;
    };
    match converted {
        _ if scaled != source => Read::Converted(TempFile::new(scaled)),
        Some(jpeg) => Read::Converted(jpeg),
        None => Read::Picture,
    }
}

/// Put what `token`'s read found on `replacement`, or say why the file can't
/// replace the media.
fn apply_read(
    replacement: &mut EditMediaReplacement,
    in_album: bool,
    token: &RenderToken,
    read: Read,
) -> Result<(), String> {
    match read {
        Read::Video(Ok(probe), frame, thumbnail) => {
            replacement.thumbnail = thumbnail;
            replacement.preview = frame.map(|file| UnsentFile::new(file.claim()));
            replacement.probe = ReplacementProbe::Ready(probe);
        }
        Read::Video(Err(reason), _, _) => return Err(reason),
        Read::Picture => {
            replacement.probe = ReplacementProbe::Picture(replacement.path.clone());
        }
        Read::Converted(file) => {
            let file = file.claim();
            replacement.converted = Some(UnsentFile::new(file.clone()));
            replacement.probe = ReplacementProbe::Picture(file);
        }
        Read::FileOnly if in_album => {
            return Err(quill::composer::EDIT_MEDIA_ALBUM_ERROR.to_string());
        }
        Read::FileOnly => {
            replacement.kind = EditMediaKind::Document;
            replacement.probe = ReplacementProbe::NotNeeded;
        }
        Read::Unreadable => return Err(quill::composer::EDIT_MEDIA_INVALID_FILE.to_string()),
    }
    replacement.read_by = Some(token.clone());
    Ok(())
}

impl QuillApp {
    /// Read the staged replacement when it is `Staged`. The answer is applied
    /// only while the replacement still waits for this read, and a read that
    /// fails drops the replacement with the reason, so Save never waits for
    /// good.
    pub(in crate::ui) fn probe_edit_replacement(&mut self, cx: &mut Context<Self>) {
        let Some((path, kind)) = self
            .chat_ui
            .pending_edit()
            .and_then(|edit| edit.media_edit.replacement.as_ref())
            .filter(|rep| matches!(rep.probe, ReplacementProbe::Staged))
            .map(|rep| (rep.path.clone(), rep.kind))
        else {
            return;
        };
        let hd = self.chat_prefs.send_large_photos;
        let worker = cx.background_executor().spawn({
            let path = path.clone();
            async move { read_file(&path, kind, hd) }
        });
        let token = RenderToken::new();
        let task = self.spawn_scoped(cx, {
            let token = token.clone();
            async move |this, cx| {
                let read = worker.await;
                let _ = this.update(cx, |this, cx| {
                    this.finish_edit_replacement_read(&path, &token, read, cx)
                });
            }
        });
        if let Some(replacement) = self
            .chat_ui
            .pending_edit_mut()
            .and_then(|edit| edit.media_edit.replacement.as_mut())
        {
            replacement.probe = ReplacementProbe::Probing {
                job: RenderJob::new(token, task),
            };
        }
    }

    pub(in crate::ui) fn finish_edit_replacement_read(
        &mut self,
        path: &Path,
        token: &RenderToken,
        read: Read,
        cx: &mut Context<Self>,
    ) {
        // While a save is on its way, the file it carries is what a refused
        // one gives way to.
        let sent = self
            .chat_ui
            .sent_edit()
            .map(|sent| sent.media_edit.replacement.clone());
        let Some(edit) = self.chat_ui.pending_edit_mut() else {
            return;
        };
        let in_album = edit.media_edit.in_album;
        let Some(replacement) = edit
            .media_edit
            .replacement
            .as_mut()
            .filter(|rep| rep.path == path && rep.probe.waits_for(token))
        else {
            return;
        };
        if let Err(reason) = apply_read(replacement, in_album, token, read) {
            edit.media_edit.replacement = sent.flatten();
            // A Save that waited for this file is not sent without it.
            self.chat_ui.stop_waiting_to_save();
            self.set_note(StatusNote::error(reason));
        }
        cx.notify();
    }

    /// Whether an upload for `edit`'s message is out or about to go.
    pub(in crate::ui) fn media_save_running(&self, edit: &ComposerEdit) -> bool {
        let Some(session) = self.session() else {
            return false;
        };
        session
            .requests
            .media_edit_pending(edit.chat_id, edit.message_id)
            || self
                .composer_sends
                .parked(&session.account)
                .iter()
                .any(|parked| {
                    parked.edit.chat_id == edit.chat_id && parked.edit.message_id == edit.message_id
                })
    }

    /// Keep a waiting Save whose edit bar is going away.
    pub(in crate::ui) fn park_save(&mut self, edit: ComposerEdit, text: FormattedText) {
        let Some(account) = self.session().map(|session| session.account.clone()) else {
            return;
        };
        self.composer_sends.parked_mut(&account).push(ParkedSave {
            edit,
            text,
            state: Parked::Left,
        });
    }

    /// The client of `account`, on screen or in the background.
    pub(in crate::ui) fn client_of(
        &mut self,
        account: &AccountKey,
    ) -> Option<&mut quill::connect::LiveConnect> {
        if self
            .live
            .as_ref()
            .is_some_and(|live| live.driver.session.account == *account)
        {
            return self.live.as_mut();
        }
        self.background.live_of(account)
    }

    /// Frame upkeep: read the file of each Save just left behind, whichever
    /// account it was asked on.
    pub(in crate::ui) fn start_parked_saves(&mut self, cx: &mut Context<Self>) {
        for account in self.composer_sends.accounts_with_parked() {
            // Its client is needed to send; a save waits for one.
            let ready = self
                .client_of(&account)
                .is_some_and(|live| matches!(live.driver.session.auth, AuthorizationState::Ready));
            if !ready {
                continue;
            }
            while let Some((index, path, kind)) = self
                .composer_sends
                .parked(&account)
                .iter()
                .enumerate()
                .find_map(|(index, parked)| {
                    let rep = parked.edit.media_edit.replacement.as_ref()?;
                    matches!(parked.state, Parked::Left)
                        .then(|| (index, rep.path.clone(), rep.kind))
                })
            {
                self.start_parked_save(&account, index, path, kind, cx);
            }
        }
    }

    fn start_parked_save(
        &mut self,
        account: &AccountKey,
        index: usize,
        path: std::path::PathBuf,
        kind: EditMediaKind,
        cx: &mut Context<Self>,
    ) {
        let hd = self.chat_prefs.send_large_photos;
        let worker = cx
            .background_executor()
            .spawn(async move { read_file(&path, kind, hd) });
        let token = RenderToken::new();
        let name = token.clone();
        let asked = account.clone();
        // screen-scope: the save outlives the window and the account screen
        // it was asked on; the client is picked by account when it lands.
        let task = Self::spawn_app(cx, async move |this, cx| {
            let read = worker.await;
            let _ = this.update(cx, |this, cx| {
                this.send_parked_save(&asked, &name, read, cx)
            });
        });
        if let Some(parked) = self.composer_sends.parked_mut(account).get_mut(index) {
            // The old read's token goes; this one names the save.
            if let Some(rep) = parked.edit.media_edit.replacement.as_mut() {
                rep.read_by = Some(token);
                rep.probe = ReplacementProbe::Staged;
            }
            parked.state = Parked::Reading(task);
        }
    }

    /// The file of a parked save was read: send it through its account's
    /// client, or say why not, to that account.
    fn send_parked_save(
        &mut self,
        account: &AccountKey,
        name: &RenderToken,
        read: Read,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self
            .composer_sends
            .parked(account)
            .iter()
            .position(|parked| {
                parked
                    .edit
                    .media_edit
                    .replacement
                    .as_ref()
                    .is_some_and(|rep| rep.read_by.as_ref() == Some(name))
            })
        else {
            return;
        };
        if self.client_of(account).is_none() {
            // No client just now: it is read and sent when there is one.
            if let Some(parked) = self.composer_sends.parked_mut(account).get_mut(index) {
                parked.state = Parked::Left;
            }
            return;
        }
        let mut parked = self.composer_sends.parked_mut(account).remove(index);
        let in_album = parked.edit.media_edit.in_album;
        let applied = match parked.edit.media_edit.replacement.as_mut() {
            Some(rep) => apply_read(rep, in_album, name, read),
            None => return,
        };
        let on_screen = self
            .live
            .as_ref()
            .is_some_and(|live| live.driver.session.account == *account);
        let Some(live) = self.client_of(account) else {
            return;
        };
        let failed = || tr(keys::Q_CHAT_COULD_NOT_EDIT_MESSAGE).to_string();
        let sent = applied.and_then(|()| {
            // Another save of this message started meanwhile: a second
            // upload would cancel it.
            if live
                .driver
                .session
                .requests
                .media_edit_pending(parked.edit.chat_id, parked.edit.message_id)
            {
                return Err(format!("{}: {}", failed(), tr(keys::Q_CHAT_SAVING_EDIT)));
            }
            live.driver
                .edit_snapshot(&parked.edit, &parked.text)
                .map_err(|_| failed())
        });
        match sent {
            // No bar waits: a refusal is said by the session.
            Ok(_) => mark_files_sent(&parked.edit),
            Err(reason) if on_screen => self.set_note(StatusNote::error(reason)),
            // It waits in its own account's notes until that one is shown.
            Err(reason) => live.driver.session.messages.save_failed_note.push(reason),
        }
        cx.notify();
    }

    /// The chip's small picture of what will replace the media: the photo or
    /// GIF itself, a video's cover or first frame. A file without a picture
    /// keeps the paperclip.
    pub(in crate::ui) fn edit_replacement_preview(
        &self,
        replacement: &EditMediaReplacement,
    ) -> Option<AnyElement> {
        let file = replacement.sent_file();
        let picture = match replacement.kind {
            EditMediaKind::Video => replacement
                .cover
                .as_deref()
                .or(replacement.preview.as_ref().map(UnsentFile::path))?,
            EditMediaKind::Photo if matches!(replacement.probe, ReplacementProbe::Picture(_)) => {
                file
            }
            EditMediaKind::Document
                if quill::composer::is_gif_path(file)
                    || quill::composer::direct_media_kind_for(file)
                        == Some(quill::composer::AttachmentKind::Photo) =>
            {
                file
            }
            EditMediaKind::Photo | EditMediaKind::Document | EditMediaKind::Audio => return None,
        };
        Some(
            img(picture.to_path_buf())
                .id("composer-edit-replacement-preview")
                .size(px(36.))
                .flex_none()
                .rounded(px(6.))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
        )
    }
}
