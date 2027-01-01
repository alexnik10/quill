//! Document chips and the small helpers they share with other rows
//! (accent color, inline links, the action disc, sizes and names).

use super::file_look;
use super::*;
use crate::ui::history::time_corner::{CornerRoom, spacer};
use quill::lang::{keys, tr, tr_with};

/// Accent color for controls drawn inside a bubble: the theme primary on
/// incoming bubbles, what reads on the bubble's fill on outgoing ones
/// (`bubble_ink`).
pub(in crate::ui) fn bubble_accent(outgoing: bool, cx: &App) -> Hsla {
    if outgoing {
        crate::ui::chat_palette::outgoing_ink().accent
    } else {
        cx.theme().primary
    }
}

/// The action disc and its icon: the theme primary on incoming bubbles,
/// the bubble's own ink on outgoing ones.
pub(in crate::ui) fn disc_colors(outgoing: bool, cx: &App) -> (Hsla, Hsla) {
    if outgoing {
        let ink = crate::ui::chat_palette::outgoing_ink();
        (ink.disc, ink.on_disc)
    } else {
        (cx.theme().primary, gpui_kit::white())
    }
}

/// A compact text action inside a bubble ("Show in folder", "Transcribe",
/// "1.5×") in the bubble accent color.
pub(in crate::ui) fn inline_link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    color: Hsla,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .role(gpui_kit::Role::Button)
        .aria_label(label.clone())
        .tab_index(0)
        .cursor_pointer()
        .text_xs()
        .font_medium()
        .text_color(color)
        .hover(|style| style.underline())
        .child(label)
}

/// Round accent action disc used by voice, audio and document rows: an
/// icon, optionally inside a progress ring (`ring: Some(None)` spins).
pub(in crate::ui) fn action_disc(
    id: impl Into<ElementId>,
    outgoing: bool,
    icon: gpui_kit::assets::IconName,
    ring: Option<Option<f32>>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let id = id.into();
    let label: SharedString = label.into();
    let debug_action = label
        .split(',')
        .next()
        .unwrap_or(label.as_ref())
        .to_string();
    let (bg, fg) = disc_colors(outgoing, cx);
    div()
        .id(id.clone())
        // Tests tell the disc's press by the action prefix it announces.
        .debug_selector(move || format!("action-disc:{debug_action}"))
        .relative()
        .size(px(44.))
        .flex_none()
        .rounded_full()
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .role(gpui_kit::Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .when_some(ring, |this, fraction| {
            this.child(
                div()
                    .debug_selector(|| "action-disc-ring".into())
                    .absolute()
                    .inset(px(3.))
                    .child(
                        ProgressCircle::new(ElementId::NamedChild(Arc::new(id), "ring".into()))
                            .size_full()
                            .color(fg)
                            .loading(fraction.is_none())
                            .value(fraction.unwrap_or(0.) * 100.),
                    ),
            )
        })
        .child(Icon::new(icon).size(px(20.)).text_color(fg))
}

/// Where a document row sits: a chat message (Open resolves like
/// tdesktop's `ResolveDocument`, so a picture opens in the viewer) or a
/// sponsored message (downloads report to the sponsor's chat).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum DocOrigin {
    Message(ChatId, MessageId),
    Sponsored(ChatId, i64),
}

impl DocOrigin {
    pub(in crate::ui) fn sponsored(self) -> Option<(ChatId, i64)> {
        match self {
            Self::Sponsored(chat, id) => Some((chat, id)),
            Self::Message(..) => None,
        }
    }

    /// Open a downloaded document: in the viewer when it is a picture
    /// Quill can show, else in another app.
    pub(in crate::ui) fn open(
        self,
        file_id: FileId,
        this: &mut QuillApp,
        cx: &mut Context<QuillApp>,
    ) {
        match self {
            Self::Message(chat_id, message_id) => {
                this.open_document(chat_id, message_id, file_id, cx)
            }
            Self::Sponsored(..) => this.open_downloaded_file(file_id, cx),
        }
    }
}

/// Primary button `aria_label` for a document row (`doc-disc` or `doc-thumb`):
/// `{Open {name} | Cancel download, {name} | Retry download, {name} | Download {name}}[, {size}][, {N of M}][, {caption}]`.
pub(super) fn document_primary_a11y_label(
    name: &str,
    size_label: &str,
    ready: bool,
    downloading_now: bool,
    failed_now: bool,
    item: Option<&quill::message_a11y::MediaItemA11y>,
) -> String {
    let with_name = |verb: &str| {
        if name.is_empty() {
            verb.to_string()
        } else {
            format!("{verb}, {name}")
        }
    };
    let action = if ready {
        tr_with(keys::Q_MISC_OPEN_2, &[("name", name)])
    } else if downloading_now {
        with_name(tr(keys::Q_MISC_CANCEL_DOWNLOAD))
    } else if failed_now {
        with_name(tr(keys::Q_MISC_RETRY_DOWNLOAD))
    } else {
        tr_with(keys::Q_MISC_DOWNLOAD, &[("name", name)])
    };
    join_doc_a11y_parts(action, size_label, item)
}

/// Context suffix for an uploading document's `row_disc`:
/// `{name}[, {size}][, {N of M}][, {caption}]`.
pub(super) fn document_upload_a11y_context(
    name: &str,
    size_label: &str,
    item: Option<&quill::message_a11y::MediaItemA11y>,
) -> String {
    join_doc_a11y_parts(name.to_string(), size_label, item)
}

fn join_doc_a11y_parts(
    head: String,
    size_label: &str,
    item: Option<&quill::message_a11y::MediaItemA11y>,
) -> String {
    let mut parts = vec![head];
    if !size_label.is_empty() {
        parts.push(size_label.to_string());
    }
    if let Some(pos) = item.and_then(quill::message_a11y::MediaItemA11y::position_label) {
        parts.push(pos);
    }
    if let Some(caption) = item.and_then(quill::message_a11y::MediaItemA11y::caption_text) {
        parts.push(caption.to_string());
    }
    parts.join(", ")
}

/// A document row (tdesktop `HistoryDocument`): a round action disc —
/// download, progress ring with cancel, open, or retry — then the name and
/// a compact meta line ("450 KB · PDF", "1.2 MB of 3.4 MB") carrying the
/// secondary actions (Show in folder, Pause/Resume).
#[allow(clippy::too_many_arguments)]
pub(in crate::ui) fn document_chip(
    row_id: u64,
    doc: &quill::telegram::envelope::DocumentContent,
    // The disc and links take their colors from the bubble they are in.
    outgoing: bool,
    files: &quill::state::FileMap,
    downloading: &quill::state::DownloadIntents,
    saves: Option<&quill::state::FolderSaves>,
    media_roots: &[PathBuf],
    // Slice media-downloads-pause: `None` when the file isn't a pausable
    // (user-initiated, listed) download; `Some(paused)` otherwise.
    paused: Option<bool>,
    origin: DocOrigin,
    // The bubble's room (`BubbleRoom`): in the plain (bubble-less) look
    // the row takes Telegram Desktop's bubble widths whole, with no
    // padding to leave out; a narrow history narrows them.
    room: crate::ui::history::bubble_width::BubbleRoom,
    can_preview: bool,
    upload: Option<UploadUi>,
    // Room to keep free for the time at the end of the last line.
    corner: Option<CornerRoom>,
    item: Option<quill::message_a11y::MediaItemA11y>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
    if doc.thumbnail.is_some() {
        return super::document_thumbed::thumbed_document_chip(
            row_id,
            doc,
            outgoing,
            files,
            downloading,
            saves,
            media_roots,
            origin,
            room,
            can_preview,
            upload,
            corner,
            item,
            cx,
        );
    }
    let file_id = doc.file_id;
    let file = files.get(&file_id.0);
    let ready = file_is_ready(file_id, files, saves);
    let downloading_now = file_is_downloading(file_id, files, downloading);
    let paused_now = downloading_now && paused == Some(true);
    let failed_now = !ready && !downloading_now && downloading.is_failed(file_id.0);
    let progress = file.and_then(|f| f.download_progress());
    let size = file.map(|f| f.display_size()).unwrap_or(0);
    let size_label = format_bytes(size);
    let kind = document_kind_label(&doc.file_name, &doc.mime_type);
    let meta = if let Some(upload) = upload {
        upload_status(upload.view)
    } else if downloading_now {
        let done = file.map(|f| f.local.downloaded_size()).unwrap_or(0);
        let mut text = match (done > 0, size_label.is_empty()) {
            (true, false) => format!("{} of {}", format_bytes(done), size_label),
            _ => tr(keys::Q_MISC_DOWNLOADING).to_string(),
        };
        if paused_now {
            text.push_str(tr(keys::Q_MISC_PAUSED));
        }
        text
    } else if failed_now {
        tr(keys::Q_MISC_DOWNLOAD_FAILED).to_string()
    } else {
        let kind = match file_look::look().details {
            true => kind.as_str(),
            false => "",
        };
        [size_label.as_str(), kind]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let name = if doc.file_name.is_empty() {
        tr(keys::ATTACH_DOCUMENT).to_string()
    } else {
        doc.file_name.clone()
    };
    let (disc_bg, disc_fg) = disc_colors(outgoing, cx);
    let disc_icon = if ready {
        gpui_kit::assets::IconName::File
    } else if downloading_now {
        gpui_kit::assets::IconName::X
    } else if failed_now {
        gpui_kit::assets::IconName::RotateCcw
    } else {
        gpui_kit::assets::IconName::ArrowDown
    };
    let disc_label = document_primary_a11y_label(
        &name,
        &size_label,
        ready,
        downloading_now,
        failed_now,
        item.as_ref(),
    );
    let primary_action = move |this: &mut QuillApp, cx: &mut Context<QuillApp>| {
        if ready {
            origin.open(file_id, this, cx);
        } else if downloading_now {
            this.cancel_media_download(file_id, cx);
        } else {
            this.request_document_download(file_id, origin, cx);
        }
    };
    let file_disc = div()
        .id(("doc-disc", row_id))
        .relative()
        .size(px(44.))
        .flex_none()
        .rounded_full()
        .bg(disc_bg)
        .flex()
        .items_center()
        .justify_center()
        .role(gpui_kit::Role::Button)
        .aria_label(disc_label)
        .tab_index(0)
        .cursor_pointer()
        .pressable(cx.theme())
        .when(downloading_now, |this| {
            this.child(
                div().absolute().inset(px(3.)).child(
                    ProgressCircle::new(("doc-ring", row_id))
                        .size_full()
                        .color(disc_fg)
                        .loading(progress.is_none() && !paused_now)
                        .value(progress.unwrap_or(0.) * 100.),
                ),
            )
        })
        .child(Icon::new(disc_icon).size(px(20.)).text_color(disc_fg))
        .on_click(cx.listener(move |this, _, _, cx| primary_action(this, cx)));
    let disc = match upload {
        Some(upload) => {
            let context = document_upload_a11y_context(&name, &size_label, item.as_ref());
            row_disc(row_id, upload, disc_bg, disc_fg, context, cx)
        }
        None => file_disc.into_any_element(),
    };
    let link_color = (!outgoing).then_some(cx.theme().primary);
    let link = |id: (&'static str, u64), label: &'static str| {
        div()
            .id(id)
            .when_some(link_color, |this, color| this.text_color(color))
            .role(gpui_kit::Role::Button)
            .aria_label(format!("{label}, {name}"))
            .tab_index(0)
            .cursor_pointer()
            .font_medium()
            .hover(|style| style.underline())
            .child(label)
    };
    // Slice media-downloads-pause: Pause/Resume only for user-initiated
    // (listed) downloads — `None` hides it.
    let pause_label = if downloading_now {
        paused.map(|is_paused| {
            if is_paused {
                tr(keys::Q_MISC_RESUME)
            } else {
                tr(keys::Q_MISC_PAUSE)
            }
        })
    } else {
        None
    };
    // `msgFileMinWidth` to `msgMaxWidth`; the name widens the row between.
    let (min_width, max_width) = crate::ui::history::bubble_width::file_row_bounds(room);
    file_look::topped(file_look::gapped(div(), 12.))
        .id(("doc-chip", row_id))
        .flex()
        .items_center()
        .min_w(min_width)
        .max_w(max_width)
        .child(disc)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    file_look::named(
                        file_look::name_size(div().id(("doc-chip-name", row_id))),
                        name.clone(),
                    )
                    .cursor_pointer()
                    .font_medium()
                    .on_click(cx.listener(move |this, _, _, cx| primary_action(this, cx))),
                )
                .child(
                    file_look::status_size(div())
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x_2()
                        .child(
                            div()
                                .debug_selector(move || format!("doc-meta-{row_id}"))
                                .opacity(0.7)
                                .child(meta),
                        )
                        .when(ready && can_preview, |this| {
                            this.child(
                                link(("doc-quick-look", row_id), tr(keys::Q_OPS_QUICK_LOOK))
                                    .debug_selector(move || format!("doc-quick-look-{row_id}"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.preview_downloaded_file(file_id, window, cx);
                                    })),
                            )
                        })
                        .when(ready && file_look::look().details, |this| {
                            this.child(
                                link(("doc-action", row_id), tr(keys::Q_MISC_SHOW_IN_FOLDER))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.reveal_downloaded_file(file_id, cx);
                                    })),
                            )
                        })
                        .when(failed_now, |this| {
                            this.child(
                                link(("doc-action", row_id), tr(keys::Q_MISC_RETRY)).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.request_document_download(file_id, origin, cx);
                                    }),
                                ),
                            )
                        })
                        .when_some(pause_label, |this, label| {
                            this.child(link(("doc-pause", row_id), label).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if paused_now {
                                        this.resume_media_download(file_id, cx);
                                    } else {
                                        this.pause_media_download(file_id, cx);
                                    }
                                },
                            )))
                        })
                        .children(corner.map(spacer)),
                ),
        )
        .into_any_element()
}

/// Short type tag for a document row: the file extension ("PDF", "ZIP"),
/// else the MIME subtype, else nothing.
pub(in crate::ui) fn document_kind_label(file_name: &str, mime_type: &str) -> String {
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty() && ext.len() <= 6);
    match ext {
        Some(ext) => ext.to_ascii_uppercase(),
        None => mime_type
            .split('/')
            .nth(1)
            .filter(|sub| !sub.is_empty() && sub.len() <= 12)
            .map(str::to_ascii_uppercase)
            .unwrap_or_default(),
    }
}

/// MED3: display name for a downloads-manager row — the document's
/// `file_name` when the file belongs to a known message, else the local
/// path's file name, else a plain "File {id}" fallback.
pub(in crate::ui) fn download_display_name(session: &Session, file_id: i32) -> String {
    if let Some(name) = session.sync.download_names.get(&file_id) {
        return name.clone();
    }
    for message in session.all_loaded_messages() {
        if let quill::telegram::envelope::MessageContent::Document(doc) = &message.content
            && doc.file_id.0 == file_id
        {
            return if doc.file_name.is_empty() {
                tr(keys::ATTACH_DOCUMENT).to_string()
            } else {
                doc.file_name.clone()
            };
        }
    }
    session
        .media
        .files
        .get(&file_id)
        .and_then(|f| f.usable_path())
        .and_then(|p| std::path::Path::new(p).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| tr_with(keys::Q_MISC_FILE, &[("file_id", &file_id.to_string())]))
}

pub(in crate::ui) fn format_bytes(n: i64) -> String {
    if n <= 0 {
        String::new()
    } else if n < 1024 {
        tr_with(keys::Q_MISC_B, &[("n", &n.to_string())])
    } else if n < 1024 * 1024 {
        tr_with(keys::Q_MISC_KB, &[("n_1024", &(n / 1024).to_string())])
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::{document_kind_label, document_primary_a11y_label, document_upload_a11y_context};
    use quill::message_a11y::MediaItemA11y;

    #[test]
    fn document_kind_prefers_extension_then_mime_subtype() {
        assert_eq!(document_kind_label("report.pdf", "application/pdf"), "PDF");
        assert_eq!(document_kind_label("notes", "text/plain"), "PLAIN");
        assert_eq!(document_kind_label("", ""), "");
        assert_eq!(document_kind_label("weird.verylongext", ""), "");
    }

    #[test]
    fn document_a11y_labels_cover_all_states_size_and_album_item() {
        quill::lang::isolate_thread();
        let item = MediaItemA11y {
            position: Some((2, 3)),
            caption: Some("Q4 notes".into()),
        };
        assert_eq!(
            document_primary_a11y_label("report.pdf", "450 KB", true, false, false, None),
            "Open report.pdf, 450 KB"
        );
        assert_eq!(
            document_primary_a11y_label("report.pdf", "450 KB", false, true, false, None),
            "Cancel download, report.pdf, 450 KB"
        );
        assert_eq!(
            document_primary_a11y_label("report.pdf", "450 KB", false, false, true, Some(&item)),
            "Retry download, report.pdf, 450 KB, 2 of 3, Q4 notes"
        );
        assert_eq!(
            document_primary_a11y_label("report.pdf", "", false, false, false, Some(&item)),
            "Download report.pdf, 2 of 3, Q4 notes"
        );
        assert_eq!(
            document_upload_a11y_context("report.pdf", "450 KB", Some(&item)),
            "report.pdf, 450 KB, 2 of 3, Q4 notes"
        );
    }
}
