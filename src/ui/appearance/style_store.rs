//! Choosing, importing, beginning and removing styles (Settings ›
//! Appearance › Layout). The files are `quill::style::store`'s; the choice is
//! `AppearancePrefs::style_name`, written through `set_appearance` like every
//! other setting there.

use super::style_file::{StyleFile, StyleSource};
use super::*;
use crate::ui::confirm_boxes::{Ask, confirm_box};
use crate::ui::shell::{DialogKind, QuillShell};
use gpui_kit::component::dialog::Dialog;
use quill::lang::tr_with;
use quill::layout_style::LayoutStyle;
use quill::style::start::StartWith;
use quill::style::store::{self, ImportError, NotWritten, StoredStyle};
use quill::style::{Refused, Style};
use std::path::PathBuf;
use std::sync::Arc;

/// Styles from files, as the app keeps them.
pub(in crate::ui) struct StylesUi {
    /// The file `QUILL_STYLE_FILE` names. It never changes after launch.
    pub(super) named: Option<PathBuf>,
    /// The file in use.
    pub(super) file: StyleFile,
    /// The folder of styles, once Settings shows it.
    pub(super) folder: StyleFolder,
    pub(super) work: StyleWork,
    /// The style the box over the window asks about.
    pub(super) removing: Option<String>,
}

impl StylesUi {
    pub(in crate::ui) fn new() -> Self {
        Self {
            named: quill::style::named_file(),
            file: StyleFile::None,
            folder: StyleFolder::Unread,
            work: StyleWork::Idle,
            removing: None,
        }
    }
}

/// The styles in the folder. Followed from the first look at them: they are
/// read again whenever a window comes to the front, as the one in use is.
pub(super) enum StyleFolder {
    Unread,
    Following { styles: Listed, _task: Task<()> },
}

#[derive(Clone, Debug)]
pub(super) enum Listed {
    NotYet,
    Read(Vec<StoredStyle>),
}

/// What is being done with the folder. One thing at a time: another one takes
/// its place.
pub(super) enum StyleWork {
    Idle,
    /// The system's file dialog is open.
    Choosing {
        _task: Task<()>,
    },
    /// A file is being written or deleted.
    Writing {
        _task: Task<()>,
    },
    /// Nothing changed, for this reason.
    Failed(SharedString),
}

impl QuillApp {
    /// Where the styles are kept.
    pub(in crate::ui) fn styles_folder() -> PathBuf {
        store::folder(&Self::appearance_paths().root)
    }

    /// The styles in the folder, read off the interface thread from the first
    /// call on.
    pub(super) fn stored_styles(&mut self, cx: &mut Context<Self>) -> Listed {
        if let StyleFolder::Following { styles, .. } = &self.preferences.styles.folder {
            return styles.clone();
        }
        // screen-scope: the styles are the app's, whichever account is on screen.
        let task = cx.spawn(async move |this, cx| {
            loop {
                let epoch = quill::wake::STYLE_FILE.epoch();
                let folder = Self::styles_folder();
                let read = cx
                    .background_spawn(async move { store::list(&folder) })
                    .await;
                let shown = this.update(cx, |app, cx| {
                    if let StyleFolder::Following { styles, .. } =
                        &mut app.preferences.styles.folder
                    {
                        *styles = Listed::Read(read);
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    return;
                }
                quill::wake::STYLE_FILE.wait_since(epoch).await;
            }
        });
        self.preferences.styles.folder = StyleFolder::Following {
            styles: Listed::NotYet,
            _task: task,
        };
        Listed::NotYet
    }

    /// The style of `source` as the list has it, to draw with until its file
    /// is read again.
    pub(super) fn known_style(&self, source: &StyleSource) -> Option<Arc<Style>> {
        let StyleSource::Stored { name, .. } = source else {
            return None;
        };
        let StyleFolder::Following {
            styles: Listed::Read(styles),
            ..
        } = &self.preferences.styles.folder
        else {
            return None;
        };
        let stored = styles.iter().find(|style| style.name == *name)?;
        Some(stored.read.as_ref().ok()?.style.clone())
    }

    /// Another choice: an old reason goes. A dialog that is open and a file
    /// being written go on.
    fn forget_failure(&mut self) {
        let work = &mut self.preferences.styles.work;
        if matches!(work, StyleWork::Failed(_)) {
            *work = StyleWork::Idle;
        }
    }

    /// Classic or Floating, without a style over it.
    pub(super) fn choose_layout(&mut self, layout: LayoutStyle, cx: &mut Context<Self>) {
        self.forget_failure();
        self.set_appearance(cx, |appearance| {
            appearance.layout = layout;
            appearance.style_name = None;
            appearance.start_with = StartWith::Stored;
        });
    }

    /// The stored style `name`, and the layout it is based on.
    pub(super) fn choose_style(&mut self, name: String, cx: &mut Context<Self>) {
        self.forget_failure();
        let known = self.known_style(&StyleSource::Stored {
            folder: Self::styles_folder(),
            name: name.clone(),
        });
        self.set_appearance(cx, |appearance| {
            if let Some(style) = known {
                appearance.layout = style.base();
            }
            appearance.style_name = Some(name);
            appearance.start_with = StartWith::Stored;
        });
    }

    /// Classic for now, as when Quill is started with it. The choice stays
    /// stored.
    pub(in crate::ui) fn start_with_classic(&mut self, cx: &mut Context<Self>) {
        self.set_appearance(cx, |appearance| {
            appearance.start_with = StartWith::Classic;
        });
    }

    /// Started with Classic: what is stored counts again.
    pub(super) fn use_stored_layout(&mut self, cx: &mut Context<Self>) {
        self.set_appearance(cx, |appearance| {
            appearance.start_with = StartWith::Stored;
        });
    }

    /// Ask for a file and take it in. Dismissing the dialog changes nothing.
    pub(super) fn import_style(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        // screen-scope: the styles are the app's, whichever account is on screen.
        let task = cx.spawn(async move |this, cx| {
            let chosen = picker.await;
            let _ = this.update(cx, |this, cx| {
                this.preferences.styles.work = match chosen {
                    Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                        Some(path) => this.take_in(path, cx),
                        None => StyleWork::Idle,
                    },
                    Ok(Err(error)) => StyleWork::Failed(error.to_string().into()),
                    Ok(Ok(None)) | Err(_) => StyleWork::Idle,
                };
                cx.notify();
            });
        });
        self.preferences.styles.work = StyleWork::Choosing { _task: task };
        cx.notify();
    }

    /// Check the file, copy it into the folder and choose it.
    fn take_in(&mut self, path: PathBuf, cx: &mut Context<Self>) -> StyleWork {
        let file = quill::style::shown_file_name(&path);
        let folder = Self::styles_folder();
        self.write_styles(
            cx,
            move || store::import(&folder, &path),
            move |this, imported, cx| match imported {
                Ok(style) => {
                    this.choose_new(style, cx);
                    StyleWork::Idle
                }
                Err(ImportError::Refused(why)) => StyleWork::Failed(import_failed(&file, &why)),
                Err(ImportError::NotSaved(why)) => StyleWork::Failed(not_saved(&why)),
            },
        )
    }

    /// Write `base` out as a new style, choose it and show its file, ready to
    /// be edited.
    pub(super) fn begin_style(&mut self, base: LayoutStyle, cx: &mut Context<Self>) {
        let folder = Self::styles_folder();
        let name = tr(keys::Q_STYLE_NEW_NAME);
        self.preferences.styles.work = self.write_styles(
            cx,
            move || store::begin(&folder, base, name),
            |this, begun, cx| match begun {
                Ok(style) => {
                    let name = style.name.clone();
                    this.choose_new(style, cx);
                    this.show_style_file(&name, cx);
                    StyleWork::Idle
                }
                Err(why) => StyleWork::Failed(not_saved(&why)),
            },
        );
        cx.notify();
    }

    /// The style's file in the system's file manager: Quill's own copy, which
    /// it reads again when it comes back to the front.
    pub(super) fn show_style_file(&mut self, name: &str, cx: &mut Context<Self>) {
        let path = store::path(&Self::styles_folder(), name);
        let failure = tr_with(
            keys::Q_STYLE_SHOW_FAILED,
            &[("path", &path.to_string_lossy())],
        );
        self.reveal_in_folder_or(&path, failure, cx);
    }

    /// Run `work` off the interface thread, then `done` with what it gave.
    fn write_styles<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) -> StyleWork + 'static,
    ) -> StyleWork {
        // screen-scope: the styles are the app's, whichever account is on screen.
        let task = cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { work() }).await;
            let _ = this.update(cx, |this, cx| {
                let after = done(this, result, cx);
                this.preferences.styles.work = after;
                cx.notify();
            });
        });
        StyleWork::Writing { _task: task }
    }

    /// A style the folder has just got: listed at once, and chosen.
    fn choose_new(&mut self, style: StoredStyle, cx: &mut Context<Self>) {
        let name = style.name.clone();
        if let StyleFolder::Following {
            styles: Listed::Read(styles),
            ..
        } = &mut self.preferences.styles.folder
        {
            styles.push(style);
            styles.sort_by_key(|style| style.name.to_lowercase());
        }
        // A list read before the file was there is read again.
        quill::wake::STYLE_FILE.poke();
        self.choose_style(name, cx);
    }

    pub(super) fn ask_remove_style(&mut self, name: String, cx: &mut Context<Self>) {
        self.preferences.styles.removing = Some(name);
        self.open_box(DialogKind::RemoveStyle);
        cx.notify();
    }

    fn keep_style(&mut self, cx: &mut Context<Self>) {
        self.preferences.styles.removing = None;
        cx.notify();
    }

    /// Delete the style's file; the layout it was based on is left.
    pub(super) fn remove_style(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.preferences.styles.removing.take() else {
            return;
        };
        let folder = Self::styles_folder();
        self.preferences.styles.work = self.write_styles(
            cx,
            {
                let name = name.clone();
                move || store::remove(&folder, &name)
            },
            move |this, removed, cx| match removed {
                Ok(()) => {
                    this.forget_style(&name, cx);
                    StyleWork::Idle
                }
                Err(why) => StyleWork::Failed(
                    tr_with(keys::Q_STYLE_NOT_REMOVED, &[("why", &why.sentence())]).into(),
                ),
            },
        );
        cx.notify();
    }

    fn forget_style(&mut self, name: &str, cx: &mut Context<Self>) {
        if let StyleFolder::Following {
            styles: Listed::Read(styles),
            ..
        } = &mut self.preferences.styles.folder
        {
            styles.retain(|style| style.name != name);
        }
        quill::wake::STYLE_FILE.poke();
        if self.appearance.style_name.as_deref() == Some(name) {
            self.set_appearance(cx, |appearance| appearance.style_name = None);
        }
    }

    fn build_remove_style_dialog(
        app: &Entity<QuillApp>,
        shell: &Entity<QuillShell>,
        dialog: Dialog,
        cx: &mut App,
    ) -> Dialog {
        let styles = &app.read(cx).preferences.styles;
        let name = styles.removing.clone().unwrap_or_default();
        let ask = Ask {
            title: tr(keys::Q_STYLE_REMOVE_TITLE).into(),
            text: tr_with(keys::Q_STYLE_REMOVE_TEXT, &[("style", &name)]).into(),
            confirm: tr(keys::Q_STYLE_REMOVE).into(),
        };
        let steps = (Self::keep_style as _, Self::remove_style as _);
        confirm_box(app, shell, dialog, DialogKind::RemoveStyle, ask, steps, cx)
    }

    /// Whether the style in use has something to say, for tests.
    #[cfg(test)]
    pub(super) fn style_said(&self) -> Option<&super::style_file::Said> {
        match &self.preferences.styles.file {
            StyleFile::None => None,
            StyleFile::Following { said, .. } => Some(said),
        }
    }
}

/// Screenshot demo: every file of the folder `QUILL_DEMO_STYLES` names is
/// taken in, in the order of their names. The last one that can be used is
/// chosen, and a refused one leaves its reason. `QUILL_DEMO_START_CLASSIC=1`
/// then starts with Classic, `QUILL_DEMO_GLASS=on` turns the glass on.
pub(in crate::ui) fn demo_styles(app: &mut QuillApp, cx: &mut Context<QuillApp>) {
    let folder = QuillApp::styles_folder();
    let files = std::env::var_os("QUILL_DEMO_STYLES")
        .and_then(|from| std::fs::read_dir(from).ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok);
    let mut files: Vec<PathBuf> = files.map(|entry| entry.path()).collect();
    files.sort();
    let mut why = None;
    for path in files {
        match store::import(&folder, &path) {
            Ok(style) => app.choose_style(style.name, cx),
            Err(ImportError::Refused(refused)) => {
                why = Some(import_failed(
                    &quill::style::shown_file_name(&path),
                    &refused,
                ));
            }
            Err(ImportError::NotSaved(why_not)) => why = Some(not_saved(&why_not)),
        }
    }
    if let Some(why) = why {
        app.preferences.styles.work = StyleWork::Failed(why);
    }
    if std::env::var("QUILL_DEMO_GLASS").as_deref() == Ok("on") {
        app.set_appearance(cx, |appearance| {
            appearance.material = quill::glass::Material::Glass;
        });
    }
    if std::env::var_os("QUILL_DEMO_START_CLASSIC").is_some() {
        app.start_with_classic(cx);
    }
}

fn import_failed(file: &str, why: &Refused) -> SharedString {
    let tags = [("file", file), ("why", &why.sentence())];
    tr_with(keys::Q_STYLE_IMPORT_FAILED, &tags).into()
}

fn not_saved(why: &NotWritten) -> SharedString {
    tr_with(keys::Q_STYLE_NOT_SAVED, &[("why", &why.sentence())]).into()
}

crate::ui::shell::register_dialogs! {
    RemoveStyle => DialogSpec::new(
        2953,
        |app| app.preferences.styles.removing.is_some(),
        QuillApp::build_remove_style_dialog,
    )
    .close(|app, _, cx| app.keep_style(cx)),
}
