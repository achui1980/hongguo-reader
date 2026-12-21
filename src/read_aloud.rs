use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    Xiaoyi,
    Yunxi,
    Yunjian,
    Yunxia,
    Yunyang,
    #[default]
    #[serde(other)]
    Xiaoxiao,
}

impl Voice {
    pub const ALL: [Self; 6] = [
        Self::Xiaoxiao,
        Self::Xiaoyi,
        Self::Yunxi,
        Self::Yunjian,
        Self::Yunxia,
        Self::Yunyang,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Xiaoxiao => "xiaoxiao",
            Self::Xiaoyi => "xiaoyi",
            Self::Yunxi => "yunxi",
            Self::Yunjian => "yunjian",
            Self::Yunxia => "yunxia",
            Self::Yunyang => "yunyang",
        }
    }

    pub fn parse_id(id: &str) -> Option<Self> {
        match id {
            "xiaoxiao" => Some(Self::Xiaoxiao),
            "xiaoyi" => Some(Self::Xiaoyi),
            "yunxi" => Some(Self::Yunxi),
            "yunjian" => Some(Self::Yunjian),
            "yunxia" => Some(Self::Yunxia),
            "yunyang" => Some(Self::Yunyang),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Xiaoxiao => "晓晓 · 女声",
            Self::Xiaoyi => "晓伊 · 女声",
            Self::Yunxi => "云希 · 男声",
            Self::Yunjian => "云健 · 男声",
            Self::Yunxia => "云夏 · 男声",
            Self::Yunyang => "云扬 · 男声",
        }
    }

    pub fn provider_id(self) -> &'static str {
        match self {
            Self::Xiaoxiao => "zh-CN-XiaoxiaoNeural",
            Self::Xiaoyi => "zh-CN-XiaoyiNeural",
            Self::Yunxi => "zh-CN-YunxiNeural",
            Self::Yunjian => "zh-CN-YunjianNeural",
            Self::Yunxia => "zh-CN-YunxiaNeural",
            Self::Yunyang => "zh-CN-YunyangNeural",
        }
    }
}

use std::time::{Duration, Instant};

#[cfg(any(target_os = "macos", windows, test))]
use std::{
    ffi::OsString,
    fs::File,
    io::{self, BufRead, BufReader, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn paragraph_start(text: &str, anchor: usize) -> usize {
    let mut anchor = anchor.min(text.len());
    while !text.is_char_boundary(anchor) {
        anchor -= 1;
    }
    text[..anchor].rfind('\n').map_or(0, |index| index + 1)
}

/// Split readable text starting at the paragraph that contains a byte anchor.
pub fn speech_chunks(text: &str, anchor: usize, max_chars: usize) -> Vec<&str> {
    let mut rest = text[paragraph_start(text, anchor)..].trim_start();
    let mut chunks = Vec::new();
    let max_chars = max_chars.max(1);
    while !rest.is_empty() {
        let Some((limit, _)) = rest.char_indices().nth(max_chars) else {
            if !rest.trim().is_empty() {
                chunks.push(rest);
            }
            break;
        };
        let prefix = &rest[..limit];
        let end = prefix
            .char_indices()
            .filter(|(_, ch)| matches!(ch, '。' | '！' | '？' | '；' | '!' | '?' | '\n'))
            .map(|(index, ch)| index + ch.len_utf8())
            .rfind(|end| !rest[..*end].trim().is_empty())
            .unwrap_or(limit);
        let (chunk, tail) = rest.split_at(end);
        if !chunk.trim().is_empty() {
            chunks.push(chunk);
        }
        rest = tail;
    }
    chunks
}

struct NarrationChunk {
    text: String,
    range: std::ops::Range<usize>,
}

fn narration_chunks(text: &str, anchor: usize) -> Vec<NarrationChunk> {
    text[paragraph_start(text, anchor)..]
        .split('\n')
        .flat_map(|paragraph| speech_chunks(paragraph, 0, 120))
        .filter_map(|slice| {
            let slice = slice.trim();
            // Edge TTS can return NoAudioReceived for standalone punctuation or
            // ornamental scene breaks. Leave those out of the playback queue.
            if slice.chars().all(|ch| {
                ch.is_whitespace()
                    || ch.is_ascii_punctuation()
                    || matches!(
                        ch,
                        '…' | '—'
                            | '–'
                            | '·'
                            | '⋯'
                            | '─'
                            | '━'
                            | '◇'
                            | '◆'
                            | '※'
                            | '。'
                            | '，'
                            | '、'
                            | '！'
                            | '？'
                            | '：'
                            | '；'
                            | '「'
                            | '」'
                            | '『'
                            | '』'
                            | '“'
                            | '”'
                            | '‘'
                            | '’'
                            | '（'
                            | '）'
                            | '＊'
                    )
            }) {
                return None;
            }
            let start = slice.as_ptr() as usize - text.as_ptr() as usize;
            Some(NarrationChunk {
                text: slice.to_owned(),
                range: start..start + slice.len(),
            })
        })
        .collect()
}

#[cfg(any(target_os = "macos", windows, test))]
const INSTALL_HINT: &str = "找不到朗读组件，请重新打开完整的栖读应用。开发版可设置 QIDU_EDGE_TTS 或运行 pipx install edge-tts。";

#[cfg(any(target_os = "macos", windows, test))]
fn resolve_cli(
    override_path: Option<OsString>,
    executable: Option<&Path>,
    home: Option<OsString>,
) -> PathBuf {
    if let Some(path) = override_path.filter(|p| !p.is_empty()) {
        return path.into();
    }
    let suffix = std::env::consts::EXE_SUFFIX;
    if let Some(parent) = executable.and_then(Path::parent) {
        let bundle_dir = if parent.ends_with("Contents/MacOS") {
            parent.with_file_name("Resources")
        } else {
            parent.to_path_buf()
        };
        for directory in [bundle_dir, parent.join("resources")] {
            let bundled = directory
                .join("read-aloud")
                .join(format!("qidu-edge-tts{suffix}"));
            if bundled.is_file() {
                return bundled;
            }
        }
    }
    if let Some(home) = home {
        let local = PathBuf::from(home)
            .join(".local")
            .join("bin")
            .join(format!("edge-tts{suffix}"));
        if local.is_file() {
            return local;
        }
    }
    PathBuf::from(format!("edge-tts{suffix}"))
}

#[cfg(any(target_os = "macos", windows, test))]
fn synthesize(
    cli: &Path,
    text: &str,
    voice: Voice,
    interrupted: impl Fn() -> bool,
) -> Result<File, String> {
    if let Some(audio) = synthesize_once(cli, text, voice, &interrupted)? {
        return Ok(audio);
    }
    synthesize_once(cli, text, voice, &interrupted)?
        .ok_or_else(|| "Edge TTS 重试后仍未返回音频，请稍后重试。".into())
}

/// A provider-reported NoAudioReceived can be retried with the original input.
#[cfg(any(target_os = "macos", windows, test))]
fn synthesize_once(
    cli: &Path,
    text: &str,
    voice: Voice,
    interrupted: impl Fn() -> bool,
) -> Result<Option<File>, String> {
    if interrupted() {
        return Err("语音合成已取消".into());
    }
    let temp_error = |_| "无法创建朗读临时文件".to_owned();
    let dir = tempfile::tempdir().map_err(temp_error)?;
    let output = dir.path().join("speech.mp3");
    let diagnostics = dir.path().join("stderr");
    let mut input = tempfile::tempfile().map_err(temp_error)?;
    input.write_all(text.as_bytes()).map_err(temp_error)?;
    input.rewind().map_err(temp_error)?;
    let mut command = Command::new(cli);
    command
        .args([
            "--voice",
            voice.provider_id(),
            "--file",
            "-",
            "--no-progress",
            "--write-media",
        ])
        .arg(&output)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::from(input))
        .stdout(Stdio::null())
        .stderr(Stdio::from(File::create(&diagnostics).map_err(temp_error)?));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => INSTALL_HINT.into(),
        _ => format!("无法启动 Edge TTS：{err}"),
    })?;
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        let interrupted = if interrupted() {
            "语音合成已取消"
        } else if Instant::now() >= deadline {
            "Edge TTS 合成超时，请检查网络后重试。"
        } else {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(Some(_)) => {
                    // A file lets the child write diagnostics without blocking on a pipe.
                    let no_audio = File::open(&diagnostics).is_ok_and(|file| {
                        BufReader::new(file)
                            .split(b'\n')
                            .map_while(Result::ok)
                            .any(|line| line.starts_with(b"edge_tts.exceptions.NoAudioReceived:"))
                    });
                    return if no_audio {
                        Ok(None)
                    } else {
                        Err("Edge TTS 合成失败，请检查网络和 edge-tts 版本。".into())
                    };
                }
                Ok(None) => {
                    thread::sleep(Duration::from_millis(25));
                    continue;
                }
                Err(_) => "无法读取 Edge TTS 运行状态",
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        return Err(interrupted.into());
    }
    // Copy out of the named directory before it is deleted (including on Windows).
    let mut source = File::open(output).map_err(|_| "Edge TTS 没有生成音频".to_owned())?;
    let mut audio = tempfile::tempfile().map_err(temp_error)?;
    if io::copy(&mut source, &mut audio).map_err(temp_error)? == 0 {
        return Err("Edge TTS 生成的音频为空".into());
    }
    audio.rewind().map_err(temp_error)?;
    Ok(Some(audio))
}

pub type Mp3Synthesizer =
    Arc<dyn Fn(&str, Voice, &AtomicBool) -> Result<Vec<u8>, String> + Send + Sync>;

fn write_mp3<R: std::io::Read>(
    path: &std::path::Path,
    text: &str,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(usize, usize),
    mut synthesize_part: impl FnMut(&str) -> Result<R, String>,
) -> Result<(), String> {
    let chunks = narration_chunks(text, 0);
    if chunks.is_empty() {
        return Err("本章没有可朗读的正文".into());
    }
    if path.symlink_metadata().is_ok() {
        return Err("文件已存在，请换一个文件名".into());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(parent).map_err(|err| format!("无法在目标文件夹创建文件：{err}"))?;
    let mut output = tempfile::NamedTempFile::new_in(parent)
        .map_err(|err| format!("无法在目标文件夹创建文件：{err}"))?;
    progress(0, chunks.len());
    for (index, chunk) in chunks.iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            return Err("已取消导出".into());
        }
        let mut audio = synthesize_part(&chunk.text)?;
        std::io::copy(&mut audio, &mut output).map_err(|err| format!("无法写入 MP3：{err}"))?;
        progress(index + 1, chunks.len());
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err("已取消导出".into());
    }
    output
        .persist_noclobber(path)
        .map_err(|err| format!("无法保存 MP3：{}", err.error))?;
    Ok(())
}

pub enum ExportEvent {
    Progress(usize, usize),
    Finished(Result<std::path::PathBuf, String>),
}

pub fn export_mp3(
    path: &std::path::Path,
    text: &str,
    voice: Voice,
    stop: &AtomicBool,
    progress: impl FnMut(usize, usize),
) -> Result<(), String> {
    #[cfg(any(target_os = "macos", windows))]
    {
        let cli = installed_cli();
        write_mp3(path, text, stop, progress, |part| {
            synthesize(&cli, part, voice, || stop.load(Ordering::Relaxed))
        })
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (path, text, voice, stop, progress);
        Err("当前系统不支持导出听书".into())
    }
}

pub fn export_mp3_with(
    path: &std::path::Path,
    text: &str,
    voice: Voice,
    stop: &AtomicBool,
    progress: impl FnMut(usize, usize),
    synthesizer: &Mp3Synthesizer,
) -> Result<(), String> {
    write_mp3(path, text, stop, progress, |part| {
        synthesizer(part, voice, stop).map(std::io::Cursor::new)
    })
}

pub struct Mp3Export {
    pub events: mpsc::Receiver<ExportEvent>,
    cancelled: Arc<AtomicBool>,
}

impl Mp3Export {
    pub fn start(path: std::path::PathBuf, text: String, voice: Voice) -> Result<Self, String> {
        #[cfg(any(target_os = "macos", windows))]
        {
            Self::spawn_job(path, text, voice, None)
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let _ = (path, text, voice);
            Err("当前系统不支持导出听书".into())
        }
    }

    pub fn start_with(
        path: std::path::PathBuf,
        text: String,
        voice: Voice,
        synthesizer: Mp3Synthesizer,
    ) -> Result<Self, String> {
        Self::spawn_job(path, text, voice, Some(synthesizer))
    }

    fn spawn_job(
        path: std::path::PathBuf,
        text: String,
        voice: Voice,
        synthesizer: Option<Mp3Synthesizer>,
    ) -> Result<Self, String> {
        let (tx, events) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        thread::Builder::new()
            .name("mp3-export".into())
            .spawn(move || {
                let report = |done, total| {
                    let _ = tx.send(ExportEvent::Progress(done, total));
                };
                let result = match &synthesizer {
                    Some(synth) => export_mp3_with(&path, &text, voice, &stop, report, synth),
                    None => export_mp3(&path, &text, voice, &stop, report),
                };
                let result = if stop.load(Ordering::Relaxed) && result.is_err() {
                    Err("已取消导出".into())
                } else {
                    result.map(|()| path)
                };
                let _ = tx.send(ExportEvent::Finished(result));
            })
            .map_err(|err| format!("无法启动导出：{err}"))?;
        Ok(Self { events, cancelled })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Drop for Mp3Export {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(any(target_os = "macos", windows))]
fn installed_cli() -> PathBuf {
    use std::env;
    resolve_cli(
        env::var_os("QIDU_EDGE_TTS"),
        env::current_exe().ok().as_deref(),
        env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }),
    )
}

#[cfg(test)]
mod export_tests {
    use super::*;

    #[test]
    fn export_writes_all_spoken_parts_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("章节.mp3");
        let cancelled = AtomicBool::new(false);
        super::write_mp3(
            &path,
            "第一段。\n……\n第二段。",
            &cancelled,
            |_, _| {},
            |text| Ok(std::io::Cursor::new(text.as_bytes().to_vec())),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), "第一段。第二段。");
    }

    #[test]
    fn cancelling_export_after_first_part_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("章节.mp3");
        let cancelled = AtomicBool::new(false);
        let result = super::write_mp3(
            &path,
            "第一段。\n第二段。",
            &cancelled,
            |done, _| {
                if done == 1 {
                    cancelled.store(true, Ordering::Relaxed);
                }
            },
            |_| Ok(std::io::Cursor::new(vec![1])),
        );
        assert!(result.is_err());
        assert!(!path.exists());
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn mp3_export_reports_chunk_progress_creates_parent_dir_and_rejects_dangling_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("sub/dir/章节.mp3");
        let synth: Mp3Synthesizer =
            Arc::new(|part, voice, _stop| Ok(format!("[{}:{part}]", voice.id()).into_bytes()));
        let job = Mp3Export::start_with(
            nested.clone(),
            "第一段。\n第二段。".into(),
            Voice::Yunxi,
            Arc::clone(&synth),
        )
        .unwrap();
        let mut progress = Vec::new();
        let finished = loop {
            match job.events.recv_timeout(Duration::from_secs(3)).unwrap() {
                ExportEvent::Progress(done, total) => progress.push((done, total)),
                ExportEvent::Finished(result) => break result,
            }
        };
        assert_eq!(finished.unwrap(), nested);
        assert_eq!(progress, vec![(0, 2), (1, 2), (2, 2)]);
        assert_eq!(
            std::fs::read_to_string(&nested).unwrap(),
            "[yunxi:第一段。][yunxi:第二段。]"
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("dangling.mp3");
            std::os::unix::fs::symlink(dir.path().join("missing-target.mp3"), &link).unwrap();
            let job =
                Mp3Export::start_with(link.clone(), "第一段。".into(), Voice::Xiaoxiao, synth)
                    .unwrap();
            let result = loop {
                if let ExportEvent::Finished(res) =
                    job.events.recv_timeout(Duration::from_secs(3)).unwrap()
                {
                    break res;
                }
            };
            assert!(result.unwrap_err().contains("文件已存在"));
        }
    }
}

type PlaybackResult = Result<(), String>;

pub trait SpeechSink {
    fn play(&self);
    fn pause(&self);
    fn stop(&self);
    fn empty(&self) -> bool;
    fn set_speed(&self, speed: f32, restart: bool) -> Result<(), String>;
}

pub trait SpeechOutput {
    type Audio: Send + 'static;
    type Sink: SpeechSink;

    fn open_sink(&mut self, audio: Self::Audio) -> Result<Self::Sink, String>;
}

pub trait SpeechBackend: Send + Sync + 'static {
    type Output: SpeechOutput;

    fn synthesize(
        &self,
        text: &str,
        voice: Voice,
        interrupted: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<<Self::Output as SpeechOutput>::Audio, String>;

    fn create_output(&self) -> Self::Output;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepTimer {
    #[default]
    Off,
    Minutes15,
    Minutes30,
    ChapterEnd,
}

use crate::reading_stats::Sample;

#[derive(Default)]
struct PlaybackLog {
    id: u64,
    playing: bool,
    edges: Vec<(Sample, u64, bool)>,
}

impl PlaybackLog {
    fn transition(&mut self, id: u64, playing: bool) -> bool {
        if self.id != id || self.playing == playing {
            return false;
        }
        self.playing = playing;
        self.edges.push((Sample::now(), id, playing));
        true
    }
}

#[test]
fn weekly_playback_records_only_active_session_output_edges() {
    let mut log = PlaybackLog {
        id: 2,
        ..Default::default()
    };
    assert!(!log.transition(2, false));
    assert!(!log.transition(1, true));
    assert!(log.transition(2, true));
    assert!(!log.transition(2, true));
    assert!(!log.transition(1, false));
    assert!(log.transition(2, false));
    assert!(log.transition(2, true));
    assert_eq!(
        log.edges
            .iter()
            .map(|&(_, id, playing)| (id, playing))
            .collect::<Vec<_>>(),
        [(2, true), (2, false), (2, true)]
    );
}

type RunnerFn = dyn Fn(Vec<NarrationChunk>, &Arc<Controls>) -> PlaybackResult + Send + Sync;

#[derive(Default)]
pub struct ReadAloud {
    session: Option<Session>,
    playback: Arc<Mutex<PlaybackLog>>,
    sleep_timer: SleepTimer,
    runner: Option<Arc<RunnerFn>>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Controls {
    cancelled: AtomicBool,
    playback: Option<(u64, Arc<Mutex<PlaybackLog>>)>,
    sleep_deadline: Mutex<Option<Instant>>,
    paused: AtomicBool,
    playing: AtomicBool,
    speed_percent: AtomicU64,
    active_range: Mutex<Option<std::ops::Range<usize>>>,
    voice: Mutex<VoiceSelection>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct VoiceSelection {
    voice: Voice,
    revision: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum ChunkAction {
    Stop,
    Advance,
    Retry,
    Pause,
    Play,
}

impl Controls {
    fn output(&self, playing: bool) {
        if let Some((id, log)) = &self.playback {
            let mut log = log.lock().unwrap();
            if !playing || !self.cancelled.load(Ordering::Relaxed) {
                log.transition(*id, playing);
            }
        }
    }

    fn sleep_expired(&self, now: Instant) -> bool {
        self.sleep_deadline
            .lock()
            .unwrap()
            .is_some_and(|end| now >= end)
    }

    fn should_stop(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed) || self.sleep_expired(Instant::now())
    }

    fn set_voice(&self, voice: Voice) {
        let mut current = self.voice.lock().unwrap();
        if current.voice != voice {
            current.voice = voice;
            current.revision += 1;
        }
    }

    fn selection(&self) -> VoiceSelection {
        *self.voice.lock().unwrap()
    }

    fn chunk_action(&self, selection: VoiceSelection, finished: bool) -> ChunkAction {
        if self.should_stop() {
            ChunkAction::Stop
        } else if finished {
            ChunkAction::Advance
        } else if self.selection() != selection {
            ChunkAction::Retry
        } else if self.paused.load(Ordering::Relaxed) {
            ChunkAction::Pause
        } else {
            ChunkAction::Play
        }
    }
}

type SynthesisJob<T> = Result<thread::JoinHandle<Result<T, String>>, String>;

/// A change invalidates both audio and errors from the old attempt for this chunk.
fn current_audio<T>(
    controls: &Controls,
    mut attempt: (VoiceSelection, SynthesisJob<T>),
    prefetch: impl Fn(VoiceSelection) -> SynthesisJob<T>,
) -> Result<Option<(VoiceSelection, T)>, String> {
    loop {
        let (selection, job) = attempt;
        let result =
            job.and_then(|worker| worker.join().map_err(|_| "语音合成意外中断".to_owned())?);
        if controls.should_stop() {
            return Ok(None);
        }
        let current = controls.selection();
        if current == selection {
            return result.map(|audio| Some((selection, audio)));
        }
        attempt = (current, prefetch(current));
    }
}

struct Session {
    controls: Arc<Controls>,
    finished: mpsc::Receiver<PlaybackResult>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Idle,
    Loading,
    Playing,
    Paused,
}

impl ReadAloud {
    pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

    pub fn with_backend<B: SpeechBackend>(backend: B) -> Self {
        let backend = Arc::new(backend);
        Self {
            session: None,
            playback: Arc::default(),
            sleep_timer: SleepTimer::Off,
            runner: Some(Arc::new(move |chunks, controls| {
                drive_chunks(chunks, controls, Arc::clone(&backend))
            })),
            error: None,
        }
    }

    pub fn start(&mut self, text: &str, anchor: usize, voice: Voice) -> Option<u64> {
        self.start_with_speed(text, anchor, voice, 1.0)
    }

    pub fn start_with_speed(
        &mut self,
        text: &str,
        anchor: usize,
        voice: Voice,
        speed: f32,
    ) -> Option<u64> {
        self.stop();
        if !speed.is_finite() || !(0.5..=2.0).contains(&speed) {
            self.error = Some("朗读速度必须在 0.5 到 2.0 倍之间".into());
            return None;
        }
        let chunks = narration_chunks(text, anchor);
        if chunks.is_empty() {
            self.error = Some("当前位置没有可朗读的正文".into());
            return None;
        }
        let id = {
            let mut log = self.playback.lock().unwrap();
            log.id += 1;
            log.id
        };
        let controls = Arc::new(Controls {
            playback: Some((id, Arc::clone(&self.playback))),
            speed_percent: AtomicU64::new((speed * 100.0).round() as u64),
            ..Controls::default()
        });
        controls.set_voice(voice);
        let worker_controls = Arc::clone(&controls);
        let runner = self.runner.clone();
        let (send, finished) = mpsc::channel();
        match thread::Builder::new()
            .name("read-aloud".into())
            .spawn(move || {
                let result = match runner {
                    Some(run) => run(chunks, &worker_controls),
                    None => play(chunks, &worker_controls),
                };
                worker_controls.cancelled.store(true, Ordering::Relaxed);
                worker_controls.output(false);
                let _ = send.send(result);
            }) {
            Ok(_) => {
                self.session = Some(Session { controls, finished });
                Some(id)
            }
            Err(error) => {
                self.error = Some(format!("无法启动朗读：{error}"));
                None
            }
        }
    }

    pub fn playback_snapshot(&self) -> (Vec<(Sample, u64, bool)>, Sample, Option<u64>) {
        let mut log = self.playback.lock().unwrap();
        (
            std::mem::take(&mut log.edges),
            Sample::now(),
            log.playing.then_some(log.id),
        )
    }

    pub fn poll(&mut self) {
        self.poll_at(Instant::now());
    }

    pub fn poll_at(&mut self, now: Instant) {
        let Some(session) = &self.session else { return };
        if session.controls.sleep_expired(now) {
            self.stop();
            return;
        }
        let error = match session.finished.try_recv() {
            Ok(result) => result.err(),
            Err(mpsc::TryRecvError::Disconnected) => Some("朗读意外中断".into()),
            Err(mpsc::TryRecvError::Empty) => return,
        };
        self.stop();
        self.error = error;
    }

    pub fn set_sleep_timer(&mut self, timer: SleepTimer, now: Instant) {
        let Some(session) = &self.session else { return };
        let minutes = match timer {
            SleepTimer::Minutes15 => Some(15),
            SleepTimer::Minutes30 => Some(30),
            SleepTimer::Off | SleepTimer::ChapterEnd => None,
        };
        *session.controls.sleep_deadline.lock().unwrap() =
            minutes.map(|minutes| now + Duration::from_secs(minutes * 60));
        self.sleep_timer = timer;
    }

    pub fn sleep_timer(&self) -> SleepTimer {
        self.sleep_timer
    }

    pub fn sleep_remaining(&self, now: Instant) -> Option<Duration> {
        let session = self.session.as_ref()?;
        let deadline = *session.controls.sleep_deadline.lock().unwrap();
        deadline.map(|end| end.saturating_duration_since(now))
    }

    pub fn status(&self) -> Status {
        match &self.session {
            None => Status::Idle,
            Some(session) if session.controls.paused.load(Ordering::Relaxed) => Status::Paused,
            Some(session) if session.controls.playing.load(Ordering::Relaxed) => Status::Playing,
            Some(_) => Status::Loading,
        }
    }

    pub fn active_range(&self) -> Option<std::ops::Range<usize>> {
        self.session
            .as_ref()?
            .controls
            .active_range
            .lock()
            .unwrap()
            .clone()
    }

    pub fn toggle_pause(&self) {
        if let Some(session) = &self.session {
            session.controls.paused.fetch_xor(true, Ordering::Relaxed);
        }
    }

    pub fn set_voice(&self, voice: Voice) {
        if let Some(session) = &self.session {
            session.controls.set_voice(voice);
        }
    }

    pub fn set_speed(&self, speed: f32) -> Result<(), String> {
        if !speed.is_finite() || !(0.5..=2.0).contains(&speed) {
            return Err("朗读速度必须在 0.5 到 2.0 倍之间".into());
        }
        if let Some(session) = &self.session {
            session
                .controls
                .speed_percent
                .store((speed * 100.0).round() as u64, Ordering::Relaxed);
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(session) = self.session.take() {
            session.controls.cancelled.store(true, Ordering::Relaxed);
            session.controls.output(false);
        }
        self.sleep_timer = SleepTimer::Off;
        self.error = None;
    }
}

impl Drop for ReadAloud {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod sleep_timer_and_driver_tests {
    use super::*;

    fn active_read_aloud() -> (ReadAloud, Arc<Controls>, mpsc::Sender<PlaybackResult>) {
        let controls = Arc::new(Controls::default());
        let (send, finished) = mpsc::channel();
        let mut reader = ReadAloud::default();
        reader.session = Some(Session {
            controls: controls.clone(),
            finished,
        });
        (reader, controls, send)
    }

    #[test]
    fn voice_ids_round_trip_and_reject_unknown_values() {
        for voice in Voice::ALL {
            assert_eq!(Voice::parse_id(voice.id()), Some(voice));
        }
        assert_eq!(Voice::parse_id("unknown"), None);
        assert_eq!(Voice::parse_id(""), None);
    }

    #[test]
    fn sleep_timer_stops_at_deadline_even_while_paused() {
        let (mut reader, controls, _send) = active_read_aloud();
        let start = Instant::now();
        reader.set_sleep_timer(SleepTimer::Minutes15, start);
        reader.toggle_pause();

        reader.poll_at(start + Duration::from_secs(899));
        assert_eq!(reader.status(), Status::Paused);
        assert!(!controls.cancelled.load(Ordering::Relaxed));
        reader.poll_at(start + Duration::from_secs(900));
        assert_eq!(reader.status(), Status::Idle);
        assert!(controls.cancelled.load(Ordering::Relaxed));
        assert_eq!(reader.sleep_timer(), SleepTimer::Off);
    }

    #[test]
    fn turning_off_sleep_timer_keeps_playback_active() {
        let (mut reader, controls, _send) = active_read_aloud();
        let start = Instant::now();
        reader.set_sleep_timer(SleepTimer::Minutes30, start);
        assert_eq!(
            reader.sleep_remaining(start),
            Some(Duration::from_secs(1800))
        );
        reader.set_sleep_timer(SleepTimer::Off, start);

        reader.poll_at(start + Duration::from_secs(1800));
        assert!(!controls.cancelled.load(Ordering::Relaxed));
        assert_eq!(reader.sleep_remaining(start), None);
    }

    #[test]
    fn chapter_end_timer_waits_for_playback_completion_and_clears() {
        let (mut reader, controls, send) = active_read_aloud();
        let start = Instant::now();
        reader.set_sleep_timer(SleepTimer::ChapterEnd, start);
        reader.poll_at(start + Duration::from_secs(3600));
        assert_eq!(reader.sleep_timer(), SleepTimer::ChapterEnd);
        assert!(!controls.cancelled.load(Ordering::Relaxed));

        send.send(Ok(())).unwrap();
        reader.poll_at(start + Duration::from_secs(3601));
        assert_eq!(reader.status(), Status::Idle);
        assert_eq!(reader.sleep_timer(), SleepTimer::Off);
    }

    struct SilentSink {
        done: Arc<AtomicBool>,
    }
    impl SpeechSink for SilentSink {
        fn play(&self) {}
        fn pause(&self) {}
        fn stop(&self) {
            self.done.store(true, Ordering::Relaxed);
        }
        fn empty(&self) -> bool {
            self.done.load(Ordering::Relaxed)
        }
        fn set_speed(&self, _speed: f32, _restart: bool) -> Result<(), String> {
            Ok(())
        }
    }

    struct SilentOutput {
        gates: Arc<Mutex<Vec<(String, Voice, Arc<AtomicBool>)>>>,
    }
    impl SpeechOutput for SilentOutput {
        type Audio = (String, Voice);
        type Sink = SilentSink;

        fn open_sink(&mut self, (text, voice): Self::Audio) -> Result<Self::Sink, String> {
            let done = Arc::new(AtomicBool::new(false));
            self.gates
                .lock()
                .unwrap()
                .push((text, voice, Arc::clone(&done)));
            Ok(SilentSink { done })
        }
    }

    struct SilentBackend {
        gates: Arc<Mutex<Vec<(String, Voice, Arc<AtomicBool>)>>>,
    }
    impl SpeechBackend for SilentBackend {
        type Output = SilentOutput;

        fn synthesize(
            &self,
            text: &str,
            voice: Voice,
            _interrupted: &(dyn Fn() -> bool + Send + Sync),
        ) -> Result<(String, Voice), String> {
            Ok((text.to_owned(), voice))
        }

        fn create_output(&self) -> Self::Output {
            SilentOutput {
                gates: Arc::clone(&self.gates),
            }
        }
    }

    #[test]
    fn headless_backend_drives_paragraph_anchor_voice_retry_pause_and_completion() {
        let gates = Arc::new(Mutex::new(Vec::new()));
        let mut reader = ReadAloud::with_backend(SilentBackend {
            gates: Arc::clone(&gates),
        });
        let text = "第一段跳过。\n第二段甲😀乙。\n第三段结尾。";
        let anchor = text.find("甲").unwrap();
        reader.start(text, anchor, Voice::Xiaoxiao);

        let wait_until = |predicate: &dyn Fn(&ReadAloud) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if predicate(&reader) {
                    return;
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("timed out waiting for ReadAloud state");
        };

        wait_until(&|r| r.status() == Status::Playing);
        let first_range = reader.active_range().expect("first chunk range");
        assert_eq!(&text[first_range], "第二段甲😀乙。");

        reader.toggle_pause();
        assert_eq!(reader.status(), Status::Paused);
        reader.set_voice(Voice::Yunxi);
        wait_until(&|_| gates.lock().unwrap().len() >= 2);
        assert_eq!(
            gates.lock().unwrap()[1].1,
            Voice::Yunxi,
            "voice switch must resynthesize current chunk with new voice"
        );
        reader.toggle_pause();
        wait_until(&|r| r.status() == Status::Playing);

        gates.lock().unwrap()[1].2.store(true, Ordering::Relaxed);
        wait_until(&|r| {
            r.active_range()
                .is_some_and(|range| &text[range] == "第三段结尾。")
        });
        gates.lock().unwrap()[2].2.store(true, Ordering::Relaxed);
        wait_until(&|r| {
            let mut probe = false;
            if let Some(s) = &r.session {
                probe = s.controls.cancelled.load(Ordering::Relaxed);
            }
            probe
        });
        reader.poll();
        assert_eq!(reader.status(), Status::Idle);
        assert_eq!(reader.error, None);
    }

    #[test]
    fn changing_read_aloud_speed_restarts_the_active_chunk_at_the_new_rate() {
        struct RateSink {
            done: Arc<AtomicBool>,
            rates: Arc<Mutex<Vec<(f32, bool)>>>,
        }
        impl SpeechSink for RateSink {
            fn play(&self) {}
            fn pause(&self) {}
            fn stop(&self) {
                self.done.store(true, Ordering::Relaxed);
            }
            fn empty(&self) -> bool {
                self.done.load(Ordering::Relaxed)
            }
            fn set_speed(&self, speed: f32, restart: bool) -> Result<(), String> {
                self.rates.lock().unwrap().push((speed, restart));
                Ok(())
            }
        }
        struct RateOutput(Arc<Mutex<Vec<(f32, bool)>>>);
        impl SpeechOutput for RateOutput {
            type Audio = ();
            type Sink = RateSink;
            fn open_sink(&mut self, (): ()) -> Result<Self::Sink, String> {
                Ok(RateSink {
                    done: Arc::new(AtomicBool::new(false)),
                    rates: Arc::clone(&self.0),
                })
            }
        }
        struct RateBackend(Arc<Mutex<Vec<(f32, bool)>>>);
        impl SpeechBackend for RateBackend {
            type Output = RateOutput;
            fn synthesize(
                &self,
                _text: &str,
                _voice: Voice,
                _interrupted: &(dyn Fn() -> bool + Send + Sync),
            ) -> Result<(), String> {
                Ok(())
            }
            fn create_output(&self) -> Self::Output {
                RateOutput(Arc::clone(&self.0))
            }
        }

        let rates = Arc::new(Mutex::new(Vec::new()));
        let mut reader = ReadAloud::with_backend(RateBackend(Arc::clone(&rates)));
        reader.start("这一段需要在速度变化后重读。", 0, Voice::Xiaoxiao);
        let deadline = Instant::now() + Duration::from_secs(2);
        while reader.status() != Status::Playing && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(reader.status(), Status::Playing);
        reader.set_speed(1.5).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !rates.lock().unwrap().contains(&(1.5, true)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(rates.lock().unwrap().contains(&(1.5, true)));
        reader.stop();
    }

    #[test]
    fn headless_backend_playback_snapshot_excludes_pause_and_voice_retry_synthesis() {
        struct GatedSynthBackend {
            gates: Arc<Mutex<Vec<(String, Voice, Arc<AtomicBool>)>>>,
            synth_gate: Arc<AtomicBool>,
        }
        impl SpeechBackend for GatedSynthBackend {
            type Output = SilentOutput;

            fn synthesize(
                &self,
                text: &str,
                voice: Voice,
                interrupted: &(dyn Fn() -> bool + Send + Sync),
            ) -> Result<(String, Voice), String> {
                while !self.synth_gate.load(Ordering::Acquire) {
                    if interrupted() {
                        return Err("interrupted".into());
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Ok((text.to_owned(), voice))
            }

            fn create_output(&self) -> Self::Output {
                SilentOutput {
                    gates: Arc::clone(&self.gates),
                }
            }
        }

        let gates = Arc::new(Mutex::new(Vec::new()));
        let synth_gate = Arc::new(AtomicBool::new(false));
        let mut reader = ReadAloud::with_backend(GatedSynthBackend {
            gates: Arc::clone(&gates),
            synth_gate: Arc::clone(&synth_gate),
        });
        let session_id = reader
            .start("第一段。", 0, Voice::Xiaoxiao)
            .expect("session id");

        thread::sleep(Duration::from_millis(30));
        let (edges, _, active) = reader.playback_snapshot();
        assert!(
            edges.is_empty(),
            "waiting for synthesis must not record playing"
        );
        assert_eq!(active, None);

        synth_gate.store(true, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(2);
        while reader.status() != Status::Playing && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(reader.status(), Status::Playing);
        let (edges, _, active) = reader.playback_snapshot();
        assert_eq!(
            edges
                .iter()
                .map(|&(_, id, playing)| (id, playing))
                .collect::<Vec<_>>(),
            vec![(session_id, true)]
        );
        assert_eq!(active, Some(session_id));

        reader.toggle_pause();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let (edges, _, active) = reader.playback_snapshot();
            if !edges.is_empty() {
                assert_eq!(
                    edges
                        .iter()
                        .map(|&(_, id, playing)| (id, playing))
                        .collect::<Vec<_>>(),
                    vec![(session_id, false)]
                );
                assert_eq!(active, None);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(reader.playback_snapshot().2, None);

        synth_gate.store(false, Ordering::Release);
        reader.toggle_pause();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if reader.playback_snapshot().2 == Some(session_id) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = reader.playback_snapshot();
        reader.set_voice(Voice::Yunxi);
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_retry_stop = false;
        while Instant::now() < deadline {
            let (edges, _, active) = reader.playback_snapshot();
            if edges
                .iter()
                .any(|&(_, id, playing)| id == session_id && !playing)
            {
                assert_eq!(active, None);
                saw_retry_stop = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            saw_retry_stop,
            "voice retry synthesis must close playing edge"
        );
        reader.stop();
        assert_eq!(reader.playback_snapshot().2, None);
    }
}

fn drive_chunks<B: SpeechBackend>(
    chunks: Vec<NarrationChunk>,
    controls: &Arc<Controls>,
    backend: Arc<B>,
) -> PlaybackResult {
    let prefetch = |text: &str, selection: VoiceSelection| {
        let backend = Arc::clone(&backend);
        let text = text.to_owned();
        let controls = Arc::clone(controls);
        thread::Builder::new()
            .name("edge-tts".into())
            .spawn(move || {
                backend.synthesize(&text, selection.voice, &|| {
                    controls.should_stop() || controls.selection() != selection
                })
            })
            .map_err(|err| format!("无法启动语音合成：{err}"))
    };
    let begin = |chunk: &NarrationChunk| {
        let selection = controls.selection();
        (selection, prefetch(&chunk.text, selection))
    };
    let mut remaining = chunks.iter().peekable();
    let mut next = None;
    let mut output = backend.create_output();
    while let Some(chunk) = remaining.next() {
        let mut attempt = next.take().unwrap_or_else(|| begin(chunk));
        'retry: loop {
            let Some((selection, audio)) = current_audio(controls, attempt, |selection| {
                prefetch(&chunk.text, selection)
            })?
            else {
                return Ok(());
            };
            let sink = output.open_sink(audio)?;
            sink.pause();
            let mut active_speed = f32::from(
                controls.speed_percent.load(Ordering::Relaxed).clamp(50, 200) as u16,
            ) / 100.0;
            sink.set_speed(active_speed, false)?;
            if next.is_none() {
                next = remaining.peek().map(|chunk| begin(chunk));
            }
            let mut started = false;
            loop {
                let speed_percent = controls.speed_percent.load(Ordering::Relaxed).clamp(50, 200);
                let speed = speed_percent as f32 / 100.0;
                if speed != active_speed {
                    sink.pause();
                    controls.output(false);
                    sink.set_speed(speed, true)?;
                    active_speed = speed;
                    started = false;
                }
                match controls.chunk_action(selection, sink.empty()) {
                    ChunkAction::Stop => return Ok(()),
                    ChunkAction::Advance => {
                        controls.output(false);
                        controls.playing.store(false, Ordering::Relaxed);
                        *controls.active_range.lock().unwrap() = None;
                        break 'retry;
                    }
                    ChunkAction::Retry => {
                        sink.stop();
                        controls.output(false);
                        controls.playing.store(false, Ordering::Relaxed);
                        attempt = begin(chunk);
                        continue 'retry;
                    }
                    ChunkAction::Pause => {
                        sink.pause();
                        controls.output(false);
                    }
                    ChunkAction::Play => {
                        sink.play();
                        controls.output(true);
                        if !started {
                            *controls.active_range.lock().unwrap() = Some(chunk.range.clone());
                            controls.playing.store(true, Ordering::Relaxed);
                            started = true;
                        }
                    }
                }
                thread::sleep(Duration::from_millis(25));
            }
        }
    }
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
fn play(chunks: Vec<NarrationChunk>, controls: &Arc<Controls>) -> PlaybackResult {
    use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink};

    struct RodioSink(Sink);
    impl SpeechSink for RodioSink {
        fn play(&self) {
            self.0.play();
        }
        fn pause(&self) {
            self.0.pause();
        }
        fn stop(&self) {
            self.0.stop();
        }
        fn empty(&self) -> bool {
            self.0.empty()
        }
        fn set_speed(&self, speed: f32, restart: bool) -> Result<(), String> {
            self.0.set_speed(speed);
            if restart {
                self.0
                    .try_seek(Duration::ZERO)
                    .map_err(|error| format!("无法按新速度重读当前段落：{error}"))?;
            }
            Ok(())
        }
    }

    struct RodioOutput(Option<OutputStream>);
    impl SpeechOutput for RodioOutput {
        type Audio = File;
        type Sink = RodioSink;

        fn open_sink(&mut self, file: File) -> Result<Self::Sink, String> {
            let decoded =
                Decoder::try_from(file).map_err(|err| format!("无法解码朗读音频：{err}"))?;
            if self.0.is_none() {
                self.0 = Some(
                    OutputStreamBuilder::open_default_stream()
                        .map_err(|err| format!("无法打开音频输出：{err}"))?,
                );
            }
            let sink = Sink::connect_new(self.0.as_ref().unwrap().mixer());
            sink.pause();
            sink.append(decoded);
            Ok(RodioSink(sink))
        }
    }

    struct RodioBackend {
        cli: PathBuf,
    }
    impl SpeechBackend for RodioBackend {
        type Output = RodioOutput;

        fn synthesize(
            &self,
            text: &str,
            voice: Voice,
            interrupted: &(dyn Fn() -> bool + Send + Sync),
        ) -> Result<File, String> {
            crate::read_aloud::synthesize(&self.cli, text, voice, interrupted)
        }

        fn create_output(&self) -> Self::Output {
            RodioOutput(None)
        }
    }

    drive_chunks(
        chunks,
        controls,
        Arc::new(RodioBackend {
            cli: installed_cli(),
        }),
    )
}

#[cfg(not(any(target_os = "macos", windows)))]
fn play(_chunks: Vec<NarrationChunk>, _controls: &Arc<Controls>) -> PlaybackResult {
    Err("此平台暂未接入朗读".into())
}

#[cfg(test)]
mod tests {
    use super::{Controls, Voice, current_audio, synthesize};
    use std::{path::Path, thread};

    #[test]
    fn narration_ranges_start_at_the_current_paragraph_and_keep_utf8_offsets() {
        let text = "前文。\n  第二段。还有内容。\n\n第三段。";
        let chunks = super::narration_chunks(text, text.find('段').unwrap() + 1);
        let actual: Vec<_> = chunks
            .iter()
            .map(|chunk| {
                assert_eq!(&text[chunk.range.clone()], chunk.text);
                chunk.text.as_str()
            })
            .collect();
        assert_eq!(actual, ["第二段。还有内容。", "第三段。"]);
    }

    #[test]
    fn narration_continues_past_standalone_separators() {
        let text = "他推开门。\n……\n —— \n◇ ◇ ◇\n？！\n「」\n***\n她走了。\n（完）\n123\n🙂";
        let chunks = super::narration_chunks(text, 0);
        let actual: Vec<_> = chunks
            .iter()
            .map(|chunk| &text[chunk.range.clone()])
            .collect();
        assert_eq!(actual, ["他推开门。", "她走了。", "（完）", "123", "🙂"]);
    }

    #[test]
    fn changing_voice_retries_the_playing_chunk_even_while_paused() {
        use super::ChunkAction;
        use std::sync::atomic::Ordering;

        let controls = Controls::default();
        let playing = controls.selection();
        controls.paused.store(true, Ordering::Relaxed);
        assert_eq!(controls.chunk_action(playing, false), ChunkAction::Pause);
        controls.set_voice(Voice::Yunxi);
        assert_eq!(controls.chunk_action(playing, false), ChunkAction::Retry);
        assert_eq!(
            controls.chunk_action(controls.selection(), false),
            ChunkAction::Pause
        );
        assert_eq!(controls.chunk_action(playing, true), ChunkAction::Advance);
        controls.cancelled.store(true, Ordering::Relaxed);
        assert_eq!(controls.chunk_action(playing, false), ChunkAction::Stop);
    }

    #[test]
    fn macos_bundle_finds_its_resources_helper_without_an_installation() {
        let suffix = std::env::consts::EXE_SUFFIX;
        let dir = tempfile::tempdir().unwrap();
        let contents = dir.path().join("栖读.app/Contents");
        let helper = contents.join(format!("Resources/read-aloud/qidu-edge-tts{suffix}"));
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        std::fs::File::create(&helper).unwrap();
        let cli = super::resolve_cli(
            None,
            Some(&contents.join(format!("MacOS/qidu{suffix}"))),
            None,
        );
        assert_eq!(cli, helper);
    }

    #[test]
    fn packaged_reader_finds_its_helper_without_an_installation() {
        let suffix = std::env::consts::EXE_SUFFIX;
        let dir = tempfile::tempdir().unwrap();
        let helper = dir.path().join(format!("read-aloud/qidu-edge-tts{suffix}"));
        std::fs::create_dir(helper.parent().unwrap()).unwrap();
        std::fs::write(&helper, "helper").unwrap();
        let cli = super::resolve_cli(None, Some(&dir.path().join(format!("qidu{suffix}"))), None);
        assert_eq!(cli, helper);
    }

    #[test]
    fn tauri_resource_directory_finds_its_read_aloud_helper() {
        let suffix = std::env::consts::EXE_SUFFIX;
        let dir = tempfile::tempdir().unwrap();
        let helper = dir
            .path()
            .join(format!("resources/read-aloud/qidu-edge-tts{suffix}"));
        std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
        std::fs::write(&helper, "helper").unwrap();
        let cli = super::resolve_cli(None, Some(&dir.path().join(format!("qidu{suffix}"))), None);
        assert_eq!(cli, helper);
    }

    #[cfg(unix)]
    #[test]
    fn provider_passes_utf8_text_through_stdin() {
        use std::{fs, io::Read, os::unix::fs::PermissionsExt};

        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("fake-edge-tts");
        fs::write(
            &cli,
            "#!/bin/sh\n[ \"$1 $2 $3 $4 $5 $6\" = '--voice zh-CN-YunxiNeural --file - --no-progress --write-media' ] || exit 2\ncat > \"$7\"\n",
        )
        .unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        let mut audio = synthesize(&cli, "你好，世界。", Voice::Yunxi, || false).unwrap();
        let mut bytes = Vec::new();
        audio.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, "你好，世界。".as_bytes());
    }

    #[cfg(unix)]
    #[test]
    fn provider_retries_no_audio_with_the_same_text_and_voice() {
        use std::{fs, io::Read, os::unix::fs::PermissionsExt};

        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("fake-edge-tts");
        fs::write(
            &cli,
            r#"#!/bin/sh
[ "$2" = zh-CN-XiaoxiaoNeural ] || exit 2
if [ ! -f "$0.first" ]; then
    cat > "$0.first"
    echo 'edge_tts.exceptions.NoAudioReceived: No audio was received.' >&2
    exit 1
fi
cat > "$7"
cmp -s "$0.first" "$7"
"#,
        )
        .unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();

        let text = "秦然笑了笑，“我当时就在这里。”";
        let mut audio = synthesize(&cli, text, Voice::Xiaoxiao, || false).unwrap();
        let mut bytes = Vec::new();
        audio.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, text.as_bytes());
    }

    #[cfg(unix)]
    #[test]
    fn provider_reports_persistent_no_audio_after_two_attempts() {
        use std::{fs, os::unix::fs::PermissionsExt};

        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("fake-edge-tts");
        fs::write(
            &cli,
            r#"#!/bin/sh
echo attempt >> "$0.attempts"
echo 'edge_tts.exceptions.NoAudioReceived: No audio was received.' >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();

        let error = synthesize(&cli, "你好。", Voice::Xiaoxiao, || false).unwrap_err();
        assert!(error.contains("重试后仍未返回音频"));
        let attempts = fs::read_to_string(dir.path().join("fake-edge-tts.attempts")).unwrap();
        assert_eq!(attempts.lines().count(), 2);
    }

    #[test]
    fn missing_provider_gives_an_install_hint() {
        let error = synthesize(
            Path::new("/no-such-edge-tts-bin"),
            "你好",
            Voice::default(),
            || false,
        )
        .unwrap_err();
        assert!(error.contains("pipx install edge-tts"));
    }

    #[test]
    fn ready_prefetch_is_replaced_on_voice_change_without_skipping_text() {
        let controls = Controls::default();
        let old = controls.selection();
        let stale = thread::spawn(|| Ok("旧音频".to_owned()));
        controls.set_voice(Voice::Yunxi);

        let audio = current_audio(&controls, (old, Ok(stale)), |selection| {
            Ok(thread::spawn(move || {
                Ok(format!("{}：下一段正文", selection.voice.provider_id()))
            }))
        });
        assert_eq!(audio.unwrap().unwrap().1, "zh-CN-YunxiNeural：下一段正文");
    }
}
