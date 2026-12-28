//! QUILL: the foot of a dialog, where [`FooterButtons::Words`] draws buttons
//! as words. The dialog wraps its footer in [`dialog_foot`], and a button
//! built inside it asks [`word_at_foot`]. See QUILL-CHANGES.md.

use std::cell::Cell;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};

use super::{ButtonCustomVariant, ButtonVariant};
use crate::{ActiveTheme as _, theme::FooterButtons};

thread_local! {
    /// How many feet of dialogs are being built around what is built now.
    static FEET: Cell<usize> = const { Cell::new(0) };
}

/// One more foot, until it is dropped.
struct InFoot;

impl InFoot {
    fn enter() -> Self {
        FEET.with(|feet| feet.set(feet.get() + 1));
        Self
    }
}

impl Drop for InFoot {
    fn drop(&mut self) {
        FEET.with(|feet| feet.set(feet.get().saturating_sub(1)));
    }
}

/// Whether what is built now is in the foot of a dialog.
pub(super) fn in_foot() -> bool {
    FEET.with(Cell::get) > 0
}

/// `foot` as the foot of a dialog.
pub(crate) fn dialog_foot(foot: impl IntoElement) -> impl IntoElement {
    DialogFoot(foot.into_any_element())
}

/// The look of a button that is a word: `None` keeps the one it was given.
/// Links and the app's own colours are words already or stay as they are.
pub(super) fn word_at_foot(given: ButtonVariant, cx: &App) -> Option<ButtonVariant> {
    let theme = cx.theme();
    let FooterButtons::Words(main) = theme.shape.dialog.buttons else {
        return None;
    };
    if !in_foot() {
        return None;
    }
    let word = match given {
        ButtonVariant::Primary => main,
        ButtonVariant::Default | ButtonVariant::Secondary | ButtonVariant::Ghost => {
            theme.foreground
        }
        ButtonVariant::Danger => theme.danger,
        ButtonVariant::Warning => theme.warning,
        ButtonVariant::Success => theme.success,
        ButtonVariant::Info => theme.info,
        ButtonVariant::Link | ButtonVariant::Text | ButtonVariant::Custom(_) => return None,
    };
    Some(ButtonVariant::Custom(
        ButtonCustomVariant::new(cx)
            .foreground(word)
            .hover(theme.accent)
            .active(theme.accent),
    ))
}

struct DialogFoot(AnyElement);

impl Element for DialogFoot {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        // A button is built as its layout is asked for.
        let _foot = InFoot::enter();
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.paint(window, cx);
    }
}
