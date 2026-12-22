//! Methods moved out of `message_menu_ui.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::status_note::StatusNote;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// The "Save to..." page: Profile, Saved Messages, Downloads
    /// (`lng_context_save_music_*`).
    pub(in crate::ui) fn menu_save_to_rows(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        cx: &mut Context<Self>,
    ) -> Vec<MenuRow> {
        let Some(session) = self.session() else {
            return Vec::new();
        };
        let message = session.loaded_message(chat_id, message_id);
        let Some(target) = message.and_then(|m| {
            media_target(quill::telegram::envelope::effective_content(
                &m.content,
                m.ephemeral.as_ref(),
            ))
        }) else {
            return Vec::new();
        };
        let saved = session.is_saved_messages(chat_id);
        // tdesktop hides "Profile" for a song that is already saved.
        let in_profile = session.profile_audio_known(target.file_id) == Some(true);
        let mut rows = Vec::new();
        if !in_profile {
            rows.push(menu_row(
                1,
                IconName::User,
                "menu-save-to-profile",
                tr(keys::CONTEXT_SAVE_MUSIC_PROFILE),
                false,
                &self.frame.menu.items,
                cx,
                {
                    let target = target.clone();
                    move |this, _, cx| {
                        if let Some(live) = this.live.as_mut() {
                            this.screen.connection.set_note_for(
                                &this.screen.windows,
                                match live.driver.save_audio_to_profile(
                                    target.file_id,
                                    target.duration,
                                    &target.title,
                                    &target.performer,
                                    &target.file_name,
                                ) {
                                    Ok(_) => StatusNote::silent(tr(keys::SAVED_MUSIC_ADDED)),
                                    Err(_) => {
                                        StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SAVE_TO_YOUR))
                                    }
                                },
                            );
                        } else {
                            this.set_note(StatusNote::info(tr(
                                keys::Q_CHAT_DEMO_SAVING_TO_THE_PROFILE,
                            )));
                        }
                        this.close_message_menu();
                        cx.notify();
                    }
                },
            ));
        }
        // Saving there is a forward, which a secret chat does not allow.
        if !saved && !session.is_secret_chat(chat_id) {
            rows.push(menu_row(
                2,
                IconName::Bookmark,
                "menu-save-to-saved",
                tr(keys::CONTEXT_SAVE_MUSIC_SAVED),
                false,
                &self.frame.menu.items,
                cx,
                move |this, _, cx| {
                    let me = this.session().and_then(|s| s.my_user_id);
                    let draft = quill::composer::ForwardDraft::from_message(
                        chat_id,
                        quill::ids::TopicId::None,
                        message_id,
                        false,
                    );
                    match (this.live.as_mut(), me, draft) {
                        (Some(live), Some(me), Some(draft)) => {
                            this.screen.connection.set_note_for(
                                &this.screen.windows,
                                match live.driver.forward_messages(ChatId(me), &draft) {
                                    Ok(_) => {
                                        StatusNote::info(tr(keys::Q_CHAT_SAVED_TO_SAVED_MESSAGES))
                                    }
                                    Err(_) => {
                                        StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SAVE_TO_SAVED))
                                    }
                                },
                            );
                        }
                        // Connected, but the account's own id is not known
                        // yet or the message cannot be forwarded: an error,
                        // not the demo's note.
                        (Some(_), _, _) => {
                            this.set_note(StatusNote::error(tr(
                                keys::Q_CHAT_COULD_NOT_SAVE_TO_SAVED,
                            )));
                        }
                        (None, _, _) => {
                            this.set_note(StatusNote::info(tr(
                                keys::Q_CHAT_DEMO_SAVED_MESSAGES_NEEDS_LIVE,
                            )));
                        }
                    }
                    this.close_message_menu();
                    cx.notify();
                },
            ));
        }
        rows.push(menu_row(
            3,
            IconName::Download,
            "menu-save-to-downloads",
            tr(keys::CONTEXT_SAVE_MUSIC_FOLDER),
            false,
            &self.frame.menu.items,
            cx,
            move |this, _, cx| {
                this.save_message_media_as(chat_id, message_id, cx);
                this.close_message_menu();
                cx.notify();
            },
        ));
        // `lng_context_save_music_about`, under a separator.
        rows.push(menu_separator(4));
        rows.push(info_row(
            5,
            "menu-save-to-about",
            None,
            tr(keys::CONTEXT_SAVE_MUSIC_ABOUT),
        ));
        rows
    }

    /// The up-to-three people the row shows, reactors first.
    pub(super) fn audience_faces(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> Vec<MessageSender> {
        let Some(audience) = self
            .session()
            .and_then(|s| s.messages.message_audience.as_ref())
            .filter(|a| a.chat_id == chat_id && a.message_id == message_id)
        else {
            return Vec::new();
        };
        let mut faces: Vec<MessageSender> = Vec::new();
        if let Some(page) = audience.reactions.ready() {
            faces.extend(page.reactions.iter().map(|r| r.sender));
        }
        if let Some(viewers) = audience.viewers.ready() {
            faces.extend(
                viewers
                    .iter()
                    .map(|v| MessageSender::User { user_id: v.user_id }),
            );
        }
        let mut unique = Vec::new();
        for face in faces {
            if !unique.contains(&face) {
                unique.push(face);
            }
            if unique.len() == 3 {
                break;
            }
        }
        unique
    }

    /// The "N Seen" / "N Reacted" row of a group, or the read-date line of
    /// a private chat, followed by the date lines.
    pub(in crate::ui) fn menu_audience_rows(
        &self,
        chat_id: ChatId,
        message: &quill::state::HistoryMessage,
        cx: &mut Context<Self>,
    ) -> Vec<MenuRow> {
        let mut rows = Vec::new();
        let Some(session) = self.session() else {
            return rows;
        };
        let message_id = message.id;
        // tdesktop's AddWhoReactedAction puts a private chat's date line
        // above the read time; a group's reactors row comes first.
        let private_user = session
            .chats
            .get(&chat_id.0)
            .and_then(|chat| match chat.kind {
                quill::telegram::envelope::ChatKind::Private { user_id } => Some(user_id.0),
                _ => None,
            });
        let private = private_user.is_some();
        let (date_order, audience_order) = if private {
            (order::AUDIENCE, order::PRIVATE_READ)
        } else {
            (order::SENT, order::AUDIENCE)
        };
        let kind = seen_kind(quill::telegram::envelope::effective_content(
            &message.content,
            message.ephemeral.as_ref(),
        ));
        let now = quill::local_time::civil_local(quill::local_time::now_unix());
        let audience = session
            .messages
            .message_audience
            .as_ref()
            .filter(|a| a.chat_id == chat_id && a.message_id == message_id);
        if let Some(audience) = audience {
            // A private chat: the other side's read time.
            if let Audience::Ready(read) = &audience.read_date {
                rows.push(self.read_date_row(audience_order, private_user, *read, &now, cx));
            } else if audience.viewers.is_loading() || audience.reactions.is_loading() {
                rows.push(info_row(
                    audience_order,
                    "menu-seen-loading",
                    Some(IconName::Eye),
                    tr(keys::Q_CHAT_LOADING),
                ));
            }
            let seen = audience.viewers.ready().map(|v| v.len());
            let reacted = audience
                .reactions
                .ready()
                .map(|p| p.total_count.max(0) as usize);
            let label = match (seen, reacted) {
                (Some(seen), Some(reacted)) if reacted > 0 && seen > 0 && reacted <= seen => {
                    Some(tr_with(
                        keys::Q_CHAT_REACTED,
                        &[
                            ("reacted", &reacted.to_string()),
                            ("seen", &seen.to_string()),
                        ],
                    ))
                }
                (_, Some(reacted)) if reacted > 0 => Some(reacted_label(reacted)),
                (Some(seen), _) => Some(seen_label(kind, seen)),
                _ => None,
            };
            if let Some(label) = label {
                let faces = self.audience_faces(chat_id, message_id);
                let roots = self.media_display_roots();
                let avatars: Vec<(String, Option<PathBuf>)> = faces
                    .iter()
                    .map(|face| super::super::history::reactor_avatar(face, Some(session), &roots))
                    .collect();
                let row_hover = cx.theme().accent;
                rows.push((
                    audience_order,
                    div()
                        .id("menu-audience")
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .py_1p5()
                        .rounded_md()
                        .cursor_pointer()
                        .text_sm()
                        .text_color(text_menu())
                        .hover(|style| style.bg(row_hover))
                        .menu_key_target(row_key(audience_order), &self.frame.menu.items, cx)
                        .role(gpui_kit::Role::MenuItem)
                        .aria_label(label.clone())
                        .child(Icon::new(IconName::Eye).size(px(16.)))
                        .child(label)
                        .child(div().flex().items_center().ml_auto().children(
                            avatars.into_iter().enumerate().map(|(ix, (name, photo))| {
                                div()
                                    .when(ix > 0, |this| this.ml(px(-6.)))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(bg_canvas())
                                    .child(super::super::message_text::kit_avatar_element(
                                        &name,
                                        photo.as_deref(),
                                        px(18.),
                                    ))
                            }),
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.message_ui
                                .menu
                                .show_page(MessageMenuPage::Audience { tab: None });
                            cx.notify();
                        }))
                        .into_any_element(),
                ));
            }
        }
        // One date line, as tdesktop's AddWhenEditedForwardedAuthorActionHelper:
        // a forward shows its original date (add_origin_rows), an edited
        // message its edit date, and only a plain message the sent date.
        let forwarded = message.forward_info.is_some() || message.extras.import_info.is_some();
        if message.date > 0 && message_id.0 > 0 && !message.pending() && !forwarded {
            if message.extras.edit_date > 0 {
                let edited = quill::local_time::civil_local(i64::from(message.extras.edit_date));
                rows.push(info_row(
                    date_order,
                    "menu-edited",
                    Some(IconName::Pencil),
                    quill::message_menu::edited_label(&edited, &now),
                ));
            } else {
                let sent = quill::local_time::civil_local(i64::from(message.date));
                rows.push(info_row(
                    date_order,
                    "menu-sent",
                    None,
                    quill::message_menu::sent_label(&sent, &now),
                ));
            }
        }
        rows
    }

    /// Right-click on a reaction chip: the menu opens on the reactor list
    /// of that reaction (tdesktop `ShowWhoReactedMenu`).
    pub(in crate::ui) fn open_reactors_menu(
        &mut self,
        menu: super::super::menu_states::MessageMenuState,
        reaction: ReactionType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_message_menu(menu, window, cx);
        let several = self
            .session()
            .and_then(|s| s.loaded_message(menu.chat_id, menu.message_id))
            .is_some_and(|m| m.reaction_chips().len() > 1);
        self.message_ui.menu.show_page(MessageMenuPage::Audience {
            tab: several.then(|| reaction.clone()),
        });
        if several && let Some(open) = self.message_ui.menu.open_mut() {
            open.first_tab = Some(reaction);
        }
        cx.notify();
    }

    /// Switch the "who reacted" tab; a tab loads its first page once.
    pub(super) fn select_audience_tab(
        &mut self,
        chat_id: ChatId,
        message_id: MessageId,
        tab: Option<ReactionType>,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut() {
            let _ = live
                .driver
                .fetch_reactors_tab(chat_id, message_id, tab.as_ref(), false);
        }
        self.message_ui
            .menu
            .show_page(MessageMenuPage::Audience { tab });
        cx.notify();
    }

    /// Start reporting messages (the menu's "Report", or the selection
    /// bar's): opens the dialog and sends the first `reportChat`.
    pub(in crate::ui) fn open_message_report(
        &mut self,
        chat_id: ChatId,
        message_ids: Vec<MessageId>,
        cx: &mut Context<Self>,
    ) {
        self.close_message_menu();
        // The flow is the session's: one report at a time, so it replaces
        // the one another window showed. The box shows in this window.
        self.open_box(DialogKind::MessageReport);
        if let Some(live) = self.live.as_mut() {
            if live
                .driver
                .report_messages(chat_id, &message_ids, "", "", None)
                .is_err()
            {
                self.set_note(StatusNote::error(tr(
                    keys::Q_CHAT_COULD_NOT_START_THE_REPORT,
                )));
            }
        } else if let Some(session) = self.demo_session.as_mut() {
            let request =
                session.request(quill::state::RequestPurpose::ReportMessages, Some(chat_id));
            session.begin_message_report(chat_id, message_ids, request);
        }
        cx.notify();
    }

    pub(in crate::ui) fn close_message_report(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The details text belongs to the flow that ends here.
        self.message_ui
            .menu_ui
            .report_text
            .update(cx, |input, cx| input.set_value("", window, cx));
        if let Some(live) = self.live.as_mut() {
            live.driver.session.clear_message_report();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.clear_message_report();
        }
        cx.notify();
    }

    pub(super) fn message_report_flow(&self) -> Option<quill::state::MessageReportFlow> {
        self.session()
            .and_then(|s| s.messages.message_report.clone())
    }

    /// The user chose a reason.
    pub(in crate::ui) fn pick_message_report_option(
        &mut self,
        option: ReportOption,
        cx: &mut Context<Self>,
    ) {
        let Some(flow) = self.message_report_flow() else {
            return;
        };
        let MessageReportStage::PickOption { title, options } = flow.stage.clone() else {
            return;
        };
        if let Some(live) = self.live.as_mut()
            && live
                .driver
                .report_messages(
                    flow.chat_id,
                    &flow.message_ids,
                    &option.id,
                    "",
                    Some((option.text.clone(), title, options)),
                )
                .is_err()
        {
            self.set_note(StatusNote::error(tr(
                keys::Q_CHAT_COULD_NOT_SEND_THE_REPORT,
            )));
        }
        cx.notify();
    }

    /// Send the details text (or skip an optional one).
    pub(in crate::ui) fn send_message_report_text(
        &mut self,
        skip: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(flow) = self.message_report_flow() else {
            return;
        };
        let MessageReportStage::TextRequired {
            option_id,
            is_optional,
        } = flow.stage.clone()
        else {
            return;
        };
        let text = if skip {
            String::new()
        } else {
            self.message_ui
                .menu_ui
                .report_text
                .read(cx)
                .value()
                .trim()
                .to_string()
        };
        if text.is_empty() && !is_optional {
            self.set_note(StatusNote::silent(tr(keys::Q_CHAT_ADD_A_COMMENT_TO_SEND)));
            cx.notify();
            return;
        }
        let sent = self.live.as_mut().map(|live| {
            live.driver
                .report_messages(flow.chat_id, &flow.message_ids, &option_id, &text, None)
        });
        match sent {
            Some(Err(_)) => self.set_note(StatusNote::error(tr(
                keys::Q_CHAT_COULD_NOT_SEND_THE_REPORT,
            ))),
            // The details stay typed when the send was refused: the flow is
            // still on `TextRequired` and the user presses Report again.
            Some(Ok(_)) | None => {
                self.message_ui
                    .menu_ui
                    .report_text
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn message_report_back(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = self.live.as_mut() {
            live.driver.session.message_report_back();
        } else if let Some(session) = self.demo_session.as_mut() {
            session.message_report_back();
        }
        cx.notify();
    }

    /// Telegram Desktop's report box (`ShowReportFlowBox`), step by step.
    pub(in crate::ui) fn build_message_report_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::MessageReport, |this, window, cx| {
                this.close_message_report(window, cx);
            });
        app.update(cx, |this, cx| {
            let dialog = dialog.overlay(true);
            let Some(flow) = this.message_report_flow() else {
                return dialog
                    .title(shell::dialog_title(tr(keys::Q_CHAT_REPORT)))
                    .on_close(on_close);
            };
            // A chat report (the chat menus) carries no message ids.
            let (report_title, subject) = if flow.message_ids.is_empty() {
                (tr(keys::Q_CHAT_REPORT_CHAT), "chat")
            } else {
                (tr(keys::REPORT_MESSAGE_TITLE), "message")
            };
            let close_button = |label: &'static str| {
                Button::new("message-report-close")
                    .label(label)
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_message_report(window, cx);
                        this.close_kit_dialog_if_done(DialogKind::MessageReport, window, cx);
                    }))
            };
            let back_button = (!flow.steps.is_empty()).then(|| {
                Button::new("message-report-back")
                    .label(tr(keys::Q_CHAT_BACK))
                    .ghost()
                    .on_click(cx.listener(|this, _, _, cx| this.message_report_back(cx)))
            });
            let mut body = div().flex().flex_col().gap_2().w(px(360.));
            let mut footer = div().flex().justify_end().gap_2();
            match &flow.stage {
                MessageReportStage::Checking(_) | MessageReportStage::Sending(_) => {
                    body = body.child(
                        div()
                            .text_sm()
                            .text_color(text_muted())
                            .child(tr(keys::Q_CHAT_REPORTING)),
                    );
                    footer = footer.child(close_button(tr(keys::CANCEL)));
                }
                MessageReportStage::PickOption { title, options } => {
                    body = body.child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(text_menu())
                            .child(if title.is_empty() {
                                tr_with(
                                    keys::Q_CHAT_WHY_ARE_YOU_REPORTING_THIS,
                                    &[("subject", subject)],
                                )
                            } else {
                                title.clone()
                            }),
                    );
                    for (index, option) in options.iter().enumerate() {
                        let picked = option.clone();
                        body = body.child(
                            div()
                                .id(("message-report-option", index as u64))
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .border_1()
                                .border_color(border())
                                .cursor_pointer()
                                .text_sm()
                                .text_color(text_menu())
                                .hover(|style| style.bg(cx.theme().accent))
                                .role(gpui_kit::Role::Button)
                                .aria_label(option.text.clone())
                                .child(option.text.clone())
                                .child(Icon::new(IconName::ChevronRight).size(px(14.)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.pick_message_report_option(picked.clone(), cx);
                                })),
                        );
                    }
                    if let Some(back) = back_button {
                        footer = footer.child(back);
                    }
                    footer = footer.child(close_button(tr(keys::CLOSE)));
                }
                MessageReportStage::TextRequired { is_optional, .. } => {
                    let is_optional = *is_optional;
                    if let Some(reason) = flow.steps.last().map(|step| &step.chosen) {
                        body = body.child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(text_menu())
                                .child(reason.clone()),
                        );
                    }
                    body = body
                        .child(div().text_xs().text_color(text_muted()).child(tr_with(
                            keys::Q_LEFTOVERS_REPORT_HELP_WITH,
                            &[("subject", subject)],
                        )))
                        .child(
                            Textarea::new(&this.message_ui.menu_ui.report_text)
                                .aria_label(if is_optional {
                                    tr(keys::Q_CHAT_ADD_COMMENT_OPTIONAL)
                                } else {
                                    tr(keys::Q_CHAT_ADD_COMMENT)
                                })
                                .h(px(72.)),
                        );
                    if let Some(back) = back_button {
                        footer = footer.child(back);
                    }
                    if is_optional {
                        footer = footer.child(
                            Button::new("message-report-skip")
                                .label(tr(keys::Q_CHAT_SKIP))
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send_message_report_text(true, window, cx);
                                })),
                        );
                    }
                    footer = footer.child(
                        Button::new("message-report-send")
                            .label(tr(keys::Q_CHAT_REPORT))
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send_message_report_text(false, window, cx);
                            })),
                    );
                }
                MessageReportStage::Reported => {
                    body = body.child(
                        div()
                            .text_sm()
                            .text_color(success())
                            .child(tr(keys::REPORT_THANKS)),
                    );
                    footer = footer.child(close_button(tr(keys::CLOSE)));
                }
                MessageReportStage::Failed(message) => {
                    body = body.child(div().text_sm().text_color(danger()).child(message.clone()));
                    footer = footer.child(close_button(tr(keys::CLOSE)));
                }
            }
            dialog
                .title(shell::dialog_title(report_title))
                .content(shell::one_shot_dialog_content(body.into_any_element()))
                .footer(footer)
                .on_close(on_close)
        })
    }
}
