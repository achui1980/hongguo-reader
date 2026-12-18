use chrono::{DateTime, Datelike, Days, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub mono: Instant,
    pub utc: DateTime<Utc>,
}

impl Sample {
    pub fn now() -> Self {
        Self {
            mono: Instant::now(),
            utc: Utc::now(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookKey {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub enum ActivitySignal {
    ReaderContext(Option<BookKey>),
    ReaderActivity,
    Playback(Option<BookKey>),
}

#[derive(Default)]
pub struct ReadingTracker {
    last: Option<Sample>,
    reader: Option<BookKey>,
    active_until: Option<Instant>,
    playback: Option<BookKey>,
    remainder: Option<(NaiveDate, String, bool, u64)>,
}

impl ReadingTracker {
    pub fn advance(
        &mut self,
        at: Sample,
        signal: Option<ActivitySignal>,
        date_at: impl Fn(DateTime<Utc>) -> NaiveDate,
    ) -> Vec<ReadingDelta> {
        let mut deltas = Vec::new();
        if let Some(last) = self.last {
            let Some(elapsed) = at.mono.checked_duration_since(last.mono) else {
                return deltas;
            };
            if !elapsed.is_zero() {
                let wall = at.utc - last.utc;
                let mono = chrono::TimeDelta::from_std(elapsed).ok();
                if elapsed > Duration::from_secs(3)
                    || mono.is_none_or(|mono| (wall - mono).abs() > chrono::TimeDelta::seconds(1))
                {
                    self.active_until = None;
                    self.remainder = None;
                } else {
                    let active = if let Some(book) = &self.playback {
                        Some((book, true, elapsed))
                    } else {
                        self.reader
                            .as_ref()
                            .zip(self.active_until)
                            .map(|(book, until)| {
                                (
                                    book,
                                    false,
                                    elapsed.min(until.saturating_duration_since(last.mono)),
                                )
                            })
                    };
                    if let Some((book, listening, counted)) =
                        active.filter(|(_, _, d)| !d.is_zero())
                    {
                        let start = date_at(last.utc);
                        let mono_ns = elapsed.as_nanos() as u64;
                        let count_ns = counted.as_nanos() as u64;
                        let wall_ns = wall.num_nanoseconds().unwrap_or(0);
                        let utc_at = |ns| {
                            last.utc
                                + chrono::TimeDelta::nanoseconds(
                                    (i128::from(wall_ns) * i128::from(ns) / i128::from(mono_ns))
                                        as i64,
                                )
                        };
                        let end = date_at(utc_at(count_ns));
                        let mut segments = [(start, count_ns), (end, 0)];
                        if start != end {
                            let (mut lo, mut hi) = (0, count_ns);
                            while hi - lo > 1 {
                                let mid = lo + (hi - lo) / 2;
                                if date_at(utc_at(mid)) == start {
                                    lo = mid;
                                } else {
                                    hi = mid;
                                }
                            }
                            segments = [(start, hi), (end, count_ns - hi)];
                        }
                        for (date, ns) in segments.into_iter().filter(|(_, ns)| *ns > 0) {
                            let carry = self
                                .remainder
                                .take()
                                .filter(|(d, id, mode, _)| {
                                    *d == date && id == &book.id && *mode == listening
                                })
                                .map_or(0, |(_, _, _, ns)| ns);
                            let ms = (ns + carry) / 1_000_000;
                            self.remainder =
                                Some((date, book.id.clone(), listening, (ns + carry) % 1_000_000));
                            if ms > 0 {
                                deltas.push(ReadingDelta {
                                    date,
                                    book_id: book.id.clone(),
                                    title: book.title.clone(),
                                    reading_ms: if listening { 0 } else { ms },
                                    listening_ms: if listening { ms } else { 0 },
                                });
                            }
                        }
                    } else {
                        self.remainder = None;
                    }
                }
            }
        }
        self.last = Some(at);
        match signal {
            Some(ActivitySignal::ReaderContext(book)) => {
                if self.reader != book {
                    self.active_until = None;
                }
                self.reader = book;
            }
            Some(ActivitySignal::ReaderActivity) if self.reader.is_some() => {
                self.active_until = Some(at.mono + Duration::from_secs(300))
            }
            Some(ActivitySignal::Playback(book)) => self.playback = book,
            _ => {}
        }
        deltas
    }

    pub fn is_active(&self) -> bool {
        self.reader.is_some() || self.playback.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadingDelta {
    pub date: NaiveDate,
    pub book_id: String,
    pub title: String,
    pub reading_ms: u64,
    pub listening_ms: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeTotals {
    pub reading_ms: u64,
    pub listening_ms: u64,
}

impl TimeTotals {
    pub fn total_ms(&self) -> u64 {
        self.reading_ms.saturating_add(self.listening_ms)
    }

    fn add(&mut self, other: Self) {
        self.reading_ms = self.reading_ms.saturating_add(other.reading_ms);
        self.listening_ms = self.listening_ms.saturating_add(other.listening_ms);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayTotals {
    pub date: NaiveDate,
    pub totals: TimeTotals,
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct BookDay {
    title: String,
    totals: TimeTotals,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookTotals {
    pub book_id: String,
    pub title: String,
    pub totals: TimeTotals,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeeklyReport {
    pub start: NaiveDate,
    pub days: [DayTotals; 7],
    pub active_days: usize,
    pub totals: TimeTotals,
    pub books: Vec<BookTotals>,
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ReadingStats(BTreeMap<NaiveDate, BTreeMap<String, BookDay>>);

impl ReadingStats {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn add(&mut self, delta: ReadingDelta) {
        let totals = TimeTotals {
            reading_ms: delta.reading_ms,
            listening_ms: delta.listening_ms,
        };
        if totals.total_ms() == 0 {
            return;
        }
        let entry = self
            .0
            .entry(delta.date)
            .or_default()
            .entry(delta.book_id)
            .or_default();
        entry.totals.add(totals);
        if !delta.title.trim().is_empty() {
            entry.title = delta.title;
        }
    }

    pub fn merge_from(&mut self, other: &Self) {
        for (&date, books) in &other.0 {
            for (book_id, day) in books {
                self.add(ReadingDelta {
                    date,
                    book_id: book_id.clone(),
                    title: day.title.clone(),
                    reading_ms: day.totals.reading_ms,
                    listening_ms: day.totals.listening_ms,
                });
            }
        }
    }

    pub fn week(&self, date: NaiveDate) -> WeeklyReport {
        let start = date
            .checked_sub_days(Days::new(date.weekday().num_days_from_monday().into()))
            .unwrap_or(NaiveDate::MIN);
        let mut totals = TimeTotals::default();
        let mut active_days = 0;
        let mut book_totals: BTreeMap<String, BookTotals> = BTreeMap::new();
        let days = std::array::from_fn(|i| {
            let date = start.checked_add_days(Days::new(i as u64));
            let mut day = TimeTotals::default();
            if let Some(entries) = date.and_then(|date| self.0.get(&date)) {
                for (id, entry) in entries {
                    if entry.totals.total_ms() == 0 {
                        continue;
                    }
                    let book = book_totals.entry(id.clone()).or_insert_with(|| BookTotals {
                        book_id: id.clone(),
                        title: String::new(),
                        totals: TimeTotals::default(),
                    });
                    if !entry.title.is_empty() {
                        book.title.clone_from(&entry.title);
                    }
                    book.totals.add(entry.totals);
                    day.add(entry.totals);
                }
            }
            totals.add(day);
            active_days += usize::from(day.total_ms() > 0);
            DayTotals {
                date: date.unwrap_or(NaiveDate::MAX),
                totals: day,
            }
        });
        let mut books: Vec<_> = book_totals.into_values().collect();
        books.sort_by(|a, b| {
            b.totals
                .total_ms()
                .cmp(&a.totals.total_ms())
                .then_with(|| a.book_id.cmp(&b.book_id))
        });
        WeeklyReport {
            start,
            days,
            active_days,
            totals,
            books,
        }
    }
}

pub fn format_duration(ms: u64) -> String {
    let minutes = ms / 60_000;
    match (ms, minutes / 60, minutes % 60) {
        (0, _, _) => "0 分钟".into(),
        (_, 0, 0) => "不到 1 分钟".into(),
        (_, 0, minutes) => format!("{minutes} 分钟"),
        (_, hours, 0) => format!("{hours} 小时"),
        (_, hours, minutes) => format!("{hours} 小时 {minutes} 分钟"),
    }
}

#[cfg(test)]
mod tracker_tests {
    use super::*;
    use chrono::{DateTime, FixedOffset, Utc};
    use std::time::{Duration, Instant};

    fn key() -> BookKey {
        BookKey {
            id: "1".into(),
            title: "书".into(),
        }
    }

    fn samples(utc: &str) -> impl Fn(u64) -> Sample {
        let mono = Instant::now();
        let utc = utc.parse::<DateTime<Utc>>().unwrap();
        move |ms| Sample {
            mono: mono + Duration::from_millis(ms),
            utc: utc + chrono::TimeDelta::milliseconds(ms as i64),
        }
    }

    fn day(utc: DateTime<Utc>) -> NaiveDate {
        utc.date_naive()
    }

    #[test]
    fn weekly_reading_expires_and_human_activity_restarts() {
        let s = samples("2026-11-30T12:00:00Z");
        let mut t = ReadingTracker::default();
        t.advance(s(0), Some(ActivitySignal::ReaderContext(Some(key()))), day);
        t.advance(s(0), Some(ActivitySignal::ReaderActivity), day);
        let total: u64 = (1..=301)
            .flat_map(|i| t.advance(s(i * 1000), None, day))
            .map(|d| d.reading_ms)
            .sum();
        assert_eq!(total, 300_000);
        t.advance(s(301_000), Some(ActivitySignal::ReaderActivity), day);
        assert_eq!(
            t.advance(s(302_000), Some(ActivitySignal::ReaderContext(None)), day)[0].reading_ms,
            1000
        );
        assert!(t.advance(s(303_000), None, day).is_empty());
    }

    #[test]
    fn weekly_listening_has_priority_and_counts_in_background() {
        let s = samples("2026-11-30T12:00:00Z");
        let mut t = ReadingTracker::default();
        t.advance(s(0), Some(ActivitySignal::ReaderContext(Some(key()))), day);
        t.advance(s(0), Some(ActivitySignal::ReaderActivity), day);
        let a = t.advance(s(1000), Some(ActivitySignal::Playback(Some(key()))), day);
        let b = t.advance(s(2000), None, day);
        let c = t.advance(s(3000), Some(ActivitySignal::Playback(None)), day);
        let d = t.advance(s(4000), Some(ActivitySignal::ReaderContext(None)), day);
        let e = t.advance(s(4000), Some(ActivitySignal::Playback(Some(key()))), day);
        let f = t.advance(s(5000), Some(ActivitySignal::Playback(None)), day);
        assert_eq!(a[0].reading_ms, 1000);
        assert_eq!((b[0].reading_ms, b[0].listening_ms), (0, 1000));
        assert_eq!((c[0].reading_ms, c[0].listening_ms), (0, 1000));
        assert_eq!(
            (d[0].reading_ms, d[0].listening_ms),
            (1000, 0),
            "remaining active reading window resumes once playback stops"
        );
        assert!(e.is_empty());
        assert_eq!(
            (f[0].reading_ms, f[0].listening_ms),
            (0, 1000),
            "background listening counts without reader context"
        );
        assert!(t.advance(s(6000), None, day).is_empty());
    }

    #[test]
    fn weekly_local_day_boundaries_do_not_use_fixed_days() {
        for (start, offset) in [
            ("2026-11-29T21:59:59.500Z", 2),
            ("2026-03-29T21:59:59.500Z", 2),
        ] {
            let s = samples(start);
            let local = |utc: DateTime<Utc>| {
                let hours = if utc < "2026-03-29T01:00:00Z".parse::<DateTime<Utc>>().unwrap() {
                    1
                } else {
                    offset
                };
                utc.with_timezone(&FixedOffset::east_opt(hours * 3600).unwrap())
                    .date_naive()
            };
            let mut t = ReadingTracker::default();
            t.advance(s(0), Some(ActivitySignal::Playback(Some(key()))), local);
            let deltas = t.advance(s(1000), None, local);
            assert_eq!(
                deltas
                    .iter()
                    .map(|d| (d.date, d.listening_ms))
                    .collect::<Vec<_>>(),
                vec![(local(s(0).utc), 500), (local(s(1000).utc), 500)]
            );
            let mut stats = ReadingStats::default();
            for d in deltas {
                stats.add(d);
            }
            assert_eq!(stats.week(local(s(0).utc)).totals.listening_ms, 500);
            assert_eq!(stats.week(local(s(1000).utc)).totals.listening_ms, 500);
        }
    }

    #[test]
    fn weekly_gap_drops_interval_and_reading_window() {
        let s = samples("2026-11-30T12:00:00Z");
        let mut t = ReadingTracker::default();
        t.advance(s(0), Some(ActivitySignal::ReaderContext(Some(key()))), day);
        t.advance(s(0), Some(ActivitySignal::ReaderActivity), day);
        assert_eq!(t.advance(s(1000), None, day)[0].reading_ms, 1000);
        assert!(t.advance(s(61_000), None, day).is_empty());
        assert!(
            t.advance(s(62_000), Some(ActivitySignal::ReaderActivity), day)
                .is_empty()
        );
        let jumped = |ms| Sample {
            utc: s(ms).utc + chrono::TimeDelta::hours(1),
            ..s(ms)
        };
        assert!(
            t.advance(
                jumped(63_000),
                Some(ActivitySignal::Playback(Some(key()))),
                day
            )
            .is_empty()
        );
        assert_eq!(
            t.advance(jumped(64_000), Some(ActivitySignal::Playback(None)), day)[0].listening_ms,
            1000
        );
        assert!(t.advance(jumped(65_000), None, day).is_empty());
    }

    #[test]
    fn weekly_duration_labels_cover_zero_subminute_and_minute() {
        assert_eq!(format_duration(0), "0 分钟");
        assert_eq!(format_duration(1), "不到 1 分钟");
        assert_eq!(format_duration(59_999), "不到 1 分钟");
        assert_eq!(format_duration(60_000), "1 分钟");
        assert_eq!(format_duration(3_600_000), "1 小时");
        assert_eq!(format_duration(3_900_000), "1 小时 5 分钟");
    }
}
