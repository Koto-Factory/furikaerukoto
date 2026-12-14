//! The local date, from the system time zone.

use furikaerukoto_core::naming::LocalDateTime;

use crate::library::Date;

/// Today in local time.
#[must_use]
pub fn today() -> Date {
    let now = jiff::ZonedDateTime::now();
    // jiff's civil fields are never negative.
    Date {
        year: now.year(),
        month: now.month().unsigned_abs(),
        day: now.day().unsigned_abs(),
    }
}

/// The current local wall-clock time.
#[must_use]
pub fn local_time_now() -> LocalDateTime {
    let now = jiff::Timestamp::now().as_second();
    local_time(now).expect("now is within jiff's range")
}

/// Unix seconds as local wall-clock time; `None` outside jiff's range.
#[must_use]
pub fn local_time(unix: i64) -> Option<LocalDateTime> {
    local_time_in(unix, &jiff::tz::TimeZone::system())
}

/// [`local_time`] in `tz`.
fn local_time_in(unix: i64, tz: &jiff::tz::TimeZone) -> Option<LocalDateTime> {
    let t = jiff::Timestamp::from_second(unix)
        .ok()?
        .to_zoned_datetime(tz.clone());
    // jiff's civil fields are never negative.
    Some(LocalDateTime {
        year: t.year(),
        month: t.month().unsigned_abs(),
        day: t.day().unsigned_abs(),
        hour: t.hour().unsigned_abs(),
        minute: t.minute().unsigned_abs(),
        second: t.second().unsigned_abs(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::{Offset, TimeZone};

    #[test]
    fn unix_seconds_in_a_time_zone() {
        // 2026-12-14 17:30:05 UTC
        let unix = 1_797_269_405;
        let at = |hour| LocalDateTime {
            year: 2026,
            month: 12,
            day: 14,
            hour,
            minute: 30,
            second: 5,
        };
        assert_eq!(local_time_in(unix, &TimeZone::UTC), Some(at(17)));
        let vienna = TimeZone::fixed(Offset::constant(1));
        assert_eq!(local_time_in(unix, &vienna), Some(at(18)));
    }

    #[test]
    fn out_of_range_is_none() {
        assert_eq!(local_time_in(i64::MAX, &jiff::tz::TimeZone::UTC), None);
    }
}
