use crate::local_reader::PreviewLibrary;
use hongguo_reader_demo::{
    book_download::{self, BookDownload, ChapterSource, Destination},
    library::BookOrigin,
    model::ChapterItem,
    read_aloud::{ExportEvent, Mp3Export, Mp3Synthesizer, ReadAloud, Voice},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::TryRecvError,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadTaskKind {
    ChapterAudio,
    BookText,
    BookAudio,
    TxtExport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Idle,
    Running,
    Finished,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize)]
pub struct DownloadSnapshot {
    pub supported_audio: bool,
    pub default_download_dir: String,
    pub status: DownloadStatus,
    pub kind: Option<DownloadTaskKind>,
    pub book_id: Option<String>,
    pub book_title: Option<String>,
    pub chapter_id: Option<String>,
    pub chapter_title: Option<String>,
    pub voice: Option<String>,
    pub done: usize,
    pub total: usize,
    pub unit: String,
    pub cancelling: bool,
    pub output_path: Option<String>,
    pub message: Option<String>,
    pub error: Option<String>,
}

enum ActiveHandle {
    Book(book_download::Job),
    ChapterAudio(Mp3Export),
}

impl ActiveHandle {
    fn cancel(&self) {
        match self {
            Self::Book(job) => job.cancel(),
            Self::ChapterAudio(job) => job.cancel(),
        }
    }
}

enum JobState {
    Idle,
    Preparing {
        ticket: u64,
        kind: DownloadTaskKind,
        book_id: String,
        book_title: String,
        chapter_id: Option<String>,
        chapter_title: Option<String>,
        voice: Option<String>,
        unit: &'static str,
        cancelled: Arc<AtomicBool>,
    },
    Running {
        kind: DownloadTaskKind,
        book_id: String,
        book_title: String,
        chapter_id: Option<String>,
        chapter_title: Option<String>,
        voice: Option<String>,
        done: usize,
        total: usize,
        unit: &'static str,
        cancelling: bool,
        handle: ActiveHandle,
    },
    Completed(DownloadSnapshot),
}

impl Default for JobState {
    fn default() -> Self {
        Self::Idle
    }
}

#[derive(Default)]
pub(crate) struct DownloadSession {
    generation: AtomicU64,
    inner: Mutex<JobState>,
    synthesizer: Mutex<Option<Mp3Synthesizer>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChapterTextDownloadRequest {
    pub book_id: String,
    pub chapter_id: String,
    pub origin: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChapterAudioExportRequest {
    pub book_id: String,
    pub chapter_id: String,
    pub origin: Option<String>,
    pub path: String,
    pub voice: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BookTextDownloadRequest {
    pub book_id: String,
    pub origin: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextExportRequest {
    pub book_id: String,
    pub chapter_id: Option<String>,
    pub origin: Option<String>,
    pub path: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BookAudioExportRequest {
    pub book_id: String,
    pub origin: Option<String>,
    pub folder: String,
    pub voice: Option<String>,
}

pub fn default_download_folder() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .map(|home| home.join("Downloads"))
        .filter(|dir| dir.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
}

pub fn suggested_chapter_mp3_path(base_dir: &Path, chapter_title: &str) -> String {
    let title = chapter_title.trim();
    let title = if title.is_empty() { "章节" } else { title };
    let clean: String = title
        .chars()
        .take(60)
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    base_dir
        .join(format!("栖读 - {}.mp3", clean.trim()))
        .to_string_lossy()
        .into_owned()
}

fn idle_snapshot() -> DownloadSnapshot {
    DownloadSnapshot {
        supported_audio: ReadAloud::SUPPORTED,
        default_download_dir: default_download_folder().to_string_lossy().into_owned(),
        status: DownloadStatus::Idle,
        kind: None,
        book_id: None,
        book_title: None,
        chapter_id: None,
        chapter_title: None,
        voice: None,
        done: 0,
        total: 0,
        unit: "章".into(),
        cancelling: false,
        output_path: None,
        message: None,
        error: None,
    }
}

fn poll_locked(state: &mut JobState) -> DownloadSnapshot {
    let finished = match state {
        JobState::Running {
            kind,
            book_id,
            book_title,
            chapter_id,
            chapter_title,
            voice,
            done,
            total,
            unit,
            cancelling,
            handle,
        } => match handle {
            ActiveHandle::Book(job) => loop {
                match job.events.try_recv() {
                    Ok(book_download::Event::Progress(count)) => *done = count,
                    Ok(book_download::Event::Finished(result)) => {
                        let snap = match result {
                            Ok(Some(folder)) => DownloadSnapshot {
                                supported_audio: ReadAloud::SUPPORTED,
                                default_download_dir: default_download_folder()
                                    .to_string_lossy()
                                    .into_owned(),
                                status: DownloadStatus::Finished,
                                kind: Some(*kind),
                                book_id: Some(book_id.clone()),
                                book_title: Some(book_title.clone()),
                                chapter_id: chapter_id.clone(),
                                chapter_title: chapter_title.clone(),
                                voice: voice.clone(),
                                done: *total,
                                total: *total,
                                unit: (*unit).into(),
                                cancelling: false,
                                output_path: Some(folder.to_string_lossy().into_owned()),
                                message: Some(format!(
                                    "{}：{}",
                                    if *kind == DownloadTaskKind::TxtExport {
                                        "TXT 已导出"
                                    } else {
                                        "整本听书已导出"
                                    },
                                    folder.display()
                                )),
                                error: None,
                            },
                            Ok(None) => DownloadSnapshot {
                                supported_audio: ReadAloud::SUPPORTED,
                                default_download_dir: default_download_folder()
                                    .to_string_lossy()
                                    .into_owned(),
                                status: DownloadStatus::Finished,
                                kind: Some(*kind),
                                book_id: Some(book_id.clone()),
                                book_title: Some(book_title.clone()),
                                chapter_id: chapter_id.clone(),
                                chapter_title: chapter_title.clone(),
                                voice: voice.clone(),
                                done: *total,
                                total: *total,
                                unit: (*unit).into(),
                                cancelling: false,
                                output_path: None,
                                message: Some("整本正文已下载，可从书架离线阅读。".into()),
                                error: None,
                            },
                            Err(err) => {
                                let is_cancelled = *cancelling || err.contains("已取消");
                                DownloadSnapshot {
                                    supported_audio: ReadAloud::SUPPORTED,
                                    default_download_dir: default_download_folder()
                                        .to_string_lossy()
                                        .into_owned(),
                                    status: if is_cancelled {
                                        DownloadStatus::Cancelled
                                    } else {
                                        DownloadStatus::Failed
                                    },
                                    kind: Some(*kind),
                                    book_id: Some(book_id.clone()),
                                    book_title: Some(book_title.clone()),
                                    chapter_id: chapter_id.clone(),
                                    chapter_title: chapter_title.clone(),
                                    voice: voice.clone(),
                                    done: *done,
                                    total: *total,
                                    unit: (*unit).into(),
                                    cancelling: false,
                                    output_path: None,
                                    message: None,
                                    error: Some(
                                        if is_cancelled && *kind == DownloadTaskKind::TxtExport {
                                            "任务已取消，未生成 TXT 文件。".into()
                                        } else {
                                            err
                                        },
                                    ),
                                }
                            }
                        };
                        break Some(snap);
                    }
                    Err(TryRecvError::Empty) => break None,
                    Err(TryRecvError::Disconnected) => {
                        break Some(DownloadSnapshot {
                            supported_audio: ReadAloud::SUPPORTED,
                            default_download_dir: default_download_folder()
                                .to_string_lossy()
                                .into_owned(),
                            status: DownloadStatus::Failed,
                            kind: Some(*kind),
                            book_id: Some(book_id.clone()),
                            book_title: Some(book_title.clone()),
                            chapter_id: chapter_id.clone(),
                            chapter_title: chapter_title.clone(),
                            voice: voice.clone(),
                            done: *done,
                            total: *total,
                            unit: (*unit).into(),
                            cancelling: false,
                            output_path: None,
                            message: None,
                            error: Some("任务意外中断，已完成的章节已保留。".into()),
                        });
                    }
                }
            },
            ActiveHandle::ChapterAudio(job) => loop {
                match job.events.try_recv() {
                    Ok(ExportEvent::Progress(current, count)) => {
                        *done = current;
                        *total = count;
                    }
                    Ok(ExportEvent::Finished(result)) => {
                        let snap = match result {
                            Ok(path) => DownloadSnapshot {
                                supported_audio: ReadAloud::SUPPORTED,
                                default_download_dir: default_download_folder()
                                    .to_string_lossy()
                                    .into_owned(),
                                status: DownloadStatus::Finished,
                                kind: Some(*kind),
                                book_id: Some(book_id.clone()),
                                book_title: Some(book_title.clone()),
                                chapter_id: chapter_id.clone(),
                                chapter_title: chapter_title.clone(),
                                voice: voice.clone(),
                                done: *total,
                                total: *total,
                                unit: (*unit).into(),
                                cancelling: false,
                                output_path: Some(path.to_string_lossy().into_owned()),
                                message: Some(format!("已保存：{}", path.display())),
                                error: None,
                            },
                            Err(err) => {
                                let is_cancelled = *cancelling || err.contains("已取消");
                                DownloadSnapshot {
                                    supported_audio: ReadAloud::SUPPORTED,
                                    default_download_dir: default_download_folder()
                                        .to_string_lossy()
                                        .into_owned(),
                                    status: if is_cancelled {
                                        DownloadStatus::Cancelled
                                    } else {
                                        DownloadStatus::Failed
                                    },
                                    kind: Some(*kind),
                                    book_id: Some(book_id.clone()),
                                    book_title: Some(book_title.clone()),
                                    chapter_id: chapter_id.clone(),
                                    chapter_title: chapter_title.clone(),
                                    voice: voice.clone(),
                                    done: *done,
                                    total: *total,
                                    unit: (*unit).into(),
                                    cancelling: false,
                                    output_path: None,
                                    message: None,
                                    error: Some(err),
                                }
                            }
                        };
                        break Some(snap);
                    }
                    Err(TryRecvError::Empty) => break None,
                    Err(TryRecvError::Disconnected) => {
                        break Some(DownloadSnapshot {
                            supported_audio: ReadAloud::SUPPORTED,
                            default_download_dir: default_download_folder()
                                .to_string_lossy()
                                .into_owned(),
                            status: DownloadStatus::Failed,
                            kind: Some(*kind),
                            book_id: Some(book_id.clone()),
                            book_title: Some(book_title.clone()),
                            chapter_id: chapter_id.clone(),
                            chapter_title: chapter_title.clone(),
                            voice: voice.clone(),
                            done: *done,
                            total: *total,
                            unit: (*unit).into(),
                            cancelling: false,
                            output_path: None,
                            message: None,
                            error: Some("导出意外中断".into()),
                        });
                    }
                }
            },
        },
        _ => None,
    };

    if let Some(snap) = finished {
        *state = JobState::Completed(snap.clone());
        return snap;
    }

    match state {
        JobState::Idle => idle_snapshot(),
        JobState::Preparing {
            kind,
            book_id,
            book_title,
            chapter_id,
            chapter_title,
            voice,
            unit,
            cancelled,
            ..
        } => DownloadSnapshot {
            supported_audio: ReadAloud::SUPPORTED,
            default_download_dir: default_download_folder().to_string_lossy().into_owned(),
            status: DownloadStatus::Running,
            kind: Some(*kind),
            book_id: Some(book_id.clone()),
            book_title: Some(book_title.clone()),
            chapter_id: chapter_id.clone(),
            chapter_title: chapter_title.clone(),
            voice: voice.clone(),
            done: 0,
            total: 0,
            unit: (*unit).into(),
            cancelling: cancelled.load(Ordering::Acquire),
            output_path: None,
            message: None,
            error: None,
        },
        JobState::Running {
            kind,
            book_id,
            book_title,
            chapter_id,
            chapter_title,
            voice,
            done,
            total,
            unit,
            cancelling,
            ..
        } => DownloadSnapshot {
            supported_audio: ReadAloud::SUPPORTED,
            default_download_dir: default_download_folder().to_string_lossy().into_owned(),
            status: DownloadStatus::Running,
            kind: Some(*kind),
            book_id: Some(book_id.clone()),
            book_title: Some(book_title.clone()),
            chapter_id: chapter_id.clone(),
            chapter_title: chapter_title.clone(),
            voice: voice.clone(),
            done: *done,
            total: *total,
            unit: (*unit).into(),
            cancelling: *cancelling,
            output_path: None,
            message: None,
            error: None,
        },
        JobState::Completed(snap) => {
            let mut latest = snap.clone();
            latest.default_download_dir = default_download_folder().to_string_lossy().into_owned();
            latest
        }
    }
}

fn project_without_creating(path: &Path, canonical_root: &Path) -> Result<PathBuf, String> {
    use std::path::Component;
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("保存路径不能包含上级目录跳转".into());
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|err| format!("无法获取当前工作目录：{err}"))?
            .join(path)
    };
    let mut missing_tail = Vec::new();
    let mut cursor = abs.as_path();
    loop {
        match cursor.symlink_metadata() {
            Ok(_) => break,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let Some(name) = cursor.file_name() else {
                    return Err("无效的保存路径".into());
                };
                missing_tail.push(name.to_os_string());
                cursor = cursor.parent().ok_or("无效的保存路径")?;
            }
            Err(err) => return Err(format!("无法检查保存路径：{err}")),
        }
    }
    if !missing_tail.is_empty() {
        let meta = cursor
            .metadata()
            .map_err(|err| format!("无法检查父级目录：{err}"))?;
        if !meta.is_dir() {
            return Err("保存路径的父级不是文件夹".into());
        }
    }
    let mut projected = cursor
        .canonicalize()
        .map_err(|err| format!("无法解析保存路径：{err}"))?;
    for part in missing_tail.iter().rev() {
        projected.push(part);
    }
    if projected.starts_with(canonical_root) {
        return Err("导出路径不能位于阅读器内部数据目录中".into());
    }
    Ok(projected)
}

fn validate_chapter_mp3_path_precheck(
    raw_path: &str,
    canonical_root: &Path,
) -> Result<PathBuf, String> {
    validate_export_file_precheck(raw_path, canonical_root, "mp3")
}

fn validate_export_file_precheck(
    raw_path: &str,
    canonical_root: &Path,
    extension: &str,
) -> Result<PathBuf, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("请输入保存路径".into());
    }
    if trimmed.ends_with(['/', '\\']) {
        return Err("保存路径必须包含文件名".into());
    }
    let mut candidate = PathBuf::from(trimmed);
    if !candidate
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        candidate.as_mut_os_string().push(format!(".{extension}"));
    }
    let valid_stem = candidate
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| !s.trim().is_empty() && !s.starts_with('.'));
    if !valid_stem {
        return Err("请输入有效的文件名".into());
    }
    match candidate.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => return Err("保存路径不能是符号链接".into()),
        Ok(meta) if meta.is_dir() => return Err("保存路径不能是文件夹".into()),
        Ok(_) => return Err("文件已存在，请换一个文件名".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("无法检查保存路径：{err}")),
    }
    let projected = project_without_creating(&candidate, canonical_root)?;
    match projected.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => return Err("保存路径不能是符号链接".into()),
        Ok(meta) if meta.is_dir() => return Err("保存路径不能是文件夹".into()),
        Ok(_) => return Err("文件已存在，请换一个文件名".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(projected),
        Err(err) => Err(format!("无法检查保存路径：{err}")),
    }
}

fn materialize_chapter_mp3_path(
    projected: &Path,
    canonical_root: &Path,
) -> Result<PathBuf, String> {
    let file_name = projected
        .file_name()
        .filter(|name| !name.is_empty())
        .ok_or("无效的保存路径")?
        .to_os_string();
    let parent = projected
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or("无效的保存路径")?;
    std::fs::create_dir_all(parent).map_err(|err| format!("无法创建目标文件夹：{err}"))?;
    let canonical_parent = parent
        .canonicalize()
        .map_err(|err| format!("无法解析保存文件夹：{err}"))?;
    let resolved = canonical_parent.join(file_name);
    if resolved.starts_with(canonical_root) {
        return Err("导出路径不能位于阅读器内部数据目录中".into());
    }
    match resolved.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => return Err("保存路径不能是符号链接".into()),
        Ok(meta) if meta.is_dir() => return Err("保存路径不能是文件夹".into()),
        Ok(_) => return Err("文件已存在，请换一个文件名".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(resolved),
        Err(err) => Err(format!("无法检查保存路径：{err}")),
    }
}

fn validate_book_audio_folder_precheck(
    raw_folder: &str,
    canonical_root: &Path,
) -> Result<PathBuf, String> {
    let trimmed = raw_folder.trim();
    if trimmed.is_empty() {
        return Err("请输入保存文件夹路径".into());
    }
    let folder = PathBuf::from(trimmed);
    match folder.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => return Err("保存路径不能是符号链接".into()),
        Ok(meta) if !meta.is_dir() => return Err("保存路径不是文件夹".into()),
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("无法检查保存文件夹：{err}")),
    }
    project_without_creating(&folder, canonical_root)
}

fn materialize_book_audio_folder(
    projected_folder: &Path,
    canonical_root: &Path,
) -> Result<PathBuf, String> {
    match projected_folder.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() => return Err("保存路径不能是符号链接".into()),
        Ok(meta) if !meta.is_dir() => return Err("保存路径不是文件夹".into()),
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("无法检查保存文件夹：{err}")),
    }
    std::fs::create_dir_all(projected_folder)
        .map_err(|err| format!("无法创建目标文件夹：{err}"))?;
    let canonical_folder = projected_folder
        .canonicalize()
        .map_err(|err| format!("无法解析目标文件夹：{err}"))?;
    if canonical_folder.starts_with(canonical_root) {
        return Err("导出文件夹不能位于阅读器内部数据目录中".into());
    }
    Ok(canonical_folder)
}

impl DownloadSession {
    fn synthesizer(&self) -> Option<Mp3Synthesizer> {
        self.synthesizer.lock().ok().and_then(|g| g.clone())
    }

    fn begin_prepare(
        &self,
        kind: DownloadTaskKind,
        book_id: String,
        book_title: String,
        chapter_id: Option<String>,
        chapter_title: Option<String>,
        voice: Option<String>,
        unit: &'static str,
    ) -> Result<(u64, Arc<AtomicBool>), String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "无法访问下载任务状态".to_owned())?;
        let _ = poll_locked(&mut guard);
        if matches!(
            *guard,
            JobState::Preparing { .. } | JobState::Running { .. }
        ) {
            return Err("已有正在进行的下载或导出任务，请等待完成或先取消".into());
        }
        let ticket = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let cancelled = Arc::new(AtomicBool::new(false));
        *guard = JobState::Preparing {
            ticket,
            kind,
            book_id,
            book_title,
            chapter_id,
            chapter_title,
            voice,
            unit,
            cancelled: Arc::clone(&cancelled),
        };
        Ok((ticket, cancelled))
    }

    fn abort_prepare(&self, ticket: u64) {
        if let Ok(mut guard) = self.inner.lock()
            && matches!(&*guard, JobState::Preparing { ticket: saved, .. } if *saved == ticket)
        {
            *guard = JobState::Idle;
        }
    }

    fn finish_prepare(
        &self,
        ticket: u64,
        book_title: String,
        chapter_title: Option<String>,
        total: usize,
        spawn: impl FnOnce() -> Result<ActiveHandle, String>,
    ) -> Result<DownloadSnapshot, String> {
        let pre_cancelled = {
            let guard = self
                .inner
                .lock()
                .map_err(|_| "无法访问下载任务状态".to_owned())?;
            match &*guard {
                JobState::Preparing {
                    ticket: saved,
                    cancelled,
                    ..
                } if *saved == ticket => cancelled.load(Ordering::Acquire),
                _ => true,
            }
        };
        if pre_cancelled {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| "无法访问下载任务状态".to_owned())?;
            if let JobState::Preparing {
                ticket: saved,
                kind,
                book_id,
                chapter_id,
                voice,
                unit,
                ..
            } = &*guard
                && *saved == ticket
            {
                let snap = DownloadSnapshot {
                    supported_audio: ReadAloud::SUPPORTED,
                    default_download_dir: default_download_folder().to_string_lossy().into_owned(),
                    status: DownloadStatus::Cancelled,
                    kind: Some(*kind),
                    book_id: Some(book_id.clone()),
                    book_title: Some(book_title),
                    chapter_id: chapter_id.clone(),
                    chapter_title,
                    voice: voice.clone(),
                    done: 0,
                    total,
                    unit: (*unit).into(),
                    cancelling: false,
                    output_path: None,
                    message: None,
                    error: Some(if *kind == DownloadTaskKind::ChapterAudio {
                        "已取消导出".into()
                    } else {
                        "任务已取消，已完成的章节已保留。".into()
                    }),
                };
                *guard = JobState::Completed(snap.clone());
                return Ok(snap);
            }
            return Ok(poll_locked(&mut guard));
        }

        let handle = match spawn() {
            Ok(h) => h,
            Err(err) => {
                self.abort_prepare(ticket);
                return Err(err);
            }
        };

        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "无法访问下载任务状态".to_owned())?;
        if let JobState::Preparing {
            ticket: saved,
            kind,
            book_id,
            chapter_id,
            voice,
            unit,
            cancelled,
            ..
        } = &*guard
            && *saved == ticket
        {
            let was_cancelled = cancelled.load(Ordering::Acquire);
            if was_cancelled {
                handle.cancel();
            }
            *guard = JobState::Running {
                kind: *kind,
                book_id: book_id.clone(),
                book_title,
                chapter_id: chapter_id.clone(),
                chapter_title,
                voice: voice.clone(),
                done: 0,
                total,
                unit: *unit,
                cancelling: was_cancelled,
                handle,
            };
            Ok(poll_locked(&mut guard))
        } else {
            handle.cancel();
            Ok(poll_locked(&mut guard))
        }
    }

    fn cancel_matching(&self, predicate: impl Fn(&str) -> bool) {
        if let Ok(mut guard) = self.inner.lock() {
            let _ = poll_locked(&mut guard);
            match &mut *guard {
                JobState::Preparing {
                    book_id, cancelled, ..
                } if predicate(book_id) => {
                    cancelled.store(true, Ordering::Release);
                }
                JobState::Running {
                    book_id,
                    cancelling,
                    handle,
                    ..
                } if predicate(book_id) => {
                    *cancelling = true;
                    handle.cancel();
                }
                JobState::Completed(snap)
                    if snap.status == DownloadStatus::Finished
                        && snap.book_id.as_deref().is_some_and(&predicate) =>
                {
                    *guard = JobState::Idle;
                }
                _ => {}
            }
        }
    }
}

impl PreviewLibrary {
    #[cfg(test)]
    pub(crate) fn set_download_synthesizer_for_test(&self, synth: Mp3Synthesizer) {
        *self.downloads.synthesizer.lock().unwrap() = Some(synth);
    }

    fn resolve_download_origin(&self, book_id: &str, hint: Option<&str>) -> Result<String, String> {
        match hint {
            Some("local") => Ok("local".into()),
            Some("hongguo") => Ok("hongguo".into()),
            Some(_) => Err("未知的书籍来源".into()),
            None => {
                let lib = self.library()?;
                let saved = lib
                    .books
                    .iter()
                    .find(|b| b.book.book_id == book_id)
                    .ok_or("找不到当前书籍")?;
                Ok(match saved.origin {
                    BookOrigin::Local { .. } => "local".into(),
                    BookOrigin::Hongguo => "hongguo".into(),
                })
            }
        }
    }

    fn resolve_voice(&self, voice: Option<&str>) -> Result<Voice, String> {
        match voice {
            Some(raw) if !raw.trim().is_empty() => {
                Voice::parse_id(raw.trim()).ok_or_else(|| "无效的朗读音色".into())
            }
            _ => Ok(self
                .library()
                .map(|lib| lib.settings.read_aloud_voice)
                .unwrap_or(Voice::Xiaoxiao)),
        }
    }

    fn canonical_library_root(&self) -> Result<PathBuf, String> {
        let root = self.root.as_ref().ok_or("尚未连接预览书库")?;
        if self.store.is_none() {
            return Err("尚未连接预览书库".into());
        }
        root.canonicalize()
            .map_err(|err| format!("无法解析书库目录：{err}"))
    }

    pub fn download_task_state(&self) -> Result<DownloadSnapshot, String> {
        let mut guard = self
            .downloads
            .inner
            .lock()
            .map_err(|_| "无法访问下载任务状态".to_owned())?;
        Ok(poll_locked(&mut guard))
    }

    pub fn download_offline_chapter(
        &self,
        req: ChapterTextDownloadRequest,
    ) -> Result<String, String> {
        let origin = self.resolve_download_origin(&req.book_id, req.origin.as_deref())?;
        if origin != "hongguo" {
            return Err("本地书籍正文已保存在本地，无需离线下载".into());
        }
        let root = self.canonical_library_root()?;
        self.online_book_for_download_with(
            &req.book_id,
            Some(&req.chapter_id),
            true,
            |book, chapters, text| {
                let text = text.ok_or_else(|| "本章没有可离线保存的正文".to_owned())?;
                book_download::save_offline_chapter(
                    &root.join("reader-cache.sqlite"),
                    book,
                    chapters,
                    &req.chapter_id,
                    text,
                )
            },
        )?;
        Ok("本章正文已下载，可从书架离线阅读。".into())
    }

    pub fn start_chapter_audio_export(
        &self,
        req: ChapterAudioExportRequest,
    ) -> Result<DownloadSnapshot, String> {
        let synth = self.downloads.synthesizer();
        if !ReadAloud::SUPPORTED && synth.is_none() {
            return Err("当前系统不支持导出听书".into());
        }
        let canonical_root = self.canonical_library_root()?;
        let voice = self.resolve_voice(req.voice.as_deref())?;
        let origin = self.resolve_download_origin(&req.book_id, req.origin.as_deref())?;
        let projected_path = validate_chapter_mp3_path_precheck(&req.path, &canonical_root)?;

        let (ticket, cancelled) = self.downloads.begin_prepare(
            DownloadTaskKind::ChapterAudio,
            req.book_id.clone(),
            String::new(),
            Some(req.chapter_id.clone()),
            None,
            Some(voice.id().into()),
            "段",
        )?;

        let loaded = (|| -> Result<(String, String, String, PathBuf), String> {
            let (book_title, ch_title, text) = match origin.as_str() {
                "local" => self.with_local_book(&req.book_id, |saved, parsed| {
                    let ch = parsed
                        .chapters
                        .iter()
                        .find(|c| c.item_id == req.chapter_id)
                        .ok_or_else(|| "找不到当前章节".to_owned())?;
                    Ok((saved.book.title.clone(), ch.title.clone(), ch.text.clone()))
                })?,
                "hongguo" => {
                    let (book, chapters, text) =
                        self.online_book_for_download(&req.book_id, Some(&req.chapter_id), false)?;
                    let ch_title = chapters
                        .iter()
                        .find(|c| c.item_id == req.chapter_id)
                        .map(|c| c.title.clone())
                        .ok_or_else(|| "找不到当前章节".to_owned())?;
                    let text = text.ok_or_else(|| "本章没有可朗读的正文".to_owned())?;
                    (book.title, ch_title, text)
                }
                _ => return Err("未知的书籍来源".into()),
            };
            if text.trim().is_empty() {
                return Err("本章没有可朗读的正文".into());
            }
            if cancelled.load(Ordering::Acquire) {
                return Err("已取消导出".into());
            }
            let target_path = materialize_chapter_mp3_path(&projected_path, &canonical_root)?;
            Ok((book_title, ch_title, text, target_path))
        })();

        let (book_title, chapter_title, text, target_path) = match loaded {
            Ok(tuple) => tuple,
            Err(err) => {
                self.downloads.abort_prepare(ticket);
                return Err(err);
            }
        };

        self.downloads
            .finish_prepare(ticket, book_title, Some(chapter_title), 0, move || {
                let job = match synth {
                    Some(custom) => Mp3Export::start_with(target_path, text, voice, custom)?,
                    None => Mp3Export::start(target_path, text, voice)?,
                };
                Ok(ActiveHandle::ChapterAudio(job))
            })
    }

    pub fn start_book_text_download(
        &self,
        req: BookTextDownloadRequest,
    ) -> Result<DownloadSnapshot, String> {
        let origin = self.resolve_download_origin(&req.book_id, req.origin.as_deref())?;
        if origin != "hongguo" {
            return Err("本地书籍正文已保存在本地，无需离线下载".into());
        }
        let root = self.canonical_library_root()?;

        let (ticket, _cancelled) = self.downloads.begin_prepare(
            DownloadTaskKind::BookText,
            req.book_id.clone(),
            String::new(),
            None,
            None,
            None,
            "章",
        )?;

        let prepared = (|| -> Result<BookDownload, String> {
            let (book, chapters, _) = self.online_book_for_download(&req.book_id, None, true)?;
            if chapters.is_empty() {
                return Err("当前书籍目录为空".into());
            }
            let sender = self.online_downloads_sender()?;
            Ok(BookDownload {
                book,
                chapters,
                source: ChapterSource::Online(sender),
            })
        })();

        let input = match prepared {
            Ok(val) => val,
            Err(err) => {
                self.downloads.abort_prepare(ticket);
                return Err(err);
            }
        };
        let book_title = input.book.title.clone();
        let total = input.chapters.len();
        let cache_path = root.join("reader-cache.sqlite");

        self.downloads
            .finish_prepare(ticket, book_title, None, total, move || {
                let job = book_download::Job::start(input, Destination::Text(cache_path))?;
                Ok(ActiveHandle::Book(job))
            })
    }

    pub fn start_txt_export(&self, req: TextExportRequest) -> Result<DownloadSnapshot, String> {
        let root = self.canonical_library_root()?;
        let origin = self.resolve_download_origin(&req.book_id, req.origin.as_deref())?;
        let projected = validate_export_file_precheck(&req.path, &root, "txt")?;
        let (ticket, cancelled) = self.downloads.begin_prepare(
            DownloadTaskKind::TxtExport,
            req.book_id.clone(),
            String::new(),
            req.chapter_id.clone(),
            None,
            None,
            "章",
        )?;
        let prepared = (|| -> Result<(BookDownload, Option<PathBuf>, PathBuf), String> {
            let (input, cache) = match origin.as_str() {
                "local" => {
                    let input = self.with_local_book(&req.book_id, |saved, parsed| {
                        let chapters: Vec<_> = parsed
                            .chapters
                            .iter()
                            .enumerate()
                            .filter(|(_, chapter)| {
                                req.chapter_id
                                    .as_ref()
                                    .is_none_or(|id| id == &chapter.item_id)
                            })
                            .map(|(index, ch)| ChapterItem {
                                item_id: ch.item_id.clone(),
                                title: ch.title.clone(),
                                chapter_index: index as u32,
                            })
                            .collect();
                        if chapters.is_empty() {
                            return Err("找不到要导出的章节".into());
                        }
                        let bodies = parsed
                            .chapters
                            .iter()
                            .filter(|ch| req.chapter_id.as_ref().is_none_or(|id| id == &ch.item_id))
                            .map(|ch| (ch.item_id.clone(), ch.text.clone()))
                            .collect();
                        Ok(BookDownload {
                            book: saved.book.clone(),
                            chapters,
                            source: ChapterSource::Local(bodies),
                        })
                    })?;
                    (input, None)
                }
                "hongguo" => {
                    let (book, mut chapters, text) = self.online_book_for_download(
                        &req.book_id,
                        req.chapter_id.as_deref(),
                        false,
                    )?;
                    if let Some(id) = &req.chapter_id {
                        chapters.retain(|chapter| &chapter.item_id == id);
                        let text = text.ok_or("本章没有可导出的正文")?;
                        let bodies = HashMap::from([(id.clone(), text)]);
                        (
                            BookDownload {
                                book,
                                chapters,
                                source: ChapterSource::Local(bodies),
                            },
                            None,
                        )
                    } else {
                        if chapters.is_empty() {
                            return Err("当前书籍目录为空".into());
                        }
                        (
                            BookDownload {
                                book,
                                chapters,
                                source: ChapterSource::Online(self.online_downloads_sender()?),
                            },
                            Some(root.join("reader-cache.sqlite")),
                        )
                    }
                }
                _ => return Err("未知的书籍来源".into()),
            };
            if cancelled.load(Ordering::Acquire) {
                return Err("任务已取消".into());
            }
            let path = materialize_chapter_mp3_path(&projected, &root)?;
            Ok((input, cache, path))
        })();
        let (input, cache, path) = match prepared {
            Ok(value) => value,
            Err(error) => {
                self.downloads.abort_prepare(ticket);
                return Err(error);
            }
        };
        let title = input.book.title.clone();
        let chapter_title = req
            .chapter_id
            .as_ref()
            .and_then(|_| input.chapters.first().map(|ch| ch.title.clone()));
        let total = input.chapters.len();
        self.downloads
            .finish_prepare(ticket, title, chapter_title, total, move || {
                let job =
                    book_download::Job::start(input, Destination::ExportText { path, cache })?;
                Ok(ActiveHandle::Book(job))
            })
    }

    pub fn start_book_audio_export(
        &self,
        req: BookAudioExportRequest,
    ) -> Result<DownloadSnapshot, String> {
        let synth = self.downloads.synthesizer();
        if !ReadAloud::SUPPORTED && synth.is_none() {
            return Err("当前系统不支持导出听书".into());
        }
        let canonical_root = self.canonical_library_root()?;
        let voice = self.resolve_voice(req.voice.as_deref())?;
        let origin = self.resolve_download_origin(&req.book_id, req.origin.as_deref())?;
        let projected_folder = validate_book_audio_folder_precheck(&req.folder, &canonical_root)?;

        let (ticket, cancelled) = self.downloads.begin_prepare(
            DownloadTaskKind::BookAudio,
            req.book_id.clone(),
            String::new(),
            None,
            None,
            Some(voice.id().into()),
            "章",
        )?;

        let prepared = (|| -> Result<(BookDownload, PathBuf), String> {
            let input = match origin.as_str() {
                "local" => self.with_local_book(&req.book_id, |saved, parsed| {
                    if parsed.chapters.is_empty() {
                        return Err("当前书籍目录为空".into());
                    }
                    let mut chapters = Vec::with_capacity(parsed.chapters.len());
                    let mut map = HashMap::with_capacity(parsed.chapters.len());
                    for (idx, ch) in parsed.chapters.iter().enumerate() {
                        chapters.push(ChapterItem {
                            item_id: ch.item_id.clone(),
                            title: ch.title.clone(),
                            chapter_index: idx as u32,
                        });
                        map.insert(ch.item_id.clone(), ch.text.clone());
                    }
                    Ok(BookDownload {
                        book: saved.book.clone(),
                        chapters,
                        source: ChapterSource::Local(map),
                    })
                })?,
                "hongguo" => {
                    let (book, chapters, _) =
                        self.online_book_for_download(&req.book_id, None, false)?;
                    if chapters.is_empty() {
                        return Err("当前书籍目录为空".into());
                    }
                    let sender = self.online_downloads_sender()?;
                    BookDownload {
                        book,
                        chapters,
                        source: ChapterSource::Online(sender),
                    }
                }
                _ => return Err("未知的书籍来源".into()),
            };
            if cancelled.load(Ordering::Acquire) {
                return Err("任务已取消，已完成的章节已保留。".into());
            }
            let target_folder = materialize_book_audio_folder(&projected_folder, &canonical_root)?;
            Ok((input, target_folder))
        })();

        let (input, target_folder) = match prepared {
            Ok(val) => val,
            Err(err) => {
                self.downloads.abort_prepare(ticket);
                return Err(err);
            }
        };
        let book_title = input.book.title.clone();
        let total = input.chapters.len();

        self.downloads
            .finish_prepare(ticket, book_title, None, total, move || {
                let job = book_download::Job::start_with_synthesizer(
                    input,
                    Destination::Audio(target_folder, voice),
                    synth,
                )?;
                Ok(ActiveHandle::Book(job))
            })
    }

    pub fn download_task_cancel(&self) -> Result<DownloadSnapshot, String> {
        let mut guard = self
            .downloads
            .inner
            .lock()
            .map_err(|_| "无法访问下载任务状态".to_owned())?;
        let _ = poll_locked(&mut guard);
        match &mut *guard {
            JobState::Preparing { cancelled, .. } => {
                cancelled.store(true, Ordering::Release);
            }
            JobState::Running {
                cancelling, handle, ..
            } => {
                *cancelling = true;
                handle.cancel();
            }
            _ => {}
        }
        Ok(poll_locked(&mut guard))
    }

    pub fn download_task_dismiss(&self) -> Result<DownloadSnapshot, String> {
        let mut guard = self
            .downloads
            .inner
            .lock()
            .map_err(|_| "无法访问下载任务状态".to_owned())?;
        let _ = poll_locked(&mut guard);
        if matches!(*guard, JobState::Completed(_)) {
            *guard = JobState::Idle;
        }
        Ok(poll_locked(&mut guard))
    }

    pub fn download_task_shutdown(
        &self,
        timeout: std::time::Duration,
    ) -> Result<DownloadSnapshot, String> {
        let mut snap = self.download_task_cancel()?;
        let deadline = std::time::Instant::now() + timeout;
        while snap.status == DownloadStatus::Running && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(15));
            snap = self.download_task_state()?;
        }
        Ok(snap)
    }

    pub(super) fn cancel_download_for_book(&self, book_id: &str) {
        self.downloads.cancel_matching(|active| active == book_id);
    }

    pub(super) fn cancel_download_if_book_missing(&self) {
        let Ok(lib) = self.library() else {
            self.cancel_all_downloads();
            return;
        };
        self.downloads
            .cancel_matching(|active| !lib.books.iter().any(|saved| saved.book.book_id == active));
    }

    pub(super) fn cancel_all_downloads(&self) {
        self.downloads.cancel_matching(|_| true);
    }
}

fn pick_export_save_path_macos(
    default_name: &str,
    extension: &str,
    prompt: &str,
) -> Result<Option<String>, String> {
    if !cfg!(target_os = "macos") {
        return Err("当前平台暂不支持原生文件选择器，请直接输入保存路径".into());
    }
    let clean_name = Path::new(default_name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("栖读 - 章节");
    let clean_name = if Path::new(clean_name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        clean_name.to_owned()
    } else {
        format!("{clean_name}.{extension}")
    };
    let output = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv\nset defName to item 1 of argv\nset promptText to item 2 of argv\nPOSIX path of (choose file name with prompt promptText default name defName)\nend run",
            "--",
            &clean_name,
            prompt,
        ])
        .output()
        .map_err(|_| "无法调用系统保存对话框".to_owned())?;
    if !output.status.success() {
        return if String::from_utf8_lossy(&output.stderr).contains("(-128)") {
            Ok(None)
        } else {
            Err("无法读取所选保存路径".into())
        };
    }
    let mut path = String::from_utf8(output.stdout).map_err(|_| "保存路径编码无效".to_owned())?;
    while path.ends_with(['\n', '\r']) {
        path.pop();
    }
    Ok(Some(path))
}

fn pick_folder_macos() -> Result<Option<String>, String> {
    if !cfg!(target_os = "macos") {
        return Err("当前平台暂不支持原生文件夹选择器，请直接输入目录路径".into());
    }
    let output = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "POSIX path of (choose folder with prompt \"选择导出目录\")",
        ])
        .output()
        .map_err(|_| "无法调用系统文件夹选择器".to_owned())?;
    if !output.status.success() {
        return if String::from_utf8_lossy(&output.stderr).contains("(-128)") {
            Ok(None)
        } else {
            Err("无法读取所选目录路径".into())
        };
    }
    let mut path = String::from_utf8(output.stdout).map_err(|_| "目录路径编码无效".to_owned())?;
    while path.ends_with(['\n', '\r']) {
        path.pop();
    }
    Ok(Some(path))
}

#[tauri::command]
pub fn download_task_state(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<DownloadSnapshot, String> {
    state
        .inner()
        .as_ref()
        .map_err(Clone::clone)?
        .download_task_state()
}

#[tauri::command]
pub async fn download_offline_chapter(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    request: ChapterTextDownloadRequest,
) -> Result<String, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.download_offline_chapter(request))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn start_chapter_audio_export(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    request: ChapterAudioExportRequest,
) -> Result<DownloadSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.start_chapter_audio_export(request))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn start_book_text_download(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    request: BookTextDownloadRequest,
) -> Result<DownloadSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.start_book_text_download(request))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn start_txt_export(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    request: TextExportRequest,
) -> Result<DownloadSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.start_txt_export(request))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn start_book_audio_export(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
    request: BookAudioExportRequest,
) -> Result<DownloadSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || library.start_book_audio_export(request))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn download_task_cancel(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<DownloadSnapshot, String> {
    state
        .inner()
        .as_ref()
        .map_err(Clone::clone)?
        .download_task_cancel()
}

#[tauri::command]
pub fn download_task_dismiss(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<DownloadSnapshot, String> {
    state
        .inner()
        .as_ref()
        .map_err(Clone::clone)?
        .download_task_dismiss()
}

#[tauri::command]
pub async fn download_task_shutdown(
    state: tauri::State<'_, Result<Arc<PreviewLibrary>, String>>,
) -> Result<DownloadSnapshot, String> {
    let library = state.inner().clone()?;
    tauri::async_runtime::spawn_blocking(move || {
        library.download_task_shutdown(std::time::Duration::from_millis(1200))
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn pick_audio_export_file(
    default_name: Option<String>,
) -> Result<Option<String>, String> {
    let suggested = suggested_chapter_mp3_path(
        &default_download_folder(),
        default_name.as_deref().unwrap_or("章节"),
    );
    tauri::async_runtime::spawn_blocking(move || {
        pick_export_save_path_macos(&suggested, "mp3", "选择听书 MP3 保存位置")
    })
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn pick_txt_export_file(
    default_name: Option<String>,
) -> Result<Option<String>, String> {
    let suggested = default_name.unwrap_or_else(|| "栖读 - 章节".into());
    tauri::async_runtime::spawn_blocking(move || {
        pick_export_save_path_macos(&suggested, "txt", "选择 TXT 保存位置")
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn pick_audio_export_folder() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(pick_folder_macos)
        .await
        .map_err(|err| err.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use hongguo_reader_demo::{
        library::Library,
        local_books::{ImportInput, commit_book, prepare_book},
        model::{Book, ChapterItem},
        worker::{DownloadChapter, WorkerHandle},
    };
    use serde_json::json;
    use std::{
        sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        time::{Duration, Instant},
    };

    fn wait_until(mut pred: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if pred() {
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(pred(), "condition timed out");
    }

    fn seed_local_and_online() -> (tempfile::TempDir, String, PreviewLibrary) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("sample.txt");
        std::fs::write(
            &source,
            "第一章 晨雾\n第一段正文。\n第二段正文。\n\n第二章 夜航\n夜航第一段。\n夜航第二段。\n",
        )
        .unwrap();
        let prepared = prepare_book(ImportInput::File(source)).unwrap();
        let committed = commit_book(dir.path(), prepared, "本地测试书".into()).unwrap();
        let local_id = committed.book.book_id.clone();
        let mut lib = Library::open(dir.path().join("library.json")).unwrap();
        lib.register_local(committed.book, committed.format);
        lib.save().unwrap();

        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("library.json")).unwrap())
                .unwrap();
        raw["reading_stats"] = json!({"2026-12-03": {"100": {"title": "云海志", "totals": {"reading_ms": 180000, "listening_ms": 0}}}});
        raw["future_extension"] = json!({"days": {"2026-12-03": 180}});
        std::fs::write(
            dir.path().join("library.json"),
            serde_json::to_vec(&raw).unwrap(),
        )
        .unwrap();

        let preview = PreviewLibrary::open(Some(dir.path()), &[]).unwrap();
        let online_book = Book {
            book_id: "100".into(),
            title: "云海志".into(),
            author: "星河".into(),
        };
        let catalog = vec![
            ChapterItem {
                item_id: "10".into(),
                title: "第1章 起风".into(),
                chapter_index: 0,
            },
            ChapterItem {
                item_id: "11".into(),
                title: "第2章 听潮".into(),
                chapter_index: 1,
            },
            ChapterItem {
                item_id: "12".into(),
                title: "第3章 归帆".into(),
                chapter_index: 2,
            },
        ];
        preview.seed_online_book_for_test(
            online_book,
            catalog,
            &[("10", "起风第一段。\n起风第二段。")],
        );
        (dir, local_id, preview)
    }

    #[test]
    fn txt_exports_local_book_and_single_chapter_without_overwriting() {
        let (_dir, id, preview) = seed_local_and_online();
        let out = tempfile::tempdir().unwrap();
        let book_path = out.path().join("book.txt");
        preview
            .start_txt_export(TextExportRequest {
                book_id: id.clone(),
                chapter_id: None,
                origin: Some("local".into()),
                path: book_path.to_string_lossy().into_owned(),
            })
            .unwrap();
        wait_until(|| preview.download_task_state().unwrap().status != DownloadStatus::Running);
        assert_eq!(
            preview.download_task_state().unwrap().status,
            DownloadStatus::Finished
        );
        let book = std::fs::read_to_string(&book_path).unwrap();
        assert!(book.contains("第一段正文"));
        assert!(book.contains("夜航第二段"));
        assert!(
            preview
                .start_txt_export(TextExportRequest {
                    book_id: id.clone(),
                    chapter_id: None,
                    origin: Some("local".into()),
                    path: book_path.to_string_lossy().into_owned(),
                })
                .is_err()
        );
        let chapter_path = out.path().join("chapter.txt");
        preview
            .start_txt_export(TextExportRequest {
                book_id: id,
                chapter_id: Some("local-chapter:0".into()),
                origin: Some("local".into()),
                path: chapter_path.to_string_lossy().into_owned(),
            })
            .unwrap();
        wait_until(|| preview.download_task_state().unwrap().status != DownloadStatus::Running);
        assert_eq!(
            preview.download_task_state().unwrap().status,
            DownloadStatus::Finished
        );
        let chapter = std::fs::read_to_string(chapter_path).unwrap();
        assert!(chapter.contains("第一段正文"));
        assert!(!chapter.contains("夜航第二段"));
    }

    #[test]
    fn txt_export_fetches_missing_online_chapters_and_pins_them() {
        let (dir, _, preview) = seed_local_and_online();
        let output = tempfile::tempdir().unwrap();
        let path = output.path().join("online.txt");
        let (cmd_tx, _cmd_rx) = mpsc::sync_channel(2);
        let (_evt_tx, evt_rx) = mpsc::sync_channel(2);
        let (dl_tx, dl_rx) = mpsc::sync_channel::<DownloadChapter>(1);
        preview.inject_online_worker_for_test(WorkerHandle::from_channels_with_downloads(
            cmd_tx,
            None,
            Some(dl_tx),
            evt_rx,
        ));
        let server = std::thread::spawn(move || {
            while let Ok(req) = dl_rx.recv_timeout(Duration::from_secs(2)) {
                let _ = req.reply.send(Ok(format!("章节{}正文", req.item)));
            }
        });
        preview
            .start_txt_export(TextExportRequest {
                book_id: "100".into(),
                chapter_id: None,
                origin: Some("hongguo".into()),
                path: path.to_string_lossy().into_owned(),
            })
            .unwrap();
        wait_until(|| preview.download_task_state().unwrap().status != DownloadStatus::Running);
        assert_eq!(
            preview.download_task_state().unwrap().status,
            DownloadStatus::Finished
        );
        let text = std::fs::read_to_string(path).unwrap();
        for id in ["10", "11", "12"] {
            assert!(text.contains(&format!("章节{id}正文")));
        }
        let db = rusqlite::Connection::open(dir.path().join("reader-cache.sqlite")).unwrap();
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM offline_v1 WHERE item <> ''",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 3);
        drop(preview);
        server.join().unwrap();
    }

    #[test]
    fn cancelled_txt_export_reports_no_output_without_claiming_saved_chapters() {
        let (_dir, _, preview) = seed_local_and_online();
        let output = tempfile::tempdir().unwrap();
        let path = output.path().join("cancel.txt");
        let (cmd_tx, _cmd_rx) = mpsc::sync_channel(2);
        let (_evt_tx, evt_rx) = mpsc::sync_channel(2);
        let (dl_tx, dl_rx) = mpsc::sync_channel::<DownloadChapter>(1);
        preview.inject_online_worker_for_test(WorkerHandle::from_channels_with_downloads(
            cmd_tx,
            None,
            Some(dl_tx),
            evt_rx,
        ));
        preview
            .start_txt_export(TextExportRequest {
                book_id: "100".into(),
                chapter_id: None,
                origin: Some("hongguo".into()),
                path: path.to_string_lossy().into_owned(),
            })
            .unwrap();
        let request = dl_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        preview.download_task_cancel().unwrap();
        wait_until(|| preview.download_task_state().unwrap().status != DownloadStatus::Running);
        let result = preview.download_task_state().unwrap();
        assert_eq!(result.status, DownloadStatus::Cancelled);
        assert_eq!(
            result.error.as_deref(),
            Some("任务已取消，未生成 TXT 文件。")
        );
        assert!(!path.exists());
        assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 0);
        drop(request);
    }

    #[test]
    fn single_chapter_offline_download_pins_cache_preserves_unknown_fields_and_survives_clear() {
        let (dir, local_id, preview) = seed_local_and_online();

        assert!(
            preview
                .download_offline_chapter(ChapterTextDownloadRequest {
                    book_id: local_id,
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                })
                .is_err(),
            "local books must not write online offline_v1 cache"
        );
        assert!(
            preview
                .download_offline_chapter(ChapterTextDownloadRequest {
                    book_id: "100".into(),
                    chapter_id: "11".into(),
                    origin: Some("hongguo".into()),
                })
                .is_err(),
            "unloaded chapter must fail cleanly"
        );

        let msg = preview
            .download_offline_chapter(ChapterTextDownloadRequest {
                book_id: "100".into(),
                chapter_id: "10".into(),
                origin: Some("hongguo".into()),
            })
            .unwrap();
        assert_eq!(msg, "本章正文已下载，可从书架离线阅读。");

        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("library.json")).unwrap())
                .unwrap();
        assert_eq!(
            saved["reading_stats"]["2026-12-03"]["100"]["totals"]["reading_ms"],
            180000
        );
        assert_eq!(saved["future_extension"]["days"]["2026-12-03"], 180);
        assert!(
            saved["books"]
                .as_array()
                .unwrap()
                .iter()
                .any(|b| b["book"]["book_id"] == "100")
        );

        // Even if memory is cleared and clear_online_cache runs, offline_v1 body survives!
        let (cmd_tx, cmd_rx) = mpsc::sync_channel(2);
        let (evt_tx, evt_rx) = mpsc::sync_channel(2);
        preview.inject_online_worker_for_test(WorkerHandle::from_channels(cmd_tx, evt_rx));
        let worker_reply = std::thread::spawn(move || {
            let req = cmd_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            evt_tx
                .send(hongguo_reader_demo::worker::WorkerResult {
                    generation: req.generation,
                    event: hongguo_reader_demo::worker::WorkerEvent::CacheCleared,
                })
                .unwrap();
        });
        preview.clear_online_cache().unwrap();
        worker_reply.join().unwrap();
        preview.clear_online_memory_chapters_for_test();
        assert_eq!(
            preview.online_loaded_chapter_text("100", "10").unwrap(),
            "起风第一段。\n起风第二段。"
        );
    }

    #[test]
    fn chapter_mp3_export_validates_paths_reports_progress_and_cancels_cleanly() {
        let (dir, local_id, preview) = seed_local_and_online();
        let out_dir = tempfile::tempdir().unwrap();

        // Reject exporting inside protected library root
        assert!(
            preview
                .start_chapter_audio_export(ChapterAudioExportRequest {
                    book_id: local_id.clone(),
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                    path: dir.path().join("inside.mp3").to_string_lossy().into_owned(),
                    voice: Some("yunxi".into()),
                })
                .is_err()
        );

        preview.set_download_synthesizer_for_test(Arc::new(|part, voice, _stop| {
            std::thread::sleep(Duration::from_millis(20));
            Ok(format!("[{}:{part}]", voice.id()).into_bytes())
        }));

        // Auto-appends .mp3 when missing extension
        let target_no_ext = out_dir.path().join("第一章导出");
        let snap = preview
            .start_chapter_audio_export(ChapterAudioExportRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:0".into(),
                origin: Some("local".into()),
                path: target_no_ext.to_string_lossy().into_owned(),
                voice: Some("yunxi".into()),
            })
            .unwrap();
        assert_eq!(snap.status, DownloadStatus::Running);
        assert_eq!(snap.kind, Some(DownloadTaskKind::ChapterAudio));
        assert_eq!(snap.unit, "段");

        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Finished);
        let done_snap = preview.download_task_state().unwrap();
        let expected_mp3 = out_dir.path().join("第一章导出.mp3");
        assert!(expected_mp3.is_file());
        assert_eq!(
            PathBuf::from(done_snap.output_path.as_deref().unwrap())
                .canonicalize()
                .unwrap(),
            expected_mp3.canonicalize().unwrap()
        );

        // Existing file is rejected without overwriting
        assert!(
            preview
                .start_chapter_audio_export(ChapterAudioExportRequest {
                    book_id: local_id.clone(),
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                    path: expected_mp3.to_string_lossy().into_owned(),
                    voice: Some("yunxi".into()),
                })
                .is_err()
        );

        // Cancel mid-export leaves no target file and blocks concurrent starts until unwound
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate = Mutex::new(gate_rx);
        preview.set_download_synthesizer_for_test(Arc::new(move |part, _voice, stop| {
            let _ = entered_tx.send(());
            let _ = gate.lock().unwrap().recv_timeout(Duration::from_secs(2));
            if stop.load(Ordering::Relaxed) {
                return Err("已取消导出".into());
            }
            Ok(part.as_bytes().to_vec())
        }));
        let cancel_path = out_dir.path().join("取消测试.mp3");
        preview
            .start_chapter_audio_export(ChapterAudioExportRequest {
                book_id: "100".into(),
                chapter_id: "10".into(),
                origin: Some("hongguo".into()),
                path: cancel_path.to_string_lossy().into_owned(),
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let cancelling = preview.download_task_cancel().unwrap();
        assert!(cancelling.cancelling);
        assert!(
            preview
                .start_chapter_audio_export(ChapterAudioExportRequest {
                    book_id: local_id,
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                    path: out_dir
                        .path()
                        .join("冲突.mp3")
                        .to_string_lossy()
                        .into_owned(),
                    voice: Some("xiaoxiao".into()),
                })
                .is_err()
        );
        let _ = gate_tx.send(());
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Cancelled);
        assert!(!cancel_path.exists());
        assert_eq!(
            preview.download_task_dismiss().unwrap().status,
            DownloadStatus::Idle
        );
    }

    #[test]
    fn whole_book_text_and_audio_support_cancel_breakpoint_resume_and_lifecycle_cleanup() {
        let (_dir, local_id, preview) = seed_local_and_online();
        let out_dir = tempfile::tempdir().unwrap();

        let (cmd_tx, _cmd_rx) = mpsc::sync_channel(2);
        let (_evt_tx, evt_rx) = mpsc::sync_channel(2);
        let (dl_tx, dl_rx) = mpsc::sync_channel::<DownloadChapter>(1);
        preview.inject_online_worker_for_test(WorkerHandle::from_channels_with_downloads(
            cmd_tx,
            None,
            Some(dl_tx),
            evt_rx,
        ));

        let fetched_items = Arc::new(Mutex::new(Vec::new()));
        let fetched_clone = Arc::clone(&fetched_items);
        let (hold_ch2_tx, hold_ch2_rx) = mpsc::channel::<()>();
        let hold_ch2 = Mutex::new(Some(hold_ch2_rx));
        let server = std::thread::spawn(move || {
            while let Ok(req) = dl_rx.recv_timeout(Duration::from_secs(3)) {
                fetched_clone.lock().unwrap().push(req.item.clone());
                if req.item == "11"
                    && let Some(rx) = hold_ch2.lock().unwrap().take()
                {
                    let _ = rx.recv_timeout(Duration::from_secs(3));
                }
                if !req.cancelled.load(Ordering::Relaxed) {
                    let _ = req.reply.send(Ok(format!("章节{}离线正文。", req.item)));
                }
            }
        });

        let snap = preview
            .start_book_text_download(BookTextDownloadRequest {
                book_id: "100".into(),
                origin: Some("hongguo".into()),
            })
            .unwrap();
        assert_eq!(snap.total, 3);
        wait_until(|| preview.download_task_state().unwrap().done >= 1);
        preview.download_task_cancel().unwrap();
        let _ = hold_ch2_tx.send(());
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Cancelled);

        fetched_items.lock().unwrap().clear();
        preview
            .start_book_text_download(BookTextDownloadRequest {
                book_id: "100".into(),
                origin: Some("hongguo".into()),
            })
            .unwrap();
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Finished);
        assert_eq!(
            fetched_items.lock().unwrap().as_slice(),
            &["11", "12"],
            "completed chapter 10 must be skipped on resume"
        );
        preview.drop_online_worker_for_test();
        server.join().unwrap();

        let synth_calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = Arc::clone(&synth_calls);
        let (audio_hold_tx, audio_hold_rx) = mpsc::channel::<()>();
        let audio_hold = Mutex::new(Some(audio_hold_rx));
        preview.set_download_synthesizer_for_test(Arc::new(move |part, voice, stop| {
            let n = calls_clone.fetch_add(1, Ordering::SeqCst);
            if n >= 2
                && let Some(rx) = audio_hold.lock().unwrap().take()
            {
                let _ = rx.recv_timeout(Duration::from_secs(3));
            }
            if stop.load(Ordering::Relaxed) {
                return Err("已取消导出".into());
            }
            Ok(format!("<{}:{part}>", voice.id()).into_bytes())
        }));

        preview
            .start_book_audio_export(BookAudioExportRequest {
                book_id: local_id.clone(),
                origin: Some("local".into()),
                folder: out_dir.path().to_string_lossy().into_owned(),
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        wait_until(|| preview.download_task_state().unwrap().done >= 1);
        preview.download_task_cancel().unwrap();
        let _ = audio_hold_tx.send(());
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Cancelled);

        let before_resume = synth_calls.load(Ordering::SeqCst);
        preview
            .start_book_audio_export(BookAudioExportRequest {
                book_id: local_id.clone(),
                origin: Some("local".into()),
                folder: out_dir.path().to_string_lossy().into_owned(),
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Finished);
        let after_resume = synth_calls.load(Ordering::SeqCst);
        assert_eq!(
            after_resume - before_resume,
            2,
            "only chapter 2's two paragraphs should be synthesized on resume"
        );
        let folder = PathBuf::from(preview.download_task_state().unwrap().output_path.unwrap());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);

        let (rm_hold_tx, rm_hold_rx) = mpsc::channel::<()>();
        let rm_hold = Mutex::new(Some(rm_hold_rx));
        preview.set_download_synthesizer_for_test(Arc::new(move |part, _voice, stop| {
            if let Some(rx) = rm_hold.lock().unwrap().take() {
                let _ = rx.recv_timeout(Duration::from_secs(3));
            }
            if stop.load(Ordering::Relaxed) {
                return Err("已取消导出".into());
            }
            Ok(part.as_bytes().to_vec())
        }));
        preview
            .start_book_audio_export(BookAudioExportRequest {
                book_id: local_id.clone(),
                origin: Some("local".into()),
                folder: out_dir.path().to_string_lossy().into_owned(),
                voice: Some("yunxi".into()),
            })
            .unwrap();
        preview.shelf_remove_book(&local_id).unwrap();
        let _ = rm_hold_tx.send(());
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Cancelled);
    }

    #[test]
    fn clear_unpinned_and_backup_restore_cancel_affected_downloads() {
        let (dir, local_id, preview) = seed_local_and_online();
        let out_dir = tempfile::tempdir().unwrap();
        let backup_path = out_dir.path().join("backup.json");
        preview
            .export_library_backup(backup_path.to_str().unwrap())
            .unwrap();

        // Local book is pinned (`true`), so `shelf_clear_unpinned` keeps its audio export running!
        let (entered1_tx, entered1_rx) = mpsc::channel::<()>();
        let (hold1_tx, hold1_rx) = mpsc::channel::<()>();
        let hold1 = Mutex::new(Some(hold1_rx));
        preview.set_download_synthesizer_for_test(Arc::new(move |part, _voice, stop| {
            let _ = entered1_tx.send(());
            if let Some(rx) = hold1.lock().unwrap().take() {
                let _ = rx.recv_timeout(Duration::from_secs(3));
            }
            if stop.load(Ordering::Relaxed) {
                return Err("已取消导出".into());
            }
            Ok(part.as_bytes().to_vec())
        }));
        preview
            .start_book_audio_export(BookAudioExportRequest {
                book_id: local_id.clone(),
                origin: Some("local".into()),
                folder: out_dir.path().to_string_lossy().into_owned(),
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        entered1_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        preview.shelf_clear_unpinned().unwrap();
        assert_eq!(
            preview.download_task_state().unwrap().cancelling,
            false,
            "pinned book export must survive shelf_clear_unpinned"
        );

        // Unpin local book -> now `shelf_clear_unpinned` cancels it!
        preview.shelf_pin_book(&local_id, false).unwrap();
        preview.shelf_clear_unpinned().unwrap();
        assert!(
            preview.download_task_state().unwrap().cancelling,
            "unpinned book export must cancel on shelf_clear_unpinned"
        );
        let _ = hold1_tx.send(());
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Cancelled);

        // Restore backup restores local book, then start export and restore backup again -> cancels!
        preview
            .restore_library_backup(backup_path.to_str().unwrap())
            .unwrap();
        let (hold2_tx, hold2_rx) = mpsc::channel::<()>();
        let hold2 = Mutex::new(Some(hold2_rx));
        preview.set_download_synthesizer_for_test(Arc::new(move |part, _voice, stop| {
            if let Some(rx) = hold2.lock().unwrap().take() {
                let _ = rx.recv_timeout(Duration::from_secs(3));
            }
            if stop.load(Ordering::Relaxed) {
                return Err("已取消导出".into());
            }
            Ok(part.as_bytes().to_vec())
        }));
        preview
            .start_book_audio_export(BookAudioExportRequest {
                book_id: local_id,
                origin: Some("local".into()),
                folder: out_dir.path().to_string_lossy().into_owned(),
                voice: Some("yunxi".into()),
            })
            .unwrap();
        preview
            .restore_library_backup(backup_path.to_str().unwrap())
            .unwrap();
        let _ = hold2_tx.send(());
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Cancelled);
        let _ = dir;
    }

    #[test]
    fn rejected_paths_never_create_dirs_inside_root_and_deleted_books_cannot_resurrect_or_leak_tmp()
    {
        let (dir, local_id, preview) = seed_local_and_online();
        let out_dir = tempfile::tempdir().unwrap();

        // 1. Critical: rejected paths inside `root` or invalid books must NOT create directories on disk!
        let poison_folder = dir.path().join("reader-cache.sqlite");
        assert!(
            preview
                .start_book_audio_export(BookAudioExportRequest {
                    book_id: local_id.clone(),
                    origin: Some("local".into()),
                    folder: poison_folder.to_string_lossy().into_owned(),
                    voice: Some("xiaoxiao".into()),
                })
                .is_err()
        );
        assert!(
            !poison_folder.exists(),
            "rejected folder inside data_root must never create a directory on disk!"
        );
        assert!(
            preview
                .start_chapter_audio_export(ChapterAudioExportRequest {
                    book_id: local_id.clone(),
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                    path: poison_folder.join("ch1.mp3").to_string_lossy().into_owned(),
                    voice: Some("xiaoxiao".into()),
                })
                .is_err()
        );
        assert!(
            !poison_folder.exists(),
            "rejected chapter path inside data_root must never create parent dirs!"
        );
        assert!(
            preview
                .start_chapter_audio_export(ChapterAudioExportRequest {
                    book_id: local_id.clone(),
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                    path: format!("{}/", out_dir.path().display()),
                    voice: Some("xiaoxiao".into()),
                })
                .is_err(),
            "trailing slash must not turn into hidden .mp3 dotfile"
        );
        assert!(
            preview
                .start_chapter_audio_export(ChapterAudioExportRequest {
                    book_id: local_id.clone(),
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                    path: out_dir.path().join(".mp3").to_string_lossy().into_owned(),
                    voice: Some("xiaoxiao".into()),
                })
                .is_err(),
            "dotfile stem must be rejected"
        );
        let uncreated_sub = out_dir.path().join("should-not-exist");
        assert!(
            preview
                .start_chapter_audio_export(ChapterAudioExportRequest {
                    book_id: "missing-book".into(),
                    chapter_id: "local-chapter:0".into(),
                    origin: Some("local".into()),
                    path: uncreated_sub.join("ch.mp3").to_string_lossy().into_owned(),
                    voice: Some("xiaoxiao".into()),
                })
                .is_err()
        );
        assert!(
            !uncreated_sub.exists(),
            "invalid book request must not create output parent directories"
        );

        // 2. Important #1: Deleted/cleared Hongguo book must NOT resurrect via worker.load_book fallback!
        let (cmd_tx, cmd_rx) = mpsc::sync_channel(2);
        let (evt_tx, evt_rx) = mpsc::sync_channel(2);
        preview.inject_online_worker_for_test(WorkerHandle::from_channels(cmd_tx, evt_rx));
        let worker_guard = std::thread::spawn(move || {
            if let Ok(req) = cmd_rx.recv_timeout(Duration::from_millis(120)) {
                let _ = evt_tx.send(hongguo_reader_demo::worker::WorkerResult {
                    generation: req.generation,
                    event: hongguo_reader_demo::worker::WorkerEvent::BookLoaded {
                        word_number: None,
                        book: Book {
                            book_id: "200".into(),
                            title: "已删书籍".into(),
                            author: "作者".into(),
                        },
                        chapters: vec![ChapterItem {
                            item_id: "20".into(),
                            title: "第一章".into(),
                            chapter_index: 0,
                        }],
                    },
                });
            }
        });
        // Seed chapter text in SQLite so `online_loaded_chapter_text` could find it if catalog were resurrected
        {
            let db = rusqlite::Connection::open(dir.path().join("reader-cache.sqlite")).unwrap();
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS reading_v1 (book TEXT NOT NULL, item TEXT NOT NULL, payload BLOB NOT NULL, touched INTEGER NOT NULL, PRIMARY KEY (book, item));",
            )
            .unwrap();
            db.execute(
                "INSERT INTO reading_v1 (book, item, payload, touched) VALUES ('200', '20', ?1, 1)",
                ["缓存正文".as_bytes()],
            )
            .unwrap();
        }
        assert!(
            preview
                .download_offline_chapter(ChapterTextDownloadRequest {
                    book_id: "200".into(),
                    chapter_id: "20".into(),
                    origin: Some("hongguo".into()),
                })
                .is_err(),
            "absent/deleted book 200 must not resurrect via worker.load_book"
        );
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("library.json")).unwrap())
                .unwrap();
        assert!(
            !saved["books"]
                .as_array()
                .unwrap()
                .iter()
                .any(|b| b["book"]["book_id"] == "200"),
            "book 200 must not be written to library.json"
        );
        worker_guard.join().unwrap();

        // Also verify in-flight state_epoch bump during worker.load_book blocks publication to memory & library.json!
        preview.online_pin("100", true).unwrap();
        preview.clear_online_memory_books_for_test();
        let (inflight_cmd_tx, inflight_cmd_rx) = mpsc::sync_channel(2);
        let (inflight_evt_tx, inflight_evt_rx) = mpsc::sync_channel(2);
        preview.inject_online_worker_for_test(WorkerHandle::from_channels(
            inflight_cmd_tx,
            inflight_evt_rx,
        ));
        let preview_arc = Arc::new(preview);
        let bg_preview = Arc::clone(&preview_arc);
        let dl_handle = std::thread::spawn(move || {
            bg_preview.download_offline_chapter(ChapterTextDownloadRequest {
                book_id: "100".into(),
                chapter_id: "10".into(),
                origin: Some("hongguo".into()),
            })
        });
        let req_100 = inflight_cmd_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        // While load_book("100") is in flight, remove book "100" (increments state_epoch & deletes from library.json)!
        preview_arc.shelf_remove_book("100").unwrap();
        inflight_evt_tx
            .send(hongguo_reader_demo::worker::WorkerResult {
                generation: req_100.generation,
                event: hongguo_reader_demo::worker::WorkerEvent::BookLoaded {
                    word_number: None,
                    book: Book {
                        book_id: "100".into(),
                        title: "云海志".into(),
                        author: "星河".into(),
                    },
                    chapters: vec![ChapterItem {
                        item_id: "10".into(),
                        title: "第1章 起风".into(),
                        chapter_index: 0,
                    }],
                },
            })
            .unwrap();
        assert!(
            dl_handle.join().unwrap().is_err(),
            "concurrently removed book 100 must fail state_epoch check"
        );
        assert!(
            preview_arc.online_find_catalog("100").is_err(),
            "concurrently removed book 100 must not be re-inserted into OnlineMemory"
        );
        let preview = Arc::try_unwrap(preview_arc).ok().expect("bg thread joined");

        // 3. Important #2: `download_task_shutdown` waits for active synthesis to unwind & unlink NamedTempFile!
        let export_dir = tempfile::tempdir().unwrap();
        preview.set_download_synthesizer_for_test(Arc::new(|part, _voice, stop| {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(30));
                    return Err("已取消导出".into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(part.as_bytes().to_vec())
        }));
        preview
            .start_chapter_audio_export(ChapterAudioExportRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:0".into(),
                origin: Some("local".into()),
                path: export_dir
                    .path()
                    .join("关闭清理.mp3")
                    .to_string_lossy()
                    .into_owned(),
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        // Wait until NamedTempFile exists in export_dir
        wait_until(|| export_dir.path().read_dir().unwrap().count() > 0);
        let final_snap = preview
            .download_task_shutdown(Duration::from_secs(2))
            .unwrap();
        assert_eq!(final_snap.status, DownloadStatus::Cancelled);
        assert_eq!(
            export_dir.path().read_dir().unwrap().count(),
            0,
            "NamedTempFile must be unlinked before shutdown returns!"
        );

        // 4. Minor #3: Completed banner for a book clears when that book is removed!
        preview.set_download_synthesizer_for_test(Arc::new(|part, _voice, _stop| {
            Ok(part.as_bytes().to_vec())
        }));
        preview
            .start_chapter_audio_export(ChapterAudioExportRequest {
                book_id: local_id.clone(),
                chapter_id: "local-chapter:0".into(),
                origin: Some("local".into()),
                path: out_dir
                    .path()
                    .join("完成后删书.mp3")
                    .to_string_lossy()
                    .into_owned(),
                voice: Some("xiaoxiao".into()),
            })
            .unwrap();
        wait_until(|| preview.download_task_state().unwrap().status == DownloadStatus::Finished);
        preview.shelf_remove_book(&local_id).unwrap();
        assert_eq!(
            preview.download_task_state().unwrap().status,
            DownloadStatus::Idle,
            "removing a book must clear its stale Completed download banner"
        );

        // 5. SQLite failure during `download_offline_chapter` must NOT mutate `library.json` first!
        preview.seed_online_book_for_test(
            Book {
                book_id: "300".into(),
                title: "未入架新书".into(),
                author: "林海".into(),
            },
            vec![ChapterItem {
                item_id: "30".into(),
                title: "第1章 试读".into(),
                chapter_index: 0,
            }],
            &[("30", "试读章节正文内容。")],
        );
        let cache_file = dir.path().join("reader-cache.sqlite");
        let backup_cache = dir.path().join("reader-cache.sqlite.bak");
        if cache_file.exists() {
            std::fs::rename(&cache_file, &backup_cache).unwrap();
        }
        std::fs::create_dir(&cache_file).unwrap();
        let before_bytes = std::fs::read(dir.path().join("library.json")).unwrap();
        let sqlite_err = preview.download_offline_chapter(ChapterTextDownloadRequest {
            book_id: "300".into(),
            chapter_id: "30".into(),
            origin: Some("hongguo".into()),
        });
        assert!(
            sqlite_err.is_err(),
            "directory at sqlite path must fail offline save"
        );
        let after_bytes = std::fs::read(dir.path().join("library.json")).unwrap();
        assert_eq!(
            before_bytes, after_bytes,
            "library.json must remain untouched when save_offline_chapter fails"
        );
        std::fs::remove_dir(&cache_file).unwrap();
        if backup_cache.exists() {
            std::fs::rename(&backup_cache, &cache_file).unwrap();
        }
    }
}
