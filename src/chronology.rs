use std::cmp::Ordering;

/// Format a Unix timestamp as an explicit UTC RFC 3339 timestamp.
pub(crate) fn format_timestamp(seconds: i64) -> String {
    if seconds < 0 {
        return format!("{seconds}s");
    }
    let days = seconds / 86_400;
    let seconds_of_day = seconds % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Sort time-bearing inspection output from the most recent change to the past.
/// Entries with unknown time follow known times; ties remain deterministic.
pub(crate) fn newest_first<T>(
    items: &mut [T],
    timestamp: impl Fn(&T) -> Option<i64>,
    tie_break: impl Fn(&T, &T) -> Ordering,
) {
    items.sort_by(|left, right| {
        let time_order = match (timestamp(left), timestamp(right)) {
            (Some(left_time), Some(right_time)) => right_time.cmp(&left_time),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        time_order.then_with(|| tie_break(left, right))
    });
}
