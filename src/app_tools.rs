use super::*;

impl ReaderApp {
    pub(super) fn list_loading_setting(&mut self, ui: &mut egui::Ui) {
        if ui
            .checkbox(
                &mut self.library.settings.auto_load_lists,
                "滚动到底部自动加载更多",
            )
            .changed()
        {
            self.dirty = true;
        }
    }

    pub(super) fn library_tools(&mut self, ui: &mut egui::Ui) {
        ui.collapsing("备份与恢复", |ui| {
            ui.label("导出书架、进度、书签与设置。自动备份保留最近 5 次保存前的记录。");
            ui.text_edit_singleline(&mut self.backup_path);
            ui.horizontal(|ui| {
                if ui.button("导出备份").clicked() {
                    self.save_local(true);
                    self.local_message = Some(
                        if self
                            .library
                            .export_backup(std::path::Path::new(&self.backup_path))
                            .is_ok()
                        {
                            "备份已导出"
                        } else {
                            "导出失败，请检查路径与权限"
                        }
                        .into(),
                    );
                }
                if ui.button("从此文件恢复…").clicked() {
                    self.import_pending = true;
                }
            });
            if self.import_pending {
                ui.label("恢复将替换当前书架、进度、书签和设置，原记录会先自动备份。");
                ui.horizontal(|ui| {
                    if ui.button("取消恢复").clicked() {
                        self.import_pending = false;
                    }
                    if ui.button("确认恢复").clicked() {
                        self.local_message = Some(
                            if self
                                .library
                                .import_backup(std::path::Path::new(&self.backup_path))
                                .is_ok()
                            {
                                self.font_size = self.library.settings.font_size;
                                self.night = self.library.settings.night;
                                self.dirty = false;
                                "备份已恢复"
                            } else {
                                "恢复失败，原记录保持不变"
                            }
                            .into(),
                        );
                        self.import_pending = false;
                    }
                });
            }
            if let Some(message) = &self.local_message {
                ui.label(message);
            }
        });
    }

    pub(super) fn bookmark_tools(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("书签", |ui| {
            ui.set_max_width(320.0);
            let Some(book_id) = self.book.as_ref().map(|b| b.book_id.clone()) else {
                return;
            };
            if ui
                .add_enabled(
                    !self.plaintext.is_empty(),
                    egui::Button::new("添加当前位置书签"),
                )
                .clicked()
            {
                if let Some(chapter) = self.selected_index.and_then(|i| self.chapters.get(i)) {
                    self.library.add_bookmark(
                        &book_id,
                        crate::library::ReadingPosition {
                            item_id: chapter.item_id.clone(),
                            chapter_title: chapter.title.clone(),
                            scroll: self.reading_scroll,
                            text_anchor: Some(self.reading_layout.anchor(self.reading_scroll)),
                        },
                    );
                    self.dirty = true;
                }
            }
            let marks = self
                .library
                .books
                .iter()
                .find(|b| b.book.book_id == book_id)
                .map(|b| b.bookmarks.clone())
                .unwrap_or_default();
            if marks.is_empty() {
                ui.weak("暂无书签");
            }
            let mut remove = None;
            for (index, mark) in marks.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui
                        .button(format!(
                            "{} · 位置 {}",
                            mark.chapter_title,
                            mark.text_anchor.map_or(0, |a| a.0)
                        ))
                        .clicked()
                    {
                        if let Some(i) =
                            self.chapters.iter().position(|c| c.item_id == mark.item_id)
                        {
                            self.select_chapter(i);
                            self.restore_scroll = Some(mark.scroll);
                            self.restore_anchor = mark.text_anchor;
                        } else {
                            self.error = Some("书签章节已不在目录中".into());
                        }
                    }
                    if ui.small_button(format!("删除书签 {}", index + 1)).clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                if let Some(book) = self
                    .library
                    .books
                    .iter_mut()
                    .find(|b| b.book.book_id == book_id)
                {
                    book.bookmarks.remove(index);
                    self.dirty = true;
                }
            }
        });
    }

    pub(super) fn invalidate_chapter_find(&mut self) {
        self.find_query.clear();
        self.find_matches.clear();
        self.find_index = 0;
    }

    pub(super) fn refresh_chapter_find(&mut self) {
        let query = self.find_text.trim();
        if self.find_query == query {
            return;
        }
        self.find_query.clear();
        self.find_query.push_str(query);
        self.find_matches.clear();
        self.find_index = 0;
        if !query.is_empty() {
            self.find_matches.extend(
                self.plaintext
                    .match_indices(query)
                    .map(|(start, matched)| start..start + matched.len()),
            );
        }
    }

    pub(super) fn find_in_chapter(&mut self) {
        self.refresh_chapter_find();
        if self.find_query.is_empty() {
            return;
        }
        let count = self.find_matches.len();
        if count == 0 {
            self.local_message = Some("本章没有匹配文字".into());
            return;
        }
        let index = self.find_index;
        self.find_index = (index + 1) % count;
        self.restore_anchor = Some((self.find_matches[index].start, 0.0));
        self.local_message = Some(format!("找到 {count} 处，当前第 {} 处", index + 1));
    }
}
