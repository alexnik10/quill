//! The What's New window: every Quill release with its notes, newest first,
//! in a window of its own. It opens from the settings sidebar, About and the
//! update banner, and never on its own.
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use super::a11y::A11yExt as _;
use super::frame_clock::follow_app;
use super::window_frame::{FrameTitleBar, titlebar_hidden, window_decorations};
use gpui_kit::accesskit::Live;
use gpui_kit::component::button::*;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr, tr_with};
use quill::release_notes::{ReleaseNote, Standing};
use std::rc::Rc;

#[cfg(feature = "demo-capture")]
#[path = "whats_new_demo.rs"]
mod demo;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "whats_new_tests.rs"]
mod tests;

/// The release notes: not asked for yet, being fetched, loaded, or the
/// fetch failed (Retry asks again).
#[derive(Default)]
pub(crate) enum Notes {
    #[default]
    Idle,
    /// The fetch is out; it is `_fetch`, so another load or the app
    /// going away drops it and a late answer never lands. `stale` are the
    /// notes of an earlier load, shown meanwhile and kept if this fetch
    /// fails.
    Loading {
        stale: Option<Rc<Vec<ReleaseNote>>>,
        _fetch: Task<()>,
    },
    Loaded(Rc<Vec<ReleaseNote>>),
    Failed,
}

/// The window: not open, being opened (deferred), or open. The deferred
/// open is the variant's task, so the app going away drops it.
#[derive(Default)]
enum WhatsNewWindow {
    #[default]
    Closed,
    Opening {
        _task: Task<()>,
    },
    Open(AnyWindowHandle),
}

#[derive(Default)]
pub(crate) struct WhatsNewUi {
    window: WhatsNewWindow,
    pub(crate) notes: Notes,
}

impl QuillApp {
    /// Shows the window, raising it when it is already open, and loads the
    /// notes each time it is asked for (a release may have come out since
    /// the last load; the notes shown stay until the new ones land).
    pub(crate) fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.preferences.whats_new.notes, Notes::Loading { .. }) {
            self.load_release_notes(cx);
        }
        match &self.preferences.whats_new.window {
            WhatsNewWindow::Open(handle) => {
                let raised = handle.update(cx, |_, window, _| window.activate_window());
                if raised.is_ok() {
                    return;
                }
                self.preferences.whats_new.window = WhatsNewWindow::Closed;
            }
            WhatsNewWindow::Opening { .. } => return,
            WhatsNewWindow::Closed => {}
        }
        let owner = cx.entity();
        let task = cx.spawn(async move |this, cx| {
            let opened = cx.update(|cx| open_window(owner, cx)).await;
            let handle = match opened {
                Ok(handle) => Some(handle.into()),
                Err(error) => {
                    eprintln!("quill: could not open the What's New window: {error}");
                    None
                }
            };
            let _ = this.update(cx, |app, cx| {
                app.preferences.whats_new.window =
                    handle.map_or(WhatsNewWindow::Closed, WhatsNewWindow::Open);
                cx.notify();
            });
        });
        self.preferences.whats_new.window = WhatsNewWindow::Opening { _task: task };
    }

    fn load_release_notes(&mut self, cx: &mut Context<Self>) {
        if self.demo_session.is_some() {
            return;
        }
        let stale = match std::mem::take(&mut self.preferences.whats_new.notes) {
            Notes::Loaded(notes) => Some(notes),
            Notes::Loading { stale, .. } => stale,
            Notes::Idle | Notes::Failed => None,
        };
        let fetch = cx
            .background_executor()
            .spawn(async move { quill::release_notes::fetch() });
        let task = cx.spawn(async move |this, cx| {
            let result = fetch.await;
            let _ = this.update(cx, |app, cx| app.finish_release_notes(result.ok(), cx));
        });
        self.preferences.whats_new.notes = Notes::Loading {
            stale,
            _fetch: task,
        };
        cx.notify();
    }

    /// The fetch answered (`None` when it failed): the new notes, or the
    /// ones shown before, or the failure when there were none.
    fn finish_release_notes(&mut self, fetched: Option<Vec<ReleaseNote>>, cx: &mut Context<Self>) {
        if !matches!(self.preferences.whats_new.notes, Notes::Loading { .. }) {
            return;
        }
        let Notes::Loading { stale, .. } = std::mem::take(&mut self.preferences.whats_new.notes)
        else {
            return;
        };
        self.preferences.whats_new.notes = match (fetched, stale) {
            (Some(notes), _) => Notes::Loaded(Rc::new(notes)),
            (None, Some(stale)) => Notes::Loaded(stale),
            (None, None) => Notes::Failed,
        };
        cx.notify();
    }

    fn whats_new_closed(&mut self, cx: &mut Context<Self>) {
        if matches!(self.preferences.whats_new.window, WhatsNewWindow::Open(_)) {
            self.preferences.whats_new.window = WhatsNewWindow::Closed;
        }
        cx.notify();
    }
}

fn open_window(
    owner: Entity<QuillApp>,
    cx: &mut App,
) -> Task<gpui_kit::Result<WindowHandle<Root>>> {
    let bounds = Bounds::centered(None, size(px(620.), px(760.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(420.), px(420.))),
        titlebar: Some(TitlebarOptions {
            title: Some(tr(keys::Q_WHATS_NEW_TITLE).into()),
            appears_transparent: titlebar_hidden(),
            ..TitleBar::title_bar_options()
        }),
        app_owns_titlebar_drag: true,
        window_decorations: window_decorations(),
        app_id: Some(quill::desktop_app_id::get().into()),
        focus: true,
        show: true,
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        let weak = owner.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = weak.update(cx, |app, cx| app.whats_new_closed(cx));
            true
        });
        window.activate_window();
        let view = cx.new(|cx| WhatsNewView {
            _observe: follow_app(&owner, cx),
            owner: owner.downgrade(),
            focus: cx.focus_handle(),
        });
        window.focus(&view.focus_handle(cx), cx);
        cx.new(|cx| Root::new(view, window, cx))
    })
}

pub(crate) struct WhatsNewView {
    owner: WeakEntity<QuillApp>,
    focus: FocusHandle,
    _observe: Subscription,
}

impl Focusable for WhatsNewView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn close(owner: &WeakEntity<QuillApp>, window: &mut Window, cx: &mut App) {
    let _ = owner.update(cx, |app, cx| app.whats_new_closed(cx));
    window.remove_window();
}

impl Render for WhatsNewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let owner = self.owner.clone();
        super::window_frame::sync(
            window,
            cx,
            owner
                .upgrade()
                .is_some_and(|app| app.read(cx).appearance.native_window_frame),
        );
        let body = owner
            .upgrade()
            .map(|app| app.update(cx, |app, cx| app.whats_new_body(cx)));
        let theme = cx.theme();
        div()
            .id("whats-new-window")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action({
                let owner = owner.clone();
                move |_: &super::actions::CloseWindow, window, cx| close(&owner, window, cx)
            })
            .on_key_down({
                let owner = owner.clone();
                move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        close(&owner, window, cx);
                    }
                }
            })
            .child(FrameTitleBar::new().on_close_window({
                let owner = owner.clone();
                move |_, window, cx| close(&owner, window, cx)
            }))
            .child(
                div()
                    .id("whats-new-scroll")
                    .a11y_landmark(Role::Main, tr(keys::Q_WHATS_NEW_TITLE))
                    .track_focus(&self.focus)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(body),
            )
    }
}

impl QuillApp {
    /// The window's content, from the loaded notes alone.
    fn whats_new_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let notes = match &self.preferences.whats_new.notes {
            Notes::Loaded(notes)
            | Notes::Loading {
                stale: Some(notes), ..
            } => Some(notes.clone()),
            Notes::Idle | Notes::Loading { stale: None, .. } | Notes::Failed => None,
        };
        let content = match (&self.preferences.whats_new.notes, notes) {
            (_, Some(notes)) => div()
                .flex()
                .flex_col()
                .gap_8()
                .children(notes.iter().map(|note| release_section(note, cx)))
                .into_any_element(),
            (Notes::Idle | Notes::Loading { .. } | Notes::Loaded(_), None) => div()
                .id("whats-new-loading")
                .role(Role::Status)
                .aria_label(tr(keys::Q_WHATS_NEW_LOADING))
                .a11y_busy(true)
                .a11y_live(Live::Polite)
                .flex()
                .items_center()
                .gap_2()
                .py_8()
                .text_sm()
                .text_color(muted)
                .child(Spinner::new().small())
                .child(tr(keys::Q_WHATS_NEW_LOADING))
                .into_any_element(),
            (Notes::Failed, None) => div()
                .id("whats-new-failed")
                .role(Role::Alert)
                .aria_label(tr(keys::Q_WHATS_NEW_FAILED))
                .a11y_live(Live::Assertive)
                .flex()
                .flex_col()
                .items_start()
                .gap_3()
                .py_8()
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(tr(keys::Q_WHATS_NEW_FAILED)),
                )
                .child(
                    Button::new("whats-new-retry")
                        .label(tr(keys::Q_WHATS_NEW_RETRY))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.load_release_notes(cx))),
                )
                .into_any_element(),
        };
        let version_line = quill::settings_account::current_version_line();
        div()
            .w_full()
            .max_w(px(640.))
            .mx_auto()
            .px_8()
            .pt_6()
            .pb_10()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id("whats-new-title")
                            .a11y_heading(1)
                            .aria_label(tr(keys::Q_WHATS_NEW_TITLE))
                            .text_2xl()
                            .font_semibold()
                            .child(tr(keys::Q_WHATS_NEW_TITLE)),
                    )
                    .child(
                        div()
                            .id("whats-new-version")
                            .role(Role::Label)
                            .aria_label(version_line.clone())
                            .text_sm()
                            .text_color(muted)
                            .child(version_line),
                    ),
            )
            .child(content)
            .child(
                div().flex().child(
                    Button::new("whats-new-all-releases")
                        .label(tr(keys::Q_WHATS_NEW_ALL_RELEASES))
                        .link()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_link(quill::updater::RELEASES_URL, cx)
                        })),
                ),
            )
            .into_any_element()
    }
}

/// One release: its version, how it relates to this Quill, the date it came
/// out, and its notes.
fn release_section(note: &ReleaseNote, cx: &mut Context<QuillApp>) -> AnyElement {
    let theme = cx.theme();
    let standing = note.standing(quill::version::APP);
    let date = note.published.map(|unix| {
        quill::local_time::day_label(
            &quill::local_time::civil_local(unix),
            &quill::local_time::civil_local(quill::local_time::now_unix()),
        )
    });
    let url = note.url.clone();
    let id = SharedString::from(format!("whats-new-{}", note.version));
    let selector = format!("whats-new-release-{}", note.version);
    let version_heading = tr_with(
        keys::Q_OPS_QUILL,
        &[("quill_version_app", note.version.as_str())],
    );
    let mut heading_parts = vec![version_heading.clone()];
    if standing == Standing::Installed {
        heading_parts.push(tr(keys::Q_WHATS_NEW_INSTALLED).to_string());
    } else if standing == Standing::Newer {
        heading_parts.push(tr(keys::Q_WHATS_NEW_AVAILABLE).to_string());
    }
    if note.prerelease {
        heading_parts.push(tr(keys::Q_WHATS_NEW_BETA).to_string());
    }
    if let Some(date_label) = &date {
        heading_parts.push(date_label.clone());
    }
    let heading_label = heading_parts.join(", ");
    div()
        .id(id.clone())
        .debug_selector(move || selector.clone())
        .flex()
        .flex_col()
        .gap_3()
        .pt_6()
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id(SharedString::from(format!("{id}-heading")))
                        .a11y_heading(2)
                        .aria_label(heading_label)
                        .text_lg()
                        .font_semibold()
                        .child(version_heading),
                )
                .when(standing == Standing::Installed, |row| {
                    row.child(
                        div().debug_selector(|| "whats-new-installed".into()).child(
                            Tag::secondary()
                                .small()
                                .child(tr(keys::Q_WHATS_NEW_INSTALLED)),
                        ),
                    )
                })
                .when(standing == Standing::Newer, |row| {
                    row.child(
                        Tag::primary()
                            .small()
                            .child(tr(keys::Q_WHATS_NEW_AVAILABLE)),
                    )
                })
                .when(note.prerelease, |row| {
                    row.child(
                        Tag::secondary()
                            .outline()
                            .small()
                            .child(tr(keys::Q_WHATS_NEW_BETA)),
                    )
                })
                .child(div().flex_1())
                .children(date.map(|date| {
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(date)
                })),
        )
        .child(if note.notes.is_empty() {
            div()
                .id(SharedString::from(format!("{id}-empty")))
                .role(Role::Label)
                .aria_label(tr(keys::Q_OPS_NO_RELEASE_NOTES_WERE_PROVIDED))
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(tr(keys::Q_OPS_NO_RELEASE_NOTES_WERE_PROVIDED))
                .into_any_element()
        } else {
            release_notes_markdown(format!("{id}-notes"), note.notes.clone())
        })
        .child(
            div().flex().child(
                Button::new(SharedString::from(format!("{id}-github")))
                    .label(tr(keys::Q_OPS_VIEW_RELEASE_ON_GITHUB))
                    .accessibility_label(tr_with(
                        keys::Q_SR_VIEW_RELEASE_ON_GITHUB,
                        &[("version", note.version.as_str())],
                    ))
                    .link()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_link(&url, cx))),
            ),
        )
        .into_any_element()
}

/// A release's notes as the markdown they are written in, small, with
/// their own headings sitting under the version or section above them.
pub(super) fn release_notes_markdown(
    id: impl Into<SharedString>,
    notes: impl Into<SharedString>,
) -> AnyElement {
    TextView::markdown(id.into(), notes.into())
        .text_sm()
        .style(
            TextViewStyle::default()
                .heading_font_size(|level, _| px(if level <= 2 { 15. } else { 14. })),
        )
        .selectable(true)
        .into_any_element()
}

#[cfg(feature = "demo-capture")]
impl QuillApp {
    /// Screenshot demos and tests: the notes as if just loaded.
    pub(crate) fn use_release_notes(&mut self, notes: Vec<ReleaseNote>) {
        self.preferences.whats_new.notes = Notes::Loaded(Rc::new(notes));
    }

    #[cfg(test)]
    pub(crate) fn whats_new_window(&self) -> Option<AnyWindowHandle> {
        match &self.preferences.whats_new.window {
            WhatsNewWindow::Open(handle) => Some(*handle),
            WhatsNewWindow::Closed | WhatsNewWindow::Opening { .. } => None,
        }
    }
}
