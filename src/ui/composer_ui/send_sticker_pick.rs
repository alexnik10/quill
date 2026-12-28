//! Methods moved out of `composer_ui.rs` to keep files under 1000 lines.

use super::*;
use crate::ui::status_note::StatusNote;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    /// Send a picked sticker. True when it went to the open chat.
    pub(in crate::ui) fn send_sticker_pick(
        &mut self,
        file_id: FileId,
        emoji: String,
        width: i32,
        height: i32,
        thumb: Option<(FileId, i32, i32)>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.route_story_reply_sticker(file_id, &emoji, (width, height), thumb, cx) {
            return false;
        }
        if self.route_business_start_page_sticker(file_id, cx) {
            return false;
        }
        if self.route_poll_option_sticker(file_id, &emoji, (width, height), cx) {
            return false;
        }
        if self.premium_sticker_blocked(file_id, cx) {
            return false;
        }
        let chat_id = self.session().and_then(|session| session.open_chat_id());
        let Some(chat_id) = chat_id else {
            return false;
        };
        // Phase A1: slow-mode gate applies to sticker sends too.
        if self.slow_mode_blocked(chat_id, cx) {
            return false;
        }
        if self.deny_send(quill::send_rights::SendKind::Stickers, cx) {
            return false;
        }
        let reply = self.send_reply_for(chat_id, cx);
        let sent = if let Some(live) = self.live.as_mut() {
            let result = live.driver.send_sticker(
                chat_id,
                quill::telegram::requests::StickerSend {
                    file_id,
                    emoji: &emoji,
                    width,
                    height,
                    thumb,
                    reply_to: reply,
                    // Parity slice 4: the driver addresses the open topic
                    // from the session; the UI passes no topic.
                    topic_id: None,
                },
            );
            let ok = result.is_ok();
            self.set_note(if ok {
                StatusNote::silent(tr(keys::Q_CHAT_STICKER_SENT))
            } else {
                StatusNote::error(tr(keys::Q_CHAT_COULD_NOT_SEND_STICKER))
            });
            ok
        } else if self.demo_session.is_some() {
            self.apply_demo_sticker(chat_id, &emoji, file_id, reply);
            self.set_note(StatusNote::silent(tr(keys::Q_CHAT_STICKER_SENT)));
            true
        } else {
            false
        };
        if sent {
            self.consume_sent_reply(chat_id, cx);
            self.arm_send_fly(chat_id, file_id, cx);
        } else {
            // The chosen cell is not left for a later send.
            super::send_fly::forget_source();
        }
        cx.notify();
        sent
    }

    pub(in crate::ui) fn composer_edit_banner(
        &self,
        edit: &ComposerEdit,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // The line follows the live message: an edit elsewhere shows here.
        let preview = self
            .session()
            .and_then(|session| session.edit_target_text(edit))
            .map(|formatted| formatted.text)
            .unwrap_or_default();
        let saving =
            self.chat_ui.edit_sending().is_some() || self.chat_ui.save_waits_for().is_some();
        let kind = match edit.kind {
            _ if saving => tr(keys::Q_CHAT_SAVING_EDIT),
            quill::composer::ComposerEditKind::Text => tr(keys::Q_CHAT_EDITING_MESSAGE),
            quill::composer::ComposerEditKind::Caption => tr(keys::Q_CHAT_EDITING_CAPTION),
        };
        // An edited photo or video shows its small preview, as tdesktop's
        // field header does.
        let thumb = self.bar_thumbnail(edit.chat_id, edit.message_id, cx);
        // B5: tdesktop `EditCaptionBox` "Replace attachment".
        let replace_button = edit.allows_replace().then(|| {
            Button::new("composer-edit-replace")
                .icon(gpui_kit::assets::IconName::Paperclip)
                .label(tr(keys::Q_CHAT_REPLACE))
                .ghost()
                .small()
                .tooltip(tr(keys::Q_CHAT_REPLACE_ATTACHMENT))
                .accessibility_label(tr(keys::Q_CHAT_REPLACE_ATTACHMENT))
                .on_click(cx.listener(|this, _, _, cx| this.pick_edit_replacement(cx)))
                .into_any_element()
        });
        let replace_button = self.edit_media_trailing(edit, replace_button, cx);
        composer_context_bar_rich(
            "composer-edit-header",
            gpui_kit::assets::IconName::Pencil,
            accent().into(),
            kind,
            div()
                .text_sm()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(super::bidi_line::one_line_plain(
                    super::search_ui::one_line_preview(&preview),
                ))
                .into_any_element(),
            thumb,
            replace_button,
            Button::new("cancel-edit")
                .icon(gpui_kit::assets::IconName::X)
                .ghost()
                .small()
                .tooltip(tr(keys::Q_CHAT_CANCEL_EDITING))
                .accessibility_label(tr(keys::Q_CHAT_CANCEL_EDITING))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_edit_bar(window, cx);
                })),
            Some(self.bar_clicks(
                quill::composer::BarKind::Edit,
                (!edit.scheduled).then_some(edit.message_id),
                cx,
            )),
            self.shape().composer_bar_height,
            cx,
        )
    }

    /// MED4b: debounced `getLinkPreview` prefetch for the detected-URL
    /// chip. Fires 500ms after the URL settles (schema: "Do not call this
    /// function too often"; TGX rate-limits the same call at 400ms).
    /// Live sessions only — the screenshot demo injects its preview.
    pub(in crate::ui) fn maybe_prefetch_link_preview(&mut self, cx: &mut Context<Self>) {
        // Live sessions only — the screenshot demo injects its preview,
        // and without a driver every frame would spawn a no-op timer.
        if self.live.is_none() {
            return;
        }
        let text = self.composer_link_text(cx);
        // No URL: nothing to fetch. The chip reads the preview of its own
        // composer's URL, so another window's stays.
        let Some(url) = self.chosen_preview_url(&text) else {
            return;
        };
        // TGX never prefetches a disabled preview.
        if self.preview_choice().disabled {
            return;
        }
        // A URL asked for already (loading, loaded, none or failed) is the
        // session's, whichever window asked. A failed one is forgotten
        // when the URL is typed into a field again
        // (`retry_failed_link_preview`), so it is asked once more then.
        let already = self.live.as_ref().is_some_and(|live| {
            live.driver
                .session
                .messages
                .composer_previews
                .get(&url)
                .is_some()
        });
        if already {
            return;
        }
        // This URL's timer is running: frames (an animation redraws the
        // app 30 times a second) leave it to fire. Another URL replaces it,
        // and the replaced timer is dropped with its task.
        if !preview_timer_needed(self.composer_ui.preview_timer.as_ref(), &url) {
            return;
        }
        let waited = url.clone();
        let timer = self.spawn_scoped(cx, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            this.update(cx, |this, cx| {
                // Done waiting: the next new URL arms its own timer.
                this.composer_ui.preview_timer = None;
                // Re-check the URL survived the quiet window; a newer
                // keystroke schedules its own timer.
                let text = this.composer_link_text(cx);
                if this.chosen_preview_url(&text).as_deref() != Some(url.as_str()) {
                    return;
                }
                if this.preview_choice().disabled {
                    return;
                }
                if let Some(live) = this.live.as_mut()
                    && live.driver.request_composer_link_preview(&url).is_err()
                {
                    this.set_note(StatusNote::error(tr(
                        keys::Q_CHAT_COULDNT_LOAD_LINK_PREVIEW,
                    )));
                }
                cx.notify();
            })
            .ok();
        });
        self.composer_ui.preview_timer = Some((waited, timer));
    }

    /// A keystroke brought a URL into the field (typed, pasted, or another
    /// link chosen): a preview whose request failed (`Failed`, which says
    /// nothing about the URL) is forgotten, so the prefetch asks again. A
    /// URL that stays in the field is not asked again on every keystroke.
    pub(in crate::ui) fn retry_failed_link_preview(&mut self, prev: &str, text: &str) {
        let Some(url) = self.chosen_preview_url(text) else {
            return;
        };
        if self.chosen_preview_url(prev).as_deref() == Some(url.as_str()) {
            return;
        }
        if let Some(live) = self.live.as_mut() {
            live.driver
                .session
                .messages
                .composer_previews
                .forget_failed(&url);
        }
    }

    /// MED4b: TGX `LinkPreview.hasMedia` — the chip's size toggle needs
    /// *some* media to resize (photo, embedded player, album strip).
    pub(in crate::ui) fn preview_has_media(
        preview: &quill::telegram::envelope::LinkPreview,
    ) -> bool {
        preview.photo.is_some()
            || !matches!(
                preview.kind,
                quill::telegram::envelope::LinkPreviewKind::Plain
            )
    }

    /// B5: the link-preview choices in effect: the edited text message's
    /// while editing (tdesktop seeds the edit draft with the message's own
    /// `WebPageDraft`), otherwise the next send's.
    pub(in crate::ui) fn preview_choice(&self) -> LinkPreviewChoice {
        match self.chat_ui.pending_edit() {
            Some(edit) => edit.link_preview,
            None => self.pending_send().preview,
        }
    }

    pub(in crate::ui) fn set_preview_choice(&mut self, choice: LinkPreviewChoice) {
        match self.chat_ui.pending_edit_mut() {
            Some(edit) => edit.link_preview = choice,
            None => {
                self.update_pending_send(|send| send.preview = choice);
            }
        }
    }

    /// The link the preview is generated from: the one picked in the
    /// options menu, else the first (clamped to the links present).
    pub(in crate::ui) fn chosen_preview_url(&self, text: &str) -> Option<String> {
        self.chosen_of(&find_urls(text))
    }

    fn chosen_of(&self, urls: &[String]) -> Option<String> {
        let index = self.preview_choice().link_index;
        urls.get(index).or_else(|| urls.last()).cloned()
    }

    /// B5: tdesktop's "Link Preview Settings" popover (history_view_draft_options):
    /// click a link to generate its preview, Move Up/Down, Shrink/Enlarge
    /// the media, Do Not Preview. Maps to `linkPreviewOptions`
    /// (`url`, `show_above_text`, `force_small_media` / `force_large_media`,
    /// `is_disabled`).
    pub(super) fn link_options_menu(
        owner: WeakEntity<Self>,
        mut menu: gpui_kit::component::menu::PopupMenu,
        urls: Vec<String>,
        chosen: usize,
        choice: LinkPreviewChoice,
        size_toggle: Option<(bool, &'static str)>,
    ) -> gpui_kit::component::menu::PopupMenu {
        fn apply(
            owner: &WeakEntity<QuillApp>,
            cx: &mut App,
            note: Option<&'static str>,
            change: impl FnOnce(&mut LinkPreviewChoice),
        ) {
            let _ = owner.update(cx, |this, cx| {
                let mut choice = this.preview_choice();
                change(&mut choice);
                this.set_preview_choice(choice);
                if let Some(note) = note {
                    this.set_note(StatusNote::info(note));
                }
                cx.notify();
            });
        }
        menu = menu.label(tr(keys::Q_CHAT_LINK_PREVIEW_SETTINGS));
        if urls.len() > 1 {
            for (index, url) in urls.iter().enumerate() {
                let owner = owner.clone();
                let shown: String = if url.chars().count() > 48 {
                    format!("{}…", url.chars().take(47).collect::<String>())
                } else {
                    url.clone()
                };
                menu = menu.item(
                    PopupMenuItem::new(shown)
                        .checked(index == chosen && !choice.disabled)
                        .on_click(move |_, _, cx| {
                            apply(&owner, cx, None, |c| {
                                c.link_index = index;
                                c.own_link = false;
                                c.disabled = false;
                            });
                        }),
                );
            }
            menu = menu.separator();
        }
        let disabled = choice.disabled;
        if !disabled {
            let above = choice.above_text;
            let toggle = owner.clone();
            menu = menu.item(
                PopupMenuItem::new(if above {
                    tr(keys::Q_CHAT_MOVE_DOWN)
                } else {
                    tr(keys::Q_CHAT_MOVE_UP)
                })
                .on_click(move |_, _, cx| {
                    apply(
                        &toggle,
                        cx,
                        Some(if above {
                            tr(keys::Q_CHAT_LINK_PREVIEW_WILL_APPEAR_BELOW)
                        } else {
                            tr(keys::Q_CHAT_LINK_PREVIEW_WILL_APPEAR_ABOVE)
                        }),
                        |c| c.above_text = !above,
                    );
                }),
            );
            if let Some((large, noun)) = size_toggle {
                let resize = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(format!(
                        "{} {noun}",
                        if large {
                            tr(keys::Q_CHAT_SHRINK)
                        } else {
                            tr(keys::Q_CHAT_ENLARGE)
                        }
                    ))
                    .on_click(move |_, _, cx| {
                        apply(&resize, cx, None, |c| {
                            c.media = if large {
                                PreviewMediaSize::ForceSmall
                            } else {
                                PreviewMediaSize::ForceLarge
                            };
                        });
                    }),
                );
            }
        }
        let off = owner;
        menu.item(
            PopupMenuItem::new(if disabled {
                tr(keys::Q_CHAT_SHOW_PREVIEW)
            } else {
                tr(keys::Q_CHAT_DO_NOT_PREVIEW)
            })
            .on_click(move |_, _, cx| {
                apply(&off, cx, None, |c| c.disabled = !disabled);
            }),
        )
    }

    /// MED4: detected-URL chip for send-time link-preview controls
    /// (schema 1.8.67 `linkPreviewOptions`, :2237). Shows the chosen
    /// URL, the debounced `getLinkPreview` prefetch (title/description,
    /// "Getting link info…" while loading, "No preview" on 404) and one
    /// "Link options" popover (B5, tdesktop's draft options): choose the
    /// link, move the preview above/below the text, shrink/enlarge its
    /// media (only when it offers large media) or remove it. The choices
    /// ride the next send's, or the text edit's,
    /// `inputMessageText.link_preview_options`.
    pub(in crate::ui) fn preview_chip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editing_text = self
            .chat_ui
            .pending_edit()
            .is_some_and(|edit| matches!(edit.kind, quill::composer::ComposerEditKind::Text));
        if !self.pending_attachments().is_empty() || (self.chat_ui.is_editing() && !editing_text) {
            return None;
        }
        let text = self.composer_link_text(cx);
        let urls = find_urls(&text);
        let first = self.chosen_of(&urls)?;
        let choice = self.preview_choice();
        let chosen = urls.iter().position(|u| *u == first).unwrap_or(0);
        // Live prefetch state; the screenshot demo injects its own into
        // the demo session.
        let stored = self
            .session()
            .and_then(|s| s.messages.composer_previews.get(&first).cloned());
        let fetched: Option<quill::telegram::envelope::LinkPreview> =
            stored.as_ref().and_then(|p| p.preview().cloned());
        let preview_line: Option<String> = match &stored {
            // Loaded: title/description (TGX `LinkPreview.getForcedTitle`
            // falls back site → title the same way).
            Some(s) => match &s.fetch {
                quill::state::LinkPreviewFetch::Loaded(p) => {
                    let title = if p.title.is_empty() {
                        p.site_name.clone()
                    } else {
                        p.title.clone()
                    };
                    // One line, as Telegram Desktop's draft header: a
                    // break in the text would add rows to the chip.
                    let one_line =
                        |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let title = one_line(&title);
                    let title = if title.is_empty() {
                        p.display_url.clone()
                    } else {
                        title
                    };
                    let glyph = if Self::preview_has_media(p) {
                        "🖼 "
                    } else {
                        ""
                    };
                    let mut line = format!("{glyph}{title}");
                    if !p.description.is_empty() {
                        let desc: String = one_line(&p.description).chars().take(80).collect();
                        line.push_str(&format!(" — {desc}"));
                    }
                    Some(line)
                }
                // TDLib 404: "no link info" (TGX
                // `LinkPreview.isNotFound`) — honest, never a fake card.
                quill::state::LinkPreviewFetch::NotFound => {
                    Some(tr(keys::Q_CHAT_NO_PREVIEW_FOR_THIS_LINK).to_string())
                }
                // A transient failure is not "no preview": it says so, and
                // the URL typed again asks again.
                quill::state::LinkPreviewFetch::Failed => {
                    Some(tr(keys::Q_CHAT_COULDNT_LOAD_LINK_PREVIEW).to_string())
                }
                // Request in flight.
                quill::state::LinkPreviewFetch::Asked(_) => {
                    Some(tr(keys::Q_CHAT_GETTING_LINK_INFO).to_string())
                }
            },
            None => None,
        };
        // TGX `LinkPreview.toggleLargeMedia`: the size toggle only
        // exists when the preview offers large media.
        let size_toggle = (!choice.disabled)
            .then_some(fetched.as_ref())
            .flatten()
            .filter(|p| p.has_large_media && Self::preview_has_media(p))
            .map(|p| {
                // The toggle flips relative to the *current* effective size.
                let large = choice.media.effective_large(p.show_large_media);
                let noun = if matches!(
                    p.kind,
                    quill::telegram::envelope::LinkPreviewKind::EmbeddedPlayer { .. }
                ) {
                    tr(keys::Q_CHAT_VIDEO)
                } else {
                    tr(keys::Q_CHAT_PHOTO)
                };
                (large, noun)
            });
        let owner = cx.entity().downgrade();
        let mut row = div()
            .id("composer-preview-chip")
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(accent())
                    .child(format!("🔗 {first}")),
            );
        if choice.disabled {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(text_muted())
                    .child(tr(keys::Q_CHAT_PREVIEW_OFF)),
            );
        } else if let Some(line) = preview_line {
            row = row.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(text_muted())
                    .child(line),
            );
        }
        row = row.child(
            Button::new("composer-preview-options")
                .label(tr(keys::Q_CHAT_LINK_OPTIONS))
                .ghost()
                .small()
                .tooltip(tr(keys::Q_CHAT_LINK_PREVIEW_SETTINGS))
                .accessibility_label(tr(keys::Q_CHAT_LINK_PREVIEW_SETTINGS))
                .dropdown_menu(move |menu, _, _| {
                    Self::link_options_menu(
                        owner.clone(),
                        menu,
                        urls.clone(),
                        chosen,
                        choice,
                        size_toggle,
                    )
                }),
        );
        Some(row.into_any_element())
    }

    /// B5: the staged replacement file while editing media: its name,
    /// tdesktop's "Send as a document" (outside albums) and the spoiler
    /// option for photos and videos, and a way to drop it again.
    pub(in crate::ui) fn edit_replacement_chip(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.chat_ui
            .pending_edit()?
            .media_edit
            .replacement
            .as_ref()?;
        self.edit_replacement_chip_body(cx)
    }

    /// `edit_replacement_chip` past its cheap check. A debug build reserves this
    /// builder's whole frame on entry, so frames that show nothing skip
    /// it (docs/decisions/main-thread-stack.md).
    /// The outer function repeats this body's first check; keep the two in step.
    #[inline(never)]
    fn edit_replacement_chip_body(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let edit = self.chat_ui.pending_edit()?;
        let replacement = edit.media_edit.replacement.as_ref()?;
        // A picture that can only go as a file has no choice to offer.
        let forced =
            !replacement.as_file && replacement.kind == quill::composer::EditMediaKind::Document;
        let as_file_toggle = edit.can_toggle_as_file(replacement) && !forced;
        let spoiler_toggle = matches!(
            replacement.kind,
            quill::composer::EditMediaKind::Photo | quill::composer::EditMediaKind::Video
        );
        let spoiler = replacement.spoiler;
        let as_file = replacement.as_file;
        Some(
            div()
                .id("composer-edit-replacement")
                .flex()
                // Narrow: the checkboxes drop below instead of eating the name.
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .child(
                    self.edit_replacement_preview(replacement)
                        .unwrap_or_else(|| {
                            Icon::new(IconName::Paperclip)
                                .size(px(14.))
                                .text_color(accent())
                                .into_any_element()
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(140.))
                        .truncate()
                        .text_xs()
                        .text_color(text_muted())
                        .child(tr_with(
                            keys::Q_LEFTOVERS_REPLACING_ATTACHMENT_WITH,
                            &[("name", &replacement.file_name.to_string())],
                        )),
                )
                .when(as_file_toggle, |this| {
                    this.child(
                        Checkbox::new("composer-edit-replace-as-file")
                            .label(tr(keys::SEND_AS_DOCUMENTS_ONE))
                            .checked(as_file)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_edit_replace_as_file(cx);
                            })),
                    )
                })
                .when(spoiler_toggle, |this| {
                    this.child(
                        Checkbox::new("composer-edit-replace-spoiler")
                            .label(tr(keys::MENU_FORMATTING_SPOILER))
                            .checked(spoiler)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_edit_replace_spoiler(cx);
                            })),
                    )
                })
                .child(
                    Button::new("composer-edit-replace-clear")
                        .icon(IconName::X)
                        .ghost()
                        .xsmall()
                        .tooltip(tr(keys::Q_CHAT_KEEP_THE_ORIGINAL_ATTACHMENT))
                        .accessibility_label(tr(keys::Q_CHAT_KEEP_THE_ORIGINAL_ATTACHMENT))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.clear_edit_replacement(cx);
                        })),
                )
                .into_any_element(),
        )
    }

    /// The caption bar under a caption being edited or the send card: the
    /// caption-above-media toggle while editing a caption
    /// (`show_caption_above_media`, schema 1.8.67 lines 6117/6128, only for
    /// photo/video; the send card has it in its menu), and the `n / max`
    /// counter from the runtime `message_caption_length_max` option once the
    /// caption nears it (tdesktop shows what is left near the limit).
    pub(in crate::ui) fn caption_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editing_caption = self
            .chat_ui
            .pending_edit()
            .is_some_and(|edit| matches!(edit.kind, quill::composer::ComposerEditKind::Caption));
        if self.pending_attachments().is_empty() && !editing_caption {
            return None;
        }
        // Documents and music have no caption position; photos, videos and
        // GIFs do, also after a replacement.
        let toggle = editing_caption
            && !self.open_chat_is_secret()
            && self
                .chat_ui
                .pending_edit()
                .is_some_and(|edit| edit.caption_position_applies());
        let above = self
            .chat_ui
            .pending_edit()
            .is_some_and(|edit| edit.caption_above);
        // An edit is counted as it will be sent, without its new markers.
        let text_len = if editing_caption {
            self.composer_formatted(cx).text.chars().count()
        } else {
            self.composer.read(cx).value().chars().count()
        };
        let limit = self
            .live
            .as_ref()
            .map(|live| live.driver.session.messages.message_caption_length_max)
            .unwrap_or(1024);
        let limit = usize::try_from(limit.max(0)).unwrap_or(0);
        let over = text_len > limit;
        let counter = text_len + CAPTION_LIMIT_NEAR >= limit;
        if !toggle && !counter {
            return None;
        }
        Some(
            div()
                .id("composer-caption-bar")
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .when(toggle, |this| {
                    this.child(
                        Checkbox::new("composer-caption-above")
                            .label(tr(keys::Q_CHAT_CAPTION_ABOVE_MEDIA))
                            .checked(above)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(edit) = this.chat_ui.pending_edit_mut() {
                                    edit.caption_above.toggle();
                                }
                                cx.notify();
                            })),
                    )
                })
                .child(div().flex_1())
                .when(counter, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(if over { danger_bright() } else { text_muted() })
                            .child(format!("{text_len} / {limit}")),
                    )
                })
                .into_any_element(),
        )
    }

    pub(in crate::ui) fn composer_reply_banner(
        &self,
        reply: &ComposerReplyTo,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Telegram Desktop: "Reply to {sender}" over the message preview,
        // custom emoji included.
        let message = self
            .session()
            .and_then(|s| s.reply_target(reply.chat_id, reply.message_id))
            .cloned();
        let sender = message
            .as_ref()
            .and_then(|m| m.sender)
            .and_then(|sender| self.session().map(|s| (s, sender)))
            .and_then(|(session, sender)| match sender {
                quill::telegram::envelope::MessageSender::User { user_id } => {
                    session.user(user_id).map(|u| u.display_name())
                }
                quill::telegram::envelope::MessageSender::Chat { chat_id } => {
                    session.chats.get(&chat_id).map(|c| c.title.clone())
                }
            });
        // A message from another chat names that chat.
        let from_chat = (self.open_chat_id() != Some(reply.chat_id))
            .then(|| {
                self.session()
                    .and_then(|s| s.chats.get(&reply.chat_id.0))
                    .map(|chat| chat.title.clone())
            })
            .flatten();
        let title = quill::reply_options::reply_bar_title(sender.as_deref(), from_chat.as_deref());
        // A reply to one checklist task or poll option shows its text.
        let item_line = message.as_ref().and_then(|m| {
            quill::composer::reply_item::item_text(
                quill::telegram::envelope::effective_content(&m.content, m.ephemeral.as_ref()),
                &self
                    .session()
                    .map_or_else(|| reply.item.clone(), |s| reply.effective_item(s)),
            )
        });
        // Slice G1: show the quoted part when the reply carries one.
        let preview: AnyElement = match (&reply.quote, message.as_ref().map(|m| &m.content)) {
            _ if item_line.is_some() => div()
                .text_sm()
                .truncate()
                .child(super::bidi_line::one_line_plain(
                    super::search_ui::one_line_preview(&item_line.unwrap_or_default()),
                ))
                .into_any_element(),
            // The quote as it reads in the message, with its formatting and
            // no quote marks (tdesktop `FieldHeader::updateShownMessageText`).
            (Some(quote), _) => {
                let emoji = self.custom_emoji_images(
                    &quote.entities,
                    super::sticker_player::EmojiSide(14.),
                    super::sticker_player::Part::Chrome,
                    cx,
                );
                div()
                    .text_sm()
                    .child(super::chatlist_style::chat_list_preview_line(
                        None,
                        &quote.text,
                        &quote.entities,
                        &emoji,
                        cx,
                    ))
                    .into_any_element()
            }
            (None, Some(quill::telegram::envelope::MessageContent::Text(text))) => {
                let emoji = self.custom_emoji_images(
                    &text.entities,
                    super::sticker_player::EmojiSide(14.),
                    super::sticker_player::Part::Chrome,
                    cx,
                );
                div()
                    .text_sm()
                    .child(super::chatlist_style::chat_list_preview_line(
                        None,
                        &text.text,
                        &text.entities,
                        &emoji,
                        cx,
                    ))
                    .into_any_element()
            }
            _ => {
                // The message's own preview, or "Loading…" while it is not
                // in the history (tdesktop `Reply` state text).
                let line = message
                    .as_ref()
                    .map(quill::state::effective_preview)
                    .unwrap_or_else(|| tr(keys::PROFILE_LOADING).to_string());
                div()
                    .text_sm()
                    .truncate()
                    .child(super::bidi_line::one_line_plain(
                        super::search_ui::one_line_preview(&line),
                    ))
                    .into_any_element()
            }
        };
        composer_context_bar_rich(
            "composer-reply-quote",
            gpui_kit::assets::IconName::Reply,
            accent().into(),
            title,
            preview,
            self.bar_thumbnail(reply.chat_id, reply.message_id, cx),
            Some(self.reply_options_button(reply, cx).into_any_element()),
            Button::new("cancel-reply")
                .icon(gpui_kit::assets::IconName::X)
                .ghost()
                .small()
                .tooltip(tr(keys::Q_CHAT_CANCEL_REPLY))
                .accessibility_label(tr(keys::Q_CHAT_CANCEL_REPLY))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.clear_reply(cx);
                })),
            Some(self.bar_clicks(
                self.reply_bar_kind(reply),
                (self.open_chat_id() == Some(reply.chat_id)).then_some(reply.message_id),
                cx,
            )),
            self.shape().composer_bar_height,
            cx,
        )
    }
}

/// A link preview prefetch needs a new timer for `url`: none is waiting,
/// or the one waiting is for another URL.
fn preview_timer_needed(waiting: Option<&(String, gpui_kit::Task<()>)>, url: &str) -> bool {
    waiting.is_none_or(|(waited, _)| waited != url)
}

/// The caption counter shows once this few characters are left.
const CAPTION_LIMIT_NEAR: usize = 100;

#[cfg(test)]
mod preview_timer_tests {
    /// Round 18 B #7: frames with the same URL keep its timer; only a new
    /// URL arms another.
    #[test]
    fn only_a_new_url_arms_a_new_timer() {
        let waiting = (String::from("https://a.example"), gpui_kit::Task::ready(()));
        assert!(super::preview_timer_needed(None, "https://a.example"));
        assert!(!super::preview_timer_needed(
            Some(&waiting),
            "https://a.example"
        ));
        assert!(super::preview_timer_needed(
            Some(&waiting),
            "https://b.example"
        ));
    }
}
