use crate::library::LocalFormat;
use crate::local_books::{CommittedBook, ImportError, ImportInput, ParsedBook, PreparedBook, commit_prepared_book, open_local_book, prepare_book};
use std::{path::PathBuf, sync::{Arc, mpsc::{self, Receiver, SyncSender}}};

pub struct LocalRequest {
    pub ticket: u64,
    pub action: LocalAction,
}

pub enum LocalAction {
    PickFile,
    PrepareSource(String),
    Prepare(ImportInput),
    Commit { draft: Arc<PreparedBook>, title: String },
    Open { id: String, format: LocalFormat },
}

pub struct LocalResult {
    pub ticket: u64,
    pub outcome: Result<LocalOutcome, ImportError>,
}

pub enum LocalOutcome {
    PickerCancelled,
    SourcePrepared(crate::source_config::SourceConfig),
    Prepared(PreparedBook),
    Committed(CommittedBook),
    Opened(ParsedBook),
}

pub struct LocalWorker {
    pub tx: SyncSender<LocalRequest>,
    pub rx: Receiver<LocalResult>,
}

impl LocalWorker {
    pub fn start(root: PathBuf, ctx: eframe::egui::Context) -> Self {
        let (tx, requests) = mpsc::sync_channel::<LocalRequest>(2);
        let (results, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for request in requests {
                let outcome = match request.action {
                    LocalAction::PickFile => pick_file(),
                    LocalAction::PrepareSource(url) => crate::import_http::download(&url, crate::source_config::MAX_SOURCE_BYTES)
                        .and_then(|download| crate::source_config::parse_source_config(&download.bytes))
                        .map(LocalOutcome::SourcePrepared),
                    LocalAction::Prepare(input) => prepare_book(input).map(LocalOutcome::Prepared),
                    LocalAction::Commit { draft, title } => commit_prepared_book(&root, &draft, &title).map(LocalOutcome::Committed),
                    LocalAction::Open { id, format } => open_local_book(&root, &id, format).map(LocalOutcome::Opened),
                };
                if results.send(LocalResult { ticket: request.ticket, outcome }).is_err() { break; }
                ctx.request_repaint();
            }
        });
        Self { tx, rx }
    }
}

fn pick_file() -> Result<LocalOutcome, ImportError> {
    if !cfg!(target_os = "macos") {
        return Err(ImportError::Storage);
    }
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "POSIX path of (choose file with prompt \"选择 TXT、EPUB 或 MOBI 书籍\")"])
        .output().map_err(|_| ImportError::Storage)?;
    if !output.status.success() {
        return if String::from_utf8_lossy(&output.stderr).contains("(-128)") {
            Ok(LocalOutcome::PickerCancelled)
        } else {
            Err(ImportError::Storage)
        };
    }
    let mut path = String::from_utf8(output.stdout).map_err(|_| ImportError::Storage)?;
    if path.ends_with('\n') { path.pop(); }
    prepare_book(ImportInput::File(PathBuf::from(path))).map(LocalOutcome::Prepared)
}
