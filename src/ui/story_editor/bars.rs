//! The editor's controls (tdesktop `photo_editor_controls.cpp`, story
//! layout): the bottom bar for each mode, the bar above it (the caption
//! in Transform; undo, the brushes or the text look, the colours and redo
//! in Paint), and the menus they open.
#![deny(clippy::indexing_slicing)]

use super::paint::{Brush, PALETTE};
use super::{Mode, PaintTool, Panel, Stage, StoryEditor, TextEdit};
use crate::ui::app::QuillApp;
use crate::ui::media_panel::PanelTab;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::lang::{keys, tr, trn};
use quill::story_composer::StoryExpiry;
use quill::story_scene::{Alignment, ShapeKind, TextStyle, Typeface};

/// tdesktop `photoEditorBar`: 48 high, at most 422 wide, pill shaped.
pub(super) const BAR_HEIGHT: f32 = 48.0;
pub(super) const BAR_MAX_WIDTH: f32 = 422.0;
/// Brush sizes offered (tdesktop's slider runs 0.1 to 1).
const SIZE_STEPS: [f32; 5] = [0.1, 0.3, 0.5, 0.7, 0.9];

/// A quiet button on the editor's dark layer: white in both themes.
fn on_layer(cx: &App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .foreground(gpui_kit::white())
        .hover(gpui_kit::white().opacity(0.12))
        .active(gpui_kit::white().opacity(0.2))
        .shadow(false)
}

fn bar() -> Div {
    div()
        .h(px(BAR_HEIGHT))
        .max_w(px(BAR_MAX_WIDTH))
        .w_full()
        .px_2()
        .flex()
        .items_center()
        .justify_between()
        .rounded_full()
        .bg(gpui_kit::black().opacity(0.55))
        .text_color(gpui_kit::white())
}

pub(super) fn style_name(style: TextStyle) -> &'static str {
    match style {
        TextStyle::Framed => tr(keys::PHOTO_EDITOR_TEXT_STYLE_FRAMED),
        TextStyle::SemiTransparent => tr(keys::PHOTO_EDITOR_TEXT_STYLE_SEMI_TRANSPARENT),
        TextStyle::Plain => tr(keys::PHOTO_EDITOR_TEXT_STYLE_PLAIN),
        TextStyle::Opaque => tr(keys::PHOTO_EDITOR_TEXT_STYLE_OPAQUE),
    }
}

pub(super) fn typeface_name(typeface: Typeface) -> &'static str {
    match typeface {
        Typeface::Default => tr(keys::PHOTO_EDITOR_FONT_DEFAULT),
        Typeface::Italic => tr(keys::Q_MISC_ITALIC),
        Typeface::Serif => tr(keys::PHOTO_EDITOR_FONT_SERIF),
        Typeface::Condensed => tr(keys::PHOTO_EDITOR_FONT_CONDENSED),
        Typeface::Monospace => tr(keys::Q_MISC_MONOSPACE),
    }
}

pub(super) fn shape_name(shape: ShapeKind) -> &'static str {
    match shape {
        ShapeKind::Circle => tr(keys::PHOTO_EDITOR_SHAPE_CIRCLE),
        ShapeKind::Rectangle => tr(keys::PHOTO_EDITOR_SHAPE_RECTANGLE),
        ShapeKind::Star => tr(keys::PHOTO_EDITOR_SHAPE_STAR),
        ShapeKind::Bubble => tr(keys::PHOTO_EDITOR_SHAPE_BUBBLE),
        ShapeKind::Arrow => tr(keys::PHOTO_EDITOR_SHAPE_ARROW),
    }
}

fn shape_icon(shape: ShapeKind) -> IconName {
    match shape {
        ShapeKind::Circle => IconName::Circle,
        ShapeKind::Rectangle => IconName::RectangleHorizontal,
        ShapeKind::Star => IconName::Star,
        ShapeKind::Bubble => IconName::MessageSquare,
        ShapeKind::Arrow => IconName::MoveUpRight,
    }
}

fn brush_icon(brush: Brush) -> (IconName, &'static str) {
    match brush {
        Brush::Pen => (IconName::Pen, tr(keys::Q_STORY_EDITOR_PEN)),
        Brush::Arrow => (IconName::MoveUpRight, tr(keys::PHOTO_EDITOR_SHAPE_ARROW)),
        Brush::Marker => (IconName::Highlighter, tr(keys::Q_STORY_EDITOR_MARKER)),
        Brush::Blur => (IconName::Droplet, tr(keys::Q_STORY_EDITOR_BLUR)),
        Brush::Eraser => (IconName::Eraser, tr(keys::Q_STORY_EDITOR_ERASER)),
    }
}

fn align_icon(align: Alignment) -> IconName {
    match align {
        Alignment::Center => IconName::TextAlignCenter,
        Alignment::Left => IconName::TextAlignStart,
        Alignment::Right => IconName::TextAlignEnd,
    }
}

pub(super) fn period_hours(expiry: StoryExpiry) -> i64 {
    i64::from(expiry.seconds() / 3600)
}

impl QuillApp {
    fn edit_story(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut StoryEditor)) {
        if let Some(editor) = self.stories.editor.as_deref_mut() {
            change(editor);
            cx.notify();
        }
    }

    fn tool_button(
        &self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .icon(icon)
            .custom(on_layer(cx))
            .tooltip(label)
            .accessibility_label(label)
    }

    /// The bottom bar of the mode the editor is in.
    pub(super) fn story_editor_main_bar(
        &self,
        editor: &StoryEditor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = !matches!(editor.stage, Stage::Editing);
        let cancel = Button::new("story-editor-cancel")
            .label(tr(keys::CANCEL))
            .custom(on_layer(cx))
            .disabled(busy);
        match &editor.mode {
            Mode::Transform => bar()
                .child(cancel.on_click(cx.listener(|this, _, _, cx| this.story_editor_cancel(cx))))
                .child(
                    self.tool_button(
                        "story-editor-flip",
                        IconName::FlipHorizontal2,
                        tr(keys::PHOTO_EDITOR_MENU_FLIP),
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.edit_story(cx, StoryEditor::flip))),
                )
                .child(
                    self.tool_button(
                        "story-editor-rotate",
                        IconName::RotateCw,
                        tr(keys::Q_MISC_ROTATE),
                        cx,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.edit_story(cx, StoryEditor::rotate)),
                    ),
                )
                .child(
                    self.tool_button(
                        "story-editor-paint",
                        IconName::Brush,
                        tr(keys::Q_MISC_DRAW),
                        cx,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.edit_story(cx, StoryEditor::enter_paint)),
                    ),
                )
                .child(
                    self.tool_button(
                        "story-editor-save",
                        IconName::Download,
                        tr(keys::STORY_SAVE_FILE),
                        cx,
                    )
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.story_editor_save(cx))),
                )
                .child(
                    Button::new("story-editor-next")
                        .label(tr(keys::INTRO_NEXT))
                        .primary()
                        .loading(matches!(editor.stage, Stage::Composing { .. }))
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, _, cx| this.story_editor_next(cx))),
                )
                .into_any_element(),
            Mode::Paint { tool, .. } => {
                let typing = !matches!(editor.text, TextEdit::None);
                let shapes_open =
                    editor.panel == Panel::Shapes || matches!(tool, PaintTool::Shape { .. });
                bar()
                    .child(cancel.on_click(cx.listener(|this, _, window, cx| {
                        this.story_editor_end_text(false, window, cx);
                        this.edit_story(cx, StoryEditor::cancel_paint);
                    })))
                    .child(
                        self.tool_button(
                            "story-editor-brush",
                            IconName::Brush,
                            tr(keys::Q_MISC_DRAW),
                            cx,
                        )
                        .selected(matches!(tool, PaintTool::Draw) && !typing)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edit_story(cx, |editor| {
                                if let Mode::Paint { tool, .. } = &mut editor.mode {
                                    *tool = PaintTool::Draw;
                                }
                            });
                        })),
                    )
                    .child(
                        self.tool_button(
                            "story-editor-stickers",
                            IconName::Sticker,
                            tr(keys::Q_MISC_STICKERS),
                            cx,
                        )
                        .selected(self.story_editor_panel_active() && !typing)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_story_editor_panel(PanelTab::Stickers, cx);
                        })),
                    )
                    .child(if typing {
                        // While a text is typed the "A" button gives emoji
                        // for it (tdesktop's text button turns into the
                        // emoji toggle).
                        self.tool_button(
                            "story-editor-text-emoji",
                            IconName::FaceSlightlySmiling,
                            tr(keys::PHOTO_EDITOR_TEXT_PLACEHOLDER),
                            cx,
                        )
                        .selected(self.story_editor_panel_active())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_story_editor_panel(PanelTab::Emoji, cx);
                        }))
                    } else {
                        self.tool_button(
                            "story-editor-text",
                            IconName::Type,
                            tr(keys::PHOTO_EDITOR_TEXT_PLACEHOLDER),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.story_editor_new_text(window, cx);
                        }))
                    })
                    .child(
                        self.tool_button(
                            "story-editor-shapes",
                            IconName::Shapes,
                            tr(keys::PHOTO_EDITOR_KEYS_SHAPES),
                            cx,
                        )
                        .selected(shapes_open)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.edit_story(cx, |editor| {
                                editor.panel = if editor.panel == Panel::Shapes {
                                    Panel::None
                                } else {
                                    Panel::Shapes
                                };
                            });
                        })),
                    )
                    .child(
                        Button::new("story-editor-done")
                            .label(tr(keys::BOX_DONE))
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.story_editor_end_text(true, window, cx);
                                this.edit_story(cx, StoryEditor::keep_paint);
                            })),
                    )
                    .into_any_element()
            }
        }
    }

    /// Paint's bar above the bottom one: undo, the tool's options, redo.
    pub(super) fn story_editor_paint_bar(
        &self,
        editor: &StoryEditor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let typing = !matches!(editor.text, TextEdit::None);
        let text_look = typing
            || editor.selected().iter().any(|number| {
                matches!(
                    editor.scene.item(*number).map(|item| &item.kind),
                    Some(quill::story_scene::ItemKind::Text(_))
                )
            });
        // The unlocked video's trim strip takes the colour line's place
        // (tdesktop shows the video timeline when a video is selected).
        let strip = (!text_look).then(|| self.story_editor_strip(cx)).flatten();
        let trimming = strip.is_some();
        let middle = match strip {
            Some(strip) => strip,
            None if text_look => self.story_editor_text_controls(editor, cx),
            None => self.story_editor_brush_controls(editor, cx),
        };
        bar()
            .max_w(px(BAR_MAX_WIDTH + 140.0))
            .child(
                self.tool_button(
                    "story-editor-undo",
                    IconName::Undo2,
                    tr(keys::PHOTO_EDITOR_KEYS_CANVAS_UNDO),
                    cx,
                )
                .disabled(typing || !editor.scene.can_undo())
                .on_click(cx.listener(|this, _, _, cx| this.edit_story(cx, StoryEditor::undo))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(middle)
                    .when(!trimming, |row| {
                        row.child(self.story_editor_palette(editor, cx))
                    }),
            )
            .child(
                self.tool_button(
                    "story-editor-redo",
                    IconName::Redo2,
                    tr(keys::Q_PREFS_REDO),
                    cx,
                )
                .disabled(typing || !editor.scene.can_redo())
                .on_click(cx.listener(|this, _, _, cx| this.edit_story(cx, StoryEditor::redo))),
            )
            .into_any_element()
    }

    fn story_editor_brush_controls(
        &self,
        editor: &StoryEditor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = editor.brushes.tool;
        let ratio = editor.brushes.size_ratio();
        div()
            .flex()
            .items_center()
            .children(Brush::ALL.into_iter().map(|brush| {
                let (icon, label) = brush_icon(brush);
                Button::new(("story-editor-tool", brush as u64))
                    .icon(icon)
                    .small()
                    .custom(on_layer(cx))
                    .tooltip(label)
                    .accessibility_label(label)
                    .selected(brush == current)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_story(cx, |editor| editor.brushes.tool = brush);
                    }))
            }))
            .child(div().w(px(6.)))
            .children(SIZE_STEPS.into_iter().enumerate().map(|(index, step)| {
                let dot = 4.0 + index as f32 * 3.0;
                let chosen = (ratio - step).abs() < 0.1;
                div()
                    .id(("story-editor-size", index as u64))
                    .role(gpui_kit::Role::Button)
                    .aria_label(tr(keys::Q_STORY_EDITOR_BRUSH_SIZE))
                    .size(px(22.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(chosen, |this| this.bg(gpui_kit::white().opacity(0.18)))
                    .child(div().size(px(dot)).rounded_full().bg(gpui_kit::white()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_story(cx, |editor| editor.brushes.set_size_ratio(step));
                    }))
            }))
            .into_any_element()
    }

    fn story_editor_text_controls(
        &self,
        editor: &StoryEditor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = editor.current_text_look();
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("story-editor-text-style")
                    .label(style_name(look.style))
                    .small()
                    .custom(on_layer(cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = TextStyle::ALL
                            .iter()
                            .cycle()
                            .skip_while(|style| **style != look.style)
                            .nth(1)
                            .copied()
                            .unwrap_or(TextStyle::Plain);
                        this.edit_story(cx, |editor| editor.restyle_text(|text| text.style = next));
                    })),
            )
            .child(
                Button::new("story-editor-text-font")
                    .label(typeface_name(look.typeface))
                    .small()
                    .custom(on_layer(cx))
                    .tooltip(tr(keys::PHOTO_EDITOR_FONT))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = Typeface::ALL
                            .iter()
                            .cycle()
                            .skip_while(|face| **face != look.typeface)
                            .nth(1)
                            .copied()
                            .unwrap_or(Typeface::Default);
                        this.edit_story(cx, |editor| {
                            editor.restyle_text(|text| text.typeface = next);
                        });
                    })),
            )
            .child(
                Button::new("story-editor-text-align")
                    .icon(align_icon(look.align))
                    .small()
                    .custom(on_layer(cx))
                    .tooltip(tr(keys::PHOTO_EDITOR_ALIGN))
                    .accessibility_label(tr(keys::PHOTO_EDITOR_ALIGN))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = look.align.next();
                        this.edit_story(cx, |editor| editor.restyle_text(|text| text.align = next));
                    })),
            )
            .into_any_element()
    }

    fn story_editor_palette(&self, editor: &StoryEditor, cx: &mut Context<Self>) -> AnyElement {
        let colored = matches!(editor.text, TextEdit::Typing { .. })
            || !editor.selected().is_empty()
            || editor.brushes.tool.colored();
        if !colored {
            return div().into_any_element();
        }
        let current = match &editor.text {
            TextEdit::Typing { item, .. } => item.color,
            TextEdit::None => editor
                .selected()
                .into_iter()
                .find_map(|number| match &editor.scene.item(number)?.kind {
                    quill::story_scene::ItemKind::Text(text) => Some(text.color),
                    quill::story_scene::ItemKind::Shape(shape) => Some(shape.color),
                    _ => None,
                })
                .unwrap_or(editor.brushes.color()),
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(PALETTE.iter().enumerate().map(|(index, color)| {
                let color = *color;
                let swatch: Hsla = gpui_kit::Rgba {
                    r: f32::from(color.r) / 255.,
                    g: f32::from(color.g) / 255.,
                    b: f32::from(color.b) / 255.,
                    a: 1.,
                }
                .into();
                let number = (index + 1).to_string();
                div()
                    .id(("story-editor-color", index as u64))
                    .role(gpui_kit::Role::Button)
                    .aria_label(quill::lang::tr_with(
                        keys::Q_STORY_EDITOR_COLOR,
                        &[("number", &number)],
                    ))
                    .size(px(20.))
                    .rounded_full()
                    .bg(swatch)
                    .border_2()
                    .border_color(if color == current {
                        gpui_kit::white()
                    } else {
                        gpui_kit::white().opacity(0.2)
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_story(cx, |editor| editor.set_color(color));
                    }))
            }))
            .into_any_element()
    }

    /// Transform's caption bar: the caption field and the period button
    /// (tdesktop `CaptionBar`).
    pub(super) fn story_editor_caption_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let hours = period_hours(self.stories.composer.expiry);
        let round = self
            .stories
            .editor
            .as_deref()
            .is_some_and(StoryEditor::takes_round)
            .then(|| {
                self.tool_button(
                    "story-editor-round",
                    IconName::Video,
                    tr(keys::IN_DLG_VIDEO_MESSAGE),
                    cx,
                )
                .disabled(self.recording_busy())
                .on_click(cx.listener(|this, _, _, cx| this.start_story_round(cx)))
            });
        div()
            .max_w(px(BAR_MAX_WIDTH))
            .w_full()
            .min_h(px(42.))
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(21.))
            .bg(gpui_kit::black().opacity(0.55))
            .child(
                div().flex_1().min_w_0().child(
                    Textarea::new(&self.stories.composer_caption)
                        .appearance(false)
                        .aria_label(tr(keys::STORY_CAPTION_PH)),
                ),
            )
            .child(
                div()
                    .id("story-editor-period")
                    .role(gpui_kit::Role::Button)
                    .aria_label(tr(keys::Q_STORY_EDITOR_STORY_PERIOD))
                    .size(px(26.))
                    .rounded_full()
                    .border_2()
                    .border_color(gpui_kit::white())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_semibold()
                    .text_color(gpui_kit::white())
                    .cursor_pointer()
                    .child(hours.to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.edit_story(cx, |editor| {
                            editor.panel = if editor.panel == Panel::Period {
                                Panel::None
                            } else {
                                Panel::Period
                            };
                        });
                    })),
            )
            .children(round)
            .into_any_element()
    }

    /// The period menu: 6, 12, 24 or 48 hours; the shorter and longer ones
    /// need Premium (tdesktop `FillPeriodMenu`).
    pub(super) fn story_editor_period_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let premium = self.session().is_some_and(|s| s.my_is_premium());
        let current = self.stories.composer.expiry;
        menu_card()
            .child(
                div()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(gpui_kit::white().opacity(0.7))
                    .child(tr(keys::STORY_PERIOD_ABOUT)),
            )
            .children(StoryExpiry::ALL.into_iter().map(|expiry| {
                let allowed = premium || expiry == StoryExpiry::Day;
                Button::new(("story-editor-period-item", period_hours(expiry) as u64))
                    .label(trn(keys::HOURS, period_hours(expiry)))
                    .small()
                    .custom(on_layer(cx))
                    .selected(expiry == current)
                    .when(!allowed, |this| this.icon(IconName::Lock))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if allowed {
                            this.stories.composer.expiry = expiry;
                        } else {
                            this.set_note(crate::ui::status_note::StatusNote::info(
                                quill::lang::trn_with(
                                    keys::STORY_PERIOD_PREMIUM,
                                    period_hours(expiry),
                                    &[("link", tr(keys::STORY_PERIOD_PREMIUM_LINK))],
                                ),
                            ));
                        }
                        this.edit_story(cx, |editor| editor.panel = Panel::None);
                    }))
            }))
            .into_any_element()
    }

    /// The Shapes menu: each shape, outlined or filled (tdesktop
    /// `ShapesMenu`). A pick arms it for the next drag on the canvas.
    pub(super) fn story_editor_shapes_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let row = |fill: bool, cx: &mut Context<Self>| {
            div().flex().gap_1().children(
                ShapeKind::ALL
                    .into_iter()
                    .filter(|shape| !(fill && *shape == ShapeKind::Arrow))
                    .map(|shape| {
                        let label = if fill {
                            format!(
                                "{} ({})",
                                shape_name(shape),
                                tr(keys::PHOTO_EDITOR_SHAPE_FILLED)
                            )
                        } else {
                            shape_name(shape).to_owned()
                        };
                        Button::new(("story-editor-shape", shape as u64 * 2 + u64::from(fill)))
                            .icon(shape_icon(shape))
                            .custom(on_layer(cx))
                            .tooltip(label.clone())
                            .accessibility_label(label)
                            .when(fill, |this| this.outline())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.edit_story(cx, |editor| {
                                    if let Mode::Paint { tool, .. } = &mut editor.mode {
                                        *tool = PaintTool::Shape { kind: shape, fill };
                                    }
                                    editor.selection.clear();
                                    editor.panel = Panel::None;
                                });
                            }))
                    }),
            )
        };
        menu_card()
            .p_2()
            .gap_1()
            .child(row(false, cx))
            .child(row(true, cx))
            .into_any_element()
    }
}

/// A dark floating card for the editor's menus.
pub(super) fn menu_card() -> Div {
    div()
        .flex()
        .flex_col()
        .py_1()
        .rounded_lg()
        .bg(gpui_kit::rgb(0x1f1f1f))
        .border_1()
        .border_color(gpui_kit::white().opacity(0.08))
        .text_color(gpui_kit::white())
        .shadow_lg()
}
