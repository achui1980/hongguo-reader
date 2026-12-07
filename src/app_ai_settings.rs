use super::ReaderApp;
use crate::ai_model::{AiClient, AiConfig, AiError};
use eframe::egui;
use std::{path::PathBuf, sync::mpsc};

pub(super) struct AiSettings {
    pub(super) config: AiConfig,
    path: Option<PathBuf>,
    draft: Option<AiConfig>,
    probe: Option<mpsc::Receiver<Result<(), AiError>>>,
    notice: Option<String>,
}

impl AiSettings {
    pub(super) fn load() -> Self {
        let path = crate::library::data_root().map(|root| root.join("ai-settings.json"));
        let config = path.as_deref().map(AiConfig::load).transpose();
        let notice = config.is_err().then(|| "无法读取 AI 模型设置".into());
        Self {
            config: config.ok().flatten().unwrap_or_default(),
            path,
            draft: None,
            probe: None,
            notice,
        }
    }
}

impl ReaderApp {
    pub(super) fn open_ai_settings(&mut self) {
        if self.ai_settings.draft.is_none() {
            self.ai_settings.draft = Some(self.ai_settings.config.clone());
        }
    }

    pub(super) fn draw_ai_settings(&mut self, ctx: &egui::Context) {
        let previous = self.ai_settings.config.clone();
        let state = &mut self.ai_settings;
        if let Some(result) = state.probe.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(AiError::Transport)),
            Err(mpsc::TryRecvError::Empty) => None,
        }) {
            state.probe = None;
            state.notice =
                Some(result.map_or_else(|error| error.to_string(), |()| "连接测试通过".into()));
        }
        let Some(draft) = &mut state.draft else {
            return;
        };
        let mut open = true;
        egui::Window::new("系统设置 → AI 模型")
            .open(&mut open)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.label("API 基础地址");
                ui.add(
                    egui::TextEdit::singleline(&mut draft.base_url)
                        .hint_text("http://localhost:11434/v1"),
                );
                ui.label("模型名");
                ui.text_edit_singleline(&mut draft.model);
                ui.label("API Key（可选，仅保存到本机）");
                ui.add(egui::TextEdit::singleline(&mut draft.api_key).password(true));
                ui.horizontal(|ui| {
                    if ui.button("保存").clicked() {
                        if let Err(error) = draft.validate() {
                            state.notice = Some(error.to_string());
                        } else if state
                            .path
                            .as_ref()
                            .is_some_and(|path| draft.save(path).is_ok())
                        {
                            state.config = draft.clone();
                            state.notice = Some("AI 模型设置已保存".into());
                        } else {
                            state.notice = Some("无法保存 AI 模型设置".into());
                        }
                    }
                    if ui
                        .add_enabled(state.probe.is_none(), egui::Button::new("测试连接"))
                        .clicked()
                    {
                        let (tx, rx) = mpsc::channel();
                        let config = draft.clone();
                        let ctx = ctx.clone();
                        state.probe = Some(rx);
                        state.notice = Some("正在测试（不发送小说正文）…".into());
                        if std::thread::Builder::new()
                            .spawn(move || {
                                let _ = tx
                                    .send(AiClient::new(&config).and_then(|client| client.probe()));
                                ctx.request_repaint();
                            })
                            .is_err()
                        {
                            state.probe = None;
                            state.notice = Some(AiError::Transport.to_string());
                        }
                    }
                });
                if let Some(notice) = &state.notice {
                    ui.label(notice);
                }
            });
        if !open {
            state.draft = None;
        }
        if self.ai_settings.config != previous {
            self.reset_heatmap();
        }
    }
}
