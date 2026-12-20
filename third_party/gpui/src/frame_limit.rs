//! Quill: `minimum_frame_interval`, out of `window.rs` so
//! `scripts/test-frame-limit.sh` can build and test it standalone.

use std::time::Duration;

#[allow(clippy::too_many_arguments)]
pub(crate) fn minimum_frame_interval(
    should_throttle: bool,
    high_rate_input: bool,
    inactive_without_high_rate_input: bool,
    inactive_frame_interval: Option<Duration>,
    low_power_frame_interval: Option<Duration>,
    thermal_frame_interval: Option<Duration>,
    low_power: bool,
    thermally_constrained: bool,
) -> Option<Duration> {
    if !should_throttle {
        return None;
    }

    [
        inactive_frame_interval.filter(|_| inactive_without_high_rate_input),
        // QUILL: not while input comes at a high rate. A touchpad scroll
        // (and its coast) capped at the power-saver rate judders; it is short,
        // so it keeps the display's rate. The thermal limit still holds.
        low_power_frame_interval.filter(|_| low_power && !high_rate_input),
        thermal_frame_interval.filter(|_| thermally_constrained),
    ]
    .into_iter()
    .flatten()
    .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_modes_preserve_frame_limits() {
        let inactive = Some(Duration::from_micros(33_333));
        let low_power = Some(Duration::from_micros(33_333));
        let thermal = Some(Duration::from_micros(16_667));
        for (is_low_power, active_interval, thermal_interval) in [
            (true, Some(Duration::from_micros(33_333)), Duration::from_micros(33_333)),
            (false, None, Duration::from_micros(16_667)),
        ] {
            assert_eq!(
                minimum_frame_interval(
                    true,
                    false,
                    false,
                    inactive,
                    low_power,
                    thermal,
                    is_low_power,
                    false,
                ),
                active_interval,
            );
            assert_eq!(
                minimum_frame_interval(
                    true,
                    false,
                    false,
                    inactive,
                    low_power,
                    thermal,
                    is_low_power,
                    true,
                ),
                Some(thermal_interval),
            );
        }
    }

    #[test]
    fn high_rate_input_lifts_only_the_power_saver_limit() {
        let low_power = Some(Duration::from_micros(33_333));
        let thermal = Some(Duration::from_micros(16_667));
        let limit = |high_rate_input, thermally_constrained| {
            minimum_frame_interval(
                true,
                high_rate_input,
                false,
                None,
                low_power,
                thermal,
                true,
                thermally_constrained,
            )
        };
        assert_eq!(limit(false, false), low_power);
        assert_eq!(limit(true, false), None);
        assert_eq!(limit(true, true), thermal);
    }

    #[test]
    fn frame_limits_combine_enabled_intervals() {
        let short = Some(Duration::from_millis(10));
        let long = Some(Duration::from_millis(100));
        for (inactive, low_power, thermal, expected) in [
            (long, short, short, long),
            (short, long, short, long),
            (short, short, long, long),
            (long, None, None, long),
            (None, long, None, long),
            (None, None, long, long),
            (None, None, None, None),
        ] {
            assert_eq!(
                minimum_frame_interval(true, false, true, inactive, low_power, thermal, true, true),
                expected,
            );
        }
        assert_eq!(
            minimum_frame_interval(false, false, true, long, long, long, true, true),
            None,
        );
    }
}
