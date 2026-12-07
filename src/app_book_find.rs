use super::{ChapterItem, ReaderApp};
use crate::chapter_heatmap::CachedBodies;
use crate::{library::data_root, local_books::ParsedBook};
use eframe::egui;
use std::{
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};

const MAX_HITS: usize = 200;

#[derive(Clone)]
pub(crate) struct Hit {
    pub(crate) index: usize,
    pub(crate) start: usize,
    excerpt: String,
}

pub(crate) struct Report {
    pub(crate) total: usize,
    pub(crate) scanned: usize,
    pub(crate) hits: Vec<Hit>,
    truncated: bool,
}

impl Report {
    fn new(total: usize) -> Self {
        Self {
            total,
            scanned: 0,
            hits: Vec::new(),
            truncated: false,
        }
    }

    fn scan(&mut self, index: usize, text: &str, query: &str) {
        self.scanned += 1;
        if query.is_empty() {
            return;
        }
        for (start, matched) in text.match_indices(query) {
            if self.hits.len() == MAX_HITS {
                self.truncated = true;
                break;
            }
            let end = start + matched.len();
            let left = text[..start]
                .char_indices()
                .rev()
                .nth(23)
                .map_or(0, |(i, _)| i);
            let right = text[end..]
                .char_indices()
                .nth(24)
                .map_or(text.len(), |(i, _)| end + i);
            let excerpt = format!(
                "{}{}{}",
                if left > 0 { "…" } else { "" },
                text[left..right]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                if right < text.len() { "…" } else { "" }
            );
            self.hits.push(Hit {
                index,
                start,
                excerpt,
            });
        }
    }
}

pub(crate) fn scan_cached(
    path: &Path,
    book_id: &str,
    catalog: &[ChapterItem],
    query: &str,
    cancelled: impl Fn() -> bool,
) -> Result<Report, String> {
    let mut report = Report::new(catalog.len());
    let Some(bodies) = CachedBodies::open(path)? else {
        return Ok(report);
    };
    for (index, chapter) in catalog.iter().enumerate() {
        if cancelled() {
            break;
        }
        if let Some(body) = bodies.body(book_id, &chapter.item_id)? {
            report.scan(index, &body, query);
        }
    }
    Ok(report)
}

fn scan_local(book: &ParsedBook, query: &str, cancelled: impl Fn() -> bool) -> Report {
    let mut report = Report::new(book.chapters.len());
    for (index, chapter) in book.chapters.iter().enumerate() {
        if cancelled() {
            break;
        }
        report.scan(index, &chapter.text, query);
    }
    report
}

struct Search {
    receiver: mpsc::Receiver<Result<Report, String>>,
    _active: Arc<()>,
}

pub(super) struct Jump {
    index: usize,
    start: usize,
    query: String,
}

#[derive(Default)]
pub(super) struct BookFind {
    across: bool,
    query: String,
    search: Option<Search>,
    result: Option<Result<Report, String>>,
    pub(super) jump: Option<Jump>,
}

impl ReaderApp {
    fn start_book_find(&mut self, ctx: &egui::Context) {
        let Some(book) = &self.book else { return };
        let query = self.find_text.trim().to_owned();
        if query.is_empty() {
            return;
        }
        self.book_find.query.clone_from(&query);
        self.book_find.result = None;
        let book_id = book.book_id.clone();
        let local = self.local_book.clone();
        let catalog = if local.is_none() {
            self.chapters.clone()
        } else {
            Vec::new()
        };
        let ctx = ctx.clone();
        let (sender, receiver) = mpsc::channel();
        let active = Arc::new(());
        let token = Arc::downgrade(&active);
        let started = std::thread::Builder::new()
            .name("book-find".into())
            .spawn(move || {
                let cancelled = || token.strong_count() == 0;
                let result = if let Some(local) = local {
                    Ok(scan_local(&local, &query, cancelled))
                } else {
                    data_root()
                        .ok_or_else(|| "无法定位本地数据目录".to_owned())
                        .and_then(|root| {
                            scan_cached(
                                &root.join("reader-cache.sqlite"),
                                &book_id,
                                &catalog,
                                &query,
                                cancelled,
                            )
                        })
                };
                if sender.send(result).is_ok() {
                    ctx.request_repaint();
                }
            });
        self.book_find.search = started
            .map(|_| Search {
                receiver,
                _active: active,
            })
            .map_err(|err| {
                self.book_find.result = Some(Err(err.to_string()));
            })
            .ok();
    }

    fn jump_to_book_hit(&mut self, hit: Hit) {
        if self.selected_index != Some(hit.index) || self.plaintext.is_empty() {
            self.select_chapter(hit.index);
        }
        self.book_find.jump = Some(Jump {
            index: hit.index,
            start: hit.start,
            query: self.book_find.query.clone(),
        });
        if !self.plaintext.is_empty() {
            self.finish_book_find_jump();
        }
    }

    pub(super) fn finish_book_find_jump(&mut self) {
        let Some(jump) = self.book_find.jump.take() else {
            return;
        };
        if self.selected_index != Some(jump.index) {
            return;
        }
        if self
            .plaintext
            .get(jump.start..)
            .is_some_and(|text| text.starts_with(&jump.query))
        {
            self.restore_anchor = Some((jump.start, 0.0));
        } else {
            self.local_message = Some("章节正文已变化，请重新查找。".into());
        }
    }

    pub(super) fn draw_reader_find(&mut self, ui: &mut egui::Ui) {
        let mut across = self.book_find.across;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut across, false, "章内查找");
            ui.selectable_value(&mut across, true, "跨章节");
            if across != self.book_find.across {
                self.book_find = BookFind {
                    across,
                    ..Default::default()
                };
                self.local_message = None;
            }
            let edit = ui.add(egui::TextEdit::singleline(&mut self.find_text).desired_width(200.0));
            if across && edit.changed() {
                self.book_find.search = None;
                self.book_find.result = None;
                self.book_find.jump = None;
                self.local_message = None;
            }
            let button = if across { "搜索" } else { "下一处" };
            if ui.button(button).clicked()
                || (edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)))
            {
                if across {
                    self.local_message = None;
                    self.start_book_find(ui.ctx());
                } else {
                    self.find_in_chapter();
                }
            }
            if ui.button("关闭").clicked() {
                self.show_reader_find = false;
                self.find_text.clear();
                self.local_message = None;
                self.book_find = Default::default();
            }
        });
        if let Some(search) = &self.book_find.search {
            match search.receiver.try_recv() {
                Ok(result) => self.book_find.result = Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.book_find.result = Some(Err("搜索已中断".into()))
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.weak("正在搜索本地正文…");
                    ui.ctx().request_repaint_after(Duration::from_millis(100));
                }
            }
            if self.book_find.result.is_some() {
                self.book_find.search = None;
            }
        }
        let mut chosen = None;
        match &self.book_find.result {
            Some(Ok(report)) => {
                ui.weak(format!(
                    "已搜索 {}/{} 章（仅本地可用正文）",
                    report.scanned, report.total
                ));
                if report.hits.is_empty() {
                    ui.weak(if report.scanned == 0 {
                        "暂无本地可搜索的章节。"
                    } else {
                        "已搜索的章节中没有匹配。"
                    });
                } else {
                    if report.truncated {
                        ui.weak(format!("仅显示前 {MAX_HITS} 处匹配。"));
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("book-find-results")
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for hit in &report.hits {
                                if let Some(chapter) = self.chapters.get(hit.index)
                                    && ui
                                        .button(format!("{} · {}", chapter.title, hit.excerpt))
                                        .clicked()
                                {
                                    chosen = Some(hit.clone());
                                }
                            }
                        });
                }
            }
            Some(Err(err)) => {
                ui.weak(format!("跨章节搜索失败：{err}"));
            }
            None if across && self.show_reader_find && self.book_find.search.is_none() => {
                ui.weak("搜索已下载、已缓存或已导入的章节。");
            }
            None => {}
        }
        if let Some(hit) = chosen {
            self.jump_to_book_hit(hit);
        }
        if let Some(message) = &self.local_message {
            ui.weak(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::Book,
        worker::{WorkerEvent, WorkerHandle, WorkerResult},
    };

    #[test]
    fn book_search_hit_restores_exact_anchor_after_chapter_load() {
        let (tx, requests) = mpsc::sync_channel(8);
        let (events, rx) = mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.book = Some(Book {
            book_id: "book".into(),
            title: "书".into(),
            author: "作者".into(),
        });
        let chapter = ChapterItem {
            item_id: "two".into(),
            title: "第二章".into(),
            chapter_index: 1,
        };
        app.replace_chapters(vec![
            ChapterItem {
                item_id: "one".into(),
                title: "第一章".into(),
                chapter_index: 0,
            },
            chapter.clone(),
        ]);
        app.book_find.query = "星光".into();
        let mut report = Report::new(2);
        report.scan(1, "第一处星光。🌟星光。", "星光");
        app.jump_to_book_hit(report.hits.remove(1));

        let request = requests.try_recv().unwrap();
        assert_eq!(app.restore_anchor, None);
        events
            .send(WorkerResult {
                generation: request.generation,
                event: WorkerEvent::ChapterLoaded {
                    chapter,
                    plaintext: "第一处星光。🌟星光。".into(),
                },
            })
            .unwrap();
        app.poll();

        assert_eq!(app.selected_index, Some(1));
        assert_eq!(app.restore_anchor, Some((22, 0.0)));
    }
}
