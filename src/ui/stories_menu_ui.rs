//! Right-click menu of a tile in the stories strip (tdesktop
//! `FillSourceMenu`; the items are decided in `quill::stories_menu`).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::context_menu_keys::context_menu_item;
use super::*;
use crate::ui::dismiss_layer::DismissLayer;
use crate::ui::menu_surface::MenuSurface;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use quill::ids::ChatId;
use quill::lang::{keys, tr};
use quill::stories_menu::{StoryMenuAction, StoryMenuFacts, StoryMenuItem, story_menu};
use quill::telegram::envelope::{ChatKind, StoryListView};

impl QuillApp {
    pub(super) fn open_story_menu(
        &mut self,
        chat_id: i64,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        // The own menu offers Drafts once some are saved.
        let _ = self.story_drafts();
        self.chat_list.global.story_menu = Some((chat_id, position));
        cx.notify();
    }

    fn run_story_menu_action(
        &mut self,
        chat_id: i64,
        action: StoryMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = ChatId(chat_id);
        match action {
            StoryMenuAction::Open => self.select_listed_chat(id, window, cx),
            StoryMenuAction::Profile => {
                if let Some(target) = self
                    .session()
                    .and_then(|s| s.info_panel_target_for_chat(id))
                {
                    self.open_info_panel_target(target, window, cx);
                }
            }
            StoryMenuAction::ViewAnonymously { .. } => self.setup_story_stealth(Some(id), cx),
            StoryMenuAction::ToggleHidden => {
                let hide = !self.story_tile_hidden(chat_id);
                let sent = self
                    .live
                    .as_mut()
                    .map(|live| live.driver.set_chat_active_stories_list(id, hide));
                self.set_note(match sent {
                    Some(Ok(_)) if hide => StatusNote::silent(tr(keys::Q_MEDIA_HIDING_STORIES)),
                    Some(Ok(_)) => StatusNote::silent(tr(keys::Q_MEDIA_SHOWING_STORIES)),
                    Some(Err(_)) => {
                        StatusNote::error(tr(keys::Q_MEDIA_COULD_NOT_CHANGE_THE_STORIES))
                    }
                    None => StatusNote::silent(tr(
                        keys::Q_MEDIA_DEMO_SETCHATACTIVESTORIESLIST_RUNS_WITH_LIVE,
                    )),
                });
            }
            StoryMenuAction::ToggleMute => {
                let mute = !self.story_tile_muted(chat_id);
                self.apply_chat_story_mute(id, mute, cx);
            }
            StoryMenuAction::StopUpload(upload) => self.ask_stop_story_upload(upload, cx),
            StoryMenuAction::RetryUpload(upload) => self.retry_story_upload(upload, cx),
            StoryMenuAction::RemoveUpload(upload) => self.remove_story_upload(upload, cx),
            StoryMenuAction::PostStory => self.start_new_story(id, None, window, cx),
            StoryMenuAction::Drafts => self.open_story_drafts(cx),
            StoryMenuAction::MyStories => self.open_story_page(id, window, cx),
            StoryMenuAction::ReturnAddStory => {
                self.set_chat_prefs(cx, |prefs| prefs.add_story_button_hidden = false);
            }
        }
        cx.notify();
    }

    fn story_tile_hidden(&self, chat_id: i64) -> bool {
        self.session()
            .and_then(|s| s.stories.tray.get(&chat_id))
            .is_some_and(|tray| tray.list == Some(StoryListView::Archive))
    }

    fn story_tile_muted(&self, chat_id: i64) -> bool {
        self.session().is_some_and(|s| {
            s.chats
                .get(&chat_id)
                .is_some_and(|chat| s.effective_story_muted(chat))
        })
    }

    fn story_tile_stealth(
        &self,
        kind: &ChatKind,
        chat_id: i64,
    ) -> Option<quill::story_stealth::StealthEntry> {
        let session = self.session()?;
        let tray = session.stories.tray.get(&chat_id)?;
        let offered = matches!(kind, ChatKind::Private { .. })
            && session.premium_possible()
            && tray.has_unread()
            && !tray.stories.iter().any(|story| story.is_live);
        offered.then(|| {
            quill::story_stealth::StealthEntry::of(
                session.my_is_premium(),
                session.stories.stealth,
                now_unix_secs(),
            )
        })
    }

    /// The entries the story tile menu shows for this chat.
    pub(super) fn story_menu_entries(&self, chat_id: i64) -> Vec<StoryMenuItem> {
        let kind = self
            .session()
            .and_then(|s| s.chats.get(&chat_id))
            .map(|chat| chat.kind.clone())
            .unwrap_or(ChatKind::Unknown);
        let is_self = matches!(kind, ChatKind::Private { user_id }
            if self.session().and_then(|s| s.my_user_id) == Some(user_id.0));
        let posting = quill::stories_menu::PostingFacts {
            can_post: self.can_post_story_to(ChatId(chat_id)),
            has_drafts: is_self && self.any_story_drafts(),
            add_story_hidden: is_self && self.chat_prefs.add_story_button_hidden,
            ..self.story_menu_posting(ChatId(chat_id))
        };
        story_menu(&StoryMenuFacts {
            kind: &kind,
            is_self,
            hidden: self.story_tile_hidden(chat_id),
            muted: self.story_tile_muted(chat_id),
            stealth: self.story_tile_stealth(&kind, chat_id),
            posting,
        })
    }

    pub(super) fn story_menu_overlay(
        &self,
        chat_id: i64,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = self.story_menu_entries(chat_id);
        let rows: Vec<AnyElement> = items
            .into_iter()
            .enumerate()
            .map(|(i, entry)| {
                let icon = match entry.action {
                    StoryMenuAction::Open => IconName::MessageCircle,
                    StoryMenuAction::Profile => IconName::CircleUser,
                    StoryMenuAction::ViewAnonymously { locked: true } => IconName::Lock,
                    StoryMenuAction::ViewAnonymously { locked: false } => IconName::HatGlasses,
                    StoryMenuAction::ToggleHidden => IconName::EyeOff,
                    StoryMenuAction::ToggleMute => IconName::BellOff,
                    StoryMenuAction::StopUpload(_) => IconName::CircleX,
                    StoryMenuAction::RetryUpload(_) => IconName::RotateCcw,
                    StoryMenuAction::RemoveUpload(_) => IconName::Trash,
                    StoryMenuAction::PostStory | StoryMenuAction::ReturnAddStory => {
                        IconName::CirclePlus
                    }
                    StoryMenuAction::Drafts => IconName::Pencil,
                    StoryMenuAction::MyStories => IconName::Archive,
                };
                context_menu_item(
                    ("story-menu-item", i),
                    icon,
                    entry.label,
                    text_menu().into(),
                    true,
                    &self.frame.menu.items,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.chat_list.global.story_menu = None;
                    this.run_story_menu_action(chat_id, entry.action, window, cx);
                }))
                .into_any_element()
            })
            .collect();
        let panel = div()
            .id("story-menu-panel")
            .role(gpui_kit::Role::Group)
            .a11y_tag(quill::agent::ui_driver::redact::REGION_MENU)
            .occlude()
            .flex()
            .flex_col()
            .min_w(px(200.))
            .menu_panel(self.menu_look(), cx)
            .children(rows);
        DismissLayer::menu(
            "story-menu-overlay",
            cx.listener(|this, _, _, cx| {
                this.chat_list.global.story_menu = None;
                cx.notify();
            }),
        )
        .layer(|layer| layer.track_focus(&self.frame.menu.focus))
        .anchored(
            position, // The menu of a chat's stories is cut with that
            // chat's row by the UI driver.
            div()
                .id("story-menu-chat")
                .role(gpui_kit::Role::Group)
                .a11y_tag(quill::agent::ui_driver::redact::chat_tag(chat_id))
                .child(panel),
            self.look(),
            cx,
        )
        .focus_trap("story-menu-focus", &self.frame.menu.focus)
    }
}
