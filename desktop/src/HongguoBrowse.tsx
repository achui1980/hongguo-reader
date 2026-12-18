import { useEffect, useRef, useState } from "react";
import { Button } from "./components/ui/button";
import { DiscoverBookCard } from "./DiscoverBookCard";
import { browseOnlineBooks, discoveryOptions, type DiscoveryCategory, type DiscoveryQuery, type OnlineCard } from "./online-library";

type Props = { active: boolean; writable: boolean; sourceName: string; onDetail: (id: string) => void };
const initial: DiscoveryQuery = { category_id: 0, sub_category_id: 0, completed: false, hot: true, offset: 0 };

export function HongguoBrowse({ active, writable, sourceName, onDetail }: Props) {
  const [categories, setCategories] = useState<DiscoveryCategory[]>([]);
  const [subCategories, setSubCategories] = useState<DiscoveryCategory[]>([]);
  const [query, setQuery] = useState(initial);
  const [books, setBooks] = useState<OnlineCard[]>([]);
  const [nextOffset, setNextOffset] = useState(0);
  const [hasMore, setHasMore] = useState(false);
  const [state, setState] = useState<{ busy?: boolean; error?: string; failedQuery?: DiscoveryQuery; completed?: number; total?: number; partial?: boolean }>({});
  const section = useRef<HTMLElement>(null);
  const committedBooks = useRef<OnlineCard[]>([]);
  const loadingMore = useRef(false);
  const initialized = useRef(false);
  const generation = useRef(0);
  const pending = useRef<{ request: DiscoveryQuery; version: number } | undefined>(undefined);
  const running = useRef(false);
  const optionsReady = useRef(false);

  useEffect(() => () => { generation.current += 1; pending.current = undefined; }, []);
  useEffect(() => {
    if (active && writable && !initialized.current) {
      initialized.current = true;
      void load(initial);
    }
  }, [active, writable]);

  useEffect(() => {
    if (!state.busy) loadingMore.current = false;
  }, [state.busy]);

  async function load(request: DiscoveryQuery) {
    if (!writable) return;
    const version = ++generation.current;
    if (query.category_id !== request.category_id) setSubCategories([]);
    setQuery({ ...request, offset: 0 });
    if (!request.offset) { committedBooks.current = []; setBooks([]); setHasMore(false); setNextOffset(0); }
    else setBooks([...committedBooks.current]);
    setState({ busy: true });
    // Aggregate cursors are stateful: never dispatch competing filter jobs to
    // a non-FIFO backend mutex. Retain only the newest waiting selection.
    pending.current = { request, version };
    if (running.current) return;
    running.current = true;
    try {
      while (pending.current) {
        const job = pending.current;
        pending.current = undefined;
        try {
          if (!optionsReady.current) {
            const options = await discoveryOptions();
            optionsReady.current = true;
            setCategories(options);
          }
          if (job.version !== generation.current) continue;
          const base = job.request.offset ? [...committedBooks.current] : [];
          const merge = (incoming: OnlineCard[]) => {
            const merged = [...base], seen = new Set(merged.map(book => book.id));
            for (const book of incoming) if (!seen.has(book.id)) { seen.add(book.id); merged.push(book); }
            return merged;
          };
          let partial = false;
          const page = await browseOnlineBooks(job.request, (snapshot) => {
            if (job.version !== generation.current || (Object.keys(job.request) as (keyof DiscoveryQuery)[]).some(key => snapshot.query[key] !== job.request[key])) return;
            partial = true;
            setBooks(merge(snapshot.books));
            setState({ busy: true, partial: true, completed: snapshot.completed, total: snapshot.total });
          }).catch((error) => {
            if (job.version === generation.current) setState({ error: String(error), failedQuery: job.request, partial });
            throw error;
          });
          if (job.version !== generation.current) continue;
          committedBooks.current = merge(page.books);
          setBooks(committedBooks.current);
          setNextOffset(page.next_offset);
          setHasMore(page.has_more);
          if (job.request.category_id && page.sub_categories?.length) setSubCategories(page.sub_categories);
          setState({});
        } catch (error) {
          if (job.version === generation.current) setState(current => ({ ...current, busy: false, error: String(error), failedQuery: job.request }));
        }
      }
    } finally {
      running.current = false;
    }
  }

  function loadMore() {
    if (!active || !writable || !hasMore || state.busy || state.error || loadingMore.current) return;
    loadingMore.current = true;
    void load({ ...query, offset: nextOffset });
  }

  useEffect(() => {
    if (!active || !writable || !hasMore || state.busy || state.error) return;
    const workspace = section.current?.closest<HTMLElement>(".workspace");
    if (!workspace) return;
    let previousTop = workspace.scrollTop;
    const onScroll = () => {
      const top = workspace.scrollTop;
      const movedDown = top > previousTop;
      previousTop = top;
      if (movedDown && workspace.scrollHeight - top - workspace.clientHeight <= 96) loadMore();
    };
    workspace.addEventListener("scroll", onScroll, { passive: true });
    return () => workspace.removeEventListener("scroll", onScroll);
  }, [active, writable, hasMore, state.busy, state.error, query, nextOffset]);

  if (!active) return null;
  return <section ref={section} aria-label="红果书城">
    <div className="discovery-filters">
      <label>分类<select aria-label="小说分类" value={query.category_id} onChange={(e) => void load({ ...query, category_id: Number(e.target.value), sub_category_id: 0, offset: 0 })}>
        {categories.map((category) => <option key={category.id} value={category.id}>{category.label}</option>)}
      </select></label>
      {query.category_id !== 0 && subCategories.length > 0 && <label>子分类<select aria-label="子分类" value={query.sub_category_id} onChange={(e) => void load({ ...query, sub_category_id: Number(e.target.value), offset: 0 })}>
        {!subCategories.some(category => category.id === 0) && <option value={0}>全部</option>}
        {subCategories.map(category => <option key={category.id} value={category.id}>{category.label}</option>)}
      </select></label>}
      <label>状态<select aria-label="连载状态" value={query.completed ? "completed" : "all"} onChange={(e) => void load({ ...query, completed: e.target.value === "completed", offset: 0 })}>
        <option value="all">全部状态</option><option value="completed">完结</option>
      </select></label>
      <label>排序<select aria-label="书城排序" value={query.hot ? "hot" : "new"} onChange={(e) => void load({ ...query, hot: e.target.value === "hot", offset: 0 })}>
        <option value="hot">热门</option><option value="new">最新</option>
      </select></label>
    </div>
    {query.category_id === 0 && <p className="discover-meta">全部分类为本地聚合，不是全站排行榜。</p>}
    {state.busy && <p role="status">{state.total ? `正在汇总分类 ${state.completed}/${state.total}…` : "正在加载书城…"}</p>}
    {state.error && state.partial && <p role="status">汇总未完成，当前书籍仅为部分结果。</p>}
    {state.error && <div><p role="alert" className="save-error">{state.error}</p><Button onClick={() => void load(state.failedQuery ?? query)}>重试书城</Button></div>}
    {!state.busy && !state.error && !books.length && <p role="status">当前条件下暂无书籍。</p>}
    <ul className="shelf-books discover-books">{books.map((book) => <DiscoverBookCard key={book.id} book={book} sourceName={sourceName} onDetail={() => onDetail(book.id)} />)}</ul>
    {hasMore && !state.error && <Button variant="ghost" disabled={Boolean(state.busy)} onClick={loadMore}>加载更多书籍</Button>}
  </section>;
}
