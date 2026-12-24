//! The composer's menus and media panel left open behind Settings keep
//! their state and take no key there (`ui/window_keys.rs`). The quick
//! reaction selector is drawn over Settings, and a chat window never draws
//! Settings: their keys stay.

use super::*;
use crate::ui::media_panel::PanelTab;
use gpui_kit::{AnyWindowHandle, Focusable, Window, point};
use quill::ids::ChatId;
use quill::state::fetch::Fetch;
use quill::state::{InlineBotResolve, InlineMore, InlineQueryFetch, InlineQuerySlot};
use quill::telegram::envelope::{InlineQueryResultSummary, InlineResultKind};

/// Type `text` into the composer, caret at the end.
fn draft(
    app: &mut QuillApp,
    text: &str,
    window: &mut Window,
    cx: &mut gpui_kit::Context<QuillApp>,
) {
    app.composer.update(cx, |input, cx| {
        input.set_value(text, window, cx);
        input.focus(window, cx);
        let end = input.value().len();
        input.set_selected_range(end..end, cx);
    });
}

fn composer_text(ui: &mut Ui) -> String {
    ui.app
        .read_with(&ui.vcx, |app, cx| app.composer.read(cx).value().to_string())
}

/// One menu: how to leave it open, and what it looks like (`None`: closed).
struct Menu {
    demo: &'static str,
    open: fn(&mut Ui),
    state: fn(&QuillApp, &gpui_kit::App) -> Option<String>,
}

fn act(
    ui: &mut Ui,
    act: impl FnOnce(&mut QuillApp, &mut Window, &mut gpui_kit::Context<QuillApp>),
) {
    ui.app.update_in(&mut ui.vcx, |app, window, cx| {
        act(app, window, cx);
        cx.notify();
    });
    ui.frames();
}

fn state(ui: &mut Ui, menu: &Menu) -> Option<String> {
    ui.app.read_with(&ui.vcx, menu.state)
}

const COMMANDS: Menu = Menu {
    demo: "ready-group-commands",
    open: |ui| ui.frames(),
    state: |app, _| {
        let menu = &app.chat_ui.command_menu;
        menu.is_open().then(|| menu.selected().to_string())
    },
};

const MENTIONS: Menu = Menu {
    demo: "ready-group-commands",
    open: |ui| {
        act(ui, |app, window, cx| {
            draft(app, "@", window, cx);
            app.sync_command_menu(cx);
            let session = app.demo_session.as_mut().expect("demo session");
            let chat_id = session.open_chat_id().expect("an open chat");
            let users: Vec<i64> = session.users.keys().copied().take(3).collect();
            assert!(users.len() > 1, "two users to step between");
            session.messages.mention_search = Some(quill::state::MentionSearch {
                chat_id,
                query: String::new(),
                members: Fetch::Ready(users),
            });
        });
    },
    state: |app, cx| {
        app.mention_trigger(cx)?;
        app.session()?.messages.mention_search.as_ref()?;
        Some(app.composer_ui.mention_selected.to_string())
    },
};

const EMOJI_STRIP: Menu = Menu {
    demo: "ready-chats",
    open: |ui| {
        act(ui, |app, window, cx| {
            let session = app.demo_session.as_mut().expect("demo session");
            let lookups = &mut session.stickers.emoji.keyword_lookups;
            let id = quill::ids::RequestId(800_000);
            lookups.sent(id, "pizza".to_string());
            lookups.answered(
                id,
                ["🍕", "🧀"]
                    .iter()
                    .map(|emoji| quill::telegram::envelope_emoji::EmojiKeyword {
                        emoji: emoji.to_string(),
                        keyword: "pizza".to_string(),
                    })
                    .collect(),
            );
            draft(app, ":pizza", window, cx);
            app.sync_suggest_menu(true, cx);
        });
    },
    state: |app, _| {
        app.composer_ui
            .suggest
            .active()
            .map(|rows| format!("{:?}", rows.selected))
    },
};

const INLINE_RESULTS: Menu = Menu {
    demo: "ready-chats",
    open: |ui| {
        act(ui, |app, window, cx| {
            let session = app.demo_session.as_mut().expect("demo session");
            let chat_id = session.open_chat_id().expect("an open chat");
            session.bots.set_inline_bot(InlineBotResolve::Resolved {
                username: "gif".into(),
                user_id: 77,
                is_inline: Some(true),
            });
            let result = |id: &str| InlineQueryResultSummary {
                id: id.into(),
                kind: InlineResultKind::Article,
                title: id.into(),
                description: String::new(),
                query_id: 1,
                media: None,
                clip: None,
                preview_clip: None,
            };
            session.bots.inline_query = Some(InlineQuerySlot {
                chat_id,
                bot_user_id: 77,
                query: "cats".into(),
                fetch: InlineQueryFetch::Loaded {
                    inline_query_id: 1,
                    button: None,
                    results: vec![result("a"), result("b")],
                    next_offset: String::new(),
                    more: InlineMore::Idle,
                },
            });
            draft(app, "@gif cats", window, cx);
            app.chat_ui.inline.open();
        });
    },
    state: |app, _| {
        app.chat_ui
            .inline
            .is_open()
            .then(|| app.chat_ui.inline.selected().to_string())
    },
};

const STICKER_SUGGESTIONS: Menu = Menu {
    demo: "ready-sticker-suggest",
    open: |ui| {
        act(ui, |app, window, cx| {
            let focus = app.composer.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
    },
    state: |app, _| {
        let session = app.session()?;
        (!session.stickers.stickers.suggestions.is_empty()
            && app.composer_ui.suggest.stickers_dismissed.is_none())
        .then(|| "shown".into())
    },
};

fn panel_state(app: &QuillApp, _: &gpui_kit::App) -> Option<String> {
    let panel = &app.pickers.media_panel;
    panel.is_open().then(|| panel.shows_gifs().to_string())
}

const EMOJI_PANEL: Menu = Menu {
    demo: "ready-chats",
    open: |ui| act(ui, |app, _, cx| app.toggle_media_panel(PanelTab::Emoji, cx)),
    state: panel_state,
};

const STICKER_PANEL: Menu = Menu {
    demo: "ready-chats",
    open: |ui| {
        act(ui, |app, _, cx| {
            app.toggle_media_panel(PanelTab::Stickers, cx)
        })
    },
    state: panel_state,
};

const GIF_PANEL: Menu = Menu {
    demo: "ready-chats",
    open: |ui| act(ui, |app, _, cx| app.toggle_media_panel(PanelTab::Gifs, cx)),
    state: panel_state,
};

/// Settings over the open menu: Escape goes one step back in Settings, and
/// the menu is as it was once Settings is closed.
fn escape_passes_by(cx: &mut TestAppContext, menu: &Menu) {
    for width in [WIDE, NARROW] {
        let mut ui = Ui::sized(cx, width, 800., menu.demo);
        ui.frames();
        (menu.open)(&mut ui);
        let before = state(&mut ui, menu);
        assert!(before.is_some(), "{}: it opened", menu.demo);
        ui.open_page(Page::Account);
        assert_eq!(state(&mut ui, menu), before, "Settings only covers it");
        ui.escape();
        if width == NARROW {
            assert!(ui.settings_open() && ui.page().is_none(), "the list");
            ui.escape();
        }
        assert!(!ui.settings_open(), "Escape steps back at {width}");
        assert_eq!(state(&mut ui, menu), before, "as it was at {width}");
    }
}

/// Up, Down and Tab in Settings belong to Settings.
fn keys_pass_by(cx: &mut TestAppContext, menu: &Menu) {
    let mut ui = Ui::sized(cx, WIDE, 800., menu.demo);
    ui.frames();
    (menu.open)(&mut ui);
    let before = state(&mut ui, menu);
    let text = composer_text(&mut ui);
    ui.open_page(Page::Account);
    act(&mut ui, |app, window, cx| {
        app.focus_settings_search(Some("no"), window, cx)
    });
    ui.vcx.simulate_keystrokes("down");
    ui.frames();
    assert_eq!(ui.read(|app| app.settings.search.selected()), 1, "Down");
    ui.vcx.simulate_keystrokes("up");
    ui.frames();
    assert_eq!(ui.read(|app| app.settings.search.selected()), 0, "Up");
    ui.vcx.simulate_keystrokes("tab");
    ui.frames();
    assert_eq!(state(&mut ui, menu), before, "the menu did not move");
    assert_eq!(composer_text(&mut ui), text, "Tab completed nothing");
}

macro_rules! menu_tests {
    ($($test:ident => $menu:ident),* $(,)?) => {$(
        mod $test {
            use super::*;

            #[gpui_kit::test]
            fn escape_in_settings_leaves_it(cx: &mut TestAppContext) {
                escape_passes_by(cx, &$menu);
            }
        }
    )*};
}

menu_tests!(
    command_menu => COMMANDS,
    mention_menu => MENTIONS,
    emoji_strip => EMOJI_STRIP,
    inline_results => INLINE_RESULTS,
    sticker_suggestions => STICKER_SUGGESTIONS,
    emoji_panel => EMOJI_PANEL,
    sticker_panel => STICKER_PANEL,
    gif_panel => GIF_PANEL,
);

#[gpui_kit::test]
fn arrows_and_tab_pass_by_the_command_menu(cx: &mut TestAppContext) {
    keys_pass_by(cx, &COMMANDS);
}

#[gpui_kit::test]
fn arrows_and_tab_pass_by_the_mention_menu(cx: &mut TestAppContext) {
    keys_pass_by(cx, &MENTIONS);
}

#[gpui_kit::test]
fn arrows_and_tab_pass_by_the_emoji_strip(cx: &mut TestAppContext) {
    keys_pass_by(cx, &EMOJI_STRIP);
}

#[gpui_kit::test]
fn arrows_and_tab_pass_by_the_inline_results(cx: &mut TestAppContext) {
    keys_pass_by(cx, &INLINE_RESULTS);
}

/// The Chats page's quick reaction selector is the media panel too, drawn
/// over Settings: Escape closes it first.
#[gpui_kit::test]
fn escape_closes_the_quick_reaction_selector_over_settings(cx: &mut TestAppContext) {
    let mut ui = Ui::sized(cx, WIDE, 800., "ready-chats");
    ui.open_page(Page::Chats);
    act(&mut ui, |app, window, cx| {
        app.open_quick_reaction_selector(point(px(500.), px(300.)), window, cx)
    });
    assert!(ui.read(|app| app.pickers.media_panel.is_open()));
    ui.escape();
    assert!(!ui.read(|app| app.pickers.media_panel.is_open()));
    assert!(ui.settings_open(), "Settings stays");
    assert_eq!(ui.page(), Some(Page::Chats));
}

/// Settings open in the main window changes nothing in a chat window.
#[gpui_kit::test]
fn a_chat_windows_menus_close_while_settings_is_open(cx: &mut TestAppContext) {
    let mut ui = Ui::sized(cx, WIDE, 800., "ready-chats");
    ui.frames();
    let main: AnyWindowHandle = ui.vcx.update(|window, _| window.window_handle());
    let open = ui.read(|app| app.session().and_then(|s| s.open_chat_id()));
    let other = ui.read(|app| {
        app.session()
            .and_then(|s| {
                s.chats
                    .keys()
                    .map(|id| ChatId(*id))
                    .find(|id| Some(*id) != open)
            })
            .expect("another chat")
    });
    act(&mut ui, |app, window, cx| {
        app.open_chat_in_new_window(other, window, cx)
    });
    let chat = ui
        .vcx
        .cx
        .windows()
        .into_iter()
        .find(|handle| handle.window_id() != main.window_id())
        .expect("the chat window");
    ui.open_page(Page::Account);
    let mut vcx = VisualTestContext::from_window(chat, &ui.vcx.cx);
    let app = ui.app.clone();
    app.update(&mut vcx, |app, cx| {
        app.in_window_scope(Some(other), cx, |app, cx| {
            app.toggle_media_panel(PanelTab::Emoji, cx);
        });
    });
    vcx.run_until_parked();
    let is_open = |vcx: &mut VisualTestContext| {
        app.update(vcx, |app, cx| {
            app.in_window_scope(Some(other), cx, |app, _| app.pickers.media_panel.is_open())
                == Some(true)
        })
    };
    assert!(is_open(&mut vcx), "the panel opened in the chat window");
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!is_open(&mut vcx), "Escape closed it");
    assert!(ui.settings_open(), "the main window's Settings stays");
}
