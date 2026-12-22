import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { RefreshCw, Sparkles, X } from "lucide-react";
import { Button } from "./components/ui/button";
import { pacingMeta } from "./chapter-summary-model";
import {
  type BookOrigin,
  type ChapterSummarySnapshot,
  chapterSummaryCancel,
  chapterSummaryStart,
  chapterSummaryState,
} from "./local-library";

type ChapterSummaryPanelProps = {
  bookId: string;
  chapterId: string;
  chapterIndex: number;
  chapterTitle: string;
  origin: BookOrigin;
  previousChapterId?: string;
  nextChapterId?: string;
  refreshSignal: number;
  primaryActionRef?: RefObject<HTMLButtonElement | null>;
  onOpenSettings: () => void;
  onOpenCatalog: () => void;
  onSelectChapter: (chapterId: string) => void;
  onClose: () => void;
};

export function ChapterSummaryPanel({
  bookId,
  chapterId,
  chapterIndex,
  chapterTitle,
  origin,
  previousChapterId,
  nextChapterId,
  refreshSignal,
  primaryActionRef,
  onOpenSettings,
  onOpenCatalog,
  onSelectChapter,
  onClose,
}: ChapterSummaryPanelProps) {
  const [snapshot, setSnapshot] = useState<ChapterSummarySnapshot>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const requestSeq = useRef(0);
  const actionSeq = useRef(0);
  const handledRefreshSignal = useRef(refreshSignal);
  const panelRef = useRef<HTMLElement>(null);

  const loadState = useCallback(
    async (restoreFocus = false) => {
      if (!isTauri()) {
        setError("本章总结仅在桌面应用中可用");
        return;
      }
      const seq = ++requestSeq.current;
      try {
        const next = await chapterSummaryState(bookId, chapterId, origin);
        if (seq !== requestSeq.current) return;
        setSnapshot(next);
        setError(undefined);
        if (restoreFocus) {
          requestAnimationFrame(() => {
            if (
              !document.querySelector('[role="dialog"]') &&
              (document.activeElement === document.body ||
                panelRef.current?.contains(document.activeElement))
            ) {
              primaryActionRef?.current?.focus();
            }
          });
        }
      } catch (err) {
        if (seq !== requestSeq.current) return;
        setError(String(err));
      }
    },
    [bookId, chapterId, origin, primaryActionRef],
  );

  useEffect(() => {
    actionSeq.current += 1;
    setBusy(false);
    setSnapshot(undefined);
    setError(undefined);
    void loadState(false);
    return () => {
      requestSeq.current += 1;
      actionSeq.current += 1;
    };
  }, [loadState]);

  useEffect(() => {
    if (refreshSignal === handledRefreshSignal.current) return;
    handledRefreshSignal.current = refreshSignal;
    setError(undefined);
    void loadState(true);
  }, [refreshSignal, loadState]);

  useEffect(() => {
    if (!snapshot?.running || busy) return;
    let inFlight = false;
    const timer = window.setInterval(() => {
      if (inFlight) return;
      inFlight = true;
      void loadState(false).finally(() => {
        inFlight = false;
      });
    }, 250);
    return () => window.clearInterval(timer);
  }, [snapshot?.running, busy, loadState]);

  async function handleGenerate(force: boolean) {
    const seq = ++requestSeq.current;
    const act = ++actionSeq.current;
    setBusy(true);
    setError(undefined);
    try {
      const next = await chapterSummaryStart(bookId, chapterId, origin, force);
      if (seq !== requestSeq.current) return;
      setSnapshot(next);
    } catch (err) {
      if (seq !== requestSeq.current) return;
      setError(String(err));
    } finally {
      if (act === actionSeq.current) setBusy(false);
    }
  }

  async function handleCancel() {
    const seq = ++requestSeq.current;
    const act = ++actionSeq.current;
    setBusy(true);
    try {
      const next = await chapterSummaryCancel();
      if (seq !== requestSeq.current) return;
      if (next && next.book_id === bookId && next.chapter_id === chapterId) {
        setSnapshot(next);
      } else {
        await loadState(false);
      }
    } catch (err) {
      if (seq !== requestSeq.current) return;
      setError(String(err));
    } finally {
      if (act === actionSeq.current) setBusy(false);
    }
  }

  const summary = snapshot?.summary ?? undefined;
  const badge = summary ? pacingMeta(summary.pacing) : undefined;

  return (
    <aside ref={panelRef} className="summary-panel" aria-label="本章总结">
      <header className="summary-panel-header">
        <div className="summary-panel-title-group">
          <p className="eyebrow">第 {chapterIndex + 1} 章 · 本章总结</p>
          <h2>{chapterTitle}</h2>
        </div>
        <Button variant="ghost" size="icon" aria-label="关闭本章总结" title="关闭本章总结" onClick={onClose}>
          <X />
        </Button>
      </header>

      <div className="summary-panel-body">
        {error && <p role="alert" className="summary-alert">{error}</p>}

        {!snapshot && !error && <p role="status" className="reader-aux-muted">正在读取总结状态…</p>}

        {snapshot && !snapshot.configured && (
          <div className="summary-empty-state">
            <p className="reader-aux-muted">请先配置 AI 模型连接信息，再按需生成当前章节速览。</p>
            <Button ref={primaryActionRef} onClick={onOpenSettings}>前往系统设置</Button>
          </div>
        )}

        {snapshot?.configured && (
          <>
            {snapshot.endpoint && (
              <p className="summary-endpoint">模型端点：{snapshot.endpoint}</p>
            )}

            {snapshot.status === "failed" && snapshot.notice && (
              <p role="alert" className="summary-alert">{snapshot.notice}</p>
            )}
            {snapshot.status !== "failed" &&
              snapshot.notice &&
              (Boolean(summary) || (snapshot.status !== "missing" && snapshot.status !== "too_long")) && (
                <p role="status" className="reader-aux-muted">{snapshot.notice}</p>
              )}

            {snapshot.running && (
              <div className="summary-running-bar" role="status">
                <span>正在提炼本章脉络…</span>
                <Button variant="ghost" disabled={busy} onClick={() => void handleCancel()}>取消</Button>
              </div>
            )}

            {summary ? (
              <div className="summary-card">
                <div className="summary-card-top">
                  {badge && (
                    <span className={`summary-pacing summary-pacing-${summary.pacing} ${badge.className}`}>
                      {badge.label}
                    </span>
                  )}
                  {!snapshot.running && (
                    <Button
                      ref={primaryActionRef}
                      variant="ghost"
                      disabled={busy}
                      onClick={() => void handleGenerate(true)}
                    >
                      <RefreshCw /> 重新生成
                    </Button>
                  )}
                </div>

                <p className="summary-headline">{summary.headline}</p>

                <section className="summary-section" aria-label="关键事件">
                  <h3>关键事件</h3>
                  <ul className="summary-events">
                    {summary.events.map((event, idx) => (
                      <li key={idx}>{event}</li>
                    ))}
                  </ul>
                </section>

                {summary.characters.length > 0 && (
                  <section className="summary-section" aria-label="出场人物动向">
                    <h3>出场人物动向</h3>
                    <ul className="summary-characters">
                      {summary.characters.map((char, idx) => (
                        <li key={idx}>
                          <strong>{char.name}</strong>
                          <span>{char.action}</span>
                        </li>
                      ))}
                    </ul>
                  </section>
                )}
              </div>
            ) : !snapshot.running ? (
              <div className="summary-empty-state">
                {snapshot.status === "missing" ? (
                  <p role="status" className="reader-aux-muted">
                    {snapshot.notice || "当前章节缺少本地或离线缓存正文，请先加载章节。"}
                  </p>
                ) : snapshot.status === "too_long" ? (
                  <p role="status" className="reader-aux-muted">
                    {snapshot.notice || "本章正文超过 48 KiB 上限，暂不支持生成总结。"}
                  </p>
                ) : (
                  <>
                    <p className="reader-aux-muted">点击下方按钮提炼本章核心梗概、关键事件与人物动向（将把本章正文发送至已配置端点）。</p>
                    <Button ref={primaryActionRef} disabled={busy} onClick={() => void handleGenerate(false)}>
                      <Sparkles /> {snapshot.status === "failed" ? "重试生成" : "生成本章总结"}
                    </Button>
                  </>
                )}
              </div>
            ) : null}
          </>
        )}
      </div>

      <footer className="summary-panel-footer" aria-label="快捷切章">
        <Button
          variant="ghost"
          disabled={!previousChapterId}
          onClick={() => previousChapterId && onSelectChapter(previousChapterId)}
        >
          上一章
        </Button>
        <Button variant="ghost" onClick={onOpenCatalog}>
          目录
        </Button>
        <Button
          variant="ghost"
          disabled={!nextChapterId}
          onClick={() => nextChapterId && onSelectChapter(nextChapterId)}
        >
          下一章
        </Button>
      </footer>
    </aside>
  );
}
