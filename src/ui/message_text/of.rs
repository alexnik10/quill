//! Methods moved out of `message_text.rs` to keep files under 1000 lines.

use super::footer::{META_GAP, META_ICON, SIGNATURE_MAX, TIME_MARK, TIME_MARK_GAP};
use super::*;

impl FooterMeta {
    pub(in crate::ui) fn of(
        message: &quill::state::HistoryMessage,
        receipt: OutboxReceiptView,
        views: Option<i32>,
        signature: Option<String>,
    ) -> Self {
        Self {
            size: quill::style::BubbleSizes::built_in().time,
            date: message.date,
            delivery: DeliveryView::of(message.pending(), receipt),
            views,
            signature,
            edited: message.extras.edit_date > 0,
            pinned: message.is_pinned,
            imported: message.extras.import_info.is_some(),
            tooltip: quill::state::footer_tooltip(message, format_unix_date_time),
            effect: None,
            forward_drag: None,
            ink: Default::default(),
        }
    }

    /// The time line in the style's colors for this bubble.
    pub(in crate::ui) fn with_ink(mut self, ink: super::bubble_ink::MetaInk) -> Self {
        self.ink = ink;
        self
    }

    /// The time line on a picture, where it is white on a dark pill.
    /// Without colors of the style's own it is this one.
    pub(in crate::ui) fn on_picture(&self) -> std::borrow::Cow<'_, Self> {
        use std::borrow::Cow;
        match self.ink == Default::default() {
            true => Cow::Borrowed(self),
            false => Cow::Owned(self.clone().with_ink(Default::default())),
        }
    }

    /// The time line set at this size.
    pub(in crate::ui) fn at_size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// The footer of a message sent with an effect gets its badge.
    pub(in crate::ui) fn with_effect(
        mut self,
        effect: Option<crate::ui::message_effect_badge::FooterEffect>,
    ) -> Self {
        self.effect = effect;
        self
    }

    /// The footer's time starts a forward drag of the message.
    pub(in crate::ui) fn with_forward_drag(
        mut self,
        drag: Option<quill::forward_drag::ForwardDrag>,
    ) -> Self {
        self.forward_drag = drag;
        self
    }

    /// The footer as an animation layer draws it again over a picture
    /// (`anim_layer::mirror`): it takes no hover and no press, which the
    /// row's own under it has, and a layer holding a hitbox draws in whole
    /// frames.
    pub(in crate::ui) fn mirrored(&self) -> Self {
        Self {
            tooltip: None,
            forward_drag: None,
            ink: Default::default(),
            ..self.clone()
        }
    }

    /// What the whole time line takes when drawn ([`message_footer_meta`]), at
    /// the size `width` measures in.
    pub(in crate::ui) fn drawn_width(&self, outgoing: bool, width: impl Fn(&str) -> f32) -> f32 {
        let time = quill::state::message_time_hhmm(self.date).unwrap_or_default();
        let mut all = width(&time);
        if outgoing {
            all += TIME_MARK_GAP + TIME_MARK;
        }
        if let Some(label) = self.label() {
            all += width(label) + META_GAP;
        }
        if self.pinned {
            all += META_ICON + META_GAP;
        }
        if let Some(views) = self.views {
            let count = super::super::statistics::format_view_count(views);
            all += META_ICON + 2. + width(&count) + META_GAP;
        }
        all + self.effect_width()
    }

    /// What an author's signature before the time takes of it.
    pub(in crate::ui) fn signature_width(&self, width: impl Fn(&str) -> f32) -> f32 {
        self.signature
            .as_ref()
            .map_or(0., |name| width(name).min(SIGNATURE_MAX) + META_GAP)
    }

    /// The room the built-in styles leave for a time line with these parts,
    /// whatever they measure.
    pub(in crate::ui) fn usual_width(&self, outgoing: bool) -> f32 {
        use quill::clock_style::ClockStyle;
        // The 12-hour clock's " AM" widens the time.
        let mut all = match ClockStyle::current() {
            ClockStyle::Hour24 => 46.,
            ClockStyle::Hour12 => 66.,
        };
        if outgoing {
            all += 16.;
        }
        if self.label().is_some() {
            all += 44.;
        }
        if self.pinned {
            all += 20.;
        }
        if self.views.is_some() {
            all += 48.;
        }
        all + self.effect_width()
    }

    /// The effect's cell and the footer's gap after it (tdesktop
    /// `countEffectMaxWidth`).
    fn effect_width(&self) -> f32 {
        match self.effect {
            Some(_) => crate::ui::message_effect_badge::CELL + META_GAP,
            None => 0.,
        }
    }

    /// "edited" or "imported" before the time.
    pub(super) fn label(&self) -> Option<&'static str> {
        if self.imported {
            Some(tr(keys::IMPORTED))
        } else if self.edited {
            Some(tr(keys::Q_MEDIA_EDITED))
        } else {
            None
        }
    }

    pub(super) fn plain(&self) -> bool {
        self.views.is_none()
            && self.signature.is_none()
            && !self.edited
            && !self.pinned
            && !self.imported
            && self.effect.is_none()
            && self.tooltip.is_none()
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests {
    use super::{DeliveryView, FooterMeta, message_footer_meta};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
        VisualTestContext, Window, div, px, size,
    };
    use quill::clock_style::ClockStyle;
    use quill::forward_drag::ForwardDrag;
    use quill::ids::{ChatId, MessageId};

    struct Footer(FooterMeta);

    impl Render for Footer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().children(message_footer_meta(&self.0))
        }
    }

    struct Host(Entity<Footer>);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().child(self.0.clone().live())
        }
    }

    fn interactive_views(meta: FooterMeta, cx: &mut TestAppContext) -> usize {
        let window = cx.open_window(size(px(200.), px(100.)), |_, cx| {
            Host(cx.new(|_| Footer(meta)))
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| {
            window.render_frame(cx);
            window.interactive_live_views()
        })
    }

    #[gpui_kit::test]
    fn a_mirrored_footer_builds_no_hitboxes(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let meta = FooterMeta {
            size: 12.,
            date: 1_790_000_000,
            delivery: DeliveryView::Incoming,
            views: None,
            signature: None,
            edited: true,
            pinned: false,
            imported: false,
            tooltip: Some("Sent".to_string()),
            effect: None,
            forward_drag: ForwardDrag::begin(ChatId(1), MessageId(2), &[], false, |_| true).ok(),
            ink: Default::default(),
        };
        assert_eq!(interactive_views(meta.clone(), cx), 1, "the row's own");
        assert_eq!(interactive_views(meta.mirrored(), cx), 0, "the layer's");
    }

    /// The footer in a row, at its own width.
    struct Row(FooterMeta);

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().flex().children(message_footer_meta(&self.0))
        }
    }

    /// The plain footer of an outgoing read message.
    fn read_meta() -> FooterMeta {
        FooterMeta {
            size: 12.,
            date: 1_790_000_000,
            delivery: DeliveryView::Read,
            views: None,
            signature: None,
            edited: false,
            pinned: false,
            imported: false,
            tooltip: None,
            effect: None,
            forward_drag: None,
            ink: Default::default(),
        }
    }

    /// Its width as drawn.
    fn footer_width(cx: &mut TestAppContext) -> gpui_kit::Pixels {
        let meta = read_meta();
        let window = cx.open_window(size(px(400.), px(100.)), |_, _| Row(meta));
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.update(|window, cx| window.render_frame(cx));
        vcx.debug_bounds("message-footer-time")
            .expect("footer painted")
            .size
            .width
    }

    /// The text leaves the footer room to share its last line: the time in
    /// the clock's own format (`10:22 AM` is wider than `10:22`) has to fit.
    #[gpui_kit::test]
    fn the_footer_fits_its_reserve_in_either_clock(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        for style in [ClockStyle::Hour24, ClockStyle::Hour12] {
            let _pin = style.pin();
            let width = footer_width(cx);
            let meta = read_meta();
            let sizes = quill::style::BubbleSizes::built_in();
            let room = cx.update(|cx| {
                crate::ui::history::bubble_width::time_width(cx, &meta, true, &sizes).room
            });
            assert!(width <= room, "{style:?}: {width:?} over {room:?}");
            // The bases leave what they always did, for it fits.
            let usual = if style == ClockStyle::Hour24 {
                62.
            } else {
                82.
            };
            assert_eq!(room, px(usual));
        }
    }
}
