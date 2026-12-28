//! forum topics.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::chat_row::unread_badge;
use super::dialogs::TopicEditor;
use super::pressable::PressableDiv;
use super::shell::{DialogKind, QuillShell};
use super::*;
use crate::ui::chrome::bars::BarLine;
use crate::ui::scroll_bar::ScrollBarred as _;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr, tr_with};
use quill::local_path::sandboxed_display_path;
use quill::state::{Submit, SubmitView};
use quill::telegram::envelope::ForumTopic;
use quill::telegram::requests::TOPIC_ICON_COLORS;

impl QuillApp {
    /// Whether the open dialog's topic editor has a submit on its way: its
    /// answer lands in that editor, so the dialog must not be replaced.
    fn forum_editor_sending(&self) -> bool {
        self.admin
            .forum_manage_dialog
            .as_ref()
            .and_then(|dialog| dialog.editor.as_ref())
            .is_some_and(|editor| {
                editor
                    .submit
                    .is_sending(self.session().map(|session| &session.requests))
            })
    }

    /// Slice G2: open the forum-topic management dialog. While the open
    /// dialog's editor is sending, the same forum's dialog is kept (it moves
    /// to this window) and another forum's is refused with a note, so the
    /// answer is never lost and a retry never makes a duplicate topic.
    /// `false` when it was refused.
    pub(super) fn open_forum_manage_dialog(
        &mut self,
        chat_id: ChatId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.forum_editor_sending() {
            let same = self
                .admin
                .forum_manage_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.chat_id == chat_id);
            if !same {
                self.set_note(StatusNote::silent(tr(
                    keys::Q_PEOPLE_REQUEST_ALREADY_IN_FLIGHT,
                )));
                cx.notify();
                return false;
            }
            self.open_box(DialogKind::ForumManage);
            cx.notify();
            return true;
        }
        self.admin.forum_manage_dialog = Some(ForumManageDialog::new(window, cx, chat_id));
        self.open_box(DialogKind::ForumManage);
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.refresh_forum_topics(chat_id);
        }
        cx.notify();
        true
    }

    /// Esc, the backdrop or the close button: a create or save still out
    /// is kept, so its answer or refusal is still told.
    pub(super) fn close_forum_manage_dialog(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.admin.forum_manage_dialog.take().and_then(|d| d.editor) {
            self.keep_closed_topic_send(editor);
        }
        cx.notify();
    }

    /// Open the manage dialog straight on the topic editor (the topic
    /// menu's "Edit Topic", the header's "New Topic").
    pub(super) fn open_forum_topic_editor(
        &mut self,
        chat_id: ChatId,
        topic_id: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The box open for another forum (the main window's, say) is not
        // this one: the topic is made or renamed in the forum asked for.
        if self
            .admin
            .forum_manage_dialog
            .as_ref()
            .is_none_or(|dialog| dialog.chat_id != chat_id)
        {
            if !self.open_forum_manage_dialog(chat_id, window, cx) {
                return;
            }
        } else {
            // The same forum's box, maybe open in another window: it moves
            // to the window that asked, as a new box would open there.
            self.open_box(DialogKind::ForumManage);
        }
        self.begin_topic_editor(topic_id, window, cx);
    }

    /// Start the editor for a new topic (`None`) or an existing one: the
    /// name and icon of the topic fill the form; a new topic gets the next
    /// of tdesktop's six colors.
    pub(super) fn begin_topic_editor(
        &mut self,
        topic_id: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat_id) = self.admin.forum_manage_dialog.as_ref().map(|d| d.chat_id) else {
            return;
        };
        let topics = self
            .session()
            .map(|s| s.ordered_forum_topics(chat_id))
            .unwrap_or_default();
        // A save is on its way: its answer lands in this editor, so a new
        // form must not replace it (the duplicate would send again).
        if self.forum_editor_sending() {
            return;
        }
        let existing = topic_id.and_then(|id| topics.iter().find(|t| t.forum_topic_id == id));
        let (name, color, emoji) = match existing {
            Some(topic) => (
                topic.name.clone(),
                topic.icon_color,
                topic.icon_custom_emoji_id,
            ),
            None => (
                String::new(),
                TOPIC_ICON_COLORS
                    .get(topics.len() % TOPIC_ICON_COLORS.len())
                    .copied()
                    .unwrap_or_default(),
                0,
            ),
        };
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.load_forum_topic_icons();
            // The list may be cached already: its thumbnails come now
            // (a list still loading downloads them when it lands).
            live.driver.download_forum_topic_icons();
        }
        if let Some(dialog) = self.admin.forum_manage_dialog.as_mut() {
            dialog.name_input.update(cx, |input, cx| {
                input.set_value(name, window, cx);
            });
            dialog.editor = Some(TopicEditor {
                target: topic_id,
                color,
                icon_emoji: emoji,
                submit: Submit::default(),
            });
        }
        cx.notify();
    }

    /// Clicking the icon preview picks the next color, while the topic is
    /// new and has no custom emoji (tdesktop `ChooseNextColorId`).
    fn cycle_topic_editor_color(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self
            .admin
            .forum_manage_dialog
            .as_mut()
            .and_then(|d| d.editor.as_mut())
            .filter(|e| e.target.is_none() && e.icon_emoji == 0)
        {
            editor.color = next_topic_color(editor.color);
        }
        cx.notify();
    }

    fn set_topic_editor_emoji(&mut self, custom_emoji_id: i64, cx: &mut Context<Self>) {
        if let Some(editor) = self
            .admin
            .forum_manage_dialog
            .as_mut()
            .and_then(|d| d.editor.as_mut())
        {
            editor.icon_emoji = custom_emoji_id;
        }
        cx.notify();
    }

    /// Leave the editor without sending anything. While its create or save
    /// is out, Cancel waits (as the welcome editor's does): the answer and
    /// any refusal land in this editor, and a closed one would let New
    /// Topic send a duplicate.
    fn cancel_topic_editor(&mut self, cx: &mut Context<Self>) {
        if self.forum_editor_sending() {
            return;
        }
        if let Some(dialog) = self.admin.forum_manage_dialog.as_mut() {
            dialog.editor = None;
        }
        cx.notify();
    }

    /// Create or save the topic (`createForumTopic` / `editForumTopic`
    /// with the chosen icon); an empty name is refused up front.
    pub(super) fn submit_topic_editor(&mut self, cx: &mut Context<Self>) {
        let Some((chat_id, editor, name)) = self.admin.forum_manage_dialog.as_ref().and_then(|d| {
            Some((
                d.chat_id,
                d.editor.clone()?,
                d.name_input.read(cx).value().trim().to_string(),
            ))
        }) else {
            return;
        };
        if name.is_empty() {
            self.set_note(StatusNote::error(tr(
                keys::Q_PEOPLE_TOPIC_NAME_CANNOT_BE_EMPTY,
            )));
            cx.notify();
            return;
        }
        let general = editor.target.is_some_and(|id| {
            self.session().is_some_and(|s| {
                s.threads
                    .forum_topics
                    .get(&chat_id.0)
                    .is_some_and(|topics| {
                        topics
                            .iter()
                            .any(|t| t.forum_topic_id == id && t.is_general)
                    })
            })
        });
        if editor
            .submit
            .is_sending(self.session().map(|session| &session.requests))
        {
            return;
        }
        let sent = match self.live.as_mut() {
            Some(live) => {
                let result = match editor.target {
                    None => live.driver.create_forum_topic_with_icon(
                        chat_id,
                        &name,
                        editor.color,
                        editor.icon_emoji,
                    ),
                    // The General topic only has a name.
                    Some(id) if general => live.driver.edit_forum_topic(chat_id, id, &name),
                    Some(id) => live.driver.edit_forum_topic_with_icon(
                        chat_id,
                        id,
                        &name,
                        editor.icon_emoji,
                    ),
                };
                match (result, editor.target) {
                    (Ok(Some(id)), _) => Ok(id),
                    (_, None) => Err(StatusNote::error(tr(keys::Q_PEOPLE_COULD_NOT_CREATE_TOPIC))),
                    (_, Some(_)) => Err(StatusNote::error(tr(keys::Q_PEOPLE_COULD_NOT_SAVE_TOPIC))),
                }
            }
            None => Err(StatusNote::info(tr(
                keys::Q_PEOPLE_TOPICS_NEED_A_LIVE_CONNECTION,
            ))),
        };
        match sent {
            // The editor stays, saving: it closes when TDLib answers and
            // keeps the typed name and icon when it refuses.
            Ok(id) => {
                if let Some(editor) = self
                    .admin
                    .forum_manage_dialog
                    .as_mut()
                    .and_then(|dialog| dialog.editor.as_mut())
                {
                    editor.submit = Submit::sent(vec![id]);
                }
            }
            Err(note) => self.set_note(note),
        }
        cx.notify();
    }

    /// The topic editor leaves its Sending stage on TDLib's answer.
    pub(in crate::ui) fn settle_topic_editor(&mut self, cx: &mut Context<Self>) {
        self.settle_closed_topic_sends(cx);
        let requests = self.session().map(|session| &session.requests);
        let Some((view, target)) = self
            .admin
            .forum_manage_dialog
            .as_ref()
            .and_then(|dialog| dialog.editor.as_ref())
            .map(|editor| (editor.submit.view(requests), editor.target))
        else {
            return;
        };
        match view {
            SubmitView::Done => {
                if let Some(dialog) = self.admin.forum_manage_dialog.as_mut() {
                    dialog.editor = None;
                }
                self.set_note(StatusNote::silent(tr(if target.is_none() {
                    keys::Q_PEOPLE_TOPIC_CREATED
                } else {
                    keys::Q_PEOPLE_TOPIC_SAVED
                })));
                cx.notify();
            }
            SubmitView::Failed(reason) => {
                if let Some(editor) = self
                    .admin
                    .forum_manage_dialog
                    .as_mut()
                    .and_then(|dialog| dialog.editor.as_mut())
                    && editor.submit.keep_failure(reason)
                {
                    cx.notify();
                }
            }
            SubmitView::Editing | SubmitView::Sending => {}
        }
    }

    /// Slice G2: one-shot forum-topic action (close/reopen,
    /// pin/unpin, delete, hide/show General).
    pub(super) fn forum_topic_action(
        &mut self,
        chat_id: ChatId,
        topic_id: i32,
        action: ForumTopicAction,
        cx: &mut Context<Self>,
    ) {
        if action == ForumTopicAction::Delete {
            self.open_group_confirm(
                crate::ui::dialogs::group_confirm::GroupConfirmAction::DeleteForumTopic {
                    chat_id,
                    forum_topic_id: topic_id,
                },
                cx,
            );
            return;
        }
        if let Some(live) = self.live.as_mut() {
            let result = match action {
                ForumTopicAction::Close => live
                    .driver
                    .toggle_forum_topic_closed(chat_id, topic_id, true),
                ForumTopicAction::Reopen => live
                    .driver
                    .toggle_forum_topic_closed(chat_id, topic_id, false),
                ForumTopicAction::Pin => live
                    .driver
                    .toggle_forum_topic_pinned(chat_id, topic_id, true),
                ForumTopicAction::Unpin => live
                    .driver
                    .toggle_forum_topic_pinned(chat_id, topic_id, false),
                ForumTopicAction::Delete => return,
                ForumTopicAction::HideGeneral => {
                    live.driver.toggle_general_forum_topic_hidden(chat_id, true)
                }
                ForumTopicAction::ShowGeneral => live
                    .driver
                    .toggle_general_forum_topic_hidden(chat_id, false),
            };
            match result {
                // The topic list refetches after the server confirms
                // (the render path reloads when the cache is dropped).
                Ok(_) => {
                    self.set_note(StatusNote::silent(tr(keys::Q_PEOPLE_TOPIC_UPDATED)));
                }
                Err(_) => {
                    self.set_note(StatusNote::error(tr(keys::Q_PEOPLE_COULD_NOT_UPDATE_TOPIC)))
                }
            }
        } else {
            self.set_note(StatusNote::info(tr(
                keys::Q_PEOPLE_TOPICS_NEED_A_LIVE_CONNECTION,
            )));
        }
        cx.notify();
    }

    /// kit Phase 2 (redo): forum manage hosted in a kit `Dialog` via
    /// `window.open_dialog`. Esc / backdrop / ✕ clear state via `on_close`.
    pub(super) fn build_forum_manage_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::ForumManage, |this, _, cx| {
                this.close_forum_manage_dialog(cx);
            });
        app.update(cx, |this, _| {
            let Some(dialog_state) = this.admin.forum_manage_dialog.as_ref() else {
                return dialog.overlay(true).on_close(on_close);
            };
            let editor = dialog_state.editor.as_ref();
            let title = match editor {
                None => tr(keys::RIGHTS_GROUP_TOPICS),
                Some(e) if e.target.is_none() => tr(keys::FORUM_TOPIC_NEW),
                Some(_) => tr(keys::FORUM_TOPIC_EDIT),
            };
            let dialog = dialog
                .overlay(true)
                .title(crate::ui::shell::dialog_title(title));
            let app = app.clone();
            dialog
                .content(crate::ui::shell::scrollable_dialog_content(
                    move |content, _, cx| {
                        // Built where it is drawn, so any number of draws gets
                        // the body (the closure is `Fn`).
                        let body = app.update(cx, |this, cx| this.forum_manage_body(cx));
                        content.child(body)
                    },
                ))
                .on_close(on_close)
        })
    }

    /// The body of the manage dialog: the topic list, or the editor form
    /// while one is open.
    fn forum_manage_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog_state) = self.admin.forum_manage_dialog.as_ref() else {
            return div().into_any_element();
        };
        let chat_id = dialog_state.chat_id;
        let editor = dialog_state.editor.clone();
        let this = self;
        match editor {
            Some(editor) => this.topic_editor_body(&editor, cx),
            None => {
                let topics: Vec<ForumTopic> = this
                    .session()
                    .map(|session| session.ordered_forum_topics(chat_id))
                    .unwrap_or_default();
                let mut list = div()
                    .id("g2-topic-list")
                    .debug_selector(|| "forum-manage-list".into())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .with_scrollbar();
                for topic in &topics {
                    list = list.child(this.forum_topic_manage_row(chat_id, topic, cx));
                }
                list = list.children(this.forum_topics_tail(chat_id, gpui_kit::Axis::Vertical, cx));
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div().flex().justify_end().child(
                            Button::new("g2-topic-new")
                                .label(tr(keys::FORUM_TOPIC_NEW))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.begin_topic_editor(None, window, cx);
                                })),
                        ),
                    )
                    .child(list)
                    .into_any_element()
            }
        }
    }

    /// The create / edit form (tdesktop `EditForumTopicBox`): the icon
    /// preview next to the name, then the icon choices, then the buttons.
    fn topic_editor_body(&self, editor: &TopicEditor, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = self.admin.forum_manage_dialog.as_ref() else {
            return div().into_any_element();
        };
        let session = self.session();
        let name = dialog.name_input.read(cx).value().to_string();
        let roots = self.media_display_roots();
        let sticker_for = |id: i64| {
            session.and_then(|s| {
                s.threads
                    .forum_topic_icons
                    .items()
                    .iter()
                    .find(|sticker| sticker.custom_emoji_id == Some(id))
            })
        };
        let path_for = |sticker: &quill::telegram::envelope::StickerItem| {
            sticker
                .display_file_id()
                .and_then(|id| session.and_then(|s| s.media.files.get(&id.0)))
                .and_then(|file| file.usable_path())
                .and_then(|path| sandboxed_display_path(path, &roots))
        };
        let tile = |selected: bool| {
            let base = div()
                .size(px(40.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md();
            if selected {
                base.bg(cx.theme().primary.opacity(0.25))
            } else {
                base
            }
        };
        let visual = |emoji: i64, size: f32| -> AnyElement {
            match sticker_for(emoji) {
                Some(sticker) if emoji != 0 => match path_for(sticker) {
                    Some(path) => img(path)
                        .w(px(size))
                        .h(px(size))
                        .object_fit(ObjectFit::Contain)
                        .into_any_element(),
                    None => div()
                        .text_size(px(size * 0.7))
                        .child(sticker.emoji.clone())
                        .into_any_element(),
                },
                _ => letter_icon(&name, editor.color, size),
            }
        };
        let changeable = editor.target.is_none() && editor.icon_emoji == 0;
        let mut grid = div()
            .id("topic-icon-grid")
            .flex()
            .flex_wrap()
            .gap_1()
            .max_h(px(200.))
            .overflow_y_scroll()
            .with_scrollbar()
            .role(Role::List)
            .aria_label(tr(keys::Q_PEOPLE_TOPIC_ICONS))
            .child(
                tile(editor.icon_emoji == 0)
                    .id("topic-icon-default")
                    .pressable(cx.theme())
                    .role(Role::Button)
                    .aria_label(tr(keys::Q_PEOPLE_DEFAULT_ICON))
                    .tab_index(0)
                    .on_click(cx.listener(|this, _, _, cx| this.set_topic_editor_emoji(0, cx)))
                    .child(letter_icon(&name, editor.color, 28.)),
            );
        for (ix, sticker) in session
            .map(|s| s.threads.forum_topic_icons.items())
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let Some(id) = sticker.custom_emoji_id else {
                continue;
            };
            grid = grid.child(
                tile(editor.icon_emoji == id)
                    .id(("topic-icon", ix))
                    .pressable(cx.theme())
                    .role(Role::Button)
                    .aria_label(if sticker.emoji.is_empty() {
                        tr(keys::Q_PEOPLE_TOPIC_ICON).to_string()
                    } else {
                        tr_with(
                            keys::Q_PEOPLE_TOPIC_ICON_2,
                            &[("emoji", &sticker.emoji.to_string())],
                        )
                    })
                    .tab_index(0)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_topic_editor_emoji(id, cx);
                    }))
                    .child(visual(id, 28.)),
            );
        }
        let loading = session.is_some_and(|s| s.threads.forum_topic_icons.shows_loading());
        let creating = editor.target.is_none();
        let sending = editor
            .submit
            .is_sending(session.map(|session| &session.requests));
        let refused = match &editor.submit {
            Submit::Failed(reason) => Some(tr_with(
                keys::Q_PEOPLE_COULDNT_SAVE_REASON,
                &[("reason", reason)],
            )),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("topic-icon-preview")
                            .size(px(44.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .role(Role::Button)
                            .aria_label(if changeable {
                                tr(keys::Q_PEOPLE_CHANGE_ICON_COLOR)
                            } else {
                                tr(keys::Q_PEOPLE_TOPIC_ICON)
                            })
                            .when(changeable, |this| {
                                this.pressable(cx.theme()).tab_index(0).on_click(
                                    cx.listener(|this, _, _, cx| this.cycle_topic_editor_color(cx)),
                                )
                            })
                            .child(visual(editor.icon_emoji, 36.)),
                    )
                    .child(
                        div().flex_1().child(
                            Textarea::new(&dialog.name_input)
                                .aria_label(tr(keys::FORUM_TOPIC_TITLE))
                                .h(px(36.)),
                        ),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(keys::FORUM_CHOOSE_TITLE_AND_ICON)),
            )
            .child(grid)
            .when(loading, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(keys::Q_PEOPLE_LOADING_ICONS)),
                )
            })
            .when_some(refused, |this, line| {
                this.child(
                    div()
                        .id("topic-editor-refused")
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(line),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("topic-editor-cancel")
                            .label(tr(keys::CANCEL))
                            .ghost()
                            .disabled(sending)
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_topic_editor(cx))),
                    )
                    .child(
                        Button::new("topic-editor-save")
                            .label(if creating {
                                tr(keys::CREATE_GROUP_CREATE)
                            } else {
                                tr(keys::SETTINGS_SAVE)
                            })
                            .primary()
                            .loading(sending)
                            .disabled(sending)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_topic_editor(cx))),
                    ),
            )
            .into_any_element()
    }

    /// Slice G2: one topic row in the management dialog — name +
    /// state badges and the applicable actions (General only gets
    /// Hide/Show).
    pub(super) fn forum_topic_manage_row(
        &self,
        chat_id: ChatId,
        topic: &ForumTopic,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let topic_id = topic.forum_topic_id;
        let mut badges = String::new();
        if topic.is_general {
            badges.push_str(tr(keys::Q_PEOPLE_GENERAL_2));
        }
        if topic.is_closed {
            badges.push_str(tr(keys::Q_PEOPLE_CLOSED_2));
        }
        if topic.is_pinned {
            badges.push_str(tr(keys::Q_PEOPLE_PINNED_2));
        }
        let row = div()
            .debug_selector(move || format!("forum-manage-row-{topic_id}"))
            .flex()
            .flex_col()
            .w_full()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(super::subsection_tabs::topic_icon(topic, 22., cx))
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_medium()
                            .child(topic.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(badges.trim_start_matches(" · ").to_string()),
                    ),
            );
        let mut actions = div().flex().flex_wrap().gap_1();
        actions = actions.child(
            Button::new(format!("g2-topic-rename-{topic_id}"))
                .label(tr(keys::GROUP_INVITE_CONTEXT_EDIT))
                .ghost()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin_topic_editor(Some(topic_id), window, cx);
                })),
        );
        if topic.is_general {
            let hide_label = if topic.is_hidden {
                tr(keys::Q_PEOPLE_SHOW)
            } else {
                tr(keys::Q_PEOPLE_HIDE)
            };
            let hide_action = if topic.is_hidden {
                ForumTopicAction::ShowGeneral
            } else {
                ForumTopicAction::HideGeneral
            };
            actions = actions.child(
                Button::new(format!("g2-topic-hide-{topic_id}"))
                    .label(hide_label)
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.forum_topic_action(chat_id, topic_id, hide_action, cx);
                    })),
            );
        } else {
            let close_label = if topic.is_closed {
                tr(keys::Q_PEOPLE_REOPEN)
            } else {
                tr(keys::Q_PEOPLE_CLOSE_TOPIC)
            };
            let close_action = if topic.is_closed {
                ForumTopicAction::Reopen
            } else {
                ForumTopicAction::Close
            };
            let pin_label = if topic.is_pinned {
                tr(keys::Q_PEOPLE_UNPIN)
            } else {
                tr(keys::CONTEXT_PIN_MSG)
            };
            let pin_action = if topic.is_pinned {
                ForumTopicAction::Unpin
            } else {
                ForumTopicAction::Pin
            };
            for (id, label, action_kind) in [
                ("close", close_label, close_action),
                ("pin", pin_label, pin_action),
                (
                    "delete",
                    tr(keys::FORUM_TOPIC_DELETE),
                    ForumTopicAction::Delete,
                ),
            ] {
                actions = actions.child(
                    Button::new(format!("g2-topic-{id}-{topic_id}"))
                        .label(label)
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.forum_topic_action(chat_id, topic_id, action_kind, cx);
                        })),
                );
            }
        }
        row.child(actions).into_any_element()
    }

    /// Phase 5.1: strip shown above a topic's history — back to the topic
    /// list plus the topic name (and its unread count).
    pub(super) fn forum_topic_strip(
        &self,
        info: &ForumTopic,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // kit Phase 4: the unread count badges the topic name via the
        // kit `Badge`.
        let unread = info.unread_count;
        let topic_name = info.name.clone();
        div()
            .id("forum-topic-strip")
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .bg(cx.theme().sidebar)
            .map(|this| self.bar_frame(this, BarLine::Under, cx))
            .child(
                Button::new("forum-topic-back")
                    .label(tr(keys::Q_PEOPLE_TOPICS))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.deselect_topic_ui(cx);
                    })),
            )
            .child(
                Button::new("forum-topic-info-toggle")
                    .icon(gpui_kit::assets::IconName::Info)
                    .ghost()
                    .tooltip(tr(keys::Q_PEOPLE_TOPIC_INFO))
                    .accessibility_label(tr(keys::Q_PEOPLE_TOPIC_INFO))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.chat_ui.info_card.toggle_topic();
                        cx.notify();
                    })),
            )
            .child({
                let name = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(div().font_semibold().child(topic_name))
                    .when(
                        info.is_general && !info.name.eq_ignore_ascii_case("general"),
                        |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(tr(keys::Q_PEOPLE_GENERAL)),
                            )
                        },
                    )
                    .when(info.is_pinned, |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::SR_CHAT_PINNED)),
                        )
                    })
                    .when(info.is_closed, |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr(keys::Q_PEOPLE_CLOSED)),
                        )
                    });
                if unread > 0 {
                    unread_badge(name.into_any_element(), unread, false)
                } else {
                    name.into_any_element()
                }
            })
            .when_some(self.forum_topic_notify_button(info, cx), |this, btn| {
                this.child(btn)
            })
    }
}

/// The color after `current` in tdesktop's list (`ChooseNextColorId`
/// without the randomness, so a click always changes the color).
fn next_topic_color(current: i32) -> i32 {
    let at = TOPIC_ICON_COLORS.iter().position(|c| *c == current);
    TOPIC_ICON_COLORS
        .get(at.map_or(0, |i| (i + 1) % TOPIC_ICON_COLORS.len()))
        .copied()
        .unwrap_or(current)
}

/// The first letter of a topic name for its round icon; "#" when the
/// name has none yet.
pub(super) fn topic_letter(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "#".to_string())
}

/// A colored round icon with the topic name's first letter.
fn letter_icon(name: &str, color: i32, size: f32) -> AnyElement {
    let fill: Hsla = if color > 0 {
        rgb(color as u32).into()
    } else {
        accent().into()
    };
    div()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(fill)
        .text_color(gpui_kit::white())
        .text_size(px(size * 0.5))
        .font_semibold()
        .child(topic_letter(name))
        .into_any_element()
}

crate::ui::shell::register_dialogs! {
    ForumManage => DialogSpec::new(
        5200,
        |app| app.admin.forum_manage_dialog.is_some(),
        QuillApp::build_forum_manage_dialog,
    )
    .close(|app, _, cx| app.close_forum_manage_dialog(cx)),
}

mod closed_sends;
mod forum_topic_row;
mod forum_topics_pane;
mod topic_notify;
mod topic_paging;
pub(super) use closed_sends::ClosedTopicSend;

#[cfg(test)]
mod forum_editor_tests {
    use super::{next_topic_color, topic_letter};
    use quill::telegram::requests::TOPIC_ICON_COLORS;

    #[test]
    fn colors_cycle_through_the_six_defaults() {
        let mut color = TOPIC_ICON_COLORS[0];
        let mut seen = Vec::new();
        for _ in 0..6 {
            seen.push(color);
            color = next_topic_color(color);
        }
        assert_eq!(color, TOPIC_ICON_COLORS[0]);
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 6);
        // An unknown color (an older topic) starts the cycle over.
        assert_eq!(next_topic_color(1), TOPIC_ICON_COLORS[0]);
    }

    #[test]
    fn the_icon_letter_skips_symbols() {
        assert_eq!(topic_letter("  ideas"), "I");
        assert_eq!(topic_letter("\u{1f525} news"), "N");
        assert_eq!(topic_letter(""), "#");
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "topic_editor_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "forum_scroll_tests.rs"]
mod forum_scroll_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "forum_topics_pane_tests.rs"]
mod forum_topics_pane_tests;
