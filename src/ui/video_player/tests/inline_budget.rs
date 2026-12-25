//! macOS: inline clips on the system's player cost the decoded-memory budget
//! nothing, and those Quill's decoder takes over stay within it.

use super::{Script, calls, queue_backend};
use crate::ui::inline_players::{INLINE_DECODE_BUDGET, InlineVideos, Panel, RELEASE_AFTER};
use crate::ui::inline_video::InlineTile;
use crate::ui::message_media::MediaFrameKind;
use gpui_kit::{TestAppContext, px};
use std::cell::RefCell;
use std::rc::Rc;

type Key = (i64, i64);

const H264: Key = (11, 1);
const LATER_H264: Key = (11, 2);
/// Two more AV1 clips than fit the budget.
fn av1(chat: i64) -> Vec<Key> {
    let (_, fit) = cost();
    (0..fit + 2).map(|n| (chat, 100 + n as i64)).collect()
}

fn tile() -> InlineTile {
    InlineTile::media(MediaFrameKind::Gif, 1920, 1080, 0)
}

/// What one of these clips counts when Quill decodes it, and how many fit.
fn cost() -> (usize, usize) {
    let each = tile().decode_bytes(tile().decode_edge(0.0), 3);
    (each, INLINE_DECODE_BUDGET / each)
}

/// A script for the next clip opened: the system plays it, or
/// (`taken_over`) Quill's decoder does.
fn next_clip(taken_over: bool) -> Rc<RefCell<Script>> {
    let script = Rc::new(RefCell::new(Script {
        ready: true,
        picture: true,
        fell_back: taken_over,
        ..Script::default()
    }));
    queue_backend(&script);
    script
}

/// A history pass with `rows` rendered, `painted` of them in view.
fn history_pass(cx: &mut TestAppContext, videos: &Rc<InlineVideos>, rows: &[Key], painted: &[Key]) {
    cx.update(|cx| {
        videos.begin_render(None, None, px(800.), cx);
        for &key in rows {
            videos.frame(None, key, tile(), None, || Some("clip.mp4".into()), cx);
        }
        for key in painted {
            if let Some(player) = videos.player(*key) {
                player.note_shown();
            }
        }
    });
    cx.run_until_parked();
}

fn asleep(videos: &InlineVideos, keys: &[Key]) -> Vec<Key> {
    keys.iter()
        .copied()
        .filter(|key| videos.is_asleep(*key))
        .collect()
}

#[gpui_kit::test]
fn av1_clips_stay_within_the_budget_and_h264_never_waits_for_it(cx: &mut TestAppContext) {
    let videos = Rc::new(InlineVideos::default());
    let (each, fit) = cost();
    let clips = av1(11);
    assert!(fit >= 1, "{fit}");
    let h264 = next_clip(false);
    let scripts: Vec<_> = clips.iter().map(|_| next_clip(true)).collect();
    let mut rows = vec![H264];
    rows.extend(&clips);

    // All open in one pass, before anyone knows which the system can't play.
    history_pass(cx, &videos, &rows, &rows);
    assert_eq!(videos.held(), each * fit);
    let over: Vec<Key> = clips.iter().copied().skip(fit).collect();
    assert_eq!(asleep(&videos, &rows), over);
    assert!(scripts.iter().skip(fit).all(|s| s.borrow().dropped));
    assert!(!h264.borrow().dropped);
    assert!(
        calls(&h264).contains(&"size 1920x1080".to_string()),
        "the message's size goes to the player"
    );

    // A new H.264 clip starts with the budget full.
    let later = next_clip(false);
    rows.push(LATER_H264);
    history_pass(cx, &videos, &rows, &rows);
    assert!(videos.player(LATER_H264).is_some() && !videos.is_asleep(LATER_H264));
    assert!(!later.borrow().dropped);

    // One scrolled away for long sleeps, and wakes with the budget full.
    let painted: Vec<Key> = rows.iter().copied().filter(|&key| key != H264).collect();
    history_pass(cx, &videos, &rows, &painted);
    cx.executor().advance_clock(RELEASE_AFTER);
    cx.run_until_parked();
    assert!(videos.is_asleep(H264));
    let woken = next_clip(false);
    history_pass(cx, &videos, &rows, &rows);
    assert!(!videos.is_asleep(H264));
    assert!(!calls(&woken).is_empty(), "a new player");

    // An AV1 clip left out asks with its real size: still no room.
    let waiting = next_clip(true);
    history_pass(cx, &videos, &rows, &rows);
    assert_eq!(asleep(&videos, &rows), over);
    assert!(calls(&waiting).is_empty(), "no player was opened for it");

    // One that played leaves: one of those left out takes its place.
    let gone = clips.first().copied();
    rows.retain(|&key| Some(key) != gone);
    history_pass(cx, &videos, &rows, &rows);
    history_pass(cx, &videos, &rows, &rows);
    history_pass(cx, &videos, &rows, &rows);
    assert_eq!(videos.held(), each * fit);
    assert_eq!(asleep(&videos, &rows).len() + 1, over.len());
    assert!(!calls(&waiting).is_empty());
}

/// The GIF panel has no off-screen sweep: its renders count and wake.
#[gpui_kit::test]
fn the_gif_panels_av1_clips_are_counted(cx: &mut TestAppContext) {
    let videos = Rc::new(InlineVideos::default());
    let (each, fit) = cost();
    let mut cells = av1(Panel::Gifs.chat());
    let scripts: Vec<_> = cells.iter().map(|_| next_clip(true)).collect();
    let render = |cx: &mut TestAppContext, cells: &[Key]| {
        cx.update(|cx| {
            videos.begin_panel_render(None, Panel::Gifs);
            for &key in cells {
                videos.frame(None, key, tile(), None, || Some("clip.mp4".into()), cx);
            }
        });
        cx.run_until_parked();
    };
    render(cx, &cells);
    render(cx, &cells);
    assert_eq!(videos.held(), each * fit);
    let over: Vec<Key> = cells.iter().copied().skip(fit).collect();
    assert_eq!(asleep(&videos, &cells), over);
    assert!(scripts.iter().skip(fit).all(|s| s.borrow().dropped));

    let woken = next_clip(true);
    cells.remove(0);
    render(cx, &cells);
    render(cx, &cells);
    render(cx, &cells);
    assert_eq!(videos.held(), each * fit);
    assert_eq!(asleep(&videos, &cells), over.get(1..).unwrap_or_default());
    assert!(!calls(&woken).is_empty());
}
