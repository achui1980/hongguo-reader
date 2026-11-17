//! Native Qidu presentation; all requests stay in the serialized worker.
use super::*;

const GREEN: Color32 = Color32::from_rgb(43, 76, 62);
const PAPER: Color32 = Color32::from_rgb(248, 245, 237);
const INK: Color32 = Color32::from_rgb(47, 49, 43);

#[cfg(test)]
mod removal_tests {
    use super::*;

    #[test]
    fn shelf_remove_click_then_confirm_persists_removal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let mut library = crate::library::Library::open(path.clone()).unwrap();
        library.remember(
            crate::model::Book {
                book_id: "100".into(),
                title: "Synthetic book".into(),
                author: "Author".into(),
            },
            None,
        );
        library.save().unwrap();
        let (tx, _commands) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx)).with_library(library);
        let ctx = egui::Context::default();
        fn frame(
            ctx: &egui::Context,
            app: &mut ReaderApp,
            events: Vec<egui::Event>,
        ) -> egui::FullOutput {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1120.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.draw(ui),
            )
        }
        fn button(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("button not rendered: {label}"))
        }
        let mut output = frame(&ctx, &mut app, vec![]);
        for label in ["移除…", "取消", "移除…", "确认移除"] {
            let pos = button(&output, label);
            if label == "确认移除" {
                assert!(
                    (300.0..600.0).contains(&pos.y),
                    "confirmation must remain visible in a centered dialog, got {pos:?}"
                );
            }
            output.textures_delta.clear();
            output = frame(
                &ctx,
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
            );
            output.textures_delta.clear();
            output = frame(
                &ctx,
                &mut app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                }],
            );
            output.textures_delta.clear();
            output = frame(&ctx, &mut app, vec![]);
            if label == "取消" {
                assert_eq!(app.library.books.len(), 1);
                assert_eq!(
                    crate::library::Library::open(path.clone())
                        .unwrap()
                        .books
                        .len(),
                    1
                );
                assert!(app.remove_candidate.is_none());
            }
        }
        output.textures_delta.clear();
        assert!(app.library.books.is_empty());
        assert!(
            crate::library::Library::open(path)
                .unwrap()
                .books
                .is_empty()
        );
    }
}

struct BookCard<'a> {
    book: &'a crate::model::Book,
    listing: Option<&'a crate::bookstore::ListingBook>,
    progress: Option<&'a str>,
    pinned: Option<bool>,
}

impl ReaderApp {
    pub(super) fn draw_qidu(&mut self, ui: &mut egui::Ui) {
        self.poll();
        if self.screen == Screen::Reader && ui.input(|i| i.key_pressed(egui::Key::F11)) {
            self.focus_mode = !self.focus_mode;
        }
        if self.screen == Screen::Reader && !ui.ctx().egui_wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                self.navigate(Direction::Next);
            }
            if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                self.navigate(Direction::Previous);
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                if self.focus_mode {
                    self.focus_mode = false;
                } else {
                    self.screen = Screen::Detail;
                }
            }
        }
        if !self.started {
            self.started = true;
            if self.pending.is_none() {
                self.browse_more();
            }
        }
        let mut visuals = if self.night {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.selection.bg_fill = GREEN;
        if !self.night {
            visuals.panel_fill = PAPER;
            visuals.window_fill = PAPER;
            visuals.override_text_color = Some(INK);
        }
        ui.ctx().set_visuals(visuals);
        if !self.focus_mode || self.screen != Screen::Reader {
            egui::Panel::top("qidu-header").show(ui, |ui| {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("栖 读").size(27.0).strong().color(GREEN));
                    ui.label(
                        RichText::new("Q I D U   /   把时间留给好故事")
                            .size(11.0)
                            .weak(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(if self.night { "浅色" } else { "夜读" })
                            .clicked()
                        {
                            self.night = !self.night;
                        }
                        if self.screen == Screen::Reader {
                            if ui.button("目录").clicked() {
                                self.show_catalog = !self.show_catalog;
                            }
                            ui.add(
                                egui::Slider::new(&mut self.font_size, 16.0..=28.0).text("字号"),
                            );
                            if ui
                                .checkbox(&mut self.library.settings.preload, "预载下一章")
                                .changed()
                            {
                                self.dirty = true;
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    for (screen, label) in [
                        (Screen::Shelf, "我的书架"),
                        (Screen::Store, "书城"),
                        (Screen::Trends, "热搜"),
                        (Screen::Search, "搜索"),
                    ] {
                        if ui.selectable_label(self.screen == screen, label).clicked() {
                            self.return_to_store();
                            self.screen = screen;
                            if screen == Screen::Store && self.browse.books.is_empty() {
                                self.browse_more();
                            }
                            if screen == Screen::Trends && self.trends.is_none() {
                                self.load_trends();
                            }
                        }
                    }
                    if ui.button("关于栖读").clicked() {
                        self.show_about = true;
                    }
                });
                ui.add_space(12.0);
            });
        }
        egui::Panel::bottom("qidu-status").show(ui, |ui| {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                if let Some(stage) = self.loading {
                    ui.spinner();
                    ui.label(stage.label());
                } else if let Some(error) = self.error.clone() {
                    ui.colored_label(Color32::from_rgb(169, 70, 50), error);
                    if ui.button("重试").clicked() {
                        self.retry();
                    }
                } else {
                    ui.small("红果内容源  ·  私人的阅读时光");
                }
            });
            ui.add_space(5.0);
        });
        if self.screen == Screen::Reader && self.show_catalog && !self.focus_mode {
            egui::Panel::left("qidu-catalog")
                .default_size(245.0)
                .size_range(180.0..=340.0)
                .show(ui, |ui| {
                    ui.add_space(16.0);
                    if let Some(book) = &self.book {
                        ui.heading(&book.title);
                        ui.weak(&book.author);
                    }
                    ui.add_space(12.0);
                    ui.label(format!("目录 · {} 章", self.chapters.len()));
                    ui.separator();
                    self.catalog(ui);
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(if self.night {
                        Color32::from_rgb(30, 34, 31)
                    } else {
                        PAPER
                    })
                    .inner_margin(30.0),
            )
            .show(ui, |ui| match self.screen {
                Screen::Store => self.store_view(ui),
                Screen::Shelf => self.shelf_view(ui),
                Screen::Search => self.search_view(ui),
                Screen::Trends => self.trends_view(ui),
                Screen::Detail => self.detail_view(ui),
                Screen::Reader => self.reader_view(ui),
            });
        self.removal_dialog(ui.ctx());
        if self.show_about {
            let mut open = true;
            egui::Window::new("关于栖读")
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.heading("栖读 · 0.3.0");
                    ui.label("把时间留给好故事。macOS 原生阅读器。");
                    ui.label("阅读记录、书签与设置保存在本机；备份不包含正文或签名凭据。");
                    ui.label("F11 专注 · Esc 退出专注 / 返回详情 · ← → 切章");
                });
            self.show_about = open;
        }
        if self.library.settings.font_size != self.font_size
            || self.library.settings.night != self.night
            || self.library.settings.show_catalog != self.show_catalog
        {
            self.library.settings.font_size = self.font_size;
            self.library.settings.night = self.night;
            self.library.settings.show_catalog = self.show_catalog;
            self.dirty = true;
        }
        self.save_local(false);
        if self.dirty {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(2));
        }
    }

    fn shelf_view(&mut self, ui: &mut egui::Ui) {
        ui.heading(RichText::new("欢迎回到你的书房。").size(30.0));
        ui.weak("继续上次的故事，或去书城发现下一本。阅读记录仅保存在这台 Mac。");
        ui.add_space(24.0);
        self.library_tools(ui);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.shelf_favorites, false, "全部记录");
            ui.selectable_value(&mut self.shelf_favorites, true, "仅收藏");
            ui.add(
                egui::TextEdit::singleline(&mut self.shelf_query)
                    .hint_text("搜索书架中的书名 / 作者"),
            );
            if ui.button("清理未收藏记录…").clicked() {
                self.remove_candidate = Some(String::new());
            }
            let before = self.library.settings.shelf_sort;
            egui::ComboBox::from_id_salt("shelf-sort")
                .selected_text(match before {
                    1 => "书名排序",
                    2 => "作者排序",
                    _ => "最近阅读",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.library.settings.shelf_sort, 0, "最近阅读");
                    ui.selectable_value(&mut self.library.settings.shelf_sort, 1, "书名排序");
                    ui.selectable_value(&mut self.library.settings.shelf_sort, 2, "作者排序");
                });
            self.dirty |= before != self.library.settings.shelf_sort;
        });
        if let Some(message) = &self.update_message {
            ui.weak(message);
        }
        let query = self.shelf_query.trim().to_lowercase();
        let mut books: Vec<_> = self
            .library
            .books
            .iter()
            .filter(|b| {
                (!self.shelf_favorites || b.pinned)
                    && (query.is_empty()
                        || b.book.title.to_lowercase().contains(&query)
                        || b.book.author.to_lowercase().contains(&query))
            })
            .cloned()
            .collect();
        match self.library.settings.shelf_sort {
            1 => books.sort_by(|a, b| a.book.title.cmp(&b.book.title)),
            2 => books.sort_by(|a, b| a.book.author.cmp(&b.book.author)),
            _ => {}
        }
        if books.is_empty() {
            ui.label("暂无匹配的书籍，可以调整筛选或去书城看看。");
        }
        let mut open = None;
        egui::ScrollArea::vertical()
            .id_salt("shelf")
            .show(ui, |ui| {
                let cards: Vec<_> = books
                    .iter()
                    .map(|saved| BookCard {
                        book: &saved.book,
                        listing: saved.listing.as_ref(),
                        progress: saved.position.as_ref().map(|p| p.chapter_title.as_str()),
                        pinned: Some(saved.pinned),
                    })
                    .collect();
                if let Some(index) = self.book_cards(ui, &cards) {
                    open = Some(books[index].book.book_id.clone());
                }
            });
        if let Some(id) = open {
            self.resume_book(&id);
        }
    }

    fn removal_dialog(&mut self, ctx: &egui::Context) {
        let Some(id) = self.remove_candidate.clone() else {
            return;
        };
        let title = self
            .library
            .books
            .iter()
            .find(|b| b.book.book_id == id)
            .map(|b| b.book.title.clone());
        let mut confirm = false;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::unique("remove-library-book")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(if id.is_empty() {
                "清理未收藏记录？"
            } else {
                "从书架移除？"
            });
            ui.add_space(12.0);
            if let Some(title) = title {
                ui.label(format!("《{title}》"));
            }
            ui.label(if id.is_empty() {
                "将移除全部未收藏书籍的阅读记录和进度，已收藏的书籍会保留。"
            } else {
                "将移除此书的收藏、阅读进度和更新记录。以后仍可从书城或搜索重新打开。"
            });
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                cancel = ui.button("取消").clicked();
                confirm = ui.button("确认移除").clicked();
            });
        });
        if confirm {
            if id.is_empty() {
                self.library.books.retain(|b| b.pinned);
            } else {
                self.library.remove(&id);
            }
            self.dirty = true;
            self.remove_candidate = None;
            self.save_local(true);
        } else if cancel || response.should_close() {
            self.remove_candidate = None;
        }
    }

    fn trends_view(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("番茄热搜榜");
            if ui
                .add_enabled(self.loading.is_none(), egui::Button::new("刷新热搜"))
                .clicked()
            {
                self.load_trends();
            }
        });
        ui.weak("搜索热词排行 · 包含书名、作者和话题，点击词条查看搜索结果");
        ui.add_space(16.0);
        let mut selected = None;
        if let Some(cells) = self.trends.clone() {
            if cells.iter().all(|cell| cell.entries.is_empty()) {
                ui.label("暂无热搜，稍后可点击刷新。");
            }
            egui::ScrollArea::vertical()
                .id_salt("qidu-trends")
                .show(ui, |ui| {
                    for cell in &cells {
                        ui.heading(&cell.title);
                        for (index, entry) in cell.entries.iter().enumerate() {
                            if entry.keyword.trim().is_empty() {
                                continue;
                            }
                            ui.push_id(index, |ui| {
                                egui::Frame::group(ui.style())
                                    .inner_margin(12.0)
                                    .show(ui, |ui| {
                                        ui.set_min_width((ui.available_width() - 24.0).max(0.0));
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(format!("{:02}", index + 1))
                                                    .strong()
                                                    .color(if index < 3 {
                                                        Color32::from_rgb(180, 95, 48)
                                                    } else {
                                                        GREEN
                                                    }),
                                            );
                                            if ui.link(&entry.keyword).clicked() {
                                                selected = Some(entry.keyword.clone());
                                            }
                                            if !entry.heat.is_empty() {
                                                ui.weak(&entry.heat);
                                            }
                                        });
                                    });
                            });
                        }
                        ui.add_space(12.0);
                    }
                });
        } else if self.loading.is_none() && self.error.is_none() {
            ui.label("点击刷新热搜获取榜单。");
        }
        if let Some(keyword) = selected {
            self.search_trend(keyword);
        }
    }

    fn search_view(&mut self, ui: &mut egui::Ui) {
        ui.heading("寻找下一本好书");
        ui.weak("输入书名或作者，结果按红果相关性返回。");
        ui.horizontal(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.search_input)
                    .hint_text("书名 / 作者")
                    .desired_width(360.0),
            );
            if ui.button("搜索").clicked()
                || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                self.search();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for query in self.library.search_history.clone() {
                if ui.small_button(&query).clicked() {
                    self.search_input = query;
                    self.search();
                }
            }
            if !self.library.search_history.is_empty() && ui.small_button("清空历史").clicked()
            {
                self.library.search_history.clear();
                self.dirty = true;
            }
        });
        self.list_loading_setting(ui);
        let mut open = None;
        let output = egui::ScrollArea::vertical()
            .id_salt(("search-results", &self.searched_query))
            .show(ui, |ui| {
                let listings = self.search_results.clone();
                let cards: Vec<_> = listings
                    .iter()
                    .map(|listing| BookCard {
                        book: &listing.book,
                        listing: Some(listing),
                        progress: None,
                        pinned: None,
                    })
                    .collect();
                if let Some(index) = self.book_cards(ui, &cards) {
                    open = Some(listings[index].clone());
                }
                if self.search_more
                    && ui
                        .add_enabled(
                            self.loading.is_none(),
                            egui::Button::new("加载更多搜索结果 ↓"),
                        )
                        .clicked()
                {
                    self.more_search_results();
                }
                if !self.search_more && !self.search_results.is_empty() {
                    ui.weak("已展示当前可用结果；没有新增结果时会停止加载。");
                }
            });
        let bottom = output.state.clamped_offset().y + output.inner_rect.height()
            >= output.content_size.y - 16.0;
        let downward = downward_scroll(ui, output.inner_rect);
        if self.list_bottom.update(
            self.search_offset as u64,
            bottom,
            downward,
            self.library.settings.auto_load_lists
                && self.loading.is_none()
                && self.error.is_none()
                && self.search_more,
        ) {
            self.more_search_results();
        }
        if let Some(listing) = open {
            self.book_id_input = listing.book.book_id.clone();
            self.load_book();
            self.listing = Some(listing);
        }
    }
    fn store_view(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("THE BOOK ROOM").size(11.0).color(GREEN));
        ui.add_space(7.0);
        ui.heading(RichText::new("下一段故事，在这里。 ").size(30.0));
        ui.add_space(6.0);
        ui.weak("逛一逛书城，让好故事自己找到你。");
        ui.add_space(22.0);
        let mut query = self.browse.query.clone();
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut query.category_id, 0, "全部");
            for &(id, name) in crate::bookstore::CATEGORIES {
                ui.selectable_value(&mut query.category_id, id, name);
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.checkbox(&mut query.completed, "只看完结");
            ui.add_space(14.0);
            ui.checkbox(&mut query.hot, "热门优先");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(format!("已载入 {} 本", self.browse.books.len()));
            });
        });
        if query != self.browse.query {
            query.offset = 0;
            self.change_browse(query);
        }
        if self.browse.query.category_id == 0 {
            ui.weak("全部：汇总已接入的多种题材，各分类按当前排序交错展示。");
        }
        ui.add_space(10.0);
        ui.add_space(16.0);
        ui.separator();
        self.list_loading_setting(ui);
        let mut open = None;
        let output = egui::ScrollArea::vertical()
            .id_salt((
                "bookstore",
                self.browse.query.category_id,
                self.browse.query.completed,
                self.browse.query.hot,
            ))
            .show(ui, |ui| {
                let listings = self.browse.books.clone();
                let cards: Vec<_> = listings
                    .iter()
                    .map(|listing| BookCard {
                        book: &listing.book,
                        listing: Some(listing),
                        progress: None,
                        pinned: None,
                    })
                    .collect();
                open = self.book_cards(ui, &cards);
                if self.browse.books.is_empty() && self.loading.is_none() && self.error.is_none() {
                    ui.label("这个筛选条件下暂时没有书籍，换个条件试试。");
                }
                ui.vertical_centered(|ui| {
                    if ui
                        .add_enabled(
                            self.loading.is_none() && !self.browse.exhausted,
                            egui::Button::new(if self.loading.is_some() {
                                "正在寻找更多故事…"
                            } else if self.browse.exhausted {
                                "已经到底了"
                            } else {
                                "加载更多故事 ↓"
                            })
                            .min_size(egui::vec2(210.0, 38.0)),
                        )
                        .clicked()
                    {
                        self.browse_more();
                    }
                });
            });
        let bottom = output.state.clamped_offset().y + output.inner_rect.height()
            >= output.content_size.y - 16.0;
        let downward = downward_scroll(ui, output.inner_rect);
        let revision = self.browse.query.offset
            ^ self.browse.query.category_id.wrapping_mul(1_000_003)
            ^ ((self.browse.query.completed as u64) << 62)
            ^ ((self.browse.query.hot as u64) << 61);
        if self.list_bottom.update(
            revision,
            bottom,
            downward,
            self.library.settings.auto_load_lists
                && self.loading.is_none()
                && self.error.is_none()
                && !self.browse.exhausted
                && !self.browse.books.is_empty(),
        ) {
            self.browse_more();
        }
        if let Some(index) = open {
            self.open_listing(index);
        }
    }

    fn book_cards(&mut self, ui: &mut egui::Ui, cards: &[BookCard<'_>]) -> Option<usize> {
        let columns = if ui.available_width() >= 900.0 { 2 } else { 1 };
        let mut open = None;
        for (row, chunk) in cards.chunks(columns).enumerate() {
            ui.columns(columns, |uis| {
                for (col, card) in chunk.iter().enumerate() {
                    let index = row * columns + col;
                    let ui = &mut uis[col];
                    egui::Frame::new()
                        .inner_margin(16.0)
                        .fill(if self.night {
                            Color32::from_rgb(40, 45, 40)
                        } else {
                            Color32::from_rgb(239, 236, 225)
                        })
                        .corner_radius(8.0)
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                let cover_size = egui::vec2(96.0, 144.0);
                                let information_width =
                                    (ui.available_width() - cover_size.x - 20.0).max(120.0);
                                let (rect, _) =
                                    ui.allocate_exact_size(cover_size, egui::Sense::hover());
                                let response = ui.interact(
                                    rect,
                                    ui.scope_id().with(("book-cover", &card.book.book_id)),
                                    egui::Sense::click(),
                                );
                                let colors = [
                                    GREEN,
                                    Color32::from_rgb(112, 77, 52),
                                    Color32::from_rgb(69, 84, 99),
                                    Color32::from_rgb(113, 96, 65),
                                ];
                                ui.painter()
                                    .rect_filled(rect, 4.0, colors[index % colors.len()]);
                                let texture = if ui.is_rect_visible(rect) {
                                    card.listing.and_then(|listing| {
                                        self.covers.texture(ui.ctx(), &listing.thumb_url)
                                    })
                                } else {
                                    None
                                };
                                if let Some(texture) = texture {
                                    let size = texture.size_vec2();
                                    let scale = (rect.width() / size.x).min(rect.height() / size.y);
                                    let image_rect =
                                        egui::Rect::from_center_size(rect.center(), size * scale);
                                    ui.painter().image(
                                        texture.id(),
                                        image_rect,
                                        egui::Rect::from_min_max(
                                            egui::Pos2::ZERO,
                                            egui::pos2(1.0, 1.0),
                                        ),
                                        Color32::WHITE,
                                    );
                                } else {
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "栖 读\n暂无封面",
                                        egui::FontId::proportional(13.0),
                                        Color32::from_rgb(238, 228, 199),
                                    );
                                }
                                if response.on_hover_text(&card.book.title).clicked() {
                                    open = Some(index);
                                }
                                ui.add_space(12.0);
                                ui.vertical(|ui| {
                                    ui.set_width(information_width);
                                    ui.add_sized(
                                        [ui.available_width(), 42.0],
                                        egui::Label::new(
                                            RichText::new(&card.book.title).size(17.0).strong(),
                                        )
                                        .wrap(),
                                    );
                                    ui.weak(&card.book.author);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(
                                                card.listing
                                                    .map(|l| l.rating_label())
                                                    .unwrap_or_else(|| "暂无评分".into()),
                                            )
                                            .color(if self.night {
                                                Color32::from_rgb(220, 190, 120)
                                            } else {
                                                GREEN
                                            })
                                            .strong(),
                                        );
                                        ui.small(format!(
                                            "{} · {}",
                                            card.listing
                                                .map(|l| l.category_label())
                                                .unwrap_or("分类暂无"),
                                            card.listing
                                                .map(|l| l.status_label())
                                                .unwrap_or("状态未知")
                                        ));
                                    });
                                    ui.small(
                                        card.listing
                                            .map(|l| l.readers_label())
                                            .unwrap_or_else(|| "近14天阅读人数：暂无数据".into()),
                                    );
                                    let description = card
                                        .listing
                                        .map(|l| l.description.trim())
                                        .filter(|text| !text.is_empty())
                                        .unwrap_or("暂无简介");
                                    let mut job = egui::text::LayoutJob::simple(
                                        description
                                            .split_whitespace()
                                            .collect::<Vec<_>>()
                                            .join(" "),
                                        egui::FontId::proportional(13.0),
                                        ui.visuals().weak_text_color(),
                                        ui.available_width(),
                                    );
                                    job.wrap.max_rows = 3;
                                    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                                    ui.add_space(6.0);
                                    let (summary_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 54.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().galley(
                                        summary_rect.min,
                                        galley,
                                        ui.visuals().weak_text_color(),
                                    );
                                });
                            });
                            ui.add_space(10.0);
                            if let Some(progress) = card.progress {
                                ui.label(format!("上次读到 · {progress}"));
                            }
                            if let Some(mut pinned) = card.pinned {
                                if ui.checkbox(&mut pinned, "收藏到书架").changed() {
                                    self.library.pin(&card.book.book_id, pinned);
                                    self.dirty = true;
                                }
                                let updates = self
                                    .library
                                    .books
                                    .iter()
                                    .find(|b| b.book.book_id == card.book.book_id)
                                    .map_or(0, |b| b.unread_updates.len());
                                if updates > 0 {
                                    ui.label(
                                        RichText::new(format!("新增 {updates} 章未读")).strong(),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_enabled(
                                            self.loading.is_none(),
                                            egui::Button::new("检查更新"),
                                        )
                                        .clicked()
                                    {
                                        self.check_book_updates(card.book.book_id.clone());
                                    }
                                    if ui.small_button("移除…").clicked() {
                                        self.remove_candidate = Some(card.book.book_id.clone());
                                    }
                                });
                            }
                            if ui
                                .add_sized(
                                    [ui.available_width(), 28.0],
                                    egui::Button::new(if card.progress.is_some() {
                                        "继续阅读 →"
                                    } else {
                                        "翻开这本书 →"
                                    }),
                                )
                                .clicked()
                            {
                                open = Some(index);
                            }
                        });
                }
            });
            ui.add_space(16.0);
        }
        open
    }

    fn detail_view(&mut self, ui: &mut egui::Ui) {
        let back = match self.source_screen {
            Screen::Shelf => "← 返回书架",
            Screen::Search => "← 返回搜索结果",
            _ => "← 返回书城",
        };
        if ui.button(back).clicked() {
            self.return_to_source();
            return;
        }
        ui.add_space(20.0);
        if self.book.is_some() {
            let available = ui.available_size();
            let left_width = (available.x * 0.4).clamp(240.0, 420.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(left_width, available.y),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_max_width(left_width);
                        egui::ScrollArea::vertical()
                            .id_salt((
                                "book-detail-information",
                                self.book.as_ref().map(|b| &b.book_id),
                            ))
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.detail_information(ui));
                    },
                );
                ui.separator();
                ui.add_space(18.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.heading("章节目录");
                        ui.weak(format!("共 {} 章", self.chapters.len()));
                    });
                    ui.add_space(12.0);
                    self.catalog(ui);
                });
            });
        } else if self.loading.is_some() {
            ui.heading("正在翻开这本书…");
        }
    }

    fn detail_information(&mut self, ui: &mut egui::Ui) {
        if let Some(book) = &self.book {
            ui.add(egui::Label::new(RichText::new(&book.title).size(30.0).strong()).wrap());
            ui.add_space(8.0);
            ui.weak(format!(
                "{} 著  /  共 {} 章",
                book.author,
                self.chapters.len()
            ));
            if let Some(listing) = &self.listing {
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if let Some(texture) = self.covers.texture(ui.ctx(), &listing.thumb_url) {
                        ui.add(
                            egui::Image::new(&texture).fit_to_exact_size(egui::vec2(80.0, 112.0)),
                        );
                    } else {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(80.0, 112.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 4.0, GREEN);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "栖读\n暂无封面",
                            egui::FontId::proportional(14.0),
                            Color32::WHITE,
                        );
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(listing.rating_label()).strong());
                        ui.label(format!(
                            "{} · {}",
                            listing.category_label(),
                            listing.status_label()
                        ));
                        ui.label(listing.readers_label());
                    });
                });
                ui.add(egui::Label::new(&listing.description).wrap());
            }
            ui.add_space(18.0);
            let id = book.book_id.clone();
            let mut pinned = self
                .library
                .books
                .iter()
                .any(|b| b.book.book_id == id && b.pinned);
            if ui.checkbox(&mut pinned, "收藏到书架").changed() {
                self.library.pin(&id, pinned);
                self.dirty = true;
            }
            if ui
                .add_enabled(
                    !self.chapters.is_empty() && self.loading.is_none(),
                    egui::Button::new(
                        RichText::new(if self.saved_position().is_some() {
                            "继续阅读 →"
                        } else {
                            "开始阅读 →"
                        })
                        .color(Color32::WHITE),
                    )
                    .fill(GREEN)
                    .min_size(egui::vec2(160.0, 40.0)),
                )
                .clicked()
            {
                self.continue_reading();
            }
        }
    }

    fn catalog(&mut self, ui: &mut egui::Ui) {
        let changed = ui
            .add(
                egui::TextEdit::singleline(&mut self.catalog_query)
                    .hint_text("搜索章节标题")
                    .desired_width(f32::INFINITY),
            )
            .changed();
        if changed {
            self.catalog_focus = Some(0);
            self.catalog_highlight = None;
            self.catalog_message = None;
        }
        ui.horizontal_wrapped(|ui| {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.catalog_number)
                    .hint_text("章号")
                    .desired_width(64.0),
            );
            if ui.button("定位章号").clicked()
                || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                self.locate_chapter_number(&self.catalog_number.clone());
            }
            let target = self.selected_index.or_else(|| {
                self.reading_target()
                    .filter(|_| self.saved_position().is_some())
                    .map(|t| t.0)
            });
            if ui
                .add_enabled(target.is_some(), egui::Button::new("定位当前 / 上次"))
                .clicked()
            {
                if let Some(index) = target {
                    self.focus_catalog(index);
                }
            }
        });
        if let Some(message) = &self.catalog_message {
            ui.weak(message);
        }
        let matches = self.catalog_matches();
        if !self.catalog_query.trim().is_empty() {
            ui.weak(format!(
                "找到 {} / {} 章",
                matches.len(),
                self.chapters.len()
            ));
        }
        if matches.is_empty() {
            ui.weak("没有匹配的章节");
        }
        let mut chosen = None;
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("qidu-chapters", self.book.as_ref().map(|b| &b.book_id)))
            .auto_shrink([false, false]);
        if let Some(index) = self.catalog_focus.take() {
            let row = matches.iter().position(|i| *i == index).unwrap_or(0);
            area = area.vertical_scroll_offset(row as f32 * (32.0 + ui.spacing().item_spacing.y));
        }
        area.show_rows(ui, 32.0, matches.len(), |ui, range| {
            for row in range {
                let i = matches[row];
                if ui
                    .add_sized(
                        [ui.available_width(), 32.0],
                        egui::Button::new(())
                            .left_text(&self.chapters[i].title)
                            .selected(
                                self.selected_index == Some(i) || self.catalog_highlight == Some(i),
                            )
                            .frame_when_inactive(false)
                            .truncate(),
                    )
                    .on_hover_text(&self.chapters[i].title)
                    .clicked()
                {
                    chosen = Some(i);
                }
            }
        });
        if let Some(i) = chosen {
            self.select_chapter(i);
        }
    }

    fn reader_view(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.focus_mode {
                    "退出专注 F11"
                } else {
                    "专注阅读 F11"
                })
                .clicked()
            {
                self.focus_mode = !self.focus_mode;
            }
            if ui
                .checkbox(
                    &mut self.library.settings.auto_next_chapter,
                    "触底自动下一章",
                )
                .changed()
            {
                self.dirty = true;
            }
            if !self.plaintext.is_empty() {
                let anchor = self.reading_layout.anchor(self.reading_scroll).0;
                ui.weak(format!(
                    "本章 {:.0}% · 第 {} / {} 章",
                    (anchor as f32 / self.plaintext.len().max(1) as f32 * 100.0).clamp(0.0, 100.0),
                    self.selected_index.unwrap_or(0) + 1,
                    self.chapters.len()
                ));
            }
        });
        self.bookmark_tools(ui);
        ui.horizontal(|ui| {
            ui.label("章内查找");
            if ui.text_edit_singleline(&mut self.find_text).changed() {
                self.find_index = 0;
            }
            if ui.button("下一处").clicked() {
                self.find_in_chapter();
            }
        });
        if let Some(message) = &self.local_message {
            ui.weak(message);
        }
        ui.horizontal(|ui| {
            if ui.button("← 返回详情").clicked() {
                self.screen = Screen::Detail;
            }
            if ui
                .button(match self.source_screen {
                    Screen::Shelf => "返回书架",
                    Screen::Search => "返回搜索",
                    _ => "返回书城",
                })
                .clicked()
            {
                self.return_to_source();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        self.can_navigate(Direction::Next),
                        egui::Button::new("下一章 →"),
                    )
                    .clicked()
                {
                    self.navigate(Direction::Next);
                }
                if ui
                    .add_enabled(
                        self.can_navigate(Direction::Previous),
                        egui::Button::new("← 上一章"),
                    )
                    .clicked()
                {
                    self.navigate(Direction::Previous);
                }
            });
        });
        ui.collapsing("阅读排版", |ui| {
            let settings = &mut self.library.settings;
            let changed = ui
                .add(egui::Slider::new(&mut settings.line_height, 1.3..=2.4).text("行距"))
                .changed()
                | ui.add(
                    egui::Slider::new(&mut settings.text_width, 400.0..=1000.0).text("正文宽度"),
                )
                .changed()
                | ui.add(
                    egui::Slider::new(&mut settings.paragraph_gap, 0.0..=32.0).text("段落间距"),
                )
                .changed();
            self.dirty |= changed;
        });
        ui.add_space(24.0);
        if let Some(chapter) = self.selected_index.and_then(|i| self.chapters.get(i)) {
            ui.heading(RichText::new(&chapter.title).size(26.0));
        }
        ui.add_space(22.0);
        if self.plaintext.is_empty() {
            ui.weak(if self.loading.is_some() {
                "正文正在路上…"
            } else {
                "从目录选择一章，开始阅读。"
            });
            return;
        }
        let text_width = (ui.available_width() - 20.0)
            .min(self.library.settings.text_width)
            .max(1.0);
        let columns = (text_width / self.font_size).floor().max(1.0) as usize;
        let height = self.font_size * self.library.settings.line_height;
        let gap = self.library.settings.paragraph_gap;
        let key = (self.generation, columns, height.to_bits(), gap.to_bits());
        if self.layout_key != Some(key) {
            let anchor = self.reading_layout.anchor(self.reading_scroll);
            let same_chapter = self.layout_key.is_some_and(|old| old.0 == self.generation);
            self.reading_layout =
                crate::reading_layout::ReadingLayout::new(&self.plaintext, columns, height, gap);
            if same_chapter && self.restore_scroll.is_none() {
                self.restore_scroll = Some(self.reading_layout.offset(anchor));
            }
            self.layout_key = Some(key);
        }
        let restoring = self.restore_anchor.is_some() || self.restore_scroll.is_some();
        let mut area = egui::ScrollArea::vertical().id_salt(("qidu-body", self.generation));
        if let Some(anchor) = self.restore_anchor.take() {
            self.restore_scroll = Some(self.reading_layout.offset(anchor));
        }
        if let Some(offset) = self.restore_scroll.take() {
            area = area.vertical_scroll_offset(offset);
        }
        let output = area.show_viewport(ui, |ui, viewport| {
            let origin = ui.cursor().min;
            let width = ui.available_width();
            ui.allocate_space(egui::vec2(width, self.reading_layout.height));
            let first = self
                .reading_layout
                .rows
                .partition_point(|row| row.top + height < viewport.min.y);
            for row in self.reading_layout.rows[first..]
                .iter()
                .take_while(|row| row.top <= viewport.max.y)
            {
                let marked = !self.find_text.trim().is_empty()
                    && self.plaintext[row.text.clone()].contains(self.find_text.trim());
                ui.put(
                    egui::Rect::from_min_size(
                        origin + egui::vec2((width - text_width) * 0.5, row.top),
                        egui::vec2(text_width, height),
                    ),
                    egui::Label::new(
                        RichText::new(&self.plaintext[row.text.clone()])
                            .size(self.font_size)
                            .background_color(if marked {
                                Color32::from_rgb(130, 105, 45)
                            } else {
                                Color32::TRANSPARENT
                            }),
                    )
                    .halign(egui::Align::Min)
                    .truncate(),
                );
            }
        });
        self.reading_scroll = output.state.clamped_offset().y;
        self.remember_scroll(output.state.clamped_offset().y);
        let bottom = output.state.clamped_offset().y + output.inner_rect.height()
            >= output.content_size.y - 8.0;
        let downward = !restoring && downward_scroll(ui, output.inner_rect);
        if self.reader_bottom.update(
            self.generation,
            bottom,
            downward,
            !restoring
                && self.library.settings.auto_next_chapter
                && self.error.is_none()
                && self.can_navigate(Direction::Next),
        ) {
            self.navigate(Direction::Next);
        }
    }
}

fn downward_scroll(ui: &egui::Ui, rect: egui::Rect) -> bool {
    ui.input(|input| {
        input.pointer.hover_pos().is_some_and(|p| rect.contains(p))
            && (input.raw.events.iter().any(|event| {
                matches!(event, egui::Event::MouseWheel { delta, source, .. }
                    if delta.y < 0.0 && *source != egui::MouseWheelSource::Momentum)
            }) || input.key_pressed(egui::Key::PageDown)
                || input.key_pressed(egui::Key::End))
    })
}
