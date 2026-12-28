//! The send box's media options (tdesktop `SendFilesBox`): "High quality"
//! for big photos, the price of paid media in channels (the "Paid Content"
//! box), a video's cover and "Edit Video" on its card.
//!
//! The choices live in `SendBoxUi` (`send_box_state.rs`) and ride the
//! snapshot as `MediaSendOptions`; covers and edits ride the attachment
//! (`AttachmentExtras`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::composer_sends::{SendOnce, SendSlot, TrayItem};
use super::send_box_state::PhotoSize;
use super::send_box_thumbnails::GIVE_UP_AFTER;
use super::send_card::Quality;
use super::shell::{DialogKind, QuillShell};
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::composer::{
    AttachmentKind, ComposerAttachment, MediaSendOptions, PriceInput, can_use_high_quality,
    cover_send_path, media_kind_for, paid_media_fits, parse_paid_price, session_allows_paid_media,
};
use quill::lang::{keys, tr, tr_with};
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

/// The "Paid Content" box (tdesktop `EditPriceBox`).
pub(super) struct PriceDialog {
    pub(super) input: Entity<InputState>,
    /// What the last Save found (`field->showError()`).
    pub(super) verdict: PriceVerdict,
    /// The chat the price is for: the one open when the box opened.
    pub(super) slot: SendSlot,
}

/// The verdict on the typed price. A refusal is about the text that was
/// refused: it shows only while the field still holds that text, so editing
/// the price clears it without anything resetting it by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum PriceVerdict {
    #[default]
    Typing,
    TooHigh {
        text: String,
    },
}

impl QuillApp {
    /// The Paid Content box shows "up to N Stars": the last Save refused the
    /// text the field holds now.
    pub(super) fn price_too_high(&self, cx: &App) -> bool {
        self.composer_ui
            .send_box
            .price
            .as_ref()
            .is_some_and(|dialog| {
                matches!(&dialog.verdict, PriceVerdict::TooHigh { text }
                if text.as_str() == dialog.input.read(cx).value().as_ref())
            })
    }

    /// The chat the tray sends to is a channel that takes paid media.
    fn open_chat_takes_paid_media(&self) -> bool {
        self.session().is_some_and(|session| {
            session
                .open_chat_id()
                .is_some_and(|chat| session_allows_paid_media(session, chat))
        })
    }

    /// The photos and videos in the tray can go out as paid media.
    pub(super) fn paid_media_available(&self) -> bool {
        self.open_chat_takes_paid_media()
            && paid_media_fits(
                self.pending_attachments(),
                self.composer_group_media_effective(),
            )
    }

    /// The dearest price the account may set (the TDLib option).
    fn paid_media_star_max(&self) -> i64 {
        self.session()
            .map_or(quill::composer::PAID_MEDIA_MAX_STARS, |session| {
                session.messages.paid_media_star_max
            })
    }

    /// The price in effect for the next send; 0 when paid media is not
    /// available for what is in the tray.
    pub(super) fn paid_stars_in_effect(&self) -> i64 {
        if self.paid_media_available() {
            self.pending_send().paid_stars
        } else {
            0
        }
    }

    /// "HD" for the open tray: its own choice, else the stored one.
    pub(super) fn tray_hd_photos(&self) -> bool {
        self.pending_send()
            .hd_photos
            .unwrap_or(self.chat_prefs.send_large_photos)
    }

    /// The box shows "HD" among its choices, and the photos are not going
    /// as files.
    pub(super) fn hd_on_offer(&self) -> bool {
        self.send_card_quality().is_some_and(|(current, offered)| {
            current != Quality::File && offered.contains(&Quality::Hd)
        })
    }

    /// A send is confirmed: what the box shows now is what goes, whatever
    /// another send stores while its files are prepared, and when the box
    /// offered "HD" it is the choice from now on (tdesktop
    /// `SendFilesBox::saveSendWaySettings`).
    pub(super) fn keep_send_quality(&mut self, once: SendOnce, cx: &mut Context<Self>) {
        if self.pending_attachments().is_empty()
            || ComposerAttachment::sends_as_files(self.pending_attachments())
        {
            return;
        }
        let hd = self.tray_hd_photos();
        self.update_pending_send(|send| send.hd_photos = Some(hd));
        if (once.offered_hd || self.hd_on_offer()) && self.chat_prefs.send_large_photos != hd {
            self.set_chat_prefs(cx, |prefs| prefs.send_large_photos = hd);
        }
    }

    /// Send-box choices for the snapshot of the next send.
    pub(super) fn composer_media_options(&self) -> MediaSendOptions {
        let as_files = ComposerAttachment::sends_as_files(self.pending_attachments());
        MediaSendOptions {
            hd_photos: self.tray_hd_photos() && !as_files,
            paid_stars: self.paid_stars_in_effect(),
        }
    }

    /// The file whose header says how large the tray picture is: the
    /// picture a photo goes out as (its JPEG when one was made), or a
    /// picture that goes as a file right now but could go as a photo.
    /// `None` for anything else.
    fn sized_picture(attachment: &ComposerAttachment) -> Option<&std::path::Path> {
        match attachment.kind {
            AttachmentKind::Photo => Some(attachment.photo_file()),
            AttachmentKind::Document
                if !attachment.extras.file_only()
                    && media_kind_for(&attachment.path) == Some(AttachmentKind::Photo) =>
            {
                Some(attachment.path.as_path())
            }
            _ => None,
        }
    }

    /// The size of the tray picture (`sized_picture`), read from the header
    /// off the UI thread; unknown until that read lands for that very file.
    pub(super) fn tray_photo_size(&self, attachment: &ComposerAttachment) -> Option<(u32, u32)> {
        let file = Self::sized_picture(attachment)?;
        self.composer_sends
            .reads
            .photo_sizes
            .done(&attachment.path)
            .filter(|read| read.file == file)
            .and_then(|read| read.size)
    }

    /// Read the header of every tray picture that has not been read (or was
    /// read as another file, before its JPEG was made), in the background. A header that cannot be read, or a read that never
    /// answers, ends as "unknown": the offer stays hidden, nothing waits.
    pub(super) fn check_tray_photo_sizes(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<(std::path::PathBuf, std::path::PathBuf)> = self
            .composer_sends
            .attachments()
            .filter_map(|attachment| {
                Self::sized_picture(attachment)
                    .map(|file| (attachment.path.clone(), file.to_path_buf()))
            })
            .filter(|(path, file)| {
                let reads = &self.composer_sends.reads.photo_sizes;
                !reads.is_reading(path) && reads.done(path).is_none_or(|read| read.file != *file)
            })
            .collect();
        for (path, file) in wanted {
            let reads = &mut self.composer_sends.reads;
            reads.photo_size_jobs = reads.photo_size_jobs.wrapping_add(1);
            let job = reads.photo_size_jobs;
            let path_key = path.clone();
            let read_file = file.clone();
            let worker =
                cx.background_spawn(async move { super::image_decode::dimensions(&read_file) });
            let timer = cx.background_executor().timer(GIVE_UP_AFTER);
            let (waited, waited_file) = (path.clone(), file.clone());
            let give_up = Self::spawn_app(cx, async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, cx| {
                    let unknown = PhotoSize {
                        file: waited_file,
                        size: None,
                    };
                    if this
                        .composer_sends
                        .reads
                        .photo_sizes
                        .finish(&waited, job, unknown)
                    {
                        cx.notify();
                    }
                });
            });
            let answer = Self::spawn_app(cx, async move |this, cx| {
                let size = worker.await;
                let _ = this.update(cx, |this, cx| {
                    if this.composer_sends.reads.photo_sizes.finish(
                        &path,
                        job,
                        PhotoSize { file, size },
                    ) {
                        cx.notify();
                    }
                });
            });
            // The stage owns both tasks: leaving it cancels the other.
            self.composer_sends
                .reads
                .photo_sizes
                .start(path_key, job, vec![give_up, answer]);
        }
    }

    /// tdesktop `hasSendLargePhotosOption`: a picture over 1280 px, whether
    /// it goes as a photo or as a file right now (the quality choices stay
    /// put when "File" is picked).
    pub(super) fn tray_has_large_photo(&self) -> bool {
        self.pending_attachments()
            .iter()
            .filter_map(|attachment| self.tray_photo_size(attachment))
            .any(|(width, height)| can_use_high_quality(width, height))
    }

    /// Read the sound track of the new tray videos in the background; a
    /// video without one becomes a GIF when it lands (tdesktop
    /// `modifications.gif = !hasAudio`). Sending waits for the reads. Also
    /// starts the thumbnails of pictures sent as files.
    pub(super) fn check_tray_videos(&mut self, cx: &mut Context<Self>) {
        // Every tray, not just the open one: a picker can answer into
        // another chat's tray.
        let paths: Vec<std::path::PathBuf> = self
            .composer_sends
            .attachments()
            .filter(|attachment| attachment.needs_sound_check())
            .map(|attachment| attachment.path.clone())
            .filter(|path| {
                let send_box = &self.composer_sends.reads;
                send_box.sound.is_unread(path)
            })
            .collect();
        for path in paths {
            let send_box = &mut self.composer_sends.reads;
            send_box.sound_jobs = send_box.sound_jobs.wrapping_add(1);
            let job = send_box.sound_jobs;
            let probed = path.clone();
            let worker =
                cx.background_spawn(async move { quill::composer::without_sound_track(&probed) });
            // The reads belong to the app, not to the window or account that
            // started them: a closed window or a switched account must not
            // drop the answer and leave the read running for good.
            let timer = cx.background_executor().timer(GIVE_UP_AFTER);
            let waited = path.clone();
            let give_up = Self::spawn_app(cx, async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, cx| {
                    // A probe that never answers must not hold Send: the
                    // video goes as it is, with its sound.
                    if this.composer_sends.reads.sound.finish(&waited, job, ()) {
                        cx.notify();
                    }
                });
            });
            let sound_key = path.clone();
            let answer = Self::spawn_app(cx, async move |this, cx| {
                let silent = worker.await;
                let _ = this.update(cx, |this, cx| {
                    let send_box = &mut this.composer_sends.reads;
                    // The batch may have been sent or cleared, or the read
                    // given up on, meanwhile.
                    if !send_box.sound.finish(&path, job, ()) {
                        return;
                    }
                    if silent {
                        for attachment in this
                            .composer_sends
                            .attachments_at_mut(&path)
                            .filter(|attachment| attachment.needs_sound_check())
                        {
                            attachment.extras.set_gif(true);
                        }
                    }
                    cx.notify();
                });
            });
            self.composer_sends
                .reads
                .sound
                .start(sound_key, job, vec![give_up, answer]);
        }
        self.prepare_tray_file_thumbnails(cx);
        self.check_tray_photo_sizes(cx);
        self.check_tray_media(cx);
        self.read_tray_video_previews(cx);
        self.read_tray_file_sizes(cx);
    }

    /// Videos in the open slot's tray are still being read (a probe for
    /// another chat's tray does not count).
    pub(super) fn tray_videos_checking(&self) -> bool {
        let checking = &self.composer_sends.reads.sound;
        self.pending_attachments()
            .iter()
            .any(|attachment| checking.is_reading(&attachment.path))
    }

    /// Whether the tray hides the spoiler button: paid media is blurred by
    /// Telegram itself (tdesktop `hasPrice()` turns spoilers off).
    pub(super) fn tray_paid_price_set(&self) -> bool {
        self.paid_stars_in_effect() > 0
    }

    /// "Edit Cover" on a tray video: choose an image (tdesktop
    /// `VideoCoverUploader::choose`). The picker answers later: the cover
    /// goes to this video in this chat, wherever the user is by then.
    pub(super) fn pick_attachment_cover(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.tray_item(index) else {
            return;
        };
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr(keys::Q_OPS_CHOOSE_VIDEO_COVER).into()),
        });
        self.spawn_screen(cx, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.first().cloned()
            {
                let _ = this.update(cx, |this, cx| this.set_attachment_cover(&item, &path, cx));
            }
        })
        .detach();
    }

    /// Stage a picked cover on the tray video `item`; nothing happens when
    /// that video has left its tray (sent, removed or replaced) meanwhile.
    pub(super) fn set_attachment_cover(
        &mut self,
        item: &TrayItem,
        path: &Path,
        cx: &mut Context<Self>,
    ) {
        let Some(cover) = cover_send_path(path) else {
            self.set_note(StatusNote::silent(quill::composer::EDIT_MEDIA_INVALID_FILE));
            cx.notify();
            return;
        };
        let name = cover
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image")
            .to_string();
        if self
            .composer_sends
            .update_item(item, |attachment| attachment.extras.cover = Some(cover))
            .is_none()
        {
            return;
        }
        self.set_note(StatusNote::silent(tr_with(
            keys::Q_OPS_COVER_WILL_BE_SENT_WITH,
            &[("unwrap_or", &name)],
        )));
        cx.notify();
    }

    pub(super) fn clear_attachment_cover(&mut self, index: usize, cx: &mut Context<Self>) {
        if self
            .update_pending_attachment(index, |attachment| attachment.extras.cover = None)
            .is_some()
        {
            self.set_note(StatusNote::silent(tr(keys::Q_OPS_COVER_CLEARED)));
            cx.notify();
        }
    }

    // The "Paid Content" box.

    pub(super) fn open_price_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = self.send_slot() else {
            return;
        };
        let stars = self.composer_sends.get(&slot).paid_stars;
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr(keys::Q_OPS_STARS_TO_UNLOCK))
                .submit_on_enter(false)
        });
        if stars > 0 {
            input.update(cx, |input, cx| {
                input.set_value(stars.to_string(), window, cx)
            });
        }
        self.composer_ui.send_box.price = Some(PriceDialog {
            input,
            verdict: PriceVerdict::Typing,
            slot,
        });
        cx.notify();
    }

    fn close_price_dialog(&mut self, cx: &mut Context<Self>) {
        self.composer_ui.send_box.price = None;
        cx.notify();
    }

    /// Save the typed price; keeps the box open with an error when the
    /// price is over the limit.
    pub(super) fn submit_price_dialog(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.composer_ui.send_box.price.as_mut() else {
            return true;
        };
        let text = dialog.input.read(cx).value().to_string();
        let max = self.paid_media_star_max();
        let Some(dialog) = self.composer_ui.send_box.price.as_mut() else {
            return true;
        };
        match parse_paid_price(&text, max) {
            PriceInput::TooHigh => {
                dialog.verdict = PriceVerdict::TooHigh { text };
                cx.notify();
                false
            }
            input => {
                let price = match input {
                    PriceInput::Price(price) => price,
                    _ => 0,
                };
                let slot = dialog.slot.clone();
                self.composer_ui.send_box.price = None;
                self.composer_sends
                    .update(&slot, |send| send.paid_stars = price);
                self.set_note(if price > 0 {
                    StatusNote::silent(tr_with(
                        keys::Q_OPS_THE_MEDIA_WILL_UNLOCK_FOR,
                        &[("price", &price.to_string())],
                    ))
                } else {
                    StatusNote::silent(tr(keys::Q_OPS_PAID_MEDIA_OFF))
                });
                cx.notify();
                true
            }
        }
    }

    pub(super) fn build_price_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::PaidPrice, |this, _, cx| {
                this.close_price_dialog(cx);
            });
        app.update(cx, |this, cx| {
            let Some(state) = this.composer_ui.send_box.price.as_ref() else {
                return dialog.on_close(on_close);
            };
            let muted = cx.theme().muted_foreground;
            let danger = cx.theme().danger;
            let body = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(tr(keys::Q_OPS_ENTER_UNLOCK_COST)),
                )
                .child(Input::new(&state.input).aria_label(tr(keys::Q_OPS_STARS_TO_UNLOCK_2)))
                .when(this.price_too_high(cx), |body| {
                    body.child(div().text_sm().text_color(danger).child(tr_with(
                        keys::Q_LEFTOVERS_PRICE_UP_TO_STARS,
                        &[("count", &(this.paid_media_star_max()).to_string())],
                    )))
                })
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(tr(keys::Q_OPS_PEOPLE_WILL_HAVE_TO_TRANSFER)),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("paid-price-cancel")
                                .label(tr(keys::CANCEL))
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_price_dialog(cx);
                                    this.close_kit_dialog_if_done(
                                        DialogKind::PaidPrice,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new("paid-price-save")
                                .label(tr(keys::SETTINGS_SAVE))
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if this.submit_price_dialog(cx) {
                                        this.close_kit_dialog_if_done(
                                            DialogKind::PaidPrice,
                                            window,
                                            cx,
                                        );
                                    }
                                })),
                        ),
                )
                .into_any_element();
            let body = Rc::new(Cell::new(Some(body)));
            dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(tr(keys::Q_OPS_PAID_CONTENT)))
                .content(crate::ui::shell::scrollable_dialog_content(
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    },
                ))
                .on_close(on_close)
        })
    }
}

crate::ui::shell::register_dialogs! {
    PaidPrice => DialogSpec::new(
        5441,
        |app| app.composer_ui.send_box.price.is_some(),
        QuillApp::build_price_dialog,
    )
    .per_window()
    .close(|app, _, cx| app.close_price_dialog(cx)),
}
