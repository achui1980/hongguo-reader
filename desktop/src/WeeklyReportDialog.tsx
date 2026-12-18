import { useEffect, useRef, useState, type RefObject } from "react";
import { X } from "lucide-react";
import { Dialog } from "radix-ui";
import { Button } from "./components/ui/button";
import { readWeeklyReport, type WeeklyReportPayload } from "./local-library";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  returnFocusRef?: RefObject<HTMLButtonElement | null>;
};

export function WeeklyReportDialog({ open, onOpenChange, returnFocusRef }: Props) {
  const [previousWeek, setPreviousWeek] = useState(false);
  const [state, setState] = useState<{
    loading: boolean;
    report?: WeeklyReportPayload;
    error?: string;
  }>({ loading: false });
  const generation = useRef(0);

  function fetchWeek(prev: boolean) {
    const version = ++generation.current;
    setState((current) => ({ loading: true, report: current.report?.previous_week === prev ? current.report : undefined }));
    void readWeeklyReport(prev)
      .then((report) => {
        if (generation.current === version) {
          setState({ loading: false, report });
        }
      })
      .catch((err) => {
        if (generation.current === version) {
          setState({ loading: false, error: err instanceof Error ? err.message : String(err) });
        }
      });
  }

  useEffect(() => {
    if (!open) {
      generation.current += 1;
      return;
    }
    setPreviousWeek(false);
    fetchWeek(false);
  }, [open]);

  function selectWeek(prev: boolean) {
    if (prev === previousWeek && !state.error) return;
    setPreviousWeek(prev);
    fetchWeek(prev);
  }

  const maxDayMs = Math.max(
    1,
    ...(state.report?.days.map((day) => day.total_ms) ?? [1]),
  );

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="catalog-overlay" />
        <Dialog.Content
          className="modal-panel weekly-report-modal"
          aria-describedby={undefined}
          onCloseAutoFocus={(event) => {
            if (returnFocusRef?.current) {
              event.preventDefault();
              returnFocusRef.current.focus();
            }
          }}
        >
          <header className="weekly-report-header">
            <Dialog.Title>阅读周报</Dialog.Title>
            <Dialog.Close asChild>
              <Button aria-label="关闭周报" size="icon" variant="ghost">
                <X />
              </Button>
            </Dialog.Close>
          </header>

          <div className="dialog-stack">
            <div className="weekly-week-tabs" role="group" aria-label="周报周期">
              <Button
                variant="ghost"
                aria-pressed={!previousWeek}
                onClick={() => selectWeek(false)}
              >
                本周
              </Button>
              <Button
                variant="ghost"
                aria-pressed={previousWeek}
                onClick={() => selectWeek(true)}
              >
                上周
              </Button>
            </div>

            {state.error ? (
              <div className="weekly-report-error">
                <p role="alert" className="save-error">{state.error}</p>
                <Button onClick={() => fetchWeek(previousWeek)}>重试</Button>
              </div>
            ) : state.loading && !state.report ? (
              <p role="status" className="weekly-report-meta">正在读取阅读周报…</p>
            ) : state.report ? (
              <>
                <p className="weekly-report-range">
                  {state.report.start_date} 至 {state.report.end_date}
                </p>
                <div className="weekly-report-summary">
                  <p className="weekly-report-total">总时长 {state.report.total_label}</p>
                  <p className="weekly-report-meta">阅读天数 {state.report.active_days} 天</p>
                  <p className="weekly-report-meta">
                    阅读 {state.report.reading_label} · 朗读 {state.report.listening_label}
                  </p>
                  {state.report.active_days === 0 && (
                    <p role="status" className="weekly-report-empty">暂无记录</p>
                  )}
                </div>

                <ol className="weekly-day-list" aria-label="每日时长">
                  {state.report.days.map((day) => (
                    <li key={day.date}>
                      <span className="weekly-day-name">{day.weekday}</span>
                      <span className="weekly-day-date">{day.date_mm_dd}</span>
                      <span className="weekly-day-bar" aria-hidden="true">
                        <span
                          style={{
                            width: day.total_ms > 0 ? `${Math.max(6, Math.round((day.total_ms / maxDayMs) * 100))}%` : "0%",
                          }}
                        />
                      </span>
                      <span className="weekly-day-duration">{day.total_label}</span>
                    </li>
                  ))}
                </ol>

                {state.report.books.length > 0 && (
                  <section className="weekly-book-section" aria-label="阅读书籍明细">
                    <h3>{previousWeek ? "上周书籍" : "本周书籍"}</h3>
                    <ul className="weekly-book-list">
                      {state.report.books.map((book) => (
                        <li key={book.book_id}>
                          <span>{book.title || "未命名书籍"} · {book.total_label}</span>
                        </li>
                      ))}
                    </ul>
                  </section>
                )}
              </>
            ) : null}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
