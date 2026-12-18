use crate::local_reader::PreviewLibrary;
use chrono::{DateTime, Days, Local, NaiveDate, Utc};
use hongguo_reader_demo::reading_stats::{
    ActivitySignal, BookKey, ReadingStats, ReadingTracker, Sample, WeeklyReport, format_duration,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

const TICK_INTERVAL: Duration = Duration::from_secs(1);
const DISK_FLUSH_INTERVAL: Duration = Duration::from_secs(5);
const WEEKDAY_LABELS: [&str; 7] = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"];

#[derive(Default)]
struct ReadingStatsInner {
    tracker: ReadingTracker,
    chapter: Option<(String, String)>,
    playback: Option<(u64, BookKey)>,
    pending_deltas: ReadingStats,
    last_disk_flush: Option<Instant>,
    restore_epoch: u64,
}

#[derive(Default)]
struct TickerState {
    active: bool,
    stopped: bool,
}

#[derive(Default)]
pub struct ReadingStatsSession {
    inner: Mutex<ReadingStatsInner>,
    signal: Arc<(Mutex<TickerState>, Condvar)>,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Drop for ReadingStatsSession {
    fn drop(&mut self) {
        if let Ok(mut ctrl) = self.signal.0.lock() {
            ctrl.stopped = true;
            self.signal.1.notify_all();
        }
        if let Ok(mut worker) = self.worker.lock()
            && let Some(handle) = worker.take()
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
    }
}

fn local_date(utc: DateTime<Utc>) -> NaiveDate {
    utc.with_timezone(&Local).date_naive()
}

fn payload_from_report(report: WeeklyReport, previous_week: bool) -> WeeklyReportPayload {
    let start_date = report.start.format("%Y-%m-%d").to_string();
    let end_date = report.days[6].date.format("%Y-%m-%d").to_string();
    let total_ms = report.totals.total_ms();
    let days = WEEKDAY_LABELS
        .into_iter()
        .zip(report.days)
        .map(|(weekday, day)| {
            let day_total = day.totals.total_ms();
            WeeklyDayPayload {
                weekday,
                date: day.date.format("%Y-%m-%d").to_string(),
                date_mm_dd: day.date.format("%m-%d").to_string(),
                reading_ms: day.totals.reading_ms,
                listening_ms: day.totals.listening_ms,
                total_ms: day_total,
                total_label: format_duration(day_total),
            }
        })
        .collect();
    let books = report
        .books
        .into_iter()
        .map(|book| {
            let book_total = book.totals.total_ms();
            WeeklyBookPayload {
                book_id: book.book_id,
                title: book.title,
                reading_ms: book.totals.reading_ms,
                listening_ms: book.totals.listening_ms,
                total_ms: book_total,
                total_label: format_duration(book_total),
            }
        })
        .collect();
    WeeklyReportPayload {
        previous_week,
        start_date,
        end_date,
        active_days: report.active_days,
        reading_ms: report.totals.reading_ms,
        listening_ms: report.totals.listening_ms,
        total_ms,
        reading_label: format_duration(report.totals.reading_ms),
        listening_label: format_duration(report.totals.listening_ms),
        total_label: format_duration(total_ms),
        days,
        books,
    }
}

impl ReadingStatsSession {
    fn sync_ticker_active(&self, active: bool) {
        if let Ok(mut ctrl) = self.signal.0.lock()
            && ctrl.active != active
        {
            ctrl.active = active;
            self.signal.1.notify_all();
        }
    }
}

impl PreviewLibrary {
    pub fn ensure_reading_stats_ticker(self: &Arc<Self>) {
        let Ok(mut worker) = self.reading_stats.worker.lock() else {
            return;
        };
        if worker.is_some() {
            return;
        }
        let weak = Arc::downgrade(self);
        let signal = Arc::clone(&self.reading_stats.signal);
        if let Ok(handle) = std::thread::Builder::new()
            .name("reading-stats-ticker".into())
            .spawn(move || {
                loop {
                    let should_tick = {
                        let Ok(mut ctrl) = signal.0.lock() else {
                            return;
                        };
                        while !ctrl.stopped && !ctrl.active {
                            ctrl = match signal.1.wait(ctrl) {
                                Ok(guard) => guard,
                                Err(_) => return,
                            };
                        }
                        if ctrl.stopped {
                            return;
                        }
                        let Ok((ctrl, _)) = signal.1.wait_timeout(ctrl, TICK_INTERVAL) else {
                            return;
                        };
                        if ctrl.stopped {
                            return;
                        }
                        ctrl.active
                    };
                    if !should_tick {
                        continue;
                    }
                    let Some(lib) = weak.upgrade() else {
                        return;
                    };
                    lib.background_tick_reading_stats();
                }
            })
        {
            *worker = Some(handle);
        }
    }

    fn background_tick_reading_stats(&self) {
        self.settle_reading_stats_edges();
        let should_flush = self
            .reading_stats
            .inner
            .lock()
            .ok()
            .is_some_and(|guard| {
                !guard.pending_deltas.is_empty()
                    && guard
                        .last_disk_flush
                        .is_none_or(|last| last.elapsed() >= DISK_FLUSH_INTERVAL)
            });
        if should_flush {
            let _ = self.persist_pending_reading_stats();
        }
    }

    pub(super) fn settle_reading_stats_edges(&self) {
        let (edges, now, _) = self.playback_snapshot();
        self.tick_reading_stats_at(now, edges, local_date);
    }

    pub(super) fn bind_reading_stats_playback(&self, session: Option<(u64, BookKey)>) {
        let (edges, now, _) = self.playback_snapshot();
        let active = if let Ok(mut guard) = self.reading_stats.inner.lock() {
            Self::apply_edges_locked(&mut guard, edges, now, local_date);
            guard.playback = session;
            guard.tracker.is_active() || guard.playback.is_some()
        } else {
            false
        };
        self.reading_stats.sync_ticker_active(active);
    }

    #[cfg(test)]
    pub(super) fn bind_playback_session_for_test(&self, session: Option<(u64, BookKey)>) {
        if let Ok(mut guard) = self.reading_stats.inner.lock() {
            guard.playback = session;
        }
    }

    pub(super) fn end_reading_stats_for_book(&self, book_id: &str) {
        let (edges, now, _) = self.playback_snapshot();
        let active = if let Ok(mut guard) = self.reading_stats.inner.lock() {
            Self::apply_edges_locked(&mut guard, edges, now, local_date);
            if guard.chapter.as_ref().is_some_and(|(id, _)| id == book_id) {
                guard.chapter = None;
                for delta in guard.tracker.advance(
                    now,
                    Some(ActivitySignal::ReaderContext(None)),
                    local_date,
                ) {
                    guard.pending_deltas.add(delta);
                }
            }
            if guard
                .playback
                .as_ref()
                .is_some_and(|(_, book)| book.id == book_id)
            {
                guard.playback = None;
                for delta in
                    guard
                        .tracker
                        .advance(now, Some(ActivitySignal::Playback(None)), local_date)
                {
                    guard.pending_deltas.add(delta);
                }
            }
            guard.tracker.is_active() || guard.playback.is_some()
        } else {
            false
        };
        self.reading_stats.sync_ticker_active(active);
        let _ = self.persist_pending_reading_stats();
    }

    pub(super) fn end_reading_stats_if_book_missing(&self) {
        let candidate = self
            .reading_stats
            .inner
            .lock()
            .ok()
            .and_then(|guard| guard.chapter.as_ref().map(|(id, _)| id.clone()));
        let Some(book_id) = candidate else {
            return;
        };
        let Ok(lib) = self.library() else {
            return;
        };
        if !lib.books.iter().any(|saved| saved.book.book_id == book_id) {
            self.end_reading_stats_for_book(&book_id);
        }
    }

    pub(super) fn on_reading_stats_backup_restored(&self) {
        let (_, now, active_id) = self.playback_snapshot();
        let active = if let Ok(mut guard) = self.reading_stats.inner.lock() {
            guard.restore_epoch = guard.restore_epoch.wrapping_add(1);
            guard.pending_deltas = ReadingStats::default();
            guard.tracker = ReadingTracker::default();
            let live_book = guard
                .playback
                .as_ref()
                .filter(|(id, _)| Some(*id) == active_id)
                .map(|(_, book)| book.clone());
            if let Some(book) = live_book {
                for delta in guard.tracker.advance(
                    now,
                    Some(ActivitySignal::Playback(Some(book))),
                    local_date,
                ) {
                    guard.pending_deltas.add(delta);
                }
            } else {
                guard.playback = None;
            }
            guard.tracker.is_active() || guard.playback.is_some()
        } else {
            false
        };
        self.reading_stats.sync_ticker_active(active);
    }

    fn apply_edges_locked(
        guard: &mut ReadingStatsInner,
        edges: Vec<(Sample, u64, bool)>,
        now: Sample,
        date_at: impl Fn(DateTime<Utc>) -> NaiveDate + Copy,
    ) {
        for (at, id, playing) in edges {
            if let Some((session_id, book)) = &guard.playback
                && id == *session_id
            {
                let context = playing.then(|| book.clone());
                for delta in guard
                    .tracker
                    .advance(at, Some(ActivitySignal::Playback(context)), date_at)
                {
                    guard.pending_deltas.add(delta);
                }
            }
        }
        for delta in guard.tracker.advance(now, None, date_at) {
            guard.pending_deltas.add(delta);
        }
    }

    pub(super) fn tick_reading_stats_at(
        &self,
        now: Sample,
        edges: Vec<(Sample, u64, bool)>,
        date_at: impl Fn(DateTime<Utc>) -> NaiveDate + Copy,
    ) {
        let active = if let Ok(mut guard) = self.reading_stats.inner.lock() {
            Self::apply_edges_locked(&mut guard, edges, now, date_at);
            guard.tracker.is_active() || guard.playback.is_some()
        } else {
            false
        };
        self.reading_stats.sync_ticker_active(active);
    }

    pub fn observe_reader_activity(&self, req: ObserveReaderRequest) {
        let (edges, now, _) = self.playback_snapshot();
        if let Ok(mut guard) = self.reading_stats.inner.lock() {
            Self::apply_edges_locked(&mut guard, edges, now, local_date);
        }
        self.observe_reader_activity_at(now, req, local_date);
    }

    pub(super) fn observe_reader_activity_at(
        &self,
        at: Sample,
        req: ObserveReaderRequest,
        date_at: impl Fn(DateTime<Utc>) -> NaiveDate + Copy,
    ) {
        let resolved_title = if req.visible {
            match (
                req.book_id.as_deref(),
                req.book_title.as_deref().map(str::trim),
            ) {
                (_, Some(title)) if !title.is_empty() => Some(title.to_owned()),
                (Some(book_id), _) => self.online_book_title(book_id),
                _ => None,
            }
        } else {
            None
        };
        let body = req
            .visible
            .then(|| {
                let book_id = req.book_id?.trim().to_owned();
                let chapter_id = req.chapter_id?.trim().to_owned();
                if book_id.is_empty() || chapter_id.is_empty() {
                    return None;
                }
                Some((
                    BookKey {
                        id: book_id,
                        title: resolved_title.unwrap_or_default(),
                    },
                    chapter_id,
                ))
            })
            .flatten();

        let active = if let Ok(mut guard) = self.reading_stats.inner.lock() {
            let chapter = body
                .as_ref()
                .map(|(book, item)| (book.id.clone(), item.clone()));
            let newly_visible = chapter != guard.chapter;
            guard.chapter = chapter;
            let context = body.filter(|_| req.focused).map(|(book, _)| book);
            let activate = context.is_some() && (newly_visible || req.human_scroll);
            for delta in guard
                .tracker
                .advance(at, Some(ActivitySignal::ReaderContext(context)), date_at)
            {
                guard.pending_deltas.add(delta);
            }
            if activate {
                for delta in
                    guard
                        .tracker
                        .advance(at, Some(ActivitySignal::ReaderActivity), date_at)
                {
                    guard.pending_deltas.add(delta);
                }
            }
            guard.tracker.is_active() || guard.playback.is_some()
        } else {
            false
        };
        self.reading_stats.sync_ticker_active(active);
    }

    pub(super) fn persist_pending_reading_stats(&self) -> Result<(), String> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let (epoch, staged) = {
            let mut guard = self
                .reading_stats
                .inner
                .lock()
                .map_err(|_| "无法访问阅读统计会话")?;
            if guard.pending_deltas.is_empty() {
                guard.last_disk_flush = Some(Instant::now());
                return Ok(());
            }
            (
                guard.restore_epoch,
                std::mem::take(&mut guard.pending_deltas),
            )
        };

        let result = store.update(|raw| {
            let mut stats: ReadingStats = match raw.get("reading_stats") {
                None | Some(Value::Null) => ReadingStats::default(),
                Some(existing) => serde_json::from_value(existing.clone())
                    .map_err(|e| format!("阅读统计记录格式异常：{e}"))?,
            };
            stats.merge_from(&staged);
            if !stats.is_empty() {
                raw["reading_stats"] = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
            }
            Ok(())
        });

        match result {
            Ok(()) => {
                if let Ok(mut guard) = self.reading_stats.inner.lock() {
                    guard.last_disk_flush = Some(Instant::now());
                }
                Ok(())
            }
            Err(error) => {
                if let Ok(mut guard) = self.reading_stats.inner.lock()
                    && guard.restore_epoch == epoch
                {
                    let mut combined = staged;
                    combined.merge_from(&guard.pending_deltas);
                    guard.pending_deltas = combined;
                }
                Err(error)
            }
        }
    }

    pub fn reading_stats_flush(&self) -> Result<(), String> {
        self.settle_reading_stats_edges();
        self.persist_pending_reading_stats()
    }

    pub(super) fn weekly_report_for_date(
        &self,
        today: NaiveDate,
        previous_week: bool,
        now: Sample,
        date_at: impl Fn(DateTime<Utc>) -> NaiveDate + Copy,
    ) -> Result<WeeklyReportPayload, String> {
        self.tick_reading_stats_at(now, Vec::new(), date_at);
        let _ = self.persist_pending_reading_stats();
        let mut stats = self.library()?.reading_stats().clone();
        if let Ok(guard) = self.reading_stats.inner.lock() {
            stats.merge_from(&guard.pending_deltas);
        }
        let target = if previous_week {
            today.checked_sub_days(Days::new(7)).unwrap_or(today)
        } else {
            today
        };
        Ok(payload_from_report(stats.week(target), previous_week))
    }

    pub fn reading_weekly_report(&self, previous_week: bool) -> Result<WeeklyReportPayload, String> {
        let (edges, now, _) = self.playback_snapshot();
        self.tick_reading_stats_at(now, edges, local_date);
        let today = local_date(now.utc);
        self.weekly_report_for_date(today, previous_week, now, local_date)
    }
}

#[tauri::command]
pub async fn observe_reader_activity(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    request: ObserveReaderRequest,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    library.ensure_reading_stats_ticker();
    tauri::async_runtime::spawn_blocking(move || {
        library.observe_reader_activity(request);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn reading_stats_flush(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<(), String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.reading_stats_flush())
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn reading_weekly_report(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    previous_week: Option<bool>,
) -> Result<WeeklyReportPayload, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.reading_weekly_report(previous_week.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObserveReaderRequest {
    pub visible: bool,
    pub focused: bool,
    #[serde(default)]
    pub book_id: Option<String>,
    #[serde(default)]
    pub book_title: Option<String>,
    #[serde(default)]
    pub chapter_id: Option<String>,
    #[serde(default)]
    pub human_scroll: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WeeklyDayPayload {
    pub weekday: &'static str,
    pub date: String,
    pub date_mm_dd: String,
    pub reading_ms: u64,
    pub listening_ms: u64,
    pub total_ms: u64,
    pub total_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WeeklyBookPayload {
    pub book_id: String,
    pub title: String,
    pub reading_ms: u64,
    pub listening_ms: u64,
    pub total_ms: u64,
    pub total_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WeeklyReportPayload {
    pub previous_week: bool,
    pub start_date: String,
    pub end_date: String,
    pub active_days: usize,
    pub reading_ms: u64,
    pub listening_ms: u64,
    pub total_ms: u64,
    pub reading_label: String,
    pub listening_label: String,
    pub total_label: String,
    pub days: Vec<WeeklyDayPayload>,
    pub books: Vec<WeeklyBookPayload>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_aloud_bridge::ReadAloudStartRequest;
    use chrono::{DateTime, Utc};
    use hongguo_reader_demo::{
        library::Library,
        local_books::{ImportInput, commit_book, prepare_book},
        read_aloud::{ReadAloud, SpeechBackend, SpeechOutput, SpeechSink, Status, Voice},
        reading_stats::BookKey,
    };
    use serde_json::{Value, json};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    };

    fn local_fixture() -> (tempfile::TempDir, String, String, String) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("sample.txt");
        std::fs::write(
            &source,
            "第一章 起点\n\n第一段文字。\n\n第二章 渡口\n\n第二段文字。\n",
        )
        .unwrap();
        let draft = prepare_book(ImportInput::File(source)).unwrap();
        let ch1 = draft.parsed.chapters[0].item_id.clone();
        let ch2 = draft.parsed.chapters[1].item_id.clone();
        let imported = commit_book(dir.path(), draft, "雾渡手记".into()).unwrap();
        let id = imported.book.book_id.clone();
        let mut library = Library::open(dir.path().join("library.json")).unwrap();
        library.register_local(imported.book, imported.format);
        library.save().unwrap();
        (dir, id, ch1, ch2)
    }

    fn sample_clock(utc: &str) -> impl Fn(u64) -> Sample {
        let mono = Instant::now();
        let utc = utc.parse::<DateTime<Utc>>().unwrap();
        move |ms| Sample {
            mono: mono + Duration::from_millis(ms),
            utc: utc + chrono::TimeDelta::milliseconds(ms as i64),
        }
    }

    fn utc_day(utc: DateTime<Utc>) -> NaiveDate {
        utc.date_naive()
    }

    #[test]
    fn weekly_programmatic_scroll_and_refocus_do_not_activate() {
        let (dir, book_id, ch1, ch2) = local_fixture();
        let lib = PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        let at = sample_clock("2026-11-30T10:00:00Z");
        let day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        // Initial foreground chapter load starts the 5-minute window.
        lib.observe_reader_activity_at(
            at(0),
            ObserveReaderRequest {
                visible: true,
                focused: true,
                book_id: Some(book_id.clone()),
                book_title: Some("雾渡手记".into()),
                chapter_id: Some(ch1.clone()),
                human_scroll: false,
            },
            utc_day,
        );
        lib.tick_reading_stats_at(at(1_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(day, false, at(1_000), utc_day)
                .unwrap()
                .reading_ms,
            1_000
        );

        // Window loses focus -> ends window immediately.
        lib.observe_reader_activity_at(
            at(1_000),
            ObserveReaderRequest {
                visible: true,
                focused: false,
                book_id: Some(book_id.clone()),
                book_title: Some("雾渡手记".into()),
                chapter_id: Some(ch1.clone()),
                human_scroll: false,
            },
            utc_day,
        );
        lib.tick_reading_stats_at(at(2_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(day, false, at(2_000), utc_day)
                .unwrap()
                .reading_ms,
            1_000
        );

        // Refocus + programmatic scroll (human_scroll = false) must NOT resume counting.
        lib.observe_reader_activity_at(
            at(2_000),
            ObserveReaderRequest {
                visible: true,
                focused: true,
                book_id: Some(book_id.clone()),
                book_title: Some("雾渡手记".into()),
                chapter_id: Some(ch1.clone()),
                human_scroll: false,
            },
            utc_day,
        );
        lib.tick_reading_stats_at(at(3_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(day, false, at(3_000), utc_day)
                .unwrap()
                .reading_ms,
            1_000
        );

        // Real human scroll resumes counting.
        lib.observe_reader_activity_at(
            at(3_000),
            ObserveReaderRequest {
                visible: true,
                focused: true,
                book_id: Some(book_id.clone()),
                book_title: Some("雾渡手记".into()),
                chapter_id: Some(ch1),
                human_scroll: true,
            },
            utc_day,
        );
        lib.tick_reading_stats_at(at(4_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(day, false, at(4_000), utc_day)
                .unwrap()
                .reading_ms,
            2_000
        );

        // Chapter loading (visible = false) stops counting; new chapter ready activates again.
        lib.observe_reader_activity_at(
            at(4_000),
            ObserveReaderRequest {
                visible: false,
                focused: true,
                ..Default::default()
            },
            utc_day,
        );
        lib.tick_reading_stats_at(at(5_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(day, false, at(5_000), utc_day)
                .unwrap()
                .reading_ms,
            2_000
        );

        lib.observe_reader_activity_at(
            at(5_000),
            ObserveReaderRequest {
                visible: true,
                focused: true,
                book_id: Some(book_id),
                book_title: Some("雾渡手记".into()),
                chapter_id: Some(ch2),
                human_scroll: false,
            },
            utc_day,
        );
        lib.tick_reading_stats_at(at(6_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(day, false, at(6_000), utc_day)
                .unwrap()
                .reading_ms,
            3_000
        );
    }

    #[test]
    fn weekly_stale_playback_end_cannot_stop_new_book() {
        let (dir, _, _, _) = local_fixture();
        let lib = PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        let at = sample_clock("2026-11-30T10:00:00Z");
        let day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        let book_a = BookKey {
            id: "book-a".into(),
            title: "甲书".into(),
        };
        let book_b = BookKey {
            id: "book-b".into(),
            title: "乙书".into(),
        };

        lib.bind_playback_session_for_test(Some((1, book_a)));
        lib.tick_reading_stats_at(at(0), vec![(at(0), 1, true)], utc_day);
        lib.tick_reading_stats_at(at(1_000), vec![(at(1_000), 1, false)], utc_day);

        // Start session 2 on Book B, then deliver a stale end event from session 1.
        lib.bind_playback_session_for_test(Some((2, book_b)));
        lib.tick_reading_stats_at(
            at(1_500),
            vec![(at(1_000), 2, true), (at(1_200), 1, false)],
            utc_day,
        );
        lib.tick_reading_stats_at(at(2_000), Vec::new(), utc_day);

        let report = lib
            .weekly_report_for_date(day, false, at(2_000), utc_day)
            .unwrap();
        assert_eq!(report.listening_ms, 2_000);
        assert_eq!(report.books.len(), 2);
        assert_eq!(report.books[0].book_id, "book-a");
        assert_eq!(report.books[0].listening_ms, 1_000);
        assert_eq!(report.books[1].book_id, "book-b");
        assert_eq!(report.books[1].listening_ms, 1_000);
    }

    #[test]
    fn weekly_save_failure_retains_in_memory_deltas_and_preserves_unknown_fields() {
        let (dir, book_id, ch1, _) = local_fixture();
        let path = dir.path().join("library.json");
        let mut raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw["groups"] = json!(["常读"]);
        raw["settings"]["ai"] = json!({"provider": "local"});
        std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();

        let lib = PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        let at = sample_clock("2026-11-30T10:00:00Z");
        let day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        lib.observe_reader_activity_at(
            at(0),
            ObserveReaderRequest {
                visible: true,
                focused: true,
                book_id: Some(book_id.clone()),
                book_title: Some("雾渡手记".into()),
                chapter_id: Some(ch1),
                human_scroll: false,
            },
            utc_day,
        );
        lib.tick_reading_stats_at(at(65_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(day, false, at(65_000), utc_day)
                .unwrap()
                .reading_ms,
            0,
            "65s gap (>3s) must be dropped"
        );
        lib.observe_reader_activity_at(
            at(65_000),
            ObserveReaderRequest {
                visible: true,
                focused: true,
                book_id: Some(book_id.clone()),
                book_title: Some("雾渡手记".into()),
                chapter_id: Some("local-chapter:0".into()),
                human_scroll: true,
            },
            utc_day,
        );
        lib.tick_reading_stats_at(at(66_500), Vec::new(), utc_day);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(dir.path()).unwrap().permissions();
            perms.set_mode(0o555);
            std::fs::set_permissions(dir.path(), perms).unwrap();
        }
        assert!(lib.reading_stats_flush().is_err());

        // In-memory pending deltas must still be visible when disk flush fails!
        let in_memory_report = lib
            .weekly_report_for_date(day, false, at(66_500), utc_day)
            .unwrap();
        assert_eq!(in_memory_report.reading_ms, 1_500);
        assert_eq!(in_memory_report.total_label, "不到 1 分钟");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(dir.path()).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(dir.path(), perms).unwrap();
        }

        lib.reading_stats_flush().unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["groups"], json!(["常读"]));
        assert_eq!(saved["settings"]["ai"], json!({"provider": "local"}));
        assert_eq!(
            saved["reading_stats"]["2026-11-30"][&book_id]["totals"]["reading_ms"],
            json!(1_500)
        );
        drop(lib);

        let reopened = PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        let reopened_report = reopened
            .weekly_report_for_date(day, false, at(67_000), utc_day)
            .unwrap();
        assert_eq!(reopened_report.reading_ms, 1_500);
    }

    #[test]
    fn weekly_restore_changes_tracker_only_on_success_and_removal_retains_snapshot() {
        let (dir, book_id, ch1, _) = local_fixture();
        let backup_dir = tempfile::tempdir().unwrap();
        let backup_path = backup_dir.path().join("weekly-backup.json");
        let legacy_path = backup_dir.path().join("legacy-backup.json");
        let missing_path = backup_dir.path().join("missing.json");

        let lib = PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        let at = sample_clock("2026-11-24T10:00:00Z"); // Tuesday of previous week relative to 2026-11-30
        let this_monday = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();

        lib.observe_reader_activity_at(
            at(0),
            ObserveReaderRequest {
                visible: true,
                focused: true,
                book_id: Some(book_id.clone()),
                book_title: Some("雾渡手记".into()),
                chapter_id: Some(ch1.clone()),
                human_scroll: false,
            },
            utc_day,
        );
        for step in 1..=60 {
            lib.tick_reading_stats_at(at(step * 1_000), Vec::new(), utc_day);
        }

        // Export backup flushes pending deltas first.
        lib.export_library_backup(&backup_path.to_string_lossy())
            .unwrap();

        // Removing the book from shelf must keep its title snapshot in historical reports!
        lib.shelf_remove_book(&book_id).unwrap();
        assert!(lib.shelf().unwrap().books.is_empty());
        let prev_week = lib
            .weekly_report_for_date(this_monday, true, at(60_000), utc_day)
            .unwrap();
        assert_eq!(prev_week.start_date, "2026-11-23");
        assert_eq!(prev_week.end_date, "2026-11-29");
        assert_eq!(prev_week.total_label, "1 分钟");
        assert_eq!(prev_week.books.len(), 1);
        assert_eq!(prev_week.books[0].title, "雾渡手记");

        // Current week is empty -> active_days == 0.
        let curr_week = lib
            .weekly_report_for_date(this_monday, false, at(60_000), utc_day)
            .unwrap();
        assert_eq!(curr_week.active_days, 0);
        assert_eq!(curr_week.days.len(), 7);
        assert_eq!(curr_week.days[0].weekday, "周一");
        assert_eq!(curr_week.days[6].weekday, "周日");

        // Start a new reading session after at(60_000).mono; a FAILED restore must NOT drop it!
        let base_mono = at(70_000).mono;
        let base_utc = "2026-11-30T10:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let now2 = |ms: u64| Sample {
            mono: base_mono + Duration::from_millis(ms),
            utc: base_utc + chrono::TimeDelta::milliseconds(ms as i64),
        };
        lib.observe_reader_activity_at(
            now2(0),
            ObserveReaderRequest {
                visible: true,
                focused: true,
                book_id: Some("temp-book".into()),
                book_title: Some("临时书".into()),
                chapter_id: Some("c1".into()),
                human_scroll: false,
            },
            utc_day,
        );
        assert!(
            lib.restore_library_backup(&missing_path.to_string_lossy())
                .is_err()
        );
        lib.tick_reading_stats_at(now2(1_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(this_monday, false, now2(1_000), utc_day)
                .unwrap()
                .reading_ms,
            1_000
        );

        // Successful restore replaces stats with backup's stats and clears pre-restore window.
        lib.restore_library_backup(&backup_path.to_string_lossy())
            .unwrap();
        lib.tick_reading_stats_at(now2(2_000), Vec::new(), utc_day);
        assert_eq!(
            lib.weekly_report_for_date(this_monday, false, now2(2_000), utc_day)
                .unwrap()
                .reading_ms,
            0
        );
        assert_eq!(
            lib.weekly_report_for_date(this_monday, true, now2(2_000), utc_day)
                .unwrap()
                .reading_ms,
            60_000
        );

        // Legacy backup without reading_stats loads as empty stats.
        std::fs::write(
            &legacy_path,
            br#"{"format":"qidu-library","version":1,"library":{"settings":{},"books":[]}}"#,
        )
        .unwrap();
        lib.restore_library_backup(&legacy_path.to_string_lossy())
            .unwrap();
        assert_eq!(
            lib.weekly_report_for_date(this_monday, true, now2(3_000), utc_day)
                .unwrap()
                .total_ms,
            0
        );
    }

    #[test]
    fn weekly_background_ticker_advances_headless_read_aloud_without_frontend_polling() {
        struct HoldSink(Arc<AtomicBool>);
        impl SpeechSink for HoldSink {
            fn play(&self) {}
            fn pause(&self) {}
            fn stop(&self) {
                self.0.store(true, Ordering::Release);
            }
            fn empty(&self) -> bool {
                self.0.load(Ordering::Acquire)
            }
            fn set_speed(&self, _speed: f32, _restart: bool) -> Result<(), String> {
                Ok(())
            }
        }
        struct HoldOutput(Arc<AtomicBool>);
        impl SpeechOutput for HoldOutput {
            type Audio = ();
            type Sink = HoldSink;
            fn open_sink(&mut self, (): ()) -> Result<Self::Sink, String> {
                Ok(HoldSink(Arc::clone(&self.0)))
            }
        }
        struct HoldBackend(Arc<AtomicBool>);
        impl SpeechBackend for HoldBackend {
            type Output = HoldOutput;
            fn synthesize(
                &self,
                _text: &str,
                _voice: Voice,
                _interrupted: &(dyn Fn() -> bool + Send + Sync),
            ) -> Result<(), String> {
                Ok(())
            }
            fn create_output(&self) -> Self::Output {
                HoldOutput(Arc::clone(&self.0))
            }
        }

        let (dir, book_id, ch1, _) = local_fixture();
        let lib = Arc::new(PreviewLibrary::open(Some(dir.path()), &[]).unwrap());
        let done = Arc::new(AtomicBool::new(false));
        lib.replace_read_aloud_for_test(ReadAloud::with_backend(HoldBackend(Arc::clone(&done))));
        lib.ensure_reading_stats_ticker();

        lib.read_aloud_start(ReadAloudStartRequest {
            book_id: book_id.clone(),
            chapter_id: ch1,
            origin: Some("local".into()),
            anchor: 0,
            voice: Some("xiaoxiao".into()),
        })
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while lib.read_aloud_state().unwrap().status != Status::Playing
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(lib.read_aloud_state().unwrap().status, Status::Playing);

        // Do NOT call any frontend polling IPC for 1.15s — background ticker must sample!
        std::thread::sleep(Duration::from_millis(1150));
        lib.read_aloud_stop().unwrap();

        let report = lib.reading_weekly_report(false).unwrap();
        assert!(
            report.listening_ms >= 900,
            "expected background ticker to accumulate listening_ms >= 900, got {}",
            report.listening_ms
        );
        assert_eq!(report.books[0].book_id, book_id);
        assert_eq!(report.books[0].title, "雾渡手记");
    }
}
