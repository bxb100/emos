use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;
use serde::Serialize;

const MAX_SORT: u16 = 5000;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize
)]
#[serde(from = "i64")]
pub(crate) struct Sort(u16);

impl From<i64> for Sort {
    fn from(value: i64) -> Self {
        Self(value.clamp(1, i64::from(MAX_SORT)) as u16)
    }
}

impl Default for Sort {
    fn default() -> Self {
        Self(80)
    }
}

impl Sort {
    /// Preserve one-based ranks until the list exceeds the available range.
    pub(crate) fn from_index(index: usize, len: usize) -> Self {
        let max_index = usize::from(MAX_SORT) - 1;
        if len <= usize::from(MAX_SORT) {
            return Self(1 + index.min(max_index) as u16);
        }
        let last = len - 1;
        let offset = index.min(last) as u128 * max_index as u128 / last as u128;
        Self(1 + offset as u16)
    }

    pub(crate) fn by_recency(date: Option<&str>, today: Date) -> Self {
        let Some(date) = date.and_then(parse_date) else {
            return Self::default();
        };
        let age = (today - date).get_days();
        Self::from(i64::from(age) + 1)
    }
}

fn parse_date(value: &str) -> Option<Date> {
    if let Ok(timestamp) = value.parse::<Timestamp>() {
        return Some(
            timestamp
                .to_zoned_datetime(jiff::tz::get!("Asia/Shanghai"))
                .date(),
        );
    }
    value.parse().ok()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn ranks_start_at_one_and_compress_only_oversized_lists() {
        for len in [1, 2, 150, 4999, 5000] {
            for index in 0..len {
                assert_eq!(Sort::from_index(index, len), Sort(index as u16 + 1));
            }
        }
        for len in [5001, 10000] {
            let ranks = (0..len).map(|index| Sort::from_index(index, len));
            assert!(ranks.is_sorted());
            assert_eq!(Sort::from_index(0, len), Sort(1));
            assert_eq!(Sort::from_index(len - 1, len), Sort(5000));
        }
    }

    #[test]
    fn recency_uses_calendar_days_and_defaults_missing_dates() {
        let today = date(2026, 6, 1);
        let score = |value| Sort::by_recency(value, today);
        assert_eq!(score(Some("2026-06-02")), Sort(1));
        assert_eq!(score(Some("2026-06-01")), Sort(1));
        assert_eq!(score(Some("2026-05-31")), Sort(2));
        assert_eq!(score(Some("2026-05-31T16:00:00Z")), Sort(1));
        assert_eq!(score(Some("2026-05-30T12:00:00")), Sort(3));
        assert_eq!(score(Some("1888-10-15")), Sort(5000));
        for missing in [None, Some(""), Some("invalid")] {
            assert_eq!(score(missing), Sort(80));
        }
    }
}
