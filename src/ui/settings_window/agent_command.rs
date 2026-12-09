//! Settings > Agent access, under the Allow agents switch: the `quill`
//! command (`quill::agent::cli::command`). Without it a terminal answers
//! `quill agent --help` with "command not found", so the row says whether
//! it is there and installs it with one button. The state is read from disk
//! on each render; only the install in flight is kept here.
#![deny(clippy::indexing_slicing)]

use super::QuillApp;
use super::agent_access::action_row;
use crate::ui::status_note::StatusNote;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::*;
use quill::agent::cli::command::{self, CommandState, Installed, Plan, Unavailable};
use quill::lang::{keys, tr, tr_with};

/// The install button's stage.
#[derive(Default)]
pub(in crate::ui) enum CommandInstall {
    #[default]
    Idle,
    /// The install runs off the main thread (macOS may be showing its
    /// password dialog); it ends by setting `Idle` again.
    Installing {
        /// Owns the install; dropping it ends the wait for its answer.
        _task: Task<()>,
    },
}

/// The row's caption for `state`.
fn caption(state: &CommandState) -> String {
    let name = command::name();
    let shown = |path: &std::path::Path| path.display().to_string();
    let text = match state {
        CommandState::Installed { at } => tr_with(
            keys::Q_AGENT_COMMAND_INSTALLED,
            &[("command", name), ("path", &shown(at))],
        ),
        CommandState::Missing(Plan::Link {
            link, admin: true, ..
        }) => tr_with(
            keys::Q_AGENT_COMMAND_MISSING_ADMIN,
            &[("path", &shown(link))],
        ),
        CommandState::Missing(Plan::Link {
            link,
            folder_on_path,
            ..
        }) => {
            let base = tr_with(keys::Q_AGENT_COMMAND_MISSING, &[("path", &shown(link))]);
            if *folder_on_path {
                base
            } else {
                let folder = link.parent().map(shown).unwrap_or_default();
                format!(
                    "{base} {}",
                    tr_with(keys::Q_AGENT_COMMAND_ADD_FOLDER, &[("folder", &folder)])
                )
            }
        }
        CommandState::Missing(Plan::UserPath { .. }) => {
            tr(keys::Q_AGENT_COMMAND_MISSING_PATH).into()
        }
        CommandState::Stale { plan, runs } => {
            let link = match plan {
                Plan::Link { link, .. } => shown(link),
                Plan::UserPath { dir } => shown(dir),
            };
            tr_with(
                keys::Q_AGENT_COMMAND_STALE,
                &[("path", &link), ("runs", &shown(runs))],
            )
        }
        CommandState::Taken { at } => tr_with(keys::Q_AGENT_COMMAND_TAKEN, &[("path", &shown(at))]),
        CommandState::Unavailable(Unavailable::Flatpak { command }) => {
            tr_with(keys::Q_AGENT_COMMAND_FLATPAK, &[("command", command)])
        }
        CommandState::Unavailable(Unavailable::Translocated) => {
            tr(keys::Q_AGENT_COMMAND_TRANSLOCATED).into()
        }
        CommandState::Unavailable(Unavailable::NoExecutable) => {
            tr(keys::Q_AGENT_COMMAND_NO_EXECUTABLE).into()
        }
    };
    if cfg!(target_os = "macos") {
        text
    } else {
        format!("{text} {}", tr(keys::Q_AGENT_COMMAND_EXPERIMENTAL))
    }
}

/// What the install button does, if the row has one.
fn plan(state: &CommandState) -> Option<(&Plan, &'static str)> {
    match state {
        CommandState::Missing(plan) => Some((plan, tr(keys::Q_AGENT_COMMAND_INSTALL))),
        CommandState::Stale { plan, .. } => Some((plan, tr(keys::Q_AGENT_COMMAND_UPDATE))),
        CommandState::Installed { .. }
        | CommandState::Taken { .. }
        | CommandState::Unavailable(_) => None,
    }
}

impl QuillApp {
    /// "Terminal command": whether `quill agent` works in a terminal, and
    /// the button that makes it work.
    pub(super) fn agent_terminal_command_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self
            .agent_ui
            .page
            .demo_command
            .clone()
            .unwrap_or_else(command::state);
        let installing = matches!(
            self.agent_ui.page.command,
            CommandInstall::Installing { .. }
        );
        let control = plan(&state).map(|(plan, label)| {
            let plan = plan.clone();
            Button::new("agent-command-install")
                .label(if installing {
                    tr(keys::Q_AGENT_COMMAND_INSTALLING)
                } else {
                    label
                })
                .primary()
                .small()
                .disabled(installing)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.install_agent_command(plan.clone(), cx);
                }))
        });
        div()
            .id("agent-command")
            .debug_selector(|| "agent-command".to_string())
            .child(action_row(
                tr(keys::Q_AGENT_COMMAND_TITLE),
                Some(caption(&state).into()),
                div().children(control),
                cx,
            ))
            .into_any_element()
    }

    fn install_agent_command(&mut self, plan: Plan, cx: &mut Context<Self>) {
        // An agent driving the window must not install programs.
        if quill::agent::ui_driver::guard::refuse_if_injecting("install the quill command") {
            return;
        }
        if matches!(
            self.agent_ui.page.command,
            CommandInstall::Installing { .. }
        ) {
            return;
        }
        // screen-scope: installs a program link; no account state is touched.
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { command::install(&plan) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.agent_ui.page.command = CommandInstall::Idle;
                match result {
                    Ok(Installed::Done) => this.set_note(StatusNote::info(tr_with(
                        keys::Q_AGENT_COMMAND_DONE,
                        &[("command", command::name())],
                    ))),
                    Ok(Installed::Cancelled) => {}
                    Err(err) => this.set_note(StatusNote::error(tr_with(
                        keys::Q_AGENT_COMMAND_FAILED,
                        &[("err", &err)],
                    ))),
                }
                cx.notify();
            });
        });
        self.agent_ui.page.command = CommandInstall::Installing { _task: task };
        cx.notify();
    }
}

/// `QUILL_DEMO_AGENT_COMMAND=missing|installed|taken` (screenshot demos):
/// the row as on a Mac without the command, with it, or with another
/// program in its place, whatever this computer has.
pub(super) fn demo_state() -> Option<CommandState> {
    let link = std::path::PathBuf::from("/usr/local/bin/quill");
    let target = std::path::PathBuf::from("/Applications/Quill.app/Contents/MacOS/quill");
    match std::env::var("QUILL_DEMO_AGENT_COMMAND").ok()?.as_str() {
        "installed" => Some(CommandState::Installed { at: link }),
        "taken" => Some(CommandState::Taken { at: link }),
        "missing" => Some(CommandState::Missing(Plan::Link {
            link,
            target,
            admin: true,
            folder_on_path: true,
        })),
        _ => None,
    }
}
