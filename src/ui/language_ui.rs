//! Settings → Language (tdesktop `boxes/language_box.cpp`): the translate
//! options, a search field, the packs used before and the official packs.
//! Picking a pack switches the interface at once; the strings come from
//! TDLib (docs/decisions/language-packs.md).
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::language_state::LanguageBox;
use super::language_state::LanguageFile;
use crate::ui::status_note::StatusNote;
use crate::ui::user_error::user_error_for;
use gpui_kit::component::button::*;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::prefs::{self, LanguageChoice};
use quill::lang::{keys, tr, tr_with};
use quill::state::translated_percent;
use quill::state::{LanguageEvent, LanguageReady};
use quill::telegram::envelope::LanguagePackInfoData;

/// One row of the box.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LanguageRow {
    pub(super) info: LanguagePackInfoData,
    /// A pack from the recent list (shareable, removable).
    pub(super) recent: bool,
}

/// The sections of the box.
#[derive(Debug, Default, PartialEq)]
pub(super) struct LanguageLists {
    pub(super) recent: Vec<LanguageRow>,
    pub(super) official: Vec<LanguageRow>,
    /// Community packs Telegram marks as beta, minus any already listed.
    pub(super) beta: Vec<LanguageRow>,
}

/// The rows of the box: recent packs that are not official first, then
/// the official list (tdesktop `PrepareLists`), then the beta packs, all
/// filtered by `query`.
pub(super) fn language_rows(
    official: &[LanguagePackInfoData],
    beta: &[LanguagePackInfoData],
    recent: &[LanguageChoice],
    current: &str,
    query: &str,
) -> LanguageLists {
    let mut recent: Vec<LanguageRow> = recent
        .iter()
        .filter(|choice| !official.iter().any(|o| o.id == choice.pack_id))
        .map(|choice| LanguageRow {
            info: quill_info_of(choice),
            recent: true,
        })
        .collect();
    // The current pack goes first.
    recent.sort_by_key(|row| row.info.id != current);
    let official: Vec<LanguageRow> = official
        .iter()
        .filter(|info| info.is_official)
        .map(|info| LanguageRow {
            info: info.clone(),
            recent: false,
        })
        .collect();
    let listed = |id: &str| recent.iter().chain(&official).any(|row| row.info.id == id);
    let beta: Vec<LanguageRow> = beta
        .iter()
        .filter(|info| !listed(&info.id))
        .map(|info| LanguageRow {
            info: info.clone(),
            recent: false,
        })
        .collect();
    let keep = |row: &LanguageRow| {
        quill::lang::search::matches(query, &[&row.info.name, &row.info.native_name])
    };
    LanguageLists {
        recent: recent.into_iter().filter(keep).collect(),
        official: official.into_iter().filter(keep).collect(),
        beta: beta.into_iter().filter(keep).collect(),
    }
}

/// A pack's name without the " (beta)" or " (raw)" Telegram adds to beta
/// packs; the Beta section says it once.
fn shown_name(name: &str) -> &str {
    name.strip_suffix(" (beta)")
        .or_else(|| name.strip_suffix(" (raw)"))
        .unwrap_or(name)
}

fn quill_info_of(choice: &LanguageChoice) -> LanguagePackInfoData {
    LanguagePackInfoData {
        id: choice.pack_id.clone(),
        base_language_pack_id: choice.base_pack_id.clone(),
        name: choice.name.clone(),
        native_name: choice.native_name.clone(),
        plural_code: choice.plural_code.clone(),
        is_official: false,
        is_rtl: choice.is_rtl,
        is_beta: false,
        is_installed: true,
        total_string_count: 0,
        translated_string_count: 0,
    }
}

fn choice_of(info: &LanguagePackInfoData) -> LanguageChoice {
    LanguageChoice {
        pack_id: info.id.clone(),
        base_pack_id: info.base_language_pack_id.clone(),
        plural_code: info.plural_code.clone(),
        is_rtl: info.is_rtl,
        name: info.name.clone(),
        native_name: info.native_name.clone(),
    }
}

/// The id of the pack in use (`"en"` for the built-in English).
fn current_id() -> String {
    quill::lang::current_pack_id()
}

/// Installs `snapshot` as the interface's strings and points the kit's own
/// strings (calendar days, input menus) at the same language where the kit
/// has it. It also rebuilds the menus, which keep the strings they were
/// built with: the app's menus, then the kit menu bar of the main window
/// (Linux, Windows), which copies them. The bar reloads on the next turn,
/// since a pack installed while `QuillApp` is being built
/// (`LanguageUi::new`) has no bar on `self` yet.
pub(super) fn install_pack(snapshot: Option<quill::lang::Snapshot>, cx: &mut Context<QuillApp>) {
    quill::lang::install(snapshot);
    // The tray menu is in the interface language: resync it now, not on
    // the chrome loop's next idle pass.
    quill::wake::CHROME.poke();
    super::refresh_app_menus(cx);
    let app = cx.weak_entity();
    // screen-scope: the pack is app-wide; every signed-in account's titles
    // follow it, whichever is on screen when the turn runs.
    cx.defer(move |cx| {
        let Ok((bar, main)) = app.update(cx, |this, cx| {
            this.localize_session_titles();
            cx.notify();
            (this.menu_bar.clone(), this.main_window.handle)
        }) else {
            return;
        };
        // window-scope: the bar is the main window's; an active bar gives
        // focus back there as it reloads.
        let in_main = main.is_some_and(|main| {
            main.update(cx, |_, window, cx| {
                bar.update(cx, |bar, cx| bar.reload(Some(window), cx));
            })
            .is_ok()
        });
        if !in_main {
            bar.update(cx, |bar, cx| bar.reload(None, cx));
        }
    });
    let current = quill::lang::current();
    gpui_kit::component::set_locale(current.as_deref().map_or("en", kit_locale));
}

impl QuillApp {
    /// Every signed-in account's stored titles follow the new pack (the
    /// Replies chat's name).
    fn localize_session_titles(&mut self) {
        if let Some(session) = self.session_mut() {
            session.localize_titles();
        }
        for client in self.background.clients_mut().iter_mut() {
            if let Some(live) = client.live_mut() {
                live.driver.session.localize_titles();
            }
        }
    }
}

/// The kit's locale for the installed strings. Chinese follows the Quill
/// overlay layered under the pack, so the kit and Quill's own strings show
/// the same script; without one it is told from the pack id, else the
/// language ([`quill::lang::pack_id::chinese`]). The kit falls back to
/// English key by key, and has nothing for other languages.
fn kit_locale(snapshot: &quill::lang::Snapshot) -> &'static str {
    use quill::lang::pack_id::{Chinese, chinese};
    let script = chinese(snapshot.pack_id());
    match snapshot.overlay() {
        Some("zh-hans") => return "zh-CN",
        Some("zh-hant") if script == Some(Chinese::HongKong) => return "zh-HK",
        Some("zh-hant") => return "zh-TW",
        _ => {}
    }
    let language = snapshot.plural_code();
    match script.or_else(|| chinese(language)) {
        Some(Chinese::Simplified) => return "zh-CN",
        Some(Chinese::Traditional) => return "zh-TW",
        Some(Chinese::HongKong) => return "zh-HK",
        None => {}
    }
    let language = language.to_ascii_lowercase();
    match language.split(['-', '_']).next().unwrap_or_default() {
        "ar" => "ar",
        "da" => "da",
        "es" => "es",
        "fr" => "fr",
        "it" => "it",
        "ja" => "ja",
        "ko" => "ko",
        "pt" => "pt-BR",
        "ru" => "ru",
        "uk" => "uk",
        _ => "en",
    }
}

impl QuillApp {
    /// Settings → Language.
    pub(super) fn open_language_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some(quill::settings_catalog::Page::Language), cx);
        self.ensure_language_box(window, cx);
    }

    /// The page's search field, made once per visit, and the pack request
    /// of the account on screen: asked whenever its list was never asked
    /// for (a switch of account leaves the box and asks the new session).
    pub(crate) fn ensure_language_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.language.open.is_some() {
            self.ask_language_packs();
            return;
        }
        let search = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr(keys::PARTICIPANT_FILTER))
                .auto_grow(1, 1)
                .submit_on_enter(false)
        });
        let subscription = cx.subscribe_in(
            &search,
            window,
            |_this, _state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        );
        self.language.open = Some(LanguageBox {
            search,
            _search_subscription: subscription,
            removed: Vec::new(),
        });
        self.ask_language_packs();
        cx.notify();
    }

    /// `getLocalizationTargetInfo`, when this session was never asked. A
    /// failure is `Failed` (drawn with Retry), so this never repeats.
    fn ask_language_packs(&mut self) {
        if let Some(live) = self.live.as_mut()
            && live.driver.session.settings.language.packs.is_idle()
        {
            let _ = live.driver.request_language_packs();
        }
        if let Some(live) = self.live.as_mut() {
            live.driver.request_beta_language_packs(false);
        }
    }

    /// The Retry of a list that failed to load.
    fn retry_language_packs(&mut self, cx: &mut Context<Self>) {
        // The request begins the stage itself (Failed -> Loading); a send
        // that fails lands in Failed again, drawn with this Retry.
        if let Some(live) = self.live.as_mut()
            && live.driver.session.settings.language.packs.can_ask()
        {
            let _ = live.driver.request_language_packs();
        }
        if let Some(live) = self.live.as_mut() {
            live.driver.request_beta_language_packs(true);
        }
        cx.notify();
    }

    /// Leaving the page: drop the search field. Removed recent packs are
    /// already out of the list.
    pub(crate) fn leave_language_settings(&mut self) {
        self.language.open = None;
    }

    /// The recent packs the box shows: the kept ones, and the ones removed
    /// here back in their places (dimmed, with Restore).
    pub(super) fn shown_recent_languages(&self) -> Vec<LanguageChoice> {
        let mut shown = self.language.recent.clone();
        if let Some(open) = self.language.open.as_ref() {
            let mut removed: Vec<&(usize, LanguageChoice)> = open.removed.iter().collect();
            removed.sort_by_key(|(index, _)| *index);
            for (index, choice) in removed {
                // Picked again since it was removed: it is in the list.
                if shown.iter().all(|c| c.pack_id != choice.pack_id) {
                    shown.insert((*index).min(shown.len()), choice.clone());
                }
            }
        }
        shown
    }

    /// The official packs: TDLib's list, or the demo fixture.
    fn official_language_packs(&self) -> Vec<LanguagePackInfoData> {
        match self.live.as_ref() {
            Some(live) => live
                .driver
                .session
                .settings
                .language
                .packs
                .data()
                .cloned()
                .unwrap_or_default(),
            None => super::language_demo::demo_packs(),
        }
    }

    /// The beta packs translated far enough to list: TDLib's answers, or
    /// the demo fixture.
    fn beta_language_packs(&self) -> Vec<LanguagePackInfoData> {
        match self.live.as_ref() {
            Some(live) => live.driver.session.settings.language.listed_betas(),
            None => super::language_demo::demo_beta_packs(),
        }
    }

    /// A row was picked: switch to its pack. Nothing happens when it is
    /// already the target: the pack in use with no switch in flight, or the
    /// pack being fetched. Picking the pack in use during a switch cancels
    /// that switch.
    pub(super) fn choose_language(&mut self, info: LanguagePackInfoData, cx: &mut Context<Self>) {
        let in_flight = self.live.as_ref().and_then(|live| {
            live.driver
                .session
                .settings
                .language
                .switching()
                .map(|switch| switch.info.id.clone())
        });
        let target = in_flight.unwrap_or_else(current_id);
        if info.id == target {
            return;
        }
        match self.live.as_mut() {
            Some(live) => {
                if let Err(err) = live.driver.switch_language(info) {
                    self.set_note(StatusNote::error(user_error_for(
                        keys::Q_NOTES_FAILED_SWITCH_LANGUAGE,
                        &err,
                    )));
                }
            }
            None => {
                let ready = super::language_demo::demo_ready(info);
                self.install_language(ready, cx);
            }
        }
        cx.notify();
    }

    /// Takes what the language flow produced: strings to install, changed
    /// strings, a reload request or an error.
    pub(super) fn drain_language(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(state) = self
            .live
            .as_mut()
            .map(|live| &mut live.driver.session.settings.language)
        else {
            return false;
        };
        let events = std::mem::take(&mut state.events);
        let current = state.current.clone();
        let progressed = !events.is_empty();
        for event in events {
            match event {
                LanguageEvent::Install(ready) => self.install_language(ready, cx),
                LanguageEvent::Patch(patch) => {
                    if let Some(snapshot) = quill::lang::current()
                        && current
                            .as_ref()
                            .is_some_and(|info| info.id == snapshot.pack_id())
                    {
                        let next = snapshot.patched(patch.iter().map(|(k, v)| (k.as_str(), v)));
                        self.save_language_cache(&next, cx);
                        install_pack(Some(next), cx);
                        cx.refresh_windows();
                    }
                }
                // A switch the person started wins over a reload of the old
                // pack: its strings are newer anyway.
                LanguageEvent::Reload => {
                    if let (Some(info), Some(live)) = (current.clone(), self.live.as_mut())
                        && live.driver.session.settings.language.switching().is_none()
                    {
                        let _ = live.driver.switch_language(info);
                    }
                }
                LanguageEvent::SwitchFailed(error) => {
                    if let Some(live) = self.live.as_mut() {
                        let _ = live.driver.restore_language_option();
                    }
                    self.set_note(StatusNote::error(error));
                }
            }
        }
        progressed
    }

    /// Makes `ready` the interface's strings, remembers the choice and
    /// redraws every window.
    pub(super) fn install_language(&mut self, ready: LanguageReady, cx: &mut Context<Self>) {
        let choice = choice_of(&ready.info);
        let snapshot = (!choice.is_builtin())
            .then(|| prefs::build_snapshot(&choice, &ready.base, &ready.pack));
        if let Some(snapshot) = snapshot.as_ref() {
            self.save_language_cache(snapshot, cx);
        }
        if !ready.info.is_official && !choice.is_builtin() {
            self.language.recent = prefs::with_recent(&self.language.recent, &choice);
            // Picked again: it is in the list, no longer a removed row.
            if let Some(open) = self.language.open.as_mut() {
                open.removed.retain(|(_, c)| c.pack_id != choice.pack_id);
            }
        }
        self.sync_language_tag(&choice.pack_id);
        install_pack(snapshot, cx);
        if let Some(root) = self.language_root() {
            let recent = self.language.recent.clone();
            let choice = if choice.is_builtin() {
                LanguageChoice::default()
            } else {
                choice
            };
            let recent_root = root.clone();
            self.language
                .writes
                .spawn(LanguageFile::Choice, cx, move || {
                    let _ = prefs::save_choice(&root, &choice);
                });
            self.language
                .writes
                .spawn(LanguageFile::Recent, cx, move || {
                    let _ = prefs::save_recent(&recent_root, &recent);
                });
        }
        cx.refresh_windows();
    }

    /// Keeps the language tag TDLib reports to Telegram
    /// (`system_language_code`, read at the next start) in step with the
    /// interface language when Quill knows that tag.
    fn sync_language_tag(&mut self, pack_id: &str) {
        let primary = pack_id.split('-').next().unwrap_or_default();
        let code = if primary.is_empty() { "en" } else { primary };
        if !quill::settings::SUPPORTED_LANGUAGES
            .iter()
            .any(|(known, _)| *known == code)
        {
            return;
        }
        if let Some(live) = self.live.as_mut()
            && live
                .driver
                .session
                .settings
                .language_prefs
                .system_language_code
                != code
        {
            live.driver
                .session
                .settings
                .language_prefs
                .system_language_code = code.to_string();
            // Best effort: the tag only matters from the next start.
            live.driver.save_language_prefs();
        }
    }

    fn save_language_cache(&mut self, snapshot: &quill::lang::Snapshot, cx: &mut Context<Self>) {
        let Some(root) = self.language_root() else {
            return;
        };
        let entries = snapshot.entries();
        let pack_id = snapshot.pack_id().to_string();
        self.language
            .writes
            .spawn(LanguageFile::Cache, cx, move || {
                let _ = prefs::save_cache_entries(&root, &pack_id, entries);
            });
    }

    /// Where the choice is saved; demos never write it.
    fn language_root(&self) -> Option<std::path::PathBuf> {
        self.live.as_ref()?;
        quill::settings::safe_app_root()
    }

    /// Delete a recent pack at once (the list on disk loses it), or put
    /// back one deleted here.
    pub(super) fn remove_recent_language(
        &mut self,
        id: &str,
        restore: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.language.open.as_mut() else {
            return;
        };
        if restore {
            if let Some(at) = open.removed.iter().position(|(_, c)| c.pack_id == id) {
                let (index, choice) = open.removed.remove(at);
                let at = index.min(self.language.recent.len());
                self.language.recent.insert(at, choice);
            }
        } else if let Some(index) = self.language.recent.iter().position(|c| c.pack_id == id) {
            let choice = self.language.recent.remove(index);
            open.removed.push((index, choice));
        }
        if let Some(root) = self.language_root() {
            let kept = self.language.recent.clone();
            self.language
                .writes
                .spawn(LanguageFile::Recent, cx, move || {
                    let _ = prefs::save_recent(&root, &kept);
                });
        }
        cx.notify();
    }

    fn language_row(&self, row: LanguageRow, current: &str, cx: &mut Context<Self>) -> AnyElement {
        let id = row.info.id.clone();
        let checked = id == current || (current == "en" && id.is_empty());
        let removed = self
            .language
            .open
            .as_ref()
            .is_some_and(|open| open.removed.iter().any(|(_, c)| c.pack_id == id));
        let theme = cx.theme();
        let (hover, muted) = (theme.accent, theme.muted_foreground);
        let name = if row.info.name.is_empty() {
            row.info.id.clone()
        } else {
            shown_name(&row.info.name).to_string()
        };
        let native = shown_name(&row.info.native_name).to_string();
        // Beta rows say how far the community got.
        let detail = (row.info.is_beta && !row.recent)
            .then(|| translated_percent(&row.info))
            .filter(|percent| *percent < 100)
            .map_or(native.clone(), |percent| {
                let progress = tr_with(
                    keys::Q_LANGUAGE_TRANSLATED_PERCENT,
                    &[("percent", &percent.to_string())],
                );
                if native.is_empty() {
                    progress
                } else {
                    format!("{native} · {progress}")
                }
            });
        let pick = row.info.clone();
        let mut line = div()
            .id(SharedString::from(format!("language-row-{id}")))
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .when(removed, |row| row.opacity(0.5))
            .on_click(cx.listener(move |this, _, _, cx| this.choose_language(pick.clone(), cx)))
            .child(
                Radio::new(SharedString::from(format!("language-radio-{id}")))
                    .checked(checked)
                    .accessibility_label(name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().child(name))
                    .when(!detail.is_empty(), |col| {
                        col.child(div().text_xs().text_color(muted).child(detail))
                    }),
            );
        // TDLib's local packs (ids starting with `X`) have no link.
        let local = id.starts_with('X');
        if row.recent && !(checked && local) {
            let can_share = !local;
            let can_remove = !checked;
            let owner = cx.entity().downgrade();
            line = line.child(
                Button::new(SharedString::from(format!("language-menu-{id}")))
                    .icon(gpui_kit::assets::IconName::EllipsisVertical)
                    .ghost()
                    .small()
                    .dropdown_menu(move |mut menu, _, _| {
                        if can_share {
                            let owner = owner.clone();
                            let link = format!("https://t.me/setlanguage/{id}");
                            menu = menu.item(
                                PopupMenuItem::new(tr(keys::PROXY_EDIT_SHARE))
                                    .icon(gpui_kit::assets::IconName::Share2)
                                    .on_click(move |_, _, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.copy_profile_text(
                                                &link,
                                                tr(keys::USERNAME_COPIED),
                                                cx,
                                            )
                                        });
                                    }),
                            );
                        }
                        if can_remove {
                            let owner = owner.clone();
                            let id = id.clone();
                            let (label, icon) = if removed {
                                (
                                    tr(keys::PROXY_MENU_RESTORE),
                                    gpui_kit::assets::IconName::Undo2,
                                )
                            } else {
                                (
                                    tr(keys::PROXY_MENU_DELETE),
                                    gpui_kit::assets::IconName::Trash,
                                )
                            };
                            menu = menu.item(PopupMenuItem::new(label).icon(icon).on_click(
                                move |_, _, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.remove_recent_language(&id, removed, cx)
                                    });
                                },
                            ));
                        }
                        menu
                    }),
            );
        }
        line.into_any_element()
    }

    pub(crate) fn language_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(search) = self.language.open.as_ref().map(|open| open.search.clone()) else {
            return div().into_any_element();
        };
        let query = search.read(cx).value().to_string();
        let current = current_id();
        let official = self.official_language_packs();
        let shown_recent = self.shown_recent_languages();
        let betas = self.beta_language_packs();
        let LanguageLists {
            recent,
            official,
            beta,
        } = language_rows(&official, &betas, &shown_recent, &current, &query);
        let packs = self
            .live
            .as_ref()
            .map(|l| &l.driver.session.settings.language.packs);
        let loading = official.is_empty() && packs.is_some_and(|p| p.is_loading());
        let failed = official.is_empty() && packs.is_some_and(|p| p.error().is_some());
        let border = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let empty = recent.is_empty() && official.is_empty() && !loading && !failed;
        let recent_rows: Vec<AnyElement> = recent
            .into_iter()
            .map(|row| self.language_row(row, &current, cx))
            .collect();
        let has_recent = !recent_rows.is_empty();
        let official_rows: Vec<AnyElement> = official
            .into_iter()
            .map(|row| self.language_row(row, &current, cx))
            .collect();
        let beta_rows: Vec<AnyElement> = beta
            .into_iter()
            .map(|row| self.language_row(row, &current, cx))
            .collect();
        let beta_section = (!beta_rows.is_empty()).then(|| {
            crate::ui::settings_window::rows::group(
                Some(tr(keys::Q_LANGUAGE_BETA_TITLE)),
                [div()
                    .id("language-beta-rows")
                    .flex()
                    .flex_col()
                    .children(beta_rows)
                    .child(
                        div()
                            .px_3()
                            .pt_1()
                            .pb_2()
                            .text_xs()
                            .text_color(muted)
                            .child(tr(keys::Q_LANGUAGE_BETA_ABOUT)),
                    )
                    .into_any_element()],
            )
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.translate_settings_section(cx))
            .child(
                Textarea::new(&search)
                    .aria_label(tr(keys::PARTICIPANT_FILTER))
                    .h(px(40.)),
            )
            .child(crate::ui::settings_window::rows::group(
                None,
                [self.setting_spot(
                    &["language.interface_language"],
                    div()
                        .id("language-rows")
                        .flex()
                        .flex_col()
                        .children(recent_rows)
                        .when(has_recent, |col| {
                            col.child(div().my_1().h(px(1.)).bg(border))
                        })
                        .children(official_rows)
                        .when(loading, |col| {
                            col.child(gpui_kit::component::spinner::Spinner::new().small())
                        })
                        .when(failed, |col| {
                            col.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .px_3()
                                    .py_2()
                                    .child(
                                        div()
                                            .id("language-load-error")
                                            .flex_1()
                                            .text_sm()
                                            .text_color(super::danger())
                                            .child(tr(keys::Q_PREFS_COULDNT_LOAD)),
                                    )
                                    .child(
                                        Button::new("language-retry")
                                            .label(tr(keys::Q_CHAT_RETRY))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.retry_language_packs(cx)
                                            })),
                                    ),
                            )
                        })
                        .when(empty, |col| {
                            col.child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(tr(keys::LANGUAGES_NONE)),
                            )
                        })
                        .into_any_element(),
                    cx,
                )],
            ))
            .children(beta_section)
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "language_ui_tests.rs"]
mod tests;

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "language_box_tests.rs"]
mod box_tests;
