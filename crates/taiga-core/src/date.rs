//! Minimal civil-date arithmetic, replacing the small pieces of Taiga v1's
//! `base/date.cpp` that the recognition engine needs.
//!
//! No date crate is pulled in on purpose: Japan Standard Time has no
//! daylight saving time, so "today in JST" is a fixed UTC+9 offset from the
//! Unix epoch, and day differences are plain subtraction of epoch days.
//! Dates are stored as triplets so they compare like v1's `YYYY-MM-DD`
//! strings (lexicographic order == chronological order for zero-padded
//! dates).

use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

/// A calendar date (v1's `base::Date`).
///
/// Month and day may be zero, mirroring v1's `YYYY-00-00` placeholders for
/// partially known dates; [`Date::parse`] rejects year zero, which is how
/// v1 treats `0000-00-00` as an empty date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    /// Today's date in Japan Standard Time (v1's `GetDateJapan`).
    pub fn today_jst() -> Self {
        let epoch_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // JST is UTC+9 with no daylight saving time.
        let days = (epoch_secs + 9 * 3600) / 86_400;
        let (year, month, day) = civil_from_days(days);
        Self { year, month, day }
    }

    /// Parses a `YYYY-MM-DD` string (v1 parses `0000-00-00` as empty).
    ///
    /// Month and day are not range-checked so that partial dates such as
    /// `2024-00-00` keep ordering like v1's lexicographic string compares.
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.split('-');
        let year: i32 = parts.next()?.trim().parse().ok()?;
        let month: u32 = parts.next()?.trim().parse().ok()?;
        let day: u32 = parts.next()?.trim().parse().ok()?;
        if parts.next().is_some() || year == 0 {
            return None;
        }
        Some(Self { year, month, day })
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    ///
    /// Only meaningful for dates with a real month and day; callers that
    /// deal with `YYYY-00-00` placeholders must check those first, as v1's
    /// `EstimateLastAiredEpisodeNumber` does.
    pub fn epoch_days(self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }

    /// Whole days from `earlier` to `self` (may be negative).
    pub fn days_since(self, earlier: Self) -> i64 {
        self.epoch_days() - earlier.epoch_days()
    }
}

/// v1's `IsValidDate`: a date is valid when it has a year.
pub fn is_valid_date(date: Date) -> bool {
    date.year > 0
}

impl PartialOrd for Date {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Date {
    fn cmp(&self, other: &Self) -> Ordering {
        // Lexicographic on (year, month, day), same as v1's string compares
        // on zero-padded `YYYY-MM-DD`.
        self.year
            .cmp(&other.year)
            .then_with(|| self.month.cmp(&other.month))
            .then_with(|| self.day.cmp(&other.day))
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date
/// (Howard Hinnant's public-domain `days_from_civil`).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year } as i64;
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400; // [0, 399]
    let month = month as i64;
    let day_of_year =
        (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Inverse of [`days_from_civil`] (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097; // [0, 146096]
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_plus = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_plus + 2) / 5 + 1) as u32;
    let month = if month_plus < 10 {
        month_plus + 3
    } else {
        month_plus - 9
    } as u32;
    (
        (if month <= 2 { year + 1 } else { year }) as i32,
        month,
        day,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_day_anchors() {
        assert_eq!(Date::parse("1970-01-01").unwrap().epoch_days(), 0);
        assert_eq!(Date::parse("2000-03-01").unwrap().epoch_days(), 11_017);
        assert_eq!(Date::parse("2024-01-01").unwrap().epoch_days(), 19_723);
        assert_eq!(Date::parse("1969-12-31").unwrap().epoch_days(), -1);
    }

    #[test]
    fn roundtrip_across_centuries() {
        for days in [-100_000, -1, 0, 1, 19_723, 100_000, 3_000_000] {
            let (year, month, day) = civil_from_days(days);
            let date = Date { year, month, day };
            assert_eq!(date.epoch_days(), days, "{date:?}");
        }
    }

    #[test]
    fn parses_partial_and_rejects_year_zero() {
        assert_eq!(
            Date::parse("2024-06-15"),
            Some(Date {
                year: 2024,
                month: 6,
                day: 15
            })
        );
        assert_eq!(
            Date::parse("2024-00-00"),
            Some(Date {
                year: 2024,
                month: 0,
                day: 0
            })
        );
        assert_eq!(Date::parse("0000-00-00"), None);
        assert_eq!(Date::parse(""), None);
        assert_eq!(Date::parse("2024-06"), None);
        assert_eq!(Date::parse("not a date"), None);
    }

    #[test]
    fn ordering_matches_chronology() {
        let early = Date::parse("2024-01-01").unwrap();
        let late = Date::parse("2024-12-31").unwrap();
        let today = Date::parse("2025-01-01").unwrap();
        assert!(early < late);
        assert!(late < today);
        assert!(
            Date {
                year: 2024,
                month: 0,
                day: 0
            } < early
        );
    }

    #[test]
    fn days_since_counts_whole_days() {
        let start = Date::parse("2024-01-01").unwrap();
        let end = Date::parse("2024-01-08").unwrap();
        assert_eq!(end.days_since(start), 7);
        assert_eq!(start.days_since(end), -7);
        assert_eq!(start.days_since(start), 0);
    }

    #[test]
    fn today_is_plausible() {
        let today = Date::today_jst();
        assert!(today.year >= 2026);
        assert!((1..=12).contains(&today.month));
        assert!((1..=31).contains(&today.day));
    }

    #[test]
    fn valid_date_requires_a_year() {
        assert!(is_valid_date(Date {
            year: 2024,
            month: 1,
            day: 1
        }));
        assert!(!is_valid_date(Date {
            year: 0,
            month: 0,
            day: 0
        }));
    }
}
