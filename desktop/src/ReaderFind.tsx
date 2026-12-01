import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowDown, ArrowUp, X } from "lucide-react";
import { Button } from "./components/ui/button";
import { cancelBookFind, findInBook, type FindHit, type FindReport, type LocalChapter } from "./local-library";
import { findMatches, stepMatch, type TextMatch } from "./text-find";

type Props = {
  bookId: string;
  chapter?: LocalChapter;
  allowBookSearch?: boolean;
  open: boolean;
  focusKey: number;
  jumpError?: string;
  onClose: () => void;
  onLocate: (match: TextMatch | undefined) => void;
  onJump: (hit: FindHit, query: string) => void;
};

export function ReaderFind({ bookId, chapter, allowBookSearch = true, open, focusKey, jumpError, onClose, onLocate, onJump }: Props) {
  const [query, setQuery] = useState("");
  const [across, setAcross] = useState(false);
  const [selected, setSelected] = useState(-1);
  const [state, setState] = useState<{ busy?: boolean; report?: FindReport; error?: string; cancelled?: boolean }>({});
  const input = useRef<HTMLInputElement>(null);
  const generation = useRef(0);
  const pending = useRef(false);
  const matches = useMemo(() => findMatches(chapter?.chapter_text ?? "", query), [chapter?.chapter_text, query]);

  function invalidate() {
    generation.current += 1;
    if (pending.current) void cancelBookFind().catch(() => {});
    pending.current = false;
    setState({});
  }
  useEffect(() => {
    if (open) { input.current?.focus(); input.current?.select(); }
    else { setQuery(""); setSelected(-1); invalidate(); }
  }, [open, focusKey]);
  useEffect(() => { setSelected(-1); }, [chapter?.chapter_id, query]);
  useEffect(() => { if (!allowBookSearch && across) { invalidate(); setAcross(false); } }, [allowBookSearch, across]);
  useEffect(() => () => {
    generation.current += 1;
    if (pending.current) void cancelBookFind().catch(() => {});
  }, []);

  function move(direction: 1 | -1) {
    const index = stepMatch(selected, matches.length, direction);
    setSelected(index);
    onLocate(matches[index]);
  }
  async function search() {
    if (!query.trim()) return;
    const version = ++generation.current;
    pending.current = true;
    setState({ busy: true });
    try {
      const report = await findInBook(bookId, query.trim());
      if (version === generation.current) setState({ report });
    } catch (error) {
      if (version === generation.current) setState({ error: `跨章节搜索失败：${String(error)}` });
    } finally { if (version === generation.current) pending.current = false; }
  }

  if (!open) return null;
  return <section className="reader-find" aria-label="正文查找" onKeyDown={(event) => {
    if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); onClose(); }
  }}>
    <div className="find-controls">
      <div className="find-modes">
        <Button variant="ghost" aria-pressed={!across} onClick={() => { invalidate(); setAcross(false); onLocate(undefined); }}>章内查找</Button>
        {allowBookSearch && <Button variant="ghost" aria-pressed={across} onClick={() => { invalidate(); setAcross(true); onLocate(undefined); }}>跨章节</Button>}
      </div>
      <input ref={input} aria-label="查找正文" placeholder="查找正文…" value={query} onChange={(event) => {
        setQuery(event.target.value); setSelected(-1); invalidate(); onLocate(undefined);
      }} onKeyDown={(event) => {
        if (event.key === "Enter") { event.preventDefault(); if (across) void search(); else move(event.shiftKey ? -1 : 1); }
      }} />
      {across ? <>
        <Button variant="ghost" disabled={!query.trim() || state.busy} onClick={() => void search()}>搜索</Button>
        {state.busy && <Button variant="ghost" onClick={() => { invalidate(); setState({ cancelled: true }); }}>取消搜索</Button>}
      </> : <>
        <Button variant="ghost" size="icon" aria-label="上一处" title="上一处 (Shift+Enter)" disabled={!chapter || !query.trim()} onClick={() => move(-1)}><ArrowUp /></Button>
        <Button variant="ghost" size="icon" aria-label="下一处" title="下一处 (Enter)" disabled={!chapter || !query.trim()} onClick={() => move(1)}><ArrowDown /></Button>
      </>}
      <Button variant="ghost" size="icon" aria-label="关闭查找" title="关闭查找 (Esc)" onClick={onClose}><X /></Button>
    </div>
    {jumpError && <p role="alert" className="save-error">{jumpError}</p>}
    {across ? <>
      <p className="find-summary" role="status">{state.busy ? "正在搜索本地正文…" : state.cancelled ? "搜索已取消" : state.report ? `已搜索 ${state.report.scanned}/${state.report.total} 章（仅本地可用正文）` : "搜索已导入的本地章节。"}</p>
      {state.error && <p role="alert" className="save-error">{state.error}</p>}
      {state.report && <>
        {state.report.truncated && <p className="find-summary">仅显示前 200 处匹配。</p>}
        {!state.report.hits.length && <p className="find-summary">{state.report.scanned ? "已搜索的章节中没有匹配。" : "暂无本地可搜索的章节。"}</p>}
        <ol className="find-results">{state.report.hits.map((hit) => <li key={`${hit.chapter_id}/${hit.start}`}><Button variant="ghost" disabled={!chapter} onClick={() => onJump(hit, query.trim())}>{hit.chapter_title} · {hit.excerpt}</Button></li>)}</ol>
      </>}
    </> : query.trim() && <p className="find-summary" role="status">{!matches.length ? "本章没有匹配文字" : selected < 0 ? `找到 ${matches.length} 处，按 Enter 定位` : `找到 ${matches.length} 处，当前第 ${selected + 1} 处`}</p>}
  </section>;
}
