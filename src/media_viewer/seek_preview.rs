//! Pure geometry, timestamp bucketing, and edge clamping for the media
//! viewer's live video seek preview thumbnail.
//!
//! Kept free of GPUI so every layout, aspect-ratio, bucketing, and clamping
//! rule is tested deterministically under both `--no-default-features` and
//! `wasm32`.
#![deny(clippy::indexing_slicing)]

/// Target visual area (px²) used to balance portrait, square, and landscape
/// preview frames so a 16:9 clip (`160 × 90`) and a 1:1 clip (`120 × 120`)
/// carry comparable visual weight.
pub const PREVIEW_TARGET_AREA: f32 = 160.0 * 90.0;
pub const PREVIEW_MAX_WIDTH: f32 = 160.0;
pub const PREVIEW_MAX_HEIGHT: f32 = 140.0;
pub const PREVIEW_MIN_WIDTH: f32 = 64.0;
pub const PREVIEW_MIN_HEIGHT: f32 = 64.0;
/// Viewport margin kept free on all edges when clamping the preview card.
pub const PREVIEW_EDGE_MARGIN: f32 = 8.0;
/// Vertical gap between the `0:05` timestamp pill and the thumbnail frame.
pub const PREVIEW_PILL_GAP: f32 = 6.0;
/// Conservative height estimate of the `0:05` pill for top-edge flip math.
pub const PREVIEW_PILL_ESTIMATE_HEIGHT: f32 = 24.0;

/// Logical size (in points) of the seek preview thumbnail box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewBox {
    pub width: f32,
    pub height: f32,
}

impl PreviewBox {
    /// Pixel target for decoding at `scale` (e.g. `2.0` on Retina), clamped to
    /// safe non-zero even bounds.
    pub fn decode_pixels(self, scale: f32) -> (u32, u32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale.clamp(1.0, 3.0)
        } else {
            2.0
        };
        let to_px = |pts: f32| {
            let scaled = (pts * scale).round().clamp(32.0, 640.0) as u32;
            // Even dimensions keep 4:2:0/swscale scalers happy.
            (scaled + (scaled % 2)).max(32)
        };
        (to_px(self.width), to_px(self.height))
    }
}

/// Vertical side of the scrubber on which the preview column renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewSide {
    /// Default: floating above the scrubber track (`0:05` pill + thumbnail above it).
    Above,
    /// Flipped below the controller when dragged too close to the window's top edge.
    Below,
}

/// Fitted preview box dimensions for a video of natural `(width, height)`
/// after `turns` clockwise quarter turns (`ViewerOrientation::turns`).
///
/// Falls back to 16:9 (`160 × 90`) when natural dimensions are unknown or
/// non-positive.
pub fn fit_preview_box(natural: Option<(i32, i32)>, turns: u8) -> PreviewBox {
    let Some((raw_w, raw_h)) = natural.filter(|(w, h)| *w > 0 && *h > 0) else {
        return PreviewBox {
            width: 160.0,
            height: 90.0,
        };
    };
    let (w, h) = if turns % 2 == 1 {
        (raw_h as f32, raw_w as f32)
    } else {
        (raw_w as f32, raw_h as f32)
    };
    let aspect = w / h;
    if !aspect.is_finite() || aspect <= 0.0 {
        return PreviewBox {
            width: 160.0,
            height: 90.0,
        };
    }

    let mut width = (PREVIEW_TARGET_AREA * aspect).sqrt();
    let mut height = (PREVIEW_TARGET_AREA / aspect).sqrt();

    if width > PREVIEW_MAX_WIDTH {
        let scale = PREVIEW_MAX_WIDTH / width;
        width = PREVIEW_MAX_WIDTH;
        height *= scale;
    }
    if height > PREVIEW_MAX_HEIGHT {
        let scale = PREVIEW_MAX_HEIGHT / height;
        height = PREVIEW_MAX_HEIGHT;
        width *= scale;
    }

    // Clamp extreme panoramas or ultra-tall strips so the card never becomes a
    // thin sliver (rendered with `ObjectFit::Cover`).
    width = width.round().clamp(PREVIEW_MIN_WIDTH, PREVIEW_MAX_WIDTH);
    height = height.round().clamp(PREVIEW_MIN_HEIGHT, PREVIEW_MAX_HEIGHT);
    PreviewBox { width, height }
}

/// Adaptive timestamp bucket size (in milliseconds) for a clip of `duration_secs`.
///
/// Short clips scrub at 4 fps (250 ms), medium clips at 2 fps / 1 fps, and
/// long movies cap at ~600 distinct buckets so cache hit rates stay high.
pub fn bucket_step_ms(duration_secs: f64) -> u64 {
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return 250;
    }
    if duration_secs <= 30.0 {
        250
    } else if duration_secs <= 120.0 {
        500
    } else if duration_secs <= 600.0 {
        1_000
    } else {
        let duration_ms = (duration_secs * 1000.0).round();
        let step = (duration_ms / 600.0).ceil();
        if step.is_finite() && step >= 1_000.0 {
            step as u64
        } else {
            1_000
        }
    }
}

/// Quantize `secs` into a stable millisecond bucket key within `[0, duration_ms]`.
pub fn bucket_ms(secs: f64, duration_secs: f64) -> u64 {
    if !secs.is_finite() || !duration_secs.is_finite() || duration_secs <= 0.0 {
        return 0;
    }
    let clamped = secs.clamp(0.0, duration_secs);
    let step = bucket_step_ms(duration_secs).max(1);
    let raw_ms = (clamped * 1000.0).round().max(0.0) as u64;
    let duration_ms = (duration_secs * 1000.0).round().max(0.0) as u64;
    let quantized = ((raw_ms.saturating_add(step / 2)) / step).saturating_mul(step);
    quantized.min(duration_ms)
}

/// Horizontal clamp bounds (in window coordinates) for the preview column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviewClampBounds {
    /// Left edge of the controller panel in window coordinates.
    pub panel_left: f32,
    /// Width of the controller panel in window coordinates.
    pub panel_width: f32,
    /// Safe area left edge in window coordinates.
    pub safe_left: f32,
    /// Safe area top edge in window coordinates.
    pub safe_top: f32,
    /// Safe area right edge in window coordinates.
    pub safe_right: f32,
}

/// Compute the clamped horizontal center X of the unified preview column
/// **relative to the scrubber track's left edge**.
///
/// Keeps `[center - card_width / 2, center + card_width / 2]` inside both the
/// controller panel horizontal span and the window safe area (minus
/// [`PREVIEW_EDGE_MARGIN`]).
pub fn clamp_preview_center_x(
    fraction: f32,
    track_left: f32,
    track_width: f32,
    card_width: f32,
    bounds: Option<PreviewClampBounds>,
) -> f32 {
    let frac = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let track_w = if track_width.is_finite() && track_width > 0.0 {
        track_width
    } else {
        return 0.0;
    };
    let card_w = if card_width.is_finite() && card_width > 0.0 {
        card_width
    } else {
        0.0
    };
    let half = card_w / 2.0;
    let desired_local = frac * track_w;

    let (min_window_x, max_window_x) = match bounds {
        Some(b)
            if b.panel_left.is_finite()
                && b.panel_width.is_finite()
                && b.panel_width > 0.0
                && b.safe_left.is_finite()
                && b.safe_right.is_finite() =>
        {
            let panel_left = b.panel_left;
            let panel_right = b.panel_left + b.panel_width;
            let safe_left = b.safe_left + PREVIEW_EDGE_MARGIN;
            let safe_right = b.safe_right - PREVIEW_EDGE_MARGIN;
            (panel_left.max(safe_left), panel_right.min(safe_right))
        }
        _ => (track_left, track_left + track_w),
    };

    let min_center = (min_window_x + half) - track_left;
    let max_center = (max_window_x - half) - track_left;
    if min_center > max_center {
        // Container narrower than the card: center inside container.
        ((min_window_x + max_window_x) / 2.0) - track_left
    } else {
        desired_local.clamp(min_center, max_center)
    }
}

/// Decide whether the preview column fits above the scrubber or must flip
/// below the controller (when the controller is dragged near the top edge).
pub fn preview_side(
    track_top: f32,
    thumbnail_height: f32,
    bubble_gap: f32,
    bounds: Option<PreviewClampBounds>,
) -> PreviewSide {
    let Some(b) = bounds.filter(|b| b.safe_top.is_finite() && track_top.is_finite()) else {
        return PreviewSide::Above;
    };
    let thumb_h = if thumbnail_height.is_finite() && thumbnail_height > 0.0 {
        thumbnail_height + PREVIEW_PILL_GAP
    } else {
        0.0
    };
    let needed = bubble_gap + PREVIEW_PILL_ESTIMATE_HEIGHT + thumb_h + PREVIEW_EDGE_MARGIN;
    if track_top - b.safe_top < needed {
        PreviewSide::Below
    } else {
        PreviewSide::Above
    }
}

/// Whether keyframe-only fast seeking should be preferred over frame-accurate
/// seeking for a clip of `duration_secs`.
///
/// Short clips (`<= 30 s`) often have only a single keyframe at `0:00`, so
/// bounded accurate seeking yields distinct frames across the bar while staying
/// fast; longer clips use instant keyframe-only seeks to avoid GOP scans.
pub fn prefer_keyframe_seek(duration_secs: f64) -> bool {
    duration_secs.is_finite() && duration_secs > 30.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_box_preserves_aspect_across_landscape_square_and_portrait() {
        assert_eq!(
            fit_preview_box(Some((1920, 1080)), 0),
            PreviewBox {
                width: 160.0,
                height: 90.0
            }
        );
        assert_eq!(
            fit_preview_box(Some((1200, 900)), 0),
            PreviewBox {
                width: 139.0,
                height: 104.0
            }
        );
        assert_eq!(
            fit_preview_box(Some((1080, 1080)), 0),
            PreviewBox {
                width: 120.0,
                height: 120.0
            }
        );
        assert_eq!(
            fit_preview_box(Some((1080, 1920)), 0),
            PreviewBox {
                width: 79.0,
                height: 140.0
            }
        );
    }

    #[test]
    fn preview_box_swaps_axes_on_quarter_turns_and_clamps_extremes() {
        assert_eq!(
            fit_preview_box(Some((1920, 1080)), 1),
            PreviewBox {
                width: 79.0,
                height: 140.0
            }
        );
        assert_eq!(
            fit_preview_box(Some((1920, 1080)), 2),
            PreviewBox {
                width: 160.0,
                height: 90.0
            }
        );
        // Ultra-wide & ultra-tall clamp safely to min sides.
        let ultra_wide = fit_preview_box(Some((3840, 600)), 0);
        assert_eq!(ultra_wide.width, PREVIEW_MAX_WIDTH);
        assert_eq!(ultra_wide.height, PREVIEW_MIN_HEIGHT);
        let ultra_tall = fit_preview_box(Some((300, 2400)), 0);
        assert_eq!(ultra_tall.width, PREVIEW_MIN_WIDTH);
        assert_eq!(ultra_tall.height, PREVIEW_MAX_HEIGHT);
        // Unknown / invalid natural size falls back to 16:9.
        assert_eq!(
            fit_preview_box(None, 0),
            PreviewBox {
                width: 160.0,
                height: 90.0
            }
        );
        assert_eq!(
            fit_preview_box(Some((0, -10)), 0),
            PreviewBox {
                width: 160.0,
                height: 90.0
            }
        );
    }

    #[test]
    fn decode_pixels_produces_even_scaled_dimensions() {
        let b = PreviewBox {
            width: 79.0,
            height: 140.0,
        };
        assert_eq!(b.decode_pixels(2.0), (158, 280));
        assert_eq!(b.decode_pixels(1.0), (80, 140));
        assert_eq!(b.decode_pixels(f32::NAN), (158, 280));
    }

    #[test]
    fn bucketing_adapts_to_clip_duration_and_handles_edge_inputs() {
        assert_eq!(bucket_step_ms(12.0), 250);
        assert_eq!(bucket_step_ms(90.0), 500);
        assert_eq!(bucket_step_ms(300.0), 1_000);
        assert_eq!(bucket_step_ms(7200.0), 12_000);

        assert_eq!(bucket_ms(0.0, 12.0), 0);
        assert_eq!(bucket_ms(0.10, 12.0), 0);
        assert_eq!(bucket_ms(0.13, 12.0), 250);
        assert_eq!(bucket_ms(5.0, 12.0), 5_000);
        assert_eq!(bucket_ms(20.0, 12.0), 12_000);
        assert_eq!(bucket_ms(-3.0, 12.0), 0);
        assert_eq!(bucket_ms(f64::NAN, 12.0), 0);
        assert_eq!(bucket_ms(5.0, 0.0), 0);
    }

    #[test]
    fn horizontal_clamping_keeps_card_inside_panel_and_safe_area() {
        // 480 px controller centered at x = 360..840; scrubber track at 416..784 (width 368).
        let bounds = Some(PreviewClampBounds {
            panel_left: 360.0,
            panel_width: 480.0,
            safe_left: 0.0,
            safe_top: 0.0,
            safe_right: 1200.0,
        });
        // Landscape 160 px card (half = 80 px):
        // At fraction 0.0, desired track-local x = 0 -> window x = 416.
        // Panel left is 360 -> min center in window is 440 -> track-local 24.0.
        assert_eq!(
            clamp_preview_center_x(0.0, 416.0, 368.0, 160.0, bounds),
            24.0
        );
        // At fraction 0.5, desired track-local x = 184 -> well inside [24, 344].
        assert_eq!(
            clamp_preview_center_x(0.5, 416.0, 368.0, 160.0, bounds),
            184.0
        );
        // At fraction 1.0, desired track-local x = 368 -> panel right 840 -> max center 760 -> track-local 344.0.
        assert_eq!(
            clamp_preview_center_x(1.0, 416.0, 368.0, 160.0, bounds),
            344.0
        );

        // Panel dragged flush to left edge of viewport (x = 0): safe_left + 8 = 8 -> min center = 88.
        let left_dragged = Some(PreviewClampBounds {
            panel_left: 0.0,
            panel_width: 480.0,
            safe_left: 0.0,
            safe_top: 0.0,
            safe_right: 1200.0,
        });
        assert_eq!(
            clamp_preview_center_x(0.0, 56.0, 368.0, 160.0, left_dragged),
            32.0
        );
    }

    #[test]
    fn vertical_placement_flips_below_when_controller_is_near_top() {
        let bounds = Some(PreviewClampBounds {
            panel_left: 360.0,
            panel_width: 480.0,
            safe_left: 0.0,
            safe_top: 56.0,
            safe_right: 1200.0,
        });
        // Plenty of room above (controller at bottom of 900 px window).
        assert_eq!(preview_side(780.0, 140.0, 8.0, bounds), PreviewSide::Above);
        // Controller dragged to top of safe area (track at y = 64).
        assert_eq!(preview_side(64.0, 140.0, 8.0, bounds), PreviewSide::Below);
    }
}
