use gpui_base::LogicalStyledExt as _;
use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, Empty, Hsla, InteractiveElement, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window,
    div, prelude::FluentBuilder as _, px, rems, transparent_white,
};

use crate::{
    ActiveTheme as _, Colorize, Icon, IconName, Sizable, Size, StyledExt, h_flex,
    text::{Text, TextViewStyle},
};

/// The variant of the [`Alert`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AlertVariant {
    #[default]
    Default,
    Info,
    Success,
    Warning,
    Error,
}

impl AlertVariant {
    fn fg(&self, cx: &App) -> Hsla {
        match self {
            Self::Default => cx.theme().foreground,
            Self::Info => cx.theme().info,
            Self::Success => cx.theme().success,
            Self::Warning => cx.theme().warning,
            Self::Error => cx.theme().danger,
        }
    }

    fn bg(&self, cx: &App) -> Hsla {
        match self {
            Self::Default => cx.theme().background,
            Self::Info => cx.theme().info.mix_oklab(transparent_white(), 0.04),
            Self::Success => cx.theme().success.mix_oklab(transparent_white(), 0.04),
            Self::Warning => cx.theme().warning.mix_oklab(transparent_white(), 0.04),
            Self::Error => cx.theme().danger.mix_oklab(transparent_white(), 0.04),
        }
    }

    fn border_color(&self, cx: &App) -> Hsla {
        match self {
            Self::Default => cx.theme().border,
            Self::Info => cx.theme().info.mix_oklab(transparent_white(), 0.3),
            Self::Success => cx.theme().success.mix_oklab(transparent_white(), 0.3),
            Self::Warning => cx.theme().warning.mix_oklab(transparent_white(), 0.3),
            Self::Error => cx.theme().danger.mix_oklab(transparent_white(), 0.3),
        }
    }

    fn default_live(&self) -> gpui::accesskit::Live {
        match self {
            Self::Error | Self::Warning => gpui::accesskit::Live::Assertive,
            Self::Default | Self::Info | Self::Success => gpui::accesskit::Live::Polite,
        }
    }
}

/// Alert used to display a message to the user.
#[derive(IntoElement)]
pub struct Alert {
    id: ElementId,
    style: StyleRefinement,
    variant: AlertVariant,
    icon: Icon,
    title: Option<SharedString>,
    message: Text,
    size: Size,
    banner: bool,
    on_close: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    visible: bool,
    accessibility_label: Option<SharedString>,
    close_accessibility_label: Option<SharedString>,
    live: Option<Option<gpui::accesskit::Live>>,
}

impl Alert {
    /// Create a new alert with the given message.
    pub fn new(id: impl Into<ElementId>, message: impl Into<Text>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            variant: AlertVariant::default(),
            icon: Icon::new(IconName::Info),
            title: None,
            message: message.into(),
            size: Size::default(),
            banner: false,
            visible: true,
            on_close: None,
            accessibility_label: None,
            close_accessibility_label: None,
            live: None,
        }
    }

    /// Create a new info [`AlertVariant::Info`] with the given message.
    pub fn info(id: impl Into<ElementId>, message: impl Into<Text>) -> Self {
        Self::new(id, message)
            .with_variant(AlertVariant::Info)
            .icon(IconName::Info)
    }

    /// Create a new [`AlertVariant::Success`] alert with the given message.
    pub fn success(id: impl Into<ElementId>, message: impl Into<Text>) -> Self {
        Self::new(id, message)
            .with_variant(AlertVariant::Success)
            .icon(IconName::CircleCheck)
    }

    /// Create a new [`AlertVariant::Warning`] alert with the given message.
    pub fn warning(id: impl Into<ElementId>, message: impl Into<Text>) -> Self {
        Self::new(id, message)
            .with_variant(AlertVariant::Warning)
            .icon(IconName::TriangleAlert)
    }

    /// Create a new [`AlertVariant::Error`] alert with the given message.
    pub fn error(id: impl Into<ElementId>, message: impl Into<Text>) -> Self {
        Self::new(id, message)
            .with_variant(AlertVariant::Error)
            .icon(IconName::CircleX)
    }

    /// Sets the [`AlertVariant`] of the alert.
    pub fn with_variant(mut self, variant: AlertVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Set the icon for the alert.
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// Set the title for the alert.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set alert as banner style.
    ///
    /// The `banner` style will make the alert take the full width of the container and not border and radius.
    /// This mode will not display `title`.
    pub fn banner(mut self) -> Self {
        self.banner = true;
        self
    }

    /// Set the visibility of the alert.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Set alert as closable, true will show Close icon.
    pub fn on_close(
        mut self,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }

    /// Sets the label exposed to assistive technology for the alert.
    ///
    /// When unset, a fallback label is synthesized from the visible title
    /// (omitted in banner mode) and message text.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Sets the label exposed to assistive technology for the close button.
    pub fn close_accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.close_accessibility_label = Some(label.into());
        self
    }

    /// Overrides the AccessKit live-region politeness for this alert.
    ///
    /// Pass `None` to suppress live announcements. When unset, `Error` and
    /// `Warning` alerts default to `Live::Assertive`, while `Default`, `Info`,
    /// and `Success` alerts default to `Live::Polite`.
    pub fn live(mut self, live: Option<gpui::accesskit::Live>) -> Self {
        self.live = Some(live);
        self
    }
}

impl Sizable for Alert {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Styled for Alert {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Alert {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if !self.visible {
            return Empty.into_any_element();
        }

        let (radius, padding_x, padding_y, gap) = match self.size {
            Size::XSmall => (cx.theme().radius, px(12.), px(6.), px(6.)),
            Size::Small => (cx.theme().radius, px(12.), px(8.), px(6.)),
            Size::Large => (cx.theme().radius_lg, px(20.), px(14.), px(12.)),
            _ => (cx.theme().radius, px(16.), px(10.), px(12.)),
        };

        let bg = self.variant.bg(cx);
        let fg = self.variant.fg(cx);
        let border_color = self.variant.border_color(cx);
        let live = self
            .live
            .unwrap_or_else(|| Some(self.variant.default_live()));
        let visible_title = (!self.banner).then_some(self.title.as_deref()).flatten();
        let fallback_label = || {
            let message = self.message.get_text(cx);
            match (visible_title.filter(|t| !t.is_empty()), message.is_empty()) {
                (Some(t), false) => SharedString::from(format!("{t}: {message}")),
                (Some(t), true) => SharedString::from(t.to_string()),
                (None, false) => message,
                (None, true) => SharedString::default(),
            }
        };
        let aria_label = self.accessibility_label.unwrap_or_else(fallback_label);
        let close_button = self.on_close.map(|on_close| {
            let close_focus = window
                .use_keyed_state((self.id.clone(), "alert-close"), cx, |_, cx| {
                    cx.focus_handle()
                })
                .read(cx)
                .clone();
            let close_focus_visible = crate::styled::is_focus_visible(&close_focus, window);
            let close_label: SharedString = self
                .close_accessibility_label
                .unwrap_or_else(|| rust_i18n::t!("Dock.Close").into());
            gpui_base::Button::new("close")
                .track_focus(&close_focus)
                .accessibility_label(close_label)
                .p_0p5()
                .rounded(cx.theme().radius)
                .hover(|this| this.bg(bg.opacity(0.8)))
                .active(|this| this.bg(bg.opacity(0.9)))
                .when(close_focus_visible, |this| {
                    crate::styled::focus_style(this, crate::styled::FocusLine::Edge, window, cx)
                })
                .on_click(move |ev, window, cx| on_close(ev, window, cx))
                .child(
                    Icon::new(IconName::Close)
                        .with_size(self.size.max(Size::Medium))
                        .flex_shrink_0(),
                )
        });

        h_flex()
            .flex_row_dir(cx)
            .id(self.id)
            .role(Role::Alert)
            .when(!aria_label.is_empty(), |this| this.aria_label(aria_label))
            .when_some(live, |this, live| {
                this.a11y_synthetic_children(move |b| {
                    b.parent_node().set_live(live);
                })
            })
            .w_full()
            .text_color(fg)
            .bg(bg)
            .px(padding_x)
            .py(padding_y)
            .gap(gap)
            .justify_between()
            .text_sm()
            .border_1()
            .border_color(border_color)
            .when(!self.banner, |this| this.rounded(radius).items_start())
            .refine_style(&self.style)
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_1()
                    .when(self.banner, |this| this.items_center())
                    .overflow_hidden()
                    .gap(gap)
                    .child(
                        div()
                            .when(!self.banner, |this| this.mt(px(5.)))
                            .child(self.icon),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .gap_3()
                            .when(!self.banner, |this| {
                                this.when_some(self.title, |this, title| {
                                    this.child(
                                        div().w_full().truncate().font_semibold().child(title),
                                    )
                                })
                            })
                            .child(
                                self.message
                                    .style(TextViewStyle::default().paragraph_gap(rems(0.2))),
                            ),
                    ),
            )
            .when_some(close_button, |this, close| this.child(close))
            .into_any_element()
    }
}
