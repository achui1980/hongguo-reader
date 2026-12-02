import { useEffect, useRef, useState } from "react";
import { BookCover } from "./BookCover";
import { Button } from "./components/ui/button";
import { browseOnlineBooks, discoveryOptions, type DiscoveryCategory, type DiscoveryQuery, type OnlineCard } from "./online-library";

type Props = { active: boolean; writable: boolean; onDetail: (id: string) => void };
const initial: DiscoveryQuery = { category_id: 0, completed: false, hot: true, offset: 0 };

export function HongguoBrowse({ active, writable, onDetail }: Props) {
  const [categories, setCategories] = useState<DiscoveryCategory[]>([]);
  const [query, setQuery] = useState(initial);
  const [books, setBooks] = useState<OnlineCard[]>([]);
  const [nextOffset, setNextOffset] = useState(0);
  const [hasMore, setHasMore] = useState(false);
  const [state, setState] = useState<{ busy?: boolean; error?: string; failedQuery?: DiscoveryQuery; completed?: number; total?: number; partial?: boolean }>({});
  const committedBooks = useRef<OnlineCard[]>([]);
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

  async function load(request: DiscoveryQuery) {
    if (!writable) return;
    const version = ++generation.current;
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
          setState({});
        } catch (error) {
          if (job.version === generation.current) setState(current => ({ ...current, busy: false, error: String(error), failedQuery: job.request }));
        }
      }
    } finally {
      running.current = false;
    }
  }

  if (!active) return null;
  return <section aria-label="红果书城">
    <div className="discovery-filters">
      <label>分类<select aria-label="小说分类" value={query.category_id} onChange={(e) => void load({ ...query, category_id: Number(e.target.value), offset: 0 })}>
        {categories.map((category) => <option key={category.id} value={category.id}>{category.label}</option>)}
      </select></label>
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
    <ul className="shelf-books discover-books">{books.map((book) => <li key={book.id}>
      <BookCover bookId={book.id} title={book.title} coverUrl={book.cover_url} />
      <div><h2>{book.title}</h2><p>{[book.author, book.category, book.status, book.rating].filter(Boolean).join(" · ")}</p>{book.description && <p className="discover-abstract">{book.description}</p>}</div>
      <Button aria-label={`查看《${book.title}》详情`} onClick={() => onDetail(book.id)}>详情</Button>
    </li>)}</ul>
    {hasMore && !state.error && <Button variant="ghost" disabled={Boolean(state.busy)} onClick={() => void load({ ...query, offset: nextOffset })}>加载更多书籍</Button>}
  </section>;
}
