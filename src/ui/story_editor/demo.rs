//! Screenshot demo: `ready-story-editor` opens the story editor on a
//! showcase photo. With `QUILL_DEMO_STORY_EDITOR=paint` it is in Paint with
//! a framed text, a shape, a pen stroke and an emoji on the photo, enhanced
//! a little; `text` is typing a new text; `shapes` has the shapes menu open;
//! `video` opens a clip instead, in Paint, unlocked with its trim strip and
//! a text over it; `gif` has two looping GIFs on the photo, one turned;
//! `round` has a recorded round video at the top right.
#![deny(clippy::indexing_slicing)]

use super::input::Pointer;
use super::{Panel, StoryEditor, load_photo};
use crate::ui::app::QuillApp;
use crate::ui::demo::demo_media_allowlist;
use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use gpui_kit::*;
use quill::clock::Instant;
use quill::story_scene::{ItemKind, Rgba, ShapeItem, ShapeKind, TextStyle};

register_demos![
    DemoSpec::chats(
        "ready-story-editor",
        "screenshot demo — story editor on a picked photo"
    )
    .setup(QuillApp::demo_story_editor),
];

fn at(x: f64, y: f64) -> Pointer {
    Pointer {
        at: (x, y),
        zoom: 0.5,
        shift: false,
        now: Instant::now(),
    }
}

impl QuillApp {
    fn demo_story_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let variant = std::env::var("QUILL_DEMO_STORY_EDITOR").unwrap_or_default();
        self.open_story_composer(window, cx);
        if variant == "video" {
            self.demo_story_video(cx);
            return;
        }
        let photo = demo_media_allowlist().join("showcase").join("p3.jpg");
        let Some(pixels) = load_photo(&photo) else {
            return;
        };
        let mut editor = StoryEditor::new(self.stories.composer.id, pixels);
        match variant.as_str() {
            "paint" => demo_paint(&mut editor),
            "text" => {
                editor.enter_paint();
                editor.start_new_text();
                editor.type_text("Golden hour");
            }
            "gif" => demo_gifs(&mut editor),
            "round" => {
                let path = demo_media_allowlist().join("demo-video-note.mp4");
                if let Some(clip) = super::clips::cut_clip(&path) {
                    editor.place_round(path, clip);
                }
            }
            "music" => {
                editor.enter_paint();
                editor.panel = Panel::Media;
                self.stories.composer.music = quill::story_music::StoryMusicSlot::Picked(
                    quill::story_music::StoryMusicPick {
                        path: "night-drive.mp3".into(),
                        title: "Night Drive".into(),
                        performer: "The Midnight Owls".into(),
                        duration_secs: 214.0,
                    },
                );
            }
            "shapes" => {
                editor.enter_paint();
                editor.panel = Panel::Shapes;
            }
            _ => {}
        }
        self.stories.editor = Some(Box::new(editor));
        cx.notify();
    }
}

impl QuillApp {
    fn demo_story_video(&mut self, cx: &mut Context<Self>) {
        let clip = demo_media_allowlist().join("demo-clip-12s.mp4");
        let Some(opened) = super::video::open_video(&clip) else {
            return;
        };
        let mut editor = StoryEditor::new_video(self.stories.composer.id, opened, clip);
        if let Some(trim) = editor.scene.edits.video.as_mut() {
            trim.from_ms = 2_000;
            trim.till_ms = 9_500;
        }
        editor.enter_paint();
        editor.text_prefs.style = TextStyle::Framed;
        editor.start_new_text();
        editor.type_text("Weekend ride");
        editor.finish_text(true);
        nudge(&mut editor, 0.0, -620.0);
        editor.toggle_video_lock();
        self.stories.editor = Some(Box::new(editor));
        self.start_story_video(cx);
        self.story_strip_reload(cx);
        cx.notify();
    }
}

fn demo_gifs(editor: &mut StoryEditor) {
    editor.enter_paint();
    for (name, dx, dy, turn) in [
        ("demo-gif-loop-wide.mp4", 0.0, -450.0, 0.0),
        ("demo-gif-loop-square.mp4", 120.0, 420.0, -12.0),
    ] {
        let path = demo_media_allowlist().join(name);
        if let Some(clip) = super::clips::cut_clip(&path) {
            editor.place_clip(path, clip);
            if let Some(number) = editor.scene.items().last().map(|(number, _)| *number)
                && let Some(item) = editor.scene.item(number)
            {
                let mut placement = item.placement;
                placement.x += dx;
                placement.y += dy;
                placement.rotation = turn;
                editor.scene.set_placement(number, placement);
            }
        }
    }
}

fn demo_paint(editor: &mut StoryEditor) {
    editor.scene.edits.enhance = 35;
    editor.enter_paint();
    editor.press(at(180.0, 1500.0));
    for step in 1..30 {
        let t = f64::from(step) / 29.0;
        editor.drag(at(180.0 + t * 720.0, 1500.0 - (t * 3.0).sin() * 160.0));
    }
    editor.release(at(900.0, 1480.0));
    editor.text_prefs.style = TextStyle::Framed;
    editor.start_new_text();
    editor.type_text("Ridge at golden hour");
    editor.finish_text(true);
    nudge(editor, 0.0, -560.0);
    let star = editor.add_centered(
        ItemKind::Shape(ShapeItem {
            shape: ShapeKind::Star,
            color: Rgba::WHITE,
            stroke: 10.0,
            fill: false,
            bend: 0.0,
        }),
        0.6,
        300.0,
    );
    move_item(editor, star, 280.0, 260.0);
    if let Some(pixels) = crate::ui::editor_art::rasterize_emoji("🔥", 256.0) {
        editor.place_emoji(pixels);
        nudge(editor, -200.0, 300.0);
    }
}

/// Moves the newest item by (dx, dy) canvas pixels.
fn nudge(editor: &mut StoryEditor, dx: f64, dy: f64) {
    if let Some(number) = editor.scene.items().last().map(|(number, _)| *number) {
        move_item(editor, number, dx, dy);
    }
}

fn move_item(editor: &mut StoryEditor, number: quill::story_scene::EntryNumber, dx: f64, dy: f64) {
    if let Some(item) = editor.scene.item(number) {
        let mut placement = item.placement;
        placement.x += dx;
        placement.y += dy;
        editor.scene.set_placement(number, placement);
    }
}
