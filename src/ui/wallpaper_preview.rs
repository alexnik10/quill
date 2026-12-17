//! The wallpaper preview (tdesktop `boxes/background_preview_box.cpp`):
//! opened from the gallery, a `bg/` link or "From file…". It shows the
//! wallpaper behind two sample messages, offers Blur for photos and Share
//! (copy the `bg/` link, not for local files), and Apply sets it as the
//! account wallpaper for the current light or dark theme.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_look_ui::is_wallpaper_image;
use super::shell::{DialogKind, QuillShell};
use super::wallpaper::{Wallpaper, session_wallpaper};
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::RequestId;
use quill::lang::{keys, tr, tr_with};
use quill::state::BackgroundOutcome;
use quill::telegram::envelope::{Background, BackgroundType};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What is being previewed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PreviewSource {
    /// An installed wallpaper, by background id.
    Installed(i64),
    /// A `bg/` link; the `searchBackground` answer arrives in the session.
    Link(String),
    /// A local image from "From file…".
    File(PathBuf),
}

/// Where the preview stands. A request in the stage is answered under its
/// id, so an answer for a preview that was closed or reopened lands
/// nowhere. Cancel (or the owner going away) drops the stage, and a failure
/// leaves the box open with the reason and Share available again. Apply is
/// not a stage: like tdesktop's `applyForEveryone` it closes the box at
/// once, and its request is kept in `DialogUi::wallpaper_applies`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PreviewStage {
    Editing,
    /// `searchBackground` is out for a `bg/` link; the answer is the
    /// session's `background_search` for this request.
    Looking {
        request: RequestId,
    },
    /// `getBackgroundUrl` is out for Share.
    Sharing {
        request: RequestId,
    },
    /// The link was copied.
    Copied,
    /// Apply or Share was refused; the reason is under the preview.
    Failed(String),
}

/// The preview's pending choices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WallpaperPreview {
    pub source: PreviewSource,
    /// The Blur box, once the user touched it (`None` keeps the
    /// background's own setting).
    pub blur: Option<bool>,
    pub stage: PreviewStage,
}

/// The type Apply and Share send: the background's own, with Blur as
/// chosen for photos.
pub(super) fn chosen_type(kind: &BackgroundType, blur: Option<bool>) -> BackgroundType {
    match (kind, blur) {
        (BackgroundType::Wallpaper { moving, .. }, Some(blurred)) => BackgroundType::Wallpaper {
            blurred,
            moving: *moving,
        },
        _ => kind.clone(),
    }
}

/// Whether a background offers Blur (photos, not fills or patterns).
pub(super) fn offers_blur(kind: &BackgroundType) -> bool {
    matches!(kind, BackgroundType::Wallpaper { .. })
}

impl QuillApp {
    pub(super) fn open_wallpaper_preview(&mut self, source: PreviewSource, cx: &mut Context<Self>) {
        self.open_wallpaper_preview_at(source, PreviewStage::Editing, cx);
    }

    fn open_wallpaper_preview_at(
        &mut self,
        source: PreviewSource,
        stage: PreviewStage,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.wallpaper_session_mut() {
            session.chats_state.background_error = None;
        }
        self.dialogs.wallpaper_preview = Some(WallpaperPreview {
            source,
            blur: None,
            stage,
        });
        self.open_box(DialogKind::WallpaperPreview);
        cx.notify();
    }

    /// `bg/<name>` links: search the background and preview it.
    pub(super) fn open_background_link(&mut self, name: String, cx: &mut Context<Self>) {
        let mut stage = PreviewStage::Editing;
        if let Some(live) = self.live.as_mut() {
            live.driver.session.chats_state.background_error = None;
            match live.driver.search_background(&name) {
                Ok(request) => stage = PreviewStage::Looking { request },
                Err(_) => {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_MISC_COULD_NOT_OPEN_THE_WALLPAPER,
                    )));
                    return;
                }
            }
        }
        self.open_wallpaper_preview_at(PreviewSource::Link(name), stage, cx);
    }

    /// "From file…": pick an image and preview it.
    pub(super) fn choose_wallpaper_file(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr(keys::Q_MISC_CHOOSE_WALLPAPER).into()),
        });
        // The preview opens for the account on screen now, in the window
        // that chose the file.
        let from = self.asking_window().flatten();
        self.spawn_screen(cx, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    this.as_asked_by(from, |this| this.preview_wallpaper_file(path, cx));
                });
            }
        })
        .detach();
    }

    fn preview_wallpaper_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !is_wallpaper_image(&path) {
            self.set_note(StatusNote::silent(tr(keys::Q_MISC_CHOOSE_A_JPEG_PNG_OR)));
            cx.notify();
            return;
        }
        self.open_wallpaper_preview(PreviewSource::File(path), cx);
    }

    fn wallpaper_session_mut(&mut self) -> Option<&mut quill::state::Session> {
        match self.live.as_mut() {
            Some(live) => Some(&mut live.driver.session),
            None => self.demo_session.as_deref_mut(),
        }
    }

    /// The background behind an installed or link preview.
    fn previewed_background(&self, source: &PreviewSource) -> Option<Background> {
        let session = self.session()?;
        match source {
            PreviewSource::Installed(id) => session
                .chats_state
                .installed_backgrounds
                .find(*id)
                .or_else(|| {
                    session
                        .chats_state
                        .default_backgrounds
                        .values()
                        .find(|b| b.id == *id)
                })
                .cloned(),
            PreviewSource::Link(_) => session.chats_state.background_search.found().cloned(),
            PreviewSource::File(_) => None,
        }
    }

    pub(super) fn close_wallpaper_preview(&mut self, cx: &mut Context<Self>) {
        self.dialogs.wallpaper_preview = None;
        if let Some(session) = self.wallpaper_session_mut() {
            session.chats_state.background_search = quill::state::BackgroundSearch::Idle;
        }
        cx.notify();
    }

    fn apply_wallpaper_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.dialogs.wallpaper_preview.clone() else {
            return;
        };
        let dark = cx.theme().is_dark();
        let background = self.previewed_background(&preview.source);
        let sent = match (&preview.source, self.live.as_mut()) {
            (PreviewSource::File(path), Some(live)) => {
                let blurred = preview.blur.unwrap_or(false);
                Some(live.driver.set_default_background_local(
                    &path.to_string_lossy(),
                    blurred,
                    dark,
                ))
            }
            (PreviewSource::File(_), None) => None,
            (_, live) => {
                let Some(background) = background else {
                    return;
                };
                let kind = chosen_type(&background.kind, preview.blur);
                match live {
                    Some(live) => Some(live.driver.set_default_background(
                        background.id,
                        Some(&kind),
                        dark,
                    )),
                    None => {
                        // Screenshot demo: apply locally.
                        if let Some(session) = self.demo_session.as_mut() {
                            session
                                .chats_state
                                .default_backgrounds
                                .insert(dark, Background { kind, ..background });
                        }
                        None
                    }
                }
            }
        };
        match sent {
            Some(Ok(request)) => {
                self.dialogs.wallpaper_applies.push(request);
                self.close_wallpaper_preview(cx);
            }
            Some(Err(err)) => {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_SET_WALLPAPER,
                    &err,
                )));
            }
            None => {
                self.wallpaper_applied(cx);
                self.close_wallpaper_preview(cx);
            }
        }
    }

    /// The Blur box: the link asked for or copied was for the old choice,
    /// so the box starts over (dropping a Share still out).
    fn set_preview_blur(&mut self, on: bool) {
        if let Some(p) = self.dialogs.wallpaper_preview.as_mut() {
            p.blur = Some(on);
            if matches!(
                p.stage,
                PreviewStage::Sharing { .. } | PreviewStage::Copied | PreviewStage::Failed(_)
            ) {
                p.stage = PreviewStage::Editing;
            }
        }
    }

    fn set_wallpaper_stage(&mut self, stage: PreviewStage) {
        if let Some(preview) = self.dialogs.wallpaper_preview.as_mut() {
            preview.stage = stage;
        }
    }

    /// The wallpaper is the account's now: the Telegram wallpaper shows
    /// instead of a preset color.
    fn wallpaper_applied(&mut self, cx: &mut Context<Self>) {
        self.set_appearance(cx, |a| {
            a.wallpaper = quill::settings::WallpaperSource::Telegram;
            a.disable_chat_wallpaper = false;
        });
    }

    /// Share: ask TDLib for the `bg/` link; [`Self::drain_wallpaper_preview`]
    /// copies it when the answer to this request lands.
    fn share_wallpaper_preview(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.dialogs.wallpaper_preview.clone() else {
            return;
        };
        if matches!(preview.stage, PreviewStage::Sharing { .. }) {
            return;
        }
        let Some(background) = self.previewed_background(&preview.source) else {
            return;
        };
        let kind = chosen_type(&background.kind, preview.blur);
        if let Some(live) = self.live.as_mut() {
            match live.driver.get_background_url(&background.name, &kind) {
                Ok(request) => self.set_wallpaper_stage(PreviewStage::Sharing { request }),
                Err(_) => self.set_note(StatusNote::error(tr(
                    keys::Q_MISC_COULD_NOT_MAKE_THE_WALLPAPER,
                ))),
            }
        }
        cx.notify();
    }

    /// Poll-loop half of Apply and Share: take the answers to the Share the
    /// open preview waits for and to every Apply sent for this account.
    /// An Apply answers whether or not its box is still open. Any other
    /// answer is dropped.
    pub(super) fn drain_wallpaper_preview(&mut self, cx: &mut Context<Self>) -> bool {
        let looked = self.drain_background_lookup(cx);
        self.drain_wallpaper_answers(cx) || looked
    }

    /// The `bg/` link lookup the open preview waits for, answered under the
    /// request in its stage: found, or failed with the reason. A search
    /// that is no longer this request (the session started another or
    /// cleared it) fails the preview rather than leaving it looking.
    fn drain_background_lookup(&mut self, cx: &mut Context<Self>) -> bool {
        use quill::state::BackgroundSearch;
        let Some(PreviewStage::Looking { request }) = self
            .dialogs
            .wallpaper_preview
            .as_ref()
            .map(|p| p.stage.clone())
        else {
            return false;
        };
        let Some(session) = self.wallpaper_session_mut() else {
            return false;
        };
        let next = match &session.chats_state.background_search {
            BackgroundSearch::Waiting(id) if *id == request => return false,
            BackgroundSearch::Found(id, _) if *id == request => PreviewStage::Editing,
            BackgroundSearch::Failed(id, reason) if *id == request => {
                PreviewStage::Failed(reason.clone())
            }
            BackgroundSearch::Idle
            | BackgroundSearch::Waiting(_)
            | BackgroundSearch::Found(..)
            | BackgroundSearch::Failed(..) => PreviewStage::Failed(String::new()),
        };
        if matches!(next, PreviewStage::Failed(_)) {
            session.chats_state.background_search = BackgroundSearch::Idle;
        }
        self.set_wallpaper_stage(next);
        cx.notify();
        true
    }

    fn drain_wallpaper_answers(&mut self, cx: &mut Context<Self>) -> bool {
        let mut waiting = self.dialogs.wallpaper_applies.clone();
        if let Some(PreviewStage::Sharing { request }) =
            self.dialogs.wallpaper_preview.as_ref().map(|p| &p.stage)
        {
            waiting.push(*request);
        }
        let Some(session) = self.wallpaper_session_mut() else {
            return false;
        };
        let answers = &mut session.chats_state.background_answers;
        if answers.is_empty() {
            return false;
        }
        let taken = answers.take_for(&waiting);
        if taken.is_empty() {
            return false;
        }
        for (request, answer) in taken {
            let applied = self.dialogs.wallpaper_applies.contains(&request);
            self.dialogs.wallpaper_applies.retain(|r| *r != request);
            match answer {
                Ok(BackgroundOutcome::Link(url)) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                    self.set_wallpaper_stage(PreviewStage::Copied);
                }
                Ok(BackgroundOutcome::Applied) => self.wallpaper_applied(cx),
                Err(reason) if applied => {
                    self.set_note(StatusNote::error(tr_with(
                        keys::Q_MISC_COULDN_T_UPDATE_THE_WALLPAPER,
                        &[("error", &reason)],
                    )));
                }
                Err(reason) => self.set_wallpaper_stage(PreviewStage::Failed(reason)),
            }
        }
        cx.notify();
        true
    }

    /// What the preview paints, with the Blur choice applied.
    fn preview_paint(&self, preview: &WallpaperPreview) -> Option<Wallpaper> {
        let wallpaper = match &preview.source {
            PreviewSource::File(path) => Some(Wallpaper::Image {
                path: path.clone(),
                blurred: false,
                tiled: false,
            }),
            source => {
                let background = self.previewed_background(source)?;
                self.session()
                    .and_then(|s| session_wallpaper(s, &background))
            }
        }?;
        Some(match preview.blur {
            Some(blur) => wallpaper.with_blur(blur),
            None => wallpaper,
        })
    }

    pub(super) fn build_wallpaper_preview_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::WallpaperPreview, |this, _, cx| {
                this.close_wallpaper_preview(cx);
            });
        app.update(cx, |this, cx| {
            let Some(preview) = this.dialogs.wallpaper_preview.clone() else {
                return dialog
                    .overlay(true)
                    .title(super::shell::dialog_title(tr(keys::Q_MISC_WALLPAPER)))
                    .on_close(on_close);
            };
            let muted = cx.theme().muted_foreground;
            let background = this.previewed_background(&preview.source);
            // The gallery only fetched a thumbnail: the preview needs the
            // full file (deduped while it downloads).
            if let (Some(bg), Some(live)) = (&background, this.live.as_mut()) {
                live.driver.download_background_file(bg);
            }
            let error = match &preview.stage {
                PreviewStage::Failed(reason) => Some(reason.clone()),
                _ => None,
            };
            let is_file = matches!(preview.source, PreviewSource::File(_));
            let ready = is_file || background.is_some();
            let mut body = div().flex().flex_col().gap_3();
            match (&preview.source, &background, &error) {
                (PreviewSource::Link(name), None, None) => {
                    body = body.child(div().text_xs().text_color(muted).child(tr_with(
                        keys::Q_MISC_LOOKING_UP,
                        &[("name", &name.to_string())],
                    )));
                }
                (PreviewSource::Link(_), None, Some(error)) => {
                    body = body.child(
                        div()
                            .id("wallpaper-preview-link-error")
                            .text_sm()
                            .text_color(super::danger_dark())
                            .child(tr_with(
                                keys::Q_LEFTOVERS_WALLPAPER_LINK_INVALID,
                                &[("error", &error.to_string())],
                            )),
                    );
                }
                _ => {
                    let paint = this.preview_paint(&preview);
                    body = body.child(this.chat_look_preview(paint.as_ref(), 0, None, cx));
                    if let PreviewSource::File(path) = &preview.source {
                        body = body.child(div().text_xs().text_color(muted).child(tr_with(
                            keys::Q_MISC_FROM_FILE_2,
                            &[("file_label", &(file_label(path)).to_string())],
                        )));
                    }
                }
            }
            let blur_offered = is_file || background.as_ref().is_some_and(|b| offers_blur(&b.kind));
            if blur_offered && ready {
                let checked = preview.blur.unwrap_or_else(|| {
                    matches!(
                        background.as_ref().map(|b| &b.kind),
                        Some(BackgroundType::Wallpaper { blurred: true, .. })
                    )
                });
                body = body.child(
                    Checkbox::new("wallpaper-preview-blur")
                        .checked(checked)
                        .label(tr(keys::Q_MISC_BLUR))
                        .on_click(cx.listener(|this, &on, _, cx| {
                            this.set_preview_blur(on);
                            cx.notify();
                        })),
                );
            }
            if ready {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::Q_MISC_SETS_THIS_WALLPAPER_FOR_YOUR)),
                );
            }
            if preview.stage == PreviewStage::Copied {
                body = body.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::CHANNEL_PUBLIC_LINK_COPIED)),
                );
            }
            let failure = match &preview.stage {
                PreviewStage::Failed(reason) => Some(reason),
                _ => None,
            };
            if let (Some(error), true) = (failure, ready) {
                body = body.child(
                    div()
                        .id("wallpaper-preview-error")
                        .text_sm()
                        .text_color(super::danger_dark())
                        .child(tr_with(
                            keys::Q_MISC_COULDN_T_UPDATE_THE_WALLPAPER,
                            &[("error", &error.to_string())],
                        )),
                );
            }
            let can_share = background.is_some() && this.live.is_some();
            let sharing = matches!(preview.stage, PreviewStage::Sharing { .. });
            let footer = div()
                .flex()
                .items_center()
                .gap_2()
                .when(can_share, |row| {
                    row.child(
                        Button::new("wallpaper-preview-share")
                            .label(tr(keys::Q_MISC_SHARE))
                            .ghost()
                            .disabled(sharing)
                            .tooltip(tr(keys::Q_MISC_COPY_A_LINK_TO_THIS))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.share_wallpaper_preview(cx)),
                            ),
                    )
                })
                .child(div().flex_1())
                .child(
                    Button::new("wallpaper-preview-cancel")
                        .label(tr(keys::CANCEL))
                        .ghost()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_wallpaper_preview(cx);
                            this.close_kit_dialog_if_done(DialogKind::WallpaperPreview, window, cx);
                        })),
                )
                .child(
                    Button::new("wallpaper-preview-apply")
                        .label(tr(keys::Q_MISC_APPLY))
                        .primary()
                        .disabled(!ready)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_wallpaper_preview(cx);
                            this.close_kit_dialog_if_done(DialogKind::WallpaperPreview, window, cx);
                        })),
                )
                .into_any_element();
            let body = Rc::new(Cell::new(Some(body.into_any_element())));
            dialog
                .overlay(true)
                .width(px(440.))
                .title(super::shell::dialog_title(tr(keys::Q_MISC_WALLPAPER)))
                .content(super::shell::scrollable_dialog_content(
                    move |content, _, _| {
                        let body = body.take().unwrap_or_else(|| div().into_any_element());
                        content.child(body)
                    },
                ))
                .footer(footer)
                .on_close(on_close)
        })
    }
}

/// The file name shown for a local wallpaper.
pub(super) fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

crate::ui::shell::register_dialogs! {
    WallpaperPreview => DialogSpec::new(
        2110,
        |app| app.dialogs.wallpaper_preview.is_some(),
        QuillApp::build_wallpaper_preview_dialog,
    )
    .close(|app, _, cx| app.close_wallpaper_preview(cx)),
}

#[cfg(test)]
mod tests {
    use super::{chosen_type, offers_blur};
    use quill::telegram::envelope::{BackgroundFill, BackgroundType};

    #[test]
    fn blur_is_offered_for_photos_and_sent_with_their_type() {
        let photo = BackgroundType::Wallpaper {
            blurred: false,
            moving: true,
        };
        assert!(offers_blur(&photo));
        assert_eq!(
            chosen_type(&photo, Some(true)),
            BackgroundType::Wallpaper {
                blurred: true,
                moving: true
            }
        );
        assert_eq!(chosen_type(&photo, None), photo, "untouched keeps its own");
        let pattern = BackgroundType::Pattern {
            fill: BackgroundFill::Solid(1),
            intensity: 30,
            inverted: false,
            moving: false,
        };
        assert!(!offers_blur(&pattern));
        assert_eq!(chosen_type(&pattern, Some(true)), pattern);
        assert!(!offers_blur(&BackgroundType::Fill(BackgroundFill::Solid(
            1
        ))));
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "wallpaper_preview_tests.rs"]
mod apply_tests;
