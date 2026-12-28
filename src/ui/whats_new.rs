//! The What's New window: every Quill release with its notes, newest first,
//! in a window of its own. It opens from the settings sidebar, About and the
//! update banner, and never on its own.
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use super::frame_clock::follow_app;
use super::window_frame::{FrameTitleBar, titlebar_hidden, window_decorations};
use crate::ui::scroll_bar::scroll_bar;
use gpui_kit::component::button::*;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::clock::{Duration, Instant};
use quill::lang::{keys, tr, tr_with};
use quill::release_notes::{Answer, Fetched, NotesError, Pages, ReleaseNote, Standing, Step};
use std::collections::HashMap;
use std::rc::Rc;

/// A whole load this young is shown again without asking GitHub.
const RECENT: Duration = Duration::from_secs(5 * 60);
/// How far above and below the window releases are laid out.
const OVERDRAW: f32 = 2000.;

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
    /// going away drops it and a late answer never lands. `shown` are the
    /// notes on screen: an earlier load's, then each page as it arrives.
    Loading {
        shown: Option<Rc<Vec<ReleaseNote>>>,
        _fetch: Task<()>,
    },
    Loaded(Rc<Vec<ReleaseNote>>, Freshness),
    Failed(NotesError),
}

/// Whether loaded notes stand in for asking again.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Freshness {
    /// Every page came, at `at`.
    Whole { at: Instant },
    /// A page failed, or the notes did not come from a load.
    Part,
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

/// Asks for one page of the release list.
pub(crate) type Source = std::sync::Arc<dyn Fn(&str) -> Answer + Send + Sync>;

pub(crate) struct WhatsNewUi {
    window: WhatsNewWindow,
    pub(crate) notes: Notes,
    /// GitHub; tests put their own here.
    pub(crate) source: Source,
}

impl Default for WhatsNewUi {
    fn default() -> Self {
        Self {
            window: WhatsNewWindow::default(),
            notes: Notes::default(),
            source: std::sync::Arc::new(quill::release_notes::request),
        }
    }
}

impl QuillApp {
    /// Shows the window, raising it when it is already open, and loads the
    /// notes unless a whole load is recent (the notes shown stay until the
    /// new ones land).
    pub(crate) fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        if self.release_notes_wanted(cx) {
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

    /// Whether opening the window should ask GitHub.
    fn release_notes_wanted(&self, cx: &App) -> bool {
        match &self.preferences.whats_new.notes {
            Notes::Loading { .. } => false,
            Notes::Loaded(notes, Freshness::Whole { at }) => {
                let age = cx
                    .background_executor()
                    .now()
                    .saturating_duration_since(*at);
                age >= RECENT || self.update_newer_than(notes)
            }
            Notes::Idle | Notes::Loaded(_, Freshness::Part) | Notes::Failed(_) => true,
        }
    }

    /// Whether the update check found a version above the newest note held.
    fn update_newer_than(&self, notes: &[ReleaseNote]) -> bool {
        let Some(found) = self.preferences.update_state.found_release() else {
            return false;
        };
        notes
            .first()
            .is_none_or(|newest| newest.standing(&found.version) == Standing::Older)
    }

    fn load_release_notes(&mut self, cx: &mut Context<Self>) {
        if self.demo_session.is_some() {
            return;
        }
        let shown = match std::mem::take(&mut self.preferences.whats_new.notes) {
            Notes::Loaded(notes, _) => Some(notes),
            Notes::Loading { shown, .. } => shown,
            Notes::Idle | Notes::Failed(_) => None,
        };
        let source = self.preferences.whats_new.source.clone();
        let task = cx.spawn(async move |this, cx| {
            let mut pages = Pages::default();
            loop {
                let source = source.clone();
                // Asked for and parsed off the UI thread: a page is up to
                // 1 MiB of JSON.
                let (read, step) = cx
                    .background_executor()
                    .spawn(async move {
                        let step = pages.take(source(&pages.url()));
                        (pages, step)
                    })
                    .await;
                pages = read;
                match step {
                    Step::More(notes) => {
                        let update = this.update(cx, |app, cx| app.show_release_pages(notes, cx));
                        if update.is_err() {
                            return;
                        }
                    }
                    Step::Done(result) => {
                        let _ = this.update(cx, |app, cx| app.finish_release_notes(result, cx));
                        return;
                    }
                }
            }
        });
        self.preferences.whats_new.notes = Notes::Loading {
            shown,
            _fetch: task,
        };
        cx.notify();
    }

    /// Pages arrived and more are coming: they go on screen now, over the
    /// older notes already there.
    fn show_release_pages(&mut self, notes: Vec<ReleaseNote>, cx: &mut Context<Self>) {
        let Notes::Loading { shown, .. } = &mut self.preferences.whats_new.notes else {
            return;
        };
        let before = shown.as_deref().map_or(&[][..], Vec::as_slice);
        let merged = Fetched::Partial(notes).over(before);
        if !merged.is_empty() {
            *shown = Some(Rc::new(merged));
            cx.notify();
        }
    }

    /// The load ended: the new notes, or the ones shown before, or the
    /// failure when there were none.
    fn finish_release_notes(
        &mut self,
        fetched: Result<Fetched, NotesError>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.preferences.whats_new.notes, Notes::Loading { .. }) {
            return;
        }
        let Notes::Loading { shown, .. } = std::mem::take(&mut self.preferences.whats_new.notes)
        else {
            return;
        };
        let at = cx.background_executor().now();
        self.preferences.whats_new.notes = match (fetched, shown) {
            (Ok(fetched), shown) => {
                let freshness = match fetched {
                    Fetched::All(_) => Freshness::Whole { at },
                    Fetched::Partial(_) => Freshness::Part,
                };
                let before = shown.as_deref().map_or(&[][..], Vec::as_slice);
                Notes::Loaded(Rc::new(fetched.over(before)), freshness)
            }
            (Err(_), Some(shown)) => Notes::Loaded(shown, Freshness::Part),
            (Err(error), None) => Notes::Failed(error),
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
            // The title, one row for the notes' state, and the link below.
            list: ListState::new(3, ListAlignment::Top, px(OVERDRAW)),
            drawn: Body::Spinner,
            texts: HashMap::new(),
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
    /// Rows: the title, then `drawn`'s, then the link to all releases. It
    /// keeps the reader on the same row when rows are added above.
    list: ListState,
    drawn: Body,
    /// Each drawn release's parsed notes, by version. Held here because a
    /// row the list does not draw keeps no state of its own, and notes over
    /// 4 KB would be blank until parsed again.
    texts: HashMap<String, ReleaseText>,
}

struct ReleaseText {
    state: Entity<TextViewState>,
    _parsed: Subscription,
}

/// What stands between the title and the link below.
#[derive(Clone)]
enum Body {
    Spinner,
    Failed(NotesError),
    Releases(Rc<Vec<ReleaseNote>>),
}

impl Body {
    fn rows(&self) -> usize {
        match self {
            Self::Spinner | Self::Failed(_) => 1,
            Self::Releases(notes) => notes.len(),
        }
    }
}

/// Tells `list` what changed between two bodies, row by row for releases, so
/// the rows that stay keep their place.
fn splice_body(list: &ListState, old: &Body, new: &Body) {
    let (Body::Releases(old), Body::Releases(new)) = (old, new) else {
        if std::mem::discriminant(old) != std::mem::discriminant(new) {
            list.splice(1..1 + old.rows(), new.rows());
        }
        return;
    };
    if Rc::ptr_eq(old, new) {
        return;
    }
    let kept = |notes: &[ReleaseNote], version: &str| notes.iter().any(|n| n.version == version);
    let mut before = old.iter().peekable();
    // The row the next release of `new` sits at; the title is row 0.
    let mut row = 1;
    for note in new.iter() {
        while before.next_if(|gone| !kept(new, &gone.version)).is_some() {
            list.splice(row..row + 1, 0);
        }
        match before.next_if(|held| held.version == note.version) {
            Some(held) if held == note => {}
            // Its height may differ; the reader stays where they were in it.
            Some(_) => list.remeasure_items(row..row + 1),
            None => list.splice(row..row, 1),
        }
        row += 1;
    }
    list.splice(row..row + before.count(), 0);
}

impl WhatsNewView {
    /// Shows `body`: splices the list, and keeps a parsed text for each
    /// release in it. A row still being parsed is not measured as final.
    fn show(&mut self, body: Body, cx: &mut Context<Self>) {
        if let (Body::Releases(old), Body::Releases(new)) = (&self.drawn, &body)
            && Rc::ptr_eq(old, new)
        {
            return;
        }
        splice_body(&self.list, &self.drawn, &body);
        let states = match &body {
            Body::Releases(notes) => notes.iter().map(|note| self.text(note, cx)).collect(),
            Body::Spinner | Body::Failed(_) => Vec::new(),
        };
        if let Body::Releases(notes) = &body {
            self.texts
                .retain(|version, _| notes.iter().any(|note| note.version == *version));
        }
        // Row 0 is the title.
        self.list.set_item_measurement_readiness(move |row, cx| {
            row.checked_sub(1)
                .and_then(|index| states.get(index))
                .is_none_or(|state: &Entity<TextViewState>| !state.read(cx).is_parsing())
        });
        self.drawn = body;
    }

    fn text(&mut self, note: &ReleaseNote, cx: &mut Context<Self>) -> Entity<TextViewState> {
        if let Some(text) = self.texts.get(&note.version) {
            // Does nothing when the notes are the ones it has.
            text.state
                .update(cx, |state, cx| state.set_text(&note.notes, cx));
            return text.state.clone();
        }
        let state = cx.new(|cx| TextViewState::markdown(&note.notes, cx));
        let text = ReleaseText {
            _parsed: cx.observe(&state, |_, _, cx| cx.notify()),
            state: state.clone(),
        };
        self.texts.insert(note.version.clone(), text);
        state
    }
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
        let (native_frame, show_title_bar) = owner.upgrade().map_or((false, true), |app| {
            let app = app.read(cx);
            (app.appearance.native_window_frame, app.shows_title_bar())
        });
        super::window_frame::sync(window, cx, native_frame);
        if let Some(app) = owner.upgrade() {
            let body = app.read(cx).whats_new_content();
            self.show(body, cx);
        }
        let rows = {
            let (owner, body) = (owner.clone(), self.drawn.clone());
            let texts: Vec<_> = match &body {
                Body::Releases(notes) => notes
                    .iter()
                    .map(|note| {
                        let text = self.texts.get(&note.version);
                        text.map(|text| text.state.clone())
                    })
                    .collect(),
                Body::Spinner | Body::Failed(_) => Vec::new(),
            };
            list(self.list.clone(), move |ix, _, cx| {
                let text = ix.checked_sub(1).and_then(|index| texts.get(index));
                let text = text.and_then(Option::as_ref);
                owner
                    .update(cx, |app, cx| app.whats_new_row(ix, &body, text, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            })
            .size_full()
        };
        let theme = cx.theme();
        div()
            .id("whats-new-window")
            .track_focus(&self.focus)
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
            .when(show_title_bar, |this| {
                this.child(FrameTitleBar::new().on_close_window({
                    let owner = owner.clone();
                    move |_, window, cx| close(&owner, window, cx)
                }))
            })
            .child(
                div()
                    .id("whats-new-scroll")
                    .flex_1()
                    .min_h_0()
                    .child(rows)
                    .child(scroll_bar(&self.list)),
            )
    }
}

impl QuillApp {
    /// What the window shows, from the notes alone.
    fn whats_new_content(&self) -> Body {
        match &self.preferences.whats_new.notes {
            Notes::Loaded(notes, _)
            | Notes::Loading {
                shown: Some(notes), ..
            } => Body::Releases(notes.clone()),
            Notes::Idle | Notes::Loading { shown: None, .. } => Body::Spinner,
            Notes::Failed(error) => Body::Failed(*error),
        }
    }

    /// Row `ix` of the window: the title, a row of `body`, or the link below.
    fn whats_new_row(
        &mut self,
        ix: usize,
        body: &Body,
        text: Option<&Entity<TextViewState>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let column = div().w_full().max_w(px(640.)).mx_auto().px_8();
        if ix == 0 {
            return column
                .pt_6()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_2xl()
                        .font_semibold()
                        .child(tr(keys::Q_WHATS_NEW_TITLE)),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(quill::settings_account::current_version_line()),
                )
                .into_any_element();
        }
        let index = ix - 1;
        if index >= body.rows() {
            return column
                .pt_6()
                .pb_10()
                .flex()
                .child(
                    Button::new("whats-new-all-releases")
                        .label(tr(keys::Q_WHATS_NEW_ALL_RELEASES))
                        .link()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_link(quill::updater::RELEASES_URL, cx)
                        })),
                )
                .into_any_element();
        }
        let content = match body {
            Body::Releases(notes) => match notes.get(index) {
                Some(note) => release_section(note, text, cx),
                None => div().into_any_element(),
            },
            Body::Spinner => div()
                .id("whats-new-loading")
                .flex()
                .items_center()
                .gap_2()
                .py_8()
                .text_sm()
                .text_color(muted)
                .child(Spinner::new().small())
                .child(tr(keys::Q_WHATS_NEW_LOADING))
                .into_any_element(),
            Body::Failed(error) => div()
                .id("whats-new-failed")
                .flex()
                .flex_col()
                .items_start()
                .gap_3()
                .py_8()
                .child(div().text_sm().text_color(muted).child(tr(match error {
                    NotesError::Unreachable => keys::Q_WHATS_NEW_FAILED,
                    NotesError::Unavailable | NotesError::Invalid => keys::Q_WHATS_NEW_UNAVAILABLE,
                })))
                .child(
                    Button::new("whats-new-retry")
                        .label(tr(keys::Q_WHATS_NEW_RETRY))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| this.load_release_notes(cx))),
                )
                .into_any_element(),
        };
        // The space above: under the title, then between releases.
        let column = if index == 0 {
            column.pt_6()
        } else {
            column.pt_8()
        };
        column.child(content).into_any_element()
    }
}

/// One release: its version, how it relates to this Quill, the date it came
/// out, and its notes.
fn release_section(
    note: &ReleaseNote,
    text: Option<&Entity<TextViewState>>,
    cx: &mut Context<QuillApp>,
) -> AnyElement {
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
                .child(div().text_lg().font_semibold().child(tr_with(
                    keys::Q_OPS_QUILL,
                    &[("quill_version_app", note.version.as_str())],
                )))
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
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(tr(keys::Q_OPS_NO_RELEASE_NOTES_WERE_PROVIDED))
                .into_any_element()
        } else if let Some(text) = text {
            styled_release_notes(TextView::new(text))
        } else {
            release_notes_markdown(format!("{id}-notes"), note.notes.clone())
        })
        .child(
            div().flex().child(
                Button::new(SharedString::from(format!("{id}-github")))
                    .label(tr(keys::Q_OPS_VIEW_RELEASE_ON_GITHUB))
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
    styled_release_notes(TextView::markdown(id.into(), notes.into()))
}

fn styled_release_notes(view: TextView) -> AnyElement {
    view.text_sm()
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
        self.preferences.whats_new.notes = Notes::Loaded(Rc::new(notes), Freshness::Part);
    }

    #[cfg(test)]
    pub(crate) fn whats_new_window(&self) -> Option<AnyWindowHandle> {
        match &self.preferences.whats_new.window {
            WhatsNewWindow::Open(handle) => Some(*handle),
            WhatsNewWindow::Closed | WhatsNewWindow::Opening { .. } => None,
        }
    }
}
