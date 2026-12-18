import { X } from "lucide-react";
import { Button } from "./components/ui/button";
import type { ReadAloudSnapshot, SleepTimerMode, VoiceOption } from "./local-library";

type Props = {
  open: boolean;
  voices: VoiceOption[];
  voice: string;
  speed: number;
  follow: boolean;
  canStart: boolean;
  starting: boolean;
  state: ReadAloudSnapshot;
  onVoiceChange: (voice: string) => void;
  onSpeedChange: (speed: number) => void;
  onFollowChange: (follow: boolean) => void;
  onStart: () => void;
  onTogglePause: () => void;
  onSleepTimerChange: (timer: SleepTimerMode) => void;
  onStop: () => void;
  onClose: () => void;
};

function formatTimerBadge(timer: SleepTimerMode, remainingSecs?: number): string | undefined {
  if (remainingSecs !== undefined) {
    const minutes = String(Math.floor(remainingSecs / 60)).padStart(2, "0");
    const seconds = String(remainingSecs % 60).padStart(2, "0");
    return `定时 ${minutes}:${seconds}`;
  }
  if (timer === "chapter_end") return "定时：本章结束";
  return undefined;
}

export function ReaderAloud({
  open,
  voices,
  voice,
  speed,
  follow,
  canStart,
  starting,
  state,
  onVoiceChange,
  onSpeedChange,
  onFollowChange,
  onStart,
  onTogglePause,
  onSleepTimerChange,
  onStop,
  onClose,
}: Props) {
  if (!open) return null;
  const active = state.status !== "idle";
  const statusLabel =
    state.status === "loading"
      ? "正在生成语音…"
      : state.status === "playing"
        ? "正在朗读"
        : state.status === "paused"
          ? "朗读已暂停"
          : undefined;
  const timerBadge = active ? formatTimerBadge(state.sleep_timer, state.sleep_remaining_secs) : undefined;

  return (
    <section className="reader-aloud" aria-label="听书控制">
      <div className="aloud-controls">
        <label className="aloud-field">
          <span>朗读声音</span>
          <select
            aria-label="朗读声音"
            title="切换后用新声音重读当前小段"
            value={voice}
            onChange={(event) => onVoiceChange(event.target.value)}
          >
            {voices.map((option) => (
              <option key={option.id} value={option.id}>
                {option.label}
              </option>
            ))}
          </select>
        </label>
        <label className="aloud-checkbox">
          <input
            aria-label="跟读滚动"
            type="checkbox"
            checked={follow}
            onChange={(event) => onFollowChange(event.target.checked)}
          />
          跟读滚动
        </label>
        <label className="aloud-field">
          <span>朗读速度</span>
          <select
            aria-label="朗读速度"
            title="切换后从当前小段开头按新速度重读"
            value={speed}
            disabled={starting}
            onChange={(event) => onSpeedChange(Number(event.target.value))}
          >
            {[0.5, 0.75, 1, 1.25, 1.5, 1.75, 2].map((rate) => (
              <option key={rate} value={rate}>{rate.toFixed(2).replace(/0+$/, "").replace(/\.$/, "")}x</option>
            ))}
          </select>
        </label>
        {active ? (
          <>
            {statusLabel && <span className="aloud-status" role="status">{statusLabel}</span>}
            <Button variant="secondary" disabled={starting} onClick={onTogglePause}>
              {state.status === "paused" ? "继续" : "暂停"}
            </Button>
            <label className="aloud-field">
              <span>定时停止</span>
              <select
                aria-label="定时停止"
                disabled={starting}
                value={state.sleep_timer}
                onChange={(event) => onSleepTimerChange(event.target.value as SleepTimerMode)}
              >
                <option value="off">关闭定时</option>
                <option value="minutes15">15 分钟后</option>
                <option value="minutes30">30 分钟后</option>
                <option value="chapter_end">本章结束</option>
              </select>
            </label>
            {timerBadge && <span className="aloud-timer" role="status">{timerBadge}</span>}
            <Button variant="ghost" onClick={onStop}>停止</Button>
          </>
        ) : (
          <>
            <Button disabled={starting || !canStart} onClick={onStart}>开始朗读</Button>
            <Button aria-label="关闭听书栏" title="关闭听书栏" size="icon" variant="ghost" onClick={onClose}>
              <X />
            </Button>
          </>
        )}
      </div>
      {state.error && <p className="aloud-error" role="alert">{state.error}</p>}
    </section>
  );
}
