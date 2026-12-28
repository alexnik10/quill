//! "This message contains emoji from N packs": the list of those packs,
//! each opening its own set box (tdesktop `AddEmojiPacksAction`, which
//! shows one pack at once and lists several).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use crate::ui::shell::{self, DialogKind, QuillShell};
use gpui_kit::component::button::*;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::lang::{keys, tr};

impl QuillApp {
    /// The message menu's emoji pack line: one pack opens its set box,
    /// several are listed first.
    pub(super) fn view_message_emoji_packs(&mut self, packs: &[i64], cx: &mut Context<Self>) {
        match packs {
            [] => {}
            [only] => self.view_message_sticker_set(*only, cx),
            several => {
                if let Some(live) = self.live.as_mut() {
                    for &set_id in several {
                        // A title that can't be asked for stays unnamed.
                        let _ = live.driver.fetch_emoji_pack_title(set_id);
                    }
                }
                self.chat_ui.emoji_packs = Some(several.to_vec());
                cx.notify();
            }
        }
    }

    fn build_emoji_packs_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let on_close =
            QuillShell::on_close_kind(app, shell, DialogKind::EmojiPacksUsed, |this, _, cx| {
                this.chat_ui.emoji_packs = None;
                cx.notify();
            });
        app.update(cx, |this, cx| {
            let packs = this.chat_ui.emoji_packs.clone().unwrap_or_default();
            let mut list = v_flex().gap_1().w(px(320.)).max_w_full();
            for set_id in packs {
                let title = this
                    .session()
                    .and_then(|session| session.stickers.emoji_pack_titles.get(&set_id))
                    .and_then(|title| title.known())
                    .map_or_else(|| tr(keys::Q_MEDIA_EMOJI_PACK).to_string(), str::to_string);
                list = list.child(
                    Button::new(("emoji-pack", set_id as u64))
                        .accessibility_label(title.clone())
                        .child(div().w_full().truncate().child(title))
                        .ghost()
                        .w_full()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.view_message_sticker_set(set_id, cx);
                        })),
                );
            }
            dialog
                .overlay(true)
                .title(shell::dialog_title(tr(keys::Q_MEDIA_EMOJI_PACKS)))
                .on_close(on_close)
                .child(list)
        })
    }
}

crate::ui::shell::register_dialogs! {
    /// The emoji packs a message uses. It ranks after the set box, which
    /// opens over it and leaves it in place.
    EmojiPacksUsed => DialogSpec::new(
        5705,
        |app| app.chat_ui.emoji_packs.is_some(),
        QuillApp::build_emoji_packs_dialog,
    )
    .per_window()
    .close(|app, _, cx| {
        app.chat_ui.emoji_packs = None;
        cx.notify();
    }),
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests;
