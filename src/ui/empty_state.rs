//! The one look for a list or panel with nothing to show yet: a kit icon in
//! a soft round tile (or a spinner while it loads), a title, a hint and an
//! optional action, composed from the kit's `Empty`. Telegram Desktop pairs a centered picture with one line
//! and a button (`Dialogs::InnerWidget::refreshEmpty`: "You have no
//! conversations yet." over New Message, "Edit folder" under an empty
//! folder); Quill draws the picture with Lucide icons instead of emoji so it
//! matches the rest of the chrome on every platform.
#![deny(clippy::indexing_slicing)]

use gpui_kit::assets::IconName;
use gpui_kit::component::empty::{
    Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::*;
use gpui_kit::*;

/// Size of the round tile behind the icon.
const TILE: f32 = 56.;
/// Size of the icon inside the tile.
const ICON: f32 = 26.;

#[derive(IntoElement)]
pub(super) struct EmptyState {
    id: ElementId,
    picture: Picture,
    title: Option<SharedString>,
    hints: Vec<SharedString>,
    action: Option<AnyElement>,
    role: Option<Role>,
}

enum Picture {
    Icon(IconName),
    Spinner,
}

impl EmptyState {
    /// Nothing to show: `icon` names what would be here.
    pub(super) fn new(id: impl Into<ElementId>, icon: IconName) -> Self {
        Self {
            id: id.into(),
            picture: Picture::Icon(icon),
            title: None,
            hints: Vec::new(),
            action: None,
            role: Some(Role::Status),
        }
    }

    /// Still loading: a spinner where the icon would be.
    pub(super) fn loading(id: impl Into<ElementId>) -> Self {
        Self {
            picture: Picture::Spinner,
            ..Self::new(id, IconName::Loader)
        }
    }

    pub(super) fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// A muted line under the title; a `\n` starts another line.
    pub(super) fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        let hint: SharedString = hint.into();
        if hint.contains('\n') {
            self.hints.extend(
                hint.split('\n')
                    .map(|line| SharedString::from(line.to_string())),
            );
        } else if !hint.is_empty() {
            self.hints.push(hint);
        }
        self
    }

    /// What the person can do about it, usually a kit `Button`.
    pub(super) fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }

    /// Omit the container's `Role::Status` and `aria_label` when an adjacent
    /// focusable list already conveys this empty state (for example via
    /// `aria_description` on `#chat-rows`), while keeping the visual UI and
    /// any interactive `action` button intact.
    pub(super) fn presentational(mut self) -> Self {
        self.role = None;
        self
    }

    /// Plain-text summary combining `title` and `hints` for an adjacent
    /// control's `aria_description`.
    pub(super) fn summary_text(&self) -> SharedString {
        let mut out = String::new();
        if let Some(title) = self
            .title
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            out.push_str(title);
        }
        for hint in &self.hints {
            let hint = hint.trim();
            if hint.is_empty() {
                continue;
            }
            if !out.is_empty() {
                if let Some(punct) = ends_with_sentence_punctuation(&out) {
                    if !is_fullwidth_sentence_end(punct) {
                        out.push(' ');
                    }
                } else if out.chars().next_back().is_some_and(is_cjk_script_char) {
                    out.push('。');
                } else {
                    out.push_str(". ");
                }
            }
            out.push_str(hint);
        }
        SharedString::from(out)
    }
}

fn ends_with_sentence_punctuation(text: &str) -> Option<char> {
    let trimmed =
        text.trim_end_matches(['"', '\'', '”', '’', '»', '」', '』', ')', '）', ']', '】']);
    let last = trimmed.chars().next_back()?;
    matches!(
        last,
        '.' | '!' | '?' | '…' | '。' | '！' | '？' | '؟' | '۔' | '।' | '॥' | '։' | '።'
    )
    .then_some(last)
}

fn is_cjk_script_char(c: char) -> bool {
    matches!(
        c,
        '\u{3040}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

fn is_fullwidth_sentence_end(c: char) -> bool {
    matches!(c, '。' | '！' | '？')
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        // The kit's icon frame, grown into a round tile; a spinner sits
        // unframed in the same space while loading.
        let media = match self.picture {
            Picture::Icon(icon) => EmptyMedia::new()
                .with_variant(EmptyMediaVariant::Icon)
                .size(px(TILE))
                .rounded_full()
                .bg(theme.secondary)
                .child(Icon::new(icon).size(px(ICON)).text_color(muted)),
            Picture::Spinner => EmptyMedia::new()
                .size(px(TILE))
                .child(Spinner::new().large().color(muted)),
        };
        let label = self
            .title
            .clone()
            .or_else(|| self.hints.first().cloned())
            .unwrap_or_default();
        let mut header = EmptyHeader::new().max_w(px(300.)).media(media);
        if let Some(title) = self.title {
            header = header.title(EmptyTitle::new().text_base().font_semibold().child(title));
        }
        if !self.hints.is_empty() {
            header = header.description(
                EmptyDescription::new()
                    .flex()
                    .flex_col()
                    .items_center()
                    .children(self.hints.into_iter().map(|line| div().child(line))),
            );
        }
        let mut empty = Empty::new()
            .flex_1()
            .w_full()
            .border_0()
            .px_6()
            .py_10()
            .header(header);
        if let Some(action) = self.action {
            empty = empty.content(EmptyContent::new().child(action));
        }
        let mut root = div().id(self.id).flex_1().flex();
        if let Some(role) = self.role {
            root = root.role(role).aria_label(label);
        }
        root.child(empty)
    }
}

#[cfg(test)]
mod tests {
    use super::EmptyState;
    use gpui_kit::assets::IconName;

    #[test]
    fn summary_text_handles_latin_cjk_rtl_and_quoted_punctuation() {
        let latin = EmptyState::new("t1", IconName::Archive)
            .title("No archived chats")
            .hint("Chats you archive stay here.");
        assert_eq!(
            latin.summary_text().as_ref(),
            "No archived chats. Chats you archive stay here."
        );

        let ellipsis = EmptyState::new("t2", IconName::Users)
            .title("Loading community…")
            .hint("Fetching the community's chats.");
        assert_eq!(
            ellipsis.summary_text().as_ref(),
            "Loading community… Fetching the community's chats."
        );

        let cjk_plain = EmptyState::new("t3", IconName::Archive)
            .title("没有已归档的聊天")
            .hint("归档的聊天会留在这里。");
        assert_eq!(
            cjk_plain.summary_text().as_ref(),
            "没有已归档的聊天。归档的聊天会留在这里。"
        );

        let cjk_punct = EmptyState::new("t4", IconName::Archive)
            .title("第一句。")
            .hint("第二句！\n第三句。");
        assert_eq!(
            cjk_punct.summary_text().as_ref(),
            "第一句。第二句！第三句。"
        );

        let arabic_q = EmptyState::new("t5", IconName::Archive)
            .title("لا توجد محادثات؟")
            .hint("ابدأ محادثة جديدة.");
        assert_eq!(
            arabic_q.summary_text().as_ref(),
            "لا توجد محادثات؟ ابدأ محادثة جديدة."
        );

        let quoted = EmptyState::new("t6", IconName::Archive)
            .title("«Готово.»")
            .hint("Можно продолжать.");
        assert_eq!(
            quoted.summary_text().as_ref(),
            "«Готово.» Можно продолжать."
        );
    }
}
