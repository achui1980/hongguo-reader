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

#[cfg(test)]
mod reader_settings_tests {
    use super::*;

    fn frame(
        ctx: &egui::Context,
        app: &mut ReaderApp,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        frame_at_width(ctx, app, events, 1120.0)
    }

    fn frame_at_width(
        ctx: &egui::Context,
        app: &mut ReaderApp,
        events: Vec<egui::Event>,
        width: f32,
    ) -> egui::FullOutput {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ui| app.draw(ui),
        )
    }

    fn text_position(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
        text_positions(output, text).next()
    }

    fn text_positions<'a>(
        output: &'a egui::FullOutput,
        text: &'a str,
    ) -> impl Iterator<Item = egui::Pos2> + 'a {
        output
            .shapes
            .iter()
            .filter_map(move |shape| match &shape.shape {
                egui::epaint::Shape::Text(galley) if galley.galley.text() == text => {
                    Some(galley.pos + galley.galley.size() * 0.5)
                }
                _ => None,
            })
    }

    fn click(ctx: &egui::Context, app: &mut ReaderApp, pos: egui::Pos2) -> egui::FullOutput {
        let mut output = frame(
            ctx,
            app,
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
            ctx,
            app,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        output.textures_delta.clear();
        frame(ctx, app, vec![])
    }

    #[test]
    fn weekly_report_view_switches_week_and_shows_empty_state() {
        use crate::reading_stats::ReadingDelta;
        use chrono::NaiveDate;

        let (tx, _) = std::sync::mpsc::sync_channel(8);
        let (_, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        app.library.add_reading_delta(ReadingDelta {
            date: NaiveDate::from_ymd_opt(2026, 11, 24).unwrap(),
            book_id: "old-book".into(),
            title: "上周读的书".into(),
            reading_ms: 60_000,
            listening_ms: 120_000,
        });
        app.reading_report_week = Some(false);
        let ctx = egui::Context::default();
        let mut report_frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1120.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |_| app.reading_report_view(&ctx, today),
            );
            output.textures_delta.clear();
            output
        };
        report_frame(vec![]);
        let current = report_frame(vec![]);
        assert!(text_position(&current, "2026-11-30 至 2026-12-06").is_some());
        assert!(text_position(&current, "暂无记录").is_some());
        let pos = text_position(&current, "上周").unwrap();
        for pressed in [true, false] {
            report_frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
        }
        let previous = report_frame(vec![]);
        for label in [
            "2026-11-23 至 2026-11-29",
            "总时长 3 分钟",
            "阅读 1 分钟 · 朗读 2 分钟",
            "上周读的书 · 3 分钟",
            "周一  11-23  0 分钟",
            "周二  11-24  3 分钟",
            "周三  11-25  0 分钟",
            "周四  11-26  0 分钟",
            "周五  11-27  0 分钟",
            "周六  11-28  0 分钟",
            "周日  11-29  0 分钟",
        ] {
            assert!(text_position(&previous, label).is_some(), "{label}");
        }
        assert!(text_position(&previous, "暂无记录").is_none());
    }

    #[test]
    fn text_selection_has_readable_contrast_in_both_themes() {
        fn luminance(color: Color32) -> f32 {
            let linear = |channel: u8| {
                let channel = f32::from(channel) / 255.0;
                if channel <= 0.04045 {
                    channel / 12.92
                } else {
                    ((channel + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
        }

        for night in [false, true] {
            let (tx, _) = std::sync::mpsc::sync_channel(8);
            let (_, rx) = std::sync::mpsc::sync_channel(8);
            let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
            app.started = true;
            app.screen = Screen::Reader;
            app.night = night;
            let ctx = egui::Context::default();
            frame(&ctx, &mut app, vec![]).textures_delta.clear();
            let selection = ctx.global_style().visuals.selection;
            let fg = luminance(selection.stroke.color);
            let bg = luminance(selection.bg_fill);
            let contrast = (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05);
            assert!(contrast >= 4.5, "night={night}: contrast {contrast:.2}");
        }
    }

    #[test]
    fn desktop_toolbar_fits_default_and_minimum_windows() {
        for (width, height) in [(1120.0, 780.0), (760.0, 480.0)] {
            let (tx, _) = std::sync::mpsc::sync_channel(8);
            let (_, rx) = std::sync::mpsc::sync_channel(8);
            let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
            app.started = true;
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, height),
                    )),
                    ..Default::default()
                },
                |ui| app.draw(ui),
            );
            let positions = ["发现", "收藏", "沉浸阅读"].map(|text| text_position(&output, text));
            output.textures_delta.clear();
            let [discover, collection, reading] =
                positions.map(|p| p.expect("desktop scene button"));
            assert!(discover.x < collection.x && collection.x < reading.x);
            assert!(reading.x < width && discover.y < 48.0);
            assert!((discover.y - reading.y).abs() < 3.0);
        }
    }

    #[test]
    fn spotlight_shortcut_opens_and_dismisses_without_leaving_reader() {
        let (tx, commands) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.started = true;
        app.screen = Screen::Reader;
        let ctx = egui::Context::default();
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };

        let mut output = frame(
            &ctx,
            &mut app,
            vec![key(egui::Key::K, egui::Modifiers::COMMAND)],
        );
        output.textures_delta.clear();
        assert!(app.show_quick_search);
        assert!(ctx.memory(|m| m.has_focus(egui::Id::unique("qidu-quick-input"))));

        output = frame(
            &ctx,
            &mut app,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        output.textures_delta.clear();
        assert!(!app.show_quick_search);
        assert!(app.screen == Screen::Reader);
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn reader_starts_with_content_and_reveals_find_on_demand() {
        let (tx, _commands) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.started = true;
        app.screen = Screen::Reader;
        app.show_catalog = false;
        app.plaintext = "简洁阅读正文。".into();
        app.chapters.push(crate::model::ChapterItem {
            item_id: "10".into(),
            title: "测试章节".into(),
            chapter_index: 0,
        });
        app.selected_index = Some(0);
        let ctx = egui::Context::default();
        let mut output = frame(&ctx, &mut app, vec![]);
        let title = text_position(&output, "测试章节");
        let find = text_position(&output, "查找");
        let inline_find = text_position(&output, "章内查找");
        output.textures_delta.clear();
        assert!(
            title.is_some_and(|p| p.y < 130.0),
            "chapter should start near the top: {title:?}"
        );
        assert!(
            inline_find.is_none(),
            "find must not occupy a row by default"
        );
        output = click(&ctx, &mut app, find.expect("find toolbar button"));
        let expanded = text_position(&output, "下一处").is_some();
        output.textures_delta.clear();
        assert!(expanded, "find should expand when requested");
    }

    #[test]
    fn reader_highlights_both_rows_when_a_chapter_match_wraps() {
        fn highlighted_rows(output: &egui::FullOutput) -> Vec<&str> {
            output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text)
                        if text.galley.job.sections.iter().any(|section| {
                            section.format.background == Color32::from_rgb(130, 105, 45)
                        }) =>
                    {
                        Some(text.galley.text())
                    }
                    _ => None,
                })
                .collect()
        }

        let (tx, _commands) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.started = true;
        app.screen = Screen::Reader;
        app.show_catalog = false;
        app.show_reader_find = true;
        app.plaintext = "甲乙丙丁戊己\n无关文字".into();
        app.find_text = "丙丁".into();
        app.library.settings.text_width = 8.0 * app.font_size;
        let ctx = egui::Context::default();
        let mut wide = frame(&ctx, &mut app, vec![]);
        assert_eq!(highlighted_rows(&wide), ["甲乙丙丁戊己"]);
        wide.textures_delta.clear();

        app.library.settings.text_width = 3.0 * app.font_size;
        let output = click(
            &ctx,
            &mut app,
            text_position(&wide, "下一处").expect("next match button"),
        );
        assert_eq!(app.local_message.as_deref(), Some("找到 1 处，当前第 1 处"));
        assert_eq!(highlighted_rows(&output), ["甲乙丙", "丁戊己"]);
    }

    #[test]
    fn reader_catalog_opens_at_current_chapter_and_closes_after_selection() {
        let (tx, commands) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.started = true;
        app.screen = Screen::Reader;
        app.focus_mode = true;
        app.book = Some(crate::model::Book {
            book_id: "100".into(),
            title: "测试书籍".into(),
            author: "作者".into(),
        });
        app.plaintext = "正文。".into();
        app.chapters = (0..100)
            .map(|index| crate::model::ChapterItem {
                item_id: (index + 200).to_string(),
                title: format!("测试章节 {index}"),
                chapter_index: index,
            })
            .collect();
        app.selected_index = Some(60);
        let ctx = egui::Context::default();
        let mut output = frame(&ctx, &mut app, vec![]);
        let catalog = text_position(&output, "目录");
        let body_before = text_position(&output, "正文。");
        let closed = text_position(&output, "目录 · 100 章").is_none();
        output.textures_delta.clear();
        assert!(closed, "catalog should start closed");

        output = click(&ctx, &mut app, catalog.expect("catalog toolbar button"));
        let current = text_positions(&output, "测试章节 60").find(|p| p.x < 290.0);
        let next = text_position(&output, "测试章节 61");
        let heading = text_position(&output, "目录 · 100 章");
        let body_after = text_position(&output, "正文。");
        output.textures_delta.clear();
        assert!(heading.is_some());
        assert_eq!(
            body_before, body_after,
            "directory must not reflow the body"
        );
        assert!(body_before.is_some());
        assert!(current.is_some());

        output = click(&ctx, &mut app, next.expect("adjacent catalog row"));
        let closed = text_position(&output, "目录 · 100 章").is_none();
        output.textures_delta.clear();
        assert!(closed, "selecting a chapter should close the catalog");
        assert_eq!(app.selected_index, Some(61));
        assert!(matches!(
            commands.try_recv().unwrap().command,
            WorkerCommand::LoadChapter { .. }
        ));
    }

    #[test]
    fn narrow_reader_keeps_primary_controls_on_one_row() {
        let (tx, _commands) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.started = true;
        app.screen = Screen::Reader;
        app.show_catalog = false;
        app.plaintext = "正文。".into();
        app.chapters = (0..1186)
            .map(|index| crate::model::ChapterItem {
                item_id: index.to_string(),
                title: "测试章节".into(),
                chapter_index: index,
            })
            .collect();
        app.selected_index = Some(948);
        let ctx = egui::Context::default();
        let mut output = frame_at_width(&ctx, &mut app, vec![], 420.0);
        let positions: Vec<_> = ["949 / 1186 · 0%", "目录", "Aa", "更多"]
            .map(|label| text_position(&output, label))
            .into_iter()
            .collect();
        let secondary_hidden =
            text_position(&output, "查找").is_none() && text_position(&output, "书签").is_none();
        output.textures_delta.clear();
        assert!(secondary_hidden);
        let positions: Vec<_> = positions.into_iter().map(Option::unwrap).collect();
        assert!(positions.windows(2).all(|pair| pair[0].x < pair[1].x));
        assert!(
            positions
                .iter()
                .all(|pos| (pos.y - positions[0].y).abs() < 3.0)
        );
    }

    #[test]
    fn reader_settings_are_available_from_focus_mode_and_open_in_a_window() {
        let (tx, _commands) = std::sync::mpsc::sync_channel(8);
        let (_events, rx) = std::sync::mpsc::sync_channel(8);
        let mut app = ReaderApp::new(WorkerHandle::from_channels(tx, rx));
        app.screen = Screen::Reader;
        app.started = true;
        app.focus_mode = true;
        app.show_catalog = false;
        app.plaintext = "一段用于展示阅读设置的正文。".into();
        app.chapters.push(crate::model::ChapterItem {
            item_id: "10".into(),
            title: "测试章节".into(),
            chapter_index: 0,
        });
        app.selected_index = Some(0);

        let ctx = egui::Context::default();
        let mut output = frame(&ctx, &mut app, vec![]);
        let settings_button = text_position(&output, "Aa");
        output.textures_delta.clear();
        let settings_button =
            settings_button.expect("reader settings button should remain available in focus mode");

        output = click(&ctx, &mut app, settings_button);
        let missing: Vec<_> = ["阅读设置", "字号", "行距", "正文宽度", "段落间距"]
            .into_iter()
            .filter(|label| text_position(&output, label).is_none())
            .collect();
        output.textures_delta.clear();
        assert!(missing.is_empty(), "settings window missing {missing:?}");
    }
}

struct BookCard<'a> {
    book: &'a crate::model::Book,
    listing: Option<&'a crate::bookstore::ListingBook>,
    progress: Option<&'a str>,
    pinned: Option<bool>,
}

fn card_columns(width: f32, gap: f32) -> usize {
    if width >= 2.0 * 450.0 + gap { 2 } else { 1 }
}

impl ReaderApp {
    fn desktop_toolbar(&mut self, ui: &mut egui::Ui) {
        let header = egui::Panel::top("qidu-header").exact_size(48.0);
        header.show(ui, |ui| {
            let rect = ui.max_rect();
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new("栖读").size(21.0).strong().color(GREEN));
                    if matches!(self.screen, Screen::Detail | Screen::Reader)
                        && ui.button("← 返回").clicked()
                    {
                        self.return_to_source();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("关于栖读").clicked() {
                            self.show_about = true;
                        }
                        if ui.button("系统设置").clicked() {
                            self.open_ai_settings();
                        }
                        if ui.button("搜索 ⌘K").clicked() {
                            self.show_quick_search = true;
                            ui.memory_mut(|m| {
                                m.request_focus(egui::Id::unique("qidu-quick-input"))
                            });
                        }
                    });
                });
            });
            let scenes =
                egui::Rect::from_center_size(rect.center(), egui::vec2(244.0, rect.height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(scenes), |ui| {
                ui.horizontal_centered(|ui| {
                    for (scene, label) in [
                        (DesktopScene::Discover, "发现"),
                        (DesktopScene::Collection, "收藏"),
                        (DesktopScene::Reading, "沉浸阅读"),
                    ] {
                        if ui
                            .selectable_label(self.desktop_scene() == scene, label)
                            .clicked()
                        {
                            self.activate_scene(scene);
                        }
                    }
                });
            });
        });
        if matches!(self.screen, Screen::Store | Screen::Trends | Screen::Search) {
            egui::Panel::top("qidu-discover-tabs").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (screen, label) in [
                        (Screen::Store, "书城"),
                        (Screen::Trends, "热搜"),
                        (Screen::Search, "搜索"),
                    ] {
                        if ui.selectable_label(self.screen == screen, label).clicked() {
                            self.open_discover(screen);
                        }
                    }
                });
            });
        }
    }

    pub(super) fn draw_qidu(&mut self, ui: &mut egui::Ui) {
        self.draw_ai_settings(ui.ctx());
        self.poll();
        self.poll_imports(ui.ctx());
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            self.show_quick_search = !self.show_quick_search;
            if self.show_quick_search {
                ui.memory_mut(|m| m.request_focus(egui::Id::unique("qidu-quick-input")));
            }
        }
        if self.screen == Screen::Reader && ui.input(|i| i.key_pressed(egui::Key::F11)) {
            self.focus_mode = !self.focus_mode;
        }
        if self.screen == Screen::Reader
            && !self.show_quick_search
            && !ui.ctx().egui_wants_keyboard_input()
        {
            if ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                self.navigate(Direction::Next);
            }
            if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                self.navigate(Direction::Previous);
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                if self.show_catalog {
                    self.show_catalog = false;
                } else if self.focus_mode {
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
        if self.night {
            visuals.selection.bg_fill = Color32::from_rgb(55, 81, 69);
            visuals.selection.stroke.color = PAPER;
        } else {
            visuals.selection.bg_fill = Color32::from_rgb(207, 225, 214);
            visuals.selection.stroke.color = INK;
            visuals.panel_fill = PAPER;
            visuals.window_fill = PAPER;
            visuals.override_text_color = Some(INK);
        }
        ui.ctx().set_visuals(visuals);
        if self.screen != Screen::Reader || !self.focus_mode {
            self.desktop_toolbar(ui);
        }
        if self.screen != Screen::Reader || self.loading.is_some() || self.error.is_some() {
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
        }
        let body = egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(if self.night {
                        Color32::from_rgb(30, 34, 31)
                    } else {
                        PAPER
                    })
                    .inner_margin(if self.screen == Screen::Reader {
                        16.0
                    } else {
                        30.0
                    }),
            )
            .show(ui, |ui| match self.screen {
                Screen::Store => self.store_view(ui),
                Screen::Shelf => self.shelf_view(ui),
                Screen::Search => self.search_view(ui),
                Screen::Trends => self.trends_view(ui),
                Screen::Detail => self.detail_view(ui),
                Screen::Reader => self.reader_view(ui),
            });
        if self.screen == Screen::Reader && self.show_catalog {
            let rect = body.response.rect;
            let mut open = true;
            egui::Window::new(format!("目录 · {} 章", self.chapters.len()))
                .id(egui::Id::unique("qidu-reader-catalog"))
                .open(&mut open)
                .fixed_pos(rect.min + egui::vec2(8.0, 8.0))
                .fixed_size(egui::vec2(270.0, (rect.height() - 64.0).max(100.0)))
                .collapsible(false)
                .show(ui.ctx(), |ui| self.catalog(ui));
            self.show_catalog &= open;
        }
        if self.show_quick_search {
            self.quick_search_window(ui.ctx());
        }
        if self.screen == Screen::Reader && self.show_reader_settings {
            self.reader_settings_window(ui.ctx());
        }
        if self.screen != Screen::Reader {
            self.show_catalog = false;
            self.read_aloud.stop();
            self.end_reader_body();
        }
        self.removal_dialog(ui.ctx());
        self.book_import_dialog(ui.ctx());
        self.source_import_dialog(ui.ctx());
        self.audio_download_window(ui.ctx());
        self.whole_book_download_window(ui.ctx());
        self.reading_report_view(ui.ctx(), chrono::Local::now().date_naive());
        if self.show_about {
            let mut open = true;
            egui::Window::new("关于栖读")
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.heading("栖读 · 0.3.0");
                    ui.label("把时间留给好故事。macOS 原生阅读器。");
                    ui.label("阅读记录、书签与设置保存在本机；备份不包含正文或签名凭据。");
                    ui.label("F11 专注 · Esc 关闭目录 / 退出专注 / 返回详情 · ← → 切章");
                });
            self.show_about = open;
        }
        if self.library.settings.font_size != self.font_size
            || self.library.settings.night != self.night
        {
            self.library.settings.font_size = self.font_size;
            self.library.settings.night = self.night;
            self.dirty = true;
        }
        self.draw_heatmap(ui.ctx());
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
        self.shelf_group_tools(ui);
        if ui.button("阅读周报").clicked() {
            self.flush_reading_stats();
            self.reading_report_week = Some(false);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("导入书籍…").clicked() {
                self.open_book_import();
            }
            if ui.button("书源管理…").clicked() {
                self.open_source_import();
            }
            ui.selectable_value(&mut self.shelf_favorites, false, "全部记录");
            ui.selectable_value(&mut self.shelf_favorites, true, "仅收藏");
            ui.add(
                egui::TextEdit::singleline(&mut self.shelf_query)
                    .hint_text("搜索书架中的书名 / 作者"),
            );
            if ui.button("清理未收藏记录…").clicked() {
                self.remove_candidate = Some(String::new());
            }
            if ui
                .add_enabled(self.loading.is_none(), egui::Button::new("清除阅读缓存"))
                .on_hover_text("清除已缓存的在线目录和正文；书架与阅读进度会保留。")
                .clicked()
            {
                self.clear_reading_cache();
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
                    && match &self.shelf_group {
                        ShelfGroupFilter::All => true,
                        ShelfGroupFilter::Ungrouped => b.group.is_none(),
                        ShelfGroupFilter::Group(name) => b.group.as_ref() == Some(name),
                    }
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
                if let Some((index, read)) = self.book_cards(ui, &cards) {
                    open = Some((books[index].book.book_id.clone(), read));
                }
            });
        if let Some((id, read)) = open {
            self.open_saved_book(&id);
            self.read_first = read && !id.starts_with("local:");
        }
    }

    fn shelf_group_tools(&mut self, ui: &mut egui::Ui) {
        use ShelfGroupFilter::{All, Group, Ungrouped};

        let groups = self.library.groups().to_vec();
        if matches!(&self.shelf_group, Group(name) if !groups.contains(name)) {
            self.shelf_group = All;
            self.shelf_group_confirm_delete = false;
        }
        ui.horizontal_wrapped(|ui| {
            let before = self.shelf_group.clone();
            egui::ComboBox::from_id_salt("shelf-group")
                .selected_text(match &before {
                    All => "所有分组",
                    Ungrouped => "未分组",
                    Group(name) => name,
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.shelf_group, All, "所有分组");
                    ui.selectable_value(&mut self.shelf_group, Ungrouped, "未分组");
                    for name in &groups {
                        ui.selectable_value(&mut self.shelf_group, Group(name.clone()), name);
                    }
                });
            if self.shelf_group != before {
                self.shelf_group_error = None;
                self.shelf_group_confirm_delete = false;
            }
            ui.menu_button("管理分组", |ui| {
                if self.shelf_group_confirm_delete {
                    if let Group(name) = self.shelf_group.clone() {
                        ui.label(format!("删除「{name}」？书籍将移至未分组。"));
                        if ui.button("确认删除").clicked() {
                            self.dirty |= self.library.delete_group(&name);
                            self.shelf_group = All;
                            self.shelf_group_confirm_delete = false;
                            ui.close();
                        }
                        if ui.button("取消").clicked() {
                            self.shelf_group_confirm_delete = false;
                        }
                        return;
                    }
                }
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.shelf_group_name)
                            .hint_text("输入分组名称"),
                    )
                    .changed()
                {
                    self.shelf_group_error = None;
                }
                let name = self.shelf_group_name.trim();
                let mut result = None;
                if ui.button("新建分组").clicked() {
                    result = Some(self.library.create_group(name));
                }
                if let Group(old) = &self.shelf_group {
                    if ui.button("重命名当前分组").clicked() {
                        result = Some(self.library.rename_group(old, name));
                    }
                    if ui.button("删除当前分组…").clicked() {
                        self.shelf_group_confirm_delete = true;
                    }
                }
                if let Some(result) = result {
                    self.shelf_group_error = result.err();
                    if result.is_ok() {
                        self.shelf_group = Group(name.to_owned());
                        self.shelf_group_name.clear();
                        self.dirty = true;
                        ui.close();
                    }
                }
                if let Some(error) = self.shelf_group_error {
                    ui.label(error);
                }
            });
        });
    }

    fn shelf_move_menu(&mut self, ui: &mut egui::Ui, id: &str) {
        let group = self
            .library
            .books
            .iter()
            .find(|b| b.book.book_id == id)
            .and_then(|b| b.group.clone());
        ui.menu_button("移动到分组", |ui| {
            let groups = self.library.groups().to_vec();
            for dest in std::iter::once(None).chain(groups.iter().map(|name| Some(name.as_str()))) {
                if ui
                    .selectable_label(group.as_deref() == dest, dest.unwrap_or("未分组"))
                    .clicked()
                {
                    self.dirty |= self.library.move_to_group(id, dest);
                    ui.close();
                }
            }
        });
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
                if let Some((index, read)) = self.book_cards(ui, &cards) {
                    open = Some((listings[index].clone(), read));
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
        if let Some((listing, read)) = open {
            self.open_card(listing, read);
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
        if let Some((index, read)) = open {
            self.open_card(self.browse.books[index].clone(), read);
        }
    }

    fn open_card(&mut self, listing: crate::bookstore::ListingBook, read: bool) {
        let id = listing.book.book_id.clone();
        let remembered = self
            .library
            .books
            .iter()
            .any(|entry| entry.book.book_id == id);
        if read && remembered {
            self.resume_book(&id);
        } else {
            self.book_id_input = id;
            self.load_book();
        }
        self.listing = Some(listing);
        self.read_first = read;
    }

    fn book_cards(&mut self, ui: &mut egui::Ui, cards: &[BookCard<'_>]) -> Option<(usize, bool)> {
        let columns = card_columns(ui.available_width(), ui.spacing().item_spacing.x);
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
                                    open = Some((index, false));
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
                                    job.wrap.max_rows = 2;
                                    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                                    ui.add_space(6.0);
                                    let (summary_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 36.0),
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
                            if card.book.book_id.starts_with("local:") {
                                ui.weak("本地");
                            } else {
                                ui.weak(self.library.hongguo_name());
                            }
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
                                ui.horizontal_wrapped(|ui| {
                                    if !card.book.book_id.starts_with("local:")
                                        && ui
                                            .add_enabled(
                                                self.loading.is_none(),
                                                egui::Button::new("检查更新"),
                                            )
                                            .clicked()
                                    {
                                        self.check_book_updates(card.book.book_id.clone());
                                    }
                                    self.shelf_move_menu(ui, &card.book.book_id);
                                    if ui.small_button("移除…").clicked() {
                                        self.remove_candidate = Some(card.book.book_id.clone());
                                    }
                                });
                            }
                            if card.pinned.is_none() {
                                let mut pinned = self.library.books.iter().any(|entry| {
                                    entry.book.book_id == card.book.book_id && entry.pinned
                                });
                                if ui.toggle_value(&mut pinned, "收藏").changed() {
                                    self.library
                                        .remember(card.book.clone(), card.listing.cloned());
                                    self.library.pin(&card.book.book_id, pinned);
                                    self.dirty = true;
                                }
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
                                open = Some((index, true));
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
        self.refresh_catalog_filter();
        let matches = self
            .catalog_filter
            .as_ref()
            .map(|(_, indices)| indices.as_slice());
        let row_count = matches.map_or(self.chapters.len(), <[usize]>::len);
        if matches.is_some() {
            ui.weak(format!("找到 {} / {} 章", row_count, self.chapters.len()));
        }
        if row_count == 0 {
            ui.weak("没有匹配的章节");
        }
        let mut chosen = None;
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("qidu-chapters", self.book.as_ref().map(|b| &b.book_id)))
            .auto_shrink([false, false]);
        if let Some(index) = self.catalog_focus.take() {
            let row = matches.map_or(index, |indices| indices.binary_search(&index).unwrap_or(0));
            area = area.vertical_scroll_offset(row as f32 * (32.0 + ui.spacing().item_spacing.y));
        }
        area.show_rows(ui, 32.0, row_count, |ui, range| {
            for row in range {
                let i = matches.map_or(row, |indices| indices[row]);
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
            if self.screen == Screen::Reader {
                self.show_catalog = false;
                if self.selected_index == Some(i) && !self.plaintext.is_empty() {
                    return;
                }
            }
            self.select_chapter(i);
        }
    }

    fn save_offline_chapter(&mut self) -> Result<(), String> {
        let book = self.book.as_ref().ok_or("找不到当前书籍")?;
        let chapter = self
            .selected_index
            .and_then(|i| self.chapters.get(i))
            .ok_or("找不到当前章节")?;
        let root = crate::library::data_root().ok_or("找不到阅读器的数据目录")?;
        let mut cache = crate::reader_cache::ReaderCache::open(&root.join("reader-cache.sqlite"))
            .ok_or("无法打开离线存储")?;
        cache
            .save_offline(book, &self.chapters, &chapter.item_id, &self.plaintext)
            .map_err(|err| format!("无法下载正文：{err}"))?;
        self.library.remember(book.clone(), self.listing.clone());
        self.library
            .save()
            .map_err(|err| format!("正文已保存，但无法更新书架：{err}"))
    }

    fn book_download_input(&self) -> Result<crate::book_download::BookDownload, String> {
        use crate::book_download::{BookDownload, ChapterSource};
        let book = self.book.clone().ok_or("找不到当前书籍")?;
        let source = if let Some(local) = &self.local_book {
            ChapterSource::Local(
                local
                    .chapters
                    .iter()
                    .map(|chapter| (chapter.item_id.clone(), chapter.text.clone()))
                    .collect(),
            )
        } else {
            ChapterSource::Online(self.worker.downloads.clone().ok_or("正文服务不可用")?)
        };
        Ok(BookDownload {
            book,
            chapters: self.chapters.clone(),
            source,
        })
    }

    fn start_whole_book_text(&mut self) -> Result<WholeBookDownload, String> {
        let input = self.book_download_input()?;
        let root = crate::library::data_root().ok_or("找不到阅读器的数据目录")?;
        self.library
            .remember(input.book.clone(), self.listing.clone());
        self.library
            .save()
            .map_err(|error| format!("无法更新书架：{error}"))?;
        Ok(WholeBookDownload::start(
            input,
            crate::book_download::Destination::Text(root.join("reader-cache.sqlite")),
        ))
    }

    fn download_folder() -> std::path::PathBuf {
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(std::path::PathBuf::from)
            .map(|home| home.join("Downloads"))
            .filter(|dir| dir.is_dir())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default()
    }

    fn download_menu(&mut self, ui: &mut egui::Ui) {
        use crate::read_aloud::ReadAloud;
        let ready = self.selected_index.is_some() && !self.plaintext.trim().is_empty();
        let local = self.local_book.is_some();
        let book_ready = self.book.is_some() && !self.chapters.is_empty();
        let batch_available = self.whole_book_download.is_none();
        ui.menu_button("下载", |ui| {
            if ui
                .add_enabled(
                    ready && !local,
                    egui::Button::new(if local {
                        "本地正文已可离线阅读"
                    } else {
                        "下载本章正文"
                    }),
                )
                .clicked()
            {
                self.download_notice = Some(match self.save_offline_chapter() {
                    Ok(()) => "本章正文已下载，可从书架离线阅读。".into(),
                    Err(error) => error,
                });
                ui.close();
            }
            if ReadAloud::SUPPORTED
                && ui
                    .add_enabled(
                        ready && self.audio_download.is_none() && batch_available,
                        egui::Button::new("导出本章听书 MP3"),
                    )
                    .clicked()
            {
                let title = self
                    .selected_index
                    .and_then(|i| self.chapters.get(i))
                    .map_or("章节", |chapter| chapter.title.as_str());
                let title: String = title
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
                self.audio_download = Some(AudioDownload::Choose {
                    path: Self::download_folder()
                        .join(format!("栖读 - {}.mp3", title.trim()))
                        .to_string_lossy()
                        .into(),
                    text: self.plaintext.clone(),
                    voice: self.library.settings.read_aloud_voice,
                });
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(
                    book_ready && !local && batch_available,
                    egui::Button::new("下载整本正文"),
                )
                .clicked()
            {
                self.whole_book_download = Some(
                    self.start_whole_book_text()
                        .unwrap_or_else(|error| WholeBookDownload::Finished(Err(error))),
                );
                ui.close();
            }
            if ReadAloud::SUPPORTED
                && ui
                    .add_enabled(
                        book_ready && batch_available && self.audio_download.is_none(),
                        egui::Button::new("导出整本听书 MP3"),
                    )
                    .clicked()
            {
                self.whole_book_download = Some(match self.book_download_input() {
                    Ok(input) => WholeBookDownload::ChooseAudio {
                        folder: Self::download_folder().to_string_lossy().into_owned(),
                        input,
                        voice: self.library.settings.read_aloud_voice,
                    },
                    Err(error) => WholeBookDownload::Finished(Err(error)),
                });
                ui.close();
            }
        });
    }

    fn whole_book_download_window(&mut self, ctx: &egui::Context) {
        use crate::book_download::{Destination, Event};
        use std::{path::PathBuf, sync::mpsc::TryRecvError};

        let Some(mut state) = self.whole_book_download.take() else {
            return;
        };
        if let WholeBookDownload::Running { job, done, .. } = &mut state {
            loop {
                match job.events.try_recv() {
                    Ok(Event::Progress(count)) => *done = count,
                    Ok(Event::Finished(result)) => {
                        state = WholeBookDownload::Finished(result);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        state = WholeBookDownload::Finished(Err(
                            "任务意外中断，已完成的章节已保留。".into(),
                        ));
                        break;
                    }
                }
            }
        }
        let mut start = false;
        let mut close = false;
        egui::Window::new("整本下载")
            .collapsible(false)
            .show(ctx, |ui| match &mut state {
                WholeBookDownload::ChooseAudio {
                    folder,
                    input,
                    voice,
                } => {
                    ui.label(format!(
                        "《{}》· {} 章 · {}",
                        input.book.title,
                        input.chapters.len(),
                        voice.label()
                    ));
                    ui.label("每章生成一个 MP3，需要联网。选择同一目录和音色可继续未完成的导出。");
                    ui.label("保存到（文件夹路径）");
                    ui.add(egui::TextEdit::singleline(folder).desired_width(360.0));
                    ui.horizontal(|ui| {
                        start = ui
                            .add_enabled(!folder.trim().is_empty(), egui::Button::new("开始导出"))
                            .clicked();
                        close = ui.button("取消").clicked();
                    });
                }
                WholeBookDownload::Running {
                    job,
                    done,
                    total,
                    cancelling,
                } => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    ui.add(
                        egui::ProgressBar::new(*done as f32 / (*total).max(1) as f32)
                            .text(format!("{done} / {total} 章")),
                    );
                    if ui
                        .add_enabled(
                            !*cancelling,
                            egui::Button::new(if *cancelling {
                                "正在取消…"
                            } else {
                                "取消任务"
                            }),
                        )
                        .clicked()
                    {
                        *cancelling = true;
                        job.cancel();
                    }
                }
                WholeBookDownload::Finished(result) => {
                    match result {
                        Ok(Some(folder)) => {
                            ui.label(format!("整本听书已导出：{}", folder.display()))
                        }
                        Ok(None) => ui.label("整本正文已下载，可从书架离线阅读。"),
                        Err(error) => {
                            ui.label(format!("{error}\n可重新开始任务，继续未完成的章节。"))
                        }
                    };
                    close = ui.button("关闭").clicked();
                }
            });
        if close {
            return;
        }
        if start
            && let WholeBookDownload::ChooseAudio {
                folder,
                input,
                voice,
            } = state
        {
            state = WholeBookDownload::start(
                input,
                Destination::Audio(PathBuf::from(folder.trim()), voice),
            );
            ctx.request_repaint();
        }
        self.whole_book_download = Some(state);
    }

    fn audio_download_window(&mut self, ctx: &egui::Context) {
        use crate::read_aloud::{ExportEvent, Mp3Export};
        use std::{path::PathBuf, sync::mpsc::TryRecvError};

        let Some(mut state) = self.audio_download.take() else {
            return;
        };
        if let AudioDownload::Running {
            job, done, total, ..
        } = &mut state
        {
            let result = loop {
                match job.events.try_recv() {
                    Ok(ExportEvent::Progress(current, count)) => (*done, *total) = (current, count),
                    Ok(ExportEvent::Finished(result)) => break Some(result),
                    Err(TryRecvError::Empty) => break None,
                    Err(TryRecvError::Disconnected) => break Some(Err("导出意外中断".into())),
                }
            };
            if let Some(result) = result {
                state = AudioDownload::Finished(result);
            }
        }
        let mut start = false;
        let mut close = false;
        egui::Window::new("导出听书 MP3")
            .collapsible(false)
            .show(ctx, |ui| match &mut state {
                AudioDownload::Choose { path, voice, .. } => {
                    ui.label(format!(
                        "使用「{}」从本章开头合成，需要联网。",
                        voice.label()
                    ));
                    ui.label("保存到（完整路径）");
                    ui.add(egui::TextEdit::singleline(path).desired_width(360.0));
                    ui.horizontal(|ui| {
                        start = ui
                            .add_enabled(!path.trim().is_empty(), egui::Button::new("开始导出"))
                            .clicked();
                        close = ui.button("取消").clicked();
                    });
                }
                AudioDownload::Running {
                    job,
                    done,
                    total,
                    cancelling,
                } => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    if *total == 0 {
                        ui.label("正在准备导出…");
                    } else {
                        ui.add(
                            egui::ProgressBar::new(*done as f32 / *total as f32)
                                .text(format!("{done} / {total} 段")),
                        );
                    }
                    if ui
                        .add_enabled(
                            !*cancelling,
                            egui::Button::new(if *cancelling {
                                "正在取消…"
                            } else {
                                "取消导出"
                            }),
                        )
                        .clicked()
                    {
                        *cancelling = true;
                        job.cancel();
                    }
                }
                AudioDownload::Finished(result) => {
                    match result {
                        Ok(path) => {
                            ui.label(format!("已保存：{}", path.display()));
                        }
                        Err(error) => {
                            ui.label(error.as_str());
                        }
                    }
                    close = ui.button("关闭").clicked();
                }
            });
        if close {
            return;
        }
        if start && let AudioDownload::Choose { path, text, voice } = state {
            let mut path = PathBuf::from(path.trim());
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
            {
                path.as_mut_os_string().push(".mp3");
            }
            state = match Mp3Export::start(path, text, voice) {
                Ok(job) => AudioDownload::Running {
                    job,
                    done: 0,
                    total: 0,
                    cancelling: false,
                },
                Err(error) => AudioDownload::Finished(Err(error)),
            };
            ctx.request_repaint();
        }
        self.audio_download = Some(state);
    }

    fn reader_view(&mut self, ui: &mut egui::Ui) {
        use crate::read_aloud::{ReadAloud, SleepTimer, Status, Voice};

        self.read_aloud.poll();
        let compact = ui.available_width() < 660.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !self.plaintext.is_empty() {
                let anchor = self.reading_layout.anchor(self.reading_scroll).0;
                ui.weak(format!(
                    "{} / {} · {:.0}%",
                    self.selected_index.unwrap_or(0) + 1,
                    self.chapters.len(),
                    (anchor as f32 / self.plaintext.len().max(1) as f32 * 100.0).clamp(0.0, 100.0)
                ));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("更多", |ui| {
                    if ui.button("章节热力图").clicked() {
                        self.heatmap.open = true;
                        self.heatmap.invalidate_preview();
                        ui.close();
                    }
                    let read = self.current_chapter_is_read();
                    if ui.add_enabled(
                        self.current_chapter_identity().is_some(),
                        egui::Button::new(if read { "撤销本章已读" } else { "标记本章已读" }),
                    ).clicked() {
                        self.set_current_chapter_read(!read);
                        ui.close();
                    }
                    if ui.button("返回详情").clicked() {
                        self.screen = Screen::Detail;
                        ui.close();
                    }
                    if ui
                        .button(if self.focus_mode {
                            "退出专注 F11"
                        } else {
                            "专注阅读 F11"
                        })
                        .clicked()
                    {
                        self.focus_mode = !self.focus_mode;
                        ui.close();
                    }
                    if compact {
                        self.bookmark_tools(ui);
                        if ui.button("查找").clicked() {
                            self.show_reader_find = !self.show_reader_find;
                            ui.close();
                        }
                    }
                });
                self.download_menu(ui);
                if ui.button("Aa").on_hover_text("阅读设置").clicked() {
                    self.show_reader_settings = true;
                }
                if ReadAloud::SUPPORTED
                    && matches!(self.read_aloud.status(), Status::Idle)
                    && ui
                        .add_enabled(!self.plaintext.trim().is_empty(), egui::Button::new("听书"))
                        .on_hover_text("从当前段落开始。Edge TTS 需要联网，会发送待朗读的正文。")
                        .clicked()
                {
                    let anchor = self.restore_anchor.map_or_else(
                        || {
                            if self.layout_key.is_some_and(|key| key.0 == self.generation) {
                                self.reading_layout.anchor(self.reading_scroll).0
                            } else {
                                0
                            }
                        },
                        |(byte, _)| byte,
                    );
                    self.start_reading_audio(anchor, ui.ctx());
                }
                if ui
                    .add_enabled(
                        !self.chapters.is_empty(),
                        egui::Button::new("目录").selected(self.show_catalog),
                    )
                    .clicked()
                {
                    self.show_catalog = !self.show_catalog;
                    if self.show_catalog {
                        self.focus_catalog(self.selected_index.unwrap_or(0));
                    }
                }
                if !compact {
                    self.bookmark_tools(ui);
                    if ui.button("查找").clicked() {
                        self.show_reader_find = !self.show_reader_find;
                    }
                }
            });
        });
        if let Some(notice) = &self.download_notice {
            ui.label(notice);
        }
        if ReadAloud::SUPPORTED {
            ui.horizontal_wrapped(|ui| {
                ui.label("朗读声音");
                let voice = &mut self.library.settings.read_aloud_voice;
                let previous = *voice;
                egui::ComboBox::from_id_salt("read_aloud_voice")
                    .selected_text(previous.label())
                    .width(100.0)
                    .show_ui(ui, |ui| {
                        for option in Voice::ALL {
                            ui.selectable_value(voice, option, option.label());
                        }
                    })
                    .response
                    .on_hover_text("切换后用新声音重读当前小段");
                if *voice != previous {
                    self.dirty = true;
                    self.read_aloud.set_voice(*voice);
                }
                self.dirty |= ui
                    .checkbox(&mut self.library.settings.read_aloud_follow, "跟读滚动")
                    .changed();
                let status = self.read_aloud.status();
                if !matches!(status, Status::Idle) {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                    ui.weak(match status {
                        Status::Loading => "正在生成语音…",
                        Status::Playing => "正在朗读",
                        Status::Paused => "朗读已暂停",
                        Status::Idle => unreachable!(),
                    });
                    if ui
                        .button(if matches!(status, Status::Paused) {
                            "继续"
                        } else {
                            "暂停"
                        })
                        .clicked()
                    {
                        self.read_aloud.toggle_pause();
                    }
                    let timer = self.read_aloud.sleep_timer();
                    let timer_label =
                        match self.read_aloud.sleep_remaining(std::time::Instant::now()) {
                            Some(remaining) => {
                                let seconds =
                                    remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0);
                                format!("定时 {:02}:{:02}", seconds / 60, seconds % 60)
                            }
                            None if timer == SleepTimer::ChapterEnd => "定时：本章结束".to_owned(),
                            None => "定时停止".to_owned(),
                        };
                    ui.menu_button(timer_label, |ui| {
                        for (option, label) in [
                            (SleepTimer::Minutes15, "15 分钟后"),
                            (SleepTimer::Minutes30, "30 分钟后"),
                            (SleepTimer::ChapterEnd, "本章结束"),
                            (SleepTimer::Off, "关闭定时"),
                        ] {
                            if ui.selectable_label(timer == option, label).clicked() {
                                self.read_aloud
                                    .set_sleep_timer(option, std::time::Instant::now());
                                ui.close();
                            }
                        }
                    });
                    if ui.button("停止").clicked() {
                        self.read_aloud.stop();
                    }
                }
            });
            if let Some(error) = &self.read_aloud.error {
                ui.weak(error);
            }
        }
        if self.show_reader_find {
            self.draw_reader_find(ui);
        }
        ui.add_space(if ReadAloud::SUPPORTED { 4.0 } else { 12.0 });
        if let Some(chapter) = self.selected_index.and_then(|i| self.chapters.get(i)) {
            ui.vertical_centered(|ui| ui.heading(RichText::new(&chapter.title).size(26.0)));
        }
        ui.add_space(12.0);
        if self.plaintext.is_empty() {
            self.end_reader_body();
            ui.weak(if self.loading.is_some() {
                "正文正在路上…"
            } else if self.chapters.is_empty() {
                "从发现或收藏打开一本书，开始阅读。"
            } else {
                "从目录选择一章，开始阅读。"
            });
            if self.loading.is_none() && self.chapters.is_empty() && self.error.is_none() {
                ui.horizontal(|ui| {
                    if ui.button("去发现").clicked() {
                        self.activate_scene(DesktopScene::Discover);
                    }
                    if ui.button("去收藏").clicked() {
                        self.activate_scene(DesktopScene::Collection);
                    }
                });
            }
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
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("qidu-body", self.generation))
            .scroll_source(if self.show_catalog || self.show_quick_search {
                egui::scroll_area::ScrollSource::NONE
            } else {
                egui::scroll_area::ScrollSource::ALL
            });
        if let Some(anchor) = self.restore_anchor.take() {
            self.restore_scroll = Some(self.reading_layout.offset(anchor));
        }
        if let Some(offset) = self.restore_scroll.take() {
            area = area.vertical_scroll_offset(offset);
        }
        let mut turn = None;
        self.refresh_chapter_find();
        let spoken = self.read_aloud.active_range();
        let follow = !restoring
            && !self.show_catalog
            && !self.show_quick_search
            && self.library.settings.read_aloud_follow
            && matches!(self.read_aloud.status(), Status::Playing);
        let output = area.show_viewport(ui, |ui, viewport| {
            let origin = ui.cursor().min;
            let width = ui.available_width();
            ui.allocate_space(egui::vec2(width, self.reading_layout.height));
            if follow
                && let Some(spoken) = &spoken
                && let Some(top) = self
                    .reading_layout
                    .follow_offset(spoken.clone(), viewport.min.y..viewport.max.y)
            {
                ui.scroll_to_rect(
                    egui::Rect::from_min_size(
                        origin + egui::vec2(0.0, top),
                        egui::vec2(1.0, height),
                    ),
                    Some(egui::Align::Min),
                );
            }
            let first = self
                .reading_layout
                .rows
                .partition_point(|row| row.top + height < viewport.min.y);
            for row in self.reading_layout.rows[first..]
                .iter()
                .take_while(|row| row.top <= viewport.max.y)
            {
                let next_match = self
                    .find_matches
                    .partition_point(|matched| matched.end <= row.text.start);
                let marked = !row.text.is_empty()
                    && self
                        .find_matches
                        .get(next_match)
                        .is_some_and(|matched| matched.start < row.text.end);
                let background = if marked {
                    Color32::from_rgb(130, 105, 45)
                } else {
                    Color32::TRANSPARENT
                };
                let mut job = egui::text::LayoutJob::default();
                let mut append = |range: std::ops::Range<usize>, background| {
                    job.append(
                        &self.plaintext[range],
                        0.0,
                        egui::TextFormat {
                            font_id: egui::FontId::proportional(self.font_size),
                            color: ui.visuals().text_color(),
                            background,
                            ..Default::default()
                        },
                    );
                };
                let overlap = spoken
                    .as_ref()
                    .map(|spoken| row.text.start.max(spoken.start)..row.text.end.min(spoken.end));
                if let Some(span) = overlap.filter(|span| !span.is_empty()) {
                    append(row.text.start..span.start, background);
                    let highlight = if ui.visuals().dark_mode {
                        Color32::from_rgb(48, 77, 95)
                    } else {
                        Color32::from_rgb(205, 230, 243)
                    };
                    append(span.start..span.end, highlight);
                    append(span.end..row.text.end, background);
                } else {
                    append(row.text.clone(), background);
                }
                ui.put(
                    egui::Rect::from_min_size(
                        origin + egui::vec2((width - text_width) * 0.5, row.top),
                        egui::vec2(text_width, height),
                    ),
                    egui::Label::new(job).halign(egui::Align::Min).truncate(),
                );
            }
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                for (direction, label) in [
                    (Direction::Previous, "← 上一章"),
                    (Direction::Next, "下一章 →"),
                ] {
                    if ui
                        .add_enabled(self.can_navigate(direction), egui::Button::new(label))
                        .clicked()
                    {
                        turn = Some(direction);
                    }
                }
            });
        });
        let offset = output.state.clamped_offset().y;
        let body_keys_available = ui.memory(|m| m.focused().is_none());
        let human_scroll = !restoring
            && !follow
            && !self.show_catalog
            && !self.show_quick_search
            && (offset - self.reading_scroll).abs() > 0.1
            && ui.input(|input| {
                let over_body = input
                    .pointer
                    .hover_pos()
                    .is_some_and(|p| output.inner_rect.expand(12.0).contains(p));
                over_body && (input.raw.events.iter().any(|event| matches!(event,
                    egui::Event::MouseWheel { delta, source, .. }
                        if delta.y != 0.0 && *source != egui::MouseWheelSource::Momentum
                ) || matches!(event, egui::Event::PointerMoved(_) if input.pointer.primary_down()))
                    || (body_keys_available
                        && [egui::Key::PageUp, egui::Key::PageDown, egui::Key::Home, egui::Key::End]
                            .into_iter().any(|key| input.key_pressed(key))))
            });
        let at = self.flush_reading_stats();
        self.observe_reader_body(at, true, ui.input(|i| i.focused), human_scroll);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
        self.reading_scroll = offset;
        self.remember_scroll(output.state.clamped_offset().y);
        let bottom = output.state.clamped_offset().y + output.inner_rect.height()
            >= output.content_size.y - 8.0;
        if let Some(turn) = turn {
            if turn == Direction::Next {
                self.advance_from_reader_end(bottom);
            } else {
                self.navigate(turn);
            }
            return;
        }
        let downward = !restoring
            && !follow
            && !self.show_catalog
            && !self.show_quick_search
            && downward_scroll(ui, output.inner_rect);
        if self.reader_bottom.update(
            self.generation,
            bottom,
            downward,
            !restoring
                && !follow
                && self.library.settings.auto_next_chapter
                && self.error.is_none()
                && self.can_navigate(Direction::Next),
        ) {
            self.advance_from_reader_end(bottom);
        }
    }

    fn quick_search_window(&mut self, ctx: &egui::Context) {
        let mut online = false;
        let mut local = None;
        let dialog = egui::Modal::new(egui::Id::unique("qidu-quick-search")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading("搜索书名或作者");
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.quick_search)
                    .id(egui::Id::unique("qidu-quick-input"))
                    .hint_text("搜索书城和收藏")
                    .desired_width(f32::INFINITY),
            );
            if ctx.memory(|m| m.focused().is_none()) {
                input.request_focus();
            }
            let query = self.quick_search.trim();
            let valid = !query.is_empty() && query.chars().count() <= 100;
            online = ui
                .add_enabled(valid, egui::Button::new("搜索书城"))
                .clicked()
                || (valid && input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if !query.is_empty() {
                ui.separator();
                ui.weak("收藏中的结果");
                let query = query.to_lowercase();
                let mut matches = self
                    .library
                    .books
                    .iter()
                    .filter(|saved| {
                        saved.pinned
                            && (saved.book.title.to_lowercase().contains(&query)
                                || saved.book.author.to_lowercase().contains(&query))
                    })
                    .peekable();
                if matches.peek().is_none() {
                    ui.weak("收藏中没有匹配的书");
                }
                for saved in matches.take(6) {
                    if ui
                        .button(format!("{} · {}", saved.book.title, saved.book.author))
                        .clicked()
                    {
                        local = Some(saved.book.book_id.clone());
                    }
                }
            }
        });
        if online {
            self.search_trend(self.quick_search.trim().to_owned());
        } else if let Some(id) = &local {
            self.open_saved_book(id);
            self.read_first = true;
        }
        if online || local.is_some() || dialog.should_close() {
            self.show_quick_search = false;
        }
    }

    fn reader_settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_reader_settings;
        let mut changed = false;
        egui::Window::new("阅读设置")
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                changed |= ui
                    .add(egui::Slider::new(&mut self.font_size, 16.0..=28.0).text("字号"))
                    .changed();
                let settings = &mut self.library.settings;
                changed |= ui
                    .add(egui::Slider::new(&mut settings.line_height, 1.3..=2.4).text("行距"))
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut settings.text_width, 400.0..=1000.0)
                            .text("正文宽度"),
                    )
                    .changed();
                changed |= ui
                    .add(
                        egui::Slider::new(&mut settings.paragraph_gap, 0.0..=32.0).text("段落间距"),
                    )
                    .changed();
                changed |= ui
                    .checkbox(&mut settings.auto_next_chapter, "触底自动下一章")
                    .changed();
                changed |= ui.checkbox(&mut settings.preload, "预载下一章").changed();
                changed |= ui.checkbox(&mut self.night, "夜间模式").changed();
            });
        self.show_reader_settings = open;
        self.dirty |= changed;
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
#[test]
fn book_card_columns_follow_minimum_card_width() {
    assert_eq!(card_columns(916.0, 16.0), 2);
    assert_eq!(card_columns(915.0, 16.0), 1);
}
