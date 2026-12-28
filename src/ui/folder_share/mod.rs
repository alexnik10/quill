//! Shareable folders: the Share Folder dialog (invite links, tdesktop
//! `boxes/filters/edit_filter_links.cpp`) and the "Add folder" dialog for an
//! `addlist` link (tdesktop `ui/chatlist_box` / `boxes/filters`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::shell::{DialogKind, QuillShell};
use super::*;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::component::button::*;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with, trn};
use quill::state::Session;
use quill::telegram::envelope::ChatFolderInviteLink;

/// Link names are 0–32 characters (`createChatFolderInviteLink`).
const LINK_NAME_MAX: usize = 32;
/// How long the copy button shows its check mark.
const COPIED_MARK: std::time::Duration = std::time::Duration::from_secs(2);

/// Whether the folder's rules allow a link (tdesktop
/// `GoodForExportFilterLink`): only pinned and always-included chats may
/// make up a shared folder, so any type rule or excluded chat forbids it.
pub(crate) fn folder_can_be_shared(spec: &quill::telegram::envelope::ChatFolderSpec) -> bool {
    spec.excluded_chat_ids.is_empty()
        && !spec.include_contacts
        && !spec.include_non_contacts
        && !spec.include_bots
        && !spec.include_groups
        && !spec.include_channels
        && !spec.exclude_muted
        && !spec.exclude_read
        && !spec.exclude_archived
}

/// `t.me/addlist/x` without the scheme, for the row subtitle.
fn short_link(link: &str) -> &str {
    link.strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))
        .unwrap_or(link)
}

fn chats_count_label(count: usize) -> String {
    match count {
        0 => tr(keys::FILTERS_LINK_CHATS_NONE).to_string(),
        n => trn(keys::FILTERS_LINK_CHATS, n),
    }
}

/// Dialog chrome shared by both folder-link dialogs: title, scrollable
/// body, optional footer.
pub(super) fn finish_dialog(
    dialog: Dialog,
    title: String,
    body: AnyElement,
    footer: Option<AnyElement>,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Dialog {
    let dialog = dialog
        .overlay(true)
        .title(crate::ui::shell::dialog_title(title))
        .content(crate::ui::shell::one_shot_dialog_content(body));
    let dialog = match footer {
        Some(footer) => dialog.footer(footer),
        None => dialog,
    };
    dialog.on_close(on_close)
}

pub(super) fn chat_title(session: Option<&Session>, chat_id: i64) -> String {
    session
        .and_then(|s| s.chats.get(&chat_id))
        .map(|c| c.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| tr(keys::Q_CHATLIST_CHAT_2).to_string())
}

impl QuillApp {
    fn session_mut_any(&mut self) -> Option<&mut Session> {
        match self.live.as_mut() {
            Some(live) => Some(&mut live.driver.session),
            None => self.demo_session.as_deref_mut(),
        }
    }

    // ------------------------------------------------------------------
    // Share Folder
    // ------------------------------------------------------------------

    pub(super) fn open_folder_share(
        &mut self,
        folder_id: i32,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.folders.share = Some(FolderShareDialog::new(folder_id));
        self.open_box(DialogKind::FolderShare);
        if let Some(live) = self.live.as_mut() {
            if live
                .driver
                .session
                .chat_list
                .fresh_spec(folder_id)
                .is_none()
                && let Err(err) = live.driver.fetch_chat_folder(folder_id)
            {
                self.screen.connection.set_note_for(
                    &self.screen.windows,
                    StatusNote::error(user_error_for(keys::Q_NOTES_FAILED_FOLDER, &err)),
                );
            }
            if let Err(err) = live.driver.fetch_folder_share(folder_id) {
                self.set_note(StatusNote::error(user_error_for(
                    keys::Q_NOTES_FAILED_FOLDER_LINKS,
                    &err,
                )));
            }
        }
        cx.notify();
    }

    /// Closing the box while a link save or delete is out hands that
    /// request to `closed_asks`, so a failure still shows as a toast.
    pub(super) fn close_folder_share(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.folders.share.take()
            && let LinkOp::Saving(request) = dialog.view.op()
        {
            self.folders
                .closed_asks
                .insert(*request, ClosedAsk::LinkChange);
        }
        cx.notify();
    }

    /// Chats a link may include, in the list's order.
    fn folder_link_choices(&self, folder_id: i32) -> Vec<i64> {
        self.session()
            .and_then(|s| {
                s.chat_list
                    .folder_shares
                    .get(&folder_id)
                    .and_then(|share| share.chats.data().cloned())
            })
            .unwrap_or_default()
    }

    pub(in crate::ui) fn start_folder_link_form(
        &mut self,
        link: Option<ChatFolderInviteLink>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder_id) = self.folders.share.as_ref().map(|d| d.folder_id) else {
            return;
        };
        // tdesktop `FilterLinksLimitBox`: a folder has a few links at most.
        if link.is_none() {
            let full = self.session().is_some_and(|s| {
                let count = s
                    .chat_list
                    .folder_shares
                    .get(&folder_id)
                    .and_then(|share| share.links.data())
                    .map_or(0, Vec::len);
                s.chat_list
                    .folder_limits
                    .links_full(count, s.my_is_premium())
            });
            if full {
                self.show_folder_limit(quill::folder_limits::FolderLimitKind::InviteLinks, cx);
                return;
            }
        }
        // A delete in flight keeps the list: its answer settles that view.
        if self
            .folders
            .share
            .as_ref()
            .is_some_and(|dialog| dialog.view.is_busy())
        {
            return;
        }
        let choices = self.folder_link_choices(folder_id);
        let name = link.as_ref().map(|l| l.name.clone()).unwrap_or_default();
        let selected: std::collections::HashSet<i64> = match &link {
            Some(link) => link.chat_ids.iter().copied().collect(),
            // tdesktop starts a new link with every shareable chat ticked.
            None => choices.iter().copied().collect(),
        };
        if self.folders.share.is_some() {
            let form = LinkForm::new(window, cx, name, selected);
            if let Some(dialog) = self.folders.share.as_mut() {
                dialog.view = FolderShareView::edit(link.map(|l| l.invite_link), form);
            }
        }
        cx.notify();
    }

    fn save_folder_link(&mut self, cx: &mut Context<Self>) {
        let Some((folder_id, link, mut chat_ids, name)) =
            self.folders.share.as_ref().and_then(|d| match &d.view {
                FolderShareView::Edit { link, form, .. } => {
                    let mut ids: Vec<i64> = form.selected.iter().copied().collect();
                    ids.sort_unstable();
                    Some((
                        d.folder_id,
                        link.clone(),
                        ids,
                        form.name_input.read(cx).value().trim().to_string(),
                    ))
                }
                FolderShareView::List { .. } => None,
            })
        else {
            return;
        };
        let fail = |this: &mut Self, text: &str| {
            if let Some(dialog) = this.folders.share.as_mut() {
                dialog.view.set_op(LinkOp::Failed(text.to_string()));
            }
        };
        if name.chars().count() > LINK_NAME_MAX {
            fail(self, tr(keys::Q_CHATLIST_LINK_NAMES_ARE_AT_MOST));
            cx.notify();
            return;
        }
        if chat_ids.is_empty() {
            fail(self, tr(keys::FILTERS_EMPTY));
            cx.notify();
            return;
        }
        chat_ids.dedup();
        let result = match self.live.as_mut() {
            Some(live) => match &link {
                Some(link) => live
                    .driver
                    .edit_folder_invite_link(folder_id, link, &name, &chat_ids)
                    .map(Some),
                None => live
                    .driver
                    .create_folder_invite_link(folder_id, &name, &chat_ids)
                    .map(Some),
            },
            None => {
                // Screenshot demo: apply locally.
                self.apply_demo_folder_link(folder_id, link.clone(), name.clone(), chat_ids);
                if let Some(dialog) = self.folders.share.as_mut() {
                    dialog.view = FolderShareView::list();
                }
                Ok(None)
            }
        };
        match result {
            // The form waits for the answer to this request.
            Ok(Some(request)) => {
                if let Some(dialog) = self.folders.share.as_mut() {
                    dialog.view.set_op(LinkOp::Saving(request));
                }
            }
            Ok(None) => {}
            Err(err) => fail(
                self,
                &user_error_for(keys::Q_NOTES_FAILED_SAVE_FOLDER_LINK, &err),
            ),
        }
        cx.notify();
    }

    fn apply_demo_folder_link(
        &mut self,
        folder_id: i32,
        link: Option<String>,
        name: String,
        chat_ids: Vec<i64>,
    ) {
        let Some(session) = self.demo_session.as_mut() else {
            return;
        };
        let share = session
            .chat_list
            .folder_shares
            .entry(folder_id)
            .or_default();
        share.links.insert_data_if_missing(Vec::new);
        let Some(links) = share.links.data_mut() else {
            return;
        };
        match link {
            Some(url) => {
                if let Some(existing) = links.iter_mut().find(|l| l.invite_link == url) {
                    existing.name = name;
                    existing.chat_ids = chat_ids;
                }
            }
            None => links.push(ChatFolderInviteLink {
                invite_link: format!("https://t.me/addlist/demo{}", links.len() + 1),
                name,
                chat_ids,
            }),
        }
        if let Some(info) = session
            .chat_list
            .chat_folders
            .iter_mut()
            .find(|f| f.id == folder_id)
        {
            info.is_shareable = true;
            info.has_my_invite_links = true;
        }
    }

    pub(in crate::ui) fn delete_folder_link(&mut self, link: &str, cx: &mut Context<Self>) {
        let Some((folder_id, busy)) = self
            .folders
            .share
            .as_ref()
            .map(|d| (d.folder_id, d.view.is_busy()))
        else {
            return;
        };
        // One link request at a time: a second delete would overwrite the
        // first one's stage and its answer would never be seen.
        if busy {
            return;
        }
        let result = match self.live.as_mut() {
            Some(live) => live
                .driver
                .delete_folder_invite_link(folder_id, link)
                .map(Some),
            None => {
                if let Some(session) = self.demo_session.as_mut()
                    && let Some(links) = session
                        .chat_list
                        .folder_shares
                        .get_mut(&folder_id)
                        .and_then(|share| share.links.data_mut())
                {
                    links.retain(|l| l.invite_link != link);
                }
                Ok(None)
            }
        };
        if let Some(dialog) = self.folders.share.as_mut() {
            if let FolderShareView::List { confirm_delete, .. } = &mut dialog.view {
                *confirm_delete = None;
            }
            match result {
                Ok(Some(request)) => dialog.view.set_op(LinkOp::Saving(request)),
                Ok(None) => {}
                Err(err) => {
                    dialog.view.set_op(LinkOp::Failed(user_error_for(
                        keys::Q_NOTES_FAILED_DELETE_FOLDER_LINK,
                        &err,
                    )));
                }
            }
        }
        cx.notify();
    }

    pub(in crate::ui) fn copy_folder_link(&mut self, link: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(link.to_string()));
        if self.folders.share.is_some() {
            // The check mark goes back to the copy icon on its own. The
            // mark owns this timer: replacing or dropping the mark (another
            // copy, the form, the box closing, another account) cancels it.
            let timer = self.spawn_screen(cx, async move |this, cx| {
                cx.background_executor().timer(COPIED_MARK).await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(dialog) = this.folders.share.as_mut() {
                        dialog.mark_copied(CopyMark::Idle);
                        cx.notify();
                    }
                });
            });
            if let Some(dialog) = self.folders.share.as_mut() {
                dialog.mark_copied(CopyMark::Copied {
                    link: link.to_string(),
                    timer: CopyTimer::new(timer),
                });
            }
        }
        self.set_note(StatusNote::info(tr(keys::STAR_REF_LINK_COPIED_TITLE)));
        cx.notify();
    }

    /// Poll-loop half: the box's link request answered. Only the answer to
    /// the request this box sent settles it: the form closes on success and
    /// the error shows in the box when it failed. Returns whether anything
    /// changed.
    pub(super) fn settle_folder_share(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self.settle_closed_folder_asks(cx);
        closed | self.settle_open_folder_share(cx)
    }

    fn settle_open_folder_share(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(LinkOp::Saving(request)) =
            self.folders.share.as_ref().map(|d| d.view.op().clone())
        else {
            return false;
        };
        let answer = self
            .session_mut_any()
            .and_then(|session| session.chat_list.dialog_answers.take(request));
        let Some(answer) = answer else {
            return false;
        };
        if let Some(dialog) = self.folders.share.as_mut() {
            let next = match answer {
                quill::state::DialogAnswer::Failed(line) => LinkOp::Failed(line),
                // The limit box is up; no line on top of it.
                quill::state::DialogAnswer::LimitHit => LinkOp::Idle,
                quill::state::DialogAnswer::Done | quill::state::DialogAnswer::Checked(_) => {
                    if matches!(dialog.view, FolderShareView::Edit { .. }) {
                        dialog.view = FolderShareView::list();
                    }
                    LinkOp::Idle
                }
            };
            dialog.view.set_op(next);
        }
        cx.notify();
        true
    }

    /// A link edit landed while the open Share Folder box was still loading
    /// its list: the list is fetched again (its old answer was dropped).
    pub(in crate::ui) fn refetch_open_folder_links(&mut self) {
        let Some(folder_id) = self.folders.share.as_ref().map(|d| d.folder_id) else {
            return;
        };
        if let Some(live) = self.live.as_mut() {
            live.driver.refetch_outdated_folder_links(folder_id);
        }
    }

    /// The Retry of a share box whose folder or links failed to load.
    fn retry_folder_share(&mut self, cx: &mut Context<Self>) {
        let Some(folder_id) = self.folders.share.as_ref().map(|d| d.folder_id) else {
            return;
        };
        if let Some(live) = self.live.as_mut() {
            let spec_missing = live
                .driver
                .session
                .chat_list
                .fresh_spec(folder_id)
                .is_none();
            if spec_missing {
                let _ = live.driver.fetch_chat_folder(folder_id);
            }
            let _ = live.driver.fetch_folder_share(folder_id);
        }
        cx.notify();
    }

    /// A line and a Retry for a part of the Share Folder box that could
    /// not load.
    fn folder_share_load_error(&self, error: String, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .id("folder-share-load-error")
                    .text_xs()
                    .text_color(danger_dark())
                    .child(error),
            )
            .child(
                div().flex().child(
                    Button::new("folder-share-load-retry")
                        .label(tr(keys::Q_MONEY_RETRY))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.retry_folder_share(cx))),
                ),
            )
            .into_any_element()
    }

    pub(super) fn build_folder_share_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::FolderShare, |this, _, cx| {
                this.close_folder_share(cx);
            });
        app.update(cx, |this, cx| {
            let Some(state) = this.folders.share.as_ref() else {
                return dialog
                    .overlay(true)
                    .title(crate::ui::shell::dialog_title(tr(keys::FILTERS_LINK)))
                    .on_close(on_close.clone());
            };
            let folder_id = state.folder_id;
            let name = this
                .session()
                .and_then(|s| s.chat_list.chat_folders.iter().find(|f| f.id == folder_id))
                .map(|f| f.name.clone())
                .unwrap_or_default();
            let editing = matches!(state.view, FolderShareView::Edit { .. });
            let title = match &state.view {
                FolderShareView::List { .. } => tr(keys::FILTERS_LINK).to_string(),
                FolderShareView::Edit { link: None, .. } => {
                    tr(keys::Q_CHATLIST_NEW_INVITE_LINK).to_string()
                }
                FolderShareView::Edit { link: Some(_), .. } => {
                    tr(keys::Q_CHATLIST_EDIT_INVITE_LINK).to_string()
                }
            };
            let (body, footer) = if editing {
                (this.folder_link_form(cx), this.folder_link_form_footer(cx))
            } else {
                (
                    this.folder_link_list(&name, cx),
                    div()
                        .flex()
                        .justify_end()
                        .child(
                            Button::new("folder-share-done")
                                .label(tr(keys::BOX_DONE))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_folder_share(cx);
                                    this.close_kit_dialog_if_done(
                                        DialogKind::FolderShare,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .into_any_element(),
                )
            };
            finish_dialog(dialog, title, body, Some(footer), on_close)
        })
    }

    fn folder_link_list(&self, folder_name: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.folders.share.as_ref() else {
            return div().into_any_element();
        };
        let folder_id = state.folder_id;
        let muted = cx.theme().muted_foreground;
        let spec = self
            .session()
            .and_then(|s| s.chat_list.folder_specs.get(&folder_id).cloned());
        let spec_error = self.session().and_then(|s| {
            s.chat_list
                .folder_specs
                .error(folder_id)
                .map(str::to_string)
        });
        let share = self
            .session()
            .and_then(|s| s.chat_list.folder_shares.get(&folder_id));
        let links = share.and_then(|share| share.links.data().cloned());
        let links_error = share.and_then(|share| share.links.error().map(str::to_owned));
        let chats_error = share.and_then(|share| share.chats.error().map(str::to_owned));
        let mut body = div().flex().flex_col().gap_3();
        if let Some(error) = state.view.op().error().map(str::to_owned) {
            body = body.child(
                div()
                    .id("folder-share-error")
                    .text_xs()
                    .text_color(danger_dark())
                    .child(error),
            );
        }
        let Some(spec) = spec else {
            // The folder failed to load: the error and a Retry, not a
            // spinner nothing will end.
            if let Some(error) = spec_error {
                return body
                    .child(self.folder_share_load_error(error, cx))
                    .into_any_element();
            }
            return body
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::Q_CHATLIST_LOADING_FOLDER)),
                )
                .into_any_element();
        };
        if !folder_can_be_shared(&spec) {
            return body
                .child(div().text_sm().child(tr(keys::FILTERS_LINK_CANT)))
                .into_any_element();
        }
        body = body.child(div().text_xs().text_color(muted).child(tr_with(
            keys::Q_CHATLIST_SHARE_ACCESS_TO_SOME_OF,
            &[("folder_name", folder_name)],
        )));
        let Some(links) = links else {
            if let Some(error) = links_error.or(chats_error.clone()) {
                return body
                    .child(self.folder_share_load_error(error, cx))
                    .into_any_element();
            }
            return body
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::Q_CHATLIST_LOADING_LINKS)),
                )
                .into_any_element();
        };
        let mut list = div().id("folder-share-links").flex().flex_col().gap_1();
        for link in links {
            let url = link.invite_link.clone();
            let label = if link.name.is_empty() {
                tr(keys::FILTERS_LINK_SUBTITLE).to_string()
            } else {
                link.name.clone()
            };
            let subtitle = format!(
                "{} · {}",
                short_link(&link.invite_link),
                trn(keys::FILTERS_CHATS_COUNT, link.chat_ids.len())
            );
            let confirming = matches!(
                &state.view,
                FolderShareView::List { confirm_delete: Some(ask), .. } if *ask == url
            );
            let copied = state.copy_mark().is_copied(&url);
            let copy_url = url.clone();
            let edit_link = link.clone();
            let ask_url = url.clone();
            let delete_url = url.clone();
            let busy = state.view.is_busy();
            let mut row = div()
                .flex()
                .flex_col()
                .gap_1()
                .px_2()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .child(div().text_sm().font_medium().truncate().child(label))
                                .child(
                                    div().text_xs().text_color(muted).truncate().child(subtitle),
                                ),
                        )
                        .child(
                            Button::new(format!("folder-link-copy-{url}"))
                                .icon(if copied {
                                    gpui_kit::assets::IconName::Check
                                } else {
                                    gpui_kit::assets::IconName::Copy
                                })
                                .ghost()
                                .small()
                                .tooltip(tr(keys::CONTEXT_COPY_LINK))
                                .accessibility_label(tr(keys::Q_CHATLIST_COPY_INVITE_LINK))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.copy_folder_link(&copy_url, cx);
                                })),
                        )
                        .child(
                            Button::new(format!("folder-link-edit-{url}"))
                                .icon(gpui_kit::assets::IconName::Pencil)
                                .ghost()
                                .small()
                                .disabled(busy)
                                .tooltip(tr(keys::Q_CHATLIST_EDIT_LINK))
                                .accessibility_label(tr(keys::Q_CHATLIST_EDIT_INVITE_LINK))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_folder_link_form(
                                        Some(edit_link.clone()),
                                        window,
                                        cx,
                                    );
                                })),
                        )
                        .child(
                            Button::new(format!("folder-link-delete-{url}"))
                                .icon(gpui_kit::assets::IconName::Trash)
                                .ghost()
                                .small()
                                .disabled(busy)
                                .tooltip(tr(keys::Q_CHATLIST_DELETE_LINK))
                                .accessibility_label(tr(keys::Q_CHATLIST_DELETE_INVITE_LINK))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(dialog) = this.folders.share.as_mut()
                                        && let FolderShareView::List { confirm_delete, .. } =
                                            &mut dialog.view
                                    {
                                        *confirm_delete = Some(ask_url.clone());
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            if confirming {
                row = row.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(div().text_xs().child(tr(keys::FILTERS_LINK_DELETE_SURE)))
                        .child(
                            div()
                                .flex()
                                .gap_1()
                                .child(
                                    Button::new(format!("folder-link-delete-no-{url}"))
                                        .label(tr(keys::CANCEL))
                                        .ghost()
                                        .small()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(dialog) = this.folders.share.as_mut()
                                                && let FolderShareView::List {
                                                    confirm_delete, ..
                                                } = &mut dialog.view
                                            {
                                                *confirm_delete = None;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new(format!("folder-link-delete-yes-{url}"))
                                        .label(tr(keys::BOX_DELETE))
                                        .small()
                                        .disabled(busy)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_folder_link(&delete_url, cx);
                                        })),
                                ),
                        ),
                );
            }
            list = list.child(row);
        }
        body = body.child(list);
        let choices = self.folder_link_choices(folder_id);
        let loaded = self.session().is_some_and(|s| {
            s.chat_list
                .folder_shares
                .get(&folder_id)
                .is_some_and(|share| share.chats.data().is_some())
        });
        if let Some(error) = chats_error.filter(|_| !loaded) {
            // The chats a link may take failed to load: say so, with Retry.
            body = body.child(self.folder_share_load_error(error, cx));
        } else if loaded && choices.is_empty() {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::FILTERS_LINK_NO_ABOUT)),
            );
        } else {
            body = body.child(
                Button::new("folder-link-create")
                    .icon(gpui_kit::assets::IconName::Link)
                    .label(tr(keys::FILTERS_LINK_CREATE))
                    .disabled(!loaded)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_folder_link_form(None, window, cx);
                    })),
            );
        }
        body.into_any_element()
    }

    fn folder_link_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.folders.share.as_ref() else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let choices = self.folder_link_choices(state.folder_id);
        let session = self.session();
        let Some(form) = state.form() else {
            return div().into_any_element();
        };
        let all_selected =
            !choices.is_empty() && choices.iter().all(|id| form.selected.contains(id));
        let mut body = div().flex().flex_col().gap_2();
        if let Some(error) = state.view.op().error().map(str::to_owned) {
            body = body.child(
                div()
                    .id("folder-link-form-error")
                    .text_xs()
                    .text_color(danger_dark())
                    .child(error),
            );
        }
        body = body
            .child(
                Textarea::new(&form.name_input).aria_label(tr(keys::Q_CHATLIST_INVITE_LINK_NAME)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(chats_count_label(form.selected.len())),
                    )
                    .child(
                        Button::new("folder-link-select-all")
                            .label(if all_selected {
                                tr(keys::FILTERS_BY_LINK_DESELECT)
                            } else {
                                tr(keys::FILTERS_BY_LINK_SELECT)
                            })
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let choices = this
                                    .folders
                                    .share
                                    .as_ref()
                                    .map(|d| this.folder_link_choices(d.folder_id))
                                    .unwrap_or_default();
                                if let Some(form) =
                                    this.folders.share.as_mut().and_then(|d| d.form_mut())
                                {
                                    if choices.iter().all(|id| form.selected.contains(id)) {
                                        form.selected.clear();
                                    } else {
                                        form.selected = choices.into_iter().collect();
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(tr(keys::FILTERS_LINK_CHATS_ABOUT)),
            );
        let mut list = div()
            .id("folder-link-chats")
            .flex()
            .flex_col()
            .gap_1()
            .max_h(px(260.))
            .overflow_y_scroll()
            .with_scrollbar();
        for chat_id in choices {
            let checked = form.selected.contains(&chat_id);
            list = list.child(
                Checkbox::new(("folder-link-chat", chat_id as u64))
                    .checked(checked)
                    .label(chat_title(session, chat_id))
                    .on_click(cx.listener(move |this, &on, _, cx| {
                        if let Some(form) = this.folders.share.as_mut().and_then(|d| d.form_mut()) {
                            if on {
                                form.selected.insert(chat_id);
                            } else {
                                form.selected.remove(&chat_id);
                            }
                        }
                        cx.notify();
                    })),
            );
        }
        body.child(list).into_any_element()
    }

    fn folder_link_form_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let busy = self
            .folders
            .share
            .as_ref()
            .is_some_and(|d| d.view.is_busy());
        let creating = matches!(
            self.folders.share.as_ref().map(|d| &d.view),
            Some(FolderShareView::Edit { link: None, .. })
        );
        div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("folder-link-cancel")
                    .label(tr(keys::CANCEL))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(dialog) = this.folders.share.as_mut() {
                            dialog.view = dialog.view.cancelled_form();
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("folder-link-save")
                    .label(if creating {
                        tr(keys::FILTERS_CREATE_BUTTON)
                    } else {
                        tr(keys::SETTINGS_SAVE)
                    })
                    .loading(busy)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.save_folder_link(cx))),
            )
            .into_any_element()
    }
}

crate::ui::shell::register_dialogs! {
    FolderShare => DialogSpec::new(
        1900,
        |app| app.folders.share.is_some(),
        QuillApp::build_folder_share_dialog,
    )
    .close(|app, _, cx| app.close_folder_share(cx)),

    FolderInvite => DialogSpec::new(
        2000,
        |app| app.folders.invite.is_some(),
        QuillApp::build_folder_invite_dialog,
    )
    .close(|app, _, cx| app.close_folder_invite(cx)),
}

mod build_folder_invite_dialog;
mod closed;
pub(crate) use closed::ClosedAsk;
mod invite;

#[cfg(test)]
mod tests {
    use super::{chats_count_label, folder_can_be_shared, short_link};
    use quill::telegram::envelope::ChatFolderSpec;

    #[test]
    fn only_plain_folders_can_be_shared() {
        let plain = ChatFolderSpec {
            included_chat_ids: vec![1, 2],
            pinned_chat_ids: vec![3],
            ..ChatFolderSpec::default()
        };
        assert!(folder_can_be_shared(&plain));
        for tweak in [
            |s: &mut ChatFolderSpec| s.include_groups = true,
            |s: &mut ChatFolderSpec| s.include_contacts = true,
            |s: &mut ChatFolderSpec| s.exclude_muted = true,
            |s: &mut ChatFolderSpec| s.exclude_read = true,
            |s: &mut ChatFolderSpec| s.excluded_chat_ids.push(9),
        ] {
            let mut spec = plain.clone();
            tweak(&mut spec);
            assert!(!folder_can_be_shared(&spec));
        }
    }

    #[test]
    fn links_shorten_for_display() {
        assert_eq!(short_link("https://t.me/addlist/abc"), "t.me/addlist/abc");
        assert_eq!(short_link("tg://addlist?slug=x"), "tg://addlist?slug=x");
        assert_eq!(chats_count_label(0), "No chats selected");
        assert_eq!(chats_count_label(1), "1 chat selected");
        assert_eq!(chats_count_label(4), "4 chats selected");
    }
}
