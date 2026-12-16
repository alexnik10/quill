//! Queue-wide controls (Pause All / Resume All and Clear) for the downloads
//! manager panel (`toggleAllDownloadsArePaused`, `removeAllFilesFromDownloads`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::density::ControlSize;
use quill::lang::{keys, tr};
use quill::state::DownloadClearScope;
use std::cell::Cell;
use std::rc::Rc;

impl QuillApp {
    /// Pause All / Resume All + Clear action strip under the downloads panel header.
    pub(super) fn downloads_queue_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let has_pauseable = session.media.downloads.has_pauseable(&session.media.files);
        let has_any = session.media.downloads.user_count() > 0
            || session
                .media
                .downloads
                .recent(&session.media.files)
                .next()
                .is_some()
            || session
                .media
                .downloads
                .failed_ids(&session.media.files)
                .next()
                .is_some();
        if !has_any {
            return None;
        }
        let all_paused = has_pauseable
            && session
                .media
                .downloads
                .all_user_paused(&session.media.files);
        let control_size = self.control_size();
        let py = if self.density().control == ControlSize::Small {
            px(6.)
        } else {
            px(8.)
        };
        let mut bar = div()
            .id("downloads-queue-controls")
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py(py)
            .border_b_1()
            .border_color(cx.theme().border);
        if has_pauseable {
            let (id, icon, label) = if all_paused {
                (
                    "downloads-resume-all",
                    IconName::Play,
                    tr(keys::Q_OPS_RESUME_ALL),
                )
            } else {
                (
                    "downloads-pause-all",
                    IconName::Pause,
                    tr(keys::Q_OPS_PAUSE_ALL),
                )
            };
            bar = bar.child(
                Button::new(id)
                    .with_size(control_size)
                    .icon(icon)
                    .label(label)
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_all_downloads_paused(!all_paused, cx);
                    })),
            );
        }
        bar = bar.child(
            Button::new("downloads-clear-all")
                .with_size(control_size)
                .icon(IconName::Trash)
                .label(tr(keys::Q_OPS_CLEAR_ALL))
                .ghost()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_clear_downloads_box(window, cx);
                })),
        );
        Some(bar.into_any_element())
    }

    pub(super) fn toggle_all_downloads_paused(&mut self, are_paused: bool, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            match live.driver.toggle_all_downloads_paused(are_paused) {
                Ok(true) => self.set_note(StatusNote::silent(tr(if are_paused {
                    keys::Q_OPS_DOWNLOADS_PAUSED
                } else {
                    keys::Q_OPS_DOWNLOADS_RESUMED
                }))),
                Ok(false) => {}
                Err(_) => self.set_note(StatusNote::error(tr(
                    keys::Q_OPS_COULD_NOT_UPDATE_DOWNLOADS,
                ))),
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            let changed = session
                .media
                .downloads
                .set_all_user_paused(&session.media.files, are_paused);
            if !changed.is_empty() {
                self.set_note(StatusNote::info(tr(if are_paused {
                    keys::Q_OPS_DOWNLOADS_PAUSED
                } else {
                    keys::Q_OPS_DOWNLOADS_RESUMED
                })));
            }
        }
        cx.notify();
    }

    /// Confirmation box for `removeAllFilesFromDownloads`, allowing the user to
    /// choose whether to remove active, completed, or all entries and whether
    /// to delete the downloaded files from TDLib's local cache.
    pub(super) fn open_clear_downloads_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let has_unfinished = session.media.downloads.user_count() > 0
            || session
                .media
                .downloads
                .failed_ids(&session.media.files)
                .next()
                .is_some();
        let has_completed = session
            .media
            .downloads
            .recent(&session.media.files)
            .next()
            .is_some();
        if !has_unfinished && !has_completed {
            return;
        }
        let default_scope = match (has_unfinished, has_completed) {
            (true, true) => DownloadClearScope::All,
            (true, false) => DownloadClearScope::OnlyActive,
            (false, true) => DownloadClearScope::OnlyCompleted,
            (false, false) => return,
        };
        let scope = Rc::new(Cell::new(default_scope));
        let delete_from_cache = Rc::new(Cell::new(false));
        let show_scope_choices = has_unfinished && has_completed;
        let control_size = self.control_size();
        let app = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (app, scope_ok, cache_ok) = (app.clone(), scope.clone(), delete_from_cache.clone());
            let (scope_view, cache_view) = (scope.clone(), delete_from_cache.clone());
            alert
                .title(tr(keys::Q_OPS_CLEAR_DOWNLOADS_TITLE))
                .description(tr(keys::Q_OPS_DOWNLOADS_CLOUD_NOTE))
                .content(move |content, _, _| {
                    let mut body = div().flex().flex_col().gap_2();
                    if show_scope_choices {
                        let current = scope_view.get();
                        let scope_btn =
                            |id: &'static str, option: DownloadClearScope, label: &'static str| {
                                let scope_set = scope_view.clone();
                                let btn = Button::new(id).with_size(control_size).label(label);
                                if current == option {
                                    btn.primary()
                                } else {
                                    btn.outline()
                                }
                                .on_click(move |_, window, _| {
                                    scope_set.set(option);
                                    window.refresh();
                                })
                            };
                        body = body.child(
                            div()
                                .id("downloads-clear-scope-row")
                                .flex()
                                .flex_wrap()
                                .gap_1p5()
                                .child(scope_btn(
                                    "downloads-clear-scope-all",
                                    DownloadClearScope::All,
                                    tr(keys::Q_OPS_CLEAR_DOWNLOADS_ALL),
                                ))
                                .child(scope_btn(
                                    "downloads-clear-scope-active",
                                    DownloadClearScope::OnlyActive,
                                    tr(keys::Q_OPS_CLEAR_DOWNLOADS_ACTIVE),
                                ))
                                .child(scope_btn(
                                    "downloads-clear-scope-completed",
                                    DownloadClearScope::OnlyCompleted,
                                    tr(keys::Q_OPS_CLEAR_DOWNLOADS_COMPLETED),
                                )),
                        );
                    }
                    let cache_state = cache_view.clone();
                    body = body.child(
                        Checkbox::new("downloads-clear-delete-cache")
                            .label(tr(keys::Q_OPS_DELETE_FROM_CACHE))
                            .checked(cache_state.get())
                            .on_click(move |checked, window, _| {
                                cache_state.set(*checked);
                                window.refresh();
                            }),
                    );
                    content.child(body)
                })
                .ok_text(tr(keys::LOCAL_STORAGE_CLEAR_SOME))
                .cancel_text(tr(keys::CANCEL))
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let chosen_scope = scope_ok.get();
                    let delete_cache = cache_ok.get();
                    let _ = app.update(cx, |this, cx| {
                        this.clear_all_downloads(chosen_scope, delete_cache, cx);
                    });
                    true
                })
        });
    }

    pub(super) fn clear_all_downloads(
        &mut self,
        scope: DownloadClearScope,
        delete_from_cache: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            match live.driver.remove_all_downloads(scope, delete_from_cache) {
                Ok(true) => self.set_note(StatusNote::silent(tr(keys::Q_OPS_DOWNLOADS_CLEARED))),
                Ok(false) => {}
                Err(_) => self.set_note(StatusNote::error(tr(
                    keys::Q_OPS_COULD_NOT_UPDATE_DOWNLOADS,
                ))),
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            let removed = session.media.downloads.clear_listed(scope);
            for id in removed {
                if !session.media.downloads.is_listed(id) {
                    session.sync.download_names.remove(&id);
                }
            }
            self.set_note(StatusNote::info(tr(keys::Q_OPS_DOWNLOADS_CLEARED)));
        }
        cx.notify();
    }
}
