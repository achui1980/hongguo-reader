//! Immediate-mode view and generation-gated state; no HTTP or crypto here.
use crate::{
    model::{Book, ChapterItem},
    worker::*,
};
use eframe::egui::{self, Color32, RichText};

pub struct ReaderApp {
    pub book_id_input: String,
    pub book: Option<Book>,
    pub chapters: Vec<ChapterItem>,
    pub selected_index: Option<usize>,
    pub plaintext: String,
    pub loading: Option<Stage>,
    pub error: Option<String>,
    worker: WorkerHandle,
    generation: u64,
    pending: Option<WorkerCommand>,
    retry_target: Option<WorkerCommand>,
    lines: Vec<std::ops::Range<usize>>,
    line_columns: usize,
}
impl ReaderApp {
    pub fn new(worker: WorkerHandle) -> Self {
        Self {
            book_id_input: String::new(),
            book: None,
            chapters: Vec::new(),
            selected_index: None,
            plaintext: String::new(),
            loading: None,
            error: None,
            worker,
            generation: 0,
            pending: None,
            retry_target: None,
            lines: Vec::new(),
            line_columns: 0,
        }
    }
    fn send(&mut self, command: WorkerCommand, target: WorkerCommand, stage: Stage) {
        let Some(generation) = self.generation.checked_add(1) else {
            self.fail(WorkerError::Unavailable);
            return;
        };
        self.generation = generation;
        self.loading = Some(stage);
        self.error = None;
        self.pending = Some(target.clone());
        self.retry_target = Some(target);
        let retry_target = self.pending.clone();
        if let Err(e) = self.worker.enqueue(WorkerRequest {
            generation,
            command,
            retry_target,
        }) {
            self.fail(e);
        }
    }
    fn fail(&mut self, error: WorkerError) {
        self.loading = None;
        self.error = Some(error.to_string());
    }
    pub fn load_book(&mut self) {
        let id = self.book_id_input.trim();
        if !crate::identity::positive_id(id) {
            self.generation = self.generation.saturating_add(1);
            self.worker.invalidate(self.generation);
            self.pending = None;
            self.retry_target = None;
            self.fail(WorkerError::InvalidSelection);
            return;
        }
        let command = WorkerCommand::LoadBook { book_id: id.into() };
        self.book = None;
        self.chapters.clear();
        self.selected_index = None;
        self.clear_text();
        self.send(command.clone(), command, Stage::Detail);
    }
    fn clear_text(&mut self) {
        self.plaintext.clear();
        self.lines.clear();
        self.line_columns = 0;
    }
    pub fn select_chapter(&mut self, index: usize) {
        let Some(book) = &self.book else {
            return;
        };
        let Some(chapter) = self.chapters.get(index) else {
            return;
        };
        let command = WorkerCommand::LoadChapter {
            book_id: book.book_id.clone(),
            item_id: chapter.item_id.clone(),
        };
        self.selected_index = Some(index);
        self.clear_text();
        self.send(command.clone(), command, Stage::Chapter);
    }
    pub fn can_navigate(&self, direction: Direction) -> bool {
        self.loading.is_none()
            && self.book.is_some()
            && adjacent(self.selected_index, self.chapters.len(), direction).is_some()
    }
    pub fn navigate(&mut self, direction: Direction) {
        if !self.can_navigate(direction) {
            return;
        }
        let index = adjacent(self.selected_index, self.chapters.len(), direction).unwrap();
        let target = WorkerCommand::LoadChapter {
            book_id: self.book.as_ref().unwrap().book_id.clone(),
            item_id: self.chapters[index].item_id.clone(),
        };
        self.selected_index = Some(index);
        self.clear_text();
        self.send(
            WorkerCommand::LoadAdjacentChapter { direction },
            target,
            Stage::Chapter,
        );
    }
    pub fn retry(&mut self) {
        if self.loading.is_some() || self.error.is_none() {
            return;
        }
        if let Some(target) = self.retry_target.clone() {
            let stage = if matches!(target, WorkerCommand::LoadBook { .. }) {
                Stage::Detail
            } else {
                Stage::Chapter
            };
            self.send(WorkerCommand::Retry, target, stage);
        }
    }
    pub fn poll(&mut self) {
        // Bounded drain per frame, independently of sender behavior.
        for _ in 0..16 {
            let result = match self.worker.try_recv() {
                Ok(e) => e,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if self.loading.is_some() {
                        self.fail(WorkerError::Unavailable);
                    }
                    break;
                }
            };
            if result.generation != self.generation || self.loading.is_none() {
                continue;
            }
            match result.event {
                WorkerEvent::Progress { stage } => self.loading = Some(stage),
                WorkerEvent::BookLoaded { book, chapters } => {
                    if !matches!(&self.pending, Some(WorkerCommand::LoadBook { book_id }) if *book_id == book.book_id)
                    {
                        continue;
                    }
                    self.book = Some(book);
                    self.chapters = chapters;
                    self.selected_index = None;
                    self.clear_text();
                    self.loading = None;
                    self.error = None;
                }
                WorkerEvent::ChapterLoaded { chapter, plaintext } => {
                    if !matches!(&self.pending, Some(WorkerCommand::LoadChapter { book_id, item_id }) if self.book.as_ref().is_some_and(|b| &b.book_id == book_id) && *item_id == chapter.item_id)
                        || self
                            .selected_index
                            .and_then(|i| self.chapters.get(i))
                            .is_none_or(|c| c != &chapter)
                    {
                        continue;
                    }
                    self.lines.clear();
                    self.line_columns = 0;
                    self.plaintext = plaintext;
                    self.loading = None;
                    self.error = None;
                }
                WorkerEvent::Failed { stage, message } => {
                    self.loading = None;
                    self.error = Some(format!("{}: {message}", stage.label()));
                }
            }
        }
    }
    pub fn draw(&mut self, ui: &mut egui::Ui) {
        self.poll();
        egui::Panel::top("reader-header").show(ui, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.heading(RichText::new("红果 · 阅读").color(Color32::from_rgb(163, 56, 42)));
                ui.separator();
                ui.label("Book ID");
                let input = ui.add(
                    egui::TextEdit::singleline(&mut self.book_id_input)
                        .desired_width(230.0)
                        .char_limit(32),
                );
                if ui.button("Load book").clicked()
                    || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    self.load_book();
                }
            });
            ui.add_space(10.0);
        });
        egui::Panel::bottom("reader-status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        self.can_navigate(Direction::Previous),
                        egui::Button::new("← Previous"),
                    )
                    .clicked()
                {
                    self.navigate(Direction::Previous);
                }
                if ui
                    .add_enabled(
                        self.can_navigate(Direction::Next),
                        egui::Button::new("Next →"),
                    )
                    .clicked()
                {
                    self.navigate(Direction::Next);
                }
                ui.separator();
                if let Some(stage) = self.loading {
                    ui.spinner();
                    ui.label(stage.label());
                } else if let Some(error) = self.error.clone() {
                    ui.colored_label(Color32::from_rgb(163, 56, 42), error);
                    if ui
                        .add_enabled(self.retry_target.is_some(), egui::Button::new("Retry"))
                        .clicked()
                    {
                        self.retry();
                    }
                } else {
                    ui.label("Ready");
                }
            });
        });
        egui::Panel::left("reader-catalog")
            .default_size(280.0)
            .size_range(180.0..=420.0)
            .show(ui, |ui| {
                ui.add_space(12.0);
                if let Some(book) = &self.book {
                    ui.heading(&book.title);
                    ui.label(&book.author);
                    ui.add_space(12.0);
                    ui.label(format!("CONTENTS  /  {} chapters", self.chapters.len()));
                    ui.separator();
                } else {
                    ui.heading("Contents");
                    ui.label("Enter a book ID to begin.");
                }
                let row_height = 32.0;
                let mut chosen = None;
                egui::ScrollArea::vertical()
                    .id_salt("catalog-scroll")
                    .show_rows(ui, row_height, self.chapters.len(), |ui, range| {
                        for i in range {
                            if ui
                                .add_sized(
                                    [ui.available_width(), row_height],
                                    egui::Button::selectable(
                                        self.selected_index == Some(i),
                                        &self.chapters[i].title,
                                    ),
                                )
                                .clicked()
                            {
                                chosen = Some(i);
                            }
                        }
                    });
                if let Some(i) = chosen {
                    self.select_chapter(i);
                }
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(249, 246, 237))
                    .inner_margin(28.0),
            )
            .show(ui, |ui| {
                if let Some(chapter) = self.selected_index.and_then(|i| self.chapters.get(i)) {
                    ui.heading(&chapter.title);
                    ui.add_space(16.0);
                }
                if self.plaintext.is_empty() {
                    ui.label(if self.loading.is_some() {
                        "Your chapter is on its way…"
                    } else {
                        "Select a chapter to read."
                    });
                } else {
                    // Conservative full-width-character line admission. Index once
                    // on content/width changes; layout only the visible bounded rows.
                    let columns = ((ui.available_width() - 20.0) / 20.0).floor().max(1.0) as usize;
                    if columns != self.line_columns {
                        self.lines = text_lines(&self.plaintext, columns);
                        self.line_columns = columns;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt(("body-scroll", self.generation))
                        .show_rows(ui, 30.0, self.lines.len(), |ui, range| {
                            for i in range {
                                ui.add_sized(
                                    [ui.available_width(), 30.0],
                                    egui::Label::new(
                                        RichText::new(&self.plaintext[self.lines[i].clone()])
                                            .size(20.0),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                }
            });
    }
}
fn text_lines(text: &str, columns: usize) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut count = 0;
    for (index, ch) in text.char_indices() {
        if ch == '\n' {
            lines.push(start..index);
            start = index + 1;
            count = 0;
        } else {
            if count == columns {
                lines.push(start..index);
                start = index;
                count = 0;
            }
            count += 1;
        }
    }
    if start < text.len() {
        lines.push(start..text.len());
    }
    lines
}
impl eframe::App for ReaderApp {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }
}
