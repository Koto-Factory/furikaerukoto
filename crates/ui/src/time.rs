//! The local date, from the system time zone.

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
