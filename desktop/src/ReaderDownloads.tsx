import { type RefObject, useEffect, useId, useRef, useState } from "react";
import { Dialog, Popover } from "radix-ui";
import { Download } from "lucide-react";
import { Button } from "./components/ui/button";
import {
  type BookSource,
  type DownloadSnapshot,
  type DownloadRetryRequest,
  type VoiceOption,
  pickAudioExportFile,
  pickAudioExportFolder,
  startBookAudioExport,
  startChapterAudioExport,
  startTxtExport,
  pickTxtExportFile,
  suggestedChapterMp3Path,
  suggestedTxtPath,
} from "./local-library";

export type Mp3ExportDialogMode = "chapter" | "book" | null;

type MenuProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  triggerRef?: RefObject<HTMLButtonElement | null>;
  writable: boolean;
  origin: BookSource;
  chapterReady: boolean;
  bookReady: boolean;
  supportedAudio: boolean;
  taskRunning: boolean;
  savingChapter: boolean;
  onDownloadChapterText: () => void;
  onOpenChapterAudio: () => void;
  onDownloadBookText: () => void;
  onOpenBookAudio: () => void;
  onOpenChapterTxt: () => void;
  onOpenBookTxt: () => void;
};

export function DownloadMenuPopover({
  open,
  onOpenChange,
  triggerRef,
  writable,
  origin,
  chapterReady,
  bookReady,
  supportedAudio,
  taskRunning,
  savingChapter,
  onDownloadChapterText,
  onOpenChapterAudio,
  onDownloadBookText,
  onOpenBookAudio,
  onOpenChapterTxt,
  onOpenBookTxt,
}: MenuProps) {
  const isLocal = origin === "local";
  return (
    <Popover.Root open={open} onOpenChange={onOpenChange}>
      <Popover.Trigger asChild>
        <Button ref={triggerRef} aria-label="下载" title="下载与导出" size="icon" variant="ghost">
          <Download />
        </Button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content className="layout-panel download-menu-panel" align="end" sideOffset={10}>
          <Button
            variant="ghost"
            disabled={!writable || isLocal || !chapterReady || savingChapter}
            onClick={() => {
              onOpenChange(false);
              onDownloadChapterText();
            }}
          >
            {isLocal ? "本地正文已可离线阅读" : "下载本章正文"}
          </Button>
          <Button variant="ghost" disabled={!writable || !chapterReady || taskRunning} onClick={() => { onOpenChange(false); onOpenChapterTxt(); }}>
            导出本章 TXT
          </Button>
          {supportedAudio && (
            <Button
              variant="ghost"
              disabled={!writable || !chapterReady || taskRunning}
              onClick={() => {
                onOpenChange(false);
                onOpenChapterAudio();
              }}
            >
              导出本章听书 MP3
            </Button>
          )}
          <hr className="download-menu-divider" />
          <Button
            variant="ghost"
            disabled={!writable || isLocal || !bookReady || taskRunning}
            onClick={() => {
              onOpenChange(false);
              onDownloadBookText();
            }}
          >
            下载整本正文
          </Button>
          <Button variant="ghost" disabled={!writable || !bookReady || taskRunning} onClick={() => { onOpenChange(false); onOpenBookTxt(); }}>
            导出整本 TXT
          </Button>
          {supportedAudio && (
            <Button
              variant="ghost"
              disabled={!writable || !bookReady || taskRunning}
              onClick={() => {
                onOpenChange(false);
                onOpenBookAudio();
              }}
            >
              导出整本听书 MP3
            </Button>
          )}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

type TxtDialogProps = Omit<Pick<DialogProps, "mode" | "onClose" | "returnFocusRef" | "bookId" | "bookTitle" | "chapterId" | "chapterTitle" | "origin" | "defaultDir" | "beforeStart" | "onStarted">, "onStarted"> & {
  onStarted: (snap: DownloadSnapshot, request: DownloadRetryRequest) => void;
};

export function TxtExportDialog({ mode, onClose, returnFocusRef, bookId, bookTitle, chapterId, chapterTitle, origin, defaultDir, beforeStart, onStarted }: TxtDialogProps) {
  const [target, setTarget] = useState("");
  const [busy, setBusy] = useState(false);
  const [browsing, setBrowsing] = useState(false);
  const [error, setError] = useState<string>();
  const inputId = useId();
  const browseSession = useRef(0);
  useEffect(() => {
    browseSession.current += 1;
    setBrowsing(false);
    if (!mode) return;
    setTarget(suggestedTxtPath(defaultDir, mode === "chapter" ? chapterTitle : bookTitle));
    setError(undefined);
  }, [mode, defaultDir, chapterTitle, bookTitle]);

  async function browse() {
    if (!mode || busy || browsing) return;
    const session = ++browseSession.current;
    setBrowsing(true);
    setError(undefined);
    try {
      const picked = await pickTxtExportFile(mode === "chapter" ? chapterTitle : bookTitle);
      if (browseSession.current === session && picked) setTarget(picked);
    } catch (err) {
      if (browseSession.current === session) setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (browseSession.current === session) setBrowsing(false);
    }
  }

  async function submit() {
    if (!mode || busy || browsing || !target.trim()) return;
    setBusy(true);
    setError(undefined);
    try {
      await beforeStart?.();
      const request = { book_id: bookId, chapter_id: mode === "chapter" ? chapterId : null, origin, path: target.trim() };
      const snap = await startTxtExport(request);
      onStarted(snap, { kind: "txt_export", request });
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog.Root open={mode !== null} onOpenChange={(open) => { if (!open && !busy) onClose(); }}>
      <Dialog.Portal>
        <Dialog.Overlay className="catalog-overlay" />
        <Dialog.Content className="modal-panel mp3-export-dialog" onCloseAutoFocus={(event) => {
          if (returnFocusRef?.current) { event.preventDefault(); returnFocusRef.current.focus(); }
        }}>
          <Dialog.Title>{mode === "chapter" ? "导出本章 TXT" : "导出整本 TXT"}</Dialog.Title>
          <Dialog.Description className="bookmark-hint">
            {mode === "book" && origin !== "local" ? "缺失的章节将联网获取并保留在离线缓存中。" : "导出为 UTF-8 文本文件，不会覆盖已有文件。"}
          </Dialog.Description>
          <form className="dialog-stack" onSubmit={(event) => { event.preventDefault(); void submit(); }}>
            <div className="dialog-field">
              <label htmlFor={inputId}>TXT 保存路径</label>
              <div className="dialog-row">
                <input id={inputId} type="text" value={target} disabled={busy || browsing} onChange={(event) => setTarget(event.target.value)} />
                <Button type="button" variant="secondary" disabled={busy || browsing} onClick={() => void browse()}>
                  浏览…
                </Button>
              </div>
              <span className="bookmark-hint">请输入完整的 .txt 文件路径。</span>
            </div>
            {error && <p role="alert" className="save-error">{error}</p>}
            <div className="dialog-actions">
              <Button type="submit" disabled={busy || browsing || !target.trim()}>{busy ? "正在启动…" : "开始导出"}</Button>
              <Button type="button" variant="ghost" disabled={busy || browsing} onClick={onClose}>取消</Button>
            </div>
          </form>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

type DialogProps = {
  mode: Mp3ExportDialogMode;
  onClose: () => void;
  returnFocusRef?: RefObject<HTMLButtonElement | null>;
  bookId: string;
  bookTitle: string;
  chapterId: string;
  chapterTitle: string;
  chapterCount: number;
  origin: BookSource;
  defaultDir: string;
  voices: VoiceOption[];
  defaultVoice: string;
  beforeStart?: () => Promise<void>;
  onStarted: (snap: DownloadSnapshot, request: DownloadRetryRequest) => void;
};

const FALLBACK_VOICES: VoiceOption[] = [
  { id: "xiaoxiao", label: "晓晓" },
  { id: "xiaoyi", label: "晓伊" },
  { id: "yunxi", label: "云希" },
  { id: "yunjian", label: "云健" },
  { id: "yunxia", label: "云夏" },
  { id: "yunyang", label: "云扬" },
];

export function Mp3ExportDialog({
  mode,
  onClose,
  returnFocusRef,
  bookId,
  bookTitle,
  chapterId,
  chapterTitle,
  chapterCount,
  origin,
  defaultDir,
  voices,
  defaultVoice,
  beforeStart,
  onStarted,
}: DialogProps) {
  const options = voices.length ? voices : FALLBACK_VOICES;
  const [voice, setVoice] = useState(defaultVoice);
  const [target, setTarget] = useState("");
  const [busy, setBusy] = useState(false);
  const [browsing, setBrowsing] = useState(false);
  const [error, setError] = useState<string>();
  const browseSession = useRef(0);
  const voiceSelectId = useId();
  const targetInputId = useId();

  useEffect(() => {
    browseSession.current += 1;
    setBrowsing(false);
    if (!mode) return;
    setVoice(defaultVoice);
    setError(undefined);
    setBusy(false);
    if (mode === "chapter") {
      setTarget(suggestedChapterMp3Path(defaultDir, chapterTitle));
    } else {
      setTarget(defaultDir);
    }
    return () => {
      browseSession.current += 1;
    };
  }, [mode, defaultVoice, defaultDir, chapterTitle]);

  const voiceLabel = options.find((item) => item.id === voice)?.label ?? "晓晓";
  const isChapter = mode === "chapter";
  const locked = busy || browsing;

  async function handleBrowse() {
    if (locked || !mode) return;
    const session = ++browseSession.current;
    setBrowsing(true);
    setError(undefined);
    try {
      const picked = isChapter
        ? await pickAudioExportFile(chapterTitle)
        : await pickAudioExportFolder();
      if (browseSession.current === session && picked) setTarget(picked);
    } catch (err) {
      if (browseSession.current === session) {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (browseSession.current === session) setBrowsing(false);
    }
  }

  async function handleSubmit() {
    if (!mode || locked || !target.trim()) return;
    setBusy(true);
    setError(undefined);
    try {
      if (beforeStart) await beforeStart();
      const request: DownloadRetryRequest = isChapter
        ? {
            kind: "chapter_audio",
            request: { book_id: bookId, chapter_id: chapterId, origin, path: target.trim(), voice },
          }
        : {
            kind: "book_audio",
            request: { book_id: bookId, origin, folder: target.trim(), voice },
          };
      const snap = request.kind === "chapter_audio"
        ? await startChapterAudioExport(request.request)
        : await startBookAudioExport(request.request);
      onStarted(snap, request);
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog.Root
      open={mode !== null}
      onOpenChange={(next) => {
        if (!next && !locked) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="catalog-overlay" />
        <Dialog.Content
          className="modal-panel mp3-export-dialog"
          onCloseAutoFocus={(event) => {
            if (returnFocusRef?.current) {
              event.preventDefault();
              returnFocusRef.current.focus();
            }
          }}
        >
          <Dialog.Title>{isChapter ? "导出听书 MP3" : "整本下载"}</Dialog.Title>
          <Dialog.Description className="bookmark-hint">
            {isChapter
              ? `使用「${voiceLabel}」从本章开头合成，需要联网。`
              : `《${bookTitle}》· ${chapterCount} 章 · ${voiceLabel}。每章生成一个 MP3，需要联网。选择同一目录和音色可继续未完成的导出。`}
          </Dialog.Description>
          <form
            className="dialog-stack"
            onSubmit={(event) => {
              event.preventDefault();
              if (!locked && target.trim()) void handleSubmit();
            }}
          >
            <div className="dialog-field">
              <label htmlFor={voiceSelectId}>朗读音色</label>
              <select
                id={voiceSelectId}
                aria-label="导出朗读音色"
                value={voice}
                disabled={locked}
                onChange={(event) => setVoice(event.target.value)}
              >
                {options.map((opt) => (
                  <option key={opt.id} value={opt.id}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </div>
            <div className="dialog-field">
              <label htmlFor={targetInputId}>{isChapter ? "保存到（完整路径）" : "保存到（文件夹路径）"}</label>
              <div className="dialog-row">
                <input
                  id={targetInputId}
                  aria-label={isChapter ? "保存到（完整路径）" : "保存到（文件夹路径）"}
                  type="text"
                  value={target}
                  disabled={locked}
                  onChange={(event) => setTarget(event.target.value)}
                />
                <Button type="button" variant="secondary" disabled={locked} onClick={() => void handleBrowse()}>
                  浏览…
                </Button>
              </div>
            </div>
            {error && (
              <p role="alert" className="save-error">
                {error}
              </p>
            )}
            <div className="dialog-actions">
              <Button type="submit" disabled={locked || !target.trim()}>
                {busy ? "正在启动…" : "开始导出"}
              </Button>
              <Button type="button" variant="ghost" disabled={locked} onClick={onClose}>
                取消
              </Button>
            </div>
          </form>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

type TaskBarProps = {
  task: DownloadSnapshot;
  chapterNotice?: { text: string; error?: boolean };
  onCancel: () => void;
  onDismiss: () => void;
  onClearNotice: () => void;
};

export function DownloadTaskBar({
  task,
  chapterNotice,
  onCancel,
  onDismiss,
  onClearNotice,
}: TaskBarProps) {
  if (task.status === "idle" && !chapterNotice) return null;

  const isChapterAudio = task.kind === "chapter_audio";
  const cancelLabel = task.cancelling
    ? "正在取消…"
    : isChapterAudio
      ? "取消导出"
      : "取消任务";

  return (
    <section className="download-task-bar" aria-label="下载与导出任务">
      {task.status === "running" && (
        <div className="download-task-row">
          {task.total === 0 ? (
            <span>{isChapterAudio ? "正在准备导出…" : "正在准备…"}</span>
          ) : (
            <>
              <span>
                {task.book_title ? `《${task.book_title}》 ` : ""}
                {task.done} / {task.total} {task.unit}
              </span>
              <progress
                className="download-progress"
                value={task.done}
                max={Math.max(task.total, 1)}
              />
            </>
          )}
          <Button variant="secondary" disabled={task.cancelling} onClick={onCancel}>
            {cancelLabel}
          </Button>
        </div>
      )}
      {task.status === "finished" && (
        <div className="download-task-row">
          <span>{task.message}</span>
          <Button variant="ghost" onClick={onDismiss}>
            关闭
          </Button>
        </div>
      )}
      {(task.status === "cancelled" || task.status === "failed") && (
        <div className="download-task-row">
          <span role="alert" className="save-error">
            {isChapterAudio || task.kind === "txt_export"
              ? task.error
              : `${task.error}\n可重新开始任务，继续未完成的章节。`}
          </span>
          <Button variant="ghost" onClick={onDismiss}>
            关闭
          </Button>
        </div>
      )}
      {chapterNotice && (
        <div className="download-task-row">
          <span
            role={chapterNotice.error ? "alert" : undefined}
            className={chapterNotice.error ? "save-error" : undefined}
          >
            {chapterNotice.text}
          </span>
          <Button variant="ghost" onClick={onClearNotice}>
            关闭
          </Button>
        </div>
      )}
    </section>
  );
}

type TaskCenterProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  task: DownloadSnapshot;
  retryAvailable: boolean;
  retryError?: string;
  onCancel: () => void;
  onRetry: () => void;
  onDismiss: () => void;
};

export function DownloadTaskCenter({
  open,
  onOpenChange,
  task,
  retryAvailable,
  retryError,
  onCancel,
  onRetry,
  onDismiss,
}: TaskCenterProps) {
  const active = task.status === "running";
  const completed = task.status === "finished";
  const failed = task.status === "failed" || task.status === "cancelled";
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="catalog-overlay" />
        <Dialog.Content className="modal-panel download-task-center">
          <Dialog.Title>下载任务中心</Dialog.Title>
          <Dialog.Description className="bookmark-hint">
            任务使用现有下载状态；整本正文和听书任务可在取消或失败后重新开始并接续已有进度。
          </Dialog.Description>
          {task.status === "idle" && <p role="status">当前没有下载或导出任务。</p>}
          {active && (
            <section aria-label="当前下载任务">
              <p>{task.book_title ? `《${task.book_title}》` : "正在准备任务"}{task.kind ? ` · ${task.kind === "book_audio" ? "整本听书" : task.kind === "book_text" ? "整本正文" : task.kind === "txt_export" ? "TXT 导出" : "章节听书"}` : ""}</p>
              {task.total > 0 ? (
                <div className="task-center-progress">
                  <span>{task.done} / {task.total} {task.unit}</span>
                  <progress value={task.done} max={Math.max(task.total, 1)} />
                </div>
              ) : <p role="status">正在准备…</p>}
              <Button variant="secondary" disabled={task.cancelling} onClick={onCancel}>
                {task.cancelling ? "正在取消…" : "取消任务"}
              </Button>
            </section>
          )}
          {completed && (
            <p role="status" className="task-center-message">{task.message ?? "任务已完成。"}</p>
          )}
          {failed && (
            <section>
              <p role="alert" className="save-error">{task.error ?? "任务失败。"}</p>
              {task.kind !== "chapter_audio" && task.kind !== "txt_export" && (
                <p className="bookmark-hint">重新开始会保留已完成的章节，并继续未完成部分。</p>
              )}
              {retryAvailable && <Button onClick={onRetry}>重新开始任务</Button>}
              {!retryAvailable && <p className="bookmark-hint">无法重试此任务：原始任务参数在本次运行中不可用。</p>}
            </section>
          )}
          {retryError && <p role="alert" className="save-error">{retryError}</p>}
          <div className="dialog-actions">
            {(completed || failed) && <Button variant="ghost" onClick={onDismiss}>清除任务</Button>}
            <Button variant="ghost" onClick={() => onOpenChange(false)}>关闭</Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
