//! Local wall-clock dates for user-facing labels.
//!
//! Formatting is pure over an explicit UTC offset (tests stay
//! deterministic on any CI clock); the `*_local` entry points read the
//! offset the OS applies to that instant, so DST transitions are honored.
//! No chrono/time dependency: civil-date math is Howard Hinnant's
//! days-from-civil inverse.
#![deny(clippy::indexing_slicing)]

use crate::clock::{SystemTime, UNIX_EPOCH};
use crate::lang::{Key, keys, tr, tr_with};

/// A broken-down wall-clock time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilTime {
    pub year: i64,
    /// 1–12.
    pub month: u8,
    /// 1–31.
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    /// 0 = Monday … 6 = Sunday.
    pub weekday: u8,
}

impl CivilTime {
    /// Exact days since 1970-01-01 when the date fits in `i64` day arithmetic,
    /// or `None` for extreme out-of-range years.
    fn checked_day_number(&self) -> Option<i64> {
        let (y, m, d) = (self.year, i64::from(self.month), i64::from(self.day));
        let y = if m <= 2 { y.checked_sub(1)? } else { y };
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era.checked_mul(146_097)?
            .checked_add(doe)?
            .checked_sub(719_468)
    }

    /// Days since 1970-01-01 of this civil date; equal dates compare equal
    /// regardless of time of day. Saturates to `i64::MAX` / `i64::MIN` on
    /// extreme out-of-range years.
    pub fn day_number(&self) -> i64 {
        self.checked_day_number()
            .unwrap_or(if self.year >= 0 { i64::MAX } else { i64::MIN })
    }
}

/// Wall-clock time of `unix` seconds at `offset_secs` east of UTC.
pub fn civil_at(unix: i64, offset_secs: i32) -> CivilTime {
    let local = unix.saturating_add(i64::from(offset_secs));
    let days = local.div_euclid(86_400);
    let secs_of_day = local.rem_euclid(86_400);
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = era
        .saturating_mul(400)
        .saturating_add(yoe)
        .saturating_add(i64::from(month <= 2));
    CivilTime {
        year,
        month: month as u8,
        day: day as u8,
        hour: (secs_of_day / 3600) as u8,
        minute: ((secs_of_day % 3600) / 60) as u8,
        // 1970-01-01 was a Thursday (index 3).
        weekday: days.saturating_add(3).rem_euclid(7) as u8,
    }
}

/// The OS's UTC offset (seconds east) in effect at `unix`. Falls back to
/// UTC where the platform offers no zone lookup.
pub fn utc_offset_at(unix: i64) -> i32 {
    // Renders format every visible stamp each frame, so remember the
    // offset of the last UTC hour asked about.
    thread_local! {
        static BY_HOUR: std::cell::RefCell<HourOffset> = const { std::cell::RefCell::new(HourOffset::EMPTY) };
    }
    BY_HOUR.with(|cell| match cell.try_borrow_mut() {
        Ok(mut by_hour) => by_hour.offset_at(unix, os_utc_offset_at),
        // A lookup that came back into this one: ask the OS directly.
        Err(_) => os_utc_offset_at(unix),
    })
}

/// The offset of one UTC hour in which the zone does not change.
struct HourOffset {
    hour: i64,
    offset: i32,
}

impl HourOffset {
    const EMPTY: Self = Self {
        hour: i64::MIN,
        offset: 0,
    };

    /// Some zones change in the middle of a UTC hour (Lord Howe at 15:30
    /// UTC), so an hour is kept only when it starts and ends on one offset.
    fn offset_at(&mut self, unix: i64, lookup: impl Fn(i64) -> i32) -> i32 {
        let hour = unix.div_euclid(3600);
        if hour == self.hour {
            return self.offset;
        }
        let Some(hour_start) = hour.checked_mul(3600) else {
            return lookup(unix);
        };
        let Some(hour_end) = hour_start.checked_add(3599) else {
            return lookup(unix);
        };
        let start = lookup(hour_start);
        if lookup(hour_end) != start {
            return lookup(unix);
        }
        *self = Self {
            hour,
            offset: start,
        };
        start
    }
}

fn os_utc_offset_at(unix: i64) -> i32 {
    #[cfg(unix)]
    {
        let t = unix as libc::time_t;
        // SAFETY: `libc::tm` is plain integers (and a pointer on some
        // platforms), so all-zero is a valid value.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: `localtime_r` writes only into the `tm` we own and reads
        // `t`; a null return means failure and leaves us on UTC.
        if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
            return 0;
        }
        tm.tm_gmtoff as i32
    }
    #[cfg(windows)]
    {
        windows_utc_offset_at(unix)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = unix;
        0
    }
}

/// The local offset (seconds east of UTC) at `unix` on Windows: convert
/// the instant to local time with the current time-zone rules (DST
/// included) and take the difference.
#[cfg(windows)]
fn windows_utc_offset_at(unix: i64) -> i32 {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    };
    // FILETIME counts 100 ns ticks since 1601-01-01.
    let Some(secs_since_1601) = unix
        .checked_add(11_644_473_600)
        .filter(|&secs| secs >= 0)
        .and_then(|secs| u64::try_from(secs).ok())
    else {
        return 0;
    };
    let Some(ticks) = secs_since_1601.checked_mul(10_000_000) else {
        return 0;
    };
    let utc_file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // SAFETY: plain value conversions into structs we own; any failure
    // returns 0 and leaves us on UTC.
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        let mut local_file: FILETIME = std::mem::zeroed();
        if FileTimeToSystemTime(&utc_file, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0
            || SystemTimeToFileTime(&local, &mut local_file) == 0
        {
            return 0;
        }
        let local_ticks =
            (u64::from(local_file.dwHighDateTime) << 32) | u64::from(local_file.dwLowDateTime);
        ((i128::from(local_ticks) - i128::from(ticks)) / 10_000_000) as i32
    }
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Local wall-clock time of `unix`.
pub fn civil_local(unix: i64) -> CivilTime {
    civil_at(unix, utc_offset_at(unix))
}

const MONTH_KEYS: [Key; 12] = [
    keys::MONTH_DAY1,
    keys::MONTH_DAY2,
    keys::MONTH_DAY3,
    keys::MONTH_DAY4,
    keys::MONTH_DAY5,
    keys::MONTH_DAY6,
    keys::MONTH_DAY7,
    keys::MONTH_DAY8,
    keys::MONTH_DAY9,
    keys::MONTH_DAY10,
    keys::MONTH_DAY11,
    keys::MONTH_DAY12,
];
const MONTH_NOMINATIVE_KEYS: [Key; 12] = [
    keys::MONTH1,
    keys::MONTH2,
    keys::MONTH3,
    keys::MONTH4,
    keys::MONTH5,
    keys::MONTH6,
    keys::MONTH7,
    keys::MONTH8,
    keys::MONTH9,
    keys::MONTH10,
    keys::MONTH11,
    keys::MONTH12,
];
const SHORT_MONTH_KEYS: [Key; 12] = [
    keys::MONTH1_SMALL,
    keys::MONTH2_SMALL,
    keys::MONTH3_SMALL,
    keys::MONTH4_SMALL,
    keys::MONTH5_SMALL,
    keys::MONTH6_SMALL,
    keys::MONTH7_SMALL,
    keys::MONTH8_SMALL,
    keys::MONTH9_SMALL,
    keys::MONTH10_SMALL,
    keys::MONTH11_SMALL,
    keys::MONTH12_SMALL,
];
const WEEKDAY_KEYS: [Key; 7] = [
    keys::Q_MISC_WEEKDAY1,
    keys::Q_MISC_WEEKDAY2,
    keys::Q_MISC_WEEKDAY3,
    keys::Q_MISC_WEEKDAY4,
    keys::Q_MISC_WEEKDAY5,
    keys::Q_MISC_WEEKDAY6,
    keys::Q_MISC_WEEKDAY7,
];
const SHORT_WEEKDAY_KEYS: [Key; 7] = [
    keys::WEEKDAY1,
    keys::WEEKDAY2,
    keys::WEEKDAY3,
    keys::WEEKDAY4,
    keys::WEEKDAY5,
    keys::WEEKDAY6,
    keys::WEEKDAY7,
];

/// The name at `index` of a 0-based name table, "" past its end.
fn pick(table: &[Key], index: usize) -> &'static str {
    table.get(index).map(|key| tr(*key)).unwrap_or_default()
}

/// 0-based index of a 1-based month, clamped to the year.
fn month_index(month: u8) -> usize {
    usize::from(month.clamp(1, 12)).saturating_sub(1)
}

/// The full month name, "January" / «января».
pub fn month_name(month: u8) -> &'static str {
    pick(&MONTH_KEYS, month_index(month))
}

/// The full month name in the nominative, "January" / «Январь», for
/// calendar captions and tables where no day follows.
pub fn month_name_nominative(month: u8) -> &'static str {
    pick(&MONTH_NOMINATIVE_KEYS, month_index(month))
}

/// The abbreviated month name, "Jan" / «янв.».
pub fn short_month_name(month: u8) -> &'static str {
    pick(&SHORT_MONTH_KEYS, month_index(month))
}

/// The full weekday name, "Monday" / «Понедельник».
pub fn weekday_name(weekday: u8) -> &'static str {
    pick(&WEEKDAY_KEYS, usize::from(weekday.min(6)))
}

/// The abbreviated weekday name, "Mon" / «Пн».
pub fn short_weekday_name(weekday: u8) -> &'static str {
    pick(&SHORT_WEEKDAY_KEYS, usize::from(weekday.min(6)))
}

/// The time of day in the system's clock style: `21:42` or `9:42 PM`
/// (see [`crate::clock_style`]).
pub fn hhmm(time: &CivilTime) -> String {
    crate::clock_style::ClockStyle::current().format(time)
}

/// tdesktop `langDateMaybeWithYear`: the year shows only when the date is
/// more than a year from now, or in the neighbouring year but more than
/// three months away across the new year ("Dec 28" still reads without it
/// in January).
pub fn needs_year(date: &CivilTime, now: &CivilTime) -> bool {
    let much_greater = |year: i64, other: i64| year > other + 1;
    let month_much_greater = |year: i64, month: i64, other_year: i64, other_month: i64| {
        year == other_year + 1 && month + 12 > other_month + 3
    };
    let (month, now_month) = (i64::from(date.month), i64::from(now.month));
    date.year != now.year
        && (much_greater(date.year, now.year)
            || much_greater(now.year, date.year)
            || month_much_greater(date.year, month, now.year, now_month)
            || month_much_greater(now.year, now_month, date.year, month))
}

/// Day separator label for a message dated `date`, seen at `now`, as
/// Telegram Desktop prints it (`langDayOfMonthFull`): "October 6", with
/// the year by [`needs_year`] ("October 6, 2024") — always the date,
/// never "Today".
pub fn day_label(date: &CivilTime, now: &CivilTime) -> String {
    let day = date.day.to_string();
    if !needs_year(date, now) {
        tr_with(
            keys::MONTH_DAY,
            &[("month", month_name(date.month)), ("day", &day)],
        )
    } else {
        tr_with(
            keys::MONTH_DAY_YEAR,
            &[
                ("month", month_name(date.month)),
                ("day", &day),
                ("year", &date.year.to_string()),
            ],
        )
    }
}

/// Compact chat-list timestamp: `HH:MM` today or within the last 20 hours
/// (Telegram Desktop's `FormatDialogsDate`), a short weekday within the
/// past week, `12 Mar` this year, `12.03.25` otherwise.
pub fn chat_list_stamp(date: &CivilTime, now: &CivilTime) -> String {
    const RECENT_MINUTES: i64 = 20 * 60;
    let minutes =
        |t: &CivilTime| t.day_number() * 1440 + i64::from(t.hour) * 60 + i64::from(t.minute);
    let age = now.day_number() - date.day_number();
    if (minutes(now) - minutes(date)).abs() < RECENT_MINUTES {
        return hhmm(date);
    }
    match age {
        i64::MIN..=0 => hhmm(date),
        1..=6 => short_weekday_name(date.weekday).to_string(),
        _ if date.year == now.year => {
            format!("{} {}", date.day, short_month_name(date.month))
        }
        _ => short_date(date),
    }
}

/// A list row's timestamp for a message sent at `date` (Unix seconds), as
/// of now: [`chat_list_stamp`], or `None` when there is no message (0).
pub fn list_stamp(date: i32) -> Option<String> {
    (date > 0).then(|| chat_list_stamp(&civil_local(i64::from(date)), &civil_local(now_unix())))
}

/// The numeric short date, `12.03.25` (tdesktop prints
/// `QLocale().toString(date, ShortFormat)`).
pub fn short_date(date: &CivilTime) -> String {
    format!(
        "{:02}.{:02}.{:02}",
        date.day,
        date.month,
        date.year.rem_euclid(100)
    )
}

/// `12 March 2026, 21:42` — full local timestamp for tooltips and receipts.
pub fn full_stamp(time: &CivilTime) -> String {
    format!(
        "{} {} {}, {}",
        time.day,
        month_name(time.month),
        time.year,
        hhmm(time)
    )
}

/// The media viewer's date under the sender's name: "today at 14:05",
/// "yesterday at 09:30", "March 12 at 21:42" this year and
/// "March 12, 2025 at 21:42" earlier (Telegram Desktop `langDateTime`).
pub fn viewer_stamp(date: &CivilTime, now: &CivilTime) -> String {
    let time = hhmm(date);
    match now.day_number() - date.day_number() {
        0 => tr_with(keys::MEDIAVIEW_TODAY, &[("time", &time)]),
        1 => tr_with(keys::MEDIAVIEW_YESTERDAY, &[("time", &time)]),
        _ => {
            let date_text = day_label(date, now);
            tr_with(
                keys::MEDIAVIEW_DATE_TIME,
                &[("date", &date_text), ("time", &time)],
            )
        }
    }
}

/// Readable audio date/time for screen readers (Unigram `Locale.FormatDateAudio`):
/// - Same civil day as `now`: `"today at 14:30"` (`lng_mediaview_today`)
/// - Previous civil day: `"yesterday at 09:10"` (`lng_mediaview_yesterday`)
/// - Same calendar year (other days, including future days): `"December 12 at 18:00"`
/// - Different calendar year: `"December 12, 2025 at 18:00"`
///
/// Pure over `CivilTime` so unit tests are deterministic in every timezone.
/// Time-of-day respects [`crate::clock_style::ClockStyle::current`] (12h/24h).
pub fn format_date_audio_civil(date: &CivilTime, now: &CivilTime) -> String {
    let time = hhmm(date);
    let day_diff = date
        .checked_day_number()
        .zip(now.checked_day_number())
        .and_then(|(date_day, now_day)| now_day.checked_sub(date_day));
    match day_diff {
        Some(0) => tr_with(keys::MEDIAVIEW_TODAY, &[("time", &time)]),
        Some(1) => tr_with(keys::MEDIAVIEW_YESTERDAY, &[("time", &time)]),
        _ => {
            let day = date.day.to_string();
            let date_text = if date.year == now.year {
                tr_with(
                    keys::MONTH_DAY,
                    &[("month", month_name(date.month)), ("day", &day)],
                )
            } else {
                let year = date.year.to_string();
                tr_with(
                    keys::MONTH_DAY_YEAR,
                    &[
                        ("month", month_name(date.month)),
                        ("day", &day),
                        ("year", &year),
                    ],
                )
            };
            tr_with(
                keys::MEDIAVIEW_DATE_TIME,
                &[("date", &date_text), ("time", &time)],
            )
        }
    }
}

/// Readable audio date/time for `unix_secs` relative to `now_unix_secs` in the
/// local timezone (each instant resolves its own UTC offset, honoring DST).
/// Returns an empty string when `unix_secs <= 0`.
pub fn format_date_audio(unix_secs: i64, now_unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return String::new();
    }
    let date = civil_local(unix_secs);
    let now = civil_local(now_unix_secs);
    format_date_audio_civil(&date, &now)
}

/// Convenience wrapper mirroring [`list_stamp`] for TDLib `i32` timestamps:
/// `None` when `date <= 0`, otherwise [`format_date_audio`] against [`now_unix`].
pub fn list_audio_stamp(date: i32) -> Option<String> {
    (date > 0).then(|| format_date_audio(i64::from(date), now_unix()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_stamp_names_today_and_yesterday() {
        // 2026-09-28 21:42 UTC.
        let now = civil_at(1_790_631_720, 0);
        assert_eq!(
            viewer_stamp(&civil_at(1_790_631_720 - 3600, 0), &now),
            "today at 20:42"
        );
        assert_eq!(
            viewer_stamp(&civil_at(1_790_631_720 - 86_400, 0), &now),
            "yesterday at 21:42"
        );
        assert_eq!(
            viewer_stamp(&civil_at(1_790_631_720 - 5 * 86_400, 0), &now),
            "September 23 at 21:42"
        );
        assert_eq!(
            viewer_stamp(&civil_at(951_782_400 + 3600, 0), &now),
            "February 29, 2000 at 01:00"
        );
    }

    // 2026-09-28 21:42:00 UTC, a Monday.
    const T: i64 = 1_790_631_720;

    #[test]
    fn an_offset_change_inside_a_utc_hour_is_not_cached_across_it() {
        // Lord Howe: 02:00 +10:30 becomes 02:30 +11 at 15:30 UTC.
        let switch = 1_791_041_400;
        let lord_howe = |t: i64| if t < switch { 37_800 } else { 39_600 };
        let mut cache = HourOffset::EMPTY;
        assert_eq!(cache.offset_at(switch + 600, lord_howe), 39_600);
        assert_eq!(cache.offset_at(switch - 600, lord_howe), 37_800);
        assert_eq!(cache.offset_at(switch + 4000, lord_howe), 39_600);
        assert_eq!(cache.offset_at(switch + 3600, lord_howe), 39_600);
    }

    #[test]
    fn civil_matches_known_dates() {
        let utc = civil_at(T, 0);
        assert_eq!(
            (utc.year, utc.month, utc.day, utc.hour, utc.minute),
            (2026, 9, 28, 21, 42)
        );
        assert_eq!(weekday_name(utc.weekday), "Monday");
        let epoch = civil_at(0, 0);
        assert_eq!((epoch.year, epoch.month, epoch.day), (1970, 1, 1));
        assert_eq!(weekday_name(epoch.weekday), "Thursday");
        let leap = civil_at(951_782_400, 0); // 2000-02-29
        assert_eq!((leap.year, leap.month, leap.day), (2000, 2, 29));
    }

    #[test]
    fn offset_moves_across_midnight() {
        // UTC-5 (Chicago, CDT): 16:42 the same day; UTC+3: 00:42 next day.
        let chicago = civil_at(T, -5 * 3600);
        assert_eq!((chicago.day, chicago.hour), (28, 16));
        let east = civil_at(T, 3 * 3600);
        assert_eq!((east.day, east.hour, east.minute), (29, 0, 42));
        assert_eq!(weekday_name(east.weekday), "Tuesday");
    }

    #[test]
    fn day_number_round_trips() {
        for unix in [0, T, 951_782_400, -86_400] {
            let c = civil_at(unix, 0);
            assert_eq!(c.day_number(), unix.div_euclid(86_400));
        }
    }

    #[test]
    fn day_labels_relative_to_now() {
        let now = civil_at(T, 0);
        let label = |secs_ago: i64| day_label(&civil_at(T - secs_ago, 0), &now);
        assert_eq!(label(60), "September 28");
        assert_eq!(label(86_400), "September 27");
        assert_eq!(label(30 * 86_400), "August 29");
        assert_eq!(label(400 * 86_400), "August 24, 2025");
    }

    #[test]
    fn the_year_follows_tdesktops_three_month_rule() {
        let year_needed = |year: i64, month: u8, now_year: i64, now_month: u8| {
            let at = |year, month| CivilTime {
                year,
                month,
                day: 15,
                hour: 0,
                minute: 0,
                weekday: 0,
            };
            needs_year(&at(year, month), &at(now_year, now_month))
        };
        // Same year: never.
        assert!(!year_needed(2026, 1, 2026, 12));
        // Neighbouring year: only when more than three months apart.
        assert!(!year_needed(2025, 12, 2026, 1));
        assert!(!year_needed(2025, 12, 2026, 3));
        assert!(year_needed(2025, 12, 2026, 4));
        assert!(!year_needed(2027, 1, 2026, 12));
        assert!(year_needed(2027, 4, 2026, 12));
        assert!(year_needed(2025, 6, 2026, 2));
        // More than a year apart: always.
        assert!(year_needed(2024, 12, 2026, 1));
        assert!(year_needed(2028, 1, 2026, 12));
    }

    #[test]
    fn separators_drop_the_year_across_new_year_within_three_months() {
        // 2026-01-10 and a message from 2025-12-28: still "December 28".
        let now = civil_at(T - 261 * 86_400, 0);
        assert_eq!((now.year, now.month), (2026, 1));
        let december = civil_at(1_766_880_000, 0);
        assert_eq!(
            (december.year, december.month, december.day),
            (2025, 12, 28)
        );
        assert_eq!(day_label(&december, &now), "December 28");
        // Seen from September the same message carries its year.
        let later = civil_at(T, 0);
        assert_eq!(day_label(&december, &later), "December 28, 2025");
    }

    #[test]
    fn chat_list_stamps() {
        let now = civil_at(T, 0);
        let stamp = |secs_ago: i64| chat_list_stamp(&civil_at(T - secs_ago, 0), &now);
        assert_eq!(stamp(60), "21:41");
        assert_eq!(stamp(2 * 86_400), "Sat");
        assert_eq!(stamp(30 * 86_400), "29 Aug");
        assert_eq!(stamp(400 * 86_400), "24.08.25");
        // Last night, within 20 hours: still the time.
        let early = civil_at(T + 4 * 3600, 0);
        assert_eq!(chat_list_stamp(&civil_at(T, 0), &early), "21:42");
        assert_eq!(
            chat_list_stamp(&civil_at(T + 4 * 3600 - 21 * 3600, 0), &early),
            "Mon"
        );
    }

    #[test]
    fn full_stamp_reads_naturally() {
        assert_eq!(full_stamp(&civil_at(T, 0)), "28 September 2026, 21:42");
    }

    #[test]
    fn format_date_audio_covers_today_yesterday_same_year_and_prior_year() {
        let now = civil_at(T, 0); // 2026-09-28 21:42 UTC
        assert_eq!(
            format_date_audio_civil(&civil_at(T - 3600, 0), &now),
            "today at 20:42"
        );
        assert_eq!(
            format_date_audio_civil(&civil_at(T - 86_400, 0), &now),
            "yesterday at 21:42"
        );
        assert_eq!(
            format_date_audio_civil(&civil_at(T - 5 * 86_400, 0), &now),
            "September 23 at 21:42"
        );
        assert_eq!(
            format_date_audio_civil(&civil_at(951_782_400 + 3600, 0), &now),
            "February 29, 2000 at 01:00"
        );
    }

    #[test]
    fn format_date_audio_handles_year_rollover_and_future_dates() {
        // 2026-01-01 08:00 UTC: Dec 31 is yesterday; Dec 30 carries its year
        // (unlike `day_label`'s 3-month rule).
        let jan1 = civil_at(1_767_254_400, 0);
        assert_eq!((jan1.year, jan1.month, jan1.day), (2026, 1, 1));
        assert_eq!(
            format_date_audio_civil(&civil_at(1_767_254_400 - 8 * 3600 - 30 * 60, 0), &jan1),
            "yesterday at 23:30"
        );
        assert_eq!(
            format_date_audio_civil(&civil_at(1_767_254_400 - 2 * 86_400, 0), &jan1),
            "December 30, 2025 at 08:00"
        );

        // Future timestamps: same civil day -> today; tomorrow -> same-year
        // date; next calendar year -> full date with year.
        let now = civil_at(T, 0); // 2026-09-28 21:42 UTC
        assert_eq!(
            format_date_audio_civil(&civil_at(T + 3600, 0), &now),
            "today at 22:42"
        );
        assert_eq!(
            format_date_audio_civil(&civil_at(T + 86_400, 0), &now),
            "September 29 at 21:42"
        );
        assert_eq!(
            format_date_audio_civil(&civil_at(1_799_143_200, 0), &now),
            "January 5, 2027 at 10:00"
        );
    }

    #[test]
    fn format_date_audio_handles_zero_negative_dst_and_12h_clock() {
        assert_eq!(format_date_audio(0, T), "");
        assert_eq!(format_date_audio(-120, T), "");
        assert_eq!(list_audio_stamp(0), None);
        assert_eq!(list_audio_stamp(-1), None);

        // Spring-forward DST shift: 2026-03-07 22:00 EST (-5h) vs 2026-03-08 21:00 EDT (-4h)
        // is 22 real hours apart, yet crosses one civil day.
        let before_dst = civil_at(1_772_938_800, -5 * 3600);
        let after_dst = civil_at(1_773_018_000, -4 * 3600);
        assert_eq!(
            format_date_audio_civil(&before_dst, &after_dst),
            "yesterday at 22:00"
        );

        let _clock = crate::clock_style::ClockStyle::Hour12.pin();
        let now = civil_at(T, 0); // 2026-09-28 21:42 UTC -> 9:42 PM
        assert_eq!(format_date_audio_civil(&now, &now), "today at 9:42 PM");
        assert_eq!(
            format_date_audio_civil(&civil_at(T - 86_400 - 12 * 3600, 0), &now),
            "yesterday at 9:42 AM"
        );
    }

    #[test]
    fn extreme_timestamps_and_years_do_not_panic() {
        for (unix, now) in [
            (i64::MAX, T),
            (i64::MAX - 100, T),
            (T, i64::MIN),
            (T, i64::MAX),
        ] {
            assert!(!format_date_audio(unix, now).is_empty());
        }
        assert_eq!(format_date_audio(i64::MIN, T), "");

        let max_civil = civil_at(i64::MAX, 3600);
        let min_civil = civil_at(i64::MIN, -3600);
        for c in [max_civil, min_civil] {
            assert!((1..=12).contains(&c.month));
            assert!((1..=31).contains(&c.day));
            assert!(c.hour < 24);
            assert!(c.minute < 60);
            assert!(c.weekday < 7);
        }

        let now = civil_at(T, 0);
        let max_year = CivilTime {
            year: i64::MAX,
            month: 6,
            day: 1,
            hour: 12,
            minute: 0,
            weekday: 0,
        };
        let min_year = CivilTime {
            year: i64::MIN,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            weekday: 0,
        };
        let near_max_year = CivilTime {
            year: i64::MAX - 10,
            ..max_year
        };
        assert_eq!(
            format_date_audio_civil(&max_year, &now),
            format!("June 1, {} at 12:00", i64::MAX)
        );
        assert_eq!(
            format_date_audio_civil(&min_year, &now),
            format!("January 1, {} at 00:00", i64::MIN)
        );
        // Two distinct out-of-range years must not saturate to the same day_number
        // and falsely announce "today" or "yesterday".
        assert_eq!(
            format_date_audio_civil(&max_year, &near_max_year),
            format!("June 1, {} at 12:00", i64::MAX)
        );
        // Direct day_number() calls on extreme years saturate without panicking.
        assert_eq!(max_year.day_number(), i64::MAX);
        assert_eq!(min_year.day_number(), i64::MIN);
    }
}
