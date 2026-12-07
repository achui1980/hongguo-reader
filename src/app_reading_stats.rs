use super::ReaderApp;
use crate::reading_stats::{ActivitySignal, BookKey, ReadingTracker, Sample};
use eframe::egui;

#[derive(Default)]
pub(super) struct ReadingActivity {
    tracker: ReadingTracker,
    chapter: Option<(String, String)>,
    playback: Option<(u64, BookKey)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{library::Library, reading_stats::ReadingDelta, worker::WorkerHandle};
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn weekly_restore_changes_tracker_only_on_success() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, _) = mpsc::sync_channel(8);
        let (_, rx) = mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx))
            .with_library(Library::open(dir.path().join("library.json")).unwrap());
        let now = Sample::now();
        let date = now.utc.with_timezone(&chrono::Local).date_naive();
        app.advance_reading_stats(
            now,
            Some(ActivitySignal::ReaderContext(Some(BookKey {
                id: "old".into(),
                title: "旧书".into(),
            }))),
        );
        app.advance_reading_stats(now, Some(ActivitySignal::ReaderActivity));
        let backup_path = dir.path().join("backup.json");
        app.backup_path = backup_path.to_string_lossy().into_owned();
        assert!(!app.restore_reading_backup());
        let next = |at: Sample| Sample {
            mono: at.mono + Duration::from_secs(1),
            utc: at.utc + chrono::TimeDelta::seconds(1),
        };
        app.advance_reading_stats(next(Sample::now()), None);
        assert!(app.library.weekly_report(date).totals.reading_ms > 0);

        let mut backup = Library::default();
        backup.add_reading_delta(ReadingDelta {
            date,
            book_id: "restored".into(),
            title: "备份书".into(),
            reading_ms: 60_000,
            listening_ms: 0,
        });
        backup.export_backup(&backup_path).unwrap();
        assert!(app.restore_reading_backup());
        app.advance_reading_stats(next(Sample::now()), None);
        let report = app.library.weekly_report(date);
        assert_eq!(report.totals.reading_ms, 60_000);
        assert_eq!(report.books.len(), 1);
        assert_eq!(report.books[0].book_id, "restored");
    }
}

impl ReaderApp {
    pub(crate) fn advance_reading_stats(&mut self, at: Sample, signal: Option<ActivitySignal>) {
        for delta in self.reading_stats.tracker.advance(at, signal, |utc| {
            utc.with_timezone(&chrono::Local).date_naive()
        }) {
            self.library.add_reading_delta(delta);
            self.dirty = true;
        }
    }

    pub(crate) fn observe_reader_body(
        &mut self,
        at: Sample,
        visible: bool,
        focused: bool,
        human_scroll: bool,
    ) {
        let body = visible
            .then(|| {
                let book = self.book.as_ref()?;
                let chapter = self.chapters.get(self.selected_index?)?;
                Some((
                    BookKey {
                        id: book.book_id.clone(),
                        title: book.title.clone(),
                    },
                    chapter.item_id.clone(),
                ))
            })
            .flatten();
        let chapter = body
            .as_ref()
            .map(|(book, item)| (book.id.clone(), item.clone()));
        let newly_visible = chapter != self.reading_stats.chapter;
        self.reading_stats.chapter = chapter;
        let context = body.filter(|_| focused).map(|(book, _)| book);
        let activate = context.is_some() && (newly_visible || human_scroll);
        self.advance_reading_stats(at, Some(ActivitySignal::ReaderContext(context)));
        if activate {
            self.advance_reading_stats(at, Some(ActivitySignal::ReaderActivity));
        }
    }

    pub(super) fn end_reader_body(&mut self) {
        let at = self.flush_reading_stats();
        self.observe_reader_body(at, false, false, false);
    }

    pub(super) fn start_reading_audio(&mut self, anchor: usize, ctx: &egui::Context) {
        self.read_aloud.stop();
        self.flush_reading_stats();
        let book = self.book.as_ref().map(|book| BookKey {
            id: book.book_id.clone(),
            title: book.title.clone(),
        });
        let session = self.read_aloud.start(
            &self.plaintext,
            anchor,
            self.library.settings.read_aloud_voice,
            ctx,
        );
        self.reading_stats.playback = session.zip(book);
    }

    pub(super) fn flush_reading_stats(&mut self) -> Sample {
        let (edges, now, _) = self.read_aloud.playback_snapshot();
        for (at, id, playing) in edges {
            if let Some((session, book)) = &self.reading_stats.playback
                && id == *session
            {
                let context = playing.then(|| book.clone());
                self.advance_reading_stats(at, Some(ActivitySignal::Playback(context)));
            }
        }
        self.advance_reading_stats(now, None);
        now
    }

    pub(super) fn restore_reading_backup(&mut self) -> bool {
        self.flush_reading_stats();
        if self
            .library
            .import_backup(std::path::Path::new(&self.backup_path))
            .is_err()
        {
            return false;
        }
        let (_, now, playing) = self.read_aloud.playback_snapshot();
        self.reading_stats.tracker = ReadingTracker::default();
        let book = self
            .reading_stats
            .playback
            .as_ref()
            .filter(|(id, _)| Some(*id) == playing)
            .map(|(_, book)| book.clone());
        self.advance_reading_stats(now, Some(ActivitySignal::Playback(book)));
        true
    }

    #[cfg(test)]
    pub(crate) fn reading_report_for_test(
        &self,
        date: chrono::NaiveDate,
    ) -> crate::reading_stats::WeeklyReport {
        self.library.weekly_report(date)
    }
}
