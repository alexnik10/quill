use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, StyleRefinement, Styled, Window,
    prelude::FluentBuilder as _, relative,
};
use gpui_base::DialogTitle as BaseDialogTitle;

use crate::{ActiveTheme as _, StyledExt as _};

/// Title element for a dialog header.
#[derive(IntoElement)]
pub struct DialogTitle {
    base: BaseDialogTitle,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl DialogTitle {
    pub fn new() -> Self {
        Self {
            base: BaseDialogTitle::new(),
            style: StyleRefinement::default(),
            children: vec![],
        }
    }
}

impl ParentElement for DialogTitle {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for DialogTitle {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for DialogTitle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // QUILL: the app's own sizes (`PartShape`).
        let shape = cx.theme().shape.dialog;
        self.base
            .text_base()
            .font_semibold()
            .when_some(shape.title_size, |this, size| this.text_size(size))
            .when_some(shape.title_weight, |this, weight| this.font_weight(weight))
            .line_height(relative(1.25))
            .refine_style(&self.style)
            .children(self.children)
    }
}
