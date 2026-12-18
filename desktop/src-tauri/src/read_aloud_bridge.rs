use crate::local_reader::PreviewLibrary;
use hongguo_reader_demo::read_aloud::{ReadAloud, SleepTimer, Status, Voice};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

#[derive(Default)]
pub struct ReadAloudSession {
    generation: AtomicU64,
    inner: Mutex<ReadAloudInner>,
}

#[derive(Default)]
struct ReadAloudInner {
    target: Option<(String, String)>,
    pending: Option<(u64, String, String)>,
    error_target: Option<(String, String)>,
    reader: ReadAloud,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SpokenRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VoiceOption {
    pub id: &'static str,
    pub label: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReadAloudOptions {
    pub supported: bool,
    pub voices: Vec<VoiceOption>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReadAloudSnapshot {
    pub supported: bool,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub book_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chapter_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_range: Option<SpokenRange>,
    pub sleep_timer: SleepTimer,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_remaining_secs: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadAloudStartRequest {
    pub book_id: String,
    pub chapter_id: String,
    #[serde(default)]
    pub origin: Option<String>,
    pub anchor: usize,
    #[serde(default)]
    pub voice: Option<String>,
}

impl PreviewLibrary {
    #[cfg(test)]
    pub(super) fn replace_read_aloud_for_test(&self, reader: ReadAloud) {
        let mut guard = self.read_aloud.inner.lock().unwrap();
        self.read_aloud.generation.fetch_add(1, Ordering::AcqRel);
        guard.target = None;
        guard.pending = None;
        guard.error_target = None;
        guard.reader = reader;
    }

    pub fn read_aloud_options() -> ReadAloudOptions {
        ReadAloudOptions {
            supported: ReadAloud::SUPPORTED,
            voices: Voice::ALL
                .into_iter()
                .map(|voice| VoiceOption {
                    id: voice.id(),
                    label: voice.label(),
                })
                .collect(),
        }
    }

    pub(super) fn playback_snapshot(
        &self,
    ) -> (
        Vec<(hongguo_reader_demo::reading_stats::Sample, u64, bool)>,
        hongguo_reader_demo::reading_stats::Sample,
        Option<u64>,
    ) {
        if let Ok(guard) = self.read_aloud.inner.lock() {
            guard.reader.playback_snapshot()
        } else {
            (
                Vec::new(),
                hongguo_reader_demo::reading_stats::Sample::now(),
                None,
            )
        }
    }

    pub(super) fn stop_read_aloud_if_not_chapter(&self, book_id: &str, chapter_id: &str) {
        let mut stopped = false;
        if let Ok(mut guard) = self.read_aloud.inner.lock() {
            if guard
                .pending
                .as_ref()
                .is_some_and(|(_, b, c)| b != book_id || c != chapter_id)
            {
                self.read_aloud.generation.fetch_add(1, Ordering::AcqRel);
                guard.pending = None;
            }
            if guard
                .target
                .as_ref()
                .is_some_and(|(b, c)| b != book_id || c != chapter_id)
            {
                self.read_aloud.generation.fetch_add(1, Ordering::AcqRel);
                guard.reader.stop();
                guard.target = None;
                stopped = true;
            }
            if guard
                .error_target
                .as_ref()
                .is_some_and(|(b, c)| b != book_id || c != chapter_id)
            {
                guard.reader.error = None;
                guard.error_target = None;
            }
        }
        if stopped {
            self.settle_reading_stats_edges();
        }
    }

    pub(super) fn stop_read_aloud_for_book(&self, book_id: &str) {
        let mut stopped = false;
        if let Ok(mut guard) = self.read_aloud.inner.lock() {
            if guard.pending.as_ref().is_some_and(|(_, b, _)| b == book_id) {
                self.read_aloud.generation.fetch_add(1, Ordering::AcqRel);
                guard.pending = None;
            }
            if guard.target.as_ref().is_some_and(|(b, _)| b == book_id) {
                self.read_aloud.generation.fetch_add(1, Ordering::AcqRel);
                guard.reader.stop();
                guard.target = None;
                stopped = true;
            }
            if guard
                .error_target
                .as_ref()
                .is_some_and(|(b, _)| b == book_id)
            {
                guard.reader.error = None;
                guard.error_target = None;
            }
        }
        if stopped {
            self.settle_reading_stats_edges();
        }
    }

    pub(super) fn stop_read_aloud_if_book_missing(&self) {
        let candidates: Vec<String> = self
            .read_aloud
            .inner
            .lock()
            .ok()
            .map(|guard| {
                [
                    guard.pending.as_ref().map(|(_, b, _)| b.clone()),
                    guard.target.as_ref().map(|(b, _)| b.clone()),
                    guard.error_target.as_ref().map(|(b, _)| b.clone()),
                ]
                .into_iter()
                .flatten()
                .collect()
            })
            .unwrap_or_default();
        if candidates.is_empty() {
            return;
        }
        let Ok(lib) = self.library() else { return };
        for book_id in candidates {
            if !lib.books.iter().any(|saved| saved.book.book_id == book_id) {
                self.stop_read_aloud_for_book(&book_id);
            }
        }
    }

    pub(super) fn stop_read_aloud_all(&self) {
        if let Ok(mut guard) = self.read_aloud.inner.lock() {
            self.read_aloud.generation.fetch_add(1, Ordering::AcqRel);
            guard.reader.stop();
            guard.target = None;
            guard.pending = None;
            guard.error_target = None;
        }
        self.settle_reading_stats_edges();
    }

    fn snapshot_locked(inner: &mut ReadAloudInner, now: Instant) -> ReadAloudSnapshot {
        inner.reader.poll_at(now);
        let status = inner.reader.status();
        if status == Status::Idle {
            if inner.reader.error.is_some() && inner.error_target.is_none() {
                inner.error_target = inner.target.clone();
            }
            inner.target = None;
        }
        if inner.reader.error.is_none() {
            inner.error_target = None;
        }
        let (book_id, chapter_id) = match &inner.target {
            Some((b, c)) => (Some(b.clone()), Some(c.clone())),
            None => (None, None),
        };
        let active_range = inner.reader.active_range().map(|range| SpokenRange {
            start: range.start,
            end: range.end,
        });
        let sleep_remaining_secs = inner
            .reader
            .sleep_remaining(now)
            .map(|remaining| remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0));
        ReadAloudSnapshot {
            supported: ReadAloud::SUPPORTED,
            status,
            book_id,
            chapter_id,
            active_range,
            sleep_timer: inner.reader.sleep_timer(),
            sleep_remaining_secs,
            error: inner.reader.error.clone(),
        }
    }

    pub fn read_aloud_state(&self) -> Result<ReadAloudSnapshot, String> {
        self.read_aloud_state_at(Instant::now())
    }

    pub fn read_aloud_state_at(&self, now: Instant) -> Result<ReadAloudSnapshot, String> {
        let snap = {
            let mut guard = self
                .read_aloud
                .inner
                .lock()
                .map_err(|_| "无法访问听书状态")?;
            Self::snapshot_locked(&mut guard, now)
        };
        if snap.status == Status::Idle {
            self.settle_reading_stats_edges();
        }
        Ok(snap)
    }

    pub fn read_aloud_start(
        &self,
        req: ReadAloudStartRequest,
    ) -> Result<ReadAloudSnapshot, String> {
        if self.root.is_none() {
            return Err("尚未连接预览书库".into());
        }
        let explicit_voice = match &req.voice {
            Some(id) => Some(Voice::parse_id(id).ok_or("不支持的朗读音色")?),
            None => None,
        };
        let ticket = {
            let mut guard = self
                .read_aloud
                .inner
                .lock()
                .map_err(|_| "无法访问听书状态")?;
            let ticket = self
                .read_aloud
                .generation
                .fetch_add(1, Ordering::AcqRel)
                .saturating_add(1);
            guard.pending = Some((ticket, req.book_id.clone(), req.chapter_id.clone()));
            ticket
        };
        let voice = match explicit_voice {
            Some(voice) => voice,
            None => self.library()?.settings.read_aloud_voice,
        };
        let (book_title, text) = match req.origin.as_deref().unwrap_or("local") {
            "hongguo" => (
                self.online_book_title(&req.book_id).unwrap_or_default(),
                self.online_loaded_chapter_text(&req.book_id, &req.chapter_id)?,
            ),
            "local" => self.with_local_book(&req.book_id, |saved, parsed| {
                parsed
                    .chapters
                    .iter()
                    .find(|chapter| chapter.item_id == req.chapter_id)
                    .map(|chapter| (saved.book.title.clone(), chapter.text.clone()))
                    .ok_or_else(|| "找不到可阅读的章节".into())
            })?,
            _ => return Err("不支持的书籍来源".into()),
        };
        self.settle_reading_stats_edges();
        let speed = self.library()?.settings.read_aloud_speed;
        let now = Instant::now();
        let (session_id, snap) = {
            let mut guard = self
                .read_aloud
                .inner
                .lock()
                .map_err(|_| "无法访问听书状态")?;
            if self.read_aloud.generation.load(Ordering::Acquire) != ticket {
                return Ok(Self::snapshot_locked(&mut guard, now));
            }
            guard.pending = None;
            guard.target = Some((req.book_id.clone(), req.chapter_id.clone()));
            guard.error_target = Some((req.book_id.clone(), req.chapter_id));
            let session_id = guard
                .reader
                .start_with_speed(&text, req.anchor, voice, speed);
            (session_id, Self::snapshot_locked(&mut guard, now))
        };
        self.bind_reading_stats_playback(session_id.map(|id| {
            (
                id,
                hongguo_reader_demo::reading_stats::BookKey {
                    id: req.book_id,
                    title: book_title,
                },
            )
        }));
        Ok(snap)
    }

    pub fn read_aloud_toggle_pause(&self) -> Result<ReadAloudSnapshot, String> {
        let now = Instant::now();
        let mut guard = self
            .read_aloud
            .inner
            .lock()
            .map_err(|_| "无法访问听书状态")?;
        guard.reader.toggle_pause();
        Ok(Self::snapshot_locked(&mut guard, now))
    }

    pub fn read_aloud_set_voice(&self, voice_id: &str) -> Result<ReadAloudSnapshot, String> {
        let voice = Voice::parse_id(voice_id).ok_or("不支持的朗读音色")?;
        let now = Instant::now();
        let mut guard = self
            .read_aloud
            .inner
            .lock()
            .map_err(|_| "无法访问听书状态")?;
        guard.reader.set_voice(voice);
        Ok(Self::snapshot_locked(&mut guard, now))
    }

    pub fn read_aloud_set_speed(&self, speed: f32) -> Result<ReadAloudSnapshot, String> {
        let now = Instant::now();
        let mut guard = self
            .read_aloud
            .inner
            .lock()
            .map_err(|_| "无法访问听书状态")?;
        guard.reader.set_speed(speed)?;
        Ok(Self::snapshot_locked(&mut guard, now))
    }

    pub fn read_aloud_set_sleep_timer(
        &self,
        timer: SleepTimer,
        now: Instant,
    ) -> Result<ReadAloudSnapshot, String> {
        let mut guard = self
            .read_aloud
            .inner
            .lock()
            .map_err(|_| "无法访问听书状态")?;
        guard.reader.set_sleep_timer(timer, now);
        Ok(Self::snapshot_locked(&mut guard, now))
    }

    pub fn read_aloud_stop(&self) -> Result<ReadAloudSnapshot, String> {
        let now = Instant::now();
        let snap = {
            let mut guard = self
                .read_aloud
                .inner
                .lock()
                .map_err(|_| "无法访问听书状态")?;
            self.read_aloud.generation.fetch_add(1, Ordering::AcqRel);
            guard.reader.stop();
            guard.target = None;
            guard.pending = None;
            guard.error_target = None;
            Self::snapshot_locked(&mut guard, now)
        };
        self.settle_reading_stats_edges();
        Ok(snap)
    }
}

#[tauri::command]
pub fn read_aloud_options() -> ReadAloudOptions {
    PreviewLibrary::read_aloud_options()
}

#[tauri::command]
pub async fn read_aloud_state(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<ReadAloudSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.read_aloud_state())
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_aloud_start(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    request: ReadAloudStartRequest,
) -> Result<ReadAloudSnapshot, String> {
    let library = state.inner().clone()?;
    library.ensure_reading_stats_ticker();
    tauri::async_runtime::spawn_blocking(move || library.read_aloud_start(request))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_aloud_toggle_pause(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<ReadAloudSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.read_aloud_toggle_pause())
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_aloud_set_voice(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    voice: String,
) -> Result<ReadAloudSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.read_aloud_set_voice(&voice))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_aloud_set_speed(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    speed: f32,
) -> Result<ReadAloudSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.read_aloud_set_speed(speed))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_aloud_set_sleep_timer(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    timer: SleepTimer,
) -> Result<ReadAloudSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.read_aloud_set_sleep_timer(timer, Instant::now())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn read_aloud_stop(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<ReadAloudSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.read_aloud_stop())
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::{
        library::Library,
        local_books::{ImportInput, commit_book, prepare_book},
        model::{Book, ChapterItem},
        read_aloud::{SpeechBackend, SpeechOutput, SpeechSink},
        worker::{WorkerCommand, WorkerEvent, WorkerHandle, WorkerRequest, WorkerResult},
    };
    use std::{
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::Duration,
    };

    struct ControlledSink(Arc<AtomicBool>);
    impl SpeechSink for ControlledSink {
        fn play(&self) {}
        fn pause(&self) {}
        fn stop(&self) {
            self.0.store(true, Ordering::Relaxed);
        }
        fn empty(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
        fn set_speed(&self, _speed: f32, _restart: bool) -> Result<(), String> {
            Ok(())
        }
    }

    struct ControlledOutput(Arc<Mutex<Vec<(String, Voice, Arc<AtomicBool>)>>>);
    impl SpeechOutput for ControlledOutput {
        type Audio = (String, Voice);
        type Sink = ControlledSink;

        fn open_sink(&mut self, (text, voice): Self::Audio) -> Result<Self::Sink, String> {
            let done = Arc::new(AtomicBool::new(false));
            self.0
                .lock()
                .unwrap()
                .push((text, voice, Arc::clone(&done)));
            Ok(ControlledSink(done))
        }
    }

    #[derive(Clone)]
    struct ControlledBackend {
        gates: Arc<Mutex<Vec<(String, Voice, Arc<AtomicBool>)>>>,
        fail_message: Arc<Mutex<Option<String>>>,
    }
    impl SpeechBackend for ControlledBackend {
        type Output = ControlledOutput;

        fn synthesize(
            &self,
            text: &str,
            voice: Voice,
            _interrupted: &(dyn Fn() -> bool + Send + Sync),
        ) -> Result<(String, Voice), String> {
            if let Some(err) = self.fail_message.lock().unwrap().clone() {
                return Err(err);
            }
            Ok((text.to_owned(), voice))
        }

        fn create_output(&self) -> Self::Output {
            ControlledOutput(Arc::clone(&self.gates))
        }
    }

    fn wait_for_playing(preview: &PreviewLibrary) -> ReadAloudSnapshot {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let state = preview.read_aloud_state().unwrap();
            if state.status == Status::Playing {
                return state;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for playing state");
    }

    #[test]
    fn local_and_online_read_aloud_controls_and_lifecycle_auto_stop() {
        let options = PreviewLibrary::read_aloud_options();
        assert_eq!(options.supported, ReadAloud::SUPPORTED);
        assert_eq!(options.voices.len(), 6);
        assert_eq!(options.voices[0].id, "xiaoxiao");

        let dir = tempfile::tempdir().unwrap();
        let txt = dir.path().join("book.txt");
        std::fs::write(
            &txt,
            "第一章 起点\n\n第一段跳过。\n第二段甲😀乙。\n\n第二章 渡口\n\n……\n",
        )
        .unwrap();
        let imported = commit_book(
            dir.path(),
            prepare_book(ImportInput::File(txt)).unwrap(),
            "听书样本".into(),
        )
        .unwrap();
        let local_id = imported.book.book_id.clone();
        let mut lib = Library::open(dir.path().join("library.json")).unwrap();
        lib.register_local(imported.book, imported.format);
        lib.settings.read_aloud_voice = Voice::Yunyang;
        lib.save().unwrap();

        let preview = PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        let gates = Arc::new(Mutex::new(Vec::new()));
        let fail_message = Arc::new(Mutex::new(None));
        preview.replace_read_aloud_for_test(ReadAloud::with_backend(ControlledBackend {
            gates: Arc::clone(&gates),
            fail_message: Arc::clone(&fail_message),
        }));

        let chapter0 = preview.read_for_test(&local_id).unwrap();
        let anchor = chapter0.chapter_text.find("甲").unwrap();
        let started = preview
            .read_aloud_start(ReadAloudStartRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:0".into(),
                origin: Some("local".into()),
                anchor,
                voice: None,
            })
            .unwrap();
        assert_eq!(started.book_id.as_deref(), Some(local_id.as_str()));
        assert_eq!(started.chapter_id.as_deref(), Some("local-chapter:0"));

        let playing = wait_for_playing(&preview);
        let range = playing.active_range.expect("active spoken range");
        assert_eq!(
            &chapter0.chapter_text[range.start..range.end],
            "第二段甲😀乙。"
        );
        assert_eq!(gates.lock().unwrap()[0].1, Voice::Yunyang);

        let paused = preview.read_aloud_toggle_pause().unwrap();
        assert_eq!(paused.status, Status::Paused);

        assert!(preview.read_aloud_set_voice("bad").is_err());
        preview.read_aloud_set_voice("xiaoyi").unwrap();
        let start = Instant::now();
        let timed = preview
            .read_aloud_set_sleep_timer(SleepTimer::Minutes15, start)
            .unwrap();
        assert_eq!(timed.sleep_timer, SleepTimer::Minutes15);
        assert_eq!(timed.sleep_remaining_secs, Some(900));

        let expired = preview
            .read_aloud_state_at(start + Duration::from_secs(900))
            .unwrap();
        assert_eq!(expired.status, Status::Idle);
        assert_eq!(expired.book_id, None);
        assert_eq!(expired.sleep_timer, SleepTimer::Off);

        // Separator-only chapter reports speakable-empty error cleanly without crashing.
        let sep_only = preview
            .read_aloud_start(ReadAloudStartRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:1".into(),
                origin: Some("local".into()),
                anchor: 0,
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        assert_eq!(sep_only.status, Status::Idle);
        assert_eq!(sep_only.error.as_deref(), Some("当前位置没有可朗读的正文"));

        // Switching chapters automatically stops active playback of another chapter.
        preview
            .read_aloud_start(ReadAloudStartRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:0".into(),
                origin: Some("local".into()),
                anchor: 0,
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        wait_for_playing(&preview);
        let _ = preview
            .read_chapter_for_test(&local_id, "local-chapter:1")
            .unwrap();
        assert_eq!(preview.read_aloud_state().unwrap().status, Status::Idle);

        // Online chapter playback + book removal auto-stop.
        let (commands, requests) = mpsc::sync_channel::<WorkerRequest>(4);
        let (results, events) = mpsc::sync_channel(4);
        preview.inject_online_worker_for_test(WorkerHandle::from_channels(commands, events));
        let worker = thread::spawn(move || {
            let load_book = requests.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(matches!(load_book.command, WorkerCommand::LoadBook { .. }));
            results
                .send(WorkerResult {
                    generation: load_book.generation,
                    event: WorkerEvent::BookLoaded {
                        word_number: None,
                        book: Book {
                            book_id: "100".into(),
                            title: "在线书".into(),
                            author: "作者".into(),
                        },
                        chapters: vec![ChapterItem {
                            item_id: "10".into(),
                            title: "第一章".into(),
                            chapter_index: 0,
                        }],
                    },
                })
                .unwrap();
            let load_chapter = requests.recv_timeout(Duration::from_secs(2)).unwrap();
            results
                .send(WorkerResult {
                    generation: load_chapter.generation,
                    event: WorkerEvent::ChapterLoaded {
                        chapter: ChapterItem {
                            item_id: "10".into(),
                            title: "第一章".into(),
                            chapter_index: 0,
                        },
                        plaintext: "在线第一段。\n在线第二段。".into(),
                    },
                })
                .unwrap();
        });
        preview.online_chapter("100", Some("10")).unwrap();
        worker.join().unwrap();

        preview
            .read_aloud_start(ReadAloudStartRequest {
                book_id: "100".into(),
                chapter_id: "10".into(),
                origin: Some("hongguo".into()),
                anchor: "在线第一段。\n".len(),
                voice: None,
            })
            .unwrap();
        let online_playing = wait_for_playing(&preview);
        assert_eq!(online_playing.book_id.as_deref(), Some("100"));
        assert_eq!(
            online_playing.active_range,
            Some(SpokenRange {
                start: "在线第一段。\n".len(),
                end: "在线第一段。\n在线第二段。".len(),
            })
        );

        preview.shelf_remove_book("100").unwrap();
        assert_eq!(preview.read_aloud_state().unwrap().status, Status::Idle);
    }

    #[test]
    fn read_aloud_races_settings_clear_unpinned_backup_restore_and_sqlite_catalog_row() {
        let dir = tempfile::tempdir().unwrap();
        let txt = dir.path().join("book.txt");
        std::fs::write(
            &txt,
            "第一章 起点\n\n第一段正文。\n第二段正文。\n\n第二章 渡口\n\n……\n",
        )
        .unwrap();
        let imported = commit_book(
            dir.path(),
            prepare_book(ImportInput::File(txt)).unwrap(),
            "并发验证书".into(),
        )
        .unwrap();
        let local_id = imported.book.book_id.clone();
        let mut lib = Library::open(dir.path().join("library.json")).unwrap();
        lib.register_local(imported.book, imported.format);
        lib.save().unwrap();

        let preview = Arc::new(PreviewLibrary::open(Some(dir.path()), &[]).unwrap());
        let gates = Arc::new(Mutex::new(Vec::new()));
        let fail_message = Arc::new(Mutex::new(None));
        preview.replace_read_aloud_for_test(ReadAloud::with_backend(ControlledBackend {
            gates: Arc::clone(&gates),
            fail_message: Arc::clone(&fail_message),
        }));

        // 1. In-flight read_aloud_start blocked on local book cache must not start if read_aloud_stop ran meanwhile.
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let blocker_preview = Arc::clone(&preview);
        let blocker_id = local_id.clone();
        let blocker = thread::spawn(move || {
            blocker_preview
                .with_local_book(&blocker_id, |_, _| {
                    entered_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(2)).unwrap();
                    Ok(())
                })
                .unwrap();
        });
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        let start_preview = Arc::clone(&preview);
        let start_id = local_id.clone();
        let start_handle = thread::spawn(move || {
            start_preview
                .read_aloud_start(ReadAloudStartRequest {
                    book_id: start_id,
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                    anchor: 0,
                    voice: Some("xiaoxiao".into()),
                })
                .unwrap()
        });
        thread::sleep(Duration::from_millis(40));
        preview.read_aloud_stop().unwrap();
        release_tx.send(()).unwrap();
        blocker.join().unwrap();
        let superseded = start_handle.join().unwrap();
        assert_eq!(
            superseded.status,
            Status::Idle,
            "superseded start must stay Idle"
        );
        assert!(
            gates.lock().unwrap().is_empty(),
            "superseded start must open zero sinks"
        );

        // 2. Older debounced save_settings must NOT overwrite a newer live read_aloud_set_voice.
        preview
            .read_aloud_start(ReadAloudStartRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:0".into(),
                origin: Some("local".into()),
                anchor: 0,
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        wait_for_playing(&preview);
        assert_eq!(gates.lock().unwrap()[0].1, Voice::Xiaoxiao);
        preview.read_aloud_set_voice("yunxi").unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while gates.lock().unwrap().len() < 2 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(gates.lock().unwrap()[1].1, Voice::Yunxi);
        // Simulate an older in-flight save_reading_settings carrying xiaoxiao completing later:
        preview
            .save_settings(crate::local_reader::ReadingPreferences {
                font_size: 21.0,
                line_height: 1.8,
                text_width: 720.0,
                paragraph_gap: 12.0,
                night: false,
                preload: Some(true),
                auto_next_chapter: Some(true),
                auto_scroll_speed: None,
                shelf_sort: Some(0),
                read_aloud_voice: Some("xiaoxiao".into()),
                read_aloud_speed: None,
                prevent_sleep: None,
                read_aloud_follow: Some(true),
                reading_theme: None,
                reading_font: None,
                reading_align: None,
                reading_indent: None,
                reading_brightness: None,
            })
            .unwrap();
        thread::sleep(Duration::from_millis(80));
        assert_eq!(
            gates.lock().unwrap().len(),
            2,
            "save_settings must not revert live voice and trigger resynthesis"
        );

        // 3. shelf_clear_unpinned keeps pinned active book playing, stops unpinned active book; backup restore stops active playback.
        let backup_file = dir.path().join("test-backup.json");
        preview
            .export_library_backup(backup_file.to_str().unwrap())
            .unwrap();
        preview.shelf_clear_unpinned().unwrap();
        assert_eq!(
            preview.read_aloud_state().unwrap().status,
            Status::Playing,
            "pinned book playback must survive shelf_clear_unpinned"
        );
        preview.shelf_pin_book(&local_id, false).unwrap();
        preview.shelf_clear_unpinned().unwrap();
        assert_eq!(
            preview.read_aloud_state().unwrap().status,
            Status::Idle,
            "unpinned book playback must stop when cleared"
        );

        preview
            .restore_library_backup(backup_file.to_str().unwrap())
            .unwrap();
        preview
            .read_aloud_start(ReadAloudStartRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:0".into(),
                origin: Some("local".into()),
                anchor: 0,
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        wait_for_playing(&preview);
        preview
            .restore_library_backup(backup_file.to_str().unwrap())
            .unwrap();
        assert_eq!(
            preview.read_aloud_state().unwrap().status,
            Status::Idle,
            "restoring backup must stop active playback"
        );

        // 4. Stale idle error on chapter 1 clears when opening chapter 0.
        let sep_only = preview
            .read_aloud_start(ReadAloudStartRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:1".into(),
                origin: Some("local".into()),
                anchor: 0,
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        assert!(sep_only.error.is_some());
        preview
            .read_chapter_for_test(&local_id, "local-chapter:0")
            .unwrap();
        assert_eq!(
            preview.read_aloud_state().unwrap().error,
            None,
            "opening another chapter must clear stale idle read-aloud error"
        );

        // 5. SQLite catalog metadata row (item = "") must never be read by online_loaded_chapter_text.
        let cache_db = rusqlite::Connection::open(dir.path().join("reader-cache.sqlite")).unwrap();
        cache_db
            .execute_batch(
                "CREATE TABLE offline_v1 (book TEXT, item TEXT, payload BLOB);
                 CREATE TABLE reading_v1 (book TEXT, item TEXT, payload BLOB);",
            )
            .unwrap();
        cache_db
            .execute(
                "INSERT INTO offline_v1 (book, item, payload) VALUES ('100', '', ?1)",
                [b"[{\"book_id\":\"100\"}]".as_slice()],
            )
            .unwrap();
        drop(cache_db);
        assert!(
            preview
                .read_aloud_start(ReadAloudStartRequest {
                    book_id: "100".into(),
                    chapter_id: "".into(),
                    origin: Some("hongguo".into()),
                    anchor: 0,
                    voice: Some("xiaoxiao".into()),
                })
                .is_err(),
            "empty chapter_id must not read SQLite catalog row"
        );
    }
}
