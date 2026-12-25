use super::{
    Borders, DELTA_X, DELTA_Y, DeviceRect, HIDE_ALL_HEIGHT, MIN_HEIGHT, NativeService,
    NotifyPlatform, NotifyQueue, Rect, ScreenCorner, WIDTH, clamp_count, device_rect,
    display_checksum, display_label, ease_in_circ, frame_rect, hide_all_wanted, native_support,
    native_switch_shown, scaled_bounds, stack_shifts, use_custom, window_origin,
};

const SCREEN: Rect = Rect {
    x: 0.0,
    y: 25.0,
    width: 1440.0,
    height: 875.0,
};

#[test]
fn platforms_pick_the_backend_like_tdesktop() {
    let full = NativeService::Present { full: true };
    let mac = native_support(NotifyPlatform::MacOS, full, false);
    assert!(!use_custom(None, mac, full) && !use_custom(Some(false), mac, full));
    assert!(!native_switch_shown(mac));
    let windows = native_support(NotifyPlatform::Windows, full, false);
    assert!(
        use_custom(None, windows, full),
        "custom by default on Windows"
    );
    assert!(!use_custom(Some(true), windows, full));
    assert!(native_switch_shown(windows));
    let gnome = NativeService::Present { full: false };
    let x11 = native_support(NotifyPlatform::X11, gnome, false);
    assert!(use_custom(None, x11, gnome));
    let plasma = native_support(NotifyPlatform::X11, full, false);
    assert!(!use_custom(None, plasma, full));
    assert!(use_custom(Some(false), plasma, full));
    let missing = native_support(NotifyPlatform::X11, NativeService::Missing, false);
    assert!(use_custom(Some(true), missing, NativeService::Missing));
    assert!(!native_switch_shown(missing));
    let probing = native_support(NotifyPlatform::X11, NativeService::Unknown, false);
    assert!(!use_custom(None, probing, NativeService::Unknown));
    let wayland = native_support(NotifyPlatform::Wayland, gnome, true);
    assert!(!use_custom(Some(false), wayland, gnome), "never on Wayland");
}

#[test]
fn forcing_lifts_the_macos_enforcement() {
    let full = NativeService::Present { full: true };
    let mac = native_support(NotifyPlatform::MacOS, full, true);
    assert!(native_switch_shown(mac));
    assert!(use_custom(Some(false), mac, full));
    assert!(!use_custom(None, mac, full));
}

#[test]
fn windows_stack_from_the_chosen_corner() {
    let heights = [80.0, 125.0, 80.0];
    let (shifts, hide_all) = stack_shifts(&heights);
    assert_eq!(
        shifts,
        vec![3.0 * DELTA_Y + 205.0, 2.0 * DELTA_Y + 80.0, DELTA_Y]
    );
    assert_eq!(hide_all, 4.0 * DELTA_Y + 285.0);
    let right = SCREEN.x + SCREEN.width - WIDTH - DELTA_X;
    assert_eq!(
        window_origin(SCREEN, ScreenCorner::BottomRight, DELTA_Y, 80.0),
        (right, 25.0 + 875.0 - DELTA_Y - 80.0)
    );
    assert_eq!(
        window_origin(SCREEN, ScreenCorner::TopLeft, DELTA_Y, 80.0),
        (DELTA_X, 25.0 + DELTA_Y)
    );
    assert_eq!(
        window_origin(SCREEN, ScreenCorner::TopRight, 40.0, 80.0),
        (right, 65.0)
    );
}

#[test]
fn hide_all_and_count_rules() {
    assert!(!hide_all_wanted(1, 0));
    assert!(hide_all_wanted(2, 0));
    assert!(hide_all_wanted(1, 1));
    assert_eq!(clamp_count(0), 1);
    assert_eq!(clamp_count(3), 3);
    assert_eq!(clamp_count(9), 5);
}

#[test]
fn the_queue_releases_oldest_first_and_drops_a_read_chat() {
    let mut queue = NotifyQueue::default();
    queue.push(1, "a");
    queue.push(2, "b");
    queue.push(1, "c");
    queue.push(3, "d");
    queue.remove_key(&1);
    assert_eq!(queue.len(), 2);
    assert_eq!(queue.take(1), vec![(2, "b")]);
    assert_eq!(queue.take(5), vec![(3, "d")]);
    assert!(queue.is_empty());
    assert!(queue.take(2).is_empty());
}

#[test]
fn an_entry_that_could_not_open_goes_back_to_the_head() {
    let mut queue = NotifyQueue::default();
    queue.push(1, "a");
    queue.push(2, "b");
    queue.push(3, "c");
    let mut taken = queue.take(2);
    assert_eq!(taken, vec![(1, "a"), (2, "b")]);
    // The first did not open: it and the rest wait, in order, ahead of
    // what came meanwhile.
    queue.push(4, "d");
    while let Some((key, item)) = taken.pop() {
        queue.push_front(key, item);
    }
    assert_eq!(queue.take(9), vec![(1, "a"), (2, "b"), (3, "c"), (4, "d")]);
}

#[test]
fn helpers() {
    assert_eq!(ease_in_circ(0.0), 0.0);
    assert!((ease_in_circ(1.0) - 1.0).abs() < f32::EPSILON);
    assert!(ease_in_circ(0.5) < 0.5);
    assert_ne!(display_checksum(""), 0);
    assert_ne!(display_checksum("a"), display_checksum("b"));
    assert_eq!(display_label(1920.0, 1080.0), "Display (1920\u{00D7}1080)");
}

/// Issue #1734: a 3840×2160 monitor at 200% with the taskbar at the bottom,
/// and the interface scale at 110%.
const REPORTED: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 3840.0,
    height: 2064.0,
};

fn assert_inside(work: Rect, rect: DeviceRect, case: &str) {
    let inside = rect.x as f32 >= work.x
        && rect.y as f32 >= work.y
        && (rect.x + rect.width) as f32 <= work.x + work.width
        && (rect.y + rect.height) as f32 <= work.y + work.height;
    assert!(inside, "{case}: {rect:?} is outside {work:?}");
}

#[test]
fn the_reported_stacks_stay_on_the_screen() {
    let (shifts, _) = stack_shifts(&[MIN_HEIGHT; 5]);
    for corner in ScreenCorner::ALL {
        for &shift in &shifts {
            let rect = device_rect(REPORTED, 2.0, 1.1, corner, shift, MIN_HEIGHT);
            assert_inside(REPORTED, rect, &format!("{corner:?} at {shift}"));
        }
    }
}

fn visible(window: DeviceRect, borders: Borders) -> DeviceRect {
    DeviceRect {
        x: window.x + borders.left,
        y: window.y + borders.top,
        width: window.width - borders.left - borders.right,
        height: window.height - borders.top - borders.bottom,
    }
}

/// Every window of a full stack of five, one of them grown for a reply,
/// and the "Hide all" button: the visible part of each window rectangle
/// Windows gets.
fn stack_on(work: Rect, scale: f32, zoom: f32, corner: ScreenCorner) -> Vec<DeviceRect> {
    let heights = [MIN_HEIGHT, MIN_HEIGHT, 125.0, MIN_HEIGHT, MIN_HEIGHT];
    let (shifts, hide_all) = stack_shifts(&heights);
    let border = (7.0 * scale).round() as i32;
    let borders = Borders {
        left: border,
        top: 0,
        right: border,
        bottom: border,
    };
    shifts
        .into_iter()
        .zip(heights)
        .chain([(hide_all, HIDE_ALL_HEIGHT)])
        .map(|(shift, height)| {
            let content = device_rect(work, scale, zoom, corner, shift, height);
            visible(frame_rect(content, borders, work), borders)
        })
        .collect()
}

#[test]
fn every_window_stays_inside_every_monitor() {
    let monitor = |x, y, width, height| Rect {
        x,
        y,
        width,
        height,
    };
    // Main monitors and second ones left of and above the main one.
    let cases = [
        (monitor(0.0, 0.0, 1920.0, 1032.0), 1.0),
        (monitor(0.0, 0.0, 1920.0, 1020.0), 1.25),
        (monitor(0.0, 0.0, 2560.0, 1368.0), 1.5),
        (REPORTED, 2.0),
        (monitor(0.0, 0.0, 3840.0, 2040.0), 2.5),
        (monitor(-1920.0, -200.0, 1920.0, 1032.0), 1.0),
        (monitor(-2560.0, 0.0, 2560.0, 1380.0), 1.25),
        (monitor(1920.0, -1440.0, 2560.0, 1368.0), 1.5),
        (monitor(-3840.0, -1080.0, 3840.0, 2064.0), 2.0),
        (monitor(-3840.0, 600.0, 3840.0, 2040.0), 2.5),
    ];
    for (work, scale) in cases {
        for zoom in [0.75, 1.0, 1.1] {
            for corner in ScreenCorner::ALL {
                for rect in stack_on(work, scale, zoom, corner) {
                    assert_inside(work, rect, &format!("{scale} {zoom} {corner:?}"));
                }
            }
        }
    }
}

#[test]
fn a_stack_taller_than_the_screen_stays_inside_it() {
    let work = Rect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1032.0,
    };
    for corner in ScreenCorner::ALL {
        for rect in stack_on(work, 2.5, 3.0, corner) {
            // Three times 320 points is wider than this screen.
            assert!(rect.y >= 0 && rect.y + rect.height <= 1032, "{rect:?}");
            assert_eq!(
                rect.x, 0,
                "a window wider than the screen starts at its edge"
            );
        }
    }
}

#[test]
fn a_window_keeps_its_gap_to_the_corner_it_grows_from() {
    let place = |corner| device_rect(REPORTED, 2.0, 1.1, corner, DELTA_Y, MIN_HEIGHT);
    // 2.2 device pixels to the point: 320 × 80 is 704 × 176, the gaps 13
    // and 15.
    let left = DeviceRect {
        x: 13,
        y: 15,
        width: 704,
        height: 176,
    };
    assert_eq!(place(ScreenCorner::TopLeft), left);
    assert_eq!(
        place(ScreenCorner::BottomRight),
        DeviceRect {
            x: 3840 - 704 - 13,
            y: 2064 - 176 - 15,
            ..left
        }
    );
}

/// macOS and X11 lay the stack out in the display's logical pixels.
#[test]
fn every_window_stays_inside_the_screen_at_every_interface_scale() {
    let screen = |x, y, width, height| Rect {
        x,
        y,
        width,
        height,
    };
    // A MacBook under its menu bar, the same with the Dock on the left, an
    // X screen, and a second Mac display's area (relative to that display).
    let screens = [
        screen(0.0, 25.0, 1440.0, 875.0),
        screen(80.0, 25.0, 1360.0, 875.0),
        screen(0.0, 0.0, 1920.0, 1080.0),
        screen(0.0, 0.0, 2560.0, 1415.0),
    ];
    let heights = [MIN_HEIGHT, MIN_HEIGHT, 125.0, MIN_HEIGHT, MIN_HEIGHT];
    let (shifts, hide_all) = stack_shifts(&heights);
    for area in screens {
        for zoom in [0.75, 0.9, 1.0, 1.1, 1.5, 2.0, 3.0] {
            for corner in ScreenCorner::ALL {
                let windows = shifts
                    .iter()
                    .copied()
                    .zip(heights)
                    .chain([(hide_all, HIDE_ALL_HEIGHT)]);
                for (shift, height) in windows {
                    let at = scaled_bounds(area, zoom, corner, shift, height);
                    let case = format!("{area:?} {zoom} {corner:?} {shift}: {at:?}");
                    assert!(at.x >= area.x && at.y >= area.y, "{case}");
                    assert!(at.x + at.width <= area.x + area.width + 0.01, "{case}");
                    assert!(at.y + at.height <= area.y + area.height + 0.01, "{case}");
                    assert_eq!((at.width, at.height), (WIDTH * zoom, height * zoom));
                }
            }
        }
    }
}

/// The spacing rules are the same at every scale: 6 points to the side, 7
/// to the edge and between windows. At 100% nothing moves.
#[test]
fn the_gaps_grow_with_the_interface_scale() {
    for zoom in [0.75, 1.0, 1.1, 1.5, 2.0] {
        for corner in ScreenCorner::ALL {
            let at = |shift| scaled_bounds(SCREEN, zoom, corner, shift, MIN_HEIGHT);
            let near = at(DELTA_Y);
            let next = at(2.0 * DELTA_Y + MIN_HEIGHT);
            let side = if corner.is_left() {
                near.x - SCREEN.x
            } else {
                SCREEN.x + SCREEN.width - near.x - near.width
            };
            let (edge, pitch) = if corner.is_top() {
                (near.y - SCREEN.y, next.y - near.y)
            } else {
                (
                    SCREEN.y + SCREEN.height - near.y - near.height,
                    near.y - next.y,
                )
            };
            for (got, points) in [(side, DELTA_X), (edge, DELTA_Y), (pitch, 87.0)] {
                assert!(
                    (got - points * zoom).abs() < 0.01,
                    "{corner:?} {zoom}: {got}"
                );
            }
            if zoom == 1.0 {
                let (x, y) = window_origin(SCREEN, corner, DELTA_Y, MIN_HEIGHT);
                assert_eq!((near.x, near.y), (x, y));
            }
        }
    }
}

/// Telegram Desktop's 6 points to either side of the screen, though the
/// invisible border is wider than that.
#[test]
fn the_visible_gap_to_the_side_is_the_same_on_both_sides() {
    let borders = Borders {
        left: 14,
        top: 0,
        right: 14,
        bottom: 14,
    };
    for zoom in [1.0, 1.1] {
        for corner in ScreenCorner::ALL {
            let content = device_rect(REPORTED, 2.0, zoom, corner, DELTA_Y, MIN_HEIGHT);
            let window = frame_rect(content, borders, REPORTED);
            let at = visible(window, borders);
            assert_eq!(at, content, "the borders move nothing visible");
            let gap = if corner.is_left() {
                at.x
            } else {
                3840 - at.x - at.width
            };
            assert_eq!(gap, (6.0 * 2.0 * zoom).round() as i32, "{corner:?} {zoom}");
        }
    }
}
