import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { formatWordCount } from "./word-count";
import { BookOpen } from "lucide-react";
import { Button } from "./components/ui/button";
import { HongguoBrowse } from "./HongguoBrowse";
import { HongguoTrends } from "./HongguoTrends";
import { HongguoRankings } from "./HongguoRankings";
import { BookCover } from "./BookCover";
import { DiscoverBookCard } from "./DiscoverBookCard";
import type { ShelfBook } from "./local-library";
import { pinOnlineBook, readOnlineBook, searchOnlineBooks, type OnlineBookView, type OnlineCard } from "./online-library";

type Props = {
  active: boolean;
  writable: boolean;
  sourceName?: string;
  libraryError?: string;
  shelfBooks: ShelfBook[];
  beforeWrite?: () => Promise<void>;
  onRead: (bookId: string, chapterId?: string) => void;
  onShelfChanged: () => Promise<unknown> | void;
  onOpenCollection: () => void;
};

export function HongguoDiscover({ active, writable, sourceName = "红果", libraryError, shelfBooks, beforeWrite, onRead, onShelfChanged, onOpenCollection }: Props) {
  const [mode, setMode] = useState<"search" | "browse" | "trends" | "rankings">("search");
  const [input, setInput] = useState("");
  const [searched, setSearched] = useState("");
  const [books, setBooks] = useState<OnlineCard[]>([]);
  const [offset, setOffset] = useState(0);
  const [searchId, setSearchId] = useState("");
  const [hasMore, setHasMore] = useState(false);
  const [searchState, setSearchState] = useState<{ busy?: boolean; moreBusy?: boolean; error?: string }>({});
  const [selectedId, setSelectedId] = useState<string>();
  const [detail, setDetail] = useState<OnlineBookView>();
  const [detailState, setDetailState] = useState<{ busy?: boolean; error?: string; pinBusy?: boolean }>({});
  const searchGeneration = useRef(0);
  const detailGeneration = useRef(0);
  const moreLoading = useRef<number | undefined>(undefined);
  const section = useRef<HTMLElement>(null);
  const scrollPositions = useRef(new Map<string, number>());
  const scrollKey = selectedId ? `detail:${selectedId}` : mode;

  function rememberScroll() {
    const workspace = section.current?.closest<HTMLElement>(".workspace");
    if (active && workspace) scrollPositions.current.set(scrollKey, workspace.scrollTop);
  }

  useLayoutEffect(() => {
    if (!active) return;
    const workspace = section.current?.closest<HTMLElement>(".workspace");
    if (!workspace) return;
    workspace.scrollTop = scrollPositions.current.get(scrollKey) ?? 0;
    const remember = () => scrollPositions.current.set(scrollKey, workspace.scrollTop);
    workspace.addEventListener("scroll", remember, { passive: true });
    return () => workspace.removeEventListener("scroll", remember);
  }, [active, scrollKey, detail?.id]);

  useEffect(() => () => {
    searchGeneration.current += 1;
    detailGeneration.current += 1;
  }, []);

  async function runSearch(raw = input, allowSameQuery = false) {
    const query = raw.trim();
    if (!writable || !query || (!allowSameQuery && searchState.busy && query === searched)) return;
    moreLoading.current = undefined;
    rememberScroll();
    scrollPositions.current.set("search", 0);
    if (mode === "search" && !selectedId) section.current?.closest<HTMLElement>(".workspace")?.scrollTo(0, 0);
    setMode("search");
    setInput(raw);
    const version = ++searchGeneration.current;
    detailGeneration.current += 1;
    setSelectedId(undefined);
    setDetail(undefined);
    setDetailState({});
    setSearched(query);
    setBooks([]);
    setOffset(0);
    setSearchId("");
    setHasMore(false);
    setSearchState({ busy: true });
    try {
      const page = await searchOnlineBooks(query, 0, "");
      if (version !== searchGeneration.current) return;
      setBooks(page.books);
      setOffset(page.next_offset);
      setSearchId(page.search_id);
      setHasMore(page.has_more);
      setSearchState({});
    } catch (error) {
      if (version === searchGeneration.current) setSearchState({ error: String(error) });
    }
  }

  async function loadMore() {
    if (!writable || !searched || !hasMore || searchState.busy || searchState.moreBusy || moreLoading.current !== undefined) return;
    const version = ++searchGeneration.current;
    moreLoading.current = version;
    setSearchState({ moreBusy: true });
    try {
      const page = await searchOnlineBooks(searched, offset, searchId);
      if (version !== searchGeneration.current) return;
      setBooks((current) => [...current, ...page.books.filter((item) => !current.some((book) => book.id === item.id))]);
      setOffset(page.next_offset);
      setSearchId(page.search_id);
      setHasMore(page.has_more);
      setSearchState({});
    } catch (error) {
      if (version === searchGeneration.current) setSearchState({ error: String(error) });
    } finally {
      if (moreLoading.current === version) moreLoading.current = undefined;
    }
  }

  useEffect(() => {
    if (!active || mode !== "search" || selectedId || !searched || !hasMore || searchState.busy || searchState.moreBusy || searchState.error) return;
    const workspace = section.current?.closest<HTMLElement>(".workspace");
    if (!workspace) return;
    let previousTop = workspace.scrollTop;
    const onScroll = () => {
      const top = workspace.scrollTop;
      const movedDown = top > previousTop;
      previousTop = top;
      if (movedDown && workspace.scrollHeight - top - workspace.clientHeight <= 96) void loadMore();
    };
    workspace.addEventListener("scroll", onScroll, { passive: true });
    return () => workspace.removeEventListener("scroll", onScroll);
  }, [active, mode, selectedId, searched, hasMore, searchState.busy, searchState.moreBusy, searchState.error, offset, searchId]);

  async function openDetail(bookId: string) {
    rememberScroll();
    const version = ++detailGeneration.current;
    setSelectedId(bookId);
    setDetail(undefined);
    setDetailState({ busy: true });
    try {
      await beforeWrite?.();
      const loaded = await readOnlineBook(bookId);
      await onShelfChanged();
      if (version !== detailGeneration.current) return;
      setDetail(loaded);
      setDetailState({});
    } catch (error) {
      if (version === detailGeneration.current) setDetailState({ error: String(error) });
    }
  }

  async function togglePin() {
    if (!detail || detailState.pinBusy) return;
    const version = detailGeneration.current;
    const target = detail.id;
    const currentPinned = shelfBooks.find((book) => book.id === target && book.origin === "hongguo")?.pinned ?? false;
    setDetailState({ pinBusy: true });
    try {
      await beforeWrite?.();
      const pinned = await pinOnlineBook(target, !currentPinned);
      await onShelfChanged();
      if (version === detailGeneration.current) {
        setDetail((current) => current && current.id === target ? { ...current, pinned } : current);
        setDetailState({});
      }
    } catch (error) {
      if (version === detailGeneration.current) setDetailState({ error: String(error) });
    }
  }

  const savedDetail = detail ? shelfBooks.find((book) => book.id === detail.id && book.origin === "hongguo") : undefined;
  const detailPosition = savedDetail ? savedDetail.position : null;
  const detailPinned = savedDetail ? savedDetail.pinned : false;
  const sameBusyQuery = Boolean(searchState.busy) && input.trim() === searched;

  return (
    <section ref={section} className="empty-scene discover" hidden={!active}>
      <p className="eyebrow">{sourceName}书源</p>
      <h1>发现小说</h1>
      <nav className="discovery-tabs" aria-label="红果发现入口">{([ ["browse", "书城"], ["trends", "热搜"], ["rankings", "排行榜"], ["search", "小说搜索"] ] as const).map(([id, label]) => <Button key={id} variant="ghost" aria-pressed={mode === id} onClick={() => { rememberScroll(); setMode(id); detailGeneration.current += 1; setSelectedId(undefined); setDetail(undefined); setDetailState({}); }}>{label}</Button>)}</nav>
      {mode === "search" && <>
      <div className="shelf-filters">
        <input aria-label="搜索红果小说" placeholder="输入书名或作者" value={input} disabled={!writable}
          onChange={(event) => setInput(event.target.value)}
          onKeyDown={(event) => { if (event.key === "Enter") { event.preventDefault(); void runSearch(); } }} />
        <Button disabled={!writable || !input.trim() || sameBusyQuery} onClick={() => void runSearch()}>搜索</Button>
        <Button variant="ghost" onClick={onOpenCollection}><BookOpen aria-hidden="true" />我的收藏</Button>
      </div></>}
      {!writable ? (
        <p role={libraryError ? "alert" : "status"}>{libraryError ?? "书库未连接。请检查本地书库后重新启动应用。"}</p>
      ) : selectedId ? (
        <div className="online-detail">
          <Button variant="ghost" onClick={() => { rememberScroll(); detailGeneration.current += 1; setSelectedId(undefined); setDetail(undefined); setDetailState({}); }}>{mode === "browse" ? "返回书城" : mode === "rankings" ? "返回排行榜" : "返回搜索结果"}</Button>
          {detailState.busy ? <p role="status">正在加载书籍详情与目录…</p> : detailState.error && !detail ? (
            <div><p role="alert" className="save-error">{detailState.error}</p><Button onClick={() => void openDetail(selectedId)}>重试详情</Button></div>
          ) : detail && <>
            <h2>{detail.title}</h2>
            <BookCover bookId={detail.id} title={detail.title} coverUrl={detail.card?.cover_url} />
            <p className="discover-meta">{[detail.author, detail.card?.category, detail.card?.status, detail.card?.rating, formatWordCount(detail.words ?? detail.card?.words)].filter(Boolean).join(" · ")}</p>
            {detail.card?.description && <p className="discover-abstract">{detail.card.description}</p>}
            {detailState.error && <p role="alert" className="save-error">{detailState.error}</p>}
            <div className="shelf-filters">
              <Button disabled={!detail.catalog.length} onClick={() => onRead(detail.id)}>{detailPosition ? "继续阅读" : "开始阅读"}</Button>
              <Button variant="ghost" aria-pressed={detailPinned} disabled={Boolean(detailState.pinBusy)} onClick={() => void togglePin()}>{detailPinned ? "已收藏" : "加入收藏"}</Button>
            </div>
            <h3>目录（{detail.catalog.length} 章）</h3>
            <ol className="discover-catalog">{detail.catalog.map((chapter) => (
              <li key={chapter.id}>
                <Button variant="ghost" aria-current={detailPosition?.item_id === chapter.id ? "true" : undefined} onClick={() => onRead(detail.id, chapter.id)}>{chapter.title}</Button>
              </li>
            ))}</ol>
          </>}
        </div>
      ) : mode === "search" && <>
        {searchState.busy && <p role="status">正在搜索「{searched}」…</p>}
        {searchState.error && <div><p role="alert" className="save-error">{searchState.error}</p>{searched && <Button onClick={() => void runSearch(searched, true)}>重试搜索</Button>}</div>}
        {!searchState.busy && !searchState.error && searched && !books.length && <p role="status">没有找到匹配的小说。</p>}
        {Boolean(books.length) && <ul className="shelf-books discover-books">{books.map((book) => (
          <DiscoverBookCard key={book.id} book={book} sourceName={sourceName} onDetail={() => void openDetail(book.id)} />
        ))}</ul>}
        {hasMore && <Button variant="ghost" disabled={Boolean(searchState.moreBusy)} onClick={() => void loadMore()}>{searchState.moreBusy ? "正在加载…" : "加载更多"}</Button>}
      </>}
      <HongguoBrowse active={active && mode === "browse" && !selectedId && writable} writable={writable} sourceName={sourceName} onDetail={(id) => void openDetail(id)} />
      <HongguoTrends active={active && mode === "trends" && !selectedId && writable} writable={writable} onSearch={(keyword) => void runSearch(keyword)} />
      <HongguoRankings active={active && mode === "rankings" && !selectedId && writable} writable={writable} sourceName={sourceName} onDetail={(id) => void openDetail(id)} />
    </section>
  );
}
