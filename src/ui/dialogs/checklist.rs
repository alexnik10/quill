use super::super::app::QuillApp;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use quill::checklist::{
    CHECKLIST_TASKS_MAX, ChecklistDraft, ChecklistEditDraft, ChecklistTaskDraft,
};
use quill::ids::{ChatId, MessageId, RequestId};
use quill::lang::{keys, tr};
use quill::state::{Answer, RequestAcks};
use quill::telegram::envelope::Checklist;

/// Where a dialog's Create / Add stands. The dialog stays open, with what
/// was typed, while its request is out: the matching answer closes it, a
/// refusal returns it to editing. Closing the dialog ends the wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DialogSend {
    #[default]
    Editing,
    Sending {
        request: RequestId,
    },
}

impl DialogSend {
    pub(crate) fn request(self) -> Option<RequestId> {
        match self {
            Self::Editing => None,
            Self::Sending { request } => Some(request),
        }
    }

    /// Take the answer of the request waited for: the stage goes back to
    /// editing, and the answer is returned. `None` while nothing came.
    pub(crate) fn settle(&mut self, acks: &mut RequestAcks) -> Option<Answer> {
        let request = self.request()?;
        let answer = acks.take(request)?;
        *self = Self::Editing;
        Some(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::DialogSend;
    use quill::ids::RequestId;
    use quill::state::{Answer, RequestAcks};

    #[test]
    fn a_refusal_returns_the_dialog_to_editing_and_only_its_own_answer_counts() {
        let mut acks = RequestAcks::default();
        acks.expect(RequestId(7));
        acks.expect(RequestId(8));
        let mut send = DialogSend::Sending {
            request: RequestId(7),
        };
        // Another request's answer is not this dialog's.
        acks.settle(RequestId(8), Answer::Done);
        assert_eq!(send.settle(&mut acks), None);
        assert_eq!(send.request(), Some(RequestId(7)));
        acks.settle(RequestId(7), Answer::Failed("SLOWMODE_WAIT_5".into()));
        assert_eq!(
            send.settle(&mut acks),
            Some(Answer::Failed("SLOWMODE_WAIT_5".into()))
        );
        assert_eq!(send, DialogSend::Editing, "the box can be sent again");
        assert_eq!(send.settle(&mut acks), None);
    }
}

/// What operation the checklist dialog is performing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChecklistMode {
    /// Composing a new checklist message.
    Create,
    /// Adding new tasks to an existing checklist (`addChecklistTasks`).
    AddTasks {
        chat_id: ChatId,
        message_id: MessageId,
    },
    /// Editing an existing checklist (`editMessageChecklist`).
    Edit {
        chat_id: ChatId,
        message_id: MessageId,
    },
}

/// B15: the checklist composer ("New Checklist"), "Add Tasks" box, or "Edit
/// Checklist" dialog for an existing list. Mirrors tdesktop's `EditTodoListBox`:
/// a title, a task list that grows as you type, and the "Allow Others to Add
/// Tasks" / "Allow Others to Mark As Done" switches.
pub struct ChecklistDialog {
    pub(crate) mode: ChecklistMode,
    pub(crate) title_input: Entity<TextareaState>,
    /// Each task row retains its original server `id` when editing an existing
    /// task (`Some(id)`), or `None` for newly added rows.
    pub(crate) task_rows: Vec<(Option<i32>, Entity<TextareaState>)>,
    pub(crate) others: OthersMay,
    /// Whether Create / Add / Save is out (`checklists.rs`).
    pub(crate) send: DialogSend,
    /// The last refused submit, drawn under the fields; any edit to the
    /// title or a task clears it (see `watch`).
    pub(crate) error: Option<&'static str>,
    /// One per text area; dropping the dialog drops them.
    watchers: Vec<Subscription>,
    /// The field to focus once the dialog has mounted (the kit dialog
    /// takes focus when it opens, so focusing at open time is lost).
    pub(crate) focus_on_mount: Option<Entity<TextareaState>>,
}

/// What other members may do with the list: the two switches, one value.
#[derive(Debug, Default, Clone, Copy)]
pub struct OthersMay {
    pub(crate) add_tasks: bool,
    pub(crate) mark_tasks: bool,
}

impl ChecklistDialog {
    pub(crate) fn new(
        add_to: Option<(ChatId, MessageId)>,
        window: &mut Window,
        cx: &mut Context<QuillApp>,
    ) -> Self {
        let mode = match add_to {
            Some((chat_id, message_id)) => ChecklistMode::AddTasks {
                chat_id,
                message_id,
            },
            None => ChecklistMode::Create,
        };
        let title_input = Self::textarea(window, cx, tr(keys::Q_MEDIA_TITLE));
        let first_task = Self::textarea(window, cx, tr(keys::Q_MEDIA_ADD_A_TASK));
        let focus_on_mount = if matches!(mode, ChecklistMode::AddTasks { .. }) {
            Some(first_task.clone())
        } else {
            Some(title_input.clone())
        };
        let mut dialog = Self {
            mode,
            title_input,
            task_rows: vec![(None, first_task)],
            focus_on_mount,
            others: OthersMay::default(),
            send: DialogSend::Editing,
            error: None,
            watchers: Vec::new(),
        };
        dialog.watch_all(cx);
        dialog
    }

    /// Pre-populated checklist editor for `editMessageChecklist`.
    pub(crate) fn edit(
        chat_id: ChatId,
        message_id: MessageId,
        list: &Checklist,
        window: &mut Window,
        cx: &mut Context<QuillApp>,
    ) -> Self {
        let title_input = Self::textarea(window, cx, tr(keys::Q_MEDIA_TITLE));
        title_input.update(cx, |input, cx| {
            input.set_value(&list.title, window, cx);
        });
        let mut task_rows = Vec::with_capacity(list.tasks.len().max(1));
        for task in &list.tasks {
            let input = Self::textarea(window, cx, tr(keys::Q_MEDIA_ADD_A_TASK));
            input.update(cx, |state, cx| {
                state.set_value(&task.text, window, cx);
            });
            task_rows.push((Some(task.id), input));
        }
        if task_rows.is_empty() {
            task_rows.push((
                None,
                Self::textarea(window, cx, tr(keys::Q_MEDIA_ADD_A_TASK)),
            ));
        }
        let mut dialog = Self {
            mode: ChecklistMode::Edit {
                chat_id,
                message_id,
            },
            focus_on_mount: Some(title_input.clone()),
            title_input,
            task_rows,
            others: OthersMay {
                add_tasks: list.others_can_add_tasks,
                mark_tasks: list.others_can_mark_tasks_as_done,
            },
            send: DialogSend::Editing,
            error: None,
            watchers: Vec::new(),
        };
        dialog.watch_all(cx);
        dialog
    }

    /// Clear the shown refusal when the user edits a field, so a corrected
    /// list is not still marked wrong.
    fn watch(input: &Entity<TextareaState>, cx: &mut Context<QuillApp>) -> Subscription {
        // window-scope: held by the dialog in this window's chat_ui, dropped with it
        cx.subscribe(input, |app, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(dialog) = app.chat_ui.checklist_dialog.as_mut()
                && dialog.error.take().is_some()
            {
                cx.notify();
            }
        })
    }

    fn watch_all(&mut self, cx: &mut Context<QuillApp>) {
        let inputs =
            std::iter::once(&self.title_input).chain(self.task_rows.iter().map(|(_, input)| input));
        self.watchers = inputs.map(|input| Self::watch(input, cx)).collect();
    }

    fn textarea(
        window: &mut Window,
        cx: &mut Context<QuillApp>,
        placeholder: &str,
    ) -> Entity<TextareaState> {
        cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(placeholder.to_string())
                .auto_grow(1, 2)
                .submit_on_enter(false)
        })
    }

    /// One more empty task row (until the 30-task limit).
    pub(crate) fn push_task_row(&mut self, window: &mut Window, cx: &mut Context<QuillApp>) {
        if self.task_rows.len() < CHECKLIST_TASKS_MAX {
            let row = Self::textarea(window, cx, tr(keys::Q_MEDIA_ADD_A_TASK));
            self.watchers.push(Self::watch(&row, cx));
            self.task_rows.push((None, row));
        }
    }

    pub(crate) fn task_texts(&self, cx: &App) -> Vec<String> {
        self.task_rows
            .iter()
            .map(|(_, input)| input.read(cx).value().to_string())
            .collect()
    }

    /// Freeze the dialog inputs into a [`ChecklistDraft`].
    pub(crate) fn draft(&self, cx: &App) -> ChecklistDraft {
        ChecklistDraft {
            title: self.title_input.read(cx).value().to_string(),
            tasks: self.task_texts(cx),
            others_can_add_tasks: self.others.add_tasks,
            others_can_mark_tasks_as_done: self.others.mark_tasks,
        }
    }

    /// Freeze the dialog inputs into a [`ChecklistEditDraft`] preserving row IDs.
    pub(crate) fn edit_draft(&self, cx: &App) -> ChecklistEditDraft {
        ChecklistEditDraft {
            title: self.title_input.read(cx).value().to_string(),
            tasks: self
                .task_rows
                .iter()
                .map(|(existing_id, input)| ChecklistTaskDraft {
                    existing_id: *existing_id,
                    text: input.read(cx).value().to_string(),
                })
                .collect(),
            others_can_add_tasks: self.others.add_tasks,
            others_can_mark_tasks: self.others.mark_tasks,
        }
    }
}
