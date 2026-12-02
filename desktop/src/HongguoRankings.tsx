import { useEffect, useRef, useState } from "react";
import { BookCover } from "./BookCover";
import { Button } from "./components/ui/button";
import { discoveryOptions, readOnlineRankings, type DiscoveryCategory, type RankingQuery, type RankingView } from "./online-library";

export function HongguoRankings({ active, writable, onDetail }: { active: boolean; writable: boolean; onDetail: (id: string) => void }) {
  const [categories, setCategories] = useState<DiscoveryCategory[]>([]);
  const [query, setQuery] = useState<RankingQuery>({ category_id: 1, kind: "high_score" });
  const [view, setView] = useState<RankingView>();
  const [state, setState] = useState<{ busy?: boolean; error?: string }>({});
  const initialized = useRef(false);
  const generation = useRef(0);
  useEffect(() => () => { generation.current += 1; }, []);
  useEffect(() => {
    if (active && writable && !initialized.current) { initialized.current = true; void load(query); }
  }, [active, writable]);

  async function load(request: RankingQuery) {
    if (!writable) return;
    const version = ++generation.current;
    setQuery(request);
    setView(undefined);
    setState({ busy: true });
    try {
      if (!categories.length) {
        const options = (await discoveryOptions()).filter((category) => category.id !== 0);
        if (version !== generation.current) return;
        if (!options.some((category) => category.id === request.category_id)) throw new Error("无效的排行榜分类");
        setCategories(options);
      }
      const loaded = await readOnlineRankings(request);
      if (version !== generation.current) return;
      if (loaded.query.category_id !== request.category_id || loaded.query.kind !== request.kind) throw new Error("排行榜响应与所选分类不符");
      setView(loaded);
      setState({});
    } catch (error) { if (version === generation.current) setState({ error: String(error) }); }
  }

  if (!active) return null;
  return <section aria-label="红果排行榜">
    <div className="discovery-filters">
      <label>小说分类<select aria-label="榜单分类" value={query.category_id} onChange={(event) => void load({ ...query, category_id: Number(event.target.value) })}>{categories.map((category) => <option key={category.id} value={category.id}>{category.label}</option>)}</select></label>
      <label>榜单类型<select aria-label="榜单类型" value={query.kind} onChange={(event) => void load({ ...query, kind: event.target.value as RankingQuery["kind"] })}><option value="high_score">高分榜</option><option value="new_book">新书榜</option></select></label>
      <Button variant="ghost" disabled={Boolean(state.busy)} onClick={() => void load(query)}>刷新排行榜</Button>
    </div>
    <p className="discover-meta">按红果返回的分类小说顺序展示，不是全站排行榜；当前接口不提供翻页。</p>
    {state.busy && <p role="status">正在加载排行榜…</p>}
    {state.error && <div><p role="alert" className="save-error">{state.error}</p><Button onClick={() => void load(query)}>重试排行榜</Button></div>}
    {view && <>
      <h2>{view.title}</h2><p className="discover-meta">{view.description}</p>
      <p className="discover-meta">榜单标称 {view.total} 项，本次展示 {view.books.length} 本小说。</p>
      {!view.books.length && <p role="status">该分类暂无可展示的榜单小说。</p>}
      <ol className="shelf-books discover-books">{view.books.map((book, index) => <li key={book.id}>
        <BookCover bookId={book.id} title={book.title} coverUrl={book.cover_url} />
        <span className="trend-rank" aria-label={`小说顺序 ${index + 1}`}>{index + 1}</span><div><h3>{book.title}</h3><p>{[book.author, book.category, book.status, book.rating].filter(Boolean).join(" · ")}</p>{book.description && <p className="discover-abstract">{book.description}</p>}</div>
        <Button aria-label={`查看《${book.title}》详情`} onClick={() => onDetail(book.id)}>详情</Button>
      </li>)}</ol>
    </>}
  </section>;
}
