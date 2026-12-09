use super::geometry::{self, Guide, Handle, HandleDrag};
use super::*;
use serde_json::json;

fn sticker(x: f64, y: f64) -> Item {
    Item {
        placement: Placement::centered(x, y, 200.0, 1.0, 0.0),
        kind: ItemKind::Sticker(StickerItem {
            document_id: 7,
            file_id: 0,
            set_name: "Hearts".into(),
            set_id: 11,
            set_hash: 12,
        }),
    }
}

fn text(body: &str) -> Item {
    Item {
        placement: Placement::centered(540.0, 960.0, 300.0, 0.4, 0.0),
        kind: ItemKind::Text(TextItem {
            text: body.into(),
            color: Rgba::rgb(234, 39, 57),
            font_size: 72.0,
            style: TextStyle::Framed,
            typeface: Typeface::Serif,
            align: Alignment::Left,
        }),
    }
}

fn line(file: &str) -> Item {
    Item {
        placement: Placement::centered(100.0, 100.0, 40.0, 1.0, 0.0),
        kind: ItemKind::Line(LineItem {
            file: SceneFile(file.into()),
            left: 80.0,
            top: 80.0,
            width: 40,
            height: 40,
        }),
    }
}

#[test]
fn new_items_stack_on_top_and_pressing_raises() {
    let mut scene = StoryScene::new();
    let a = scene.add(sticker(100.0, 100.0));
    let b = scene.add(sticker(200.0, 200.0));
    let order: Vec<EntryNumber> = scene.items().into_iter().map(|(n, _)| n).collect();
    assert_eq!(order, vec![a, b]);
    scene.raise_to_top(a);
    let order: Vec<EntryNumber> = scene.items().into_iter().map(|(n, _)| n).collect();
    assert_eq!(order, vec![b, a]);
}

#[test]
fn undo_and_redo_walk_one_log() {
    let mut scene = StoryScene::new();
    let a = scene.add(sticker(100.0, 100.0));
    let before = vec![(
        a,
        scene
            .item(a)
            .map(|i| i.placement)
            .unwrap_or_else(|| sticker(0.0, 0.0).placement),
    )];
    let mut moved = before[0].1;
    moved.x = 500.0;
    scene.set_placement(a, moved);
    assert!(scene.commit_placements(&before));

    assert!(scene.undo());
    assert_eq!(scene.item(a).map(|i| i.placement.x), Some(100.0));
    assert!(scene.undo());
    assert!(scene.item(a).is_none());
    assert!(!scene.undo());

    assert!(scene.redo());
    assert_eq!(scene.item(a).map(|i| i.placement.x), Some(100.0));
    assert!(scene.redo());
    assert_eq!(scene.item(a).map(|i| i.placement.x), Some(500.0));
}

#[test]
fn a_gesture_that_moved_nothing_logs_nothing() {
    let mut scene = StoryScene::new();
    let a = scene.add(sticker(100.0, 100.0));
    let before: Vec<(EntryNumber, Placement)> = scene
        .items()
        .into_iter()
        .map(|(n, i)| (n, i.placement))
        .collect();
    assert!(!scene.commit_placements(&before));
    assert!(scene.undo());
    assert!(scene.item(a).is_none());
}

#[test]
fn adding_after_undo_drops_the_redo_list() {
    let mut scene = StoryScene::new();
    let a = scene.add(sticker(100.0, 100.0));
    scene.undo();
    scene.add(sticker(300.0, 300.0));
    assert!(!scene.can_redo());
    assert!(scene.item(a).is_none());
}

#[test]
fn delete_is_not_undone() {
    let mut scene = StoryScene::new();
    let a = scene.add(sticker(100.0, 100.0));
    let b = scene.add(sticker(200.0, 200.0));
    scene.remove(b);
    assert!(scene.item(b).is_none());
    assert!(scene.undo());
    // As in tdesktop, the delete is not in the log: undo takes back the
    // newest entry still applied, `a`'s add, and `b` never comes back.
    assert!(scene.item(a).is_none());
    assert!(scene.redo());
    assert!(scene.item(a).is_some());
    assert!(scene.item(b).is_none());
}

#[test]
fn z_swap_trades_with_the_nearest_and_undoes() {
    let mut scene = StoryScene::new();
    let a = scene.add(sticker(100.0, 100.0));
    let b = scene.add(sticker(200.0, 200.0));
    let c = scene.add(sticker(300.0, 300.0));
    assert!(scene.swap_z(a, true));
    let order: Vec<EntryNumber> = scene.items().into_iter().map(|(n, _)| n).collect();
    assert_eq!(order, vec![b, a, c]);
    assert!(!scene.swap_z(c, true));
    scene.undo();
    let order: Vec<EntryNumber> = scene.items().into_iter().map(|(n, _)| n).collect();
    assert_eq!(order, vec![a, b, c]);
}

#[test]
fn background_video_stays_under_everything() {
    let mut scene = StoryScene::new();
    let s = scene.add(sticker(100.0, 100.0));
    let video = scene.add(Item {
        placement: Placement::centered(540.0, 960.0, 1080.0, 16.0 / 9.0, 0.0),
        kind: ItemKind::Video(VideoItem {
            file: SceneFile("/tmp/v.mp4".into()),
            duration_ms: 9000,
            round: false,
            background: true,
            locked: true,
            has_audio: true,
            from_ms: 0,
            till_ms: 9000,
            volume: 1.0,
        }),
    });
    scene.raise_to_top(video);
    let order: Vec<EntryNumber> = scene.items().into_iter().map(|(n, _)| n).collect();
    assert_eq!(order, vec![video, s]);
    assert!(scene.duplicate(video).is_none());
    assert!(scene.is_animated());
}

#[test]
fn duplicate_offsets_by_a_third() {
    let mut scene = StoryScene::new();
    let a = scene.add(sticker(100.0, 100.0));
    let copy = scene.duplicate(a);
    let placed = copy
        .and_then(|c| scene.item(c))
        .map(|i| (i.placement.x, i.placement.y));
    assert_eq!(placed, Some((166.0, 166.0)));
}

#[test]
fn erase_swaps_stroke_pixels_and_undoes() {
    let mut scene = StoryScene::new();
    let stroke = scene.add(line("a.png"));
    let Some(ItemKind::Line(before)) = scene.item(stroke).map(|i| i.kind.clone()) else {
        panic!("the stroke was just added");
    };
    let mut after = before.clone();
    after.file = SceneFile("b.png".into());
    scene.erase(vec![EraseChange {
        item: stroke,
        before: before.clone(),
        after,
    }]);
    let file = |scene: &StoryScene| match scene.item(stroke).map(|i| &i.kind) {
        Some(ItemKind::Line(line)) => line.file.0.clone(),
        _ => String::new(),
    };
    assert_eq!(file(&scene), "b.png");
    scene.undo();
    assert_eq!(file(&scene), "a.png");
}

#[test]
fn hit_test_follows_rotation() {
    let mut p = Placement::centered(500.0, 500.0, 400.0, 0.25, 0.0);
    assert!(geometry::contains(&p, 680.0, 500.0, 0.0));
    assert!(!geometry::contains(&p, 500.0, 680.0, 0.0));
    p.rotation = 90.0;
    assert!(!geometry::contains(&p, 680.0, 500.0, 0.0));
    assert!(geometry::contains(&p, 500.0, 680.0, 0.0));
}

#[test]
fn handle_drag_resizes_and_turns() {
    let p = Placement::centered(500.0, 500.0, 200.0, 1.0, 0.0);
    assert_eq!(
        geometry::handle_at(&p, 600.0, 500.0, 10.0),
        Some(Handle::Right)
    );
    let turned = geometry::drag_handle(
        &p,
        Handle::Right,
        500.0,
        700.0,
        HandleDrag::ResizeRotate,
        1.0,
    );
    assert!((turned.rotation - 90.0).abs() < 1e-9);
    assert!((turned.width - 400.0).abs() < 1e-9);
    let snapped = geometry::drag_handle(
        &p,
        Handle::Left,
        410.0,
        470.0,
        HandleDrag::RotateSnapped,
        1.0,
    );
    assert!((snapped.rotation - 0.0).abs() < 1e-9 || (snapped.rotation - 45.0).abs() < 1e-9);
    assert_eq!(snapped.width, 200.0);
    let tiny = geometry::drag_handle(
        &p,
        Handle::Right,
        501.0,
        500.0,
        HandleDrag::ResizeRotate,
        1.0,
    );
    assert_eq!(tiny.width, 96.0);
}

#[test]
fn snap_prefers_the_centre_line() {
    let p = Placement::centered(545.0, 300.0, 200.0, 1.0, 0.0);
    let (snapped, guides) = geometry::snap(&p, 12.0);
    assert_eq!(snapped.x, 540.0);
    assert_eq!(guides, vec![Guide::Vertical(540.0)]);
    let (left, _) = geometry::snap(&Placement::centered(105.0, 300.0, 200.0, 1.0, 0.0), 12.0);
    assert_eq!(left.x, 100.0);
}

#[test]
fn media_pan_keeps_the_centre_on_the_canvas() {
    let fitted = geometry::fitted_media_rect(4000.0, 3000.0);
    assert_eq!(fitted.w, 1080.0);
    let far = geometry::pan_media(fitted, 5000.0, 0.0);
    assert_eq!(far.x + far.w / 2.0, CANVAS_WIDTH);
    let zoomed = geometry::zoom_media(fitted, fitted, 100.0, 540.0, 960.0);
    assert_eq!(zoomed.w, fitted.w * geometry::MEDIA_ZOOM_MAX);
}

#[test]
fn areas_go_out_in_tdesktop_order_with_percent_positions() {
    let mut scene = StoryScene::new();
    scene.add(Item {
        placement: Placement::centered(540.0, 480.0, 540.0, 0.2, 0.0),
        kind: ItemKind::Location(LocationItem {
            lat: 32.0,
            lon: 34.8,
            title: "Tel Aviv".into(),
            address: String::new(),
            country_iso2: "IL".into(),
            city: "Tel Aviv".into(),
            style: PillStyle::SemiTransparent,
        }),
    });
    scene.add(Item {
        placement: Placement::centered(270.0, 960.0, 216.0, 1.0, 0.0),
        kind: ItemKind::Reaction(ReactionItem {
            reaction: ReactionId::Emoji("❤".into()),
            dark: true,
        }),
    });
    scene.add(sticker(100.0, 100.0));
    let areas = areas::collect(&scene);
    let list = areas["areas"].as_array().cloned().unwrap_or_default();
    assert_eq!(list.len(), 2);
    assert_eq!(
        list[0]["type"]["@type"],
        "inputStoryAreaTypeSuggestedReaction"
    );
    assert_eq!(list[0]["type"]["is_dark"], true);
    assert_eq!(list[0]["position"]["x_percentage"], 25.0);
    assert_eq!(list[1]["type"]["@type"], "inputStoryAreaTypeLocation");
    assert_eq!(list[1]["type"]["address"]["country_code"], "IL");
    assert_eq!(list[1]["position"]["width_percentage"], 50.0);
    // 0.2 x 108 px tall / 1080 px wide = 2 %.
    let radius = list[1]["position"]["corner_radius_percentage"]
        .as_f64()
        .unwrap_or(0.0);
    assert!((radius - 2.0).abs() < 1e-9);
}

#[test]
fn draft_round_trips_in_tdesktop_shape() {
    let mut scene = StoryScene::new();
    scene.edits.rotate();
    scene.edits.enhance = 35;
    scene.edits.video = Some(crate::story_video::VideoTrim {
        from_ms: 1_500,
        till_ms: 9_000,
        volume: 0.25,
    });
    scene.background = Background {
        top: Rgba::rgb(10, 20, 30),
        bottom: Rgba::rgb(40, 50, 60),
    };
    let t = scene.add(text("Hello\nworld 🎉"));
    scene.add(line("/drafts/a.png"));
    scene.add(sticker(10.0, 10.0));
    scene.add(Item {
        placement: Placement::centered(500.0, 500.0, 300.0, 0.3, 0.0),
        kind: ItemKind::Weather(WeatherItem {
            emoji: "☀️".into(),
            celsius: 24.5,
            color: Rgba::BLACK.with_alpha(76),
            fahrenheit: true,
        }),
    });
    let (blob, files) = scene.to_draft();
    assert_eq!(blob["v"], 1);
    assert_eq!(files, vec!["/drafts/a.png".to_owned()]);
    let first = &blob["scene"][0];
    assert_eq!(first["kind"], "sticker");
    assert_eq!(first["setId"], "11");
    assert_eq!(blob["scene"][1]["kind"], "text");
    assert_eq!(blob["scene"][1]["color"], "#ffea2739");
    assert_eq!(blob["scene"][1]["style"], 0);
    assert_eq!(blob["scene"][1]["typeface"], 2);
    assert_eq!(blob["scene"][1]["align"], 1);
    assert_eq!(blob["scene"][2]["kind"], "line");
    assert_eq!(blob["scene"][2]["file"], "0");
    assert_eq!(blob["edits"]["angle"], 90);
    assert_eq!(blob["edits"]["enhance"], 35);
    assert_eq!(blob["edits"]["till"], 9_000);

    let moved = vec!["/copies/a.png".to_owned()];
    let back = StoryScene::from_draft(&blob, &moved).unwrap_or_default();
    assert_eq!(back.edits, scene.edits);
    assert_eq!(back.background, scene.background);
    let kinds: Vec<&str> = back
        .items()
        .into_iter()
        .map(|(_, item)| match &item.kind {
            ItemKind::Text(_) => "text",
            ItemKind::Line(line) if line.file.0 == "/copies/a.png" => "line",
            ItemKind::Sticker(_) => "sticker",
            ItemKind::Weather(_) => "weather",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, vec!["text", "line", "sticker", "weather"]);
    let restored_text = back
        .items()
        .into_iter()
        .find_map(|(_, item)| match &item.kind {
            ItemKind::Text(text) => Some(text.clone()),
            _ => None,
        });
    assert_eq!(
        restored_text.map(|t| t.text),
        Some("Hello\nworld 🎉".into())
    );
    // New items still land on top of restored ones.
    let mut back = back;
    let added = back.add(sticker(1.0, 1.0));
    assert_eq!(back.items().last().map(|(n, _)| *n), Some(added));
    let _ = t;
}

#[test]
fn draft_of_a_newer_version_is_refused() {
    assert!(StoryScene::from_draft(&json!({"v": 99, "scene": []}), &[]).is_none());
    assert!(StoryScene::from_draft(&json!({"scene": [{"kind": "mystery"}]}), &[]).is_some());
}
