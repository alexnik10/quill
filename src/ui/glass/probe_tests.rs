//! The system is read again when a window becomes active (issue #1748).

use super::{Answer, SystemGlass, ask, helper_reading, registry_reading, start_with};
use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, px, size};
use quill::glass::{GlassCoverage, GlassLook, Material, SolidReason};
use quill::glass_tuning::GlassTuning;
use std::sync::{Arc, Mutex};

const OFF: SystemGlass = SystemGlass {
    reduce_transparency: false,
    increase_contrast: false,
};
const REDUCE: SystemGlass = SystemGlass {
    reduce_transparency: true,
    increase_contrast: false,
};
const PAUSED: GlassLook = GlassLook::Solid(SolidReason::ReduceTransparency);
const CONTRAST: GlassLook = GlassLook::Solid(SolidReason::HighContrast);

/// What the fake system says, and how often it was asked.
struct Fake {
    says: Answer,
    reads: usize,
}

fn answer(reduce_transparency: Option<bool>, increase_contrast: Option<bool>) -> Answer {
    Answer {
        reduce_transparency,
        increase_contrast,
    }
}

struct Nothing;

impl gpui_kit::Render for Nothing {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::Empty
    }
}

/// The probe over a system the test sets, with glass chosen and one window.
fn probe(
    cx: &mut TestAppContext,
    overridden: SystemGlass,
) -> (Arc<Mutex<Fake>>, VisualTestContext) {
    quill::power_saving::isolate_for_tests();
    cx.update(gpui_kit::init);
    let system = Arc::new(Mutex::new(Fake {
        says: answer(Some(false), Some(false)),
        reads: 0,
    }));
    let read = system.clone();
    cx.update(|cx| {
        start_with(
            overridden,
            Arc::new(move || {
                let mut fake = read.lock().expect("the fake system");
                fake.reads += 1;
                fake.says
            }),
            cx,
        );
        crate::ui::glass::set_choice(
            Material::Glass,
            GlassCoverage::default(),
            GlassTuning::default(),
            false,
            cx,
        );
    });
    let handle = cx.open_window(size(px(200.), px(200.)), |window, cx| {
        Root::new(cx.new(|_| Nothing), window, cx)
    });
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    come_back(&mut vcx);
    (system, vcx)
}

/// Leave for another app and come back.
fn come_back(vcx: &mut VisualTestContext) {
    vcx.deactivate_window();
    vcx.update(|window, _| window.activate_window());
    vcx.run_until_parked();
}

fn look(vcx: &mut VisualTestContext) -> GlassLook {
    vcx.update(|_, cx| crate::ui::glass::look(cx))
}

fn say(system: &Arc<Mutex<Fake>>, says: Answer) {
    system.lock().expect("the fake system").says = says;
}

fn reads(system: &Arc<Mutex<Fake>>) -> usize {
    system.lock().expect("the fake system").reads
}

#[gpui_kit::test]
fn coming_back_follows_the_changed_setting_both_ways(cx: &mut TestAppContext) {
    let (system, mut vcx) = probe(cx, OFF);
    assert!(look(&mut vcx).is_glass());

    say(&system, answer(Some(true), Some(false)));
    vcx.run_until_parked();
    assert!(look(&mut vcx).is_glass(), "no polling");
    come_back(&mut vcx);
    assert_eq!(look(&mut vcx), PAUSED);

    say(&system, answer(Some(false), Some(false)));
    come_back(&mut vcx);
    assert!(look(&mut vcx).is_glass());
}

#[gpui_kit::test]
fn a_failed_read_keeps_the_answer_in_force(cx: &mut TestAppContext) {
    let (system, mut vcx) = probe(cx, OFF);
    say(&system, answer(Some(true), Some(true)));
    come_back(&mut vcx);
    assert_eq!(look(&mut vcx), PAUSED);

    say(&system, answer(None, None));
    come_back(&mut vcx);
    assert_eq!(look(&mut vcx), PAUSED);

    // Each setting on its own: one failing does not hold the other.
    say(&system, answer(Some(false), None));
    come_back(&mut vcx);
    assert_eq!(look(&mut vcx), CONTRAST);
    say(&system, answer(None, Some(false)));
    come_back(&mut vcx);
    assert!(look(&mut vcx).is_glass());
}

#[test]
fn a_missing_setting_is_off_and_a_failed_read_is_no_answer() {
    let missing = ["could not find key", "does not exist"];
    let said = |ran| helper_reading(ran, "1", &missing);
    assert_eq!(said(Some((true, "1\n", ""))), Some(true));
    assert_eq!(said(Some((true, "0\n", ""))), Some(false));
    let never_set = "The domain/default pair of (com.apple.universalaccess, x) does not exist";
    assert_eq!(said(Some((false, "", never_set))), Some(false));
    // macOS 27.3, as printed.
    let never_set = "Error: Could not find key 'quillNoSuchKey' in domain \
                     'com.apple.universalaccess'.\n";
    assert_eq!(said(Some((false, "", never_set))), Some(false));
    let no_domain = "Error: Domain 'com.example.quillnosuchdomain' not found.\n";
    assert_eq!(said(Some((false, "", no_domain))), Some(false));
    // "not found" alone says nothing about the setting.
    let other = "Error: preferences service not found.\n";
    assert_eq!(said(Some((false, "", other))), None);
    assert_eq!(said(Some((false, "", "Could not connect"))), None);
    let no_schema = "No such schema \u{201c}org.gnome.desktop.a11y.interface\u{201d}\n";
    assert_eq!(
        helper_reading(Some((false, "", no_schema)), "true", &["no such schema"]),
        Some(false)
    );
    // It could not start, or ran out of time.
    assert_eq!(said(None), None);

    let on = |value: u32| Some(value == 0);
    assert_eq!(registry_reading(Ok(Some(0)), on), Some(true));
    assert_eq!(registry_reading(Ok(None), on), Some(false));
    let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    assert_eq!(registry_reading(Err(denied), on), None);
}

#[gpui_kit::test]
fn activations_during_a_read_lead_to_one_more_that_counts(cx: &mut TestAppContext) {
    let (system, mut vcx) = probe(cx, OFF);
    let before = reads(&system);
    // The setting changes while the first of these is under way.
    vcx.update(|_, cx| {
        ask(cx);
        say(&system, answer(Some(true), Some(false)));
        ask(cx);
        ask(cx);
        ask(cx);
    });
    vcx.run_until_parked();
    assert_eq!(reads(&system), before + 2);
    assert_eq!(look(&mut vcx), PAUSED);

    // And the probe is free for the next one.
    come_back(&mut vcx);
    assert_eq!(reads(&system), before + 3);
}

#[gpui_kit::test]
fn an_override_wins_over_the_system(cx: &mut TestAppContext) {
    let (system, mut vcx) = probe(cx, REDUCE);
    assert_eq!(look(&mut vcx), PAUSED);
    come_back(&mut vcx);
    assert_eq!(look(&mut vcx), PAUSED);
    assert_eq!(reads(&system), 0);
}
