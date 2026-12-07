use super::ReaderApp;
use chrono::{Days, NaiveDate};
use eframe::egui;

pub(crate) fn format_duration(ms: u64) -> String {
    let minutes = ms / 60_000;
    match (ms, minutes / 60, minutes % 60) {
        (0, _, _) => "0 分钟".into(),
        (_, 0, 0) => "不到 1 分钟".into(),
        (_, 0, minutes) => format!("{minutes} 分钟"),
        (_, hours, 0) => format!("{hours} 小时"),
        (_, hours, minutes) => format!("{hours} 小时 {minutes} 分钟"),
    }
}

impl ReaderApp {
    pub(super) fn reading_report_view(&mut self, ctx: &egui::Context, today: NaiveDate) {
        let Some(mut previous) = self.reading_report_week else {
            return;
        };
        let mut open = true;
        egui::Window::new("阅读周报")
            .open(&mut open)
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut previous, false, "本周");
                    ui.selectable_value(&mut previous, true, "上周");
                });
                let date = if previous {
                    today.checked_sub_days(Days::new(7)).unwrap_or(today)
                } else {
                    today
                };
                let report = self.library.weekly_report(date);
                ui.label(format!("{} 至 {}", report.start, report.days[6].date));
                ui.heading(format!(
                    "总时长 {}",
                    format_duration(report.totals.total_ms())
                ));
                ui.label(format!("阅读天数 {} 天", report.active_days));
                ui.label(format!(
                    "阅读 {} · 朗读 {}",
                    format_duration(report.totals.reading_ms),
                    format_duration(report.totals.listening_ms)
                ));
                if report.active_days == 0 {
                    ui.label("暂无记录");
                }
                egui::ScrollArea::vertical()
                    .max_height(380.0)
                    .show(ui, |ui| {
                        ui.separator();
                        for (label, day) in ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]
                            .into_iter()
                            .zip(&report.days)
                        {
                            ui.label(format!(
                                "{label}  {}  {}",
                                day.date.format("%m-%d"),
                                format_duration(day.totals.total_ms())
                            ));
                        }
                        if !report.books.is_empty() {
                            ui.separator();
                            ui.heading("本周书籍");
                            for book in &report.books {
                                ui.label(format!(
                                    "{} · {}",
                                    book.title,
                                    format_duration(book.totals.total_ms())
                                ));
                            }
                        }
                    });
            });
        self.reading_report_week = open.then_some(previous);
    }
}
