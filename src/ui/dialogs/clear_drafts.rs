//! Clear all cloud message drafts (`clearAllDraftMessages`) from Settings ->
//! Data & Storage.
#![deny(clippy::indexing_slicing)]

use super::super::app::QuillApp;
use crate::ui::settings_window::rows::{detail_row, group};
use crate::ui::status_note::StatusNote;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr};
use quill::state::ClearDraftsStage;
use std::cell::Cell;
use std::rc::Rc;

impl QuillApp {
    /// Settings -> Data & Storage section offering "Clear all drafts".
    pub(super) fn clear_drafts_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let stage = self
            .session()
            .map(|s| s.settings.clear_drafts.clone())
            .unwrap_or_default();
        let clearing = matches!(stage, ClearDraftsStage::Clearing { .. });
        let caption: SharedString = match &stage {
            ClearDraftsStage::Clearing { .. } => tr(keys::Q_OPS_CLEARING_DRAFTS).into(),
            ClearDraftsStage::Failed(err) => err.clone().into(),
            ClearDraftsStage::Idle => tr(keys::Q_OPS_CLEAR_ALL_DRAFTS_ABOUT).into(),
        };
        let row = detail_row(
            "data-clear-drafts-open",
            tr(keys::Q_OPS_CLEAR_ALL_DRAFTS),
            caption,
            cx.listener(|this, _, window, cx| this.open_clear_drafts_box(window, cx)),
            cx,
        )
        .disabled(clearing)
        .into_any_element();
        self.setting_spot(
            &["data.clear_drafts"],
            group(None, [row]).into_any_element(),
            cx,
        )
    }

    /// Confirmation box for `clearAllDraftMessages` with an "Exclude secret
    /// chats" toggle matching TDLib's parameter.
    pub(in crate::ui) fn open_clear_drafts_box(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let exclude_secret = Rc::new(Cell::new(false));
        let app = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (app, exclude_ok, exclude_view) =
                (app.clone(), exclude_secret.clone(), exclude_secret.clone());
            alert
                .title(tr(keys::Q_OPS_CLEAR_ALL_DRAFTS))
                .description(tr(keys::Q_OPS_CLEAR_ALL_DRAFTS_CONFIRM))
                .content(move |content, _, _| {
                    let state = exclude_view.clone();
                    content.child(
                        Checkbox::new("clear-drafts-exclude-secret")
                            .label(tr(keys::Q_OPS_EXCLUDE_SECRET_CHATS))
                            .checked(state.get())
                            .on_click(move |checked, window, _| {
                                state.set(*checked);
                                window.refresh();
                            }),
                    )
                })
                .ok_text(tr(keys::LOCAL_STORAGE_CLEAR_SOME))
                .cancel_text(tr(keys::CANCEL))
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let exclude = exclude_ok.get();
                    let _ = app.update(cx, |this, cx| {
                        this.clear_all_drafts_now(exclude, window, cx);
                    });
                    true
                })
        });
    }

    pub(in crate::ui) fn clear_all_drafts_now(
        &mut self,
        exclude_secret_chats: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            match live.driver.clear_all_draft_messages(exclude_secret_chats) {
                Ok(_) => self.set_note(StatusNote::silent(tr(keys::Q_OPS_CLEARING_DRAFTS))),
                Err(_) => self.set_note(StatusNote::error(tr(keys::Q_OPS_COULD_NOT_CLEAR_DRAFTS))),
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            session.clear_all_local_drafts(exclude_secret_chats);
            self.adopt_remote_draft(window, cx);
            self.set_note(StatusNote::info(tr(keys::Q_OPS_DRAFTS_CLEARED)));
        }
        cx.notify();
    }
}
