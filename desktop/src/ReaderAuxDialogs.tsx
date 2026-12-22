import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { Dialog, Popover } from "radix-ui";
import { version } from "../src-tauri/tauri.conf.json";
import { Button } from "./components/ui/button";
import {
  cancelHeatmap,
  getAiSettings,
  getHeatmapState,
  probeAiSettings,
  saveAiSettings,
  startHeatmap,
  type AiConfigInput,
  type BookSource,
  type HeatmapSnapshot,
} from "./local-library";

type Props = {
  bookId: string;
  bookTitle: string;
  chapterId: string;
  chapterTitle: string;
  origin: BookSource;
  isRead: boolean;
  writable: boolean;
  onToggleRead: () => Promise<void>;
  onJump: (chapterId: string) => void;
  onOverlayChange?: (open: boolean) => void;
  openSettingsSignal?: number;
  settingsReturnFocusRef?: RefObject<HTMLElement | null>;
  onSettingsSaved?: () => void;
};

const EMPTY_CONFIG: AiConfigInput = { base_url: "", model: "", api_key: "" };

export function ReaderAuxDialogs({
  bookId,
  bookTitle,
  chapterId,
  chapterTitle,
  origin,
  isRead,
  writable,
  onToggleRead,
  onJump,
  onOverlayChange,
  openSettingsSignal,
  settingsReturnFocusRef,
  onSettingsSaved,
}: Props) {
  const [moreOpen, setMoreOpen] = useState(false);
  const [aboutOpen, setAboutOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [heatmapOpen, setHeatmapOpen] = useState(false);
  const [settingsLoading, setSettingsLoading] = useState(false);
  const [settingsSaving, setSettingsSaving] = useState(false);
  const [probeRunning, setProbeRunning] = useState(false);
  const [config, setConfig] = useState<AiConfigInput>(EMPTY_CONFIG);
  const [settingsError, setSettingsError] = useState<string>();
  const [probeNotice, setProbeNotice] = useState<string>();
  const [heatmap, setHeatmap] = useState<HeatmapSnapshot>();
  const [heatmapLoading, setHeatmapLoading] = useState(false);
  const [heatmapError, setHeatmapError] = useState<string>();
  const [readBusy, setReadBusy] = useState(false);
  const [returnToHeatmap, setReturnToHeatmap] = useState(false);
  const returnToExternal = useRef(false);
  const handledSettingsSignal = useRef(openSettingsSignal ?? 0);
  const moreTrigger = useRef<HTMLButtonElement>(null);

  function restoreMoreFocus() {
    requestAnimationFrame(() => moreTrigger.current?.focus());
  }

  useEffect(() => {
    if (openSettingsSignal && openSettingsSignal !== handledSettingsSignal.current) {
      handledSettingsSignal.current = openSettingsSignal;
      setMoreOpen(false);
      setHeatmapOpen(false);
      setAboutOpen(false);
      setReturnToHeatmap(false);
      returnToExternal.current = true;
      setSettingsOpen(true);
    }
  }, [openSettingsSignal]);

  const refreshHeatmap = useCallback(async () => {
    if (!isTauri()) {
      setHeatmapError("章节热力图仅在桌面应用中可用");
      return;
    }
    try {
      const snapshot = await getHeatmapState(bookId, origin);
      setHeatmap(snapshot);
      setHeatmapError(undefined);
    } catch (error) {
      setHeatmapError(String(error));
    }
  }, [bookId, origin]);

  useEffect(() => {
    onOverlayChange?.(moreOpen || aboutOpen || settingsOpen || heatmapOpen);
  }, [moreOpen, aboutOpen, settingsOpen, heatmapOpen, onOverlayChange]);

  useEffect(() => {
    if (!settingsOpen) return;
    let active = true;
    setSettingsLoading(true);
    setSettingsError(undefined);
    setProbeNotice(undefined);
    if (!isTauri()) {
      setSettingsError("AI 模型设置仅在桌面应用中可用");
      setSettingsLoading(false);
      return;
    }
    void getAiSettings()
      .then((payload) => {
        if (active) {
          setConfig({ base_url: payload.base_url, model: payload.model, api_key: payload.api_key });
        }
      })
      .catch((error: unknown) => {
        if (active) setSettingsError(String(error));
      })
      .finally(() => {
        if (active) setSettingsLoading(false);
      });
    return () => { active = false; };
  }, [settingsOpen]);

  useEffect(() => {
    if (!heatmapOpen) return;
    setHeatmapLoading(true);
    void refreshHeatmap().finally(() => setHeatmapLoading(false));
  }, [heatmapOpen, refreshHeatmap]);

  useEffect(() => {
    if (!heatmapOpen || !heatmap?.running) return;
    const timer = setInterval(() => { void refreshHeatmap(); }, 350);
    return () => clearInterval(timer);
  }, [heatmapOpen, heatmap?.running, refreshHeatmap]);

  async function handleProbe() {
    setProbeRunning(true);
    setProbeNotice("正在测试（不发送小说正文）…");
    setSettingsError(undefined);
    try {
      setProbeNotice(await probeAiSettings(config));
    } catch (error) {
      setProbeNotice(undefined);
      setSettingsError(String(error));
    } finally {
      setProbeRunning(false);
    }
  }

  async function handleSaveSettings() {
    setSettingsSaving(true);
    setSettingsError(undefined);
    try {
      const payload = await saveAiSettings(config);
      setConfig({ base_url: payload.base_url, model: payload.model, api_key: payload.api_key });
      onSettingsSaved?.();
      setSettingsOpen(false);
      setProbeNotice(undefined);
      if (returnToHeatmap) {
        setReturnToHeatmap(false);
        setHeatmapOpen(true);
      } else if (returnToExternal.current) {
        returnToExternal.current = false;
        requestAnimationFrame(() => (settingsReturnFocusRef?.current ?? moreTrigger.current)?.focus());
      } else restoreMoreFocus();
    } catch (error) {
      setSettingsError(String(error));
    } finally {
      setSettingsSaving(false);
    }
  }

  async function handleToggleRead() {
    if (readBusy || !writable) return;
    setReadBusy(true);
    try {
      await onToggleRead();
      setMoreOpen(false);
    } finally {
      setReadBusy(false);
    }
  }

  async function handleStart() {
    setHeatmapLoading(true);
    setHeatmapError(undefined);
    try {
      const snapshot = await startHeatmap(bookId, origin);
      setHeatmap(snapshot);
    } catch (error) {
      setHeatmapError(String(error));
    } finally {
      setHeatmapLoading(false);
    }
  }

  async function handleCancel() {
    setHeatmapLoading(true);
    try {
      setHeatmap(await cancelHeatmap());
    } catch (error) {
      setHeatmapError(String(error));
    } finally {
      setHeatmapLoading(false);
    }
  }

  function openSettings(fromHeatmap = false) {
    setMoreOpen(false);
    returnToExternal.current = false;
    setReturnToHeatmap(fromHeatmap);
    if (fromHeatmap) setHeatmapOpen(false);
    setSettingsOpen(true);
  }

  const currentChapterTitle = chapterTitle || chapterId;

  return (
    <>
      <Popover.Root open={moreOpen} onOpenChange={setMoreOpen}>
        <Popover.Trigger asChild>
          <Button ref={moreTrigger} aria-label="更多" title="更多" size="icon" variant="ghost">⋯</Button>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content className="layout-panel reader-more-menu" align="end" sideOffset={10}>
            <Button variant="ghost" onClick={() => { setMoreOpen(false); setHeatmapOpen(true); }}>章节热力图</Button>
            <Button variant="ghost" disabled={!writable || readBusy} onClick={() => void handleToggleRead()}>
              {isRead ? "撤销本章已读" : "标记本章已读"}
            </Button>
            <Button variant="ghost" onClick={() => openSettings()}>系统设置</Button>
            <Button variant="ghost" onClick={() => { setMoreOpen(false); setAboutOpen(true); }}>关于栖读</Button>
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>

      <Dialog.Root open={aboutOpen} onOpenChange={(open) => {
        setAboutOpen(open);
        if (!open) restoreMoreFocus();
      }}>
        <Dialog.Portal>
          <Dialog.Overlay className="catalog-overlay" />
          <Dialog.Content className="modal-panel reader-aux-dialog" aria-describedby={undefined}>
            <header className="reader-aux-heading">
              <Dialog.Title>关于栖读</Dialog.Title>
              <Dialog.Close asChild><Button aria-label="关闭关于栖读" size="icon" variant="ghost">×</Button></Dialog.Close>
            </header>
            <div className="dialog-stack">
              <AboutDetails />
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root open={settingsOpen} onOpenChange={(open) => {
        setSettingsOpen(open);
        if (!open && returnToHeatmap) {
          setReturnToHeatmap(false);
          setHeatmapOpen(true);
        } else if (!open && returnToExternal.current) {
          returnToExternal.current = false;
          requestAnimationFrame(() => (settingsReturnFocusRef?.current ?? moreTrigger.current)?.focus());
        } else if (!open) restoreMoreFocus();
      }}>
        <Dialog.Portal>
          <Dialog.Overlay className="catalog-overlay" />
          <Dialog.Content
            className="modal-panel reader-aux-dialog"
            aria-describedby={undefined}
            onCloseAutoFocus={(event) => event.preventDefault()}
          >
            <header className="reader-aux-heading">
              <Dialog.Title>系统设置 · AI 模型</Dialog.Title>
              <Dialog.Close asChild><Button aria-label="关闭 AI 模型设置" size="icon" variant="ghost">×</Button></Dialog.Close>
            </header>
            <div className="dialog-stack">
              <label className="dialog-field">API 基础地址
                <input aria-label="API 基础地址" value={config.base_url} disabled={settingsLoading || settingsSaving} placeholder="https://api.example.com/v1" onChange={(event) => {
                  setConfig({ ...config, base_url: event.target.value });
                  setProbeNotice(undefined);
                }} />
              </label>
              <label className="dialog-field">模型名称
                <input aria-label="模型名称" value={config.model} disabled={settingsLoading || settingsSaving} onChange={(event) => {
                  setConfig({ ...config, model: event.target.value });
                  setProbeNotice(undefined);
                }} />
              </label>
              <label className="dialog-field">API Key
                <input aria-label="API Key" type="password" autoComplete="new-password" value={config.api_key} disabled={settingsLoading || settingsSaving} onChange={(event) => {
                  setConfig({ ...config, api_key: event.target.value });
                  setProbeNotice(undefined);
                }} />
              </label>
              <p className="reader-aux-muted">连接测试只发送固定短句，不会发送小说正文。</p>
              {settingsError && <p role="alert">{settingsError}</p>}
              {probeNotice && <p role="status">{probeNotice}</p>}
              <div className="dialog-actions">
                <Button variant="ghost" disabled={settingsLoading || settingsSaving || probeRunning} onClick={() => void handleProbe()}>
                  {probeRunning ? "正在测试（不发送小说正文）…" : "测试连接（不发送小说正文）"}
                </Button>
                <Button disabled={settingsLoading || settingsSaving || probeRunning} onClick={() => void handleSaveSettings()}>
                  {settingsSaving ? "正在保存…" : "保存"}
                </Button>
              </div>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root open={heatmapOpen} onOpenChange={(open) => {
        setHeatmapOpen(open);
        if (!open) restoreMoreFocus();
      }}>
        <Dialog.Portal>
          <Dialog.Overlay className="catalog-overlay" />
          <Dialog.Content className="modal-panel reader-aux-dialog heatmap-dialog" aria-describedby={undefined}>
            <header className="reader-aux-heading">
              <Dialog.Title>章节热力图 · {bookTitle}</Dialog.Title>
              <Dialog.Close asChild><Button aria-label="关闭章节热力图" size="icon" variant="ghost">×</Button></Dialog.Close>
            </header>
            {heatmapError && <p role="alert">{heatmapError}</p>}
            {!heatmap?.configured ? (
              <div className="dialog-stack">
                <p>尚未配置 AI 模型。仅分析本机已有且已标记为已读的章节。</p>
                <Button onClick={() => openSettings(true)}>设置 AI 模型</Button>
              </div>
            ) : (
              <>
                <p className="reader-aux-muted">发送到：{heatmap.endpoint}</p>
                <p className="reader-aux-muted">完成 {heatmap.completed} · 跳过 {heatmap.skipped} · 失败 {heatmap.failed}</p>
                {heatmap.notice && <p role="status">{heatmap.notice}</p>}
                <ol className="heatmap-chapters">
                  {heatmap.chapters.map((item, index) => (
                    <li key={item.id}>
                      <Button variant="ghost" aria-label={`跳转到《${item.title}》`} onClick={() => {
                        setHeatmapOpen(false);
                        onJump(item.id);
                      }}>
                        <span className="heatmap-chapter-index">{index + 1}.</span>
                        <span className="heatmap-chapter-title">{item.title}</span>
                      </Button>
                      {item.status === "rated" && item.score ? (
                        <Button className={`heatmap-score heatmap-score-${item.score}`} aria-label={`张力 ${item.score}/5`} title={`张力 ${item.score}/5`} onClick={() => {
                          setHeatmapOpen(false);
                          onJump(item.id);
                        }}>张力 {item.score}/5</Button>
                      ) : <span className={`heatmap-status heatmap-status-${item.status}`}>{{
                        unread: "未读",
                        pending: "待分析",
                        missing: "缺正文",
                        rated: "已评分",
                        failed: "分析失败",
                        too_long: "正文过长，未分析",
                      }[item.status]}</span>}
                    </li>
                  ))}
                </ol>
                <div className="dialog-actions">
                  {heatmap.running ? (
                    <Button variant="ghost" disabled={heatmapLoading} onClick={() => void handleCancel()}>取消</Button>
                  ) : (
                    <Button disabled={heatmapLoading} onClick={() => void handleStart()}>{heatmapLoading ? "正在读取…" : "分析已读章节"}</Button>
                  )}
                  <Button variant="ghost" onClick={() => openSettings(true)}>AI 模型设置</Button>
                </div>
              </>
            )}
            {heatmapLoading && !heatmap && <p role="status">正在读取章节热力图…</p>}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
      <span className="sr-only" aria-live="polite">{currentChapterTitle}</span>
    </>
  );
}

export function AboutDetails() {
  return <>
    <p>栖读 · 私人的阅读时光</p>
    <p>版本：{version}</p>
    <p>隐私：书籍与阅读进度保存在本机。仅在你主动配置并运行章节热力图时，已读章节正文会发送到所选模型服务。</p>
    <p>快捷键：方向键切换章节；⌘/Ctrl+F 查找；F11 专注阅读；Esc 退出专注或关闭弹层。</p>
  </>;
}
